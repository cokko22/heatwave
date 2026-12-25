//! One heap for the depth textures the title lays over the same memory.
//!
//! The title keeps its lights' shadow maps in 104 slots (2026-12-22), and
//! makes three texture objects at each slot's address at start: a 2D one for
//! a spot light, one of three slices and a cube of six, of which a light
//! uses one. On the console they are the same memory. Committed on the host
//! they were 316 textures of 232 MB, two of three never holding anything
//! the title could still read: a write to one ends the others' contents
//! there. So the host copies of such objects are placed at the start of one
//! heap, as large as the largest needs.
//!
//! Only objects that start at the same address share: these cannot be in
//! use at once, whatever their sizes. One that starts inside another's
//! range keeps memory of its own, as does one with no other at its address.
//!
//! What a placed depth texture holds when a light takes it is what another
//! of the slot left there; the title clears a map before it draws one (it
//! must on the console as well). An entry that takes one into use with no
//! wait is made to wait for the work before it (`crate::barriers`).
//!
//! `LARP_SHADOW_SLOTS=0`: each has memory of its own, as before.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

#[derive(Default)]
struct Slot {
    /// The title's objects at the address, with their host description.
    members: Vec<(usize, D3D12_RESOURCE_DESC)>,
    /// The heap their host copies are placed in and its bytes, once one was
    /// asked for. A copy placed there holds it too (`crate::poolheap::hold`).
    heap: Option<(ID3D12Heap, u64)>,
    /// The same for their colour twins ([`twin_heap`]).
    twins: Option<(ID3D12Heap, u64)>,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Slot {}

static SLOTS: Mutex<BTreeMap<usize, Slot>> = Mutex::new(BTreeMap::new());

/// Host copies placed since the start, and the bytes of those copies.
static PLACED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn slots() -> std::sync::MutexGuard<'static, BTreeMap<usize, Slot>> {
    SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_SHADOW_SLOTS").as_deref().map(str::trim) != Ok("0");
        tracing::info!(on, "shadow maps: the depth textures at one address share a heap (LARP_SHADOW_SLOTS=0 off)");
        on
    })
}

/// Whether a host copy of `desc` may share: 16-bit depth of one plane, 2D,
/// one mip and one sample: the title's shadow maps.
fn fits(desc: &D3D12_RESOURCE_DESC) -> bool {
    const R16_TYPELESS: i32 = 53;
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)
        && desc.Format.0 == R16_TYPELESS
        && desc.MipLevels == 1
        && desc.SampleDesc.Count == 1
}

/// The title made depth texture `object`, of host description `desc`, at
/// `address`, outside its alias pool.
pub(crate) fn member(object: usize, address: usize, desc: D3D12_RESOURCE_DESC) {
    if fits(&desc) && on() && crate::regions::pool_range_of(address).is_none() {
        slots().entry(address).or_default().members.push((object, desc));
    }
}

/// `object` at `address` ended. The slot's heap goes with its last object
/// (and the last host copy still placed there).
pub(crate) fn gone(object: usize, address: usize) {
    let ended = {
        let mut slots = slots();
        let Some(slot) = slots.get_mut(&address) else { return };
        slot.members.retain(|m| m.0 != object);
        if slot.members.is_empty() { slots.remove(&address) } else { None }
    };
    // Out of the lock: the host's release of the heap.
    drop(ended);
}

/// The heap to place the host copy, of description `desc`, of the texture at
/// `address` in, at its start; `None`: it is given memory of its own.
pub(crate) fn heap(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    if !fits(desc) {
        return None;
    }
    let device = &crate::host::host()?.device;
    let bytes = |d: &D3D12_RESOURCE_DESC| {
        // SAFETY: a plain query on a live device.
        let info = unsafe { device.GetResourceAllocationInfo(0, &[*d]) };
        (info.SizeInBytes != u64::MAX && info.Alignment <= PLACEMENT).then_some(info.SizeInBytes)
    };
    let mut slots = slots();
    let slot = slots.get_mut(&address)?;
    let own = bytes(desc)?;
    if slot.heap.is_none() {
        if slot.members.len() < 2 {
            return None;
        }
        let size = slot.members.iter().filter_map(|m| bytes(&m.1)).max()?.next_multiple_of(PLACEMENT);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: size,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES,
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let made = unsafe { device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(error = ?made.err(), size, "shadow maps: no heap for the textures at one address: each gets memory of its own");
            return None;
        };
        crate::hostmem::heap(crate::hostmem::Pool::Textures, &heap);
        crate::host::name(&heap, || format!("the shadow maps at {address:#x}"));
        slot.heap = Some((heap, size));
    }
    let (heap, size) = slot.heap.as_ref()?;
    // (One made at the address after the heap may be larger.)
    if own > *size {
        return None;
    }
    PLACED[0].fetch_add(1, Relaxed);
    PLACED[1].fetch_add(own, Relaxed);
    Some((heap.clone(), 0))
}

