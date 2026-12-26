//! The card's clock kept up between the frames of a capped game.
//!
//! With the world held to 30 frames a second the card is done before the next
//! frame begins, and AMD's driver answers the gaps with a lower clock: on an
//! RX 6650 XT (2026-12-22, a load of a known size every 33.3 ms) 16 ms of work
//! took 24 ms, up to 32, at 2.1 GHz of 2.7, and a frame of 27 ms after ones of
//! 14 took 39: 23 of 24 such frames missed 33.3 ms. With one thread's work
//! always on the card, on a compute queue of its own, the clock stayed at
//! 2.7 GHz: 16.5 ms, 28.6 ms, and none of 24 missed. It cost the frames 1.2%.
//!
//! `LARP_CLOCK_KEEPER=gaps`: its pieces go only into the gaps themselves, while neither of our queues
//! has work. The bench below shows no difference; in the game the clock then sank to 2.24 to 2.6 GHz in
//! nearly every five seconds, its lows 2,371 MHz on average against 2,667 (2026-12-23): not the default.
//!
//! Only while the world runs ([`crate::frame::in_world`]): in the menus, a
//! load or a pause the card may rest. `LARP_CLOCK_KEEPER=0`: never; on by
//! itself on AMD cards only, `1` on any.
//!
//! [`clock_mhz`] reads the card's clock from the graphics kernel, for the
//! frame lines: "busy" says nothing of how fast.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, PCSTR, s};

use crate::host::Host;

/// One lane's sums, some 7 ms of them at the full clock: a thirtieth of the time
/// after which the system takes a card for hung, and one of the card's 2,048 places.
const WORK: &str = "RWByteAddressBuffer o : register(u0);
[numthreads(1, 1, 1)] void main(uint3 i : SV_DispatchThreadID)
{ float a = i.x; for (uint k = 0; k < 400000; k++) a = mad(a, 1.0001, 0.5); if (a == 1) o.Store(0, 1); }";

/// Pieces sent and not done: with one running the next one stands behind it.
const AHEAD: u64 = 2;

/// Pieces sent since the start, for the line.
static SENT: AtomicU64 = AtomicU64::new(0);

/// Frames in a row that came in time, up to [`IN_TIME`]. Under it the card may have no gaps to rest
/// in, and the keeper's 1.2% would only make the frames later: it steps aside, but only while the
/// clock stays up by itself ([`sinking`]). Frames can be late because the card waits for the
/// submissions, and then it does rest: with the keeper aside for every late frame a night drive's
/// slow stretches ran at 2.1 to 2.4 GHz of 2.73 (2026-12-23).
static ON_TIME: AtomicU64 = AtomicU64::new(0);
const IN_TIME: u64 = 3;

/// Whether a frame `us` after the one before came later than `cap` and a little.
fn late(us: u32, cap: Duration) -> bool {
    u128::from(us) > cap.as_micros() + 1_500
}

/// What a frame of the world usually takes of late, in microseconds: a running mean over some
/// thirty; and the frames in a row that took no more than that and a quarter, up to [`IN_TIME`].
static USUAL_US: AtomicU64 = AtomicU64::new(0);
static EVEN: AtomicU64 = AtomicU64::new(0);

/// The mean after a frame of `us`. (A stop of a second, a load or a menu, moves it as a frame twice as
/// long as usual would.)
fn usual_after(usual: u64, us: u64) -> u64 {
    if usual == 0 { us } else { (usual * 31 + us.min(usual * 2)) / 32 }
}

/// Whether a frame of `us` took longer than is `usual`, and than the `cap` asks for.
fn slower(us: u32, usual: u64, cap: Duration) -> bool {
    late(us, cap.max(Duration::from_micros(usual + usual / 4)))
}

/// Whether one of the world's last frames took longer than they do now. For work that can wait for a
/// better moment, but must have one: with the world's cap at 60 and the card good for 35 every frame
/// is late ([`frames_late`]), and what waited for one in time was never done.
pub(crate) fn frames_slow() -> bool {
    EVEN.load(Relaxed) < IN_TIME && crate::frame::world_interval().is_some() && crate::frame::in_world()
}

