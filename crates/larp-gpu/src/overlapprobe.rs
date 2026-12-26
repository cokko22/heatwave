//! How much of a frame's second half would fit beside the next frame's drawing (`LARP_OVERLAP_PROBE=1`, a
//! measuring run; nothing otherwise).
//!
//! The title's frame draws the world first, with the card a quarter full, and traces rays and light after it, with
//! the triangle units idle. Whether the second half of one frame can run beside the first of the next is a
//! rebuild of how lists are sent; what it would give is asked here without one. The title's work stays as it is, and
//! at each frame's end a load of ours begins on a compute queue of its own: jobs that wait for each other,
//! [`ALONE`] ms long when alone. The frame grows by some part of that. What it does not grow by fitted into the holes
//! of its first half. The loads differ in what they take of the card ([`LOADS`]): the first run (2026-12-25) had only
//! the first kind, near 200 GB/s of the card's memory, and almost nothing of it fitted; the title's own second half
//! takes 20 to 80.
//!
//! The loads take turns with none, [`TURN_US`] each, so that a change of the scene falls on both.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, s};

const JOB: &str = "cbuffer C : register(b0) { uint n; }; ByteAddressBuffer m : register(t0); RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID) {
    uint a = (i.x * 2654435761u + n * 40503u) & REACH; float4 f = i.x;
    [loop] for (uint k = 0; k < WALK; k++) { uint4 v = m.Load4(a); a = (v.x ^ (a * 1664525u + 1013904223u + k)) & REACH;
        [loop] for (uint j = 0; j < MATHS; j++) f = mad(f, 1.0001, float4(v & 255)); }
    if (f.x + a == 1) o.Store(0, 1); }";
/// A load: its name, a job's groups (waves of 64 threads; an RX 6650 XT holds 512), a thread's steps through memory,
/// the bytes it walks through, the operations for each step, and the jobs that make it [`ALONE`] ms. (A walk through
/// 1 MB stays in the card's cache and mostly waits, as most steps of a ray do.)
const LOADS: [(&str, u32, u32, u32, u32, u32); 4] = [
    ("much memory, half the threads", 240, 30, 64 << 20, 24, 60),
    ("the cache, half the threads", 240, 150, 1 << 20, 4, 60),
    ("the cache, a quarter of the threads", 120, 291, 1 << 20, 4, 60),
    ("only maths, half the threads", 240, 1, 1 << 20, 16700, 60),
];
/// How long each load is alone, ms.
const ALONE: f64 = 9.0;
/// The memory walked through.
const WALKED: u64 = 64 << 20;

/// How long a turn lasts, how much of its beginning is not counted, and how long the world stands before the first.
const TURN_US: u64 = 1_500_000;
const SETTLE_US: u64 = 400_000;
const FIRST_US: u64 = 8_000_000;
/// The turns of a round: none before each load.
const TURNS: usize = 2 * LOADS.len();

/// The load of turn `n` of a round.
fn load_of(turn: usize) -> Option<usize> {
    (turn % 2 == 1).then_some(turn / 2)
}

struct Probe {
    queue: ID3D12CommandQueue,
    lists: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList, ID3D12PipelineState)>,
    /// Two time stamps a load, where the processor reads them.
    stamps: *const u64,
    ticks_a_ms: f64,
    _kept: (ID3D12Resource, ID3D12Resource, ID3D12Resource, ID3D12QueryHeap, ID3D12RootSignature),
}

// SAFETY: D3D12 objects are free-threaded; the mapping lives as long as its buffer, kept here.
unsafe impl Send for Probe {}
// SAFETY: as above.
unsafe impl Sync for Probe {}