/// The heap to place the colour twin (`crate::resource::Twin`), of description
/// `desc`, of the texture at `address` in, at its start; `None`: it is given
/// memory of its own. A twin holds something only while its texture is in the
/// unordered access layout, which only one of the textures at an address can
/// be at once, as they are one memory on the console: each twin is given what
/// its texture holds on the way in, behind an aliasing barrier.
/// `LARP_TWIN_SLOTS=0`: each has memory of its own.
pub(crate) fn twin_heap(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<ID3D12Heap> {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_TWIN_SLOTS").as_deref().map(str::trim) != Ok("0"));
    if !*ON || !on() {
        return None;
    }
    let device = &crate::host::host()?.device;
    let bytes = |d: &D3D12_RESOURCE_DESC| {
        // SAFETY: a plain query on a live device.
        let info = unsafe { device.GetResourceAllocationInfo(0, &[*d]) };
        (info.SizeInBytes != u64::MAX && info.Alignment <= PLACEMENT).then_some(info.SizeInBytes)
    };
    let mut slots = slots();
    let slot = slots.get_mut(&address)?;
    let own = bytes(desc)?;
    if slot.twins.is_none() {
        if slot.members.len() < 2 {
            return None;
        }
        let of = |m: &D3D12_RESOURCE_DESC| D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ..*m };
        let size = slot.members.iter().filter_map(|m| bytes(&of(&m.1))).max()?.next_multiple_of(PLACEMENT);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: size,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        unsafe { device.CreateHeap(&desc, &mut heap) }.ok()?;
        let heap = heap?;
        crate::hostmem::heap(crate::hostmem::Pool::Textures, &heap);
        crate::host::name(&heap, || format!("the shadow maps' twins at {address:#x}"));
        slot.twins = Some((heap, size));
    }
    let (heap, size) = slot.twins.as_ref()?;
    if own > *size {
        return None;
    }
    TWINS[0].fetch_add(1, Relaxed);
    TWINS[1].fetch_add(own, Relaxed);
    Some(heap.clone())
}

/// Twins placed since the start, and their bytes.
static TWINS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// What a texture of one sample is placed on.
const PLACEMENT: u64 = 64 << 10;