/// A frame was presented `us` microseconds after the one before.
pub(crate) fn presented(us: u32) {
    if let Some(cap) = crate::frame::world_interval() {
        let usual = USUAL_US.load(Relaxed);
        if slower(us, usual, cap) {
            EVEN.store(0, Relaxed);
        } else if EVEN.load(Relaxed) < IN_TIME {
            EVEN.fetch_add(1, Relaxed);
        }
        USUAL_US.store(usual_after(usual, u64::from(us)), Relaxed);
    }
    if crate::frame::world_interval().is_some_and(|cap| late(us, cap)) {
        ON_TIME.store(0, Relaxed);
    } else if ON_TIME.load(Relaxed) < IN_TIME {
        ON_TIME.fetch_add(1, Relaxed);
    }
}

/// Whether one of the last frames of the world came late.
pub(crate) fn frames_late() -> bool {
    ON_TIME.load(Relaxed) < IN_TIME && crate::frame::world_interval().is_some() && crate::frame::in_world()
}

/// The highest clock read in the world, in MHz (see [`top_after`]), and until when (us) the keeper works whatever the frames do.
static TOP_MHZ: AtomicU64 = AtomicU64::new(0);
static NEEDED_UNTIL: AtomicU64 = AtomicU64::new(0);
/// How long the keeper stays at work after it saw the clock sink with itself aside. (Ten seconds until
/// 2026-12-26: a dip every quarter of a minute had it at work for half a drive, at some 0.7 ms a frame.)
const NEEDED_US: u64 = 3_000_000;

/// Whether `mhz` is a clock that sank from `top`.
fn sinking(mhz: u64, top: u64) -> bool {
    mhz * 100 < top * 96
}

/// Low readings in a row, a tenth of a second apart, that bring the keeper back. One alone is a load
/// or a long frame, with the card at rest for a moment: it had the keeper at work for ten seconds, on
/// a card with no time left, in a third of a drive (2026-12-25).
const SUNK_FOR: u64 = 3;

/// The highest clock after a reading. Only the world's count: a menu leaves the card so little to do that
/// it clocks higher than the world ever lets it, and every clock of the world was "sunk" against that
/// (2,754 MHz in the menu, 2,600 for a moment in the world, 2026-12-25).
fn top_after(top: u64, mhz: u64, in_world: bool) -> u64 {
    if in_world { top.max(mhz) } else { top }
}

/// The low readings in a row after another one.
fn sunk_after(before: u64, sinks: bool, in_world: bool) -> u64 {
    if sinks && in_world { before + 1 } else { 0 }
}

/// Whether the keeper may step aside for late frames now.
fn aside() -> bool {
    ON_TIME.load(Relaxed) < IN_TIME && crate::host::now_us() >= NEEDED_UNTIL.load(Relaxed)
}

/// Starts the keeper's thread; once, when the host is up.
pub(crate) fn start(host: &'static Host) {
    let asked = std::env::var("LARP_CLOCK_KEEPER").unwrap_or_default();
    let on = match asked.trim() {
        "0" => false,
        "1" => true,
        _ => host.is_amd(),
    };
    tracing::info!(on, "clock keeper: a sliver of work on the card between the world's frames, so that its clock stays up (LARP_CLOCK_KEEPER=0 off)");
    if !on {
        return;
    }
    let made = std::thread::Builder::new().name("larp-clock-keeper".into()).spawn(move || {
        if let Err(e) = keep(host) {
            tracing::warn!(error = %e, "clock keeper: ended; the card's clock follows the load");
        }
    });
    if let Err(e) = made {
        tracing::warn!(error = %e, "clock keeper: no thread");
    }
}

/// The keeper's work on a compute queue of its own: pieces of one lane each.
struct Pieces {
    queue: ID3D12CommandQueue,
    lists: [Option<ID3D12CommandList>; 1],
    fence: ID3D12Fence,
    event: windows::Win32::Foundation::HANDLE,
    sent: u64,
    // Held for the list.
    _made: (ID3D12CommandAllocator, ID3D12PipelineState, ID3D12Resource),
}