impl Probe {
    fn new(host: &crate::host::Host) -> windows::core::Result<Probe> {
        let device = &host.device;
        let none = windows::core::Error::empty;
        // SAFETY: plain D3D12 calls on objects of our own, which the probe keeps.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() })?;
            let root = crate::host::root_signature_from_params(
                device,
                &[
                    crate::host::root_param_constants(0, 1),
                    crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
                    crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
                ],
            )?;
            let memory = host.uav_buffer(crate::hostmem::Pool::Diagnostics, WALKED).ok_or_else(none)?;
            let out = host.uav_buffer(crate::hostmem::Pool::Diagnostics, 65536).ok_or_else(none)?;
            let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).ok_or_else(none)?;
            std::ptr::write_bytes(data, 0, 4096);
            let mut heap: Option<ID3D12QueryHeap> = None;
            let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * LOADS.len() as u32, NodeMask: 0 };
            device.CreateQueryHeap(&desc, &mut heap)?;
            let heap = heap.ok_or_else(none)?;
            let mut lists = Vec::new();
            for (k, &(_, groups, walk, reach, maths, jobs)) in LOADS.iter().enumerate() {
                let source = JOB.replace("WALK", &walk.to_string()).replace("MATHS", &maths.to_string()).replace("REACH", &format!("{}u", reach - 16));
                let code = crate::host::compile(&source, s!("main"), s!("cs_5_1")).map_err(|_| none())?;
                let pipeline: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    // (Borrowed: the description lets go of nothing.)
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })?;
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
                let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, &pipeline)?;
                let at = 2 * k as u32;
                l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at);
                l.SetComputeRootSignature(&root);
                l.SetComputeRootShaderResourceView(1, memory.GetGPUVirtualAddress());
                l.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
                let wait = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                for n in 0..jobs {
                    l.SetComputeRoot32BitConstant(0, n, 0);
                    l.Dispatch(groups, 1, 1);
                    l.ResourceBarrier(&[wait.clone()]);
                }
                l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at + 1);
                l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at, 2, &read, 8 * u64::from(at));
                l.Close()?;
                lists.push((allocator, l, pipeline));
            }
            let ticks_a_ms = queue.GetTimestampFrequency()? as f64 / 1e3;
            Ok(Probe { queue, lists, stamps: data.cast(), ticks_a_ms, _kept: (memory, out, read, heap, root) })
        }
    }

    /// Load `k` goes to the card, behind `behind` (a fence and its value).
    fn send(&self, k: usize, behind: Option<(&ID3D12Fence, u64)>) -> windows::core::Result<()> {
        // SAFETY: our queue and closed lists, a live fence whose value is signalled already.
        unsafe {
            if let Some((fence, value)) = behind {
                self.queue.Wait(fence, value)?;
            }
            self.queue.ExecuteCommandLists(&[Some(self.lists[k].1.cast()?)]);
        }
        Ok(())
    }

    /// How long load `k` took the last time it ended, in ms; `None` before that.
    fn took(&self, k: usize) -> Option<f64> {
        // SAFETY: two entries of the mapped buffer, written by the card, eight aligned bytes each.
        let [a, b] = [0, 1].map(|n| unsafe { self.stamps.add(2 * k + n).read_volatile() });
        (a != 0 && b > a).then(|| (b - a) as f64 / self.ticks_a_ms)
    }
}

/// A turn's sums: the frames' lengths in ms, and the load's while they ran.
#[derive(Default, Clone)]
struct Sums {
    frames: Vec<f64>,
    load: Vec<f64>,
    /// Frames presented after the card had ended the frame before.
    late: usize,
}

struct Round {
    /// The world since when, and the turn, since when.
    world: u64,
    began: u64,
    turn: usize,
    sums: Vec<Sums>,
    /// The value behind the frame before.
    before: u64,
}

static ROUND: Mutex<Round> = Mutex::new(Round { world: 0, began: 0, turn: 0, sums: Vec::new(), before: 0 });
/// Whether the probe is on: 0 not asked yet, 1 no, 2 yes. (A present reads it.)
static ON: AtomicU64 = AtomicU64::new(0);

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { f64::NAN } else { v.iter().sum::<f64>() / v.len() as f64 }
}

