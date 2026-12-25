//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`), behind the functions here: heaps of [`BLOCK`]
//! bytes in two pools of the layer's, by what they may hold
//! (`d3d12ma/shim.cpp` has why the pools are the layer's and their heaps of
//! one size), and a piece taken back when the host destroys the texture
//! placed in it (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn larp_d3d12ma_create(
        device: *mut c_void,
        adapter: *mut c_void,
        block: u64,
        priority: u32,
        heaps: *mut *mut c_void,
    ) -> HRESULT;
    fn larp_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn larp_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn larp_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
    fn larp_d3d12ma_pools(heaps: *mut c_void, bytes: *mut u64);
    fn larp_d3d12ma_strict(on: i32);
    fn larp_d3d12ma_taken(heap: u64) -> u64;
    fn larp_d3d12ma_fill(texture: *mut c_void, taken: *mut u64, heap_size: *mut u64, heap: *mut u64);
}

std::thread_local! {
    /// The thread's textures are strict now ([`strictly`]).
    static STRICT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with the thread's textures placed only in free space of the heaps
/// there are, never in a heap made for them (`crate::mips` moving a
/// texture into a fuller heap); one that finds no room is not made.
pub(crate) fn strictly<R>(f: impl FnOnce() -> R) -> R {
    STRICT.with(|s| s.set(true));
    // SAFETY: a flag of the shim's, of this thread.
    unsafe { larp_d3d12ma_strict(1) };
    let r = f();
    // SAFETY: as above.
    unsafe { larp_d3d12ma_strict(0) };
    STRICT.with(|s| s.set(false));
    r
}

/// The heap `texture` (one of [`texture`]'s) lies in: the bytes its
/// textures take, its size and its identity; `None` for a texture with a
/// heap of its own.
pub(crate) fn fill(texture: &ID3D12Resource) -> Option<(u64, u64, u64)> {
    let (mut taken, mut size, mut heap) = (0u64, 0u64, 0u64);
    // SAFETY: a live texture; the out pointers are ours.
    unsafe { larp_d3d12ma_fill(texture.as_raw(), &mut taken, &mut size, &mut heap) };
    (size > 0).then_some((taken, size, heap))
}

/// The bytes textures take in the heap of identity `heap` ([`fill`]'s) now.
pub(crate) fn taken_in(heap: u64) -> u64 {
    // SAFETY: the identity is only looked up.
    unsafe { larp_d3d12ma_taken(heap) }
}

/// The size of a heap of the pools': textures of up to this are cut from
/// such heaps. 32 MB, half the allocator's own default: a heap goes back
/// only when it is empty, and on an 8 GB card the streamed textures' heaps
/// held 0.9 GB free of 1.9 GB as the title's demand moved through a drive
/// (best fit and the large textures apart: 0.35 GB; heaps of 16 MB held
/// more free, 0.42 to 0.54 GB, 2026-12-07).
pub(crate) const BLOCK: u64 = 32 << 20;

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator(*mut c_void);
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

static ALLOCATOR: OnceLock<Option<Allocator>> = OnceLock::new();

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    ALLOCATOR
        .get_or_init(|| {
            // SAFETY: plain queries and object creation; the allocator
            // holds the device and the adapter it is given.
            let made = unsafe {
                (|| -> windows::core::Result<Allocator> {
                    let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                        .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
                    let mut allocator = std::ptr::null_mut();
                    // Past the budget, the streamed textures' heaps go to the PC's memory first.
                    let priority = if crate::hostmem::kept_on_card(crate::hostmem::Pool::Textures) {
                        windows::Win32::Graphics::Direct3D12::D3D12_RESIDENCY_PRIORITY_LOW.0 as u32
                    } else {
                        0
                    };
                    larp_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), BLOCK, priority, &mut allocator)
                        .ok()?;
                    Ok(Allocator(allocator))
                })()
            };
            match made {
                Ok(allocator) => {
                    tracing::info!(
                        "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                         layer's pools, a heap made while the card's budget allows",
                        BLOCK >> 20
                    );
                    Some(allocator)
                }
                Err(e) => {
                    tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made");
                    None
                }
            }
        })
        .as_ref()
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::cardmem::may_grow(BLOCK);
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = unsafe {
        larp_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
        )
    };
    if made.is_err() || texture.is_null() {
        // Strict: no room in the heaps there are, as may be.
        if STRICT.with(std::cell::Cell::get) {
            return None;
        }
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some(unsafe { ID3D12Resource::from_raw(texture) })
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    // The allocator answers under a lock every placing takes too, and the submitting thread waited
    // for it (2% of its time, 2026-12-23): what it said last holds for half a millisecond.
    static ASKED_US: AtomicU64 = AtomicU64::new(0);
    static LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    const HOLDS_US: u64 = 500;
    let now = crate::host::now_us();
    let asked = ASKED_US.load(Ordering::Acquire);
    if asked != 0
        && (now.saturating_sub(asked) < HOLDS_US
            || ASKED_US.compare_exchange(asked, now, Ordering::AcqRel, Ordering::Relaxed).is_err())
    {
        return Some(LAST.each_ref().map(|n| n.load(Ordering::Relaxed)));
    }
    let [heaps, taken] = bytes_now()?;
    LAST[0].store(heaps, Ordering::Relaxed);
    LAST[1].store(taken, Ordering::Relaxed);
    ASKED_US.store(now.max(1), Ordering::Release);
    Some([heaps, taken])
}

/// [`bytes`] as they are now: for what a heap is made or not by.
pub(crate) fn bytes_now() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { larp_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// For the memory line: what each pool's heaps have free, and its bytes.
pub(crate) fn pools_line() -> String {
    let Some(Some(allocator)) = ALLOCATOR.get() else { return String::new() };
    let mut b = [0u64; 8];
    // SAFETY: the allocator is live for the run; eight words of ours.
    unsafe { larp_d3d12ma_pools(allocator.0, b.as_mut_ptr()) };
    let of = |i: usize| format!("{} of {} MB", b[2 * i].saturating_sub(b[2 * i + 1]) >> 20, b[2 * i] >> 20);
    format!("streamed textures' heaps free: on 4 KiB {}, medium {}, large {}, targets {}", of(2), of(0), of(3), of(1))
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        larp_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        larp_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}