impl Pieces {
    /// `loops`: a piece's length; 400,000 are some 7 ms at the full clock.
    fn new(device: &ID3D12Device, loops: u32) -> windows::core::Result<Pieces> {
        // SAFETY: plain D3D12 calls on objects of our own, which live until the card has done with
        // them (the list's own are kept with it).
        unsafe {
            let source = WORK.replace("400000", &loops.to_string());
            let mut code = None;
            D3DCompile(source.as_ptr().cast(), source.len(), PCSTR::null(), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, None)?;
            let code = code.ok_or_else(windows::core::Error::empty)?;
            let root = crate::host::root_signature_from_params(
                device,
                &[crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)],
            )?;
            let pipeline: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                // (Borrowed: the description lets go of nothing.)
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
                ..Default::default()
            })?;
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: 256,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let mut out: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out)?;
            let out = out.ok_or_else(windows::core::Error::empty)?;
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, &pipeline)?;
            list.SetComputeRootSignature(&root);
            list.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
            list.Dispatch(1, 1, 1);
            list.Close()?;
            Ok(Pieces {
                queue,
                lists: [Some(list.cast::<ID3D12CommandList>()?)],
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                event: windows::Win32::System::Threading::CreateEventW(None, false, false, None)?,
                sent: 0,
                _made: (allocator, pipeline, out),
            })
        }
    }

    /// Pieces the card has done (`u64::MAX`: it is gone).
    fn done(&self) -> u64 {
        // SAFETY: a plain query.
        unsafe { self.fence.GetCompletedValue() }
    }

    /// Sends pieces up to [`AHEAD`] not done, and waits for the next one's end.
    fn one(&mut self) -> windows::core::Result<()> {
        let done = self.done();
        // SAFETY: a closed list, our queue, fence and event.
        unsafe {
            while self.sent < done + AHEAD {
                self.queue.ExecuteCommandLists(&self.lists);
                self.sent += 1;
                self.queue.Signal(&self.fence, self.sent)?;
                SENT.fetch_add(1, Relaxed);
            }
            self.fence.SetEventOnCompletion(done + 1, self.event)?;
            windows::Win32::System::Threading::WaitForSingleObject(self.event, 500);
        }
        Ok(())
    }
}

/// A piece where they go only into the gaps: some 1 ms, so that little of one is left beside the
/// work that ends a gap.
const GAP_LOOPS: u32 = 57_000;

/// Whether the keeper works only while the card has nothing of ours (`LARP_CLOCK_KEEPER=gaps`), and
/// not at all times but in late frames ([`aside`]).
fn in_gaps() -> bool {
    std::env::var("LARP_CLOCK_KEEPER").as_deref().map(str::trim) == Ok("gaps")
}

fn keep(host: &Host) -> windows::core::Result<()> {
    let device = &host.device;
    let gaps = in_gaps();
    let mut pieces = Pieces::new(device, if gaps { GAP_LOOPS } else { 400_000 })?;
    loop {
        if pieces.done() == u64::MAX {
            // The device is gone: whoever finds it says so.
            // SAFETY: a plain query.
            return unsafe { device.GetDeviceRemovedReason() };
        }
        sample(device);
        if !crate::frame::in_world() {
            std::thread::sleep(Duration::from_millis(20));
        } else if gaps {
            // (A twentieth of a second at most: the clock is read meanwhile.)
            if host.idle_within(pieces.event, 50) {
                pieces.one()?;
            }
        } else if aside() {
            std::thread::sleep(Duration::from_millis(2));
        } else {
            pieces.one()?;
        }
    }
}

// ---- the card's clock ----

#[repr(C)]
struct OpenAdapterFromLuid {
    luid: LUID,
    adapter: u32,
}

#[repr(C)]
struct QueryAdapterInfo {
    adapter: u32,
    kind: u32,
    data: *mut std::ffi::c_void,
    size: u32,
}

/// `D3DKMT_NODE_PERFDATA`.
#[repr(C)]
#[derive(Default)]
struct NodePerf {
    node: u32,
    physical_adapter: u32,
    frequency: u64,
    max_frequency: u64,
    max_frequency_oc: u64,
    voltage: u32,
    voltage_max: u32,
    voltage_max_oc: u32,
    max_transition_latency: u64,
}

const NODE_PERF: u32 = 61;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn D3DKMTOpenAdapterFromLuid(open: *mut OpenAdapterFromLuid) -> i32;
    fn D3DKMTQueryAdapterInfo(query: *mut QueryAdapterInfo) -> i32;
}