/// For the memory lines: the slots' heaps, and what was placed in them.
pub(crate) fn line() -> String {
    let (heaps, bytes) = slots().values().filter_map(|s| s.heap.as_ref()).fold((0, 0), |(n, b), h| (n + 1, b + h.1));
    let twins: u64 = slots().values().filter_map(|s| s.twins.as_ref()).map(|t| t.1).sum();
    format!(
        "shadow maps sharing memory: {heaps} heaps, {} MB; host copies placed there since the start {} ({} MB had each its own); their twins {} in {} MB ({} MB had each its own)",
        bytes >> 20,
        PLACED[0].load(Relaxed),
        PLACED[1].load(Relaxed) >> 20,
        TWINS[0].load(Relaxed),
        twins >> 20,
        TWINS[1].load(Relaxed) >> 20
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};

    fn map(side: u32, slices: u16) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: side.into(),
            Height: side,
            DepthOrArraySize: slices,
            MipLevels: 1,
            Format: DXGI_FORMAT(53),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ..Default::default()
        }
    }

    #[test]
    fn only_shadow_maps_share() {
        assert!(fits(&map(512, 1)) && fits(&map(128, 6)));
        assert!(!fits(&D3D12_RESOURCE_DESC { Format: DXGI_FORMAT(39), ..map(512, 1) }));
        assert!(!fits(&D3D12_RESOURCE_DESC { MipLevels: 2, ..map(512, 1) }));
        assert!(!fits(&D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..map(512, 1) }));
    }

    #[test]
    fn a_slot_ends_with_its_last_object() {
        const AT: usize = 0x7001_0000;
        member(1, AT, map(512, 1));
        member(2, AT, map(256, 3));
        member(3, AT + 0x1_0000, map(128, 6));
        let count = |at| slots().get(&at).map_or(0, |s| s.members.len());
        assert_eq!((count(AT), count(AT + 0x1_0000)), (2, 1));
        gone(3, AT);
        gone(1, AT);
        assert_eq!(count(AT), 1);
        gone(2, AT);
        gone(3, AT + 0x1_0000);
        assert!(!slots().contains_key(&AT) && !slots().contains_key(&(AT + 0x1_0000)));
    }

    /// Twins of two shapes in one heap, given their contents in turn many times in one list, each
    /// read back before the other takes the memory: every texel is the one written.
    #[test]
    #[ignore = "needs a card"]
    fn twins_of_one_heap_hold_what_they_are_given_in_turn() {
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC as Samples;
        use windows::core::Interface;
        const ROUNDS: usize = 60;
        let device = &crate::host::host().expect("a device").device;
        let shapes = [map(512, 1), map(512, 3), map(256, 6)].map(|d| D3D12_RESOURCE_DESC {
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..d
        });
        // SAFETY: plain use of objects this test makes and keeps until the fence is met.
        unsafe {
            let size = shapes.iter().map(|d| device.GetResourceAllocationInfo(0, &[*d]).SizeInBytes).max().unwrap();
            let mut heap: Option<ID3D12Heap> = None;
            let of = D3D12_HEAP_DESC {
                SizeInBytes: size.next_multiple_of(PLACEMENT),
                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                Alignment: 0,
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
            };
            device.CreateHeap(&of, &mut heap).unwrap();
            let heap = heap.unwrap();
            let twins = shapes.map(|d| {
                let mut t: Option<ID3D12Resource> = None;
                device.CreatePlacedResource(&heap, 0, &d, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, None, &mut t).unwrap();
                t.unwrap()
            });
            // Each round's rows and bytes, one after the other in one buffer each way.
            let mut parts = Vec::new();
            let mut total = 0u64;
            for round in 0..ROUNDS {
                let d = &shapes[round % 3];
                let slices = usize::from(d.DepthOrArraySize);
                let mut rows = vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); slices];
                let mut bytes = 0;
                device.GetCopyableFootprints(d, 0, slices as u32, total, Some(rows.as_mut_ptr()), None, None, Some(&mut bytes));
                total = (total + bytes).next_multiple_of(PLACEMENT);
                parts.push(rows);
            }
            let buffer = |kind, state| {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: total,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: Samples { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                let mut b: Option<ID3D12Resource> = None;
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut b).unwrap();
                let b = b.unwrap();
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).unwrap();
                (b, std::slice::from_raw_parts_mut(at.cast::<u16>(), total as usize / 2))
            };
            let (up, written) = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let (back, read) = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let mut x = 0x9e37_79b9u32;
            for w in written.iter_mut() {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *w = x as u16;
            }
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            let to = |t: &ID3D12Resource, before, after| {
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(t),
                            Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                            StateBefore: before,
                            StateAfter: after,
                        }),
                    },
                    ..Default::default()
                }]);
            };
            for (round, rows) in parts.iter().enumerate() {
                let t = &twins[round % 3];
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Aliasing: std::mem::ManuallyDrop::new(D3D12_RESOURCE_ALIASING_BARRIER {
                            pResourceBefore: std::mem::ManuallyDrop::new(None),
                            pResourceAfter: std::mem::transmute_copy(t),
                        }),
                    },
                    ..Default::default()
                }]);
                to(t, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_DEST);
                let texel = |i: usize| D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(t),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: i as u32 },
                };
                let placed = |b: &ID3D12Resource, f: D3D12_PLACED_SUBRESOURCE_FOOTPRINT| D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(b),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: f },
                };
                for (i, f) in rows.iter().enumerate() {
                    list.CopyTextureRegion(&texel(i), 0, 0, 0, &placed(&up, *f), None);
                }
                to(t, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE);
                for (i, f) in rows.iter().enumerate() {
                    list.CopyTextureRegion(&placed(&back, *f), 0, 0, 0, &texel(i), None);
                }
                to(t, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            }
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            while fence.GetCompletedValue() < 1 {
                std::thread::yield_now();
            }
            device.GetDeviceRemovedReason().unwrap();
            let (mut texels, mut wrong) = (0u64, 0u64);
            for f in parts.iter().flatten() {
                for y in 0..f.Footprint.Height as usize {
                    let row = f.Offset as usize / 2 + y * f.Footprint.RowPitch as usize / 2;
                    let row = row..row + f.Footprint.Width as usize;
                    texels += row.len() as u64;
                    wrong += written[row.clone()].iter().zip(&read[row]).filter(|(a, b)| a != b).count() as u64;
                }
            }
            println!("{texels} texels, {wrong} wrong; one heap of {} KB", size >> 10);
            assert_eq!(wrong, 0);
        }
    }
}
