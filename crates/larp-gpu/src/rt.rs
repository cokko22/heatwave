//! Host ray-tracing structures, the only ones the title's structures are made as.
//!
//! The title builds its structures through `XboxBvhBuilder.dll` ([`crate::bvh`] hooks the
//! calls). The DLL's prebuild, build, rehydrate and copy are not called: the prebuild is
//! answered with the host device's, and each other call is recorded on the host list of the
//! title's list as host D3D12 work in its place:
//!
//! - **prebuild** ([`prebuild`]): the host's sizes of the same inputs, translated as the build
//!   translates them ([`header`], [`describe`]: levels, counts, formats, flags, which buffers
//!   are present; no buffer is read, as D3D12's prebuild reads none). Every size the title has
//!   for a structure and its scratch comes from this call, so its arena, budget and caps count
//!   the host's bytes. Inputs the layer does not build by their description (procedural, a
//!   format or layout it does not take) are answered 0, the title's own word for no
//!   structure: it allocates and builds nothing for them;
//! - **build**: a bottom level from the call's geometry descriptions (vertex and index
//!   buffers from their host copies, each geometry's 3x4 transform as the title's bytes at the
//!   call ([`Job::transforms`]); the console's packed index format 53, as 16-bit indices, and
//!   its quantised vertex format 16 decoded by passes of ours first), a top level from its
//!   instance descriptions with every prebuilt bottom level's title address replaced by its
//!   host structure's (a pass of ours; an instance naming no host structure gets mask 0 and no
//!   structure, and is counted). An update needs the structure it updates; without one it is
//!   a full build, counted. Its scratch is the range of the title's scratch buffer the call
//!   names ([`title_scratch`]);
//! - **rehydrate**: a full build from the call's geometry descriptions (the build does not
//!   read the dehydrated bytes; diagnostics builds count their leaves' opaque bits), with
//!   scratch of the layer's own (the title gives a rehydrate none);
//! - **copy**: a clone of the source's host structure, or a compaction of it (below).
//!
//! **The title's structure memory is the layer's buffers.** Every block of it the title asks
//! for (`xmem_alloc_wc_256_or_break`: its arena's block, each top level's, the cube's and the
//! quad's) is a host buffer in the structures' state (reserved, below), and the title is
//! given its card address ([`block`]); the title's own allocator hands out ranges of the
//! arena's block as offsets from that address. So a structure the title allocates is named
//! by its card address: a build's or a copy's destination is used as it is, inside the block
//! it lies in, and an update is in place. A build or copy is refused, and counted, when the host's size is
//! larger than the range the title gave it (the arena's size entry for a range it handed out,
//! the block's size for a block) or when the address is in no such range ([`range_at`]). The
//! title's free (`xmem_free_bvh`, [`freed`]) of an arena range ends the layer's record of the
//! structure there and lets the arena have it back; of a block, releases the buffer once the
//! submissions in flight have run, and every record in it ends. The title's order (the fills
//! it waits before a free, its barriers) keeps a range from being written while a list that
//! reads what was there may run, as on the console.
//!
//! **Prebuilt structures** (a rehydrate's: the console builder's output inside a drawable's
//! streamed resource) are the one kind named by a title address, an address of streamed
//! memory. Each lies in a range on 256 bytes of a buffer of the layer's that several share
//! ([`Slab`], [`Lease`]); a rehydrate at a mapped address builds into the same range when it
//! is large enough, else into a new one. One ends when the streamed memory its address lies
//! in is taken back ([`released`]), as on the console, where it is bytes of that memory; its
//! range is free again once no top level built while it was alive can name it ([`Lease`]).
//! No buffer of the layer's that holds structures has a card range that meets streamed
//! memory's address range ([`structure_buffer`]), so a name is one kind or the other.
//!
//! The layer's record of a structure ([`Structure`], [`MAP`], by its name) says what it built
//! there: its level and flags (an update and a compaction need them), where the card writes
//! its compacted size, its copy of positions, and the buffer it lies in (held by the lists that
//! use it). Lifetime: a buffer is released only when the title frees it (a block) or its last
//! range goes (a slab), and no top level built from it and no list that used it (until that
//! list is reset) holds it. A top level holds the buffers its bottom levels lie in ([`Holds`]):
//! the arena's block and the slabs.
//!
//! Translated programs that query a structure view (`larp_shader::emit::sites`) are bound
//! the host top level of the view's address ([`structure`]), or an empty top level of ours
//! when none was built there.
//!
//! The title's compacted-size asks are answered from the host structure's own post-build
//! information (emitted into a layer buffer at the build, copied into the title's destination
//! on the same list, which the layer puts back into title memory after the submission), and a
//! compaction copy compacts the host structure to the size in that layer buffer. Without host
//! ray tracing ([`ready`]: no hooks, or a device below tier 1.1) the calls make nothing, the
//! prebuild is the console library's own and the title's memory functions run as they were
//! ([`crate::bvh`]).
//!
//! Each host bottom level also has a copy of its triangles' positions in one pool buffer
//! ([`Range`]), written by a pass of ours ([`TRIANGLES`]) from the inputs its build reads, and
//! each host top level an array of one dword an instance: the pool offset of the copy of the
//! bottom level the instance names, or [`NONE`]. A replacement shader that declares them
//! (`shader_replace`, `positions` in its `.views`) reads both through root UAVs
//! ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
//!
//! **Memory where it is used.** The blocks of the title's structure memory and the positions'
//! pool are named by addresses that must not change, and are used in a small part of their
//! size: each is a reserved buffer whose memory is mapped chunk by chunk where it is used
//! (`crate::sparse`), made whole where that cannot be. What names bytes of one holds the span
//! of those bytes for as long as it does, so a chunk is not unmapped under it: a structure's
//! record ([`Structure`]), the top levels built over it ([`Holds`]), every list that builds into
//! it, copies from or into it, or binds a top level (the list's holds, until its reset), and a
//! view-heap slot that shows a top level ([`Shown`]); a range of the pool, which its holders
//! hold ([`Range`]). A list recorded before a fill's builds and run behind them traces
//! structures it holds no span of ([`structure`] binds the record of the build before): such a
//! list is of the frame of that fill, and the title gives a structure's memory back two fills
//! after its last request at the earliest,
//! so by then it has been submitted, and an unmapping goes behind everything
//! submitted. A chunk mapped again holds anything: every taker writes its bytes before anything
//! reads them (a build, a structure copy, the passes that write a copy of positions or an
//! instance array).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR, s};

use crate::askwhy::{Ask, Who};
use crate::host::{HostList, host, transition};
use crate::sparse::{Class, Span, Sparse};

/// The pool's size, `LARP_RT_POSITIONS_MB` (MiB, 1 to 4095: a pool offset is a dword),
/// default [`POOL_MB`]. The triangles alive are not known before a run counts them; the report
/// says the pool's most used.
fn pool_bytes() -> u64 {
    let mb = std::env::var("LARP_RT_POSITIONS_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| (1..4096).contains(&mb))
        .unwrap_or(POOL_MB);
    mb << 20
}

/// [`pool_bytes`] by default. Not measured: the triangles alive (a copy is at most 36 bytes
/// a triangle). Host structures were 144.1 MB in one run and 229.4 MB in another.
const POOL_MB: u64 = 512;

/// The pool's chunk where it is a reserved buffer ([`Sparse`]): its ranges are taken first fit
/// ([`Runs`]), so what is in use lies low, and a chunk of several tiles is mapped in one go.
const POOL_CHUNK: u64 = 1 << 20;

/// A chunk of a block of the title's structure memory where it is a reserved buffer: one tile
/// (where the title's allocators put a structure in a block was not read).
const BLOCK_CHUNK: u64 = 64 << 10;

/// The root UAV `u<SLOT_POOL> space1` of a replacement that declares positions: the pool
/// ([`Range`]), read only. (254 until 2026-12-25, when a copy was 36 bytes a triangle throughout: a
/// container made for that binds a slot nobody declares and is refused, not misread.)
pub(crate) const SLOT_POOL: u8 = 255;
/// The root UAV `u<SLOT_INSTANCES + k> space1`: the instance array of the top level bound at
/// `t<SLOT_RTAS + k>` (in the pool, read only), beside the structure view `k`.
pub(crate) const SLOT_INSTANCES: u8 = larp_shader::emit::sites::SLOT_RTAS;

/// The structure view whose instance array root UAV `slot` is.
pub(crate) fn instances_view(slot: u8) -> Option<usize> {
    let k = slot.checked_sub(SLOT_INSTANCES)?;
    (k < larp_shader::emit::sites::RTAS_VIEWS).then_some(usize::from(k))
}

/// Whether root UAV `slot` is one of the positions' ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
pub(crate) fn is_positions_slot(slot: u8) -> bool {
    slot == SLOT_POOL || instances_view(slot).is_some()
}

/// An instance array's dword for an instance whose bottom level has no copy.
const NONE: u32 = u32::MAX;

/// What the host side needs, made once: the device's ray-tracing interface, our passes,
/// the empty top level and the counters' buffer.
struct Ready {
    device: ID3D12Device5,
    decode: Pass,
    positions: Pass,
    /// The empty top level (built and run before anything could bind it),
    /// and its cached GPU virtual address.
    empty: ID3D12Resource,
    empty_gpu: u64,
    /// The sites' counters (`larp_shader::emit::sites::RT_COUNTS` dwords): written by shaders, read
    /// here, plus its cached GPU address.
    counts: ID3D12Resource,
    counts_gpu: u64,
    #[cfg(feature = "diagnostics")]
    counts_data: usize,
    /// The instance misses ([`INSTANCES`]): a dword in memory the processor reads in every build, with its
    /// addresses. Apart from `counts`, which lies on the card in a normal build: it is written for a miss only.
    misses: ID3D12Resource,
    misses_gpu: u64,
    misses_data: usize,
    copies: Copies,
}

/// The positions' pool and passes.
struct Copies {
    /// The pool, held for the process's life (the passes and binds use `gpu`): a reserved
    /// buffer mapped where its ranges lie ([`Range`]), or one made whole.
    _pool: ID3D12Resource,
    gpu: u64,
    /// Our pass that writes a bottom level's copy ([`TRIANGLES`]).
    triangles: Pass,
    /// Our pass that copies a range of the pool to another ([`COPY`]).
    copy: Pass,
    /// [`INSTANCES`], which also writes the instance array.
    instances: Pass,
}

// SAFETY: D3D12 objects are free-threaded; `counts_data` is a persistent mapping only read.
unsafe impl Send for Ready {}
// SAFETY: as above.
unsafe impl Sync for Ready {}

static READY: OnceLock<Option<Ready>> = OnceLock::new();

/// [`Ready`], made at the first ask (from a builder hook, the prebuild's or the structure
/// memory's detour: no lock of the layer is held there, and making it runs a list of ours);
/// `None` without the builder's hooks or below ray-tracing tier 1.1.
fn ready() -> Option<&'static Ready> {
    if !crate::bvh::hooked() {
        return None;
    }
    READY
        .get_or_init(|| {
            let r = make_ready();
            if r.is_none() {
                tracing::warn!(
                    "host ray tracing: off, the title's build, rehydrate and copy calls make no structures, and the \
                     dispatches of the programs translated with host queries are dropped"
                );
            }
            r
        })
        .as_ref()
}

/// [`Ready`] made now, if the builder is hooked and it was not (`crate::slow::warm`).
pub(crate) fn warm() {
    ready();
}

/// [`Ready`] if it is made, without making it.
fn made() -> Option<&'static Ready> {
    READY.get().and_then(Option::as_ref)
}

fn make_ready() -> Option<Ready> {
    let _zone = larp_tracy::zone!("ray tracing: set-up");
    let host = host()?;
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    let tier = if asked.is_ok() {
        options.RaytracingTier.0
    } else {
        0
    };
    TIER.store(tier as u64, Ordering::Relaxed);
    tracing::info!(
        tier = format_args!("{}.{}", tier / 10, tier % 10),
        "host ray tracing: the device's ray-tracing tier"
    );
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        tracing::warn!(
            "host ray tracing: needs tier 1.1 (inline ray queries, the tier-1.1 vertex formats)"
        );
        return None;
    }
    let device = host.device.cast::<ID3D12Device5>().ok()?;
    let decode = pass(&host.device, "packed indices", DECODE, &DECODE_ROOT)?;
    let positions = pass(&host.device, "quantised positions", POSITIONS, &DECODE_ROOT)?;
    let size = pool_bytes();
    let Some(copies) = make_copies(&host.device, size) else {
        tracing::warn!(
            mb = size >> 20,
            "host ray tracing: the positions' pool or passes could not be made (its size: LARP_RT_POSITIONS_MB)"
        );
        return None;
    };
    tracing::info!(mb = size >> 20, "host ray tracing: on, the triangles' positions are copied into a pool");
    #[cfg(feature = "diagnostics")]
    let (counts, counts_data) = match counts_heap_for(true) {
        CountsHeap::CpuShared => {
            let (counts, data) = host.shared_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?;
            // SAFETY: the mapping of a buffer of that many bytes.
            unsafe { std::ptr::write_bytes(data, 0, COUNTS_BYTES as usize) };
            (counts, data as usize)
        }
        CountsHeap::DeviceLocal => unreachable!(),
    };
    #[cfg(not(feature = "diagnostics"))]
    let counts = match counts_heap_for(false) {
        CountsHeap::DeviceLocal => host.uav_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?,
        CountsHeap::CpuShared => unreachable!(),
    };
    crate::host::name(&counts, || "host ray tracing counts".into());
    let (misses, misses_data) = host.shared_buffer(crate::hostmem::Pool::RayTracing, MISSES_BYTES)?;
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(misses_data, 0, MISSES_BYTES as usize) };
    crate::host::name(&misses, || "host ray tracing: instances with no structure".into());
    let empty = make_empty(host, &device)?;
    // SAFETY: live buffers owned by `Ready` for the process lifetime.
    let empty_gpu = unsafe { empty.GetGPUVirtualAddress() };
    let counts_gpu = unsafe { counts.GetGPUVirtualAddress() };
    // SAFETY: as above.
    let misses_gpu = unsafe { misses.GetGPUVirtualAddress() };
    Some(Ready {
        device,
        decode,
        positions,
        empty,
        empty_gpu,
        counts,
        counts_gpu,
        #[cfg(feature = "diagnostics")]
        counts_data,
        misses,
        misses_gpu,
        misses_data: misses_data as usize,
        copies,
    })
}

/// The pool (in unordered access for good: it is written on some lists and read on others,
/// on both queues, and no list knows at its recording what state another left it in; a buffer
/// is promoted to it from the common state at its first use in a list) and its passes. The
/// pool is a reserved buffer ([`Sparse`], chunks of [`POOL_CHUNK`]): a run uses what its
/// triangles need of it, and its offsets stay where they are. Where one cannot be made it is
/// made whole.
fn make_copies(device: &ID3D12Device, size: u64) -> Option<Copies> {
    let triangles = pass(device, "triangle positions", TRIANGLES, &TRIANGLES_ROOT)?;
    let copy = pass(device, "copies of positions", COPY, &COPY_ROOT)?;
    let instances = pass(
        device,
        "instances with their copies",
        INSTANCES,
        &INSTANCES_ROOT,
    )?;
    const WHAT: &str = "ray tracing positions' pool";
    let sparse = Sparse::new(
        size,
        POOL_CHUNK,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        Class::Positions,
    );
    let pool = match &sparse {
        Some(s) => {
            crate::host::note_buffer(WHAT, s.resource(), size);
            s.resource().clone()
        }
        None => {
            crate::sparse::whole(Class::Positions);
            buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, WHAT)?
        }
    };
    crate::host::name(&pool, || "host ray tracing: the positions' pool".into());
    // SAFETY: a live buffer.
    let gpu = unsafe { pool.GetGPUVirtualAddress() };
    *ranges() = Some(Pool::new(size, sparse));
    Some(Copies {
        _pool: pool,
        gpu,
        triangles,
        copy,
        instances,
    })
}

/// Bytes of the instance misses' buffer, of which the first dword counts.
const MISSES_BYTES: u64 = 256;

/// The first dwords of the counts buffer: the sites' counters, a dword not used, then the
/// samples of the committed hits (`larp_shader::emit::sites::SAMPLES_AT`).
const COUNT_DWORDS: u32 = larp_shader::emit::sites::SAMPLES_AT + larp_shader::emit::sites::SAMPLES;

/// The counts buffer has [`POSITION_COUNTS`] dwords from here: what a
/// replacement that reads positions counts (`shaders/replace/README.md`, "Ray tracing"): per
/// block b (0 to 3) at 3b lanes at the block's position test, lanes with positions, normals of
/// length 0; at 12 lanes at the facing test, lanes passing it. The replacement writes them at
/// byte 4 x this (34000), which its sources state (`RT_COUNTS_AT`); the dwords between
/// [`COUNT_DWORDS`] and it are unused.
pub(crate) const POSITION_COUNTS_AT: u32 = 34000 / 4;
const POSITION_COUNTS: u32 = 16;
const _: () = assert!(COUNT_DWORDS <= POSITION_COUNTS_AT);

/// Dwords of the counts buffer.
const COUNTS_DWORDS: u32 = POSITION_COUNTS_AT + POSITION_COUNTS;

/// Byte size of the counts buffer (`u252`).
const COUNTS_BYTES: u64 = (COUNTS_DWORDS as u64) * 4;

/// Heap selection for `Ready::counts` (`u252`).
///
/// Only `diagnostics` builds read `counts_data` on the CPU (every 5 s). Non-diagnostics
/// builds bind `counts` exclusively as a GPU root UAV, so allocating it in device-local
/// `DEFAULT` VRAM avoids PCIe L0 atomic serialization when full-screen RT replacement
/// shaders (6 V-buffer passes) and `INSTANCES` execute `InterlockedAdd` on `u252`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CountsHeap {
    DeviceLocal,
    CpuShared,
}

const fn counts_heap_for(diagnostics: bool) -> CountsHeap {
    if diagnostics {
        CountsHeap::CpuShared
    } else {
        CountsHeap::DeviceLocal
    }
}

// ---- the pool ----

/// A range of the pool: a bottom level's copy of its triangles' positions, or a top level's
/// instance array. Its bytes go back to the pool when the last holder lets it go: the host
/// structure it belongs to, the top levels built while it was alive, and each list that wrote
/// or bound it (until that list is reset), as for a structure's buffer. Those are every list
/// that names its bytes (a pass that writes it, a copy from or into it, a bind of the top level
/// whose array it is or whose instances' copies it holds), so the range holds the span of its
/// bytes in a reserved pool ([`Span`]): they are mapped while it lives. A pass writes a copy or
/// an array before anything reads it, so a chunk mapped anew holds nothing that is read.
///
/// A copy: dword 0 the geometries G, dwords 1 to G the first triangle of each geometry, dword
/// G + 1 the triangles, then a dword a geometry, where its data starts in the copy, bit 0 set where
/// its triangles share vertices ([`Layout`]); the vertices' float3 are those after the geometry's
/// Transform3x4 (the bottom level's space). An
/// array: one dword an instance, in the top level's instance order: the pool offset of the
/// copy of the bottom level the instance names, or [`NONE`].
pub(crate) struct Range {
    at: u64,
    len: u64,
    /// A copy's triangles; 0 for an array.
    triangles: u64,
    array: bool,
    /// Its bytes' memory in a reserved pool ([`allocate`]); `None` in a whole one.
    span: Option<Span>,
}

impl Drop for Range {
    fn drop(&mut self) {
        if let Some(p) = ranges().as_mut() {
            p.give(self);
        }
    }
}

/// Free runs of a range of bytes, taken first fit: offset to length, none touching another. The
/// positions' pool ([`Pool`]) and each buffer of the prebuilt structures ([`Slab`]) are one.
struct Runs(BTreeMap<u64, u64>);

impl Runs {
    /// `len` bytes, all free.
    fn new(len: u64) -> Runs {
        Runs(BTreeMap::from([(0, len)]))
    }

    /// The first free run of `len` bytes.
    fn take(&mut self, len: u64) -> Option<u64> {
        let (&at, &free) = self.0.iter().find(|e| *e.1 >= len)?;
        self.0.remove(&at);
        if free > len {
            self.0.insert(at + len, free - len);
        }
        Some(at)
    }

    /// `len` bytes at `at` free again, joined with the free runs beside them.
    fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut n) = (at, len);
        if let Some((&before, &l)) = self.0.range(..at).next_back()
            && before + l == at
        {
            self.0.remove(&before);
            from = before;
            n += l;
        }
        if let Some(l) = self.0.remove(&(at + len)) {
            n += l;
        }
        self.0.insert(from, n);
    }
}

/// The pool's ranges: free ones by offset, and what is in use (for the report).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
struct Pool {
    size: u64,
    /// The pool's buffer where it is reserved.
    sparse: Option<Arc<Sparse>>,
    free: Runs,
    used: u64,
    most: u64,
    copies: u64,
    copy_bytes: u64,
    triangles: u64,
    arrays: u64,
    array_bytes: u64,
}

impl Pool {
    fn new(size: u64, sparse: Option<Arc<Sparse>>) -> Pool {
        Pool {
            size,
            sparse,
            free: Runs::new(size),
            used: 0,
            most: 0,
            copies: 0,
            copy_bytes: 0,
            triangles: 0,
            arrays: 0,
            array_bytes: 0,
        }
    }

    /// The first free range of `len` bytes (a multiple of 16).
    fn take(&mut self, len: u64, triangles: u64, array: bool) -> Option<Range> {
        let at = self.free.take(len)?;
        self.used += len;
        self.most = self.most.max(self.used);
        if array {
            self.arrays += 1;
            self.array_bytes += len;
        } else {
            self.copies += 1;
            self.copy_bytes += len;
            self.triangles += triangles;
        }
        Some(Range {
            at,
            len,
            triangles,
            array,
            span: None,
        })
    }

    /// `r`'s bytes free again, joined with the free ranges beside them.
    fn give(&mut self, r: &Range) {
        self.free.give(r.at, r.len);
        self.used -= r.len;
        if r.array {
            self.arrays -= 1;
            self.array_bytes -= r.len;
        } else {
            self.copies -= 1;
            self.copy_bytes -= r.len;
            self.triangles -= r.triangles;
        }
    }
}

static POOL: Mutex<Option<Pool>> = Mutex::new(None);

/// The pool's ranges (taken inside [`map`]'s lock where both are held, never the reverse; the
/// reserved pool's lock, `crate::sparse`, is taken after this one, never before).
fn ranges() -> std::sync::MutexGuard<'static, Option<Pool>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A range of `len` bytes (on 16), or `None` when the pool has no room. In a reserved pool the
/// range takes the span of its bytes now (memory for its chunks that have none): where no heap
/// memory can be had it is refused as with no room.
fn allocate(len: u64, triangles: u64, array: bool) -> Option<Arc<Range>> {
    let len = len.max(16).next_multiple_of(16);
    let (taken, sparse) = {
        let mut p = ranges();
        let p = p.as_mut()?;
        (p.take(len, triangles, array), p.sparse.clone())
    };
    // (a range refused here drops, outside the pool's lock, and gives its bytes back)
    let r = taken.and_then(|mut r| {
        if let Some(s) = &sparse {
            r.span = Some(s.span(r.at, r.len)?);
        }
        Some(Arc::new(r))
    });
    if r.is_none() {
        POS[if array { X_ARRAYS_REFUSED } else { X_REFUSED }].fetch_add(1, Ordering::Relaxed);
    }
    r
}

/// The triangles of a geometry as the host builds it (D3D12's primitive indices run below it).
fn triangles_of(d: &D3D12_RAYTRACING_GEOMETRY_DESC) -> u32 {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { d.Anonymous.Triangles };
    if t.VertexCount == 0 || t.VertexBuffer.StartAddress == 0 {
        0
    } else if t.IndexFormat == DXGI_FORMAT_UNKNOWN {
        t.VertexCount / 3
    } else {
        t.IndexCount / 3
    }
}

/// Where a geometry's data lies in a copy ([`Range`]) and in which of two forms, the smaller one:
/// - `shared`: three 16-bit indices a triangle in the order the build has them, the whole on 4
///   bytes, then each vertex of the geometry once (12 bytes);
/// - else 36 bytes a triangle, its three vertices' float3 (no indices, more than 65,536 vertices,
///   or a vertex buffer much larger than what the triangles use).
///
/// Both hold the same floats. (All were of the second form until 2026-12-25: 330 to 390 MB with the
/// PS5 Pro settings.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    start: u32,
    shared: bool,
}

/// The bytes the indices of `triangles` take in a shared layout.
fn index_bytes(triangles: u32) -> u64 {
    (6 * u64::from(triangles)).next_multiple_of(4)
}

/// The layout of a geometry whose data starts at `at` in its copy, and where the next one's starts.
fn layout(d: &D3D12_RAYTRACING_GEOMETRY_DESC, at: u64) -> (Layout, u64) {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { d.Anonymous.Triangles };
    let triangles = triangles_of(d);
    let flat = 36 * u64::from(triangles);
    let shared = index_bytes(triangles) + 12 * u64::from(t.VertexCount);
    let share = t.IndexFormat != DXGI_FORMAT_UNKNOWN && t.VertexCount <= 1 << 16 && shared < flat;
    (Layout { start: at as u32, shared: share }, at + if share { shared } else { flat })
}

/// The bytes of a copy's header: the geometries, their first triangles and the triangles, their starts.
fn header_len(geometries: usize) -> u64 {
    4 * (2 * geometries as u64 + 2)
}

/// The bytes of a copy of `geometries`, with their triangles.
fn copy_len(geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> (u64, u64) {
    let triangles: u64 = geometries.iter().map(|g| u64::from(triangles_of(g))).sum();
    let len = geometries.iter().fold(header_len(geometries.len()), |at, g| layout(g, at).1);
    (len, triangles)
}

/// Positions' counts ([`POS`]): copies written (and of them in their own range again), their
/// triangles, copies refused (no room), copies of a copy, instance arrays written, arrays
/// refused (no room: the top level gets no host structure), and (diagnostics builds, counted
/// on the CPU from the instance descriptions the call read) instances whose bottom level has a
/// copy and instances whose bottom level has a host structure without one.
const X_WRITTEN: usize = 0;
const X_IN_PLACE: usize = 1;
const X_TRIANGLES: usize = 2;
const X_REFUSED: usize = 3;
const X_COPIED: usize = 4;
const X_ARRAYS: usize = 5;
const X_ARRAYS_REFUSED: usize = 6;
#[cfg(feature = "diagnostics")]
const X_WITH: usize = 7;
#[cfg(feature = "diagnostics")]
const X_WITHOUT: usize = 8;
/// Instance arrays made anew at another place for a top level that had one ([`instance_array`]).
const X_ARRAYS_MOVED: usize = 9;
static POS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The empty top level, built on a list of ours and run now.
fn make_empty(host: &'static crate::host::Host, device: &ID3D12Device5) -> Option<ID3D12Resource> {
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: plain inputs, no descriptions.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    let structure = buffer(
        info.ResultDataMaxSizeInBytes,
        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        "ray tracing structure",
    )?;
    let scratch = buffer(
        info.ScratchDataSizeInBytes.max(256),
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        "ray tracing scratch",
    )?;
    crate::host::name(&structure, || {
        "host ray tracing: the empty top level".into()
    });
    let list = host.new_list().ok()?;
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().ok()?;
    // SAFETY: an open list of ours and live buffers.
    unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        l4.BuildRaytracingAccelerationStructure(&desc, None);
    }
    list.keep(&scratch);
    list.close();
    host.execute(&[&list]);
    Some(structure)
}

/// A device-local buffer that shaders may write, starting in `state`; `what` it is for, as
/// `crate::host::note_buffer` logs it. Counted as ray tracing's (`crate::hostmem`): every
/// caller is.
#[track_caller]
fn buffer(size: u64, state: D3D12_RESOURCE_STATES, what: &'static str) -> Option<ID3D12Resource> {
    let host = host()?;
    // A piece of a heap of ours (`crate::heaps`): a build writes its
    // structure and uses its scratch as it likes, and the decoded inputs and
    // instance arrays are written before the build reads them.
    // Scratch, decoded inputs and instance arrays go within frames: their
    // own heaps, apart from the structures (`crate::heaps::Kind::CardBrief`).
    let kind = if matches!(
        what,
        "ray tracing scratch" | "ray tracing decoded inputs" | "ray tracing instances"
    ) {
        crate::heaps::Kind::CardBrief
    } else {
        crate::heaps::Kind::Card
    };
    if let Some(made) = crate::heaps::buffer(
        &host.device,
        kind,
        crate::hostmem::Pool::RayTracing,
        size.max(256).next_multiple_of(256),
        state,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    ) {
        crate::host::note_buffer(what, &made, size);
        return Some(made);
    }
    crate::made::at(what, size);
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(256).next_multiple_of(256),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a buffer.
    let r = unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut made,
        )
    };
    match r {
        Ok(()) => made.inspect(|b| {
            crate::hostmem::committed(crate::hostmem::Pool::RayTracing, &heap, b);
            crate::host::note_buffer(what, b, size);
        }),
        Err(e) => {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            tracing::warn!(error = %e, size, "host ray tracing: no buffer");
            None
        }
    }
}

// ---- counts ----

static TIER: AtomicU64 = AtomicU64::new(0);

const C_BUILDS: usize = 0;
const C_UPDATES: usize = 1;
const C_REHYDRATES: usize = 2;
const C_COPIES: usize = 3;
const C_UPDATE_WITHOUT: usize = 4;
const C_TOPS: usize = 5;
const C_FREED: usize = 6;
const C_FREED_OTHER: usize = 7;
const C_COPY_WITHOUT: usize = 8;
const C_NO_MEMORY: usize = 9;
const C_NO_LIST: usize = 10;
const C_IN_PLACE: usize = 11;
const C_DECODED: usize = 12;
/// Geometries of vertex format 16 decoded, and their vertices.
const C_POSITIONS: usize = 13;
const C_POSITION_VERTICES: usize = 14;
/// The title's build, rehydrate and copy calls.
const C_CALL_BUILDS: usize = 15;
const C_CALL_REHYDRATES: usize = 16;
const C_CALL_COPIES: usize = 17;
/// Copies in the compacting mode made as host compactions, and their bytes before
/// and after; such copies made as clones because the source was built without
/// ALLOW_COMPACTION, or because its compacted size was not read back yet; copies of a mode
/// other than clone and compact (made as clones).
const C_COMPACTED: usize = 18;
const C_COMPACTED_FROM: usize = 19;
const C_COMPACTED_TO: usize = 20;
const C_COMPACT_UNFLAGGED: usize = 21;
const C_COMPACT_UNREAD: usize = 22;
const C_COPY_OTHER_MODE: usize = 23;
/// The title's post-build asks for a compacted size, the ones given (copied into
/// its destination), the ones of a structure built without ALLOW_COMPACTION, the ones whose
/// destination has no copy the title reads back (none, the GPU's own memory, a buffer
/// object's upload); asks of another info type.
const C_POST_ASKED: usize = 24;
const C_POST_GIVEN: usize = 25;
const C_POST_UNFLAGGED: usize = 26;
const C_POST_NO_COPY: usize = 27;
const C_POST_OTHER_TYPE: usize = 28;
/// Compacted-size asks of a structure built with ALLOW_COMPACTION whose call's
/// post-build buffer could not be made.
const C_POST_NO_BUFFER: usize = 29;
/// Geometry transforms put in lists' upload memory at the title's call ([`place_transforms`]).
const C_TRANSFORMS: usize = 30;
/// The title's prebuilds answered with the host's sizes, of a bottom level and of a top level;
/// answered by the console library (no host ray tracing); given a stream description.
const C_PREBUILD_BOTTOM: usize = 31;
const C_PREBUILD_TOP: usize = 32;
const C_PREBUILD_CONSOLE: usize = 33;
const C_PREBUILD_STREAM: usize = 34;
/// Structures ended with the streamed memory their title address lies in ([`released`]), and
/// of them those that lay in no [`Slab`] (made by no rehydrate: none is expected there);
/// rehydrates at an address where a structure stands ([`rehydrated`]); instances of a top-level
/// build naming a structure ended with its memory (diagnostics builds, [`count_instances`]);
/// [`Slab`]s made and released.
const C_ENDED_WITH_MEMORY: usize = 35;
const C_ENDED_UNLEASED: usize = 36;
const C_REHYDRATE_OVER: usize = 37;
#[cfg(feature = "diagnostics")]
const C_NAMED_ENDED: usize = 38;
const C_SLABS_MADE: usize = 39;
const C_SLABS_RELEASED: usize = 40;
/// The title's structure memory ([`block`], [`freed`]): blocks made as host buffers,
/// released at the title's free, made by the title's own function (no buffer could be made);
/// builds and copies refused because the host's size is larger than the range the title gave
/// them, and because their address is in no range the title handed out of a block of ours;
/// frees of an address that is neither a range the arena handed out nor a block; buffers kept
/// aside for meeting streamed memory's range.
const C_BLOCKS_MADE: usize = 41;
const C_BLOCKS_RELEASED: usize = 42;
const C_BLOCKS_TITLE: usize = 43;
const C_LARGER: usize = 44;
const C_UNPLACED: usize = 45;
const C_FREED_NEITHER: usize = 46;
const C_ASIDE: usize = 47;
/// Builds refused for their scratch ([`title_scratch`]): the description names none, the
/// address is in no memory the card owns, the range is smaller than the host's need, the host
/// address is not on 256 bytes.
const C_SCRATCH_NONE: usize = 48;
const C_SCRATCH_NOT_OWNED: usize = 49;
const C_SCRATCH_SHORT: usize = 50;
const C_SCRATCH_UNALIGNED: usize = 51;
/// Updates of a structure whose update before left another compacted size than its full
/// build's ([`Structure::resized`]).
const C_UPDATE_RESIZED: usize = 52;
/// Packed index buffers an update took from its structure's full build ([`Kept`]), not decoded.
const C_DECODES_KEPT: usize = 53;
/// Updates given no compacted size: their structure is not compacted again and the title asks
/// none ([`takes_size`]).
const C_UPDATE_UNSIZED: usize = 54;
/// Refusals of a build by [`Refusal`], from here; then prebuilds answered 0, by [`Refusal`],
/// from [`C_PREBUILD_ZERO`].
const C_REFUSED: usize = 55;
/// Structure buffers made before streamed memory's range was reserved that meet it
/// ([`window_opened`]; a total, not a count since the last report).
static MET_AT_OPEN: AtomicU64 = AtomicU64::new(0);
const C_PREBUILD_ZERO: usize = C_REFUSED + Refusal::ALL.len();
static C: [AtomicU64; C_PREBUILD_ZERO + Refusal::ALL.len()] =
    [const { AtomicU64::new(0) }; C_PREBUILD_ZERO + Refusal::ALL.len()];

/// Per program of the site table (`larp_shader::emit::sites::program`): its structure
/// views bound to a host top level, to the empty one, its dispatches dropped before the host
/// side was ready, and its dispatches bound with its walks.
const P_BOUND_HOST: usize = 0;
const P_BOUND_EMPTY: usize = 1;
const P_DROPPED: usize = 2;
const P_WALKS_BOUND: usize = 3;
static P: [[AtomicU64; 4]; larp_shader::emit::sites::PROGRAMS] =
    [const { [const { AtomicU64::new(0) }; 4] }; larp_shader::emit::sites::PROGRAMS];

/// The same counts (the first three) for each program outside the table whose structure
/// views its replacement declares (`shader_replace`, `<hash>.<stage>.views`), by hash, since
/// the last report.
#[cfg(feature = "diagnostics")]
static DECLARED: Mutex<Vec<(String, [u64; 3])>> = Mutex::new(Vec::new());

/// Counts `what` for the program with this hash (as logs name it): in [`P`] if it is in the
/// table, else (diagnostics builds) in [`DECLARED`]: a structure slot outside the table is
/// one a replacement declares.
fn count(hash: &str, what: usize) {
    if let Some(k) = u64::from_str_radix(hash, 16)
        .ok()
        .and_then(larp_shader::emit::sites::program)
    {
        P[k][what].fetch_add(1, Ordering::Relaxed);
        return;
    }
    #[cfg(feature = "diagnostics")]
    if what < 3 {
        let mut d = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
        match d.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1[what] += 1,
            None => {
                let mut n = [0; 3];
                n[what] = 1;
                d.push((hash.to_owned(), n));
            }
        }
    }
}
/// Bytes of the layer's own scratch (a rehydrate call's builds) of one call, the most.
static SCRATCH_MOST: AtomicU64 = AtomicU64::new(0);

/// Why a structure gets no host structure. Those [`header`] and [`describe`] find (a format, a
/// stride, procedural, the layout, a description that cannot be read) are of the description
/// alone, and the prebuild answers 0 for them; the others only a build's buffers show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    VertexFormat,
    IndexFormat,
    /// A stride that is not a multiple of the vertex format's component (the description), or
    /// a buffer's host address that is not on its element's size (the build).
    Alignment,
    /// A vertex, index or instance buffer with no host copy.
    NoCopy,
    Procedural,
    /// Descriptions through an array of pointers.
    Layout,
    /// A description that cannot be read.
    Unreadable,
    /// Vertex format 16 whose header (the 32 bytes before the vertex buffer) is not readable
    /// title memory.
    Header,
}

impl Refusal {
    const ALL: [Refusal; 8] = [
        Refusal::VertexFormat,
        Refusal::IndexFormat,
        Refusal::Alignment,
        Refusal::NoCopy,
        Refusal::Procedural,
        Refusal::Layout,
        Refusal::Unreadable,
        Refusal::Header,
    ];

    #[cfg(feature = "diagnostics")]
    fn name(self) -> &'static str {
        match self {
            Refusal::VertexFormat => "vertex format",
            Refusal::IndexFormat => "index format",
            Refusal::Alignment => "alignment",
            Refusal::NoCopy => "no host copy",
            Refusal::Procedural => "procedural",
            Refusal::Layout => "array of pointers",
            Refusal::Unreadable => "unreadable",
            Refusal::Header => "format 16 header",
        }
    }

    fn index(self) -> usize {
        Refusal::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    /// A build refused.
    fn count(self) {
        C[C_REFUSED + self.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// A prebuild answered 0.
    fn zero(self) {
        C[C_PREBUILD_ZERO + self.index()].fetch_add(1, Ordering::Relaxed);
    }
}

// ---- the map ----

/// The layer's record of a host structure, by its name in [`MAP`].
struct Structure {
    /// The buffer it lies in: the [`Block`] of the title's structure memory its name lies in, or
    /// its [`Slab`]'s ([`lease`](Structure::lease)).
    resource: ID3D12Resource,
    /// Its card address: its name for one the title allocates, its range's for a prebuilt one.
    gpu: u64,
    /// The host's size of it.
    size: u64,
    /// Its range of a [`Slab`]: a prebuilt structure's (made by a rehydrate). `None`: one the
    /// title allocates.
    lease: Option<Arc<Lease>>,
    /// One the title allocates in a reserved [`Block`]: the span of its bytes ([`placed`]), held
    /// by the record, the top levels built over it ([`Holds`]) and every list and heap slot that
    /// names it. `None` in a slab or a block made whole.
    span: Option<Arc<Span>>,
    top: bool,
    /// Built with `ALLOW_UPDATE`.
    updatable: bool,
    /// A top level: the bottom levels alive when it was built (what its instances may name).
    holds: Option<Arc<Holds>>,
    /// A bottom level's copy of its positions, a top level's instance
    /// array (none for a bottom level whose copy was refused, or with no triangles).
    range: Option<Arc<Range>>,
    /// A top level: the copies of the bottom levels alive when it was built.
    ranges: Option<Arc<Ranges>>,
    /// Built with `ALLOW_COMPACTION` (a clone keeps the flag; a compacted structure is not
    /// compacted again).
    compactable: bool,
    /// Where the card writes the compacted size of the full build it stands on (a [`PostBuild`]
    /// and its qword), kept through its updates: the size the title is given (only a full build
    /// asks) and sizes a compaction copy's destination from.
    compacted: Option<(Arc<PostBuild>, u32)>,
    /// An updated structure: where the card writes its newest update's compacted size.
    updated: Option<(Arc<PostBuild>, u32)>,
    /// A bottom level built with `ALLOW_UPDATE`: its packed index buffers as its full build
    /// decoded them, which its updates take ([`Kept`]). A copy keeps its source's.
    indices: Option<Arc<Kept>>,
    /// A prebuilt structure: what it was built from ([`content_key`]), so that a rehydrate of
    /// the same finds it standing ([`stands_built`]).
    key: Option<[u64; 2]>,
}

/// A bottom level's packed index buffers decoded at its full build, kept for its updates: an
/// update's indices are its build's (D3D12 lets an update change positions, transforms and
/// instances only), so an update reads these instead of decoding the same indices again every
/// time (larpcity 245c7f9d2: 97 to 150 dispatches a frame in the world).
struct Kept {
    resource: ID3D12Resource,
    /// Each decoded geometry: (geometry, card address of its indices, triangles, corner swap).
    at: Vec<(usize, u64, u32, bool)>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Kept {}
// SAFETY: as above.
unsafe impl Sync for Kept {}

/// Whether full builds keep their decoded indices ([`Kept`]): `LARP_RT_KEEP_INDICES=0` has every
/// update decode its own, as before.
fn keep_indices() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_RT_KEEP_INDICES").as_deref().map(str::trim) != Ok("0"));
    *ON
}

/// Whether kept indices `at` are those `decodes` would make: the same geometries, triangle
/// counts and corner swaps (the indices themselves are the title's promise for an update).
fn same_decodes(at: &[(usize, u64, u32, bool)], decodes: &[(usize, (u64, u64), u32, bool)]) -> bool {
    at.len() == decodes.len() && at.iter().zip(decodes).all(|(k, d)| k.0 == d.0 && k.2 == d.2 && k.3 == d.3)
}

/// The structure job `index` of `jobs` updates in place, from map `m` before the call records
/// them: the one at an update's destination that takes updates and is of its level. `None` for a
/// full build, and for a job whose destination an earlier job of the call builds again (that
/// one's structure is not made yet).
fn standing<'a>(m: Option<&'a BTreeMap<u64, Structure>>, jobs: &[Job], index: usize) -> Option<&'a Structure> {
    let j = jobs.get(index)?;
    if j.flags & 0x20 == 0 || jobs[..index].iter().any(|earlier| earlier.dest == j.dest) {
        return None;
    }
    m?.get(&j.dest).filter(|s| s.top == j.top && s.updatable)
}

/// Whether a build with `flags` writes its compacted size (D3D12 post-build information) into
/// a qword of the call's [`PostBuild`]: built with `ALLOW_COMPACTION`, and, for an update
/// (`standing`: whether the structure it updates may still be compacted), only while that
/// structure may be compacted, whose copy reads its newest size ([`Structure::compacted_size`]),
/// or where the title asks. A compacted structure the title updates every frame asks for
/// nothing: each size it wrote was a query on the card for no reader.
fn takes_size(flags: u32, standing: Option<bool>, asked: bool) -> bool {
    flags & ALLOW_COMPACTION != 0 && (standing.unwrap_or(true) || asked)
}

impl Structure {
    /// The qword of `slot` as the card wrote it; 0 until then (volatile: written behind the
    /// CPU's back).
    fn qword(slot: &(Arc<PostBuild>, u32)) -> u64 {
        // SAFETY: the mapping of a buffer of at least `slot + 1` qwords, alive while `post` is;
        // the card writes it whole.
        unsafe { std::ptr::read_volatile(slot.0.data.cast::<u64>().add(slot.1 as usize)) }
    }

    /// The size a compaction copy recorded now compacts it to, if the card has written it: not
    /// 0 and no more than the structure. The copy reads the structure as its newest update left
    /// it: that update's compacted size once the card has run the update, else its full
    /// build's. The title compacts two fills after the build and updates the structure every
    /// fill in between, so the copy is recorded before the card has run the last update; the
    /// build's size is written whenever the title has read it (its readback is that qword, put
    /// into title memory after the list that wrote it has run, [`size_copied`]). D3D12 keeps an
    /// update's bytes ("the memory requirement for the output acceleration structure is the
    /// same as in the input") and does not say an update keeps the compacted size; the title
    /// takes it to, sizing the copy's destination from the build's. An update's size, written,
    /// that is larger than that range refuses the copy, counted ([`placed`]); one the card
    /// writes after the copy's recording is not seen here, and the card's copy takes that size:
    /// whether updates change it at all is counted ([`Structure::resized`]).
    fn compacted_size(&self) -> Option<u64> {
        let n = [&self.updated, &self.compacted]
            .into_iter()
            .flatten()
            .map(Self::qword)
            .find(|&n| n != 0)?;
        (n <= self.size).then_some(n)
    }

    /// Its newest update's compacted size, written, is not its full build's.
    fn resized(&self) -> bool {
        let written = |slot: &Option<(Arc<PostBuild>, u32)>| {
            slot.as_ref().map(Self::qword).filter(|&n| n != 0)
        };
        matches!((written(&self.updated), written(&self.compacted)), (Some(update), Some(build)) if update != build)
    }
}

/// A layer buffer the host builds of one call write their compacted sizes into
/// (D3D12 post-build information), a qword a structure built with `ALLOW_COMPACTION`: mapped,
/// zero until the card has written it. Held by the structures whose sizes it has (read at a
/// compaction copy) and by the list that writes it.
struct PostBuild {
    resource: ID3D12Resource,
    data: *mut u8,
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping only read.
unsafe impl Send for PostBuild {}
// SAFETY: as above.
unsafe impl Sync for PostBuild {}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Structure {}

/// The host structures by name, in address order: a card address in a [`Block`] for one the
/// title allocates, a title address of streamed memory for a prebuilt one (the two never meet:
/// [`structure_buffer`]). A range of streamed memory taken back finds the prebuilt structures
/// named in it ([`released`]); a block released, the structures in it ([`freed`]).
static MAP: std::sync::RwLock<Option<BTreeMap<u64, Structure>>> = std::sync::RwLock::new(None);

/// The last answer of each post-build slot of the title's staging buffer (its
/// address): the layer buffer holding the compacted size and where in its mapping. The title
/// numbers the slots from 0 in every build call, so at most its per-call limit of them exist.
static SLOTS: Mutex<BTreeMap<u64, (Arc<PostBuild>, usize)>> = Mutex::new(BTreeMap::new());

/// The title copies `len` bytes from `from` to `to` on `l` (its `CopyBufferRegion`). True if
/// `from` is a post-build slot the host answered ([`give_sizes`]): the title's copy of a
/// compacted size into the entry's readback buffer, which its CPU reads through `Map`
/// (`tex_readback_first_qword_q`). The host's size is stored at `to` when this list has run, in
/// place of the copy (the slot's bytes in title memory are not the answer when the copy is
/// recorded).
pub(crate) fn size_copied(l: &HostList, to: usize, from: usize, len: u64) -> bool {
    if len != 8 {
        return false;
    }
    let Some((post, at)) = SLOTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(from as u64))
        .cloned()
    else {
        return false;
    };
    l.defer_write(to as *mut u8, crate::queue::Written::Mapped(at), 8);
    l.hold(Box::new(post));
    C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
    true
}

fn map() -> std::sync::RwLockWriteGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn map_read() -> std::sync::RwLockReadGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.read().unwrap_or_else(|e| e.into_inner())
}

/// Changes of what a top level's instance pass reads of the bottom levels in [`MAP`] (their
/// name, card address, buffer and copy), counted under the map's lock: [`live`] makes its
/// table again only after one.
static BOTTOMS: AtomicU64 = AtomicU64::new(1);

/// What the instance pass reads of a bottom level, with the chunks of its span (what a top
/// level built over it holds of its memory); `None` for a top level.
#[allow(clippy::type_complexity)]
fn bottom(s: &Structure) -> Option<(u64, usize, usize, Option<(u64, u32, u32)>)> {
    use windows::core::Interface;
    (!s.top).then(|| {
        (
            s.gpu,
            s.resource.as_raw() as usize,
            s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            s.span.as_ref().map(|p| p.chunks()),
        )
    })
}

/// Maps `s` at `at`.
fn put(m: &mut BTreeMap<u64, Structure>, at: u64, s: Structure) {
    let new = bottom(&s);
    #[cfg(feature = "diagnostics")]
    with(&ENDED, |e| e.remove(&at));
    let old = m.insert(at, s);
    if new != old.as_ref().and_then(bottom) {
        bottom_changed(at);
    }
}

/// The bottom level at `at` is another now, or gone (under the map's lock).
fn bottom_changed(at: u64) {
    CHANGED.lock().unwrap_or_else(|e| e.into_inner()).insert(at >> PART);
    BOTTOMS.fetch_add(1, Ordering::Relaxed);
}

/// Takes the structure mapped at `at` out.
fn gone(m: &mut BTreeMap<u64, Structure>, at: u64) -> Option<Structure> {
    let old = m.remove(&at);
    if old.as_ref().is_some_and(|s| !s.top) {
        bottom_changed(at);
    }
    old
}

/// Appends bottom-level entries and their optional holds. The table and offsets have one
/// item per bottom level; the hold lists and ranges contain only present values.
fn live_parts<'a, I, B, L, S, R>(
    items: I,
    count: usize,
    buffer_key: impl Fn(&B) -> usize,
) -> (Vec<u64>, Vec<u32>, Vec<B>, Vec<L>, Vec<S>, Vec<R>)
where
    I: IntoIterator<
        Item = (
            bool,
            u64,
            u64,
            u32,
            &'a B,
            Option<&'a L>,
            Option<&'a S>,
            Option<&'a R>,
        ),
    >,
    B: Clone + 'a,
    L: Clone + 'a,
    S: Clone + 'a,
    R: Clone + 'a,
{
    let mut table = Vec::with_capacity(count * 2);
    let mut offsets = Vec::with_capacity(count);
    let mut buffers = Vec::new();
    let mut held_buffers = crate::host::FastSet::with_capacity_and_hasher(count, Default::default());
    let mut leases = Vec::with_capacity(count);
    let mut spans = Vec::with_capacity(count);
    let mut ranges = Vec::with_capacity(count);
    for (top, address, gpu, offset, buffer, lease, span, range) in items {
        if top {
            continue;
        }
        table.extend_from_slice(&[address, gpu]);
        offsets.push(offset);
        // Hold a buffer shared by several BLASes (a slab, or the arena's block) once,
        // without AddRef/Release for each BLAS in it.
        if held_buffers.insert(buffer_key(buffer)) {
            buffers.push(buffer.clone());
        }
        if let Some(lease) = lease {
            leases.push(lease.clone());
        }
        if let Some(span) = span {
            spans.push(span.clone());
        }
        if let Some(range) = range {
            ranges.push(range.clone());
        }
    }
    (table, offsets, buffers, leases, spans, ranges)
}

/// The bottom levels whose names share their high bits from this one on are a [`Part`] of the
/// [`Live`] (8 MB of title addresses).
const PART: u32 = 23;

/// The parts ([`PART`]) a bottom level of which changed since the last [`Live`].
static CHANGED: Mutex<std::collections::BTreeSet<u64>> = Mutex::new(std::collections::BTreeSet::new());

/// The copies' ranges of the bottom levels alive, by part.
type Ranges = Vec<Arc<Vec<Arc<Range>>>>;

/// Some of the bottom levels alive, neighbours by their names: of the table of (name, card address)
/// in the order of the names their entries, beside each the pool offset of its copy, and what a top
/// level built from the table holds of them.
struct Part {
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Arc<PartHolds>,
    ranges: Arc<Vec<Arc<Range>>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Part {}
// SAFETY: as above.
unsafe impl Sync for Part {}

/// The bottom levels alive, as a top level's instance pass reads them: the table of (name,
/// card address) in the order of the names (the two equal for a structure the title
/// allocates; the pass puts a prebuilt one's card address in place of its title address), in
/// its [`Part`]s, what a top level built from it holds ([`Holds`]), and the copies' ranges.
struct Live {
    parts: Vec<Arc<Part>>,
    /// The table's entries.
    count: usize,
    holds: Arc<Holds>,
    ranges: Arc<Ranges>,
}

/// [`Live`]s made, for the report.
static TABLES: AtomicU64 = AtomicU64::new(0);
/// The same for the diagnostics report, which is said at other times.
#[cfg(feature = "diagnostics")]
static TABLES_REPORTED: AtomicU64 = AtomicU64::new(0);

/// The last [`Live`] made, the count of [`BOTTOMS`] it was made at, and its parts by their names.
#[allow(clippy::type_complexity)]
static LIVE: Mutex<(BTreeMap<u64, Arc<Part>>, Option<(u64, Arc<Live>)>)> = Mutex::new((BTreeMap::new(), None));

/// Makes the parts `changed` of `parts` again from `m`'s entries whose names are theirs (`make`: none
/// of them, no part). The others stand: they hold what `m` does as long as every change of an entry
/// names its part.
fn parts_again<S, P>(
    parts: &mut BTreeMap<u64, Arc<P>>,
    changed: impl IntoIterator<Item = u64>,
    m: Option<&BTreeMap<u64, S>>,
    make: impl Fn(&mut dyn Iterator<Item = (&u64, &S)>) -> Option<P>,
) {
    for part in changed {
        let (from, to) = (part << PART, (part << PART) | ((1 << PART) - 1));
        match m.and_then(|m| make(&mut m.range(from..=to))) {
            Some(made) => parts.insert(part, Arc::new(made)),
            None => parts.remove(&part),
        };
    }
}

/// The bottom levels alive now ([`Live`]): the one made last while no bottom level changed
/// since, else made here of the parts that stand and those that changed, made again (the map is
/// locked for the reading of their entries only). Made whole each time it was an entry and three
/// counted references for each of the ten thousand alive, at every top level built while the title
/// streams.
fn live() -> Arc<Live> {
    let mut kept = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let (parts, last) = &mut *kept;
    let at = {
        let m = map_read();
        let at = BOTTOMS.load(Ordering::Relaxed);
        if let Some((made_at, live)) = last.as_ref()
            && *made_at == at
        {
            return live.clone();
        }
        let changed = std::mem::take(&mut *CHANGED.lock().unwrap_or_else(|e| e.into_inner()));
        parts_again(parts, changed, m.as_ref(), |entries| {
            let items = entries.map(|(&address, s)| {
                (
                    s.top,
                    address,
                    s.gpu,
                    s.range.as_ref().map_or(NONE, |r| r.at as u32),
                    &s.resource,
                    s.lease.as_ref(),
                    s.span.as_ref(),
                    s.range.as_ref(),
                )
            });
            let (table, offsets, buffers, leases, spans, ranges) = live_parts(items, 16, |r| r.as_raw() as usize);
            (!offsets.is_empty()).then(|| Part {
                table,
                offsets,
                holds: Arc::new(PartHolds { buffers, leases, spans }),
                ranges: Arc::new(ranges),
            })
        });
        at
    };
    let live = Arc::new(Live {
        count: parts.values().map(|p| p.offsets.len()).sum(),
        holds: Arc::new(Holds(parts.values().map(|p| p.holds.clone()).collect())),
        ranges: Arc::new(parts.values().map(|p| p.ranges.clone()).collect()),
        parts: parts.values().cloned().collect(),
    });
    TABLES.fetch_add(1, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    TABLES_REPORTED.fetch_add(1, Ordering::Relaxed);
    *last = Some((at, live.clone()));
    live
}

/// What a top level holds of the bottom levels alive when it was built ([`Live`]), by their
/// [`Part`]s: the buffers they lie in, each once (the arena's [`Block`], the [`Slab`]s), the prebuilt ones'
/// ranges ([`Lease`]) and the spans of the others' bytes in a reserved block ([`Span`]), so
/// that no buffer a top level's instances may name is released, no slab range is another
/// structure's, and no chunk of a bottom level's memory is unmapped, while the top level stands
/// or a list that built or used it is not reset (a top-level build may read its bottom levels).
/// (A range of the arena is the title's to hand out again, by its own order.)
struct Holds(#[allow(dead_code)] Vec<Arc<PartHolds>>);

/// A [`Part`]'s of [`Holds`].
struct PartHolds {
    #[allow(dead_code)]
    buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    leases: Vec<Arc<Lease>>,
    #[allow(dead_code)]
    spans: Vec<Arc<Span>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for PartHolds {}
// SAFETY: as above.
unsafe impl Sync for PartHolds {}

/// What a top level holds, held by a list as one thing.
struct Held(#[allow(dead_code)] Arc<Holds>);
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Held {}

/// `list` keeps what a top level holds until it is reset: the set once, whatever its
/// length.
fn keep_holds(list: &HostList, holds: &Arc<Holds>) {
    if list.first(Arc::as_ptr(holds) as usize) {
        list.hold(Box::new(Held(holds.clone())));
    }
}

/// `list` keeps the span of a structure's bytes (if it has one) until it is reset: once.
fn keep_span(list: &HostList, span: &Option<Arc<Span>>) {
    if let Some(span) = span
        && list.first(Arc::as_ptr(span) as usize)
    {
        list.hold(Box::new(span.clone()));
    }
}

/// The record at `at` ends, as the title gives the memory there back (counted: a structure
/// was there, or none was).
fn end_at(at: u64) {
    let gone = map().as_mut().and_then(|m| gone(m, at));
    C[if gone.is_some() {
        C_FREED
    } else {
        C_FREED_OTHER
    }]
    .fetch_add(1, Ordering::Relaxed);
    ended(at, gone);
}

/// The structure at `at`, taken out of the map, ends: the heap slots that show it stop, and the
/// diagnostics' records of it. Dropped here, with no lock of this module held: its buffer, and
/// its range of a [`Slab`], live on while a top level or a list holds them.
fn ended(at: u64, gone: Option<Structure>) {
    // The heap slots that show it keep it until the title writes them again.
    if let Some(old) = heap_slots().as_mut().and_then(|s| s.built.remove(&at)) {
        crate::host::retire(old);
    }
    #[cfg(feature = "diagnostics")]
    {
        with(&MADE, |m| m.remove(&at));
        with(&TOPS, |m| m.remove(&at));
    }
    drop(gone);
}

/// The streaming allocator takes back `[at, at + len)` of its arena (`crate::pager`, a block or
/// a small page's slots, beside `crate::pieces::released`): the structures named in it end, as
/// [`freed`] ends one. On the console a prebuilt structure is bytes of its resource's memory
/// and goes with it; the title frees none. A structure the title
/// allocates is named by a card address, which never lies in streamed memory's range
/// ([`structure_buffer`]), so only prebuilt ones are found here (any other is counted).
///
/// Called under the title's pager lock and the allocator's, from a title thread: this module's
/// locks are taken one at a time here ([`MAP`], then [`HEAP_SLOTS`], the diagnostics' maps, and
/// [`SLABS`] and the positions' pool as the structures drop), and no lock of this module is held
/// where the pager's are taken.
pub(crate) fn released(at: usize, len: usize) {
    if made().is_none() || len == 0 {
        return;
    }
    let (from, to) = (at as u64, at as u64 + len as u64);
    let ended_here: Vec<(u64, Structure)> = {
        let mut m = map();
        let Some(m) = m.as_mut() else { return };
        let names: Vec<u64> = m.range(from..to).map(|(&a, _)| a).collect();
        names
            .into_iter()
            .filter_map(|a| gone(m, a).map(|s| (a, s)))
            .collect()
    };
    for (name, s) in ended_here {
        C[C_ENDED_WITH_MEMORY].fetch_add(1, Ordering::Relaxed);
        if s.lease.is_none() {
            C[C_ENDED_UNLEASED].fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        with(&ENDED, |e| e.insert(name, ()));
        ended(name, None);
        // (dropped here, as [`ended`] would, or kept)
        drop(let_go(s));
    }
}

/// The host GPU address of the top level a structure view names, for a translated query
/// (`draw.rs`): the host structure mapped at `title`, else our empty one; kept alive with
/// what it holds until `list` is reset. `None` before [`Ready`] is made: the dispatch is
/// dropped. Counted for the program `hash` (as logs name it), whose structure view `view`
/// (its slot: `sites::view_slot` for a program of the table, the `k` a replacement's
/// declaration gives otherwise) this is.
///
/// Beside it, from the same look-up, the address of that top level's instance array
/// ([`SLOT_INSTANCES`]): for the empty top level, or one with no instances, the pool's start
/// (a top level with no instances has no hit, so it is not read).
pub(crate) fn structure(
    list: &HostList,
    title: Option<u64>,
    hash: &str,
    view: u32,
) -> Option<(u64, u64)> {
    #[cfg(feature = "diagnostics")]
    if let (Some(t), Some(k)) = (
        title,
        u64::from_str_radix(hash, 16)
            .ok()
            .and_then(larp_shader::emit::sites::program),
    ) {
        with(&BOUND_TOPS, |m| m.insert((k, view), t));
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = view;
    let ready = made();
    let Some(ready) = ready else {
        count(hash, P_DROPPED);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "host ray tracing: a program translated with ray queries is dispatched before the host side is ready \
                 (no builder call yet, the builder not hooked, or the tier refused): its dispatches are dropped until it is"
            );
        });
        return None;
    };
    let built_top = title.is_some_and(|title| {
        map_read()
            .as_ref()
            .and_then(|map| map.get(&title))
            .is_some_and(|structure| structure.top)
    });
    let in_structure_memory = title.is_some_and(|title| range_at(title).is_some());
    if should_drop_unbuilt_rt(
        crate::perf_flags::drop_unbuilt_rt(),
        title.is_some(),
        in_structure_memory,
        built_top,
    ) {
        count(hash, P_DROPPED);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                hash,
                title = title.map(|at| format!("{at:#x}")),
                "host ray tracing: dispatch dropped because its TLAS lies in structure memory but has not been built"
            );
        });
        return None;
    }
    list.note_rt_read();
    let pool = ready.copies.gpu;
    if let Some(title) = title
        && let Some(s) = map_read()
            .as_ref()
            .and_then(|m| m.get(&title))
            .filter(|s| s.top)
    {
        list.keep(&s.resource);
        keep_span(list, &s.span);
        if let Some(holds) = &s.holds {
            keep_holds(list, holds);
        }
        if let Some(r) = &s.ranges {
            list.hold(Box::new(r.clone()));
        }
        let array = match &s.range {
            Some(r) => {
                list.hold(Box::new(r.clone()));
                pool + r.at
            }
            None => pool,
        };
        count(hash, P_BOUND_HOST);
        return Some((s.gpu, array));
    }
    list.keep(&ready.empty);
    count(hash, P_BOUND_EMPTY);
    Some((ready.empty_gpu, pool))
}

fn should_drop_unbuilt_rt(
    enabled: bool,
    has_title: bool,
    in_structure_memory: bool,
    built_top: bool,
) -> bool {
    enabled && has_title && in_structure_memory && !built_top
}

// ---- the prebuilt structures' buffers ----

/// The size of a [`Slab`]. Structures are ranges of it on 256 bytes, so a structure costs its
/// own bytes and not the 64 KiB a buffer of its own is placed on; one slab is one piece of a heap of
/// `crate::heaps` (made and released without the kernel's allocation). Not measured: the sizes
/// of the prebuilt structures alive (the report gives their bytes against the slabs').
const SLAB: u64 = 4 << 20;

/// A structure over this many bytes has a slab of its own, of its size: one over half a slab
/// would leave the rest of it to smaller ones only (as `crate::pieces` gives a piece over half
/// a large buffer a buffer of its own).
const SLAB_OWN: u64 = SLAB / 2;

/// A buffer of the layer's in the structures' state that prebuilt structures lie in, several to
/// it, each in a range on 256 bytes (D3D12's alignment of a structure's address) ([`Lease`]).
struct Slab {
    resource: ID3D12Resource,
    gpu: u64,
    len: u64,
    free: Runs,
    /// Bytes leased.
    used: u64,
}

/// The slabs by the order they were made in, which is the order a range is looked for in: the
/// oldest fill first, and the newest are the first to empty and go.
struct Slabs {
    by_id: BTreeMap<u64, Slab>,
    next: u64,
    /// Leases alive and their bytes, for the report.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leases: u64,
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leased: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slabs {}

static SLABS: Mutex<Slabs> = Mutex::new(Slabs {
    by_id: BTreeMap::new(),
    next: 0,
    leases: 0,
    leased: 0,
});

fn slabs() -> std::sync::MutexGuard<'static, Slabs> {
    SLABS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A structure's range of a [`Slab`]: its bytes are free again when its last holder drops it.
/// The holders are the structure and every top level built while the structure was alive
/// ([`Holds`]), with the lists that built or bound such a top level until their reset. So a
/// range is another structure's only once no top level that could name the first stands or is
/// in a list not yet run: when the title takes a resource's memory back relative to the last
/// top level that named its structure was not read in the title, so the layer does not rest on
/// it (the positions' copies are held the same way, [`Range`]).
///
/// A slab whose last range is given back leaves [`SLABS`] and its buffer is let go once the
/// submissions in flight have run (`crate::host::retire`).
struct Lease {
    slab: u64,
    at: u64,
    len: u64,
    resource: ID3D12Resource,
    /// The range's card address.
    gpu: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Lease {}

impl Lease {
    /// A range for a structure of `size` bytes: in the first slab with room, else in a new one;
    /// over [`SLAB_OWN`] bytes, a slab of its own. `None` when no buffer could be made (counted).
    fn take(size: u64) -> Option<Lease> {
        let len = size.max(1).next_multiple_of(256);
        let mut s = slabs();
        let found = if len > SLAB_OWN {
            None
        } else {
            s.by_id
                .iter_mut()
                .find_map(|(&id, b)| b.free.take(len).map(|at| (id, at)))
        };
        let (id, at) = match found {
            Some(f) => f,
            None => {
                let whole = if len > SLAB_OWN { len } else { SLAB };
                let (resource, _) =
                    structure_buffer(whole, "ray tracing prebuilt structures", false)?;
                crate::host::name(&resource, || "host ray tracing: prebuilt structures".into());
                // SAFETY: a live buffer.
                let gpu = unsafe { resource.GetGPUVirtualAddress() };
                let mut free = Runs::new(whole);
                let at = free.take(len)?;
                let id = s.next;
                s.next += 1;
                s.by_id.insert(
                    id,
                    Slab {
                        resource,
                        gpu,
                        len: whole,
                        free,
                        used: 0,
                    },
                );
                C[C_SLABS_MADE].fetch_add(1, Ordering::Relaxed);
                (id, at)
            }
        };
        let b = s.by_id.get_mut(&id)?;
        b.used += len;
        let (resource, gpu) = (b.resource.clone(), b.gpu + at);
        s.leases += 1;
        s.leased += len;
        Some(Lease {
            slab: id,
            at,
            len,
            resource,
            gpu,
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let emptied = {
            let mut s = slabs();
            s.leases -= 1;
            s.leased -= self.len;
            match s.by_id.get_mut(&self.slab) {
                Some(b) => {
                    b.free.give(self.at, self.len);
                    b.used -= self.len;
                    if b.used == 0 {
                        s.by_id.remove(&self.slab)
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some(b) = emptied {
            C[C_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::host::retire(b.resource);
        }
    }
}

/// The slabs now: (leases, their bytes, slabs, their bytes, slabs of one structure each).
#[cfg(feature = "diagnostics")]
fn slab_counts() -> (u64, u64, usize, u64, usize) {
    let s = slabs();
    let own = s.by_id.values().filter(|b| b.len != SLAB).count();
    (
        s.leases,
        s.leased,
        s.by_id.len(),
        s.by_id.values().map(|b| b.len).sum(),
        own,
    )
}

// ---- the title's structure memory ----
//
// Lock order: the title's arena lock (taken inside its size and owns entries, `crate::bvh`)
// is never taken while a lock of this module is held; [`BLOCKS`] is taken alone, or before
// [`MAP`]'s ([`range_at`] lets it go first; [`freed`] takes them one after the other); the
// slabs' lock ([`SLABS`]) is held while a structure buffer is made, which takes no other lock
// of this module. A structure dropped under [`MAP`]'s lock gives its range back ([`SLABS`], the
// positions' pool): those are taken after [`MAP`]'s there and never before it. The reserved
// buffers' lock (`crate::sparse`) comes after every lock of this module: a span is taken or
// dropped under any of them or none (a record, a range, what a top level holds or a heap slot
// shows dropped under its lock; [`placed`] takes one with [`BLOCKS`] let go), and that module
// takes none of this one's.

/// A block of structure memory the title asked for (`xmem_alloc_wc_256_or_break`): a host
/// buffer in the structures' state, named by its card address ([`BLOCKS`]). It is a reserved
/// buffer ([`Sparse`], chunks of [`BLOCK_CHUNK`]) mapped where structures lie ([`placed`]):
/// the title sizes the arena's block for all it may hold and a top level's for its capacity,
/// not its instance count, and a structure in it is named by its address there. Where a
/// reserved buffer cannot be made the block is made whole.
struct Block {
    resource: ID3D12Resource,
    /// The reserved buffer it is; `None` for a block made whole.
    sparse: Option<Arc<Sparse>>,
    /// The size the title asked for.
    len: u64,
    /// The buffer's bytes (the size on D3D12's or a heap piece's step, or on a reserved
    /// buffer's chunk).
    width: u64,
    /// The title's arena lies over it (seen when a build or copy was given a range of it).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    arena: bool,
}

/// The blocks alive by card address, and the addresses of blocks the title's own function made
/// where no buffer could be made (title memory: no structure is built there, and their free is
/// the title's).
struct Blocks {
    by_gpu: BTreeMap<u64, Block>,
    title: BTreeSet<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Blocks {}

static BLOCKS: Mutex<Blocks> = Mutex::new(Blocks {
    by_gpu: BTreeMap::new(),
    title: BTreeSet::new(),
});

fn blocks() -> std::sync::MutexGuard<'static, Blocks> {
    BLOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Buffers made one after another that met streamed memory's range, at most, before the
/// making is given up (a block or slab then has no buffer).
const ASIDE_MOST: usize = 16;

/// A device-local buffer of `size` bytes in the structures' state (`what` it is for, as
/// [`buffer`] logs it) whose card range does not meet the address range of streamed memory
/// (`crate::pager::meets_window`): one that does is kept aside until another is made, then
/// released (never named by anything, it goes at once), so that the next is not the same
/// range again. A structure in such a buffer is named by its card address, a prebuilt one by
/// its address in streamed memory: so no name is both, and the title's window test on a top
/// level's view address (`xmem_bvh_tlas_srv_init_q`, which rebases an address inside window
/// A) is never true. With `reserved`, a reserved buffer ([`Sparse`], chunks of
/// [`BLOCK_CHUNK`]; its card range is its whole size, and one set aside costs no memory) where
/// one can be made, else a whole one. `None` when no buffer could be made, or every one tried
/// met the range.
fn structure_buffer(
    size: u64,
    what: &'static str,
    reserved: bool,
) -> Option<(ID3D12Resource, Option<Arc<Sparse>>)> {
    const STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let mut aside = Vec::new();
    loop {
        let sparse = if reserved {
            Sparse::new(size, BLOCK_CHUNK, STATE, Class::Structures)
        } else {
            None
        };
        let made = match sparse {
            Some(s) => {
                crate::host::note_buffer(what, s.resource(), size);
                (s.resource().clone(), Some(s))
            }
            None => {
                if reserved {
                    crate::sparse::whole(Class::Structures);
                }
                (buffer(size, STATE, what)?, None)
            }
        };
        // SAFETY: a live buffer.
        let (gpu, width) = unsafe { (made.0.GetGPUVirtualAddress(), made.0.GetDesc().Width) };
        if !crate::pager::meets_window(gpu, width) {
            return Some(made);
        }
        C[C_ASIDE].fetch_add(1, Ordering::Relaxed);
        if aside.len() >= ASIDE_MOST {
            tracing::warn!(
                tries = ASIDE_MOST + 1,
                size,
                "host ray tracing: every structure buffer made met streamed memory's address range; none is made"
            );
            return None;
        }
        aside.push(made);
    }
}

/// In place of `xmem_alloc_wc_256_or_break(size)`: a host buffer of `size` bytes in the
/// structures' state ([`structure_buffer`]), and its card address, the name the title uses for
/// the block from now on. The title's own function (`title`) makes it without host ray tracing
/// ([`ready`]), and where no buffer could be made: rather than a null the title breaks on,
/// title memory, in which every build is then refused as in no block of ours (counted, said
/// once), and whose free is the title's.
pub(crate) fn block(size: u64, title: impl FnOnce(u64) -> u64) -> u64 {
    if ready().is_none() {
        return title(size);
    }
    let Some((resource, sparse)) = structure_buffer(size, "ray tracing structure memory", true)
    else {
        C[C_BLOCKS_TITLE].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                size,
                "host ray tracing: no buffer for a block of the title's structure memory; the title's function makes it \
                 in title memory, and no structure is built in it"
            );
        });
        let at = title(size);
        if at != 0 {
            blocks().title.insert(at);
        }
        return at;
    };
    crate::host::name(&resource, || {
        format!("host ray tracing: structure memory, {size} bytes")
    });
    // SAFETY: a live buffer.
    let (gpu, width) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc().Width) };
    blocks().by_gpu.insert(
        gpu,
        Block {
            resource,
            sparse,
            len: size,
            width,
            arena: false,
        },
    );
    C[C_BLOCKS_MADE].fetch_add(1, Ordering::Relaxed);
    tracing::trace!(
        at = format_args!("{gpu:#x}"),
        size,
        "host ray tracing: a block of the title's structure memory made"
    );
    gpu
}

/// In place of `xmem_free_bvh(at)`: what the title gives back. True: the title's own function
/// runs after (it gives the address to the arena or the write-combined heap).
///
/// - A range the title's arena handed out (its owns entry, then its size entry not 0): the
///   record there ends, and the arena has the range back by the title's own free.
/// - A block of ours: the records in it end and its buffer is released once the submissions in
///   flight have run (`crate::host::retire`; a list or top level holding it keeps it until
///   then). The arena's block has the address of the first range the arena can hand out: the
///   arena's size entry tells them apart, 0 for its base when nothing is handed out there,
///   which is so whenever the title frees the block (at a re-creation after everything was
///   evicted, while the old arena is current; at the device's end, with the arena gone).
/// - A block the title's function made (no buffer): the title's.
/// - Anything else (no caller was found to pass one: a prebuilt entry's +0x20 is freed only
///   when the write-combined heap owns it, `xmem_bvh_deferred_free_list_flush_q`): counted,
///   its record (if any) ends, and the title's function does what it does with it.
///
/// Without host ray tracing nothing here was made, and the title's function runs.
pub(crate) fn freed(at: u64) -> bool {
    if at == 0 || made().is_none() {
        return true;
    }
    // The title's arena first: its entries take a lock of the title's.
    if crate::bvh::in_arena(at) && crate::bvh::handed_out(at) != 0 {
        end_at(at);
        arrays_end(at, 1);
        return true;
    }
    let (block, title) = {
        let mut b = blocks();
        match b.by_gpu.remove(&at) {
            Some(block) => (Some(block), false),
            None => (None, b.title.remove(&at)),
        }
    };
    if let Some(block) = block {
        let ended_here: Vec<(u64, Structure)> = {
            let mut m = map();
            m.as_mut().map_or_else(Vec::new, |m| {
                let names: Vec<u64> = m.range(at..at + block.len).map(|(&a, _)| a).collect();
                names
                    .into_iter()
                    .filter_map(|a| gone(m, a).map(|s| (a, s)))
                    .collect()
            })
        };
        for (name, s) in ended_here {
            ended(name, Some(s));
        }
        arrays_end(at, block.len);
        C[C_BLOCKS_RELEASED].fetch_add(1, Ordering::Relaxed);
        // (a reserved block's memory goes once no span of it is left either)
        crate::host::retire((block.resource, block.sparse));
        return false;
    }
    if !title {
        C[C_FREED_NEITHER].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: the title frees structure memory at an address that is neither a range its arena \
                 handed out nor a block; the title's function frees it (the first 8 are said)"
            );
        }
        end_at(at);
        arrays_end(at, 1);
    }
    true
}

/// The block a structure the title allocated at `dest` lies in, and the size of the range the
/// title gave it: the arena's size entry for an address in the arena's block (0 for one it did
/// not hand out), the block's size for a block's own address, else 0; with the block's
/// reserved buffer and `dest`'s offset in it. `None`: in no block of ours. Calls the arena's
/// entries, which take a lock of the title's: with no lock of the layer held.
#[allow(clippy::type_complexity)]
fn range_at(dest: u64) -> Option<(ID3D12Resource, u64, Option<(Arc<Sparse>, u64)>)> {
    let in_arena = crate::bvh::in_arena(dest);
    let handed = if in_arena {
        crate::bvh::handed_out(dest)
    } else {
        0
    };
    let mut b = blocks();
    let (&base, block) = b.by_gpu.range_mut(..=dest).next_back()?;
    if dest >= base + block.len {
        return None;
    }
    let range = if in_arena {
        block.arena = true;
        handed
    } else if dest == base {
        block.len
    } else {
        0
    };
    Some((
        block.resource.clone(),
        range,
        block.sparse.clone().map(|s| (s, dest - base)),
    ))
}

/// Where a build or copy of the title's at `dest` goes: its block's buffer, when the host's
/// size `need` fits the range the title gave it ([`range_at`]), with the span of its `need`
/// bytes in a reserved block: taken here, so that they are mapped before the list that writes
/// them runs (a chunk is mapped before the first build into it: mapping a tile into an
/// acceleration structure invalidates its contents). Else refused, counted, and the record at
/// `dest` ends (the title's structure there is not built); refused too where no heap memory can
/// be had for the span (counted by `crate::sparse`). `what`: the kind of call, for the line.
/// With the block and the span, the range itself: a build is checked against it again where it
/// is recorded (larpcity 668486fa).
fn placed(dest: u64, need: u64, what: &'static str) -> Option<(ID3D12Resource, Option<Arc<Span>>, u64)> {
    let refuse = |why: Option<usize>| {
        if let Some(why) = why {
            C[why].fetch_add(1, Ordering::Relaxed);
        }
        map().as_mut().and_then(|m| gone(m, dest));
        None
    };
    match range_at(dest) {
        None | Some((_, 0, _)) => refuse(Some(C_UNPLACED)),
        Some((_, range, _)) if need > range => {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a structure's host size is larger than the range the title gave it; refused \
                     (the first 8 are said)"
                );
            }
            refuse(Some(C_LARGER))
        }
        Some((block, range, None)) => Some((block, None, range)),
        Some((block, range, Some((sparse, at)))) => match sparse.span(at, need) {
            Some(span) => Some((block, Some(Arc::new(span)), range)),
            None => refuse(None),
        },
    }
}

/// Streamed memory's range `[base, base + len)` was reserved (`crate::pager::open`): a
/// structure buffer made before it, whose card range meets it, is counted and said (none is
/// expected: the title makes its structure memory after its pager's).
pub(crate) fn window_opened(base: u64, len: u64) {
    let meets = |gpu: u64, width: u64| gpu < base + len && base < gpu + width;
    let blocks = blocks()
        .by_gpu
        .iter()
        .filter(|(g, b)| meets(**g, b.width))
        .count();
    let slabs = slabs()
        .by_id
        .values()
        .filter(|b| meets(b.gpu, b.len))
        .count();
    let n = (blocks + slabs) as u64;
    if n > 0 {
        MET_AT_OPEN.fetch_add(n, Ordering::Relaxed);
        tracing::warn!(
            n,
            "host ray tracing: structure buffers made before streamed memory's range was reserved meet it"
        );
    }
}

/// The blocks alive: (the arena's: blocks, bytes; the others': blocks, bytes).
#[cfg(feature = "diagnostics")]
fn block_counts() -> (u64, u64, u64, u64) {
    let b = blocks();
    let (arena, other): (Vec<&Block>, Vec<&Block>) = b.by_gpu.values().partition(|b| b.arena);
    let bytes = |v: &[&Block]| v.iter().map(|b| b.width).sum::<u64>();
    (
        arena.len() as u64,
        bytes(&arena),
        other.len() as u64,
        bytes(&other),
    )
}

// ---- heap slots ----
//
// Title view-heap slots that hold a structure view show, at the same host index, the host top
// level at that view's address: for programs that pick their structure from the heap by an
// index they read from memory. A top level's name is its card address and never changes, so
// a slot shows our empty top level until the first build there has run ([`Remake`], once per
// top level), and that address from then on; a build afterwards is in place and changes only
// what the slot keeps ([`shown_built`]). (Before the first build the address holds no
// structure D3D12 may trace; the title's window test leaves the view's address as it is.)

/// A top level, as a heap slot shows it and keeps it: its buffer, the span of its bytes in a
/// reserved block, and the bottom levels it holds.
#[derive(Clone)]
struct Shown {
    resource: ID3D12Resource,
    gpu: u64,
    span: Option<Arc<Span>>,
    holds: Option<Arc<Holds>>,
}

/// The slots, by the title slot's handle: the title address of the top level its view names,
/// and what it shows (`None`: a null view, made before [`Ready`]).
#[derive(Default)]
struct Slots {
    by_handle: HashMap<u64, (u64, Option<Shown>)>,
    /// By title address, the newest top level whose build has finished: what a slot shows.
    built: HashMap<u64, Shown>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slots {}

static HEAP_SLOTS: Mutex<Option<Slots>> = Mutex::new(None);

fn heap_slots() -> std::sync::MutexGuard<'static, Option<Slots>> {
    HEAP_SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts: remakes retired (at a build's submission), remakes run (when it finished), slots made
/// while the host side was not ready, dispatches of programs that read heap structures, those
/// dispatched while no slot showed a structure.
const H_RETIRED: usize = 0;
const H_RUN: usize = 1;
const H_UNREADY: usize = 2;
const H_DISPATCHES: usize = 3;
const H_NONE_SHOWN: usize = 4;
static H: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Makes the host slot at `at` for the title slot `handle`, which holds a structure view of the
/// top level at `title`: a structure view of the newest top level built there, else of our empty
/// one. What the slot keeps; `None` before [`Ready`] is made (the slot is made null, and made
/// again at the first bind of a program that reads it).
pub(crate) fn show(
    handle: u64,
    title: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<ID3D12Resource> {
    let mut s = heap_slots();
    let s = s.get_or_insert_with(Slots::default);
    let shown = s.built.get(&title).cloned().or_else(|| {
        made().map(|r| Shown {
            resource: r.empty.clone(),
            gpu: r.empty_gpu,
            span: None,
            holds: None,
        })
    });
    let Some(shown) = shown else {
        H[H_UNREADY].fetch_add(1, Ordering::Relaxed);
        s.by_handle.insert(handle, (title, None));
        return None;
    };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
                Location: shown.gpu,
            },
        },
    };
    let host = host()?;
    // SAFETY: a slot of our heap; a structure view names no resource.
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at)
    };
    crate::shows::wrote(at, None, "as a structure's view");
    let resource = shown.resource.clone();
    // What it showed before goes once the submissions running now have finished.
    if let Some((_, Some(old))) = s.by_handle.insert(handle, (title, Some(shown))) {
        crate::host::retire(old);
    }
    Some(resource)
}

/// The top level at `dest` was built on `l` into `gpu` (its name), its bytes' span `span`: if
/// the slots of `dest` do not show it yet (its first build), they show it once `l`'s
/// submission has finished ([`Remake`]), the empty top level until then; else they keep what
/// it holds now.
fn shown_built(
    l: &HostList,
    dest: u64,
    resource: &ID3D12Resource,
    gpu: u64,
    span: &Option<Arc<Span>>,
    holds: &Option<Arc<Holds>>,
) {
    {
        let mut s = heap_slots();
        if let Some(s) = s.as_mut()
            && s.built.get(&dest).is_some_and(|b| b.gpu == gpu)
        {
            // Built in place: the slots show this buffer already, and keep what it holds now
            // (the bottom levels of before go once the submissions running now have finished;
            // a list that binds the slots keeps them too, `heap_structures`).
            let shown = s.built.get_mut(&dest).into_iter().chain(
                s.by_handle
                    .values_mut()
                    .filter(|(t, _)| *t == dest)
                    .filter_map(|(_, now)| now.as_mut()),
            );
            for now in shown.filter(|n| n.gpu == gpu) {
                if let Some(old) = std::mem::replace(&mut now.holds, holds.clone()) {
                    crate::host::retire(old);
                }
                if let Some(old) = std::mem::replace(&mut now.span, span.clone()) {
                    crate::host::retire(old);
                }
            }
            return;
        }
    }
    let shown = Shown {
        resource: resource.clone(),
        gpu,
        span: span.clone(),
        holds: holds.clone(),
    };
    l.defer_host(move || {
        H[H_RETIRED].fetch_add(1, Ordering::Relaxed);
        crate::host::retire(Remake {
            dest,
            shown: Some(shown.clone()),
        });
    });
}

/// Dropped when the submission that builds a top level has finished: the slots of `dest` show it.
struct Remake {
    dest: u64,
    shown: Option<Shown>,
}

impl Drop for Remake {
    fn drop(&mut self) {
        let Some(shown) = self.shown.take() else {
            return;
        };
        H[H_RUN].fetch_add(1, Ordering::Relaxed);
        let handles: Vec<u64> = {
            let mut s = heap_slots();
            let s = s.get_or_insert_with(Slots::default);
            let gpu = shown.gpu;
            if let Some(old) = s.built.insert(self.dest, shown) {
                crate::host::retire(old);
            }
            s.by_handle
                .iter()
                .filter(|(_, (title, now))| {
                    *title == self.dest && now.as_ref().is_none_or(|n| n.gpu != gpu)
                })
                .map(|(&h, _)| h)
                .collect()
        };
        // Only a slot that still holds a view of this top level: one the title wrote with
        // another view since leaves the registry.
        let (now, stale): (Vec<u64>, Vec<u64>) = handles
            .into_iter()
            .partition(|&h| crate::descriptor::structure_view_at(h) == Some(self.dest));
        if !stale.is_empty() {
            let mut s = heap_slots();
            if let Some(s) = s.as_mut() {
                for h in &stale {
                    if let Some((_, Some(old))) = s.by_handle.remove(h) {
                        crate::host::retire(old);
                    }
                }
            }
        }
        for handle in now {
            crate::descriptor::remake(handle, crate::descriptor::host::By::Write);
        }
    }
}

/// At a bind of a program that picks structures from the view heap (`shader_replace`, a
/// `.views` file's `heap` line) on `list`: the slots made before the host side was ready are
/// made, and the list keeps what every slot shows and the structure at its title address now
/// (an in-place rebuild changes what a top level holds). False before [`Ready`] is made: the
/// dispatch is dropped (counted for `hash`).
pub(crate) fn heap_structures(list: &HostList, hash: &str) -> bool {
    if made().is_none() {
        count(hash, P_DROPPED);
        return false;
    }
    list.note_rt_read();
    H[H_DISPATCHES].fetch_add(1, Ordering::Relaxed);
    // A slot the title wrote with another view since is let go of here.
    let entries: Vec<(u64, u64)> = heap_slots()
        .as_ref()
        .map(|s| s.by_handle.iter().map(|(&h, &(t, _))| (h, t)).collect())
        .unwrap_or_default();
    let stale: Vec<u64> = entries
        .iter()
        .filter(|&&(h, t)| crate::descriptor::structure_view_at(h) != Some(t))
        .map(|&(h, _)| h)
        .collect();
    let unmade: Vec<u64> = {
        let mut s = heap_slots();
        let s = s.get_or_insert_with(Slots::default);
        for h in &stale {
            if let Some((_, Some(old))) = s.by_handle.remove(h) {
                crate::host::retire(old);
            }
        }
        s.by_handle
            .iter()
            .filter(|(_, (_, now))| now.is_none())
            .map(|(&h, _)| h)
            .collect()
    };
    for handle in unmade {
        crate::descriptor::remake(handle, crate::descriptor::host::By::Write);
    }
    let mut titles: Vec<u64> = Vec::new();
    let mut shown = 0usize;
    if let Some(s) = heap_slots().as_ref() {
        for (title, now) in s.by_handle.values() {
            if let Some(now) = now {
                shown += 1;
                list.keep(&now.resource);
                keep_span(list, &now.span);
                if let Some(holds) = &now.holds {
                    keep_holds(list, holds);
                }
            }
            if !titles.contains(title) {
                titles.push(*title);
            }
        }
    }
    if let Some(m) = map_read().as_ref() {
        for title in &titles {
            if let Some(s) = m.get(title).filter(|s| s.top) {
                list.keep(&s.resource);
                keep_span(list, &s.span);
                if let Some(holds) = &s.holds {
                    keep_holds(list, holds);
                }
            }
        }
    }
    if shown == 0 {
        H[H_NONE_SHOWN].fetch_add(1, Ordering::Relaxed);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                hash,
                "host ray tracing: a program that picks structures from the view heap is dispatched while no heap slot \
                 shows a structure: a slot its records name holds no structure view of the layer's"
            );
        });
    }
    true
}

/// The slots showing a host top level and the empty one, and the [`H`] counts.
#[cfg(feature = "diagnostics")]
fn heap_counts() -> [u64; 7] {
    let (mut host, mut empty) = (0u64, 0u64);
    let empty_gpu = made().map(|r| r.empty_gpu);
    if let Some(s) = heap_slots().as_ref() {
        for (_, now) in s.by_handle.values() {
            match now {
                Some(n) if Some(n.gpu) == empty_gpu => empty += 1,
                Some(_) => host += 1,
                None => {}
            }
        }
    }
    let h = |i: usize| H[i].load(Ordering::Relaxed);
    [
        host,
        empty,
        h(H_RETIRED),
        h(H_RUN),
        h(H_UNREADY),
        h(H_DISPATCHES),
        h(H_NONE_SHOWN),
    ]
}

/// The pool's address ([`SLOT_POOL`]); `None` before [`Ready`] is made.
pub(crate) fn pool() -> Option<u64> {
    Some(made()?.copies.gpu)
}

/// The host address of the sites' counters (`larp_shader::emit::sites::SLOT_RT_COUNTS`).
pub(crate) fn counters() -> Option<u64> {
    made().map(|r| r.counts_gpu)
}

/// A listed program bound with its walks (its translation without queries).
pub(crate) fn walks_bound(hash: &str) {
    count(hash, P_WALKS_BOUND);
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(
            hash,
            "host ray tracing: a program with query sites runs with its walks (its translation says why)"
        );
    }
}

/// A program that reads title memory by address and traces no host structure is bound for a
/// dispatch: one of the title's programs with a node test that is neither in the site table
/// nor replaced, whose walks read title memory where nothing
/// builds a structure. The first of each program is said once; diagnostics builds count the
/// dispatches by program for the report.
pub(crate) fn walks_unbuilt(hash: &str) {
    {
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.iter().any(|h| h == hash) {
            said.push(hash.to_owned());
            tracing::warn!(
                hash,
                "host ray tracing: a program runs with its walks of the console's structures, which nothing builds"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let mut u = UNBUILT.lock().unwrap_or_else(|e| e.into_inner());
        match u.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1 += 1,
            None => u.push((hash.to_owned(), 1)),
        }
    }
}

/// [`walks_unbuilt`]'s dispatches since the last report: program, count.
#[cfg(feature = "diagnostics")]
static UNBUILT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

// ---- the hooks ----

/// Reads a `T` of title memory.
fn read<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_into(at as *const u8, bytes).then_some(v)
}

/// One structure of a call, as the host builds it.
struct Job {
    dest: u64,
    /// A rehydrate's: what it is built from ([`content_key`]).
    key: Option<[u64; 2]>,
    /// A build's: the range the title gave its destination ([`placed`]); 0 where none was read.
    range: u64,
    top: bool,
    flags: u32,
    count: u32,
    /// Bottom level: the geometry descriptions (host addresses).
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    /// Bottom level: packed index buffers to decode (geometry, source, triangles, corner swap).
    decodes: Vec<(usize, (u64, u64), u32, bool)>,
    /// Bottom level: its decoded indices kept for its updates ([`Kept`]): an update's taken from
    /// the structure it updates in place of [`decodes`](Job::decodes), a full build's made by it.
    kept: Option<Arc<Kept>>,
    /// Bottom level: quantised positions (vertex format 16) to decode (geometry, source of the
    /// header and vertices, vertices, stride).
    positions: Vec<(usize, (u64, u64), u32, u32)>,
    /// Bottom level: each geometry's 3x4 transform (geometry, title address, its 48 bytes as
    /// read at the call), put in the list's upload memory where the build reads it
    /// ([`place_transforms`]). The title writes a transform only where it makes the record
    /// that holds it (`rt_MakeBvhRecord_Prebuild`, `rt_make_blob_bvh_record`,
    /// `rt_bvh_record_copy`), before it hands the record to the call, in memory of the
    /// coherent heap no object holds; nothing on the GPU but the builder reads it.
    transforms: Vec<(usize, u64, [u32; 12])>,
    /// Top level: the title's instance array (host address, its bias from 16 bytes).
    instances: Option<(u64, u32)>,
    /// Top level: its instance array's range ([`instance_array`]).
    array: Option<Arc<Range>>,
    /// The host's sizes of the structure, built in full ([`size_job`]).
    info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    /// A build's: the [`Block`] its destination lies in ([`placed`]). `None` for a rehydrate's
    /// (a prebuilt structure, in a [`Slab`]).
    block: Option<ID3D12Resource>,
    /// A build's in a reserved block: the span of its destination's bytes, and the bytes it was
    /// taken for ([`placed`]).
    span: Option<(Arc<Span>, u64)>,
    /// A build's: its range of the title's scratch buffer, the host address and the bytes
    /// ([`title_scratch`]). `None` for a rehydrate's: the title gives a rehydrate no scratch,
    /// and the layer's own is used.
    scratch: Option<(u64, u64)>,
    /// Where the title asks for the structure's compacted size (its post-build
    /// descriptions' destinations).
    posts: Vec<u64>,
    /// Top level: the title's instance descriptions as read at the call, for the report.
    #[cfg(feature = "diagnostics")]
    described: Vec<[u32; 16]>,
    /// Bottom level: where each geometry's triangles are in title memory, for the report.
    #[cfg(feature = "diagnostics")]
    sources: Vec<Source>,
}

/// In place of the DLL's `BuildRaytracingAccelerationStructureBatched2X(list, count, descs)`:
/// the title's asks for compacted sizes (the descriptions' post-build information) are
/// answered from the host structures.
///
/// Each structure is built at its destination, in the block of the title's structure memory
/// it lies in, when its host size fits the range the title gave it ([`placed`], decided here,
/// where no lock of the layer is held: the arena's entries take a lock of the title's), with
/// the scratch the title gave it ([`title_scratch`]).
pub(crate) fn built(list: usize, count: u32, descs: *const u8) {
    let Some(ready) = ready() else { return };
    C[C_CALL_BUILDS].fetch_add(1, Ordering::Relaxed);
    let call = Call::of(u64::from(count));
    let count = u64::from(count.min(4096));
    let descs = descs as u64;
    // Every description's scratch address (+0x28): each build's range ends where the next of
    // the call begins.
    // (All of them in one read; one by one only where some of it is not there.)
    let all = records::<10>(descs, count as usize)
        .unwrap_or_else(|| (0..count).map(|i| read::<[u64; 10]>(descs + i * 80).unwrap_or_default()).collect());
    let scratches: Vec<u64> = all.iter().map(|d| d[5]).collect();
    let mut jobs = Vec::new();
    let named: Vec<(usize, &[u64; 10])> = all.iter().enumerate().filter(|d| d.1[0] != 0).collect();
    let made = several(&named, |&(_, d)| {
        let posts = post_asks(d[6] as u32, d[7]);
        sized(ready, d[0], [d[1], d[2], d[3]], |job| job.posts = posts)
    });
    for ((i, d), made) in named.into_iter().zip(made) {
        let dest = d[0];
        if let Some(mut job) = made.taken() {
            // An update writes where its source stands and needs the source's bytes (D3D12: "the
            // memory requirement for the output acceleration structure is the same as in the
            // input"), not a full build's: the title updates a compacted structure in the range
            // it allocated at the compacted size. An update with no structure to update is made
            // a full build ([`record_jobs`]) and needs a full build's.
            let standing = (job.flags & 0x20 != 0)
                .then(|| {
                    map_read()
                        .as_ref()
                        .and_then(|m| m.get(&dest))
                        .filter(|s| s.top == job.top && s.updatable)
                        .map(|s| s.size)
                })
                .flatten();
            let (need, what) = match standing {
                Some(size) => (size, "an update"),
                None if job.flags & 0x20 != 0 => (
                    job.info.ResultDataMaxSizeInBytes,
                    "an update with no structure, a full build",
                ),
                None => (job.info.ResultDataMaxSizeInBytes, "a build"),
            };
            let Some((block, span, range)) = placed(dest, need, what) else {
                continue;
            };
            job.range = range;
            let Some(scratch) = title_scratch(dest, scratches[i], &scratches) else {
                continue;
            };
            job.block = Some(block);
            job.span = span.map(|s| (s, need));
            job.scratch = Some(scratch);
            jobs.push(job);
        }
    }
    took(2, call.0);
    record(list, jobs, false);
}

/// The scratch the title gave the build of the structure at `dest`: its address `at` in the
/// title's scratch buffer (`rt_BuildBvhBatch_dup` hands each build of a batch the next range
/// of it, on 256 bytes, of the size its prebuild returned, the host's), as the host address
/// of the buffer's copy, and the bytes to the next build's range in the same call (`all`, the
/// call's scratch addresses) or to the buffer's end. The title's buffer is memory the card
/// owns (`gbuf_new_rw_transient`: the alias pool or the write-combined heap), whose copy is a
/// buffer in the card's memory with unordered access that nothing copies in or out
/// (`crate::shadow`, `owned_copy`), kept by the list it is used on; between batches that
/// reuse the buffer the title puts an unordered access barrier, as on the console. Refused,
/// counted (the record at `dest` ends), when the description names no scratch, the address
/// is in no memory the card owns, or its host address is not on 256 bytes.
fn title_scratch(dest: u64, at: u64, all: &[u64]) -> Option<(u64, u64)> {
    let refuse = |why: usize| {
        C[why].fetch_add(1, Ordering::Relaxed);
        map().as_mut().and_then(|m| gone(m, dest));
        None
    };
    if at == 0 {
        return refuse(C_SCRATCH_NONE);
    }
    let Some(copy) = crate::shadow::find(at, 1).filter(|c| c.owned()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: a build's scratch is not in memory the card owns; refused"
            );
        });
        return refuse(C_SCRATCH_NOT_OWNED);
    };
    let left = copy.left(at);
    let range = all
        .iter()
        .filter(|&&s| s > at)
        .min()
        .map_or(left, |&next| (next - at).min(left));
    let gpu = copy.gpu(at);
    // D3D12 wants a build's scratch on 256 bytes; the title's are (its cursor steps by 256 from
    // its buffer's start), so the host's are when the copy begins where the title's buffer does.
    if !gpu.is_multiple_of(256) {
        return refuse(C_SCRATCH_UNALIGNED);
    }
    COPIES.with(|c| c.borrow_mut().push((copy, at, range)));
    Some((gpu, range))
}

/// The compacted-size asks of the 80-byte build description at `d`: its post-build
/// descriptions (count at +0x30, pointer at +0x38; each D3D12's 16 bytes, the destination
/// then the info type). Asks of another type are counted and not answered (the first of each
/// type said once).
fn post_asks(n: u32, at: u64) -> Vec<u64> {
    let mut asks = Vec::new();
    for p in 0..u64::from(n.min(16)) {
        let Some([dest, kind]) = read::<[u64; 2]>(at + p * 16) else {
            continue;
        };
        let kind = kind as u32;
        if dest == 0 {
            continue;
        }
        if kind == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE.0 as u32 {
            C[C_POST_ASKED].fetch_add(1, Ordering::Relaxed);
            asks.push(dest);
            continue;
        }
        C[C_POST_OTHER_TYPE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&kind) {
            said.push(kind);
            tracing::warn!(
                kind,
                dest = format_args!("{dest:#x}"),
                "host ray tracing: the title asks for post-build information of a type other \
                 than the compacted size; not answered"
            );
        }
    }
    asks
}

// ---- prebuilt structures asked for again ----
//
// The title rehydrates a blob again while its resource is loaded, and in one stretch of a drive
// (2026-12-19, 17:28 to 17:39) it did so by the hundred a frame: 215,000 structures were
// replaced before their compaction, against 2,000 in the hour before; ray tracing's memory went
// from 0.4 to 1.1 GB (each is built at the host's full size first), the card 0.8 to 1 GB past its
// budget, and four windows of 5 s in five had a frame over 100 ms. On the console a rehydrate is
// a pass over bytes that are there; here it is a build. So one of the same geometry, byte for
// byte, as the structure that stands there, which the card is known to have built, builds
// nothing. And a compacted structure whose memory the title took back is kept a while, for the
// same geometry loaded again.

/// Rehydrates asked for; of them those whose structure stood there, built and unchanged; those
/// given a structure kept of the same geometry; those built again in place as the card was not
/// yet known to have built the one before; prebuilt structures ended with their memory.
static REUSE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const R_ASKED: usize = 0;
const R_STOOD: usize = 1;
const R_TAKEN: usize = 2;
const R_AGAIN: usize = 3;
const R_ENDED: usize = 4;

/// `LARP_RT_REUSE=0`: every rehydrate builds, as before.
fn reuse() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = std::env::var("LARP_RT_REUSE").as_deref().map(str::trim) != Ok("0");
        tracing::info!(on, "host ray tracing: a prebuilt structure asked for again with the same geometry is not built again (LARP_RT_REUSE=0 off)");
        on
    });
    *ON
}

/// Compacted prebuilt structures whose memory the title took back, oldest first, and their
/// bytes on the card (at most [`LET_GO_MOST`], none past the card's target).
static LET_GO: Mutex<(std::collections::VecDeque<([u64; 2], Structure)>, u64)> =
    Mutex::new((std::collections::VecDeque::new(), 0));
const LET_GO_MOST: u64 = 48 << 20;

/// The bytes on the card a structure kept in [`LET_GO`] holds.
fn kept_bytes(s: &Structure) -> u64 {
    s.size + s.range.as_ref().map_or(0, |r| r.len)
}

/// Whether the card is known to have built `s`, a prebuilt structure no update changed: it is
/// compacted (its copy has run), or its build's size is written.
fn known_built(s: &Structure) -> bool {
    !s.top
        && s.lease.is_some()
        && s.updated.is_none()
        && s.range.is_some()
        && (!s.compactable || s.compacted.as_ref().is_some_and(|c| Structure::qword(c) != 0))
}

/// Whether the structure at `dest` is one of the geometry `key`, built.
fn stands_built(dest: u64, key: [u64; 2]) -> bool {
    let stood = map_read()
        .as_ref()
        .and_then(|m| m.get(&dest))
        .is_some_and(|s| s.key == Some(key) && known_built(s));
    if stood {
        REUSE[R_STOOD].fetch_add(1, Ordering::Relaxed);
    }
    stood
}

/// A structure of the geometry `key` kept in [`LET_GO`] stands at `dest` from now on, if there
/// is one: it is that name's alone.
fn taken_back(dest: u64, key: [u64; 2]) -> bool {
    let found = {
        let mut kept = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = kept.0.iter().rposition(|(k, _)| *k == key) else { return false };
        let found = kept.0.remove(at).map(|(_, s)| s);
        kept.1 -= found.as_ref().map_or(0, kept_bytes);
        found
    };
    let Some(found) = found else { return false };
    put(map().get_or_insert_with(BTreeMap::new), dest, found);
    REUSE[R_TAKEN].fetch_add(1, Ordering::Relaxed);
    true
}

/// The memory a prebuilt structure is named by was taken back: `s` is kept ([`LET_GO`]) if it is
/// compacted and the card has room, else comes back to be dropped, with those it pushes out.
fn let_go(s: Structure) -> Vec<Structure> {
    REUSE[R_ENDED].fetch_add(1, Ordering::Relaxed);
    let room = crate::cardmem::may_grow(0);
    let mut kept = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    match s.key.filter(|_| room && !s.compactable && known_built(&s)) {
        Some(key) => {
            kept.1 += kept_bytes(&s);
            kept.0.push_back((key, s));
        }
        None => out.push(s),
    }
    let most = if room { LET_GO_MOST } else { 0 };
    while kept.1 > most {
        let Some((_, old)) = kept.0.pop_front() else { break };
        kept.1 -= kept_bytes(&old);
        out.push(old);
    }
    out
}

/// A hash of bytes given in parts of 64 (the last part padded with zeros; lengths are the
/// caller's to add). A step takes each of eight words into a lane of its own by operations that
/// lose nothing, so bytes that differ in one part only never give the same lanes.
struct Content([u64; 8]);

impl Content {
    const ODD: [u64; 8] = [
        0x9E37_79B1_85EB_CA87,
        0xC2B2_AE3D_27D4_EB4F,
        0x1656_67B1_9E37_79F9,
        0x85EB_CA77_C2B2_AE63,
        0x27D4_EB2F_1656_67C5,
        0xA076_1D64_78BD_642F,
        0xE703_7ED1_A0B4_28DB,
        0x8EBC_6AF0_9C88_C6E3,
    ];

    fn new() -> Self {
        Content(Self::ODD)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        let (parts, rest) = bytes.as_chunks::<64>();
        for part in parts {
            self.part(part);
        }
        if !rest.is_empty() {
            let mut last = [0u8; 64];
            last[..rest.len()].copy_from_slice(rest);
            self.part(&last);
        }
    }

    fn part(&mut self, part: &[u8; 64]) {
        let (words, _) = part.as_chunks::<8>();
        for ((lane, word), odd) in self.0.iter_mut().zip(words).zip(Self::ODD) {
            *lane = (*lane ^ u64::from_le_bytes(*word)).wrapping_mul(odd).rotate_left(29);
        }
    }

    fn words(&mut self, words: [u64; 8]) {
        for ((lane, word), odd) in self.0.iter_mut().zip(words).zip(Self::ODD) {
            *lane = (*lane ^ word).wrapping_mul(odd).rotate_left(29);
        }
    }

    fn done(&self) -> [u64; 2] {
        let mix = |mut x: u64| {
            x ^= x >> 32;
            x = x.wrapping_mul(0xD6E8_FEB8_6659_FD93);
            x ^= x >> 32;
            x = x.wrapping_mul(0xD6E8_FEB8_6659_FD93);
            x ^ (x >> 32)
        };
        let fold = |seed: u64| self.0.iter().fold(seed, |h, &lane| mix(h ^ lane).wrapping_mul(Self::ODD[0]).rotate_left(17));
        [fold(1), fold(0x5851_F42D_4C95_7F2D)]
    }
}

/// The most bytes of geometry a key is made of: a larger structure is built each time.
const KEY_MOST: u64 = 8 << 20;

/// What the bottom level of the inputs at `inputs` (a rehydrate's) is built from: its flags, and
/// of each geometry its description but the addresses, and the bytes there: transform, indices,
/// vertices and their header. `None` (it is then built): a top level, inputs the build refuses,
/// bytes that cannot be read or that a program may have written on the card, or too many.
fn content_key(inputs: [u64; 3]) -> Option<[u64; 2]> {
    let h = header_of(inputs).ok().filter(|h| !h.top && h.count > 0 && h.count <= MOST_GEOMETRIES)?;
    let mut content = Content::new();
    content.words([u64::from(h.flags & !0x20), u64::from(h.count), 0, 0, 0, 0, 0, 0]);
    let mut total = 0u64;
    let mut take = |content: &mut Content, at: u64, len: u64| -> Option<()> {
        thread_local! {
            static BYTES: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        total += len;
        if total > KEY_MOST {
            return None;
        }
        let from = crate::pieces::readable_unwritten(at, len, crate::pieces::Reader::Header)?;
        // (memory the GPU owns: title memory has not its bytes)
        if crate::regions::touches_taken(from as usize, len as usize) {
            return None;
        }
        BYTES.with_borrow_mut(|bytes| {
            // (parts of 64 KiB: whole 64-byte parts but at the end)
            bytes.resize(64 << 10, 0);
            let mut done = 0;
            while done < len {
                let n = (len - done).min(bytes.len() as u64) as usize;
                if !crate::host::read_into((from + done) as *const u8, &mut bytes[..n]) {
                    return None;
                }
                content.bytes(&bytes[..n]);
                done += n as u64;
            }
            Some(())
        })
    };
    for (i, d) in (0u64..).zip(&records::<7>(h.descs, h.count as usize)?) {
        let g = describe(d, 0).ok()?;
        let index_len = match g.index_format {
            0 => 0,
            57 => u64::from(g.indices) * 2,
            42 => u64::from(g.indices) * 4,
            _ => match crate::bvh::packed_indices(g.ib) {
                0 => return None,
                n => n,
            },
        };
        let (vertices_at, vertices_len) = match (g.vertices, g.vertex_format) {
            (0, _) => (0, 0),
            (n, f) => {
                let len = u64::from(n - 1) * g.stride + vertex_bytes(f);
                if f == 16 { (g.vb.checked_sub(HEADER)?, len + HEADER) } else { (g.vb, len) }
            }
        };
        content.words([
            g.desc.Flags.0 as u64 | u64::from(g.swap) << 32,
            u64::from(g.index_format) | u64::from(g.vertex_format) << 32,
            u64::from(g.indices) | u64::from(g.vertices) << 32,
            g.stride,
            u64::from(g.transform != 0),
            index_len,
            vertices_len,
            i,
        ]);
        if g.transform != 0 {
            take(&mut content, g.transform, 48)?;
        }
        if index_len > 0 {
            take(&mut content, g.ib, index_len)?;
        }
        if vertices_len > 0 {
            take(&mut content, vertices_at, vertices_len)?;
        }
    }
    Some(content.done())
}

/// In place of the DLL's `RehydrateRaytracingAccelerationStructureBatched2X(list, count, descs,
/// cpu)`: full builds from the descriptions' inputs. Diagnostics builds also count the opaque
/// bits of the dehydrated leaves against the geometries' flags ([`leaf_flags`]).
pub(crate) fn rehydrated(list: usize, count: u32, descs: *const u8, cpu: *const u64) {
    let Some(ready) = ready() else { return };
    C[C_CALL_REHYDRATES].fetch_add(1, Ordering::Relaxed);
    let call = Call::of(u64::from(count));
    #[cfg(not(feature = "diagnostics"))]
    let _ = cpu;
    let mut jobs = Vec::new();
    // (the description's index, its address, its destination)
    let count = u64::from(count.min(4096));
    let descs = descs as u64;
    let all = records::<6>(descs, count as usize)
        .unwrap_or_else(|| (0..count).map(|i| read::<[u64; 6]>(descs + i * 48).unwrap_or_default()).collect());
    let dests: Vec<(u64, u64, u64)> =
        (0u64..).zip(&all).filter(|d| d.1[0] != 0).map(|(i, d)| (i, descs + i * 48, d[0])).collect();
    let inputs = |i: u64| {
        let d = &all[i as usize];
        [d[1], d[2], d[3]]
    };
    // A rehydrate where a structure stands: the title rehydrates a blob again while its
    // resource is loaded (or names one where its memory was not seen taken back).
    let over = map_read()
        .as_ref()
        .map_or(0, |m| dests.iter().filter(|e| m.contains_key(&e.2)).count());
    C[C_REHYDRATE_OVER].fetch_add(over as u64, Ordering::Relaxed);
    REUSE[R_ASKED].fetch_add(dests.len() as u64, Ordering::Relaxed);
    let keys: Vec<Option<[u64; 2]>> =
        if reuse() { several(&dests, |&(i, _, _)| {
            let began = std::time::Instant::now();
            let key = content_key(inputs(i));
            spent(2, began);
            key
        }) } else { vec![None; dests.len()] };
    // (One after the other, as the title names them: a structure kept is one name's.)
    let left: Vec<_> = dests
        .into_iter()
        .zip(keys)
        .filter(|&((.., dest), key)| !key.is_some_and(|key| stands_built(dest, key) || taken_back(dest, key)))
        .collect();
    let made = several(&left, |&((i, _, dest), key)| {
        sized(ready, dest, inputs(i), |job| {
            job.key = key;
            job.flags = prebuilt_flags(job.flags & !0x20);
        })
    });
    for (&((i, d, _), _), made) in left.iter().zip(made) {
        #[cfg(not(feature = "diagnostics"))]
        let _ = (i, d);
        if let Some(job) = made.taken() {
            #[cfg(feature = "diagnostics")]
            leaf_flags(&job, d, cpu as u64, i);
            jobs.push(job);
        }
    }
    took(2, call.0);
    record(list, jobs, true);
}

/// Whether the pass that writes the instance array at `at` of the pool waits for the work before it: the
/// call's first one, and one that writes an array the call has written since the last wait. `written` holds those.
fn waits_before(written: &mut Vec<u64>, at: u64) -> bool {
    let waits = written.is_empty() || written.contains(&at);
    if waits {
        written.clear();
    }
    written.push(at);
    waits
}

/// The room `count` instances take in the call's buffer: 64 bytes each, the next top level's beginning on
/// 256 (a build wants its descriptions on 16).
fn instances_len(count: u32) -> u64 {
    (u64::from(count) * 64).next_multiple_of(256)
}

/// Says each set of build flags the title gives once for each kind of build (0 top level, 1 update, 2 whole).
fn flags_seen(kind: usize, flags: u32) {
    static SAID: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];
    let bit = 1u64 << (flags & 0x3F);
    if SAID[kind].load(Ordering::Relaxed) & bit == 0 && SAID[kind].fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        let kind = ["a top level", "an update", "a whole build"][kind];
        tracing::info!(flags = format_args!("{flags:#x}"), kind, "host ray tracing: build flags (1 updatable, 2 compactable, 4 fast trace, 8 fast build, 0x10 little memory, 0x20 an update)");
    }
}

/// The flags a prebuilt structure is built with, `flags` the title's. On the console it was made
/// offline, better than any built there while the game runs (GDKX, "Best practices for raytracing":
/// split triangles, a full search for quads), and a rehydrate only fills it in; ours is built here
/// once and traced for as long as it stands. So for tracing, not for building, as D3D12 advises for
/// geometry that stands still; one that takes updates keeps the title's flags, which those must
/// match. `LARP_RT_FAST_TRACE=0`: the title's flags.
fn prebuilt_flags(flags: u32) -> u32 {
    const FAST_TRACE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE.0 as u32;
    const FAST_BUILD: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD.0 as u32;
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_RT_FAST_TRACE").as_deref().map(str::trim) != Ok("0"));
    // (Each set of flags once: which the title gives.)
    static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let bit = 1u64 << (flags & 0x3F);
    if SAID.load(Ordering::Relaxed) & bit == 0 && SAID.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        tracing::info!(flags = format_args!("{flags:#x}"), on = *ON, "host ray tracing: flags of a prebuilt structure (LARP_RT_FAST_TRACE)");
    }
    if *ON && flags & ALLOW_UPDATE == 0 { flags & !FAST_BUILD | FAST_TRACE } else { flags }
}

/// In place of the DLL's `CopyRaytracingAccelerationStructure(list, dest, source, mode)`: a
/// copy in the compacting mode (D3D12's, 1) of a source built with `ALLOW_COMPACTION` whose
/// compacted size the card has written compacts the host structure to that size; any other
/// copy is a clone, counted by why. The copy is made at its destination, in its block, when
/// its size fits the range the title gave it ([`placed`]).
pub(crate) fn copied(list: usize, dest: u64, source: u64, mode: u32) {
    let Some(ready) = ready() else { return };
    const COMPACT: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT.0 as u32;
    C[C_CALL_COPIES].fetch_add(1, Ordering::Relaxed);
    if mode != COMPACT && mode != D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32 {
        C[C_COPY_OTHER_MODE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&mode) {
            said.push(mode);
            tracing::warn!(
                mode,
                "host ray tracing: a structure copy of a mode other than clone and compact; made as a clone"
            );
        }
    }
    // The compacted size when this copy compacts, read once (the card writes it), and the
    // bytes the copy needs: the map is not held over the title's arena entries ([`placed`]).
    let sized = map_read()
        .as_ref()
        .and_then(|m| m.get(&source))
        .map(|from| {
            let compact = (mode == COMPACT)
                .then(|| {
                    if !from.compactable {
                        C[C_COMPACT_UNFLAGGED].fetch_add(1, Ordering::Relaxed);
                        return None;
                    }
                    let n = from.compacted_size();
                    if n.is_none() {
                        C[C_COMPACT_UNREAD].fetch_add(1, Ordering::Relaxed);
                    }
                    n
                })
                .flatten();
            (compact, compact.unwrap_or(from.size))
        });
    let Some((compact, size)) = sized else {
        C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
        map().as_mut().and_then(|m| gone(m, dest));
        return;
    };
    // At the destination, in its block, when it fits the range the title gave it.
    let Some((block, span, _)) = placed(
        dest,
        size,
        if compact.is_some() {
            "a compaction copy"
        } else {
            "a copy"
        },
    ) else {
        return;
    };
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        let mut m = map();
        let m = m.get_or_insert_with(BTreeMap::new);
        let Some(from) = m.get(&source) else {
            C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
            gone(m, dest);
            return;
        };
        let (from_gpu, top, holds) = (from.gpu, from.top, from.holds.clone());
        // A compacted structure takes updates as its source did (D3D12 keeps in it what an
        // update needs while ALLOW_UPDATE is set, and an update's output needs its input's
        // bytes: the title updates it in place, in the range of the compacted size) and is not
        // compacted again; a clone keeps the source's flags and compacted size.
        let (updatable, compactable, compacted, updated) = match compact {
            Some(_) => (from.updatable, false, None, None),
            None => (
                from.updatable,
                from.compactable,
                from.compacted.clone(),
                from.updated.clone(),
            ),
        };
        if let Some(n) = compact {
            C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
            C[C_COMPACTED_FROM].fetch_add(from.size, Ordering::Relaxed);
            C[C_COMPACTED_TO].fetch_add(n, Ordering::Relaxed);
        }
        let (from_resource, from_span) = (from.resource.clone(), from.span.clone());
        let from_indices = from.indices.clone();
        let (from_range, ranges) = (from.range.clone(), from.ranges.clone());
        // The list's List7 (cast once when the list was made) as List4: an AddRef, no QueryInterface.
        let l4 = ID3D12GraphicsCommandList4::clone(&l.list7);
        let (resource, gpu) = (block, dest);
        // The copy's positions: the destination's own range again where it holds them, else a
        // new one.
        let fits = |s: &Structure| {
            s.range
                .as_ref()
                .zip(from_range.as_ref())
                .is_some_and(|(d, f)| d.len >= f.len)
        };
        let range = from_range.as_ref().and_then(|f| {
            let own = m
                .get(&dest)
                .filter(|s| s.top == top && fits(s))
                .and_then(|s| s.range.clone());
            own.or_else(|| allocate(f.len, f.triangles, f.array))
        });
        if top && from_range.is_some() && range.is_none() {
            // No room for the instance array: no host structure.
            gone(m, dest);
            return;
        }
        let how = if compact.is_some() {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE
        };
        let copy_positions = from_range.is_some() && range.is_some();
        let (pre_targets, pre_len) = pre_copy_uav_targets(
            &from_resource,
            &resource,
            copy_positions.then_some(&ready.copies._pool),
        );
        let pre_barriers = pre_targets.map(uav_barrier_for);
        l.noted_barrier();
        l.note_rt_write();
        // SAFETY: an open list; both structures (and the process-lifetime positions pool)
        // live while the list holds them.
        unsafe {
            l4.ResourceBarrier(&pre_barriers[..pre_len]);
            l4.CopyRaytracingAccelerationStructure(gpu, from_gpu, how);
        }
        if let (Some(f), Some(r)) = (&from_range, &range) {
            let copies = &ready.copies;
            copies.copy.bind(l);
            let quads = (f.len / 16) as u32;
            let groups = quads.div_ceil(64).clamp(1, MOST_GROUPS);
            // SAFETY: an open list; the pool lives as long as the process, both ranges while
            // the list holds them.
            unsafe {
                let constants = [f.at as u32, r.at as u32, quads, groups * 64];
                l.list
                    .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
                l.list.Dispatch(groups, 1, 1);
            }
            l.hold(Box::new([f.clone(), r.clone()]));
            state.host_compute_lost();
            POS[X_COPIED].fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: an open list; targeted UAV barriers on the written AS (and positions pool if copied).
        unsafe {
            if copy_positions {
                l4.ResourceBarrier(&[uav_barrier_for(&resource), uav_barrier_for(&ready.copies._pool)]);
            } else {
                l4.ResourceBarrier(&[uav_barrier_for(&resource)]);
            }
        }
        l.keep(&from_resource);
        l.keep(&resource);
        keep_span(l, &from_span);
        keep_span(l, &span);
        put(
            m,
            dest,
            Structure {
                resource,
                gpu,
                size,
                lease: None,
                span,
                top,
                updatable,
                holds,
                range,
                ranges,
                compactable,
                compacted,
                updated,
                indices: from_indices,
                key: None,
            },
        );
        C[C_COPIES].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        if top {
            with(&TOPS, |m| {
                if let Some(d) = m.get(&source).cloned() {
                    m.insert(dest, d);
                }
            });
        } else {
            with(&MADE, |m| {
                let geometries = m
                    .get(&source)
                    .map(|f| f.geometries.clone())
                    .unwrap_or_default();
                m.insert(
                    dest,
                    Made {
                        how: format!("copied from {source:#x}"),
                        geometries,
                    },
                );
            });
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// From this many structures of a call on their descriptions are read on [`crate::beside`]'s threads
/// too. A structure takes 50 us and more in the game (2026-12-23: its geometry's bytes come from the
/// PC's memory, up to hundreds of KB), a call to another thread some microseconds; and a call of the
/// title's has eight on average, seldom the 24 this began at.
const TOGETHER: usize = 3;

/// `LARP_RT_BESIDE=0`: a call's structures are prepared on its own thread alone.
fn beside() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| crate::beside::on() && std::env::var("LARP_RT_BESIDE").as_deref().map(str::trim) != Ok("0"));
    *ON
}

/// `of` each of `items`, in their order: many of them on this thread and three beside it. The title
/// has hundreds built in one call as an area loads, whose reading, hashing and sizing need nothing of
/// each other.
fn several<T: Sync, R: Send>(items: &[T], of: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < TOGETHER || !beside() {
        return items.iter().map(of).collect();
    }
    // (One by one while few: a large one must not have others wait behind it.)
    let at_once = if items.len() < 64 { 1 } else { 4 };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, Vec<R>)>> = Mutex::new(Vec::new());
    let share = || {
        loop {
            let from = next.fetch_add(at_once, Ordering::Relaxed);
            let Some(some) = items.get(from..(from + at_once).min(items.len())).filter(|s| !s.is_empty()) else { return };
            let made: Vec<R> = some.iter().map(&of).collect();
            done.lock().unwrap_or_else(|e| e.into_inner()).push((from, made));
        }
    };
    {
        // SAFETY: joined at the end of this block, before what the shares borrow ends.
        let beside: Vec<_> = (0..3.min(items.len() - 1)).map(|_| unsafe { crate::beside::part(Box::new(share)) }).collect();
        share();
        drop(beside);
    }
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_unstable_by_key(|d| d.0);
    let made: Vec<R> = done.into_iter().flat_map(|d| d.1).collect();
    assert_eq!(made.len(), items.len(), "a share of a call's structures was lost");
    made
}

/// A structure's job as a thread made it, with the host copies it reads ([`COPIES`]).
struct Sized {
    job: Option<Job>,
    copies: Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
}
// SAFETY: what a job holds of D3D12's is free-threaded, the rest plain data and counted references.
unsafe impl Send for Sized {}

impl Sized {
    /// The job, its copies this thread's to bring up to date ([`record`]).
    fn taken(self) -> Option<Job> {
        COPIES.with(|c| c.borrow_mut().extend(self.copies));
        self.job
    }
}

/// [`job`], `with` what the call says of it, and [`size_job`]: on any thread.
fn sized(ready: &Ready, dest: u64, inputs: [u64; 3], with: impl FnOnce(&mut Job)) -> Sized {
    // (This thread may be the call's own, which has the copies of the jobs before.)
    let before = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let began = std::time::Instant::now();
    let mut job = job(dest, inputs);
    spent(0, began);
    if let Some(job) = &mut job {
        with(job);
        let began = std::time::Instant::now();
        size_job(ready, job);
        spent(1, began);
    }
    Sized { job, copies: COPIES.with(|c| std::mem::replace(&mut *c.borrow_mut(), before)) }
}

/// The host form of the D3D12 inputs at `inputs` (type, flags, count, layout, pointer) for a
/// structure at `dest`; `None` (the structure loses any host structure it had) when refused.
fn job(dest: u64, inputs: [u64; 3]) -> Option<Job> {
    let refuse = |r: Refusal| -> Option<Job> {
        r.count();
        map().as_mut().and_then(|m| gone(m, dest));
        None
    };
    let Header {
        top,
        flags,
        count,
        descs: at,
    } = match header_of(inputs) {
        Ok(h) => h,
        Err(r) => return refuse(r),
    };
    let mut job = Job {
        dest,
        key: None,
        top,
        flags,
        count,
        geometries: Vec::new(),
        decodes: Vec::new(),
        kept: None,
        positions: Vec::new(),
        transforms: Vec::new(),
        instances: None,
        array: None,
        info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default(),
        block: None,
        span: None,
        range: 0,
        scratch: None,
        posts: Vec::new(),
        #[cfg(feature = "diagnostics")]
        described: Vec::new(),
        #[cfg(feature = "diagnostics")]
        sources: Vec::new(),
    };
    if count == 0 {
        return Some(job);
    }
    if top {
        // 64-byte instance descriptions in title memory.
        let len = u64::from(count) * 64;
        let Some(copy) = crate::shadow::find(at, len).filter(|c| c.left(at) >= len) else {
            return refuse(Refusal::NoCopy);
        };
        let gpu = copy.gpu(at);
        if gpu % 4 != 0 {
            return refuse(Refusal::Alignment);
        }
        job.instances = Some((gpu, (gpu & 15) as u32));
        #[cfg(feature = "diagnostics")]
        {
            let mut d = vec![[0u32; 16]; count.min(1 << 16) as usize];
            // SAFETY: plain data of that many bytes.
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), d.len() * 64)
            };
            // Title memory holds the descriptions as the CPU wrote them, which is
            // what the build reads, also when the ring member is a buffer the GPU
            // owns (its shader writes come after the build): not a stale read.
            if crate::host::read_title(at as *const u8, bytes) {
                job.described = d;
            }
        }
        COPIES.with(|c| c.borrow_mut().push((copy, at, len)));
        return Some(job);
    }
    let mut copies = Vec::new();
    let Some(described) = records::<7>(at, count.min(MOST_GEOMETRIES) as usize) else {
        return refuse(Refusal::Unreadable);
    };
    GEOMETRIES.fetch_add(described.len() as u64, Ordering::Relaxed);
    for g in &described {
        match geometry(g, &mut copies) {
            Ok((g, decode, positions, transform, seen)) => {
                if let Some((source, triangles, swap)) = decode {
                    job.decodes
                        .push((job.geometries.len(), source, triangles, swap));
                }
                if let Some((source, stride)) = positions {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let vertices = unsafe { g.Anonymous.Triangles.VertexCount };
                    job.positions
                        .push((job.geometries.len(), source, vertices, stride));
                }
                if let Some((at, bytes)) = transform {
                    job.transforms.push((job.geometries.len(), at, bytes));
                }
                job.geometries.push(g);
                #[cfg(feature = "diagnostics")]
                job.sources.push(seen);
                #[cfg(not(feature = "diagnostics"))]
                let () = seen;
            }
            Err(r) => return refuse(r),
        }
    }
    COPIES.with(|c| c.borrow_mut().extend(copies));
    Some(job)
}

/// The host's sizes of `job` built in full (an update's scratch beside them), into
/// [`Job::info`]: the prebuild of the inputs the build will take, with the addresses the
/// build sets later (transforms, decoded indices and positions, the instances) present.
fn size_job(ready: &Ready, job: &mut Job) {
    let stand_in = ready.empty_gpu;
    let mut geometries = job.geometries.clone();
    for g in job.transforms.iter().map(|t| t.0) {
        geometries[g].Anonymous.Triangles.Transform3x4 = stand_in;
    }
    for g in job.decodes.iter().map(|d| d.0) {
        geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
    }
    for g in job.positions.iter().map(|p| p.0) {
        geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = stand_in;
    }
    let instances = if job.top && job.count > 0 {
        stand_in
    } else {
        0
    };
    let inputs = host_inputs(
        job.top,
        job.flags & !0x20,
        job.count,
        &geometries,
        instances,
    );
    job.info = sizes(&ready.device, &inputs);
}

/// The host's sizes of a structure built from `inputs`. (Asked each time: the driver answers in 0.3 us,
/// keeping its answers by shape took 0.08, 2026-12-23.)
fn sizes(device: &ID3D12Device5, inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO {
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info) };
    info
}

thread_local! {
    /// Host copies the jobs being made read, with the title range: brought up to date on the
    /// list the jobs are recorded on.
    static COPIES: std::cell::RefCell<Vec<(Arc<crate::shadow::Shadow>, u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The component bytes of a vertex format the host builds from (tier 1.1), `None` for
/// others.
fn component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

/// The bytes of one vertex of a format [`component`] takes.
fn vertex_bytes(format: u32) -> u64 {
    match format {
        6 => 12,
        16 | 10 | 13 | 11 => 8,
        34 | 37 | 35 | 24 | 28 | 31 => 4,
        _ => 2,
    }
}

/// What [`geometry`] says of the title's side of a geometry: its [`Source`] in diagnostics
/// builds, nothing in others.
#[cfg(feature = "diagnostics")]
type Seen = Source;
#[cfg(not(feature = "diagnostics"))]
type Seen = ();

/// Geometries of one bottom level the host builds and sizes at most (the rest of a longer
/// list are not built).
const MOST_GEOMETRIES: u32 = 1 << 16;

/// The 24-byte D3D12 inputs at `at` (type, flags, count, layout, pointer) as the host takes
/// them: the level, the D3D12 build flags (the title's bits above them dropped), the count, the
/// title address of the instance or geometry descriptions. A layout other than an array is
/// refused (with descriptions to read).
struct Header {
    top: bool,
    flags: u32,
    count: u32,
    descs: u64,
}

fn header(at: u64) -> Result<Header, Refusal> {
    header_of(read::<[u64; 3]>(at).ok_or(Refusal::Unreadable)?)
}

/// `count` records of `N` qwords from `at` on, in one read (each read asks what the memory is, and most
/// go through the system: one for each field of each record was most of what a structure cost).
fn records<const N: usize>(at: u64, count: usize) -> Option<Vec<[u64; N]>> {
    if at == 0 {
        return None;
    }
    let mut v = vec![[0u64; N]; count];
    // SAFETY: the vector's own plain data.
    let bytes = unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr().cast::<u8>(), size_of_val(&v[..])) };
    (count == 0 || crate::host::read_into(at as *const u8, bytes)).then_some(v)
}

/// [`header`] of the 24 bytes there.
fn header_of(inputs: [u64; 3]) -> Result<Header, Refusal> {
    let [kind, flags, count, layout] = [inputs[0], inputs[0] >> 32, inputs[1], inputs[1] >> 32].map(|w| w as u32);
    let descs = inputs[2];
    if count > 0 && layout != 0 {
        return Err(Refusal::Layout);
    }
    Ok(Header {
        top: kind == 0,
        flags: flags & 0x3F,
        count,
        descs,
    })
}

/// A geometry description as the host builds it, from its 56 bytes alone ([`describe`]), and
/// the title's side of it that the build reads buffers by.
struct Described {
    desc: D3D12_RAYTRACING_GEOMETRY_DESC,
    /// The title's index and vertex formats, the description's transform field (an address, or
    /// at a prebuild a marker: 0 none, else one), index and vertex counts, index and vertex
    /// buffers (title addresses), stride (the low 15 bits), corner swap (stride bit 15).
    index_format: u32,
    vertex_format: u32,
    transform: u64,
    indices: u32,
    vertices: u32,
    ib: u64,
    vb: u64,
    stride: u64,
    swap: bool,
}

/// The geometry description (56 bytes: type, flags, transform, index format, vertex format,
/// index count, vertex count, index buffer, vertex buffer, stride) at `g` in host form, reading
/// no buffer: what the build takes ([`geometry`] sets its addresses) and the prebuild sizes
/// ([`prebuild`]), so that the title is told the sizes of what the host builds. The host's
/// formats: format 16 (quantised positions) decoded to R32G32B32_FLOAT with a stride of 12,
/// the packed index format 53 decoded to R16_UINT, three indices a triangle (what the title
/// tells its prebuilds: 57 and that count). D3D12's prebuild may look at whether an address is
/// null and at nothing behind it: each address the build will have (a transform where the
/// field is not 0, an index buffer where there is an index format, a vertex buffer where there
/// are vertices) is `stand_in` here, the others 0.
fn describe(d: &[u64; 7], stand_in: u64) -> Result<Described, Refusal> {
    let halves = |i: usize| (d[i] as u32, (d[i] >> 32) as u32);
    let (kind, flags) = halves(0);
    if kind != 0 {
        return Err(Refusal::Procedural);
    }
    let transform = d[1];
    let (index_format, vertex_format) = halves(2);
    let (indices, vertices) = halves(3);
    let (ib, vb) = (d[4], d[5]);
    let stride_word = d[6];
    // The console's stride is the low 15 bits; bit 15 swaps corners 0 and 2 of a packed
    // index buffer's triangles.
    let stride = stride_word & 0x7FFF;
    let swap = stride_word & 0x8000 != 0;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    if vertices > 0 && stride % comp != 0 {
        return Err(Refusal::Alignment);
    }
    // What the build reads: the decoded positions of format 16, else the title's vertices.
    let (vertex_host, stride_host) = if vertex_format == 16 {
        (DXGI_FORMAT_R32G32B32_FLOAT, 12)
    } else {
        (DXGI_FORMAT(vertex_format as i32), stride)
    };
    let (index_host, count_host) = match index_format {
        0 => (DXGI_FORMAT_UNKNOWN, indices),
        57 | 42 => (DXGI_FORMAT(index_format as i32), indices),
        53 => (DXGI_FORMAT_R16_UINT, indices / 3 * 3),
        _ => return Err(Refusal::IndexFormat),
    };
    let present = |yes: bool| if yes { stand_in } else { 0 };
    let desc = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(flags as i32 & 3),
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: present(transform != 0),
                IndexFormat: index_host,
                VertexFormat: vertex_host,
                IndexCount: count_host,
                VertexCount: vertices,
                IndexBuffer: present(index_format != 0),
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                    StartAddress: present(vertices > 0),
                    StrideInBytes: stride_host,
                },
            },
        },
    };
    Ok(Described {
        desc,
        index_format,
        vertex_format,
        transform,
        indices,
        vertices,
        ib,
        vb,
        stride,
        swap,
    })
}

/// D3D12 inputs of a structure: `count` instances at `instances` for a top level, `geometries`
/// for a bottom level. The prebuild and the build make theirs here.
fn host_inputs(
    top: bool,
    flags: u32,
    count: u32,
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
    instances: u64,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: if top {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL
        },
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(flags as i32),
        NumDescs: if top { count } else { geometries.len() as u32 },
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if top {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                InstanceDescs: instances,
            }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                pGeometryDescs: geometries.as_ptr(),
            }
        },
    }
}

/// In place of the DLL's `GetRaytracingAccelerationStructurePrebuildInfo(inputs, stream,
/// info)`: the sizes (result, scratch, update scratch) the title is told for a structure of the
/// 24-byte D3D12 inputs at `inputs` (descriptions as the build's, [`header`] and [`describe`]),
/// the host device's prebuild of them; 0 for inputs the layer does not build by their
/// description (counted by why), which the title takes as no structure. `None` without host
/// ray tracing ([`ready`]): the console library answers ([`crate::bvh`]). The stream
/// description (the console's, of a dehydrated structure) is null at every call the title
/// makes; one that is not is said once, counted and not read.
pub(crate) fn prebuild(inputs: u64, stream: u64) -> Option<[u64; 3]> {
    let Some(ready) = ready() else {
        C[C_PREBUILD_CONSOLE].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    if stream != 0 {
        C[C_PREBUILD_STREAM].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                stream = format_args!("{stream:#x}"),
                "host ray tracing: a prebuild with a stream description; answered with the host's sizes of its \
                 inputs, the description not read"
            );
        });
    }
    let stand_in = ready.empty_gpu;
    let sized = header(inputs).and_then(|h| {
        let mut geometries = Vec::new();
        if !h.top {
            for d in &records::<7>(h.descs, h.count.min(MOST_GEOMETRIES) as usize).ok_or(Refusal::Unreadable)? {
                geometries.push(describe(d, stand_in)?.desc);
            }
        }
        let instances = if h.top && h.count > 0 { stand_in } else { 0 };
        let inputs = host_inputs(h.top, h.flags, h.count, &geometries, instances);
        let info = sizes(&ready.device, &inputs);
        Ok((h.top, h.top.then_some(h.count), info))
    });
    match sized {
        Ok((top, top_count, info)) => {
            C[if top {
                C_PREBUILD_TOP
            } else {
                C_PREBUILD_BOTTOM
            }]
            .fetch_add(1, Ordering::Relaxed);
            if let Some(count) = top_count.filter(|_| info.ResultDataMaxSizeInBytes > 0) {
                let mut asked = top_asks();
                let most = asked.entry(info.ResultDataMaxSizeInBytes).or_insert(0);
                *most = (*most).max(count);
            }
            // A scratch of 0 is the title's word for no structure as much as a result of 0;
            // D3D12 may need none for a structure it builds: the title is told 256 bytes (the
            // scratch's alignment) for it.
            let result = info.ResultDataMaxSizeInBytes;
            let scratch = if result > 0 {
                info.ScratchDataSizeInBytes.max(256)
            } else {
                info.ScratchDataSizeInBytes
            };
            Some([result, scratch, info.UpdateScratchDataSizeInBytes])
        }
        Err(r) => {
            r.zero();
            Some([0; 3])
        }
    }
}

/// A geometry description (56 bytes) at `g` in host form ([`describe`], with the build's
/// addresses), the packed index buffer to decode for it: (host address and bias, triangles,
/// corner swap), the quantised positions to decode for it: (host address and bias of the
/// header, stride), its transform (title address, the 48 bytes there now; the description's
/// `Transform3x4` is set by [`place_transforms`]), and its title side.
#[allow(clippy::type_complexity)]
fn geometry(
    g: &[u64; 7],
    copies: &mut Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
) -> Result<
    (
        D3D12_RAYTRACING_GEOMETRY_DESC,
        Option<((u64, u64), u32, bool)>,
        Option<((u64, u64), u32)>,
        Option<(u64, [u32; 12])>,
        Seen,
    ),
    Refusal,
> {
    let Described {
        mut desc,
        index_format,
        vertex_format,
        transform,
        indices,
        vertices,
        ib,
        vb,
        stride,
        swap,
    } = describe(g, 0)?;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    let mut copy_of = |at: u64, len: u64| -> Result<u64, Refusal> {
        let c = crate::shadow::find(at, len).ok_or(Refusal::NoCopy)?;
        if c.left(at) < len {
            return Err(Refusal::NoCopy);
        }
        let gpu = c.gpu(at);
        copies.push((c, at, len));
        Ok(gpu)
    };
    // The title's bytes now: it wrote them before the call and does not again while the
    // record is in use ([`Job::transforms`]).
    let transform_bytes = if transform != 0 {
        Some((
            transform,
            read::<[u32; 12]>(transform).ok_or(Refusal::Unreadable)?,
        ))
    } else {
        None
    };
    // Vertex format 16, the console's quantised position ([`POSITIONS`]): its header, before
    // the vertex buffer, is read with the vertices from the same host copy.
    let quantised = vertex_format == 16;
    let mut positions = None;
    let vertex_gpu = if vertices > 0 {
        let len = u64::from(vertices - 1) * stride + vertex_bytes(vertex_format);
        let gpu = if quantised {
            let header = vb.checked_sub(HEADER).ok_or(Refusal::Header)?;
            // Readable title memory: a page that is not reads as zeros in a
            // copy. A piece's address is not memory: its system copy is
            // read (`crate::pieces`), and a header outside the vertex
            // buffer's piece is counted.
            crate::pieces::header(header, vb);
            let quantisation =
                crate::pieces::read_piece::<[u32; 8]>(header, crate::pieces::Reader::Header).ok_or(Refusal::Header)?;
            if !quantised_header_is_finite(&quantisation) {
                return Err(Refusal::Header);
            }
            let gpu_header = copy_of(header, HEADER + len)?;
            if !quantised_positions_fit(vertices, stride, gpu_header & 15) {
                return Err(Refusal::Header);
            }
            gpu_header + HEADER
        } else {
            copy_of(vb, len)?
        };
        if gpu % comp != 0 {
            return Err(Refusal::Alignment);
        }
        if quantised {
            let header = gpu - HEADER;
            // (the decoded buffer's address is set when it is made)
            positions = Some(((header & !15, header & 15), stride as u32));
            0
        } else {
            gpu
        }
    } else {
        0
    };
    let (index_gpu, decode) = match index_format {
        0 => (0, None),
        57 | 42 => {
            let size = if index_format == 57 { 2 } else { 4 };
            let gpu = copy_of(ib, u64::from(indices) * size)?;
            if gpu % size != 0 {
                return Err(Refusal::Alignment);
            }
            (gpu, None)
        }
        // 53 ([`describe`] takes no other)
        _ => {
            // (Streamed geometry's: its pieces' buffer is the copy whatever the length, and has the
            // bytes: `crate::shadow::found`.)
            let len = if crate::pieces::holds(ib, 12) { crate::bvh::packed_least(ib) } else { crate::bvh::packed_indices(ib) };
            if len == 0 {
                return Err(Refusal::Unreadable);
            }
            let gpu = copy_of(ib, len)?;
            if gpu % 4 != 0 {
                return Err(Refusal::Alignment);
            }
            // (the decoded buffer's address is set when it is made)
            (0, Some(((gpu & !15, gpu & 15), indices / 3, swap)))
        }
    };
    // SAFETY: triangle descriptions (`describe` makes only those).
    unsafe {
        let t = &mut desc.Anonymous.Triangles;
        t.Transform3x4 = 0;
        t.IndexBuffer = index_gpu;
        t.VertexBuffer.StartAddress = vertex_gpu;
    }
    #[cfg(feature = "diagnostics")]
    let seen = Source {
        vertices_at: vb,
        indices_at: ib,
        transform_at: transform,
        stride,
        vertex_format,
        index_format,
        swap,
        vertices,
        indices,
    };
    #[cfg(not(feature = "diagnostics"))]
    let seen = ();
    Ok((desc, decode, positions, transform_bytes, seen))
}

/// Puts the jobs' transforms ([`Job::transforms`]) in `l`'s upload memory, 48 bytes each (on
/// 16 bytes, as D3D12 asks), and points their geometries' `Transform3x4` there. Without
/// upload memory the jobs that have transforms are taken out (counted: no buffer) and their
/// structures lose any host structure. In diagnostics builds the title's bytes are read again when the list is submitted, where the mirror read
/// them before, and compared ([`transforms_checked`]).
fn place_transforms(l: &HostList, jobs: &mut Vec<Job>) {
    let n: usize = jobs.iter().map(|j| j.transforms.len()).sum();
    if n == 0 {
        return;
    }
    let Some((gpu, data)) = l.scratch(48 * n as u64) else {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        let mut m = map();
        jobs.retain(|j| {
            if j.transforms.is_empty() {
                return true;
            }
            m.as_mut().and_then(|m| gone(m, j.dest));
            false
        });
        return;
    };
    let mut at = 0u64;
    for job in jobs.iter_mut() {
        for &(g, _, bytes) in &job.transforms {
            // SAFETY: `data` maps `48 * n` bytes of upload memory the list holds until it is
            // reset; `at` stays below that.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr().cast::<u8>(),
                    data.add(at as usize),
                    48,
                )
            };
            job.geometries[g].Anonymous.Triangles.Transform3x4 = gpu + at;
            at += 48;
        }
    }
    C[C_TRANSFORMS].fetch_add(n as u64, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        let kept: Vec<(u64, [u32; 12])> = jobs
            .iter()
            .flat_map(|j| j.transforms.iter().map(|&(_, at, bytes)| (at, bytes)))
            .collect();
        l.defer_host(move || transforms_checked(&kept));
    }
}

/// The transforms' check (diagnostics builds), at the
/// submission of the list a call's builds were recorded on: the title's 48 bytes at each
/// transform's address against those read at the call ([`TRANSFORM_CHECK`]).
#[cfg(feature = "diagnostics")]
fn transforms_checked(kept: &[(u64, [u32; 12])]) {
    for &(at, bytes) in kept {
        let mut now = [0u32; 12];
        // SAFETY: plain data of 48 bytes.
        let to = unsafe { std::slice::from_raw_parts_mut(now.as_mut_ptr().cast::<u8>(), 48) };
        let i = if !crate::host::read_title(at as *const u8, to) {
            T_UNREADABLE
        } else if now != bytes {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{at:#x}"),
                    "host ray tracing: a geometry transform changed in title memory between the title's build call and \
                     the submission of its list, the build used the bytes at the call (the first 8 are said)"
                );
            }
            T_CHANGED
        } else {
            T_SAME
        };
        TRANSFORM_CHECK[i].fetch_add(1, Ordering::Relaxed);
    }
}

/// The transforms' check since the last report: the same at the submission, changed, not
/// readable.
#[cfg(feature = "diagnostics")]
static TRANSFORM_CHECK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
#[cfg(feature = "diagnostics")]
const T_SAME: usize = 0;
#[cfg(feature = "diagnostics")]
const T_CHANGED: usize = 1;
#[cfg(feature = "diagnostics")]
const T_UNREADABLE: usize = 2;

/// Records `jobs` on the host list of the title's list `list`: the decodes and instance
/// passes, then the builds and the compacted sizes.
fn record(list: usize, jobs: Vec<Job>, rehydrate: bool) {
    let copies = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if jobs.is_empty() {
        return;
    }
    let Some(ready) = made() else { return };
    let asked = std::time::Instant::now();
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        took(3, asked);
        let began = std::time::Instant::now();
        for (copy, at, len) in &copies {
            copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
        }
        let passes = record_jobs(ready, l, jobs, rehydrate);
        took(4, began);
        if passes {
            // Our passes set the compute root signature and pipeline.
            state.host_compute_lost();
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// Copies `parts` one behind the other to `to`.
///
/// # Safety
/// `to` has room for all of them, and overlaps none.
unsafe fn in_line<'a, T: Copy + 'a>(parts: impl Iterator<Item = &'a [T]>, mut to: *mut T) {
    for part in parts {
        // SAFETY: by contract. (Bytes: mapped memory need not be on a `T`'s boundary.)
        unsafe {
            std::ptr::copy_nonoverlapping(part.as_ptr().cast::<u8>(), to.cast::<u8>(), size_of_val(part));
            to = to.wrapping_add(part.len());
        }
    }
}

/// The kinds of builds, for the card's times and the calls' line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Built {
    Top = 0,
    Updated = 1,
    Whole = 2,
    Rehydrated = 3,
}

/// By [`Built`] since the last line: builds, and their triangles (a top level's: instances).
static BUILT: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(0) }; 2] }; 4];

impl Built {
    fn of(rehydrate: bool, desc: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC) -> Built {
        if desc.Inputs.Type == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL {
            Built::Top
        } else if rehydrate {
            Built::Rehydrated
        } else if desc.SourceAccelerationStructureData != 0 {
            Built::Updated
        } else {
            Built::Whole
        }
    }

    fn name(self) -> &'static str {
        match self {
            Built::Top => "layer: ray-tracing structure builds, top levels",
            Built::Updated => "layer: ray-tracing structure builds, updates",
            Built::Whole => "layer: ray-tracing structure builds, whole",
            Built::Rehydrated => "layer: ray-tracing structure builds, rehydrated",
        }
    }

    fn count(self, job: &Job) {
        let size = if job.top {
            u64::from(job.count)
        } else {
            job.geometries
                .iter()
                .map(|g| {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let t = unsafe { g.Anonymous.Triangles };
                    u64::from(if t.IndexCount > 0 { t.IndexCount } else { t.VertexCount }) / 3
                })
                .sum()
        };
        BUILT[self as usize][0].fetch_add(1, Ordering::Relaxed);
        BUILT[self as usize][1].fetch_add(size, Ordering::Relaxed);
    }
}

/// Of the title's calls that build, rehydrate and copy structures since the last line: calls, the
/// structures they named, and the microseconds of their descriptions' reading (with the host's sizes
/// and places), of the waits for the list's calls before them ([`crate::list::with_recording`]), and
/// of the recording; the longest call's.
static CALLS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Of the descriptions' time, nanoseconds summed over the threads that took part since the last line:
/// reading them and finding their buffers ([`job`]), their sizes ([`size_job`]), their contents' keys
/// ([`content_key`]).
/// The geometries of the structures described since the last line.
static GEOMETRIES: AtomicU64 = AtomicU64::new(0);
static SPENT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn spent(of: usize, since: std::time::Instant) {
    SPENT[of].fetch_add(since.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

/// Adds a part's time, `of` as in [`CALLS`].
fn took(of: usize, since: std::time::Instant) {
    CALLS[of].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
}

/// A call's, while it lives.
struct Call(std::time::Instant);

impl Call {
    fn of(structures: u64) -> Call {
        CALLS[0].fetch_add(1, Ordering::Relaxed);
        CALLS[1].fetch_add(structures, Ordering::Relaxed);
        Call(std::time::Instant::now())
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        CALLS[5].fetch_max(self.0.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

/// How many instances of top levels the pass ([`INSTANCES`]) found naming no host structure since `last`
/// was written, which it writes: such an object is in no ray's way until its structure is there, so it throws no traced shadow and
/// stands in no reflection. (The title names some that hold nothing: a few, always the same, say nothing.)
fn unnamed(last: &std::sync::atomic::AtomicU32) -> u32 {
    let Some(ready) = made() else { return 0 };
    // SAFETY: the mapping of the misses' buffer, which lives as long as `Ready`; shaders add to its first
    // dword while it is read (it may be one behind).
    let now = unsafe { (ready.misses_data as *const u32).read_volatile() };
    now.wrapping_sub(last.swap(now, Ordering::Relaxed))
}

/// What [`unnamed`] had counted at the last frame line.
static UNNAMED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// With the frame lines ([`CALLS`]).
pub(crate) fn calls_line(frames: f64) -> Option<String> {
    let c = CALLS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let each = |i: usize| c[i] as f64 / frames.max(1.0);
    let part = |i: usize| SPENT[i].swap(0, Ordering::Relaxed) as f64 / frames.max(1.0) / 1e6;
    (c[0] != 0).then(|| {
        format!(
            "ray tracing's calls a frame: {:.1} for {:.1} structures of {:.0} geometries, ms: their descriptions {:.2} (over \
             all threads: reading {:.2}, sizes {:.2}, keys {:.2}), waiting for the list {:.2}, \
             recording {:.2}; the longest call {:.1}; {:.1} tables of the live ones made; {}; instances with no structure {:.1}",
            each(0),
            each(1),
            GEOMETRIES.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0),
            each(2) / 1e3,
            part(0),
            part(1),
            part(2),
            each(3) / 1e3,
            each(4) / 1e3,
            c[5] as f64 / 1e3,
            TABLES.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0),
            [(Built::Top, "top levels", "instances"), (Built::Updated, "updates", "triangles"), (Built::Whole, "whole builds", "triangles"), (Built::Rehydrated, "rehydrates", "triangles")]
                .map(|(kind, name, of)| {
                    let [n, size] = BUILT[kind as usize].each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0));
                    format!("{name} {n:.1} of {size:.0} {of}")
                })
                .join(", "),
            f64::from(unnamed(&UNNAMED)) / frames.max(1.0),
        )
    })
}

/// [`record`] on the host list `l`; whether a pass of ours ran.
fn record_jobs(ready: &Ready, l: &HostList, mut jobs: Vec<Job>, rehydrate: bool) -> bool {
    let _zone = larp_tracy::zone!("ray tracing: host structure builds recorded");
    // The list's List7 (cast once when the list was made) as List4: an AddRef, no QueryInterface.
    let l4 = ID3D12GraphicsCommandList4::clone(&l.list7);
    compact_prebuilt(l, &l4);
    // A rehydrate's bottom levels are built compactable, to be compacted when the card has
    // written their sizes ([`compact_prebuilt`]).
    if rehydrate {
        for j in jobs.iter_mut().filter(|j| !j.top) {
            j.flags |= ALLOW_COMPACTION;
        }
    }
    place_transforms(l, &mut jobs);
    if jobs.is_empty() {
        return false;
    }
    // An update in place of a bottom level whose full build kept its decoded indices takes them
    // ([`Kept`]) and decodes none.
    {
        let m = map_read();
        for i in 0..jobs.len() {
            let s = standing(m.as_ref(), &jobs, i);
            let kept = s.and_then(|s| s.indices.clone()).filter(|k| {
                !jobs[i].decodes.is_empty() && same_decodes(&k.at, &jobs[i].decodes)
            });
            jobs[i].kept = kept;
        }
    }
    for job in &mut jobs {
        let Some(kept) = job.kept.clone() else { continue };
        for &(g, at, ..) in &kept.at {
            job.geometries[g].Anonymous.Triangles.IndexBuffer = at;
        }
        l.keep(&kept.resource);
        C[C_DECODES_KEPT].fetch_add(kept.at.len() as u64, Ordering::Relaxed);
    }
    // A full build of a bottom level that takes updates decodes its indices into a buffer of
    // their own, kept with the structure for those updates; the rest of the call's decoded
    // indices ([`decoded_indices`]) and positions (12 bytes a vertex) go in one buffer for the
    // call, which only the list holds. (Not a rehydrate's: the title has prebuilt structures by the
    // ten thousand, whose kept indices would be card memory for few updates.)
    let index_len = |j: &Job| j.decodes.iter().map(|d| decoded_indices(d.2)).sum::<u64>();
    let keeps = |j: &Job| !rehydrate && keep_indices() && j.kept.is_none() && !j.top && j.flags & ALLOW_UPDATE != 0 && !j.decodes.is_empty();
    let keeping: u64 = jobs.iter().filter(|j| keeps(j)).map(index_len).sum();
    let kept_out =
        (keeping > 0).then(|| buffer(keeping, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing kept indices")).flatten();
    // (without that buffer, a structure's decoded indices are not kept: the call's buffer has them)
    let in_call = |j: &Job| j.kept.is_none() && !(kept_out.is_some() && keeps(j));
    let decoded: u64 = jobs
        .iter()
        .map(|j| {
            let indices = if in_call(j) { index_len(j) } else { 0 };
            indices + j.positions.iter().map(|p| (u64::from(p.2) * 12).next_multiple_of(256)).sum::<u64>()
        })
        .sum();
    let out = (decoded > 0).then(|| buffer(decoded, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing decoded inputs")).flatten();
    let mut passes = false;
    let mut written: Vec<ID3D12Resource> = Vec::new();
    if decoded > 0 && out.is_none() {
        // No buffer: the structures with indices or quantised positions to decode in it get none.
        jobs.retain(|j| {
            if (!in_call(j) || j.decodes.is_empty()) && j.positions.is_empty() {
                return true;
            }
            map().as_mut().and_then(|m| gone(m, j.dest));
            false
        });
    }
    // (a buffer and the next byte of it to write)
    let mut call = out.as_ref().map(|o| {
        // SAFETY: a live buffer.
        (unsafe { o.GetGPUVirtualAddress() }, 0u64)
    });
    let mut own = kept_out.as_ref().map(|o| {
        // SAFETY: a live buffer.
        (unsafe { o.GetGPUVirtualAddress() }, 0u64)
    });
    if jobs.iter().any(|j| j.kept.is_none() && !j.decodes.is_empty()) {
        ready.decode.bind(l);
        passes = true;
    }
    for job in &mut jobs {
        if job.kept.is_some() {
            continue;
        }
        let keep = kept_out.is_some() && keeps(job);
        let mut at_kept = Vec::new();
        for &(g, (source, bias), triangles, swap) in &job.decodes {
            let Some((base, at)) = (if keep { own.as_mut() } else { call.as_mut() }) else { break };
            let to = *base + *at;
            // SAFETY: an open list, live buffers (the copy is held by the list).
            unsafe {
                let constants = [triangles, u32::from(swap), bias as u32, 0];
                l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootShaderResourceView(1, source);
                l.list.SetComputeRootUnorderedAccessView(2, to);
                l.list.Dispatch(triangles.div_ceil(2).div_ceil(64).max(1), 1, 1);
                job.geometries[g].Anonymous.Triangles.IndexBuffer = to;
            }
            *at += decoded_indices(triangles);
            at_kept.push((g, to, triangles, swap));
            C[C_DECODED].fetch_add(1, Ordering::Relaxed);
        }
        if keep && let Some(resource) = &kept_out {
            job.kept = Some(Arc::new(Kept { resource: resource.clone(), at: at_kept }));
        }
    }
    if let Some((base, at)) = call.as_mut() {
        if jobs.iter().any(|j| !j.positions.is_empty()) {
            ready.positions.bind(l);
            passes = true;
        }
        for job in &mut jobs {
            for &(g, (source, bias), vertices, stride) in &job.positions {
                // SAFETY: an open list, live buffers (the copy is held by the list).
                unsafe {
                    let constants = [vertices, stride, bias as u32, 0];
                    l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, *base + *at);
                    l.list.Dispatch(vertices.div_ceil(64).max(1), 1, 1);
                    job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = *base + *at;
                }
                *at += (u64::from(vertices) * 12).next_multiple_of(256);
                C[C_POSITIONS].fetch_add(1, Ordering::Relaxed);
                C[C_POSITION_VERTICES].fetch_add(u64::from(vertices), Ordering::Relaxed);
            }
        }
    }
    written.extend(out.into_iter().chain(kept_out));
    // Top levels: the instances with host addresses, and each instance's copy in the top
    // level's instance array.
    // (job, the card address of its instances, and what they name)
    let mut tables: Vec<(usize, u64, Arc<Holds>, Arc<Ranges>)> = Vec::new();
    // One buffer for all of the call's instances: each top level had one of its own made.
    let instance_bytes = |j: &Job| if j.top && j.instances.is_some() { instances_len(j.count) } else { 0 };
    let all: u64 = jobs.iter().map(instance_bytes).sum();
    let instances_out = (all > 0)
        .then(|| buffer(all, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing instances"))
        .flatten();
    // SAFETY: a live buffer.
    let mut instances_at = instances_out.as_ref().map(|o| unsafe { o.GetGPUVirtualAddress() });
    // The table as this list has it already (it stays the list's until its reset), and its two card
    // addresses: the title builds five top levels a frame, several in one call, and each had some
    // 180 KB copied for it anew.
    let mut copied_table: Option<(Arc<Live>, u64, u64)> = None;
    // The instance arrays written by this call's passes so far.
    let mut arrays_written: Vec<u64> = Vec::new();
    for (k, job) in jobs.iter_mut().enumerate() {
        // (an empty top level has its array too: a list recorded while it was empty binds it, and
        // may run after a build with instances)
        if job.top {
            job.array = instance_array(job);
        }
        let Some((source, bias)) = job.instances else {
            continue;
        };
        let Some(array) = job.array.clone() else {
            // No room for its instance array: the top level gets no host structure.
            continue;
        };
        let Some(next) = instances_at.as_mut() else {
            continue;
        };
        let out = *next;
        let live = live();
        let (holds, ranges) = (live.holds.clone(), live.ranges.clone());
        let (table_gpu, offsets_gpu) = match &copied_table {
            Some((of, table, offsets)) if Arc::ptr_eq(of, &live) => (*table, *offsets),
            _ => {
                let bytes = (live.count as u64 * 16).max(16);
                let Some((table_gpu, data)) = l.scratch(bytes) else {
                    continue;
                };
                // SAFETY: `bytes` of upload memory the list holds: 16 for each of the table's entries.
                unsafe { in_line(live.parts.iter().map(|p| &p.table[..]), data.cast()) };
                let bytes = (live.count as u64 * 4).max(16);
                let Some((offsets_gpu, data)) = l.scratch(bytes) else {
                    continue;
                };
                // SAFETY: `bytes` of upload memory the list holds: 4 for each of the table's entries.
                unsafe { in_line(live.parts.iter().map(|p| &p.offsets[..]), data.cast()) };
                copied_table = Some((live.clone(), table_gpu, offsets_gpu));
                (table_gpu, offsets_gpu)
            }
        };
        crate::cardzones::own(l, "layer: ray tracing's instance passes");
        ready.copies.instances.bind(l);
        l.hold(Box::new(array.clone()));
        #[cfg(feature = "diagnostics")]
        {
            let table: Vec<u64> = live.parts.iter().flat_map(|p| p.table.iter().copied()).collect();
            let offsets: Vec<u32> = live.parts.iter().flat_map(|p| p.offsets.iter().copied()).collect();
            count_instances(&job.described, &table, &offsets);
        }
        let array_gpu = ready.copies.gpu + array.at;
        // SAFETY: an open list, live buffers.
        unsafe {
            let constants = [job.count, live.count as u32, bias, 0];
            l.list
                .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list
                .SetComputeRootShaderResourceView(1, source - u64::from(bias));
            l.list.SetComputeRootShaderResourceView(2, table_gpu);
            l.list.SetComputeRootShaderResourceView(3, offsets_gpu);
            l.list
                .SetComputeRootUnorderedAccessView(4, out);
            l.list.SetComputeRootUnorderedAccessView(
                5,
                ready.misses_gpu,
            );
            l.list.SetComputeRootUnorderedAccessView(6, array_gpu);
            // The array may be written again in place: after any dispatch on this list that
            // read it. (Once for the call's passes: each writes an array of its own, and with the wait
            // before every one of them they ran one after the other.)
            if waits_before(&mut arrays_written, array.at) {
                l.list
                    .ResourceBarrier(&[uav_barrier_for(&ready.copies._pool)]);
            }
            l.list.Dispatch(job.count.div_ceil(64), 1, 1);
        }
        l.keep(&ready.misses);
        POS[X_ARRAYS].fetch_add(1, Ordering::Relaxed);
        passes = true;
        tables.push((k, out, holds, ranges));
        *next += instances_len(job.count);
    }
    // (made for passes that all fell away, it is written by none and only let go of)
    written.extend(instances_out.filter(|_| !tables.is_empty()));
    if !written.is_empty() {
        let mut barriers = Vec::with_capacity(written.len() + 2);
        barriers.push(uav_barrier_for(&ready.misses));
        barriers.push(uav_barrier_for(&ready.copies._pool));
        barriers.extend(written.iter().map(|w| {
            transition(
                w,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )
        }));
        // SAFETY: an open list, live buffers in unordered access.
        unsafe { l.list.ResourceBarrier(&barriers) };
        for w in &written {
            l.keep(w);
        }
    }
    // The builds.
    let mut descs = Vec::new();
    // Each build's scratch: the title's (a host address) or a range of the layer's buffer (an
    // offset in it, for a rehydrate).
    let mut scratch_at: Vec<Result<u64, u64>> = Vec::new();
    let mut scratch_len = 0u64;
    // The bottom levels' copies to write (job, range).
    let mut writes: Vec<(usize, Arc<Range>)> = Vec::new();
    // A qword of the call's post-build buffer for each structure given its compacted size
    // ([`takes_size`]; one taken by a structure skipped below stays unused).
    let sized = {
        let m = map_read();
        (0..jobs.len())
            .filter(|&i| {
                let stands = standing(m.as_ref(), &jobs, i).map(|s| s.compactable);
                takes_size(jobs[i].flags, stands, !jobs[i].posts.is_empty())
            })
            .count() as u32
    };
    let post = (sized > 0).then(|| post_build(u64::from(sized))).flatten();
    let mut slots = 0u32;
    // The prebuilt structures built here, for [`compact_prebuilt`]: name and size qword.
    let mut prebuilt: Vec<(u64, (Arc<PostBuild>, u32))> = Vec::new();
    // The top levels built (dest, buffer, address, span, holds): the heap slots that show them
    // ([`shown_built`]), once the builds are recorded.
    #[allow(clippy::type_complexity)]
    let mut tops: Vec<(
        u64,
        ID3D12Resource,
        u64,
        Option<Arc<Span>>,
        Option<Arc<Holds>>,
    )> = Vec::new();
    {
        for (k, job) in jobs.iter_mut().enumerate() {
            let instances = tables.iter().find(|t| t.0 == k);
            if job.top && job.count > 0 && job.array.is_none() {
                // No room for its instance array (counted).
                map().as_mut().and_then(|m| gone(m, job.dest));
                continue;
            }
            if job.top && job.count > 0 && instances.is_none() {
                Refusal::NoCopy.count();
                map().as_mut().and_then(|m| gone(m, job.dest));
                continue;
            }
            // The structure mapped there now (its level, whether it takes updates, its size,
            // buffer and address, its range of a slab): the map is not locked over the host's
            // calls below.
            let mapped = map_read().as_ref().and_then(|m| m.get(&job.dest)).map(|s| {
                (
                    s.top,
                    s.updatable,
                    s.size,
                    s.resource.clone(),
                    s.gpu,
                    s.lease.clone(),
                    s.compactable,
                    s.key,
                )
            });
            let mut flags = job.flags;
            let update = flags & 0x20 != 0;
            if update && !mapped.as_ref().is_some_and(|s| s.0 == job.top && s.1) {
                C[C_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed);
                flags &= !0x20;
            }
            // SAFETY: a live buffer.
            let same = rehydrate && job.key.is_some() && mapped.as_ref().is_some_and(|s| s.7 == job.key);
            let instance_descs = instances.map_or(0, |t| t.1);
            let inputs = host_inputs(job.top, flags, job.count, &job.geometries, instance_descs);
            let info = job.info;
            let updating = flags & 0x20 != 0;
            let stands = mapped.as_ref().filter(|_| updating).map(|s| s.6);
            // An update leaves its structure as compactable as it was: a compacted one is not
            // compacted again ([`copied`]).
            let compactable = flags & ALLOW_COMPACTION != 0 && stands.unwrap_or(true);
            let sizes = takes_size(flags, stands, !job.posts.is_empty()) && slots < sized;
            if updating && !sizes && flags & ALLOW_COMPACTION != 0 {
                C[C_UPDATE_UNSIZED].fetch_add(1, Ordering::Relaxed);
            }
            // (buffer, address, the structure's range of a slab) it is built into. One the
            // title allocated: at its destination, in its block ([`placed`]), the console's
            // structure the same bytes; an update is in place there. A rehydrate's (a prebuilt
            // structure, [`Lease`]): into the mapped one's range where that is one and large
            // enough (the console's rehydrate is in place too, at the same address), else into
            // a new range, and the mapped one's goes back when the new one replaces it.
            let placed = match &job.block {
                Some(block) => Some((block.clone(), job.dest, None)),
                None => match mapped.filter(|s| {
                    s.0 == job.top && s.2 >= info.ResultDataMaxSizeInBytes && s.5.is_some()
                }) {
                    Some(s) => {
                        C[C_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                        Some((s.3, s.4, s.5))
                    }
                    None => Lease::take(info.ResultDataMaxSizeInBytes)
                        .map(|l| (l.resource.clone(), l.gpu, Some(Arc::new(l)))),
                },
            };
            let mut m = map();
            let m = m.get_or_insert_with(BTreeMap::new);
            let Some((resource, gpu, lease)) = placed else {
                gone(m, job.dest);
                continue;
            };
            // In a reserved block the build writes only bytes its span was taken for at the call
            // ([`built`]): an update the structure there no longer takes is a full build here,
            // larger than the standing structure the span covers, and is refused as a structure
            // larger than its range.
            // ... and, with or without a span, within the range the title gave the destination
            // (larpcity 668486fa: a whole-buffer structure's full build wrote into the next).
            let room = job
                .span
                .as_ref()
                .map_or(u64::MAX, |s| s.1)
                .min(if job.block.is_some() && job.range != 0 { job.range } else { u64::MAX });
            if room != u64::MAX {
                let full = info.ResultDataMaxSizeInBytes;
                let writes = if updating {
                    m.get(&job.dest).map_or(full, |s| s.size)
                } else {
                    full
                };
                if writes > room {
                    C[C_LARGER].fetch_add(1, Ordering::Relaxed);
                    gone(m, job.dest);
                    continue;
                }
            }
            let need = if updating {
                info.UpdateScratchDataSizeInBytes
            } else {
                info.ScratchDataSizeInBytes
            };
            match job.scratch {
                // (an update the layer makes a full build needs the full build's scratch, more
                // than the title gave it)
                Some((_, range)) if need > range => {
                    C[C_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
                    gone(m, job.dest);
                    continue;
                }
                Some((at, _)) => scratch_at.push(Ok(at)),
                None => {
                    scratch_at.push(Err(scratch_len));
                    scratch_len += need.max(1).next_multiple_of(256);
                }
            }
            // (a range of a slab keeps its size; an update keeps the structure's)
            let size = match &lease {
                Some(l) => l.len,
                None if updating => m
                    .get(&job.dest)
                    .map_or(info.ResultDataMaxSizeInBytes, |s| s.size),
                None => info.ResultDataMaxSizeInBytes,
            };
            l.keep(&resource);
            let span = job.span.as_ref().map(|s| s.0.clone());
            keep_span(l, &span);
            // (a prebuilt structure's range: not handed out again before this list has run,
            // should its memory be taken back first)
            if let Some(lease) = &lease {
                l.hold(Box::new(lease.clone()));
            }
            let holds = instances.map(|t| t.2.clone());
            if let Some(h) = &holds {
                keep_holds(l, h);
            }
            let ranges = instances.map(|t| t.3.clone());
            if let Some(r) = &ranges {
                l.hold(Box::new(r.clone()));
            }
            // A bottom level's copy: in its own range again where its structure is built in
            // place (an update always is) and the range is large enough, else in a new one. A
            // top level built before keeps the range it was built with, so a structure built
            // in place whose copy moved is read through its old copy until the next top-level
            // build: positions of before, bounded by that copy's own counts.
            let range = if job.top {
                job.array.clone()
            } else {
                let (len, triangles) = copy_len(&job.geometries);
                let own = m
                    .get(&job.dest)
                    .filter(|s| s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                let range = if triangles == 0 {
                    None
                } else if let Some(own) = own {
                    POS[X_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                } else {
                    allocate(len, triangles, false)
                };
                if let Some(r) = &range {
                    writes.push((k, r.clone()));
                }
                range
            };
            // Its compacted size's qword.
            let slot = post.as_ref().filter(|_| sizes).map(|p| {
                slots += 1;
                (p.clone(), slots - 1)
            });
            let at = slot.as_ref().map(|s| s.1);
            if job.top {
                tops.push((job.dest, resource.clone(), gpu, span.clone(), holds.clone()));
            }
            // (an update keeps the full build's qword of the structure it updates, and its own
            // is its newest update's, [`Structure::compacted_size`])
            if updating && m.get(&job.dest).is_some_and(Structure::resized) {
                C[C_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            // The same geometry built again where it stands, before the card was known to have
            // built it: the size asked for at first is the one waited for, or a structure asked
            // for every frame would never be known built, nor compacted.
            let waited = same
                .then(|| m.get(&job.dest).filter(|s| s.gpu == gpu && s.compactable && s.updated.is_none()))
                .flatten()
                .and_then(|s| s.compacted.clone());
            let again = waited.is_some();
            let (compacted, updated) = if updating {
                (m.get(&job.dest).and_then(|s| s.compacted.clone()), slot)
            } else {
                (waited.or(slot), None)
            };
            if again {
                REUSE[R_AGAIN].fetch_add(1, Ordering::Relaxed);
            }
            if rehydrate
                && !again
                && !job.top
                && !updating
                && lease.is_some()
                && let Some(c) = &compacted
            {
                prebuilt.push((job.dest, c.clone()));
            }
            put(
                m,
                job.dest,
                Structure {
                    resource,
                    gpu,
                    size,
                    lease,
                    span,
                    top: job.top,
                    updatable: flags & 0x1 != 0,
                    holds,
                    range,
                    ranges,
                    compactable,
                    compacted,
                    updated,
                    indices: job.kept.clone(),
                    key: job.key,
                },
            );
            descs.push((
                D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: gpu,
                    Inputs: inputs,
                    SourceAccelerationStructureData: if updating { gpu } else { 0 },
                    ScratchAccelerationStructureData: 0,
                },
                k,
                at,
            ));
            let counter = match (rehydrate, job.top, updating) {
                (true, ..) => C_REHYDRATES,
                (_, true, _) => C_TOPS,
                (_, _, true) => C_UPDATES,
                _ => C_BUILDS,
            };
            C[counter].fetch_add(1, Ordering::Relaxed);
            if !rehydrate {
                flags_seen(if job.top { 0 } else if updating { 1 } else { 2 }, inputs.Flags.0 as u32);
            }
            #[cfg(feature = "diagnostics")]
            if job.top {
                let described = Arc::new(std::mem::take(&mut job.described));
                with(&TOPS, |m| {
                    let builds = m.entry(job.dest).or_default();
                    builds.push_front(described);
                    builds.truncate(KEPT_BUILDS);
                });
            } else {
                let how = match (rehydrate, updating, job.flags & 0x20 != 0) {
                    (true, ..) => "rehydrated",
                    (_, true, _) => "updated",
                    (_, false, true) => "built (an update without a structure)",
                    _ => "built",
                };
                let geometries = job
                    .geometries
                    .iter()
                    .enumerate()
                    .map(|(g, d)| {
                        // SAFETY: triangle descriptions (`geometry` makes only those).
                        let t = unsafe { d.Anonymous.Triangles };
                        Geometry {
                            vertex_format: t.VertexFormat.0 as u32,
                            stride: t.VertexBuffer.StrideInBytes,
                            vertices: t.VertexCount,
                            index_format: t.IndexFormat.0 as u32,
                            indices: t.IndexCount,
                            transform: t.Transform3x4 != 0,
                            packed: job.decodes.iter().any(|x| x.0 == g),
                            quantised: job.positions.iter().any(|x| x.0 == g),
                            opaque: d.Flags.0 & 1 != 0,
                            source: job.sources[g],
                        }
                    })
                    .collect();
                with(&MADE, |m| {
                    m.insert(
                        job.dest,
                        Made {
                            how: how.to_owned(),
                            geometries,
                        },
                    )
                });
            }
        }
    }
    if !prebuilt.is_empty() {
        let frame = crate::frame::current();
        let mut c = COMPACTING.lock().unwrap_or_else(|e| e.into_inner());
        c.0.extend(prebuilt.into_iter().map(|(dest, slot)| Pending {
            dest,
            slot,
            since: frame,
        }));
    }
    if descs.is_empty() {
        return passes;
    }
    // The layer's scratch, for a rehydrate call's builds.
    SCRATCH_MOST.fetch_max(scratch_len, Ordering::Relaxed);
    let scratch = if scratch_len == 0 {
        None
    } else {
        let Some(scratch) = buffer(
            scratch_len,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing scratch",
        ) else {
            // The structures stay mapped but unbuilt this time: they are taken out.
            let mut m = map();
            for (_, k, _) in &descs {
                m.as_mut().and_then(|m| gone(m, jobs[*k].dest));
            }
            return passes;
        };
        Some(scratch)
    };
    // SAFETY: a live buffer.
    let base = scratch
        .as_ref()
        .map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });
    // One barrier for the builds and the copies of the positions: both read what shaders
    // wrote earlier on this list (skinned vertices), and a copy written again in place may
    // have been read by a dispatch before it.
    let mut before = vec![uav_barrier()];
    if let Some(p) = &post {
        before.push(transition(
            &p.resource,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        ));
    }
    // SAFETY: an open list; the post-build buffer is new, in the common state.
    unsafe { l4.ResourceBarrier(&before) };
    l.used_pipeline(&"[layer: host ray-tracing builds]".into());
    l.note_rt_write();
    // The copies of the positions, from what the builds read.
    if !writes.is_empty() {
        write_copies(&ready.copies, l, &jobs, &writes);
        passes = true;
    }
    // SAFETY: an open list; the structures, scratch and inputs live while the list holds
    // them; the geometry descriptions live through the calls.
    unsafe {
        // (the post-build buffer's GPU address: a live buffer)
        let post_gpu = post
            .as_ref()
            .map_or(0, |p| p.resource.GetGPUVirtualAddress());
        let mut last = None;
        for ((desc, k, slot), at) in descs.iter_mut().zip(&scratch_at) {
            desc.ScratchAccelerationStructureData = match *at {
                Ok(title) => title,
                Err(offset) => base + offset,
            };
            let info = slot.map(
                |s| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                    DestBuffer: post_gpu + 8 * u64::from(s),
                    InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                },
            );
            let kind = Built::of(rehydrate, desc);
            if last != Some(kind) {
                crate::cardzones::own(l, kind.name());
                last = Some(kind);
            }
            kind.count(&jobs[*k]);
            l4.BuildRaytracingAccelerationStructure(desc, info.as_ref().map(std::slice::from_ref));
        }
        l4.ResourceBarrier(&[uav_barrier()]);
    }
    for (dest, resource, gpu, span, holds) in &tops {
        shown_built(l, *dest, resource, *gpu, span, holds);
    }
    give_sizes(l, post.as_ref(), &jobs, &descs);
    if let Some(scratch) = &scratch {
        l.keep(scratch);
    }
    drop(jobs);
    passes
}

// ---- compacting the prebuilt structures ----
//
// A rehydrate builds the console's prebuilt structure anew at the host's full size: 2,274 of
// them took 706 MB in a drive through the city (2026-12-07), where the title's own compaction
// copies halve a structure. So a rehydrate's bottom levels are built with ALLOW_COMPACTION;
// once the card has written a structure's compacted size (it has run the build), a compaction
// copy into a range of that size is recorded on the next list that builds structures, and once
// that list has run (the list let go of what it held) the structure's record moves to the
// copy, if it is still the build the copy was made from. Top levels built from then on name
// the copy ([`BOTTOMS`]); those built before hold the old range until they go ([`Holds`]).

/// A prebuilt structure built compactable: its name, its build's size qword, the frame.
struct Pending {
    dest: u64,
    slot: (Arc<PostBuild>, u32),
    since: u64,
}

/// A compaction copy recorded: the structure's name, its build's qword, its address then,
/// the copy's range, and whether the list that copies has run.
struct Moving {
    dest: u64,
    slot: (Arc<PostBuild>, u32),
    old_gpu: u64,
    lease: Arc<Lease>,
    done: Arc<std::sync::atomic::AtomicBool>,
    /// Where the card writes the copy's size after the copy: not 0 once it has run (a list
    /// reset without being submitted lets go of what it held too).
    marker: Option<(Arc<PostBuild>, u32)>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Send for Moving {}

/// Waiting for their sizes, and copies recorded. Taken alone (never under [`MAP`]'s lock).
static COMPACTING: Mutex<(Vec<Pending>, Vec<Moving>)> = Mutex::new((Vec::new(), Vec::new()));

/// Prebuilt structures compacted and their bytes before and after; skipped (saving too
/// little); dropped (rebuilt or gone before the move).
static PRE_COMPACT: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Held by the list that records a compaction copy: let go when the list has run.
struct Ran(Arc<std::sync::atomic::AtomicBool>);

impl Drop for Ran {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Copies recorded on one list at most, and their bytes.
const COMPACT_MOST: usize = 64;
const COMPACT_BYTES: u64 = 32 << 20;
/// Frames a structure waits for its size before it is left as it is.
const COMPACT_WAIT: u64 = 600;

fn same_slot(a: &Option<(Arc<PostBuild>, u32)>, b: &(Arc<PostBuild>, u32)) -> bool {
    a.as_ref()
        .is_some_and(|a| Arc::ptr_eq(&a.0, &b.0) && a.1 == b.1)
}

/// The moves whose copies have run, then the compaction copies of structures whose sizes the
/// card has written, recorded on `l` (module section above).
fn compact_prebuilt(l: &HostList, l4: &ID3D12GraphicsCommandList4) {
    let (pending, moving) = {
        let mut c = COMPACTING.lock().unwrap_or_else(|e| e.into_inner());
        if c.0.is_empty() && c.1.is_empty() {
            return;
        }
        (std::mem::take(&mut c.0), std::mem::take(&mut c.1))
    };
    let (ran, mut moving): (Vec<Moving>, Vec<Moving>) = moving
        .into_iter()
        .partition(|mv| mv.done.load(Ordering::Acquire));
    // (a copy whose list let go without running it: dropped)
    let ran: Vec<Moving> = ran
        .into_iter()
        .filter(|mv| {
            let wrote = mv.marker.as_ref().is_some_and(|m| Structure::qword(m) != 0);
            if !wrote {
                PRE_COMPACT[4].fetch_add(1, Ordering::Relaxed);
            }
            wrote
        })
        .collect();
    if !ran.is_empty() {
        let mut m = map();
        let m = m.get_or_insert_with(BTreeMap::new);
        for mv in ran {
            let same = m.get(&mv.dest).is_some_and(|s| {
                !s.top
                    && s.gpu == mv.old_gpu
                    && same_slot(&s.compacted, &mv.slot)
                    && s.updated.is_none()
            });
            let Some(mut s) = same.then(|| m.remove(&mv.dest)).flatten() else {
                PRE_COMPACT[4].fetch_add(1, Ordering::Relaxed);
                continue;
            };
            PRE_COMPACT[0].fetch_add(1, Ordering::Relaxed);
            PRE_COMPACT[1].fetch_add(s.size, Ordering::Relaxed);
            PRE_COMPACT[2].fetch_add(mv.lease.len, Ordering::Relaxed);
            s.resource = mv.lease.resource.clone();
            s.gpu = mv.lease.gpu;
            s.size = mv.lease.len;
            s.lease = Some(mv.lease);
            s.compactable = false;
            s.compacted = None;
            put(m, mv.dest, s);
        }
    }
    let frame = crate::frame::current();
    let mut waiting = Vec::new();
    let (mut count, mut bytes) = (0usize, 0u64);
    let mut copied: Vec<u64> = Vec::new();
    let mut begun = false;
    let first_new = moving.len();
    {
        let m = map_read();
        for p in pending {
            if count >= COMPACT_MOST || bytes >= COMPACT_BYTES {
                waiting.push(p);
                continue;
            }
            let Some(s) = m.as_ref().and_then(|m| m.get(&p.dest)) else {
                continue;
            };
            if s.top
                || s.lease.is_none()
                || s.updated.is_some()
                || !same_slot(&s.compacted, &p.slot)
            {
                continue;
            }
            let n = Structure::qword(&p.slot);
            if n == 0 {
                if frame < p.since + COMPACT_WAIT {
                    waiting.push(p);
                }
                continue;
            }
            // Less than a tenth saved: left as it is.
            if n > s.size || n * 10 > s.size * 9 {
                PRE_COMPACT[3].fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let Some(lease) = Lease::take(n) else {
                continue;
            };
            let lease = Arc::new(lease);
            // SAFETY: an open list; both structures live while the list holds them.
            unsafe {
                // One barrier for all of them, behind the builds: each reads one structure and writes a
                // range of its own, and a barrier before each had the card run them one by one.
                if !std::mem::replace(&mut begun, true) {
                    l.note_rt_moved();
                    crate::cardzones::own(l, "layer: ray-tracing structures compacted");
                    l4.ResourceBarrier(&[uav_barrier()]);
                }
                l4.CopyRaytracingAccelerationStructure(
                    lease.gpu,
                    s.gpu,
                    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
                );
            }
            l.keep(&s.resource);
            l.keep(&lease.resource);
            if let Some(old) = &s.lease {
                l.hold(Box::new(old.clone()));
            }
            l.hold(Box::new(lease.clone()));
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            l.hold(Box::new(Ran(done.clone())));
            copied.push(lease.gpu);
            moving.push(Moving {
                dest: p.dest,
                slot: p.slot,
                old_gpu: s.gpu,
                lease,
                done,
                marker: None,
            });
            count += 1;
            bytes += n;
        }
    }
    if !copied.is_empty() {
        // SAFETY: an open list; the copies' buffers live while it holds them.
        unsafe { l4.ResourceBarrier(&[uav_barrier()]) };
        // The markers: each copy's compacted size, written after the copy.
        if let Some(post) = post_build(copied.len() as u64) {
            // SAFETY: an open list; the buffer is new, in the common state, and held by the
            // list; the copies were made just above.
            unsafe {
                l4.ResourceBarrier(&[transition(
                    &post.resource,
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                )]);
                let base = post.resource.GetGPUVirtualAddress();
                for (i, gpu) in copied.iter().enumerate() {
                    let info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                        DestBuffer: base + 8 * i as u64,
                        InfoType:
                            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                    };
                    l4.EmitRaytracingAccelerationStructurePostbuildInfo(&info, &[*gpu]);
                }
                l4.ResourceBarrier(&[transition(
                    &post.resource,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COMMON,
                )]);
            }
            l.keep(&post.resource);
            for (i, mv) in moving[first_new..].iter_mut().enumerate() {
                mv.marker = Some((post.clone(), i as u32));
            }
            l.hold(Box::new(post));
        }
    }
    let mut c = COMPACTING.lock().unwrap_or_else(|e| e.into_inner());
    c.0.extend(waiting);
    c.1.extend(moving);
}

/// For `crate::hostmem`'s line: the prebuilt structures compacted, their bytes before and
/// after, those left (saving too little) and those rebuilt before their move.
pub(crate) fn compact_line() -> String {
    let n = |i: usize| PRE_COMPACT[i].load(Ordering::Relaxed);
    let reused = |i: usize| REUSE[i].load(Ordering::Relaxed);
    let copies = ranges().as_ref().map_or([0; 3], |p| [p.copy_bytes >> 20, p.triangles, (36 * p.triangles) >> 20]);
    format!(
        "host ray tracing: positions of {} triangles in {} MB (36 bytes each: {} MB); {} prebuilt structures compacted, {} MB to {} MB; {} left as they were, {} rebuilt before their move; \
         of {} asked for {} stood there built and unchanged, {} were kept from before, {} were built again before the card was \
         known to have built them; {} ended with their memory",
        copies[1],
        copies[0],
        copies[2],
        n(0),
        n(1) >> 20,
        n(2) >> 20,
        n(3),
        n(4),
        reused(R_ASKED),
        reused(R_STOOD),
        reused(R_TAKEN),
        reused(R_AGAIN),
        reused(R_ENDED)
    )
}

/// D3D12's (and the title's build descriptions') `ALLOW_UPDATE` build flag.
const ALLOW_UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE.0 as u32;

/// D3D12's (and the title's build descriptions') `ALLOW_COMPACTION` build flag.
const ALLOW_COMPACTION: u32 =
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;

/// A [`PostBuild`] of `qwords` qwords, zeroed; `None` (counted: no buffer) when it cannot be
/// made, and then the call's structures have no compacted size.
fn post_build(qwords: u64) -> Option<Arc<PostBuild>> {
    let (resource, data) = host()?
        .shared_scratch(crate::hostmem::Pool::RayTracing, qwords * 8)
        .or_else(|| {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            None
        })?;
    crate::host::name(&resource, || "host ray tracing: compacted sizes".into());
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(data, 0, qwords as usize * 8) };
    Some(Arc::new(PostBuild { resource, data }))
}

/// After the builds of [`record_jobs`] on `l` (their post-build information
/// written into `post`, in unordered access), each title ask for a compacted size of a
/// structure built here is answered: the qword copied from `post` into the host copy of the
/// title's destination, declared written, so that the layer puts it back into title memory
/// after the submission, where the title reads it (`gbuf_readback_size_qword_then_alloc_q`,
/// two BVH frames later). As a title copy into that memory is (`list.rs` `copy_owned`): a
/// buffer object there leaves its class first; a destination whose copy is the GPU's own
/// memory, or that has no copy, is not answered (counted).
fn give_sizes(
    l: &HostList,
    post: Option<&Arc<PostBuild>>,
    jobs: &[Job],
    descs: &[(
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
        usize,
        Option<u32>,
    )],
) {
    if let Some(post) = post {
        // SAFETY: an open list; `record_jobs` already ended the build passes
        // on this list with a UAV barrier, so only the post-build resource transition
        // to copy source is needed here (larpcity da23cacf).
        unsafe {
            l.list.ResourceBarrier(&[transition(
                &post.resource,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
        }
        l.keep(&post.resource);
    }
    let mut post_barriers = PostCopyBarriers::new(uav_barrier);
    for (_, k, slot) in descs {
        let job = &jobs[*k];
        if job.posts.is_empty() {
            continue;
        }
        let (Some(post), Some(slot)) = (post, slot) else {
            // Built without ALLOW_COMPACTION, or the call's post-build buffer could not be
            // made.
            let why = if job.flags & ALLOW_COMPACTION == 0 {
                C_POST_UNFLAGGED
            } else {
                C_POST_NO_BUFFER
            };
            C[why].fetch_add(job.posts.len() as u64, Ordering::Relaxed);
            continue;
        };
        for &dest in &job.posts {
            // At a piece's address (`crate::pieces`): not memory; refused.
            if crate::pieces::holds(dest, 8) {
                crate::pieces::refused(crate::pieces::Refused::PostBuild, dest, 8);
                continue;
            }
            crate::bufobj::destination(dest as usize, 8);
            // The destination is a slot of the title's staging buffer, memory the GPU owns
            // (the write-combined heap): the size is stored there when the list has run, and
            // the slot remembers its answer for the title's own copy of it into the entry's
            // readback buffer ([`size_copied`]), which is what its CPU reads.
            if crate::regions::owned(dest as usize, 8) {
                let from = post.data as usize + 8 * *slot as usize;
                l.defer_write(dest as *mut u8, crate::queue::Written::Mapped(from), 8);
                SLOTS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(dest, (post.clone(), from));
                continue;
            }
            let Some(copy) = crate::shadow::find(dest, 8)
                .filter(|c| c.left(dest) >= 8 && !c.owned() && !c.uploaded())
            else {
                C[C_POST_NO_COPY].fetch_add(1, Ordering::Relaxed);
                continue;
            };
            copy.refresh(l, dest, 8, Ask::sized(Who::RtRange, 8));
            copy.gpu_writes(l, dest, 8);
            // SAFETY: an open list; both buffers live while the list holds them (the copy is
            // kept by its refresh).
            unsafe {
                l.list.CopyBufferRegion(
                    &copy.buffer,
                    copy.offset(dest),
                    &post.resource,
                    8 * u64::from(*slot),
                    8,
                )
            };
            post_barriers.push(
                copy.buffer.as_raw() as usize,
                || uav_barrier_for(&copy.buffer),
                uav_barrier,
            );
            C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
        }
    }
    let barriers = post_barriers.as_slice();
    if !barriers.is_empty() {
        // SAFETY: an open list; every destination buffer is kept alive for the command list's
        // lifetime via its `Arc<Shadow>` in `copy.refresh` / `copy.gpu_writes`, and
        // `uav_barrier_for` borrows its raw pointer without taking ownership.
        unsafe { l.list.ResourceBarrier(barriers) };
    }
}

struct PostCopyBarriers<B> {
    inline_keys: [usize; 8],
    inline_len: usize,
    overflow_keys: Option<HashSet<usize>>,
    inline_barriers: [B; 8],
    overflow_barriers: Vec<B>,
}

impl<B> PostCopyBarriers<B> {
    fn new(mut make_empty: impl FnMut() -> B) -> Self {
        Self {
            inline_keys: [0; 8],
            inline_len: 0,
            overflow_keys: None,
            inline_barriers: std::array::from_fn(|_| make_empty()),
            overflow_barriers: Vec::new(),
        }
    }

    fn push(
        &mut self,
        key: usize,
        make_barrier: impl FnOnce() -> B,
        mut make_empty: impl FnMut() -> B,
    ) {
        if let Some(set) = self.overflow_keys.as_mut() {
            if set.insert(key) {
                self.overflow_barriers.push(make_barrier());
            }
            return;
        }
        if self.inline_keys[..self.inline_len].contains(&key) {
            return;
        }
        if self.inline_len < self.inline_keys.len() {
            self.inline_keys[self.inline_len] = key;
            self.inline_barriers[self.inline_len] = make_barrier();
            self.inline_len += 1;
            return;
        }
        let mut keys = HashSet::with_capacity(16);
        let mut barriers = Vec::with_capacity(16);
        for i in 0..self.inline_len {
            keys.insert(self.inline_keys[i]);
            barriers.push(std::mem::replace(&mut self.inline_barriers[i], make_empty()));
        }
        keys.insert(key);
        barriers.push(make_barrier());
        self.overflow_keys = Some(keys);
        self.overflow_barriers = barriers;
    }

    fn as_slice(&self) -> &[B] {
        if self.overflow_keys.is_some() {
            &self.overflow_barriers
        } else {
            &self.inline_barriers[..self.inline_len]
        }
    }
}


/// Thread groups a pass of ours dispatches at most in x; its threads step by the threads
/// dispatched (D3D12's limit is 65535).
const MOST_GROUPS: u32 = 65535;

/// The instance counts the title asked top-level sizes for ([`prebuild`]): the host's size to
/// the largest count answered with it. The title sizes a top level's memory once, by a
/// prebuild of its capacity (`xmem_bvh_tlas_prebuild`), and builds any count up to that there.
static TOP_ASKS: Mutex<BTreeMap<u64, u32>> = Mutex::new(BTreeMap::new());

fn top_asks() -> std::sync::MutexGuard<'static, BTreeMap<u64, u32>> {
    TOP_ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The top levels' instance arrays by the structure's name, from its first build until the
/// title gives the memory at that name back ([`arrays_end`]). Taken with no other lock of this
/// module held but the pool's inside it.
static ARRAYS: Mutex<BTreeMap<u64, Arc<Range>>> = Mutex::new(BTreeMap::new());

fn arrays() -> std::sync::MutexGuard<'static, BTreeMap<u64, Arc<Range>>> {
    ARRAYS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title gives `len` bytes of structure memory at `at` back: the instance arrays of the
/// top levels named there go (a list or record that holds one keeps it until it is reset or
/// replaced).
fn arrays_end(at: u64, len: u64) {
    let ended: Vec<Arc<Range>> = {
        let mut a = arrays();
        let names: Vec<u64> = a.range(at..at + len.max(1)).map(|(&n, _)| n).collect();
        names.into_iter().filter_map(|n| a.remove(&n)).collect()
    };
    drop(ended);
}

/// The range of top-level `job`'s instance array: one for the structure's name, at one place
/// from its first build on. The structure is built in place at its name, so a list recorded
/// before a build and run after it traces the new structure: the array it bound when it was
/// recorded ([`structure`]) must be the one that build writes, in the same list order. So the
/// array is made for every count the title can build there: the largest count it asked a
/// top-level size for that fits the range it gave the structure ([`TOP_ASKS`]: its capacity),
/// and no less than this build's. A build of more instances than the array holds gets a new
/// one at another place (counted: must be 0; a list recorded before then reads the old one,
/// which is short of the new structure's instances). `None` when the pool has no room
/// (counted): the top level gets no host structure.
fn instance_array(job: &Job) -> Option<Arc<Range>> {
    let len = u64::from(job.count) * 4;
    if let Some(r) = arrays().get(&job.dest).filter(|r| r.len >= len) {
        return Some(r.clone());
    }
    // (the title's arena entries take a lock of its own: with none of ours held)
    let given = range_at(job.dest).map_or(0, |r| r.1);
    let most = top_asks()
        .range(..=given)
        .map(|(_, &count)| count)
        .max()
        .unwrap_or(0);
    let made = allocate(u64::from(most.max(job.count)) * 4, 0, true);
    match &made {
        Some(r) => {
            if arrays().insert(job.dest, r.clone()).is_some() {
                POS[X_ARRAYS_MOVED].fetch_add(1, Ordering::Relaxed);
            }
        }
        None => {
            map().as_mut().and_then(|m| gone(m, job.dest));
        }
    }
    made
}

/// Records [`TRIANGLES`] for each bottom level of `writes` (its job in `jobs`, its range):
/// one dispatch a geometry, from the geometry descriptions as the build takes them (the
/// decoded indices and positions in place of the console's formats).
fn write_copies(copies: &Copies, l: &HostList, jobs: &[Job], writes: &[(usize, Arc<Range>)]) {
    l.used_pipeline(&"[layer: position copies]".into());
    crate::cardzones::own(l, "layer: position copies for the builds");
    copies.triangles.bind(l);
    for (k, range) in writes {
        let triangles = write_copy(copies, l, &jobs[*k].geometries, range.at);
        l.hold(Box::new(range.clone()));
        POS[X_WRITTEN].fetch_add(1, Ordering::Relaxed);
        POS[X_TRIANGLES].fetch_add(u64::from(triangles), Ordering::Relaxed);
    }
}

/// One copy of [`write_copies`], of `list`'s geometries at `at` in the pool, with [`TRIANGLES`] bound;
/// its triangles.
fn write_copy(copies: &Copies, l: &HostList, list: &[D3D12_RAYTRACING_GEOMETRY_DESC], at: u64) -> u32 {
    let align = |a: u64| (a & !15, (a & 15) as u32);
    let geometries = list.len() as u32;
    let mut first = 0u32;
    let mut next = header_len(list.len());
    {
        for (g, d) in list.iter().enumerate() {
            let triangles = triangles_of(d);
            let (place, end) = layout(d, next);
            next = end;
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let t = unsafe { d.Anonymous.Triangles };
            let index_size = match t.IndexFormat {
                DXGI_FORMAT_R16_UINT => 2,
                DXGI_FORMAT_R32_UINT => 4,
                _ => 0,
            };
            // (a view nothing reads, where a geometry has no such buffer: the vertices', or the
            // pool's)
            let any = if t.VertexBuffer.StartAddress != 0 {
                t.VertexBuffer.StartAddress
            } else {
                copies.gpu
            };
            let (vb, vbias) = align(any);
            let (ib, ibias) = align(if index_size != 0 && t.IndexBuffer != 0 {
                t.IndexBuffer
            } else {
                any
            });
            let (tf, tbias) = align(if t.Transform3x4 != 0 {
                t.Transform3x4
            } else {
                any
            });
            // (A shared layout's thread writes a vertex and the indices of two triangles.)
            let steps = if place.shared { t.VertexCount.max(triangles.div_ceil(2)) } else { triangles };
            let groups = steps.div_ceil(64).clamp(1, MOST_GROUPS);
            let constants = [
                triangles,
                first,
                g as u32,
                geometries,
                t.VertexFormat.0 as u32,
                t.VertexBuffer.StrideInBytes as u32,
                t.VertexCount,
                vbias,
                index_size,
                ibias,
                u32::from(t.Transform3x4 != 0),
                tbias,
                groups * 64,
                place.start,
                u32::from(place.shared),
                0,
            ];
            // SAFETY: an open list; the inputs live while the list holds them (their copies, the
            // call's decode buffer), the pool as long as the process.
            unsafe {
                l.list.SetComputeRoot32BitConstants(
                    0,
                    constants.len() as u32,
                    constants.as_ptr().cast(),
                    0,
                );
                l.list.SetComputeRootShaderResourceView(1, vb);
                l.list.SetComputeRootShaderResourceView(2, ib);
                l.list.SetComputeRootShaderResourceView(3, tf);
                l.list
                    .SetComputeRootUnorderedAccessView(4, copies.gpu + at);
                l.list.Dispatch(groups, 1, 1);
            }
            first += triangles;
        }
    }
    first
}

/// Counts (diagnostics) the instances of a top-level build (`described`, as the call read them)
/// whose bottom level has a copy, and those whose bottom level has a host structure without
/// one, by the instance pass's table of (title, host) pairs and the copies' offsets beside it;
/// and those that name no host structure at an address whose structure ended with its memory
/// ([`ENDED`]).
#[cfg(feature = "diagnostics")]
fn count_instances(described: &[[u32; 16]], table: &[u64], offsets: &[u32]) {
    let (mut with, mut without) = (0u64, 0u64);
    let mut unnamed: Vec<u64> = Vec::new();
    for d in described {
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        if bottom == 0 {
            continue;
        }
        // (the table's title addresses are sorted, as the pass searches them)
        let (mut lo, mut hi) = (0, offsets.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if table[2 * mid] < bottom {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < offsets.len() && table[2 * lo] == bottom {
            if offsets[lo] != NONE {
                with += 1;
            } else {
                without += 1;
            }
        } else {
            unnamed.push(bottom);
        }
    }
    POS[X_WITH].fetch_add(with, Ordering::Relaxed);
    POS[X_WITHOUT].fetch_add(without, Ordering::Relaxed);
    if !unnamed.is_empty() {
        let n = self::with(&ENDED, |e| {
            unnamed.iter().filter(|a| e.contains_key(a)).count()
        });
        C[C_NAMED_ENDED].fetch_add(n as u64, Ordering::Relaxed);
    }
}

fn uav_barrier() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: std::mem::ManuallyDrop::new(None),
            }),
        },
    }
}

fn uav_barrier_for(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: borrowed pointer; barrier does not release it (same as host::transition).
                pResource: unsafe { std::mem::transmute_copy(resource) },
            }),
        },
    }
}

/// Deduplicated resources that need a UAV barrier ahead of
/// `CopyRaytracingAccelerationStructure` and its accompanying positions-pool
/// copy dispatch in [`copied`]: always `from`, `dest` when distinct from `from`
/// (ordering against prior reads/writes to a reused destination buffer on the
/// same list), and `pool` when the positions copy dispatch runs (RAW/WAR on
/// `ready.copies._pool`).
fn pre_copy_uav_targets<T: Copy + Eq>(from: T, dest: T, pool: Option<T>) -> ([T; 3], usize) {
    let mut out = [from; 3];
    let mut len = 1;
    if dest != from {
        out[len] = dest;
        len += 1;
    }
    if let Some(p) = pool
        && !out[..len].contains(&p)
    {
        out[len] = p;
        len += 1;
    }
    (out, len)
}

// ---- our passes ----

/// A compute pass of ours.
struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

impl Pass {
    fn bind(&self, l: &HostList) {
        // SAFETY: an open list; the objects live as long as the process.
        unsafe {
            l.list.SetComputeRootSignature(&self.root);
            l.list.SetPipelineState(&self.pso);
        }
    }
}

/// Root parameters: `constants` constants at b0, then root SRVs and UAVs from register 0 each.
struct RootShape {
    constants: u32,
    srvs: u32,
    uavs: u32,
}

const DECODE_ROOT: RootShape = RootShape {
    constants: 4,
    srvs: 1,
    uavs: 1,
};
/// [`INSTANCES`]: the copies' offsets beside the table (t2), the instance array (u2).
const INSTANCES_ROOT: RootShape = RootShape {
    constants: 4,
    srvs: 3,
    uavs: 3,
};
const TRIANGLES_ROOT: RootShape = RootShape {
    constants: 16,
    srvs: 3,
    uavs: 1,
};
const COPY_ROOT: RootShape = RootShape {
    constants: 4,
    srvs: 0,
    uavs: 1,
};

/// One of our passes, `source` compiled for a root signature of `shape`.
fn pass(device: &ID3D12Device, what: &str, source: &str, shape: &RootShape) -> Option<Pass> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if compiled.is_err() {
        let text = errors.map(|e| {
            // SAFETY: the blob's own bytes.
            let b = unsafe {
                std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize())
            };
            String::from_utf8_lossy(b).into_owned()
        });
        tracing::warn!(
            what,
            errors = text.unwrap_or_default(),
            "host ray tracing: a pass of ours does not compile"
        );
        return None;
    }
    let code = code?;
    let mut params = vec![crate::host::root_param_constants(0, shape.constants)];
    params.extend(
        (0..shape.srvs)
            .map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, r)),
    );
    params.extend(
        (0..shape.uavs)
            .map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, r)),
    );
    let root = crate::host::root_signature_from_params(device, &params).ok()?;
    // SAFETY: the blob's own bytes; the root signature outlives the call.
    let pso = unsafe {
        let bytes =
            std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        })
    };
    match pso {
        Ok(pso) => Some(Pass { root, pso }),
        Err(e) => {
            tracing::warn!(what, error = %e, "host ray tracing: a pass of ours has no pipeline");
            None
        }
    }
}

/// The bytes [`DECODE`] writes for `triangles` triangles, on 256 bytes: 12 a pair.
fn decoded_indices(triangles: u32) -> u64 {
    (u64::from(triangles.div_ceil(2)) * 12).next_multiple_of(256)
}

/// The console's packed index buffer (DXGI format 53) as 16-bit
/// indices (R16_UINT, what the title's prebuilds are told; an index is one of the buffer's
/// 16-bit values), in triangle order, one pair of triangles a thread: the pair's six indices are
/// three whole dwords at 12 bytes a pair, so no two threads write one dword (a store to a
/// `RWByteAddressBuffer` is of dwords). The last pair of an odd count has a second triangle of
/// 0 0 0, past the build's index count. At `bias` bytes into t0: a 12-byte header (dword 0 bits
/// 16:0 the block records, dword 1 the triangle dwords), the 16-byte block records, a dword per
/// triangle (corners in bits 6:0, 13:7, 20:14, block in 31:21), then the 16-bit indices; a
/// block's base in indices is its record's dword 0 bit 14 << 16 | dword 1 bits 15:0. A triangle
/// past the triangle dwords is 0 0 0. `swap`: corners 0 and 2 change places (the geometry's
/// stride bit 15).
const DECODE: &str = r"
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint unused; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint first, uint words) {
    if (t >= triangles || t >= words) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + first + 4u * t);
    uint2 rec = ib.Load2(bias + 12u + 16u * (tri >> 21));
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint at = first + 4u * words;
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    return uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    uint first = 12u + 16u * blocks;
    uint3 a = corners(2u * p, first, words);
    uint3 b = corners(2u * p + 1u, first, words);
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";

/// Bytes of vertex format 16's header before the vertex buffer ([`POSITIONS`]).
const HEADER: u64 = 32;

fn quantised_header_is_finite(header: &[u32; 8]) -> bool {
    (0..3).all(|axis| {
        let offset = f32::from_bits(header[axis]);
        let scale = f32::from_bits(header[axis + 4]);
        let max_scaled = 16_777_215.0_f32 * scale;
        offset.is_finite()
            && scale.is_finite()
            && max_scaled.is_finite()
            && (max_scaled + offset).is_finite()
    })
}

/// Byte offsets in `POSITIONS` are 32-bit. Keep the final 8-byte vertex load
/// inside both the declared vertex range and that addressable offset space.
fn quantised_positions_fit(vertices: u32, stride: u64, bias: u64) -> bool {
    if vertices == 0 {
        return true;
    }
    bias.checked_add(HEADER)
        .and_then(|start| {
            u64::from(vertices - 1)
                .checked_mul(stride)
                .and_then(|last| start.checked_add(last))
        })
        .and_then(|start| start.checked_add(8))
        .is_some_and(|end| end <= (1u64 << 32))
}

/// [`POSITIONS`] on the CPU, for the report: one vertex (dwords `d0`, `d1`) with its geometry's
/// header (8 dwords).
#[cfg(feature = "diagnostics")]
fn quantised(header: &[u32; 8], d0: u32, d1: u32) -> [f64; 3] {
    let q = [d0 >> 8, ((d1 & 0xFFFF) << 8) | (d0 & 0xFF), d1 >> 16];
    let p: [f32; 3] = std::array::from_fn(|i| {
        q[i] as f32 * f32::from_bits(header[4 + i]) + f32::from_bits(header[i])
    });
    let p = p.map(f64::from);
    match header[3] {
        0 => [p[2], p[1], p[0]],
        1 => [p[1], p[2], p[0]],
        _ => p,
    }
}

/// The console's vertex format 16, a quantised position of 8 bytes, as the console's builder
/// decodes it (`LeafRehydration` block 404), written as R32G32B32_FLOAT
/// for every vertex of a geometry, one vertex a thread. [`HEADER`] bytes before the vertex
/// buffer (at `bias` bytes into t0): the offset (3 floats) and a mode dword, then the scale (3
/// floats) at -16. A vertex is two dwords d0, d1 at the stride's step: a = d0 bits 31:8, b = d1
/// bits 15:0 << 8 | d0 bits 7:0, c = d1 bits 31:16, as unsigned integers;
/// p = (a, b, c) * scale + offset per component. The mode orders p's components as x, y, z:
/// 0 (p2, p1, p0), 1 (p1, p2, p0), any other (p0, p1, p2).
const POSITIONS: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint unused; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint4 head = vb.Load4(bias);
    float3 offset = asfloat(head.xyz);
    float3 scale = asfloat(vb.Load3(bias + 16u));
    uint2 d = vb.Load2(bias + 32u + stride * v);
    float3 q = float3(float(d.x >> 8), float(((d.y & 0xFFFFu) << 8) | (d.x & 0xFFu)), float(d.y >> 16));
    float3 p = q * scale + offset;
    float3 o = head.w == 0u ? p.zyx : (head.w == 1u ? p.yzx : p);
    outb.Store3(12u * v, asuint(o));
}
";

/// The title's instance descriptions (64 bytes, the bottom level's title address at +56) with
/// that address replaced by its host structure's, found in the table of (title, host) pairs
/// sorted by title address, and with the flags byte (+55) cut to the four D3D12 instance flags
/// (the title's `rt_instance_flags_to_d3d12` can set 0xC0 there, which is no D3D12 flag). An instance whose structure is not there gets mask 0 and no
/// structure (it stays in its place, so instance indices do not move), and is counted.
///
/// Beside the table, a dword an entry (t2), the pool
/// offset of the entry's copy or [`NONE`]; instance i's goes to dword i of the instance array
/// (u2), [`NONE`] for an instance that names no bottom level or one with no host structure.
const INSTANCES: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint unused; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    // Of the flags byte only the four D3D12 instance flags: the title's can hold 0xC0.
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    if (blas.x != 0u || blas.y != 0u) {
        uint lo = 0u;
        uint hi = entries;
        while (lo < hi) {
            uint mid = (lo + hi) / 2u;
            if (before(table.Load2(16u * mid), blas)) lo = mid + 1u; else hi = mid;
        }
        bool found = false;
        if (lo < entries) {
            uint2 k = table.Load2(16u * lo);
            found = k.x == blas.x && k.y == blas.y;
        }
        if (found) {
            d3.zw = table.Load2(16u * lo + 8u);
            copy = copies.Load(4u * lo);
        } else {
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(0, 1u, was);
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

/// A bottom level's copy of its triangles' positions ([`Range`]), one geometry a dispatch,
/// from the inputs its build reads: vertices at `vbias` bytes into t0 (stride, count, the DXGI
/// format the build takes: the decoded format 16 is R32G32B32_FLOAT), indices at `ibias` into
/// t1 (2 or 4 bytes; 0: none, the vertices in threes), the Transform3x4 at `tbias` into t2
/// (when `transform`), into u0 from the range's start. A vertex is decoded as D3D12 reads it:
/// UNORM n / (2^b - 1), SNORM max(n / (2^(b-1) - 1), -1), a two-component format's z 0, a
/// fourth component not read. An index past the vertices reads the last vertex (a root view
/// has no bounds). Thread 0 writes the geometry's dword of the header (and the first
/// geometry's the count, the last's the total); the threads step by `threads`.
const TRIANGLES: &str = r"
cbuffer C : register(b0) {
    uint triangles; uint first; uint geometry; uint geometries;
    uint format; uint stride; uint vertices; uint vbias;
    uint index_size; uint ibias; uint transform; uint tbias;
    uint threads; uint start; uint shared_vertices; uint unused;
};
ByteAddressBuffer vb : register(t0);
ByteAddressBuffer ib : register(t1);
ByteAddressBuffer tf : register(t2);
RWByteAddressBuffer outb : register(u0);
uint byte_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 3u) * 8u)) & 0xFFu; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
float unorm16(uint h) { return float(h) / 65535.0; }
float snorm16(uint h) { return max(float(asint(h << 16u) >> 16) / 32767.0, -1.0); }
float unorm8(uint b) { return float(b) / 255.0; }
float snorm8(uint b) { return max(float(asint(b << 24u) >> 24) / 127.0, -1.0); }
float3 vertex(uint v) {
    uint a = vbias + stride * min(v, vertices - 1u);
    if (format == 6u) return asfloat(vb.Load3(a));
    if (format == 10u) return f16tof32(uint3(half_at(a), half_at(a + 2u), half_at(a + 4u)));
    if (format == 34u) return float3(f16tof32(uint2(half_at(a), half_at(a + 2u))), 0.0);
    if (format == 13u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), snorm16(half_at(a + 4u)));
    if (format == 37u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), 0.0);
    if (format == 11u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), unorm16(half_at(a + 4u)));
    if (format == 35u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), 0.0);
    if (format == 24u) {
        uint w = vb.Load(a);
        return float3(float(w & 0x3FFu), float((w >> 10) & 0x3FFu), float((w >> 20) & 0x3FFu)) / 1023.0;
    }
    if (format == 28u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), unorm8(byte_at(a + 2u)));
    if (format == 31u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), snorm8(byte_at(a + 2u)));
    if (format == 49u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), 0.0);
    if (format == 51u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), 0.0);
    return float3(0.0, 0.0, 0.0);
}
uint index_of(uint k) {
    if (index_size == 0u) return k;
    if (index_size == 2u) {
        uint a = ibias + 2u * k;
        return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
    }
    return ib.Load(ibias + 4u * k);
}
// (A vertex past the last reads as the last, as `vertex` has it.)
uint3 corners(uint t) {
    return min(uint3(index_of(3u * t), index_of(3u * t + 1u), index_of(3u * t + 2u)), vertices - 1u);
}
float3 placed(float3 p, float4 r0, float4 r1, float4 r2) {
    if (transform == 0u) return p;
    return float3(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0u) {
        if (geometry == 0u) outb.Store(0u, geometries);
        outb.Store(4u + 4u * geometry, first);
        if (geometry + 1u == geometries) outb.Store(8u + 4u * geometry, first + triangles);
        outb.Store(4u * (geometries + 2u) + 4u * geometry, start | shared_vertices);
    }
    float4 r0 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r1 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r2 = float4(0.0, 0.0, 0.0, 0.0);
    if (transform != 0u) {
        r0 = asfloat(tf.Load4(tbias));
        r1 = asfloat(tf.Load4(tbias + 16u));
        r2 = asfloat(tf.Load4(tbias + 32u));
    }
    if (shared_vertices != 0u) {
        uint after = start + ((6u * triangles + 3u) & ~3u);
        for (uint v = id.x; v < vertices; v += threads) outb.Store3(after + 12u * v, asuint(placed(vertex(v), r0, r1, r2)));
        for (uint n = id.x; 2u * n < triangles; n += threads) {
            uint3 a = corners(2u * n);
            if (2u * n + 1u < triangles) {
                uint3 b = corners(2u * n + 1u);
                outb.Store3(start + 12u * n, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
            } else {
                outb.Store2(start + 12u * n, uint2(a.x | (a.y << 16), a.z));
            }
        }
        return;
    }
    for (uint t = id.x; t < triangles; t += threads) {
        float3 p0 = placed(vertex(index_of(3u * t)), r0, r1, r2);
        float3 p1 = placed(vertex(index_of(3u * t + 1u)), r0, r1, r2);
        float3 p2 = placed(vertex(index_of(3u * t + 2u)), r0, r1, r2);
        uint at = start + 36u * t;
        outb.Store3(at, asuint(p0));
        outb.Store3(at + 12u, asuint(p1));
        outb.Store3(at + 24u, asuint(p2));
    }
}
";

/// A range of the pool copied to another: `quads` 16-byte units from byte `source` to byte
/// `dest` of u0, the threads stepping by `threads`.
const COPY: &str = r"
cbuffer C : register(b0) { uint source; uint dest; uint quads; uint threads; };
RWByteAddressBuffer pool : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    for (uint q = id.x; q < quads; q += threads) {
        pool.Store4(dest + 16u * q, pool.Load4(source + 16u * q));
    }
}
";

// ---- what the report says of the structures the committed hits' samples name ----

/// A bottom level's geometry as the host built it.
#[cfg(feature = "diagnostics")]
#[derive(Clone)]
struct Geometry {
    vertex_format: u32,
    stride: u64,
    vertices: u32,
    /// The host's (a packed buffer: R16 after the decode).
    index_format: u32,
    indices: u32,
    transform: bool,
    /// From the title's packed format 53, decoded.
    packed: bool,
    /// From the title's quantised vertex format 16, decoded.
    quantised: bool,
    opaque: bool,
    source: Source,
}

/// Where a geometry's triangles are in title memory, as its build named them: what the report
/// needs to read one triangle again.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Source {
    vertices_at: u64,
    indices_at: u64,
    /// 0: none.
    transform_at: u64,
    /// The low 15 bits, as the build masks it (bit 15 is `swap`).
    stride: u64,
    vertex_format: u32,
    /// The title's: 0 none, 57 R16, 42 R32, 53 packed.
    index_format: u32,
    /// Packed indices: corners 0 and 2 change places.
    swap: bool,
    vertices: u32,
    indices: u32,
}

/// How a bottom level's host structure was last made, and its geometries.
#[cfg(feature = "diagnostics")]
struct Made {
    how: String,
    geometries: Vec<Geometry>,
}

#[cfg(feature = "diagnostics")]
static MADE: Mutex<Option<HashMap<u64, Made>>> = Mutex::new(None);
/// Title addresses whose structure ended with its memory ([`released`]) and where none was
/// made since ([`put`]): an instance that names one ([`count_instances`]) is the title naming a
/// prebuilt structure after its resource's memory was taken back.
#[cfg(feature = "diagnostics")]
static ENDED: Mutex<Option<HashMap<u64, ()>>> = Mutex::new(None);
/// Top levels by title address: the instance descriptions as each of their last
/// [`KEPT_BUILDS`] builds read them, the last first. A top level is built every frame from
/// another instance list, so a sample's instance is looked for by its ID among these. The
/// samples are the first lanes after the report before cleared them, so their build is a
/// whole report interval back: about 65 frames in one run (a report every 5 s at 13 frames a
/// second), one build of a top level a frame.
#[cfg(feature = "diagnostics")]
static TOPS: Mutex<Option<HashMap<u64, std::collections::VecDeque<Arc<Vec<[u32; 16]>>>>>> =
    Mutex::new(None);
#[cfg(feature = "diagnostics")]
const KEPT_BUILDS: usize = 192;
/// The top level last bound to each (program, structure view).
#[cfg(feature = "diagnostics")]
static BOUND_TOPS: Mutex<Option<HashMap<(usize, u32), u64>>> = Mutex::new(None);

/// Opaque bits of rehydrated leaves, by [`leaf_flags`]:
/// structures read, their leaves, leaves whose opaque bit is set, leaves opaque whose geometry
/// is not, leaves not opaque whose geometry is, leaves naming a geometry past the call's,
/// structures not readable, structures whose leaf arrays lie in a buffer the card owns.
#[cfg(feature = "diagnostics")]
const L_STRUCTURES: usize = 0;
#[cfg(feature = "diagnostics")]
const L_LEAVES: usize = 1;
#[cfg(feature = "diagnostics")]
const L_OPAQUE: usize = 2;
#[cfg(feature = "diagnostics")]
const L_LEAF_ONLY: usize = 3;
#[cfg(feature = "diagnostics")]
const L_GEOMETRY_ONLY: usize = 4;
#[cfg(feature = "diagnostics")]
const L_NO_GEOMETRY: usize = 5;
#[cfg(feature = "diagnostics")]
const L_UNREADABLE: usize = 6;
#[cfg(feature = "diagnostics")]
const L_TAKEN: usize = 7;
/// [`L_STRUCTURES`].. since the last report (the report takes them) and since the start.
#[cfg(feature = "diagnostics")]
static LEAVES: [[AtomicU64; 8]; 2] = [const { [const { AtomicU64::new(0) }; 8] }; 2];
/// One line for each of the first [`MISMATCHED_KEPT`] structures with a leaf whose opaque bit
/// differs from its geometry's flag, and how many of them the report has said.
#[cfg(feature = "diagnostics")]
static MISMATCHED: Mutex<(Vec<String>, usize)> = Mutex::new((Vec::new(), 0));
#[cfg(feature = "diagnostics")]
const MISMATCHED_KEPT: usize = 8;
/// A leaf count above this is taken as a header misread.
#[cfg(feature = "diagnostics")]
const MOST_LEAVES: u32 = 1 << 22;

/// Counts the opaque bits of the leaves of the dehydrated source of the rehydrate description
/// at `desc` (the `i`th of its call; `cpu` the call's array of header CPU addresses, or 0)
/// against `job`'s geometries' flags as the host build takes them (`D3D12_RAYTRACING_GEOMETRY_
/// FLAG_OPAQUE`, [`geometry`]). The console's `LeafRehydration` stores each leaf's flags byte
/// as its node's flags, and its bit 0 is the node's opaque bit.
/// Where the DLL's Rehydrate takes them: the header at
/// `cpu[i]`, else at the source (desc +0x20); its +0xC the leaf count, its +0x34 the offset of
/// the leaf arrays from the source. Leaves in groups of 2048: group g's arrays at source +
/// [+0x34] + g * 0x20000, for n leaves: the geometry index (24 bits) of leaf l at 3l, its
/// flags byte at 3n + l. Read with [`peek`]'s reader: the report's reads, not the layer's.
#[cfg(feature = "diagnostics")]
fn leaf_flags(job: &Job, desc: u64, cpu: u64, i: u64) {
    let add = |k: usize, v: u64| {
        for c in &LEAVES {
            c[k].fetch_add(v, Ordering::Relaxed);
        }
    };
    let taken = |at: u64, len: usize| crate::regions::touches_taken(at as usize, len);
    let geometry_opaque: Vec<bool> = job.geometries.iter().map(|g| g.Flags.0 & 1 != 0).collect();
    let source = peek::<u64>(desc + 0x20).unwrap_or(0);
    let header = if cpu != 0 {
        peek::<u64>(cpu + 8 * i).unwrap_or(0)
    } else {
        source
    };
    if header != 0 && taken(header, 0x38) {
        add(L_TAKEN, 1);
        return;
    }
    let Some(h) = peek::<[u32; 14]>(header) else {
        add(L_UNREADABLE, 1);
        return;
    };
    let (leaves, base) = (h[3], h[13]);
    if source == 0 || leaves > MOST_LEAVES {
        add(L_UNREADABLE, 1);
        return;
    }
    let mut bytes = Vec::new();
    let (mut opaque, mut leaf_only, mut geometry_only, mut none) = (0u64, 0u64, 0u64, 0u64);
    for g in 0..leaves.div_ceil(2048) {
        let n = (leaves - g * 2048).min(2048) as usize;
        let at = source + u64::from(base) + u64::from(g) * 0x20000;
        if taken(at, 4 * n) {
            add(L_TAKEN, 1);
            return;
        }
        bytes.resize(4 * n, 0);
        if !crate::host::read_title(at as *const u8, &mut bytes) {
            add(L_UNREADABLE, 1);
            return;
        }
        for l in 0..n {
            let geometry =
                u32::from_le_bytes([bytes[3 * l], bytes[3 * l + 1], bytes[3 * l + 2], 0]);
            let leaf = bytes[3 * n + l] & 1 != 0;
            opaque += u64::from(leaf);
            match geometry_opaque.get(geometry as usize) {
                None => none += 1,
                Some(&g) if g != leaf => {
                    if leaf {
                        leaf_only += 1;
                    } else {
                        geometry_only += 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
    add(L_STRUCTURES, 1);
    add(L_LEAVES, u64::from(leaves));
    add(L_OPAQUE, opaque);
    add(L_LEAF_ONLY, leaf_only);
    add(L_GEOMETRY_ONLY, geometry_only);
    add(L_NO_GEOMETRY, none);
    if leaf_only + geometry_only > 0 {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if m.0.len() < MISMATCHED_KEPT {
            m.0.push(format!(
                "    structure {:#x}: {} geometries ({} opaque), {leaves} leaves ({opaque} opaque), {} differ from their \
                 geometry's flag: {leaf_only} leaf opaque and geometry not, {geometry_only} geometry opaque and leaf \
                 not; {none} name no geometry",
                job.dest,
                geometry_opaque.len(),
                geometry_opaque.iter().filter(|&&o| o).count(),
                leaf_only + geometry_only,
            ));
        }
    }
}

/// `f` on one of the maps above (taken after [`map`]'s lock where both are held).
#[cfg(feature = "diagnostics")]
fn with<K, V, R>(m: &Mutex<Option<HashMap<K, V>>>, f: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
    f(m.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

/// The samples of the committed hits of site `n` (ordinal, a site with a candidate body; `k`
/// its view's place in program `program`, `label` its name in the report) as report lines,
/// from the counts buffer's mapping `counts` (whose sample count it clears). Under each hit:
/// the instance it names, found by its ID among the kept top-level builds ([`find`]), and its
/// triangle checked against title memory ([`check`]); then what the layer knows of each
/// instance found.
#[cfg(feature = "diagnostics")]
fn samples(
    counts: *mut u32,
    program: usize,
    hash: u64,
    n: usize,
    k: usize,
    label: &str,
) -> Vec<String> {
    use larp_shader::emit::sites::{
        SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES,
    };
    if n as u32 >= SAMPLE_SITES {
        return Vec::new();
    }
    let area = (SAMPLES_AT + n as u32 * SITE_SAMPLES) as usize;
    // SAFETY: the mapping holds COUNT_DWORDS dwords, the site's area among them.
    let dword = |i: usize| unsafe { counts.add(i).read_volatile() };
    let f = |w: u32| f32::from_bits(w);
    let bound = with(&BOUND_TOPS, |m| m.get(&(program, k as u32)).copied());
    let mut lines = Vec::new();
    // The instances found, with the geometry the sample names.
    let mut named: Vec<(Found, u32)> = Vec::new();
    let first = area + 1;
    let seen = dword(area);
    let records = seen.min(SAMPLES_KEPT) as usize;
    if seen > 0 {
        lines.push(format!(
            "    {hash:016x} {label}, committed hit: {seen} lanes, the first {records}:"
        ));
    }
    for r in 0..records {
        let w: Vec<u32> = (0..SAMPLE_DWORDS as usize)
            .map(|i| dword(first + r * SAMPLE_DWORDS as usize + i))
            .collect();
        lines.push(format!(
            "      origin ({}, {}, {}) direction ({}, {}, {}) t min {} t max {}; query: t {} instance index {} ID {} \
             geometry {} primitive {} {} face",
            f(w[0]),
            f(w[1]),
            f(w[2]),
            f(w[3]),
            f(w[4]),
            f(w[5]),
            f(w[6]),
            f(w[7]),
            f(w[8]),
            w[9],
            w[10],
            w[11],
            w[12],
            if w[13] != 0 { "front" } else { "back" }
        ));
        let (index, id, geometry) = (w[9], w[10], w[11]);
        let Some(found) = find(bound, index, id) else {
            lines.push(format!("        instance index {index} ID {id}: no kept build of a top level has that ID at that index"));
            continue;
        };
        lines.push(format!(
            "        instance index {index} ID {id}: {}; {}",
            found.at(),
            check(&found, &w)
        ));
        if !named.iter().any(|(n, g)| {
            n.top == found.top && n.back == found.back && n.index == index && *g == geometry
        }) {
            named.push((found, geometry));
        }
    }
    // (a count of 0 again: the next lanes are kept)
    // SAFETY: as above.
    unsafe { counts.add(area).write_volatile(0) };
    if named.is_empty() {
        return lines;
    }
    lines.push(match bound {
        Some(top) => format!("      top level last bound to this view: {top:#x}"),
        None => "      (no top level bound to this site's view is known)".to_owned(),
    });
    for (found, geometry) in named {
        let d = found.d;
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        let rows: Vec<String> = (0..3)
            .map(|r| {
                format!(
                    "({}, {}, {}, {})",
                    f(d[4 * r]),
                    f(d[4 * r + 1]),
                    f(d[4 * r + 2]),
                    f(d[4 * r + 3])
                )
            })
            .collect();
        lines.push(format!(
            "      instance {} ({}): transform {}; ID {} mask {:#x} contribution {} flags {:#x}; bottom level {bottom:#x}",
            found.index,
            found.at(),
            rows.join(" "),
            d[12] & 0xFF_FFFF,
            d[12] >> 24,
            d[13] & 0xFF_FFFF,
            d[13] >> 24,
        ));
        let Some(m) = with(&MADE, |m| {
            m.get(&bottom)
                .map(|m| (m.how.clone(), m.geometries.clone()))
        }) else {
            lines.push(
                "        bottom level: no host structure is known at that address".to_owned(),
            );
            continue;
        };
        let m = Made {
            how: m.0,
            geometries: m.1,
        };
        let g = match m.geometries.get(geometry as usize) {
            Some(g) => format!(
                "geometry {geometry}: vertex format {}{} stride {} vertices {}, index format {}{} indices {}, {}, {}; in \
                 title memory: vertices at {:#x}, indices at {:#x} (format {}{}), transform {}",
                g.vertex_format,
                if g.quantised {
                    " (decoded from the quantised format 16)"
                } else {
                    ""
                },
                g.stride,
                g.vertices,
                g.index_format,
                if g.packed {
                    " (decoded from the packed format)"
                } else {
                    ""
                },
                g.indices,
                if g.transform {
                    "a Transform3x4"
                } else {
                    "no transform"
                },
                if g.opaque { "opaque" } else { "not opaque" },
                g.source.vertices_at,
                g.source.indices_at,
                g.source.index_format,
                if g.source.swap {
                    ", corners 0 and 2 swapped"
                } else {
                    ""
                },
                if g.source.transform_at != 0 {
                    format!("at {:#x}", g.source.transform_at)
                } else {
                    "none".to_owned()
                },
            ),
            None => format!("geometry {geometry}: not among them"),
        };
        lines.push(format!(
            "        bottom level: {}, {} geometries; {g}",
            m.how,
            m.geometries.len()
        ));
    }
    lines
}

/// A sample's instance as a kept top-level build describes it.
#[cfg(feature = "diagnostics")]
struct Found {
    top: u64,
    /// Builds before the top level's last (0: the last).
    back: usize,
    /// Of the top level's kept builds, those with the sample's ID at that index.
    with_id: usize,
    /// Those all describe the instance alike, so which of them the sample saw does not matter.
    alike: bool,
    kept: usize,
    index: u32,
    /// The top level is the one last bound to the sample's view.
    bound: bool,
    /// The instance's description as that build read it.
    d: [u32; 16],
}

#[cfg(feature = "diagnostics")]
impl Found {
    /// Which build it is, for the report.
    fn at(&self) -> String {
        format!(
            "{} of top level {:#x}{} ({} of its {} kept builds have that ID there{})",
            if self.back == 0 {
                "the last build".to_owned()
            } else {
                format!("{} builds before the last", self.back)
            },
            self.top,
            if self.bound {
                ""
            } else {
                ", not the one last bound to this view"
            },
            self.with_id,
            self.kept,
            if self.with_id < 2 {
                ""
            } else if self.alike {
                ", all with the same description"
            } else {
                ", not all with the same description"
            },
        )
    }
}

/// The latest kept build with instance ID `id` at instance index `index`: among the builds of
/// the top level last bound to the view (`bound`) first, then among the other top levels'.
#[cfg(feature = "diagnostics")]
fn find(bound: Option<u64>, index: u32, id: u32) -> Option<Found> {
    with(&TOPS, |m| {
        let mut others: Vec<u64> = m.keys().copied().filter(|&t| Some(t) != bound).collect();
        others.sort_unstable();
        bound.into_iter().chain(others).find_map(|top| {
            let builds = m.get(&top)?;
            let at = |b: &Arc<Vec<[u32; 16]>>| {
                b.get(index as usize)
                    .filter(|d| d[12] & 0xFF_FFFF == id)
                    .copied()
            };
            let (back, d) = builds
                .iter()
                .enumerate()
                .find_map(|(i, b)| at(b).map(|d| (i, d)))?;
            Some(Found {
                top,
                back,
                with_id: builds.iter().filter(|b| at(*b).is_some()).count(),
                alike: builds.iter().filter_map(at).all(|other| other == d),
                kept: builds.len(),
                index,
                bound: Some(top) == bound,
                d,
            })
        })
    })
}

/// A query hit's triangle (sample record `w`) read from title memory, placed by its geometry's
/// Transform3x4 and by the found instance's transform, and the sample's ray intersected with
/// it on the CPU in double precision, beside the query's t and face. Title memory now is not
/// necessarily what the build read (a structure may have been rebuilt since, or its buffers
/// reused); the bottom level's geometries are those of its last build.
#[cfg(feature = "diagnostics")]
fn check(found: &Found, w: &[u32]) -> String {
    let f = |i: usize| f64::from(f32::from_bits(w[i]));
    let (geometry, primitive) = (w[11], w[12]);
    let bottom = u64::from(found.d[14]) | u64::from(found.d[15]) << 32;
    let source = with(&MADE, |m| {
        m.get(&bottom)
            .map(|m| m.geometries.get(geometry as usize).map(|g| g.source))
    });
    let source = match source {
        None => {
            return format!(
                "triangle: no host structure is known at the bottom level's address {bottom:#x}"
            );
        }
        Some(None) => {
            return format!("triangle: geometry {geometry} is not among the bottom level's");
        }
        Some(Some(s)) => s,
    };
    let (indices, v) = match triangle(&source, primitive) {
        Ok(t) => t,
        Err(e) => return format!("triangle (geometry {geometry} primitive {primitive}): {e}"),
    };
    let instance: [f64; 12] = std::array::from_fn(|i| f64::from(f32::from_bits(found.d[i])));
    let world = v.map(|p| apply(&instance, p));
    let (o, d, t_min, t_max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)], f(6), f(7));
    let cpu = match intersect(o, d, world) {
        None => "no intersection".to_owned(),
        Some((t, b1, b2, clockwise)) => {
            // D3D12 decides the face in object space: an instance transform that mirrors does
            // not turn it round; the instance flag TRIANGLE_FRONT_COUNTERCLOCKWISE (0x2) does.
            let front = clockwise ^ (det3(&instance) < 0.0) ^ (found.d[13] >> 24 & 2 != 0);
            format!(
                "t {t:.6}{} (barycentrics {b1:.4}, {b2:.4}) {} face",
                if t < t_min || t > t_max {
                    ", outside t min..t max"
                } else {
                    ""
                },
                if front { "front" } else { "back" }
            )
        }
    };
    let p = |p: [f64; 3]| format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2]);
    format!(
        "triangle (geometry {geometry} primitive {primitive}, indices {} {} {}; world-space vertices from title memory \
         as it holds them now) {} {} {}; CPU: {cpu}; query: t {} {} face",
        indices[0],
        indices[1],
        indices[2],
        p(world[0]),
        p(world[1]),
        p(world[2]),
        f32::from_bits(w[8]),
        if w[13] != 0 { "front" } else { "back" },
    )
}

/// Reads a `T` of title memory for the report, with no count of a read inside a buffer the
/// card owns: the count is of the layer's reads, and this one is the report's.
#[cfg(feature = "diagnostics")]
fn peek<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_title(at as *const u8, bytes).then_some(v)
}

/// Triangle `p` of a geometry from title memory: its three indices and its vertices in the
/// bottom level's space (the geometry's Transform3x4 applied), or what failed.
#[cfg(feature = "diagnostics")]
fn triangle(s: &Source, p: u32) -> Result<([u32; 3], [[f64; 3]; 3]), String> {
    let triangles = if s.index_format == 0 {
        s.vertices / 3
    } else {
        s.indices / 3
    };
    if p >= triangles {
        return Err(format!(
            "primitive {p} is past the geometry's {triangles} triangles"
        ));
    }
    let unreadable = |at: u64| format!("indices at {at:#x} not readable");
    let i: [u32; 3] = match s.index_format {
        0 => [3 * p, 3 * p + 1, 3 * p + 2],
        57 => {
            let at = s.indices_at + 6 * u64::from(p);
            peek::<[u16; 3]>(at)
                .ok_or_else(|| unreadable(at))?
                .map(u32::from)
        }
        42 => {
            let at = s.indices_at + 12 * u64::from(p);
            peek::<[u32; 3]>(at).ok_or_else(|| unreadable(at))?
        }
        53 => packed(s, p)?,
        other => return Err(format!("index format {other} not decoded")),
    };
    if component(s.vertex_format).is_none() {
        return Err(format!("vertex format {} not decoded", s.vertex_format));
    }
    // Format 16: its header, before the vertices ([`POSITIONS`]).
    let header = if s.vertex_format == 16 {
        let at = s.vertices_at.saturating_sub(HEADER);
        Some(
            peek::<[u32; 8]>(at)
                .ok_or_else(|| format!("the format 16 header at {at:#x} not readable"))?,
        )
    } else {
        None
    };
    let mut v = [[0.0; 3]; 3];
    for (c, &x) in i.iter().enumerate() {
        if x >= s.vertices {
            return Err(format!(
                "indices {i:?}: {x} is past the geometry's {} vertices",
                s.vertices
            ));
        }
        let at = s.vertices_at + s.stride * u64::from(x);
        let mut b = [0u8; 12];
        if at == 0
            || !crate::host::read_title(
                at as *const u8,
                &mut b[..vertex_bytes(s.vertex_format) as usize],
            )
        {
            return Err(format!("indices {i:?}: vertex {x} at {at:#x} not readable"));
        }
        v[c] = match &header {
            Some(h) => {
                let d = |k: usize| {
                    u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]])
                };
                quantised(h, d(0), d(1))
            }
            None => position(s.vertex_format, &b)
                .ok_or_else(|| format!("vertex format {} not decoded", s.vertex_format))?,
        };
    }
    if s.transform_at != 0 {
        let t = peek::<[f32; 12]>(s.transform_at)
            .ok_or_else(|| format!("the Transform3x4 at {:#x} not readable", s.transform_at))?;
        let m = t.map(f64::from);
        v = v.map(|x| apply(&m, x));
    }
    Ok((i, v))
}

/// Triangle `p` of a packed index buffer (format 53) from title memory, decoded as [`DECODE`]
/// decodes it, with the corner swap.
#[cfg(feature = "diagnostics")]
fn packed(s: &Source, p: u32) -> Result<[u32; 3], String> {
    let ib = s.indices_at;
    let unreadable = |at: u64| format!("packed indices: {at:#x} not readable");
    let [head, words] = peek::<[u32; 2]>(ib).ok_or_else(|| unreadable(ib))?;
    if p >= words {
        return Err(format!(
            "primitive {p} is past the packed buffer's {words} triangle dwords (decoded as 0 0 0, an inactive triangle)"
        ));
    }
    let first = ib + 12 + 16 * u64::from(head & 0x1_FFFF);
    let tri_at = first + 4 * u64::from(p);
    let tri = peek::<u32>(tri_at).ok_or_else(|| unreadable(tri_at))?;
    let record_at = ib + 12 + 16 * u64::from(tri >> 21);
    let record = peek::<[u32; 2]>(record_at).ok_or_else(|| unreadable(record_at))?;
    let base = u64::from((((record[0] >> 14) & 1) << 16) | (record[1] & 0xFFFF));
    let at = first + 4 * u64::from(words);
    let mut c = [tri & 0x7F, (tri >> 7) & 0x7F, (tri >> 14) & 0x7F];
    if s.swap {
        c.swap(0, 2);
    }
    let mut i = [0u32; 3];
    for (k, corner) in c.into_iter().enumerate() {
        let a = at + 2 * (base + u64::from(corner));
        i[k] = u32::from(peek::<u16>(a).ok_or_else(|| unreadable(a))?);
    }
    Ok(i)
}

/// A vertex position of a format [`component`] takes but 16 ([`quantised`]), from its bytes: x,
/// y, z, with D3D12's third component 0 for a two-component format (a fourth is not read).
#[cfg(feature = "diagnostics")]
fn position(format: u32, b: &[u8; 12]) -> Option<[f64; 3]> {
    let u16at = |i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let float = |i: usize| {
        f64::from(f32::from_le_bytes([
            b[4 * i],
            b[4 * i + 1],
            b[4 * i + 2],
            b[4 * i + 3],
        ]))
    };
    let float16 = |i: usize| half(u16at(i));
    let unorm16 = |i: usize| f64::from(u16at(i)) / 65535.0;
    let snorm16 = |i: usize| (f64::from(u16at(i) as i16) / 32767.0).max(-1.0);
    let unorm8 = |i: usize| f64::from(b[i]) / 255.0;
    let snorm8 = |i: usize| (f64::from(b[i] as i8) / 127.0).max(-1.0);
    let (n, c): (usize, &dyn Fn(usize) -> f64) = match format {
        6 => (3, &float),
        10 => (3, &float16),
        34 => (2, &float16),
        13 => (3, &snorm16),
        37 => (2, &snorm16),
        11 => (3, &unorm16),
        35 => (2, &unorm16),
        28 => (3, &unorm8),
        49 => (2, &unorm8),
        31 => (3, &snorm8),
        51 => (2, &snorm8),
        24 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            return Some([0, 10, 20].map(|s| f64::from((w >> s) & 0x3FF) / 1023.0));
        }
        _ => return None,
    };
    Some(std::array::from_fn(|i| if i < n { c(i) } else { 0.0 }))
}

/// An IEEE half.
#[cfg(feature = "diagnostics")]
fn half(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((h >> 10) & 0x1F);
    let mantissa = f64::from(h & 0x3FF);
    sign * match exponent {
        0 => mantissa * 2f64.powi(-24),
        31 if mantissa == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f64.powi(e - 15),
    }
}

/// A 3x4 row-major affine transform applied to `p`.
#[cfg(feature = "diagnostics")]
fn apply(m: &[f64; 12], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| {
        m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3]
    })
}

/// The determinant of a 3x4 transform's 3x3 part.
#[cfg(feature = "diagnostics")]
fn det3(m: &[f64; 12]) -> f64 {
    dot(
        [m[0], m[1], m[2]],
        cross([m[4], m[5], m[6]], [m[8], m[9], m[10]]),
    )
}

#[cfg(feature = "diagnostics")]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(feature = "diagnostics")]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(feature = "diagnostics")]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The ray `o + t d` against triangle `v` (Moller-Trumbore): t, the barycentrics of vertices
/// 1 and 2, and whether the corners run clockwise seen along the ray (D3D12's front face, in
/// its left-handed space, before the instance's flags); `None` where the ray's line passes
/// outside the triangle or along its plane.
#[cfg(feature = "diagnostics")]
fn intersect(o: [f64; 3], d: [f64; 3], v: [[f64; 3]; 3]) -> Option<(f64, f64, f64, bool)> {
    let (e1, e2) = (sub(v[1], v[0]), sub(v[2], v[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det == 0.0 {
        return None;
    }
    let s = sub(o, v[0]);
    let b1 = dot(s, p) / det;
    let q = cross(s, e1);
    let b2 = dot(d, q) / det;
    if !(0.0..=1.0).contains(&b1) || b2 < 0.0 || b1 + b2 > 1.0 {
        return None;
    }
    // det = -d . (e1 x e2): positive when the corners run clockwise seen along d.
    Some((dot(e2, q) / det, b1, b2, det > 0.0))
}

// ---- the report ----

/// The positions' line of the report: the pool, the copies and arrays in
/// it, what was written, and what a replacement that reads positions counted
/// ([`POSITION_COUNTS_AT`], `delta` the counts buffer's dwords since the last report).
#[cfg(feature = "diagnostics")]
fn positions_report(frames: f64, delta: &[u32]) {
    let x: Vec<u64> = POS.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let per = |i: usize| x[i] as f64 / frames;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let Some((size, used, most, copies, copy_bytes, triangles, arrays, array_bytes)) =
        ranges().as_ref().map(|p| {
            (
                p.size,
                p.used,
                p.most,
                p.copies,
                p.copy_bytes,
                p.triangles,
                p.arrays,
                p.array_bytes,
            )
        })
    else {
        return;
    };
    let d = |i: u32| {
        delta
            .get((POSITION_COUNTS_AT + i) as usize)
            .copied()
            .unwrap_or(0)
    };
    let blocks: Vec<String> = ["site 1", "sites 2 and 5", "site 3", "sites 4 and 6"]
        .iter()
        .enumerate()
        .map(|(b, name)| {
            let b = 3 * b as u32;
            format!(
                "{name}: lanes {:.0}, with positions {:.0}, normals of length 0 {:.0}",
                f64::from(d(b)) / frames,
                f64::from(d(b + 1)) / frames,
                f64::from(d(b + 2)) / frames
            )
        })
        .collect();
    tracing::debug!(
        "  host ray tracing, vertex positions: pool {:.0} MB, {:.1} MB in use, at most {:.1} \
         MB; copies alive {copies} ({:.1} MB, {triangles} triangles), instance arrays alive {arrays} ({:.2} MB); per \
         frame: copies written {:.2} (in their own range again {:.2}) with {:.0} triangles, copies of a copy {:.2}, \
         copies refused (no room) {:.2}, instance arrays written {:.2}, arrays refused (no room: no host top level) \
         {:.2}, arrays made anew at another place for a top level that had one {:.2} (must be 0); instances whose bottom level has a copy {:.1}, whose bottom level has a host structure without one \
         {:.1}; read by replacements, lanes per frame: {}; at the facing test {:.0}, passing it {:.0}",
        mb(size),
        mb(used),
        mb(most),
        mb(copy_bytes),
        mb(array_bytes),
        per(X_WRITTEN),
        per(X_IN_PLACE),
        per(X_TRIANGLES),
        per(X_COPIED),
        per(X_REFUSED),
        per(X_ARRAYS),
        per(X_ARRAYS_REFUSED),
        per(X_ARRAYS_MOVED),
        per(X_WITH),
        per(X_WITHOUT),
        blocks.join("; "),
        f64::from(d(12)) / frames,
        f64::from(d(13)) / frames,
    );
}

/// Counter values at the last report: the sites' cells, instance misses.
#[cfg(feature = "diagnostics")]
static LAST: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The title's failed allocations of structure memory at the last report.
#[cfg(feature = "diagnostics")]
static FAILURES_SEEN: AtomicU64 = AtomicU64::new(0);

/// The report's lines (diagnostics): what the hooks built, refused and bound, and the counts
/// of the sites with a candidate body.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let c: Vec<u64> = C.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let pc: Vec<Vec<u64>> = P
        .iter()
        .map(|p| p.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect())
        .collect();
    let declared = std::mem::take(&mut *DECLARED.lock().unwrap_or_else(|e| e.into_inner()));
    let per = |i: usize| c[i] as f64 / frames;
    let tier = TIER.load(Ordering::Relaxed);
    let Some(ready) = made() else {
        tracing::debug!(
            "  host ray tracing: not running (builder hooked {}, tier {}.{}); prebuilds answered by the console \
             library per frame {:.2}",
            crate::bvh::hooked(),
            tier / 10,
            tier % 10,
            per(C_PREBUILD_CONSOLE),
        );
        return;
    };
    let (alive, bytes, tops) = map_read().as_ref().map_or((0, 0, 0), |m| {
        (
            m.len(),
            m.values().map(|s| s.size).sum::<u64>(),
            m.values().filter(|s| s.top).count(),
        )
    });
    let refused: Vec<String> = Refusal::ALL
        .iter()
        .enumerate()
        .filter(|(i, _)| c[C_REFUSED + i] > 0)
        .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_REFUSED + i)))
        .collect();
    // SAFETY: the counts buffer's mapping, COUNTS_DWORDS dwords; shaders add to it while it
    // is read (a count may be one behind).
    let now: Vec<u32> = unsafe {
        std::slice::from_raw_parts(ready.counts_data as *const u32, COUNTS_DWORDS as usize).to_vec()
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.len() != now.len() {
        *last = vec![0; now.len()];
    }
    let delta: Vec<u32> = now
        .iter()
        .zip(last.iter())
        .map(|(n, l)| n.wrapping_sub(*l))
        .collect();
    *last = now;
    static MISSED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let misses = unnamed(&MISSED);
    let leaves: Vec<u64> = LEAVES[0]
        .iter()
        .map(|v| v.swap(0, Ordering::Relaxed))
        .collect();
    let all: Vec<u64> = LEAVES[1]
        .iter()
        .map(|v| v.load(Ordering::Relaxed))
        .collect();
    let lp = |k: usize| format!("{:.1} ({})", leaves[k] as f64 / frames, all[k]);
    tracing::debug!(
        "  host ray tracing (tier {}.{}), per frame: builds {:.2}, updates {:.2}, top-level builds \
         {:.2} (the table of the bottom levels made again {:.2} times), rehydrates {:.2}, copies {:.2}, rehydrates in the range of the structure they replace {:.2}, packed index buffers decoded {:.2} (taken from their full build by updates {:.2}), quantised \
         (format 16) geometries decoded {:.2} with {:.0} vertices; updates without a structure (full builds) {:.2}, updates given no compacted size {:.2}, \
         copies without a source {:.2}; refused: {}; instances naming no host structure {:.1}; structures alive \
         {alive} ({tops} top levels), {:.1} MB; the layer's scratch (rehydrates) at most {:.1} MB a call; frees {:.2} of a structure, {:.2} \
         of other memory; no buffer {:.2}, not one of our lists {:.2}; rehydrated leaves' opaque bit against \
         their geometry's flag, per frame (since the start): structures read {}, leaves {}, opaque {}, differing \
         {} of which leaf opaque and geometry not {} and geometry opaque and leaf not {}, naming no geometry {}; \
         structures not read: unreadable {}, in a buffer the card owns {}",
        tier / 10,
        tier % 10,
        per(C_BUILDS),
        per(C_UPDATES),
        per(C_TOPS),
        TABLES_REPORTED.swap(0, Ordering::Relaxed) as f64 / frames,
        per(C_REHYDRATES),
        per(C_COPIES),
        per(C_IN_PLACE),
        per(C_DECODED),
        per(C_DECODES_KEPT),
        per(C_POSITIONS),
        per(C_POSITION_VERTICES),
        per(C_UPDATE_WITHOUT),
        per(C_UPDATE_UNSIZED),
        per(C_COPY_WITHOUT),
        if refused.is_empty() {
            "none".to_owned()
        } else {
            refused.join(", ")
        },
        f64::from(misses) / frames,
        bytes as f64 / (1 << 20) as f64,
        SCRATCH_MOST.load(Ordering::Relaxed) as f64 / (1 << 20) as f64,
        per(C_FREED),
        per(C_FREED_OTHER),
        per(C_NO_MEMORY),
        per(C_NO_LIST),
        lp(L_STRUCTURES),
        lp(L_LEAVES),
        lp(L_OPAQUE),
        format!(
            "{:.1} ({})",
            (leaves[L_LEAF_ONLY] + leaves[L_GEOMETRY_ONLY]) as f64 / frames,
            all[L_LEAF_ONLY] + all[L_GEOMETRY_ONLY]
        ),
        lp(L_LEAF_ONLY),
        lp(L_GEOMETRY_ONLY),
        lp(L_NO_GEOMETRY),
        lp(L_UNREADABLE),
        lp(L_TAKEN),
    );
    {
        let (leases, leased, slabs, slab_bytes, own) = slab_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, prebuilt structures (rehydrated, ended with their memory): ranges held {leases} ({:.1} MB) \
             in {slabs} buffers of the layer's ({:.1} MB; of them {own} of one structure); per frame: buffers made \
             {:.2}, released {:.2}; structures ended with their memory {:.2} (of them in no such buffer {:.2}); \
             rehydrates at an address where a structure stands {:.2}; instances of top-level builds naming a \
             structure ended with its memory {:.2} (must be 0)",
            mb(leased),
            mb(slab_bytes),
            per(C_SLABS_MADE),
            per(C_SLABS_RELEASED),
            per(C_ENDED_WITH_MEMORY),
            per(C_ENDED_UNLEASED),
            per(C_REHYDRATE_OVER),
            per(C_NAMED_ENDED),
        );
    }
    {
        let t: [u64; 3] = std::array::from_fn(|i| TRANSFORM_CHECK[i].swap(0, Ordering::Relaxed));
        let check = format!(
            "checked at the list's submission: the same as at the call {:.1}, changed since the call {:.1} (must be \
             0), not readable {:.1}",
            t[T_SAME] as f64 / frames,
            t[T_CHANGED] as f64 / frames,
            t[T_UNREADABLE] as f64 / frames
        );
        tracing::debug!(
            "  host ray tracing, geometry transforms per frame: {:.1} put in the lists' upload memory as the title's \
             bytes at its build and rehydrate calls ({:.1} KB); {check}",
            per(C_TRANSFORMS),
            per(C_TRANSFORMS) * 48.0 / 1024.0,
        );
    }
    let [
        host_slots,
        empty_slots,
        retired,
        run,
        unready,
        dispatches,
        none_shown,
    ] = heap_counts();
    tracing::debug!(
        "  host ray tracing: structures in view-heap slots (since the start): slots showing a host top level \
         {host_slots}, the empty one {empty_slots}; made while the host side was not ready {unready}; remakes after \
         a build retired {retired}, run {run}; dispatches of programs that pick structures from the heap \
         {dispatches}, with no slot showing one {none_shown}"
    );
    {
        let mut unbuilt = std::mem::take(&mut *UNBUILT.lock().unwrap_or_else(|e| e.into_inner()));
        unbuilt.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let walks = {
            let text: Vec<String> = unbuilt
                .iter()
                .map(|u| format!("{} {:.2}", u.0, u.1 as f64 / frames))
                .collect();
            if text.is_empty() {
                "none".to_owned()
            } else {
                text.join(", ")
            }
        };
        let mb = |i: usize| c[i] as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, the title's calls per frame: builds {:.2}, rehydrates {:.2}, copies {:.2}; \
             compaction copies {:.2} \
             ({:.2} MB compacted to {:.2} MB over these frames), compaction copies made as clones: source without \
             ALLOW_COMPACTION {:.2}, its compacted size not read back yet {:.2}; updates of a structure whose update \
             before left another compacted size than its build's {:.2} (taken to be 0); copies of another mode {:.2}; the \
             title's asks for a compacted size {:.2}, given (copied into its readback) {:.2}, not given: structure \
             without ALLOW_COMPACTION {:.2}, no post-build buffer {:.2}, destination with no copy the title reads \
             {:.2}, the rest (no host structure built) {:.2}; asks of another type {:.2}; dispatches of programs \
             that walk the console's structures, which nothing builds: {}",
            per(C_CALL_BUILDS),
            per(C_CALL_REHYDRATES),
            per(C_CALL_COPIES),
            per(C_COMPACTED),
            mb(C_COMPACTED_FROM),
            mb(C_COMPACTED_TO),
            per(C_COMPACT_UNFLAGGED),
            per(C_COMPACT_UNREAD),
            per(C_UPDATE_RESIZED),
            per(C_COPY_OTHER_MODE),
            per(C_POST_ASKED),
            per(C_POST_GIVEN),
            per(C_POST_UNFLAGGED),
            per(C_POST_NO_BUFFER),
            per(C_POST_NO_COPY),
            c[C_POST_ASKED].saturating_sub(
                c[C_POST_GIVEN] + c[C_POST_UNFLAGGED] + c[C_POST_NO_BUFFER] + c[C_POST_NO_COPY]
            ) as f64
                / frames,
            per(C_POST_OTHER_TYPE),
            walks,
        );
    }
    {
        let zero: Vec<String> = Refusal::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| c[C_PREBUILD_ZERO + i] > 0)
            .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_PREBUILD_ZERO + i)))
            .collect();
        tracing::debug!(
            "  host ray tracing, the title's prebuilds per frame: answered with the host's sizes, bottom levels \
             {:.2}, top levels {:.2}; answered 0 (the title allocates and builds nothing): {}; by the console \
             library {:.2}; with a stream description {:.2}",
            per(C_PREBUILD_BOTTOM),
            per(C_PREBUILD_TOP),
            if zero.is_empty() {
                "none".to_owned()
            } else {
                zero.join(", ")
            },
            per(C_PREBUILD_CONSOLE),
            per(C_PREBUILD_STREAM),
        );
    }
    {
        let (arena, arena_bytes, other, other_bytes) = block_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        let failed = crate::bvh::alloc_failures();
        let failed_delta =
            failed.map(|n| n.saturating_sub(FAILURES_SEEN.swap(n, Ordering::Relaxed)));
        tracing::debug!(
            "  host ray tracing, the title's structure memory (host buffers named by their card address): blocks \
             alive, the arena's {arena} ({:.1} MB), the others' (top levels, cube, quad) {other} ({:.1} MB); per \
             frame: blocks made {:.2}, released {:.2}, made by the title's function for want of a buffer {:.2}; \
             builds and copies refused: the host's size larger than the range the title gave {:.2} (must be 0), at an \
             address in no range the title handed out {:.2}; frees of an address neither a range of the arena nor \
             a block {:.2}; structure buffers kept aside for meeting streamed memory's range {:.2}, met it when it \
             was reserved {} (must be 0); the title's failed allocations {}; builds refused for their scratch in \
             the title's buffer: none named {:.2}, not memory the card owns {:.2}, smaller than the host's need \
             {:.2}, a host address not on 256 bytes {:.2} (all must be 0)",
            mb(arena_bytes),
            mb(other_bytes),
            per(C_BLOCKS_MADE),
            per(C_BLOCKS_RELEASED),
            per(C_BLOCKS_TITLE),
            per(C_LARGER),
            per(C_UNPLACED),
            per(C_FREED_NEITHER),
            per(C_ASIDE),
            MET_AT_OPEN.load(Ordering::Relaxed),
            match (failed, failed_delta) {
                (Some(n), Some(d)) =>
                    format!("{:.2} per frame ({n} since the start)", d as f64 / frames),
                _ => "not known for this build".to_owned(),
            },
            per(C_SCRATCH_NONE),
            per(C_SCRATCH_NOT_OWNED),
            per(C_SCRATCH_SHORT),
            per(C_SCRATCH_UNALIGNED),
        );
    }
    for (class, what) in [
        (Class::Positions, "the positions' pool"),
        (Class::Structures, "blocks of the title's structure memory"),
    ] {
        let n = crate::sparse::counts(class);
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, {what} as reserved buffers mapped where they are used (tiled resources tier {}): \
             reserved buffers alive {} ({:.1} MB reserved, {:.1} MB with memory, {} chunks mapped); per frame: \
             chunks mapped {:.2}, unmapped {:.2}; since the start: spans refused for want of heap memory {} (must \
             be 0), buffers made whole in place of reserved ones {}",
            n.tier,
            n.buffers,
            mb(n.reserved),
            mb(n.held),
            n.mapped,
            n.maps as f64 / frames,
            n.unmaps as f64 / frames,
            n.refused,
            n.whole,
        );
    }
    positions_report(frames, &delta);
    {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        let said = m.1;
        if m.0.len() > said {
            tracing::debug!(
                "  host ray tracing, rehydrated structures whose leaves' opaque bit differs from their geometry's \
                 flag (the first {MISMATCHED_KEPT}):\n{}",
                m.0[said..].join("\n")
            );
            m.1 = m.0.len();
        }
    }
    // Per program: its bindings, then each site's agreement.
    let mut programs = Vec::new();
    let mut examples: Vec<String> = Vec::new();
    for (k, n) in pc.iter().enumerate() {
        let Some(hash) = larp_shader::emit::sites::program_hash(k) else {
            break;
        };
        let mut sites = Vec::new();
        for s in 0..larp_shader::emit::sites::sites_listed() {
            let Some((h, site, of, entry)) = larp_shader::emit::sites::counter_site(s) else {
                break;
            };
            if h != hash {
                continue;
            }
            // Numbered from 1, as the design numbers them, with the entry offset.
            let label = format!("site {} of {of} (E {entry:#x})", site + 1);
            let cell = |i: usize| delta.get(4 * s + i).copied().unwrap_or(0);
            // (a site without a candidate body counts nothing)
            if !larp_shader::emit::sites::has_body(s) {
                continue;
            }
            // The structure slot the site's view is bound at (`structure` keys by it).
            let view = larp_shader::emit::sites::view_slot(s as u32).unwrap_or(0) as usize;
            // (lanes traced, candidates, commits, committed hits)
            let lanes = cell(0);
            if lanes == 0 {
                continue;
            }
            let per = |i: usize| f64::from(cell(i)) / f64::from(lanes);
            sites.push(format!(
                "{label} (candidate body): {lanes} lanes traced, {} candidates ({:.2} per lane), {} commits ({:.2} per lane), committed hits {:.2}%",
                cell(1),
                per(1),
                cell(2),
                per(2),
                100.0 * per(3)
            ));
            examples.extend(samples(
                ready.counts_data as *mut u32,
                k,
                hash,
                s,
                view,
                &label,
            ));
        }
        if n.iter().all(|&v| v == 0) && sites.is_empty() {
            continue;
        }
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash:016x}: structure views bound to a host top level {:.2}, to the empty one {:.2}, dispatches \
             dropped before the host side was ready {:.2}, bound with its walks {:.2}; sites with a candidate \
             body (lanes over these frames): {}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
            per(P_WALKS_BOUND),
            if sites.is_empty() { "none".to_owned() } else { sites.join("; ") }
        ));
    }
    for (hash, n) in &declared {
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash}: (a replacement with declared structure views) structure views bound to a host top level \
             {:.2}, to the empty one {:.2}, dispatches dropped before the host side was ready {:.2}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
        ));
    }
    tracing::debug!(
        "  host ray tracing, query programs per frame: {}",
        if programs.is_empty() {
            "none".to_owned()
        } else {
            programs.join(" | ")
        }
    );
    if !examples.is_empty() {
        tracing::debug!(
            "  host ray tracing, committed hits' samples (lanes since the last report):\n{}",
            examples.join("\n")
        );
    }
}

#[cfg(test)]
mod live_parts_tests {
    use super::{
        live_parts, quantised_header_is_finite, quantised_positions_fit, should_drop_unbuilt_rt,
    };

    #[test]
    fn instance_passes_wait_once_a_call_unless_an_array_is_written_twice() {
        let mut written = Vec::new();
        assert_eq!([64, 128, 256].map(|at| super::waits_before(&mut written, at)), [true, false, false]);
        // The second write of an array waits; those behind it stand after that wait.
        assert_eq!([128, 64, 128].map(|at| super::waits_before(&mut written, at)), [true, false, true]);
    }

    #[test]
    fn updates_of_compacted_structures_write_no_compacted_size() {
        use super::{ALLOW_COMPACTION, ALLOW_UPDATE, takes_size};
        let flags = ALLOW_UPDATE | ALLOW_COMPACTION;
        // A full build, and an update of a structure that may still be compacted: sized.
        assert!(takes_size(flags, None, false));
        assert!(takes_size(flags | 0x20, Some(true), false));
        // An update of a compacted structure: no size, unless the title asks for one.
        assert!(!takes_size(flags | 0x20, Some(false), false));
        assert!(takes_size(flags | 0x20, Some(false), true));
        // Never without ALLOW_COMPACTION.
        assert!(!takes_size(ALLOW_UPDATE, None, true));
    }

    #[test]
    fn content_differs_with_any_byte() {
        use super::Content;
        let of = |b: &[u8]| {
            let mut c = Content::new();
            c.bytes(b);
            c.done()
        };
        let bytes: Vec<u8> = (0..300u32).map(|i| (i * 7 % 251) as u8).collect();
        let whole = of(&bytes);
        assert_eq!(whole, of(&bytes));
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut other = bytes.clone();
                other[at] ^= 1 << bit;
                let other = of(&other);
                assert!(whole[0] != other[0] && whole[1] != other[1], "byte {at} bit {bit}");
            }
        }
        // Parts in another order, and the same in parts of whole 64 bytes.
        let mut turned = bytes.clone();
        turned[..128].rotate_left(64);
        assert_ne!(whole, of(&turned));
        let mut c = Content::new();
        c.bytes(&bytes[..192]);
        c.bytes(&bytes[192..]);
        assert_eq!(whole, c.done());
    }

    /// A key of real descriptions in memory: the same for a copy elsewhere, another for a byte
    /// of indices, vertices or transform changed, none for what cannot be read.
    #[test]
    fn a_key_is_of_the_geometry_not_of_where_it_lies() {
        use super::content_key;
        struct Mesh {
            indices: Vec<u16>,
            vertices: Vec<[f32; 3]>,
            transform: [f32; 12],
        }
        let mesh = || Mesh {
            indices: (0..96u16).map(|i| i % 32).collect(),
            vertices: (0..32).map(|i| [i as f32, 1.0, 2.0]).collect(),
            transform: [1.0; 12],
        };
        let key = |m: &Mesh, vb: u64| {
            let mut g = [0u64; 7];
            g[1] = m.transform.as_ptr() as u64;
            g[2] = 57 | 6 << 32;
            g[3] = m.indices.len() as u64 | (m.vertices.len() as u64) << 32;
            g[4] = m.indices.as_ptr() as u64;
            g[5] = vb;
            g[6] = 12;
            let inputs = [1u64, 1, g.as_ptr() as u64];
            content_key(inputs)
        };
        let at = |m: &Mesh| m.vertices.as_ptr() as u64;
        let (a, b) = (mesh(), mesh());
        let whole = key(&a, at(&a));
        assert!(whole.is_some());
        assert_eq!(whole, key(&b, at(&b)));
        let mut c = mesh();
        c.indices[95] ^= 1;
        assert_ne!(whole, key(&c, at(&c)));
        let mut c = mesh();
        c.vertices[31][2] = 2.5;
        assert_ne!(whole, key(&c, at(&c)));
        let mut c = mesh();
        c.transform[11] = 0.0;
        assert_ne!(whole, key(&c, at(&c)));
        assert_eq!(key(&a, 0x10), None);
    }

    #[test]
    #[ignore = "a speed, not a result"]
    fn content_speed() {
        let bytes = vec![7u8; 64 << 20];
        let t = std::time::Instant::now();
        let mut c = super::Content::new();
        c.bytes(&bytes);
        eprintln!("{:?} {:.1} GB/s", c.done(), bytes.len() as f64 / t.elapsed().as_secs_f64() / 1e9);
    }

    #[test]
    fn kept_indices_serve_only_the_same_decodes() {
        use super::same_decodes;
        let kept = [(0usize, 0x1000u64, 64u32, false), (2, 0x1100, 9, true)];
        // The source's address may change between build and update: the same decodes.
        assert!(same_decodes(&kept, &[(0, (0xa000, 12), 64, false), (2, (0xb000, 12), 9, true)]));
        assert!(same_decodes(&kept, &[(0, (0xc000, 4), 64, false), (2, (0xd000, 4), 9, true)]));
        // Another geometry, triangle count, corner swap or number of decodes: not these indices.
        assert!(!same_decodes(&kept, &[(1, (0xa000, 12), 64, false), (2, (0xb000, 12), 9, true)]));
        assert!(!same_decodes(&kept, &[(0, (0xa000, 12), 63, false), (2, (0xb000, 12), 9, true)]));
        assert!(!same_decodes(&kept, &[(0, (0xa000, 12), 64, true), (2, (0xb000, 12), 9, true)]));
        assert!(!same_decodes(&kept, &[(0, (0xa000, 12), 64, false)]));
    }

    #[test]
    fn unbuilt_tlas_dispatch_is_dropped_only_inside_structure_memory() {
        assert!(should_drop_unbuilt_rt(true, true, true, false));
        assert!(!should_drop_unbuilt_rt(false, true, true, false));
        assert!(!should_drop_unbuilt_rt(true, false, true, false));
        assert!(!should_drop_unbuilt_rt(true, true, false, false));
        assert!(!should_drop_unbuilt_rt(true, true, true, true));
    }

    #[test]
    fn quantised_positions_are_bounded_and_finite_before_build() {
        let mut header = [0u32; 8];
        header[4..7].fill(1.0f32.to_bits());
        assert!(quantised_header_is_finite(&header));
        header[1] = f32::NAN.to_bits();
        assert!(!quantised_header_is_finite(&header));

        assert!(quantised_positions_fit(0, u64::MAX, 15));
        assert!(quantised_positions_fit(1, 8, 15));
        assert!(!quantised_positions_fit(u32::MAX, 32_767, 15));
        assert!(!quantised_positions_fit(2, u64::MAX, 15));
    }

    /// Real descriptions read, hashed and turned into host form on four threads as on one.
    #[test]
    fn meshes_read_beside_are_the_meshes() {
        use super::{content_key, describe, read, several};
        let meshes: Vec<(Vec<u16>, Vec<[f32; 3]>)> = (0..600u32)
            .map(|m| {
                ((0..900u32).map(|i| ((i * 7 + m) % 500) as u16).collect(), (0..500u32).map(|v| [v as f32, m as f32, 1.0]).collect())
            })
            .collect();
        let geometries: Vec<[u64; 7]> = meshes
            .iter()
            .map(|(i, v)| [0, 0, 57 | 6 << 32, i.len() as u64 | (v.len() as u64) << 32, i.as_ptr() as u64, v.as_ptr() as u64, 12])
            .collect();
        let inputs: Vec<[u64; 3]> = geometries.iter().map(|g| [1u64, 1, g.as_ptr() as u64]).collect();
        let of = |i: &[u64; 3]| {
            let d = describe(&read::<[u64; 7]>(i[2]).unwrap(), 0).ok().map(|d| (d.ib, d.vb, d.indices, d.vertices));
            (content_key(*i), d)
        };
        let began = std::time::Instant::now();
        let alone: Vec<_> = inputs.iter().map(of).collect();
        let one = began.elapsed();
        for _ in 0..5 {
            let began = std::time::Instant::now();
            let beside = several(&inputs, of);
            println!("600 meshes: {one:?} on one thread, {:?} on four", began.elapsed());
            assert!(beside == alone);
        }
        assert!(alone.iter().all(|a| a.0.is_some() && a.1.is_some()));
        let mut keys: Vec<_> = alone.iter().map(|a| a.0).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 600, "each its own key");
    }

    /// A call of the title's size, its geometry far apart in memory (a time to read, no check of it).
    #[test]
    #[ignore = "a measurement"]
    fn a_call_of_eight_beside() {
        use super::several;
        let memory: Vec<u8> = (0..512usize << 20).map(|i| (i * 31 >> 5) as u8).collect();
        for n in [3usize, 8, 20] {
            let mut at = 1u64;
            let mut time = |beside: bool| {
                let mut all: Vec<f64> = (0..400)
                    .map(|_| {
                        let items: Vec<usize> = (0..n)
                            .map(|_| {
                                at = at.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                                (at >> 20) as usize % (memory.len() - (256 << 10))
                            })
                            .collect();
                        let of = |&i: &usize| memory[i..i + (256 << 10)].chunks_exact(8).fold(0u64, |x, c| x.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap()));
                        let began = std::time::Instant::now();
                        let made: Vec<u64> = if beside { several(&items, of) } else { items.iter().map(of).collect() };
                        std::hint::black_box(made);
                        let took = began.elapsed().as_secs_f64() * 1e6;
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        took
                    })
                    .collect();
                all.sort_by(f64::total_cmp);
                (all[200], all[380])
            };
            let (one, four) = (time(false), time(true));
            println!("{n} structures: {:.0} us in turn (one of twenty {:.0}), {:.0} beside ({:.0})", one.0, one.1, four.0, four.1);
        }
    }

    /// Few or many, on one thread or four: each once, in order.
    #[test]
    fn several_are_made_once_each_and_in_order() {
        use super::{TOGETHER, several};
        use std::sync::atomic::{AtomicUsize, Ordering};
        for n in [0, 1, TOGETHER - 1, TOGETHER, TOGETHER + 1, 97, 1000] {
            for _ in 0..20 {
                let items: Vec<usize> = (0..n).collect();
                let calls = AtomicUsize::new(0);
                let made = several(&items, |&i| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    if i % 37 == 0 {
                        std::thread::yield_now();
                    }
                    i * 3
                });
                assert_eq!(calls.load(Ordering::Relaxed), n);
                assert_eq!(made, items.iter().map(|i| i * 3).collect::<Vec<_>>());
            }
        }
    }

    /// Whatever comes, goes and changes, the parts kept and made again hold what a table made whole
    /// does, in its order.
    #[test]
    fn parts_made_again_are_the_whole_table() {
        use super::{PART, parts_again};
        use std::collections::{BTreeMap, BTreeSet};
        let make = |entries: &mut dyn Iterator<Item = (&u64, &u32)>| {
            let all: Vec<(u64, u32)> = entries.map(|(&a, &v)| (a, v)).collect();
            (!all.is_empty()).then_some(all)
        };
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let (mut m, mut parts, mut changed) = (BTreeMap::new(), BTreeMap::new(), BTreeSet::new());
        for round in 0..400 {
            for _ in 0..next() % 12 {
                // Names on both sides of parts' borders, and the last part there is.
                let near = (next() % 40) << PART;
                let at = if next() % 9 == 0 { u64::MAX - next() % 4 } else { near.wrapping_add(next() % 6).wrapping_sub(3) };
                changed.insert(at >> PART);
                if next() % 3 == 0 { m.remove(&at) } else { m.insert(at, next() as u32) };
            }
            parts_again(&mut parts, std::mem::take(&mut changed), Some(&m), make);
            let kept: Vec<(u64, u32)> = parts.values().flat_map(|p: &std::sync::Arc<Vec<(u64, u32)>>| p.iter().copied()).collect();
            let whole: Vec<(u64, u32)> = m.iter().map(|(&a, &v)| (a, v)).collect();
            assert_eq!(kept, whole, "round {round}");
        }
        let all: Vec<u64> = parts.keys().copied().collect();
        parts_again(&mut parts, all, None::<&BTreeMap<u64, u32>>, make);
        assert!(parts.is_empty());
    }

    #[test]
    fn parts_go_one_behind_the_other() {
        let parts: [&[u64]; 4] = [&[1, 2], &[], &[3], &[4, 5, 6]];
        let mut out = [0u8; 8 * 6 + 3];
        // SAFETY: room for all six, on no boundary.
        unsafe { super::in_line(parts.into_iter(), out.as_mut_ptr().add(3).cast()) };
        let read: Vec<u64> = out[3..].chunks_exact(8).map(|c| u64::from_ne_bytes(c.try_into().unwrap())).collect();
        assert_eq!(read, [1, 2, 3, 4, 5, 6]);
    }

    /// A description read at once is what its fields are one by one.
    #[test]
    fn a_description_is_read_whole() {
        use super::{Refusal, describe, header};
        let g: [u64; 7] = [
            2 << 32,
            0x1000,
            57 | 6 << 32,
            96 | 32 << 32,
            0xAAAA_0000,
            0xBBBB_0000,
            0x8000 | 12,
        ];
        let d = describe(&g, 0x40).ok().expect("a description");
        assert_eq!((d.transform, d.index_format, d.vertex_format), (0x1000, 57, 6));
        assert_eq!((d.indices, d.vertices, d.ib, d.vb), (96, 32, 0xAAAA_0000, 0xBBBB_0000));
        assert_eq!((d.stride, d.swap, d.desc.Flags.0), (12, true, 2));
        let procedural = [1u64, 0, 0, 0, 0, 0, 0];
        assert!(matches!(describe(&procedural, 0), Err(Refusal::Procedural)));
        let two = [g, procedural];
        assert_eq!(super::records::<7>(two.as_ptr() as u64, 2).as_deref(), Some(&two[..]));
        assert_eq!(super::records::<7>(0x10, 2), None);
        assert_eq!(super::records::<7>(0x10, 0), Some(Vec::new()));
        let inputs = [1u64 | 0x43 << 32, 5, g.as_ptr() as u64];
        let h = header(inputs.as_ptr() as u64).ok().expect("inputs");
        assert_eq!((h.top, h.flags, h.count, h.descs), (false, 3, 5, g.as_ptr() as u64));
        assert!(matches!(header(0x10), Err(Refusal::Unreadable)));
    }

    #[test]
    fn live_parts_keeps_entry_arrays_aligned_and_filters_optional_holds() {
        let buffers = [1u8, 2, 3, 4];
        let leases = [10u8];
        let spans = [20u8];
        let ranges = [30u8, 40];
        let items = [
            (
                true,
                0x01,
                0x101,
                99,
                &buffers[0],
                Some(&leases[0]),
                Some(&spans[0]),
                Some(&ranges[0]),
            ),
            (false, 0x10, 0x110, 1, &buffers[1], None, None, None),
            (
                false,
                0x20,
                0x220,
                2,
                &buffers[2],
                Some(&leases[0]),
                None,
                Some(&ranges[0]),
            ),
            (
                false,
                0x30,
                0x330,
                3,
                &buffers[3],
                None,
                Some(&spans[0]),
                Some(&ranges[1]),
            ),
        ];
        let (table, offsets, buffers, leases, spans, ranges) = live_parts(items, 3, |r| usize::from(*r));
        assert_eq!(table, [0x10, 0x110, 0x20, 0x220, 0x30, 0x330]);
        assert_eq!(offsets, [1, 2, 3]);
        assert_eq!(buffers, [2, 3, 4]);
        assert_eq!(leases, [10]);
        assert_eq!(spans, [20]);
        assert_eq!(ranges, [30, 40]);
    }

    #[test]
    fn live_parts_holds_shared_slab_once_without_dropping_ranges() {
        let slab = 7u8;
        let ranges = [10u8, 20];
        let items = [
            (false, 0x10, 0x110, 1, &slab, None::<&u8>, None::<&u8>, Some(&ranges[0])),
            (false, 0x20, 0x220, 2, &slab, None, None, Some(&ranges[1])),
        ];
        let (table, offsets, buffers, _, _, ranges) = live_parts(items, 2, |r| usize::from(*r));
        assert_eq!(table, [0x10, 0x110, 0x20, 0x220]);
        assert_eq!(offsets, [1, 2]);
        assert_eq!(buffers, [7]);
        assert_eq!(ranges, [10, 20]);
    }

    #[test]
    fn triangles_shader_hoists_transform_loads_and_compiles() {
        use super::{D3DCompile, ID3DBlob, PCSTR, TRIANGLES, s};

        let loop_pos = TRIANGLES
            .find("for (uint t = id.x;")
            .expect("triangle loop present");
        let (before_loop, in_loop) = TRIANGLES.split_at(loop_pos);
        assert!(before_loop.contains("if (transform != 0u)"));
        assert_eq!(before_loop.matches("tf.Load4(").count(), 3);
        assert_eq!(in_loop.matches("tf.Load4(").count(), 0);

        // Compile the built-in cs_5_1 shader via D3DCompile to verify syntax and
        // register bindings without needing a GPU device.
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        // SAFETY: static source string and entry/target literals live for the call.
        let res = unsafe {
            D3DCompile(
                TRIANGLES.as_ptr().cast(),
                TRIANGLES.len(),
                PCSTR::null(),
                None,
                None,
                s!("main"),
                s!("cs_5_1"),
                0,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        assert!(res.is_ok(), "TRIANGLES shader failed to compile: {res:?}");
        let blob = code.expect("compiled DXBC blob");
        // SAFETY: valid COM blob returned by D3DCompile.
        assert!(unsafe { blob.GetBufferSize() } > 0);
    }
}

#[cfg(test)]
mod give_sizes_barrier_tests {
    use super::PostCopyBarriers;

    #[test]
    fn empty_targets_produce_no_barriers() {
        let barriers = PostCopyBarriers::new(|| 0usize);
        assert!(barriers.as_slice().is_empty());
    }

    #[test]
    fn duplicate_keys_within_inline_capacity_preserve_order_and_evaluate_once() {
        let mut barriers = PostCopyBarriers::new(|| 0usize);
        let mut calls = 0usize;
        for key in [7usize, 3, 7, 9, 3, 7] {
            barriers.push(
                key,
                || {
                    calls += 1;
                    key * 10
                },
                || 0usize,
            );
        }
        assert_eq!(calls, 3);
        assert_eq!(barriers.as_slice(), [70, 30, 90]);
    }

    #[test]
    fn overflow_past_inline_capacity_deduplicates_preserving_order() {
        let mut barriers = PostCopyBarriers::new(|| 0usize);
        let mut calls = 0usize;
        for key in (0usize..256).chain((0usize..256).rev()) {
            barriers.push(
                key,
                || {
                    calls += 1;
                    key * 10
                },
                || 0usize,
            );
        }
        assert_eq!(calls, 256);
        let expected: Vec<usize> = (0..256).map(|k| k * 10).collect();
        assert_eq!(barriers.as_slice(), expected.as_slice());
    }
}

#[cfg(test)]
mod build_bench {
    use super::*;

    /// What the build flags cost the card: 256 bottom levels of 4,096 triangles (bumpy ground and
    /// boxes on it), built with each set, their sizes, and rays traced through a top level over them
    /// (`LARP_RT_BENCH`: a compute program, `rtb/trace.hlsl` of the notes: t0 the top level, u0 a
    /// count, two root constants).
    #[test]
    #[ignore = "a measurement on the card; LARP_RT_BENCH names the tracing program"]
    fn builds_and_traces_by_flags() {
        const MESHES: u32 = 256;
        const SIDE: u32 = 32; // quads a side of the ground: 2,048 triangles, and 2,048 of boxes
        let program = std::fs::read(std::env::var("LARP_RT_BENCH").expect("LARP_RT_BENCH")).unwrap();
        let mut vertices: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut seed = 1u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed & 0xFFFF) as f32 / 65536.0
        };
        let mut starts = Vec::new();
        for _ in 0..MESHES {
            let (v0, i0) = (vertices.len() as u32, indices.len() as u32);
            for z in 0..=SIDE {
                for x in 0..=SIDE {
                    vertices.push([x as f32 * 12.5 / SIDE as f32, rnd() * 0.2, z as f32 * 12.5 / SIDE as f32]);
                }
            }
            for z in 0..SIDE {
                for x in 0..SIDE {
                    let a = z * (SIDE + 1) + x;
                    indices.extend([a, a + 1, a + SIDE + 1, a + 1, a + SIDE + 2, a + SIDE + 1]);
                }
            }
            while (indices.len() as u32 - i0) / 3 < 4096 {
                let b = vertices.len() as u32 - v0;
                let (o, s) = ([rnd() * 11.0, 0.0, rnd() * 11.0], [0.1 + rnd(), 0.2 + rnd() * 5.0, 0.1 + rnd()]);
                for c in 0..8u32 {
                    let at = |k: usize| o[k] + if c >> k & 1 == 1 { s[k] } else { 0.0 };
                    vertices.push([at(0), at(1), at(2)]);
                }
                for q in [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3u32]] {
                    indices.extend([q[0], q[1], q[2], q[0], q[2], q[3]].map(|i| i + b));
                }
            }
            starts.push((v0, i0, vertices.len() as u32 - v0, 4096 * 3));
        }
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let mut made: Option<ID3D12Device5> = None;
            D3D12CreateDevice(None, windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0, &mut made).unwrap();
            let device = made.unwrap();
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let frequency = queue.GetTimestampFrequency().unwrap() as f64;
            let make = |kind, size: u64, state, flags| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: size.max(256),
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    Flags: flags,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            let card = |size, state| make(D3D12_HEAP_TYPE_DEFAULT, size, state, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let up = |bytes: &[u8]| {
                let b = make(D3D12_HEAP_TYPE_UPLOAD, bytes.len() as u64, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_FLAG_NONE);
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).unwrap();
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
                b
            };
            let bytes = |p: *const u8, n: usize| std::slice::from_raw_parts(p, n);
            let (vb, ib) = (up(bytes(vertices.as_ptr().cast(), vertices.len() * 12)), up(bytes(indices.as_ptr().cast(), indices.len() * 4)));
            let (vc, ic) = (card(vertices.len() as u64 * 12, D3D12_RESOURCE_STATE_COMMON), card(indices.len() as u64 * 4, D3D12_RESOURCE_STATE_COMMON));
            let mut heap: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut heap).unwrap();
            let heap = heap.unwrap();
            let read = make(D3D12_HEAP_TYPE_READBACK, 4096, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_FLAG_NONE);
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let turn = std::cell::Cell::new(0u64);
            let run = |record: &mut dyn FnMut(&ID3D12GraphicsCommandList4)| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList4 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                turn.set(turn.get() + 1);
                queue.Signal(&fence, turn.get()).unwrap();
                fence.SetEventOnCompletion(turn.get(), windows::Win32::Foundation::HANDLE::default()).unwrap();
                device.GetDeviceRemovedReason().unwrap();
            };
            run(&mut |l| {
                l.CopyBufferRegion(&vc, 0, &vb, 0, vertices.len() as u64 * 12);
                l.CopyBufferRegion(&ic, 0, &ib, 0, indices.len() as u64 * 4);
            });
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &program).unwrap();
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: program.as_ptr().cast(), BytecodeLength: program.len() },
                    ..Default::default()
                })
                .unwrap();
            let count = card(256, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC> = starts
                .iter()
                .map(|&(v0, i0, v, i)| D3D12_RAYTRACING_GEOMETRY_DESC {
                    Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                    Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
                    Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                        Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                            Transform3x4: 0,
                            IndexFormat: DXGI_FORMAT_R32_UINT,
                            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                            IndexCount: i,
                            VertexCount: v,
                            IndexBuffer: ic.GetGPUVirtualAddress() + u64::from(i0) * 4,
                            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                                StartAddress: vc.GetGPUVirtualAddress() + u64::from(v0) * 12,
                                StrideInBytes: 12,
                            },
                        },
                    },
                })
                .collect();
            let uav = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
            const AS: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
            let (trace, build) = (
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE.0 as u32,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD.0 as u32,
            );
            for (name, flags) in [
                ("none", 0),
                ("trace", trace),
                ("build", build),
                ("none compactable", ALLOW_COMPACTION),
                ("trace compactable", trace | ALLOW_COMPACTION),
                ("build compactable", build | ALLOW_COMPACTION),
            ] {
                let infos: Vec<_> = geometries
                    .iter()
                    .map(|g| {
                        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                        device.GetRaytracingAccelerationStructurePrebuildInfo(&host_inputs(false, flags, 1, std::slice::from_ref(g), 0), &mut info);
                        info
                    })
                    .collect();
                let whole: u64 = infos.iter().map(|i| i.ResultDataMaxSizeInBytes.next_multiple_of(256)).sum();
                let scratch: u64 = infos.iter().map(|i| i.ScratchDataSizeInBytes.next_multiple_of(256)).sum();
                let (blas, scratch) = (card(whole, AS), card(scratch, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
                let sizes = card(u64::from(MESHES) * 8, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                let mut instances = Vec::new();
                let mut at = 0;
                for (n, i) in infos.iter().enumerate() {
                    let mut transform = [0f32; 12];
                    transform[0] = 1.0;
                    transform[5] = 1.0;
                    transform[10] = 1.0;
                    transform[3] = (n % 16) as f32 * 12.5 - 100.0;
                    transform[11] = (n / 16) as f32 * 12.5 - 100.0;
                    instances.push(D3D12_RAYTRACING_INSTANCE_DESC {
                        Transform: transform,
                        _bitfield1: 0xFF00_0000,
                        _bitfield2: 0,
                        AccelerationStructure: blas.GetGPUVirtualAddress() + at,
                    });
                    at += i.ResultDataMaxSizeInBytes.next_multiple_of(256);
                }
                let placed = up(bytes(instances.as_ptr().cast(), size_of_val(&instances[..])));
                let top_inputs = host_inputs(true, trace, MESHES, &[], placed.GetGPUVirtualAddress());
                let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                device.GetRaytracingAccelerationStructurePrebuildInfo(&top_inputs, &mut info);
                let (tlas, top_scratch) = (
                    card(info.ResultDataMaxSizeInBytes, AS),
                    card(info.ScratchDataSizeInBytes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                );
                let mut best = [f64::MAX; 3];
                for _ in 0..6 {
                    run(&mut |l| {
                        l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        let (mut at, mut s) = (0, 0);
                        for (g, i) in geometries.iter().zip(&infos) {
                            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                                DestAccelerationStructureData: blas.GetGPUVirtualAddress() + at,
                                Inputs: host_inputs(false, flags, 1, std::slice::from_ref(g), 0),
                                SourceAccelerationStructureData: 0,
                                ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress() + s,
                            };
                            l.BuildRaytracingAccelerationStructure(&desc, None);
                            at += i.ResultDataMaxSizeInBytes.next_multiple_of(256);
                            s += i.ScratchDataSizeInBytes.next_multiple_of(256);
                        }
                        l.ResourceBarrier(&[uav.clone()]);
                        l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        l.BuildRaytracingAccelerationStructure(
                            &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                                DestAccelerationStructureData: tlas.GetGPUVirtualAddress(),
                                Inputs: top_inputs,
                                SourceAccelerationStructureData: 0,
                                ScratchAccelerationStructureData: top_scratch.GetGPUVirtualAddress(),
                            },
                            None,
                        );
                        l.ResourceBarrier(&[uav.clone()]);
                        l.SetComputeRootSignature(&root);
                        l.SetPipelineState(&pso);
                        l.SetComputeRootShaderResourceView(0, tlas.GetGPUVirtualAddress());
                        l.SetComputeRootUnorderedAccessView(1, count.GetGPUVirtualAddress());
                        for any in 0..2u32 {
                            l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 + 2 * any);
                            l.SetComputeRoot32BitConstants(2, 2, [7u32, any].as_ptr().cast(), 0);
                            l.Dispatch(120, 68, 1);
                            l.ResourceBarrier(&[uav.clone()]);
                            l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 3 + 2 * any);
                        }
                        l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 6, &read, 0);
                    });
                    let t = (data as *const [u64; 6]).read_volatile();
                    for (b, (from, to)) in best.iter_mut().zip([(0, 1), (2, 3), (4, 5)]) {
                        *b = b.min((t[to] - t[from]) as f64 * 1e3 / frequency);
                    }
                }
                let compacted = (flags & ALLOW_COMPACTION != 0).then(|| {
                    run(&mut |l| {
                        let mut at = 0;
                        let sources: Vec<u64> = infos
                            .iter()
                            .map(|i| {
                                let here = blas.GetGPUVirtualAddress() + at;
                                at += i.ResultDataMaxSizeInBytes.next_multiple_of(256);
                                here
                            })
                            .collect();
                        l.EmitRaytracingAccelerationStructurePostbuildInfo(
                            &D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                                DestBuffer: sizes.GetGPUVirtualAddress(),
                                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                            },
                            &sources,
                        );
                        l.ResourceBarrier(&[transition(&sizes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                        l.CopyBufferRegion(&read, 0, &sizes, 0, u64::from(MESHES) * 8);
                    });
                    (data as *const [u64; MESHES as usize]).read_volatile().iter().sum::<u64>()
                });
                println!(
                    "RTB {name:18} build {:.2} ms, {:.0} KB a mesh{}, rays {:.2} ms nearest, {:.2} ms any",
                    best[0],
                    whole as f64 / 1024.0 / f64::from(MESHES),
                    compacted.map_or(String::new(), |c| format!(" ({:.0} compacted)", c as f64 / 1024.0 / f64::from(MESHES))),
                    best[1],
                    best[2],
                );
            }
        }
    }
}

/// What a few small builds of one call cost the card, and what of it is the asking for their
/// compacted sizes: with each build, behind all of them, or not at all.
#[cfg(test)]
mod few_builds_bench {
    use super::*;

    /// Top levels of the title's sizes by their build flags, one and five at a time; and a frame's updates in one
    /// group, two and three (a wait between groups, as between the title's calls).
    #[test]
    #[ignore = "a measurement on the card"]
    fn top_levels_by_flags_and_updates_by_groups() {
        let host = host().expect("a device");
        let device: ID3D12Device5 = host.device.cast().unwrap();
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let frequency = queue.GetTimestampFrequency().unwrap() as f64;
            let make = |kind, size: u64, state, flags| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: size.max(256),
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    Flags: flags,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            let card = |size, state| make(D3D12_HEAP_TYPE_DEFAULT, size, state, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            // A bumpy sheet of 64 x 32 quads a mesh: 4,096 triangles, its first ones a smaller mesh.
            const MOST: u32 = 32;
            const VERTICES: u32 = 65 * 33;
            let mut vertices: Vec<[f32; 3]> = Vec::new();
            for m in 0..MOST {
                for v in 0..VERTICES {
                    let (x, z) = (v % 65, v / 65);
                    let h = (v.wrapping_mul(2_654_435_761).wrapping_add(m * 97) >> 24) as f32 / 512.0;
                    vertices.push([x as f32, h, z as f32]);
                }
            }
            let indices: Vec<u32> = (0..32 * 64u32)
                .flat_map(|q| {
                    let a = q / 64 * 65 + q % 64;
                    [a, a + 1, a + 65, a + 1, a + 66, a + 65]
                })
                .collect();
            let up = |p: *const u8, n: usize| {
                let b = make(D3D12_HEAP_TYPE_UPLOAD, n as u64, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_FLAG_NONE);
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).unwrap();
                std::ptr::copy_nonoverlapping(p, at.cast(), n);
                b
            };
            let (vn, inn) = (vertices.len() * 12, indices.len() * 4);
            let (vb, ib) = (up(vertices.as_ptr().cast(), vn), up(indices.as_ptr().cast(), inn));
            let (vc, ic) = (card(vn as u64, D3D12_RESOURCE_STATE_COMMON), card(inn as u64, D3D12_RESOURCE_STATE_COMMON));
            let mut heap: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap)
                .unwrap();
            let heap = heap.unwrap();
            let read = make(D3D12_HEAP_TYPE_READBACK, 4096, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_FLAG_NONE);
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let turn = std::cell::Cell::new(0u64);
            let run = |record: &mut dyn FnMut(&ID3D12GraphicsCommandList4)| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList4 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                turn.set(turn.get() + 1);
                queue.Signal(&fence, turn.get()).unwrap();
                fence.SetEventOnCompletion(turn.get(), windows::Win32::Foundation::HANDLE::default()).unwrap();
                device.GetDeviceRemovedReason().unwrap();
            };
            run(&mut |l| {
                l.CopyBufferRegion(&vc, 0, &vb, 0, vn as u64);
                l.CopyBufferRegion(&ic, 0, &ib, 0, inn as u64);
            });
            const LOAD: u64 = 64 << 20;
            let load = (card(LOAD, D3D12_RESOURCE_STATE_COPY_SOURCE), card(LOAD, D3D12_RESOURCE_STATE_COPY_DEST));
            const AS: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
            let (trace, build, little) = (
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE.0 as u32,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD.0 as u32,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_MINIMIZE_MEMORY.0 as u32,
            );
            const UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PERFORM_UPDATE.0 as u32;
            let geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC> = (0..MOST)
                .map(|m| D3D12_RAYTRACING_GEOMETRY_DESC {
                    Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                    Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
                    Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                        Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                            Transform3x4: 0,
                            IndexFormat: DXGI_FORMAT_R32_UINT,
                            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                            IndexCount: 4096 * 3,
                            VertexCount: VERTICES,
                            IndexBuffer: ic.GetGPUVirtualAddress(),
                            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                                StartAddress: vc.GetGPUVirtualAddress() + u64::from(m * VERTICES) * 12,
                                StrideInBytes: 12,
                            },
                        },
                    },
                })
                .collect();
            let size = |inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS| {
                let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info);
                (
                    info.ResultDataMaxSizeInBytes.next_multiple_of(256),
                    info.ScratchDataSizeInBytes.max(info.UpdateScratchDataSizeInBytes).next_multiple_of(256),
                )
            };
            // The clock up first (as in the test above), then `work` timed, in ms.
            let timed = |work: &mut dyn FnMut(&ID3D12GraphicsCommandList4)| {
                run(&mut |l| {
                    for _ in 0..8 {
                        l.CopyBufferRegion(&load.1, 0, &load.0, 0, LOAD);
                        l.ResourceBarrier(&[uav_barrier(), transition(&load.1, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                        l.ResourceBarrier(&[transition(&load.1, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    }
                    l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    work(l);
                    l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                });
                let t = (data as *const [u64; 2]).read_volatile();
                (t[1] - t[0]) as f64 * 1e3 / frequency
            };
            let put = |l: &ID3D12GraphicsCommandList4, inputs, dest: u64, source: u64, scratch: u64| {
                l.BuildRaytracingAccelerationStructure(
                    &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                        DestAccelerationStructureData: dest,
                        Inputs: inputs,
                        SourceAccelerationStructureData: source,
                        ScratchAccelerationStructureData: scratch,
                    },
                    None,
                )
            };
            let flags = trace | ALLOW_UPDATE;
            let (r, s) = size(&host_inputs(false, flags, 1, &geometries[..1], 0));
            let (blas, scratch) = (card(r * u64::from(MOST), AS), card(s * u64::from(MOST), D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
            let (blas, scratch) = (blas.GetGPUVirtualAddress(), scratch.GetGPUVirtualAddress());
            run(&mut |l| {
                for (m, g) in geometries.iter().enumerate() {
                    put(l, host_inputs(false, flags, 1, std::slice::from_ref(g), 0), blas + r * m as u64, 0, scratch + s * m as u64);
                }
                l.ResourceBarrier(&[uav_barrier()]);
            });
            for groups in [1usize, 2, 3, 24] {
                let mut t: Vec<f64> = (0..15)
                    .map(|_| {
                        timed(&mut |l| {
                            for (m, g) in geometries[..24].iter().enumerate() {
                                if m > 0 && m % (24usize.div_ceil(groups)) == 0 {
                                    l.ResourceBarrier(&[uav_barrier()]);
                                }
                                let at = blas + r * m as u64;
                                put(l, host_inputs(false, flags | UPDATE, 1, std::slice::from_ref(g), 0), at, at, scratch + s * m as u64);
                            }
                            l.ResourceBarrier(&[uav_barrier()]);
                        })
                    })
                    .collect();
                t.sort_by(f64::total_cmp);
                println!("24 updates of 4,096 triangles in {groups:2} groups: {:.3} ms (least {:.3})", t[7], t[0]);
            }
            for count in [200u32, 1000, 5000] {
                let instances: Vec<D3D12_RAYTRACING_INSTANCE_DESC> = (0..count)
                    .map(|n| {
                        let mut transform = [0f32; 12];
                        (transform[0], transform[5], transform[10]) = (1.0, 1.0, 1.0);
                        (transform[3], transform[11]) = ((n % 71) as f32 * 40.0, (n / 71) as f32 * 30.0);
                        D3D12_RAYTRACING_INSTANCE_DESC {
                            Transform: transform,
                            _bitfield1: 0xFF00_0000,
                            _bitfield2: 0,
                            AccelerationStructure: blas + r * u64::from(n % MOST),
                        }
                    })
                    .collect();
                let n = size_of_val(&instances[..]);
                let (from, placed) = (up(instances.as_ptr().cast(), n), card(n as u64, D3D12_RESOURCE_STATE_COMMON));
                run(&mut |l| l.CopyBufferRegion(&placed, 0, &from, 0, n as u64));
                for (name, flags) in [
                    ("nothing asked", 0),
                    ("fast trace", trace),
                    ("fast trace, little memory", trace | little),
                    ("little memory", little),
                    ("fast build", build),
                    ("fast build, little memory", build | little),
                ] {
                    let inputs = || host_inputs(true, flags, count, &[], placed.GetGPUVirtualAddress());
                    let (r, s) = size(&inputs());
                    let (tlas, scratch) = (card(5 * r, AS), card(5 * s, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
                    let mut of = |tops: u64, apart: bool| {
                        let mut t: Vec<f64> = (0..11)
                            .map(|_| {
                                timed(&mut |l| {
                                    for k in 0..tops {
                                        put(l, inputs(), tlas.GetGPUVirtualAddress() + r * k, 0, scratch.GetGPUVirtualAddress() + s * k);
                                        if apart {
                                            l.ResourceBarrier(&[uav_barrier()]);
                                        }
                                    }
                                    l.ResourceBarrier(&[uav_barrier()]);
                                })
                            })
                            .collect();
                        t.sort_by(f64::total_cmp);
                        t[5]
                    };
                    println!(
                        "top level of {count:4}, {name:26}: one {:.3} ms, five together {:.3}, five one by one {:.3}; {:.0} KB",
                        of(1, false),
                        of(5, false),
                        of(5, true),
                        r as f64 / 1024.0
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "a measurement on the card"]
    fn sizes_asked_with_the_builds_or_behind_them() {
        let host = host().expect("a device");
        let device: ID3D12Device5 = host.device.cast().unwrap();
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let frequency = queue.GetTimestampFrequency().unwrap() as f64;
            let make = |kind, size: u64, state, flags| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: size.max(256),
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    Flags: flags,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            let card = |size, state| make(D3D12_HEAP_TYPE_DEFAULT, size, state, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            // A bumpy sheet of 64 x 32 quads a mesh: 4,096 triangles, its first ones a smaller mesh.
            const MOST: u32 = 32;
            const VERTICES: u32 = 65 * 33;
            let mut vertices: Vec<[f32; 3]> = Vec::new();
            for m in 0..MOST {
                for v in 0..VERTICES {
                    let (x, z) = (v % 65, v / 65);
                    let h = (v.wrapping_mul(2_654_435_761).wrapping_add(m * 97) >> 24) as f32 / 512.0;
                    vertices.push([x as f32, h, z as f32]);
                }
            }
            let indices: Vec<u32> = (0..32 * 64u32)
                .flat_map(|q| {
                    let a = q / 64 * 65 + q % 64;
                    [a, a + 1, a + 65, a + 1, a + 66, a + 65]
                })
                .collect();
            let up = |p: *const u8, n: usize| {
                let b = make(D3D12_HEAP_TYPE_UPLOAD, n as u64, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_FLAG_NONE);
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).unwrap();
                std::ptr::copy_nonoverlapping(p, at.cast(), n);
                b
            };
            let (vn, inn) = (vertices.len() * 12, indices.len() * 4);
            let (vb, ib) = (up(vertices.as_ptr().cast(), vn), up(indices.as_ptr().cast(), inn));
            let (vc, ic) = (card(vn as u64, D3D12_RESOURCE_STATE_COMMON), card(inn as u64, D3D12_RESOURCE_STATE_COMMON));
            let mut heap: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap)
                .unwrap();
            let heap = heap.unwrap();
            let read = make(D3D12_HEAP_TYPE_READBACK, 4096, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_FLAG_NONE);
            let mut data = std::ptr::null_mut();
            read.Map(0, None, Some(&mut data)).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let turn = std::cell::Cell::new(0u64);
            let run = |record: &mut dyn FnMut(&ID3D12GraphicsCommandList4)| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList4 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                turn.set(turn.get() + 1);
                queue.Signal(&fence, turn.get()).unwrap();
                fence.SetEventOnCompletion(turn.get(), windows::Win32::Foundation::HANDLE::default()).unwrap();
                device.GetDeviceRemovedReason().unwrap();
            };
            run(&mut |l| {
                l.CopyBufferRegion(&vc, 0, &vb, 0, vn as u64);
                l.CopyBufferRegion(&ic, 0, &ib, 0, inn as u64);
            });
            let sizes = card(4096, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            const LOAD: u64 = 64 << 20;
            let load = (card(LOAD, D3D12_RESOURCE_STATE_COPY_SOURCE), card(LOAD, D3D12_RESOURCE_STATE_COPY_DEST));
            const AS: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
            let (trace, build) = (
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE.0 as u32,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD.0 as u32,
            );
            #[derive(Clone, Copy, PartialEq)]
            enum Ask {
                No,
                With,
                Behind,
            }
            let kinds = [
                ("fast trace, compactable, sizes with each", trace | ALLOW_COMPACTION, Ask::With, false),
                ("fast trace, compactable, sizes behind all", trace | ALLOW_COMPACTION, Ask::Behind, false),
                ("fast trace, compactable, no sizes", trace | ALLOW_COMPACTION, Ask::No, false),
                ("fast trace", trace, Ask::No, false),
                ("fast trace, updatable", trace | ALLOW_UPDATE, Ask::No, false),
                ("fast trace, a barrier after each", trace, Ask::No, true),
                ("fast build", build, Ask::No, false),
                ("fast build, updatable", build | ALLOW_UPDATE, Ask::No, false),
                ("neither", 0, Ask::No, false),
            ];
            for (triangles, meshes) in [(256u32, 1u32), (256, 5), (256, 20), (1024, 5), (4096, 1), (4096, 5), (4096, 20)] {
                println!("== {meshes} builds of {triangles} triangles");
                let mut times = vec![Vec::new(); kinds.len()];
                let geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC> = (0..meshes)
                    .map(|m| D3D12_RAYTRACING_GEOMETRY_DESC {
                        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
                        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                                Transform3x4: 0,
                                IndexFormat: DXGI_FORMAT_R32_UINT,
                                VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                                IndexCount: triangles * 3,
                                VertexCount: VERTICES,
                                IndexBuffer: ic.GetGPUVirtualAddress(),
                                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                                    StartAddress: vc.GetGPUVirtualAddress() + u64::from(m * VERTICES) * 12,
                                    StrideInBytes: 12,
                                },
                            },
                        },
                    })
                    .collect();
                let made: Vec<_> = kinds
                    .iter()
                    .map(|k| {
                        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                        device.GetRaytracingAccelerationStructurePrebuildInfo(&host_inputs(false, k.1, 1, &geometries[..1], 0), &mut info);
                        let (r, s) = (info.ResultDataMaxSizeInBytes.next_multiple_of(256), info.ScratchDataSizeInBytes.next_multiple_of(256));
                        (card(r * u64::from(meshes), AS), card(s * u64::from(meshes), D3D12_RESOURCE_STATE_UNORDERED_ACCESS), r, s)
                    })
                    .collect();
                // (The kinds take turns, so that a clock or another program's work falls on all alike.)
                for round in 0..24 {
                    for n in 0..kinds.len() {
                        let k = (n + round) % kinds.len();
                        let (_, flags, ask, apart) = kinds[k];
                        let (blas, scratch, r, s) = &made[k];
                        run(&mut |l| {
                            // (The card's clock sleeps between lists: 32 builds took less than one. Some
                            // milliseconds of copies first, and the clock is up when the builds begin.)
                            for _ in 0..12 {
                                l.CopyBufferRegion(&load.1, 0, &load.0, 0, LOAD);
                                l.ResourceBarrier(&[uav_barrier(), transition(&load.1, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                                l.ResourceBarrier(&[transition(&load.1, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_DEST)]);
                            }
                            l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                            for (m, g) in geometries.iter().enumerate() {
                                let post = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                                    DestBuffer: sizes.GetGPUVirtualAddress() + 8 * m as u64,
                                    InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                                };
                                let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                                    DestAccelerationStructureData: blas.GetGPUVirtualAddress() + r * m as u64,
                                    Inputs: host_inputs(false, flags, 1, std::slice::from_ref(g), 0),
                                    SourceAccelerationStructureData: 0,
                                    ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress() + s * m as u64,
                                };
                                l.BuildRaytracingAccelerationStructure(&desc, (ask == Ask::With).then_some(std::slice::from_ref(&post)));
                                if apart {
                                    l.ResourceBarrier(&[uav_barrier()]);
                                }
                            }
                            l.ResourceBarrier(&[uav_barrier()]);
                            if ask == Ask::Behind {
                                let sources: Vec<u64> = (0..u64::from(meshes)).map(|m| blas.GetGPUVirtualAddress() + r * m).collect();
                                l.EmitRaytracingAccelerationStructurePostbuildInfo(
                                    &D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                                        DestBuffer: sizes.GetGPUVirtualAddress(),
                                        InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                                    },
                                    &sources,
                                );
                                l.ResourceBarrier(&[uav_barrier()]);
                            }
                            l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                            l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                        });
                        let t = (data as *const [u64; 2]).read_volatile();
                        times[k].push((t[1] - t[0]) as f64 * 1e3 / frequency);
                    }
                }
                for (k, t) in kinds.iter().zip(&mut times) {
                    t.sort_by(f64::total_cmp);
                    println!("  {:44} median {:.3} ms, least {:.3}", k.0, t[t.len() / 2], t[0]);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn first_use_for_test(time: &dyn Fn(&str, &dyn Fn() -> bool)) {
    let device = &host().expect("a device").device;
    time("ray tracing: packed indices", &|| pass(device, "packed indices", DECODE, &DECODE_ROOT).is_some());
    time("ray tracing: quantised positions", &|| pass(device, "quantised positions", POSITIONS, &DECODE_ROOT).is_some());
    time("ray tracing: the positions' pool and its passes", &|| make_copies(device, pool_bytes()).is_some());
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    /// Triangles of `indices` over `vertices` vertices at made-up addresses.
    fn geometry(vb: u64, stride: u64, vertices: u32, ib: u64, indices: u32, format: DXGI_FORMAT) -> D3D12_RAYTRACING_GEOMETRY_DESC {
        D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: 0,
                    IndexFormat: format,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: indices,
                    VertexCount: vertices,
                    IndexBuffer: ib,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: vb, StrideInBytes: stride },
                },
            },
        }
    }

    #[test]
    fn a_copy_takes_the_smaller_form_and_never_more_than_before() {
        let at = |v, i, f| layout(&geometry(4096, 12, v, 8192, i, f), 100);
        // A closed mesh: 1,000 triangles over 500 vertices, 12,000 bytes for 36,000.
        assert_eq!(at(500, 3000, DXGI_FORMAT_R16_UINT), (Layout { start: 100, shared: true }, 100 + 6000 + 6000));
        // An odd number of triangles ends its indices on 4 bytes.
        assert_eq!(at(3, 3, DXGI_FORMAT_R16_UINT), (Layout { start: 100, shared: false }, 136));
        assert_eq!(at(4, 9, DXGI_FORMAT_R32_UINT), (Layout { start: 100, shared: true }, 100 + 20 + 48));
        // No indices, a vertex buffer larger than the triangles are worth, more vertices than 16 bits name.
        assert_eq!(at(3000, 3000, DXGI_FORMAT_UNKNOWN).1, 100 + 36_000);
        assert_eq!(at(60_000, 3000, DXGI_FORMAT_R16_UINT), (Layout { start: 100, shared: false }, 100 + 36_000));
        assert!(!at(65_537, 1_200_000, DXGI_FORMAT_R32_UINT).0.shared);
        assert!(at(65_536, 1_200_000, DXGI_FORMAT_R32_UINT).0.shared);
        let list = [geometry(4096, 12, 500, 8192, 3000, DXGI_FORMAT_R16_UINT), geometry(4096, 12, 9, 0, 9, DXGI_FORMAT_UNKNOWN)];
        assert_eq!(copy_len(&list), (24 + 12_000 + 108, 1003));
    }

    /// The function the replacements read a triangle by, the same in all of them.
    fn reader() -> &'static str {
        let sources = [
            include_str!("../../../shaders/replace/08e50a381bf0a55d.compute.hlsl"),
            include_str!("../../../shaders/replace/0fa0a1fcb90a8d21.compute.hlsl"),
            include_str!("../../../shaders/replace/381ef16494cc782d.compute.hlsl"),
            include_str!("../../../shaders/replace/41d9434155880e8a.compute.hlsl"),
            include_str!("../../../shaders/replace/6d7fe7745ab9c6d8.compute.hlsl"),
            include_str!("../../../shaders/replace/8e5d070d8d4793ea.compute.hlsl"),
        ];
        let cut = |s: &'static str| {
            assert!(s.contains("rt_pool : register(u255, space1)"));
            let from = &s[s.find("uint3 rt_triangle(").unwrap()..];
            &from[..from.find("\n}").unwrap() + 2]
        };
        let lines = |s: &'static str| s.lines().map(str::trim_end).collect::<Vec<_>>();
        assert!(sources.iter().all(|s| lines(cut(s)) == lines(cut(sources[0]))));
        cut(sources[0])
    }

    /// Meshes of every kind, written by the pass and read by the replacements' function: the floats of each
    /// corner are the vertices' own, to the bit.
    #[test]
    #[ignore = "needs a card"]
    fn what_is_read_is_what_was_written_to_the_bit() {
        const POOL: u64 = 32 << 20;
        let host = host().expect("a device");
        let copies = make_copies(&host.device, POOL).unwrap();
        let mut seed = 7u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 7
        };
        let (input, data) = host.shared_buffer(crate::hostmem::Pool::Upload, 16 << 20).unwrap();
        // SAFETY: the mapping of that many bytes.
        let data = unsafe { std::slice::from_raw_parts_mut(data, 16 << 20) };
        // SAFETY: a live buffer.
        let gpu = unsafe { input.GetGPUVirtualAddress() };
        let mut used = 0usize;
        let mut put = |bytes: &[u8]| {
            let at = used;
            data[at..at + bytes.len()].copy_from_slice(bytes);
            used = (at + bytes.len()).next_multiple_of(4);
            gpu + at as u64
        };
        let (mut list, mut want) = (Vec::new(), Vec::new());
        // (vertices, triangles, bytes an index, stride)
        for (vertices, triangles, wide, stride) in
            [(1u32, 1u32, 2u32, 12u64), (4, 3, 2, 16), (500, 999, 2, 12), (777, 1000, 4, 20), (40_000, 64_001, 4, 12), (65_536, 90_000, 2, 12), (70_000, 80_000, 4, 12), (300, 100, 0, 12), (5000, 10, 2, 24)]
        {
            let floats: Vec<[f32; 3]> = (0..vertices).map(|_| std::array::from_fn(|_| (random() as f32 - 1.6e7) * 1.234e-3)).collect();
            let bytes: Vec<u8> = floats
                .iter()
                .flat_map(|v| {
                    let mut b: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
                    b.resize(stride as usize, 0xAB);
                    b
                })
                .collect();
            let vb = put(&bytes);
            // (One in fifty points past the vertices: it reads the last.)
            let indices: Vec<u32> = (0..triangles * 3)
                .map(|n| if wide == 0 { n } else if n % 50 == 49 && vertices < 60_000 { vertices + 3 } else { random() % vertices })
                .collect();
            let ib = match wide {
                2 => put(&indices.iter().flat_map(|&i| (i as u16).to_le_bytes()).collect::<Vec<_>>()),
                4 => put(&indices.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>()),
                _ => 0,
            };
            let format = [DXGI_FORMAT_UNKNOWN, DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32_UINT][wide as usize / 2];
            list.push(geometry(vb, stride, vertices, ib, if wide == 0 { 0 } else { triangles * 3 }, format));
            want.push(indices.iter().map(|&i| floats[i.min(vertices - 1) as usize]).collect::<Vec<_>>());
        }
        // One moved by a transform: the pass's arithmetic, checked against its other form below.
        let moved: [f32; 12] = [0.6, -0.8, 0.0, 12.5, 0.8, 0.6, 0.0, -7.25, 0.0, 0.0, 1.1, 0.375];
        let mut turned = list[3];
        turned.Anonymous.Triangles.Transform3x4 = put(&moved.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>());
        list.push(turned);
        let forms: Vec<bool> = list.iter().map(|g| layout(g, 0).0.shared).collect();
        assert_eq!(forms, [true, true, true, true, true, true, false, false, false, true]);
        let (len, triangles) = copy_len(&list);
        let range = allocate(len, triangles, false).unwrap();
        let program = format!(
            "cbuffer C : register(b0) {{ uint copy; uint geometry; uint triangles; uint out_at; }};\n\
             RWByteAddressBuffer rt_pool : register(u0);\nRWByteAddressBuffer outb : register(u1);\n\
             static const uint RT_NONE = 4294967295u;\n{}\n[numthreads(64, 1, 1)]\n\
             void main(uint3 id : SV_DispatchThreadID) {{\n    if (id.x > triangles) return;\n\
             uint3 at = rt_triangle(copy, geometry, id.x);\n\
             if (id.x == triangles) {{ outb.Store3(out_at + 36u * id.x, at); return; }}\n\
             outb.Store3(out_at + 36u * id.x, rt_pool.Load3(at.x));\n\
             outb.Store3(out_at + 36u * id.x + 12u, rt_pool.Load3(at.y));\n\
             outb.Store3(out_at + 36u * id.x + 24u, rt_pool.Load3(at.z));\n}}\n",
            reader()
        );
        let shape = RootShape { constants: 4, srvs: 0, uavs: 2 };
        let read = pass(&host.device, "the replacements' reader", &program, &shape).unwrap();
        let total: u64 = list.iter().map(|g| 36 * (u64::from(triangles_of(g)) + 1)).sum();
        let (out, back) = host.shared_buffer(crate::hostmem::Pool::ReadBack, total).unwrap();
        let l = host.new_list().unwrap();
        copies.triangles.bind(&l);
        assert_eq!(u64::from(write_copy(&copies, &l, &list, range.at)), triangles);
        // SAFETY: an open list of ours; every buffer named lives past the wait below.
        unsafe {
            l.list.ResourceBarrier(&[uav_barrier_for(&copies._pool)]);
            read.bind(&l);
            l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
            l.list.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
            let mut at = 0u32;
            for (g, d) in list.iter().enumerate() {
                let constants = [range.at as u32, g as u32, triangles_of(d), at];
                l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.Dispatch((triangles_of(d) + 1).div_ceil(64), 1, 1);
                at += 36 * (triangles_of(d) + 1);
            }
        }
        l.close();
        crate::sparse::send(host);
        host.execute(&[&l]);
        // SAFETY: mapped memory of that length the card is done with (`execute` waits).
        let back = unsafe { std::slice::from_raw_parts(back.cast::<u32>(), total as usize / 4) };
        let mut at = 0;
        for (g, corners) in want.iter().enumerate() {
            for (n, v) in corners.iter().enumerate() {
                assert_eq!(back[at..at + 3], v.map(f32::to_bits), "geometry {g} corner {n}");
                at += 3;
            }
            assert_eq!(back[at..at + 9][..3], [u32::MAX; 3], "a triangle past the last of geometry {g}");
            at += 9;
        }
        // The turned one: within a rounding of the same sum here.
        for (n, v) in want[3].iter().enumerate() {
            for axis in 0..3 {
                let r = &moved[4 * axis..4 * axis + 4];
                let sum = f64::from(r[0]) * f64::from(v[0]) + f64::from(r[1]) * f64::from(v[1]) + f64::from(r[2]) * f64::from(v[2]) + f64::from(r[3]);
                let got = f64::from(f32::from_bits(back[at + 3 * n + axis]));
                assert!((got - sum).abs() < 0.01, "corner {n} axis {axis}: {got} for {sum}");
            }
        }
        let before = 4 * (list.len() as u64 + 2) + 36 * triangles;
        println!("{triangles} triangles: {} KB for {} KB before", len >> 10, before >> 10);
    }
}