/// The clock of the card's graphics engine now, in MHz; `None` where the system does not say.
pub(crate) fn clock_mhz(device: &ID3D12Device) -> Option<u64> {
    static ADAPTER: Mutex<Option<Option<u32>>> = Mutex::new(None);
    let adapter = *ADAPTER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| {
        // SAFETY: a plain query, and a struct of the call's layout.
        unsafe {
            let mut open = OpenAdapterFromLuid { luid: device.GetAdapterLuid(), adapter: 0 };
            (D3DKMTOpenAdapterFromLuid(&mut open) == 0).then_some(open.adapter)
        }
    });
    let mut perf = NodePerf::default();
    let mut query = QueryAdapterInfo {
        adapter: adapter?,
        kind: NODE_PERF,
        data: (&raw mut perf).cast(),
        size: size_of::<NodePerf>() as u32,
    };
    // SAFETY: as above; `perf` outlives the call.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    (status == 0 && perf.frequency != 0).then_some(perf.frequency / 1_000_000)
}

/// The clock read some times a second (by the keeper's thread: the system call is no frame's to
/// wait for), its least, mean and greatest since the
/// last line.
static CLOCKS: Mutex<(u64, u64, u64, u64, u64)> = Mutex::new((0, u64::MAX, 0, 0, 0));

fn sample(device: &ID3D12Device) {
    const EVERY_US: u64 = 100_000;
    let now = crate::host::now_us();
    let mut c = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if now.saturating_sub(c.0) < EVERY_US {
        return;
    }
    c.0 = now;
    if let Some(mhz) = clock_mhz(device) {
        static SUNK: AtomicU64 = AtomicU64::new(0);
        let in_world = crate::frame::in_world();
        // (This thread alone writes it.)
        let top = top_after(TOP_MHZ.load(Relaxed), mhz, in_world);
        TOP_MHZ.store(top, Relaxed);
        let sunk = sunk_after(SUNK.load(Relaxed), sinking(mhz, top), in_world);
        SUNK.store(sunk, Relaxed);
        if sunk >= SUNK_FOR {
            NEEDED_UNTIL.store(now + NEEDED_US, Relaxed);
        }
        (c.1, c.2, c.3, c.4) = (c.1.min(mhz), c.2.max(mhz), c.3 + mhz, c.4 + 1);
    }
}