/// The value `part` of the way up `v`.
fn at(v: &[f64], part: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((v.len() as f64 * part) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(f64::NAN)
}

/// A round's lines: each load against the frames without one before and after it.
fn lines(sums: &[Sums]) -> Vec<String> {
    (0..LOADS.len())
        .map(|k| {
            let without: Vec<f64> = [2 * k, (2 * k + 2) % TURNS].iter().flat_map(|&n| sums[n].frames.iter().copied()).collect();
            let with = &sums[2 * k + 1];
            let (base, frame, alone) = (mean(&without), mean(&with.frames), ALONE);
            format!(
                "overlap probe: {alone:.0} ms, {}, beside the drawing: frame {base:.2} > {frame:.2} ms (+{:.2}), so {:.2} ms fitted in; \
                 95th {:.1} > {:.1}, 99th {:.1} > {:.1}; the load took {:.2} ms; {} and {} frames, {} and {} of them late",
                LOADS[k].0,
                frame - base,
                alone - (frame - base),
                at(&without, 0.95),
                at(&with.frames, 0.95),
                at(&without, 0.99),
                at(&with.frames, 0.99),
                mean(&with.load),
                without.len(),
                with.frames.len(),
                sums[2 * k].late + sums[(2 * k + 2) % TURNS].late,
                with.late,
            )
        })
        .collect()
}

/// A frame was presented `us` microseconds after the one before; its work ends at `end` (the graphics queue's fence
/// and the value signalled behind it).
pub(crate) fn presented(host: &crate::host::Host, us: u32, end: (&ID3D12Fence, u64)) {
    match ON.load(Relaxed) {
        1 => return,
        0 => {
            let on = std::env::var("LARP_OVERLAP_PROBE").is_ok_and(|v| v.trim() == "1");
            ON.store(if on { 2 } else { 1 }, Relaxed);
            if !on {
                return;
            }
            tracing::info!("overlap probe: on (LARP_OVERLAP_PROBE=1): a load of ours beside the world's drawing, in turns");
        }
        _ => {}
    }
    static PROBE: OnceLock<Option<Probe>> = OnceLock::new();
    let Some(probe) = PROBE.get_or_init(|| Probe::new(host).inspect_err(|e| tracing::warn!(error = %e, "overlap probe: not made")).ok()) else {
        return;
    };
    let now = crate::host::now_us();
    let mut r = ROUND.lock().unwrap_or_else(|e| e.into_inner());
    if !crate::frame::in_world() {
        *r = Round { world: 0, began: 0, turn: 0, sums: Vec::new(), before: 0 };
        return;
    }
    if r.world == 0 {
        r.world = now;
    }
    if now < r.world + FIRST_US {
        return;
    }
    if r.sums.is_empty() {
        (r.sums, r.began, r.turn) = (vec![Sums::default(); TURNS], now, 0);
    }
    let turn = r.turn;
    // SAFETY: a plain query of a live fence.
    let late = r.before != 0 && unsafe { end.0.GetCompletedValue() } >= r.before;
    r.before = end.1;
    if now >= r.began + SETTLE_US {
        r.sums[turn].frames.push(f64::from(us) / 1e3);
        r.sums[turn].late += usize::from(late);
        if let Some(ms) = load_of(turn).and_then(|k| probe.took(k)) {
            r.sums[turn].load.push(ms);
        }
    }
    if now >= r.began + TURN_US {
        (r.turn, r.began) = ((turn + 1) % TURNS, now);
        if r.turn == 0 {
            for line in lines(&r.sums) {
                tracing::info!("{line}");
            }
            r.sums = vec![Sums::default(); TURNS];
        }
    }
    if let Some(k) = load_of(r.turn)
        && let Err(e) = probe.send(k, Some(end))
    {
        tracing::warn!(error = %e, "overlap probe: a load was not sent; off");
        ON.store(1, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_load_is_set_against_the_frames_round_it() {
        assert_eq!((0..TURNS).map(load_of).collect::<Vec<_>>(), [None, Some(0), None, Some(1), None, Some(2), None, Some(3)]);
        let mut sums = vec![Sums { frames: vec![20.0; 10], ..Default::default() }; TURNS];
        sums[1] = Sums { frames: vec![21.0; 10], load: vec![5.0; 10], late: 3 };
        let text = lines(&sums);
        assert!(text[0].contains("9 ms, much memory") && text[0].contains("20.00 > 21.00 ms (+1.00), so 8.00 ms fitted in"), "{}", text[0]);
        assert!(text[3].contains("only maths") && text[3].contains("so 9.00 ms"), "{}", text[3]);
    }

    /// What the loads take alone, against [`ALONE`].
    #[test]
    #[ignore = "a measurement on the card"]
    fn the_loads_are_as_long_as_said() {
        let host = crate::host::host().expect("a device");
        let probe = Probe::new(host).unwrap();
        // SAFETY: a fence of the test's, waited for.
        let fence: ID3D12Fence = unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        let mut turn = 0;
        // (Some rounds first, for the card's clock.)
        for round in 0..14 {
            for k in 0..LOADS.len() {
                for _ in 0..4 {
                    probe.send(k, None).unwrap();
                }
                turn += 1;
                let began = std::time::Instant::now();
                // SAFETY: as above.
                unsafe {
                    probe.queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    host.device.GetDeviceRemovedReason().unwrap();
                }
                if round == 13 {
                    println!("load {k} ({}): {:.2} ms by its time stamps, {:.2} by the clock, of four in a row", LOADS[k].0, probe.took(k).unwrap(), began.elapsed().as_secs_f64() * 250.0);
                }
            }
        }
    }
}