/// With the frame lines.
pub(crate) fn line() {
    let mut c = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if c.4 == 0 {
        return;
    }
    tracing::info!(
        "the card's clock: {} MHz (from {} to {}); the clock keeper's pieces {}",
        c.3 / c.4,
        c.1,
        c.2,
        SENT.swap(0, Relaxed)
    );
    *c = (c.0, u64::MAX, 0, 0, 0);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_menus_clock_is_no_measure_for_the_worlds() {
        let top = [(2754, false), (2620, true), (2600, true), (2754, false)].iter().fold(0, |top, &(mhz, world)| super::top_after(top, mhz, world));
        assert_eq!(top, 2620);
        assert!(!super::sinking(2600, top) && super::sinking(2600, 2754) && super::sinking(2400, top));
    }

    #[test]
    fn a_frame_late_by_a_hair_is_in_time() {
        let cap = std::time::Duration::from_micros(33_333);
        assert!(!super::late(33_400, cap) && !super::late(34_800, cap) && !super::late(20_000, cap));
        assert!(super::late(34_900, cap) && super::late(40_000, cap));
    }

    #[test]
    fn a_frame_is_slow_against_what_is_usual_not_against_the_cap() {
        let cap = std::time::Duration::from_micros(16_667);
        let usual = (0..200).fold(0, |u, _| super::usual_after(u, 29_000));
        assert!((28_900..=29_000).contains(&usual), "{usual}");
        // Every frame misses the cap; the usual ones are not slow, a hitch is.
        assert!(super::late(29_000, cap) && !super::slower(29_000, usual, cap) && !super::slower(35_000, usual, cap));
        assert!(super::slower(45_000, usual, cap));
        // Within the cap nothing is slow, however fast the frames were before.
        assert!(!super::slower(17_000, 9_000, cap));
        // A stop does not make the next long frames usual.
        assert!(super::usual_after(usual, 5_000_000) < 30_000);
    }

    #[test]
    fn one_low_reading_does_not_bring_the_keeper_back() {
        let after = |readings: &[(bool, bool)]| readings.iter().fold(0, |n, &(sinks, world)| super::sunk_after(n, sinks, world));
        assert!(after(&[(true, true), (false, true), (true, true)]) < super::SUNK_FOR);
        assert!(after(&[(true, false); 20]) < super::SUNK_FOR, "a menu or a load");
        assert!(after(&[(true, true); 3]) >= super::SUNK_FOR);
    }

    #[test]
    fn a_clock_that_sank_is_told_from_one_that_wavers() {
        assert!(!super::sinking(2_700, 2_756) && !super::sinking(2_660, 2_756) && !super::sinking(500, 0));
        assert!(super::sinking(2_400, 2_756) && super::sinking(900, 2_756));
    }

    #[test]
    fn the_kernels_structs_have_its_layout() {
        assert_eq!(size_of::<super::OpenAdapterFromLuid>(), 12);
        assert_eq!(size_of::<super::QueryAdapterInfo>(), 24);
        assert_eq!(size_of::<super::NodePerf>(), 56);
    }

    #[test]
    fn the_work_compiles_and_the_card_says_its_clock() {
        let Some(host) = crate::host::host() else { return };
        // (Nothing to say on a card whose driver does not report it.)
        if let Some(mhz) = super::clock_mhz(&host.device) {
            assert!((1..10_000).contains(&mhz), "{mhz}");
        }
        use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
        let mut code = None;
        // SAFETY: the source and names live through the call.
        unsafe {
            D3DCompile(
                super::WORK.as_ptr().cast(),
                super::WORK.len(),
                windows::core::PCSTR::null(),
                None,
                None,
                windows::core::s!("main"),
                windows::core::s!("cs_5_1"),
                0,
                0,
                &mut code,
                None,
            )
        }
        .unwrap();
        assert!(code.is_some());
    }

    /// A load of a known size on the graphics queue's kind, by each way to keep the clock: its time on
    /// the card with gaps (16 ms of every 33) and without.
    #[test]
    #[ignore = "a measurement; needs an AMD card with nothing else on it"]
    fn what_each_way_costs_and_keeps() {
        use super::*;
        use std::sync::atomic::AtomicBool;
        let host = crate::host::host().expect("a device");
        let device = &host.device;
        // SAFETY: plain D3D12 calls on objects of this test's.
        unsafe {
            const LOAD: &str = "RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID)
{ float a = i.x; for (uint k = 0; k < 3000; k++) a = mad(a, 1.0001, 0.5); if (a == 1) o.Store(0, 1); }";
            let mut code = None;
            D3DCompile(LOAD.as_ptr().cast(), LOAD.len(), PCSTR::null(), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, None).unwrap();
            let code = code.unwrap();
            let root = crate::host::root_signature_from_params(device, &[crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)]).unwrap();
            let pipeline: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
                    ..Default::default()
                })
                .unwrap();
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let event = windows::Win32::System::Threading::CreateEventW(None, false, false, None).unwrap();
            let out = host.zeroed_buffer(crate::hostmem::Pool::Copies, 65536).unwrap();
            let make = |groups: u32| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, &pipeline).unwrap();
                list.SetComputeRootSignature(&root);
                list.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                for _ in 0..8 {
                    list.Dispatch(groups / 8, 1, 1);
                }
                list.Close().unwrap();
                (allocator, [Some(list.cast::<ID3D12CommandList>().unwrap())])
            };
            let mut value = 0u64;
            let mut run = |list: &[Option<ID3D12CommandList>; 1]| {
                value += 1;
                let began = std::time::Instant::now();
                queue.ExecuteCommandLists(list);
                queue.Signal(&fence, value).unwrap();
                fence.SetEventOnCompletion(value, event).unwrap();
                windows::Win32::System::Threading::WaitForSingleObject(event, 5000);
                began.elapsed().as_secs_f64() * 1e3
            };
            // The load's size for 16 ms at the full clock.
            let probe = make(8000);
            for _ in 0..60 {
                run(&probe.1);
            }
            let each = (0..20).map(|_| run(&probe.1)).sum::<f64>() / 20.0;
            let load = make(((8000.0 * 16.0 / each) as u32 / 8 * 8).min(60000 * 8));
            println!("8000 groups in {each:.2} ms; {:?} MHz", clock_mhz(device));
            for way in ["none", "always", "gaps"] {
                let (stop, busy) = (AtomicBool::new(false), AtomicBool::new(false));
                std::thread::scope(|t| {
                    let keeper = t.spawn(|| {
                        let mut pieces = Pieces::new(&crate::host::host().unwrap().device, if way == "gaps" { GAP_LOOPS } else { 400_000 }).unwrap();
                        while !stop.load(Relaxed) {
                            if way == "none" || way == "gaps" && busy.load(Relaxed) {
                                std::thread::sleep(Duration::from_micros(200));
                            } else {
                                pieces.one().unwrap();
                            }
                        }
                        pieces.sent
                    });
                    let mut paced = Vec::new();
                    let mut clocks = Vec::new();
                    for n in 0..90 {
                        let at = std::time::Instant::now();
                        busy.store(true, Relaxed);
                        let ms = run(&load.1);
                        busy.store(false, Relaxed);
                        if n >= 30 {
                            paced.push(ms);
                            clocks.extend(clock_mhz(device));
                        }
                        std::thread::sleep(Duration::from_micros(33_333).saturating_sub(at.elapsed()));
                    }
                    busy.store(true, Relaxed);
                    let full: Vec<f64> = (0..90).map(|_| run(&load.1)).skip(30).collect();
                    stop.store(true, Relaxed);
                    let sent = keeper.join().unwrap();
                    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
                    paced.sort_by(f64::total_cmp);
                    println!(
                        "{way}: 16 ms of every 33 took {:.2} ms (95th {:.2}), clock {:.0} (least {}); back to back {:.2} ms; {sent} pieces",
                        mean(&paced),
                        paced[paced.len() * 95 / 100],
                        clocks.iter().sum::<u64>() as f64 / clocks.len().max(1) as f64,
                        clocks.iter().min().unwrap_or(&0),
                        mean(&full)
                    );
                });
            }
        }
    }

    /// Whether the title's compute queue stands behind the keeper's pieces: a short job of 0.3 ms or so on a
    /// compute queue of its own, sent every 4 ms, from its submission to its end, with the keeper's 7 ms pieces
    /// always queued on theirs and without. (The PS5 Pro settings use a compute queue since 2026-12-26.)
    #[test]
    #[ignore = "a measurement on the card"]
    fn whether_the_titles_compute_queue_stands_behind_the_keeper() {
        use super::*;
        let host = crate::host::host().expect("a device");
        for (what, loops) in [("no keeper", 0), ("the keeper as it is", 400_000), ("pieces of 1 ms", GAP_LOOPS)] {
            // The short job: the keeper's own program, cut to its length.
            let mut job = Pieces::new(&host.device, 17_000).unwrap();
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let keeper = (loops > 0).then(|| {
                let stop = stop.clone();
                let device = host.device.clone();
                std::thread::spawn(move || {
                    let mut pieces = Pieces::new(&device, loops).unwrap();
                    while !stop.load(Relaxed) {
                        pieces.one().unwrap();
                    }
                    while pieces.done() < pieces.sent {
                        std::thread::yield_now();
                    }
                })
            });
            std::thread::sleep(Duration::from_millis(300));
            let mut took: Vec<f64> = (0..400)
                .map(|_| {
                    let began = std::time::Instant::now();
                    // SAFETY: a closed list of the job's, its queue and fence.
                    unsafe {
                        job.queue.ExecuteCommandLists(&job.lists);
                        job.sent += 1;
                        job.queue.Signal(&job.fence, job.sent).unwrap();
                    }
                    while job.done() < job.sent {
                        std::hint::spin_loop();
                    }
                    let ms = began.elapsed().as_secs_f64() * 1e3;
                    std::thread::sleep(Duration::from_millis(4));
                    ms
                })
                .collect();
            stop.store(true, Relaxed);
            if let Some(k) = keeper {
                k.join().unwrap();
            }
            took.sort_by(f64::total_cmp);
            println!("{what:<22} a short compute job done after: median {:.2} ms, 95th {:.2}, longest {:.2}", took[200], took[380], took[399]);
        }
    }
}
