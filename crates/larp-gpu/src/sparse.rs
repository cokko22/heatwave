//! Buffers whose card memory follows their use: ray tracing's structure memory and positions'
//! pool (`crate::rt`) and the buffers of streamed geometry's pieces (`crate::pieces`), named by
//! addresses that must not change but used in a part of their size.
//!
//! A [`Sparse`] is a D3D12 reserved buffer (`CreateReservedResource`): its address range is its
//! whole size, and card memory is mapped into it chunk by chunk, a chunk a whole number of
//! 64 KiB tiles (`ID3D12CommandQueue::UpdateTileMappings`, whose ranges count "in tiles (not
//! bytes)"; a reserved resource may "have tiles from multiple heaps"). The memory of a chunk is
//! a piece of a heap of `crate::heaps` (kind `Card`, [`crate::heaps::Tiles`]), counted in the
//! memory account (`crate::hostmem`, the pool of the buffer's [`Class`]) while the chunk holds
//! it and back in the heaps when it does not. A buffer's layout is row-major, reserved or not, so its bytes
//! are where a whole buffer's are.
//!
//! Reserved resources need tiled resources tier 1 (`D3D12_FEATURE_D3D12_OPTIONS`); below it
//! they "cannot be used, not even for buffers". There, or where the creation fails,
//! [`Sparse::new`] makes nothing and the caller makes the buffer whole.
//!
//! "Mappings start off all NULL when a resource is initially created", and on tier 1 "GPU
//! reads or writes to NULL mappings are undefined": nothing may touch a chunk that is not
//! mapped. So what uses bytes of a buffer holds a [`Span`] of them ([`Sparse::span`]): each
//! chunk it touches counts one more user, and a chunk with no memory takes its piece then, at
//! the call, so that a want of heap memory is known where the work can still be refused. The
//! span's drop counts the users down. A chunk is unmapped (no memory), taken (its piece, the
//! mapping not yet on a queue) or mapped. A taken chunk whose users go to none gives its piece
//! back at once: nothing on a queue maps it. A mapped chunk with no user for [`IDLE_US`] is
//! unmapped: a structure freed and another built in its place a frame later costs no queue
//! operation.
//!
//! Acceleration structures (the ray-tracing specification, "Acceleration structure memory
//! restrictions"): "if a tile is ever mapped into an ASB and a non-ASB simultaneously ... this
//! is an error", so a piece is in one buffer at a time: it goes back to the heaps only after
//! its mapping to NULL has run ([`send`]), and a buffer that ends maps its chunks to NULL
//! before its pieces go. "Mapping a tile into or out of an acceleration structure invalidates
//! that tile's contents": a chunk is mapped before the first build into it, and unmapped only
//! with no user, so with no structure that lies in it.
//!
//! The queue operations ([`send`], from `Host::submit` beside the layer's other sends, ahead of
//! the submission's lists and under the submission lock): every taken chunk is mapped, on the
//! graphics queue, the send marked so that every compute submission from here on goes behind
//! it; every chunk to be unmapped is mapped to the spare one of its class ([`PARK`]) there, behind every compute flight in the
//! air, and its piece goes back once the submission has finished (`crate::host::retire`). All
//! of a buffer's mappings go to the one queue, so they run in the order they were decided. A
//! span taken while a list is recorded has its chunks mapped at the start of the next
//! submission, whichever it is, ahead of that submission's lists; the list is submitted then or
//! later, behind the mapping in the graphics queue's order or by the compute queue's wait for
//! the sends.
//!
//! The pieces' buffers ([`Class::Geometry`]) are written from the copy queue (a piece's bytes
//! going up, `Host::pieces_send`), which nothing above orders against the graphics queue. So
//! every send that maps a chunk of theirs is followed by a signal of a fence of its own on the
//! graphics queue (`Host::geometry_tiles_sent`), and the copy queue waits for it before the
//! copies of that submission or any later one (`Host::copies_behind_tiles`): a copy into a
//! piece runs with the piece's chunks mapped. An unmapping needs no such wait: a chunk is
//! unmapped only when no piece holds it, and one a piece takes after that is mapped anew, behind
//! the unmapping on the same queue. A copy queued for a piece released since
//! may run with its chunk unmapped, and is dropped there: such a buffer is reserved only from
//! tier 2, where "writes to NULL mappings are discarded" and reads of them give zeros (a read
//! rounded up past a piece's end may reach a chunk with no memory). A chunk that had memory is not
//! mapped to NULL when it goes but to a spare one ([`PARK`]): such a copy lands there, and such a read
//! finds what the last one left, as one that reaches another piece's bytes does.
//!
//! Lock order: [`SPARSE`] is taken under any of `crate::rt`'s locks (a span dropped with a
//! structure's record, a range of the positions' pool, what a top level holds or what a heap
//! slot shows, under the lock of what held it) and under `crate::pieces`' state (a piece's
//! span taken and dropped), never before one; under it only the heaps'
//! lock is taken (a chunk's piece taken or given back), and under that the list of what was
//! made (`crate::made`, a new heap). The submission lock is held around
//! [`send`] and never taken under [`SPARSE`]; nothing is retired under it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// D3D12's tile.
const TILE: u64 = D3D12_TILED_RESOURCE_TILE_SIZE_IN_BYTES as u64;

/// How long a mapped chunk stands with no user before it is unmapped, in microseconds.
const IDLE_US: u64 = 2_000_000;

/// [`IDLE_US`] while the card's memory is past its budget: idle chunks go back sooner,
/// so the memory goes where it is asked for (vodka 7132b81e6, #3521). Not from the layer's
/// target on: an 8 GB card stands past that all the time, and the mappings took 0.24 ms a
/// frame for 0.04 (2026-12-25).
const PRESSURE_IDLE_US: u64 = 500_000;

/// How long a mapped chunk stands idle before it is unmapped now: [`PRESSURE_IDLE_US`] past
/// the budget, else [`IDLE_US`]. Asked before the registry's lock is taken (the card's
/// figures have a lock of their own); a calm answer is kept for 50 ms on this thread, so a
/// calm submission does not look at the figures each time.
fn idle_us() -> u64 {
    thread_local! {
        static CALM_UNTIL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    let now = crate::host::now_us();
    if now < CALM_UNTIL.get() {
        return IDLE_US;
    }
    if crate::cardmem::figures().is_some_and(|f| f.over_budget()) {
        PRESSURE_IDLE_US
    } else {
        CALM_UNTIL.set(now + 50_000);
        IDLE_US
    }
}

/// What a buffer is for, for the counts.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// The positions' pool.
    Positions = 0,
    /// The title's structure memory.
    Structures = 1,
    /// The buffers of streamed geometry's pieces.
    Geometry = 2,
}

/// How many [`Class`]es there are.
const CLASSES: usize = 3;

impl Class {
    /// The pool of the memory account its chunks' memory is counted in.
    fn pool(self) -> crate::hostmem::Pool {
        match self {
            Class::Positions | Class::Structures => crate::hostmem::Pool::RayTracing,
            Class::Geometry => crate::hostmem::Pool::Geometry,
        }
    }

    /// The least tiled resources tier a buffer of it is reserved at: where nothing touches a
    /// chunk that is not mapped, the first; where a read or a late write may (module comment,
    /// the pieces' buffers), the second.
    fn tier(self) -> i32 {
        match self {
            Class::Positions | Class::Structures => D3D12_TILED_RESOURCES_TIER_1.0,
            Class::Geometry => D3D12_TILED_RESOURCES_TIER_2.0,
        }
    }
}

/// A reserved buffer, mapped where it is used. Its memory is let go when the last holder drops
/// it: the owner and every [`Span`] of it.
pub(crate) struct Sparse {
    id: u64,
    resource: ID3D12Resource,
    width: u64,
    /// A chunk's bytes: whole tiles.
    chunk: u64,
    class: Class,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Sparse {}
// SAFETY: as above.
unsafe impl Sync for Sparse {}

/// Chunks `first` to `last` of a [`Sparse`] in use: mapped from the next submission on, and not
/// unmapped while the span is held.
pub(crate) struct Span {
    sparse: Arc<Sparse>,
    first: u32,
    last: u32,
}

/// A chunk with memory: its users, its piece, whether its mapping was sent, and since when it
/// has had no user (the time its last user went, in [`crate::host::now_us`]'s microseconds).
struct Chunk {
    users: u32,
    tiles: crate::heaps::Tiles,
    mapped: bool,
    idle_at: Option<u64>,
}

/// A buffer alive, by its id: its chunks with memory, by index. `dead`: its owner and spans are
/// gone; its mapped chunks are mapped to NULL at the next [`send`], then it goes.
struct Entry {
    resource: ID3D12Resource,
    chunk: u64,
    width: u64,
    class: Class,
    chunks: BTreeMap<u32, Chunk>,
    dead: bool,
}

/// The buffers alive and the work for the next [`send`]: chunks taken (to be mapped), chunks
/// whose last user went (by that time, oldest first; one used again since is passed over), and
/// buffers ended with chunks mapped.
struct Registry {
    buffers: BTreeMap<u64, Entry>,
    next: u64,
    to_map: BTreeSet<(u64, u32)>,
    idle: VecDeque<(u64, u64, u32)>,
    dead: Vec<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Registry {}

static SPARSE: Mutex<Registry> =
    Mutex::new(Registry { buffers: BTreeMap::new(), next: 0, to_map: BTreeSet::new(), idle: VecDeque::new(), dead: Vec::new() });

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    SPARSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether [`send`] has work: set under [`SPARSE`]'s lock, read without it.
static PENDING: AtomicBool = AtomicBool::new(false);

/// What the chunks of streamed geometry that go are mapped to instead of NULL: a piece of a chunk's
/// size, all of them the same one. On AMD's driver the graphics queue stands 0.75 ms at every
/// mapping of 4 MB to NULL, every time (298 of 298), and hardly ever where another heap's memory
/// takes the place (`host.rs`, `what_making_memory_costs_the_card`, 2026-12-23). What a late copy
/// writes there and a read rounded up reads there is nobody's, as other pieces' bytes behind a
/// piece's end are. Not for ray tracing's: a tile is not in an acceleration structure's buffer and
/// another's at once. `LARP_PARK_CHUNKS=0`: to NULL.
///
/// Ray tracing's too, each class its own piece ("mapped into an ASB and a non-ASB simultaneously" is an
/// error): its chunks went to NULL until 2026-12-25, and the graphics queue stood 10 and 18 ms in a drive
/// within 5 ms of one that did. Nothing reads them: a chunk that goes has no user.
static PARK: [std::sync::OnceLock<crate::heaps::Tiles>; CLASSES] = [const { std::sync::OnceLock::new() }; CLASSES];

impl Class {
    /// The largest chunk of its buffers (`crate::rt`, `crate::pieces`); a smaller one goes to its first part.
    fn parked_chunk(self) -> u64 {
        match self {
            Class::Positions => 1 << 20,
            Class::Structures => 64 << 10,
            Class::Geometry => PARKED_CHUNK,
        }
    }

    /// The heaps its tiles come from: geometry's tiles move; ray tracing's never do, and have heaps of
    /// their own.
    fn heaps(self) -> crate::heaps::Kind {
        if self == Class::Geometry || !crate::cardmem::defrag() {
            crate::heaps::Kind::CardTiles
        } else {
            crate::heaps::Kind::CardTilesPinned
        }
    }
}

/// Where a chunk of `chunk` bytes of a buffer of `class` goes when its memory does ([`PARK`]).
fn parked(class: Class, chunk: u64) -> Option<(ID3D12Heap, u32)> {
    let park = &PARK[class as usize];
    if chunk > class.parked_chunk() {
        return None;
    }
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_PARK_CHUNKS").as_deref().map(str::trim) != Ok("0"));
    if !*ON {
        return None;
    }
    if park.get().is_none() {
        // (Without memory for it now, a later one asks again, a second on.)
        static ASKED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
        let now = crate::host::now_us().max(1);
        let asked = ASKED[class as usize].load(Ordering::Relaxed);
        if asked != 0 && now < asked + 1_000_000 {
            return None;
        }
        ASKED[class as usize].store(now, Ordering::Relaxed);
        let tiles = crate::host::host().and_then(|h| {
            crate::heaps::tiles(&h.device, class.heaps(), class.pool(), class.parked_chunk(), true)
        });
        tracing::info!(on = tiles.is_some(), class = class as usize, "reserved buffers: chunks that go are mapped to one spare chunk of their class (0 positions, 1 structures, 2 geometry), not to NULL (LARP_PARK_CHUNKS=0 off)");
        let _ = park.set(tiles?);
    }
    park.get().map(|t| (t.heap().clone(), (t.at() / TILE) as u32))
}

/// The largest chunk of the pieces' buffers (`crate::pieces`); a smaller one goes to its first part.
const PARKED_CHUNK: u64 = 4 << 20;

/// Chunks of streamed geometry mapped and let go since the last line, and the microseconds spent
/// sending every class's.
static SENT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// For the frame lines: [`SENT`], a frame.
pub(crate) fn sent_line(frames: f64) -> Option<String> {
    let [maps, gone, us] = SENT.each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0));
    (maps + gone > 0.0).then(|| {
        format!("streamed geometry's chunks of {} KB a frame: {maps:.2} mapped, {gone:.2} let go; all mappings sent in {:.2} ms", crate::pieces::chunk() >> 10, us / 1e3)
    })
}

/// The device's tiled resources tier, asked once (-1: not yet).
static TIER: AtomicI32 = AtomicI32::new(-1);

/// Per [`Class`]: reserved buffers alive, their bytes, bytes of chunks with memory, chunks
/// mapped; buffers made whole in place of reserved ones and spans refused for want of heap
/// memory, since the start; chunks mapped and unmapped since the last report.
static BUFFERS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static RESERVED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static HELD: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static MAPPED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static WHOLE: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static REFUSED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static MAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static UNMAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

/// The device's tiled resources tier (0 where it is not known).
fn tier(device: &ID3D12Device) -> i32 {
    let known = TIER.load(Ordering::Relaxed);
    if known >= 0 {
        return known;
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    let mut tier = if asked.is_ok() { options.TiledResourcesTier.0 } else { 0 };
    // `LARP_RT_WHOLE`: the buffers are made whole whatever the device has, for a frame
    // capture: a replay builds the structures again in buffers it maps itself, and one of a
    // capture with reserved buffers stopped the card in a structure build (NVIDIA Nsight
    // Graphics 2026.4 under Proton; whether the mappings are why is not shown).
    // `LARP_WINE_NO_SPARSE` (on by default under Wine; `=0` turns it off): no reserved
    // buffers. A session on an RTX 5070 Ti (driver 620.73, Proton + vkd3d) ended with the
    // whole PC down, the kernel saying `intermapRegisterDmaMapping: Failed to insert new
    // mapping node` and `gpu_vaspace.c:1846/4155` asserts: the GPU virtual address space
    // map/unmap paths that vkd3d's sparse binding (UpdateTileMappings -> vkQueueBindSparse)
    // drives at every chunk map/unmap. Whole buffers take no such path.
    let no_sparse = match std::env::var("LARP_WINE_NO_SPARSE") {
        Ok(v) => v != "0",
        Err(_) => crate::host::on_wine(),
    };
    if tier >= D3D12_TILED_RESOURCES_TIER_1.0 && no_sparse {
        tracing::warn!(
            tier,
            "LARP_WINE_NO_SPARSE: no reserved buffers (NVIDIA GPU VA mapping crash under Wine); ray tracing's \
             structure memory, positions' pool and streamed geometry's buffers are made whole (LARP_WINE_NO_SPARSE=0 to undo)"
        );
        tier = 0;
        TIER.store(tier, Ordering::Relaxed);
        return tier;
    }
    if tier >= D3D12_TILED_RESOURCES_TIER_1.0 && std::env::var_os("LARP_RT_WHOLE").is_some() {
        tracing::info!(
            tier,
            "LARP_RT_WHOLE: ray tracing's structure memory and positions' pool are made whole although the host \
             device has tiled resources"
        );
        tier = 0;
        TIER.store(tier, Ordering::Relaxed);
        return tier;
    }
    TIER.store(tier, Ordering::Relaxed);
    if tier < D3D12_TILED_RESOURCES_TIER_1.0 {
        tracing::warn!(
            tier,
            "no tiled resources on the host device: ray tracing's structure memory and positions' pool and the buffers of \
             streamed geometry are made whole"
        );
    } else {
        tracing::info!(
            tier,
            "tiled resources on the host device: ray tracing's structure memory and positions' pool are reserved buffers, \
             mapped where they are used; the buffers of streamed geometry too from tier 2"
        );
    }
    tier
}

/// A buffer of `class` was made whole where a reserved one was asked for (counted).
pub(crate) fn whole(class: Class) {
    WHOLE[class as usize].fetch_add(1, Ordering::Relaxed);
}

impl Sparse {
    /// A reserved buffer of `size` bytes (on `chunk`, whole tiles) starting in `state`, with
    /// unordered access, nothing mapped. `None` below the tiled resources tier its class needs
    /// ([`Class::tier`]) or where it cannot be made (said once): the caller makes the buffer
    /// whole.
    pub(crate) fn new(size: u64, chunk: u64, state: D3D12_RESOURCE_STATES, class: Class) -> Option<Arc<Sparse>> {
        let host = crate::host::host()?;
        if tier(&host.device) < class.tier() || chunk == 0 || !chunk.is_multiple_of(TILE) {
            return None;
        }
        let width = size.max(1).next_multiple_of(chunk);
        if width / chunk > u64::from(u32::MAX) {
            return None;
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: width,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        let r = unsafe { host.device.CreateReservedResource(&desc, state, None, &mut made) };
        let Some(resource) = r.as_ref().ok().and(made) else {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(error = ?r.err(), size, "a reserved buffer could not be made: made whole instead (said once)");
            });
            return None;
        };
        let id = {
            let mut r = registry();
            let id = r.next;
            r.next += 1;
            r.buffers.insert(
                id,
                Entry { resource: resource.clone(), chunk, width, class, chunks: BTreeMap::new(), dead: false },
            );
            id
        };
        BUFFERS[class as usize].fetch_add(1, Ordering::Relaxed);
        RESERVED[class as usize].fetch_add(width, Ordering::Relaxed);
        Some(Arc::new(Sparse { id, resource, width, chunk, class }))
    }

    /// The buffer (its width the size asked for, on its chunk).
    pub(crate) fn resource(&self) -> &ID3D12Resource {
        &self.resource
    }

    /// A span of the `len` bytes at `at` (from its start): every chunk they touch counts a user
    /// more, and one with no memory takes a piece of a heap now. `None` (counted, said once)
    /// where a piece cannot be had: nothing is taken. `None` too for bytes past its end (not
    /// reached: its users' ranges lie in it).
    pub(crate) fn span(self: &Arc<Self>, at: u64, len: u64) -> Option<Span> {
        if at >= self.width {
            return None;
        }
        let end = (at + len.max(1)).min(self.width);
        let (first, last) = ((at / self.chunk) as u32, ((end - 1) / self.chunk) as u32);
        let host = crate::host::host()?;
        let mut r = registry();
        let Registry { buffers, to_map, .. } = &mut *r;
        let entry = buffers.get_mut(&self.id)?;
        for c in first..=last {
            if let Some(k) = entry.chunks.get_mut(&c) {
                k.users += 1;
                k.idle_at = None;
                continue;
            }
            match crate::heaps::tiles(
                &host.device,
                self.class.heaps(),
                self.class.pool(),
                self.chunk,
                self.class != Class::Geometry,
            ) {
                Some(tiles) => {
                    entry.chunks.insert(c, Chunk { users: 1, tiles, mapped: false, idle_at: None });
                    to_map.insert((self.id, c));
                    HELD[self.class as usize].fetch_add(self.chunk, Ordering::Relaxed);
                }
                None => {
                    if c > first {
                        release(&mut r, self.id, first, c - 1);
                    }
                    REFUSED[self.class as usize].fetch_add(1, Ordering::Relaxed);
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!(
                            bytes = self.chunk,
                            "no heap memory for a chunk of a reserved buffer: what would use it is refused (said once, \
                             counted)"
                        );
                    });
                    return None;
                }
            }
        }
        if !r.to_map.is_empty() {
            PENDING.store(true, Ordering::Release);
        }
        Some(Span { sparse: self.clone(), first, last })
    }
}

impl Drop for Sparse {
    /// Its chunks that are not mapped give their pieces back now; those mapped are mapped to
    /// NULL at the next [`send`], and the buffer goes then. (No span of it is left: each holds
    /// it.)
    fn drop(&mut self) {
        let ended = {
            let mut r = registry();
            let Some(entry) = r.buffers.get_mut(&self.id) else { return };
            let before = entry.chunks.len() as u64;
            entry.chunks.retain(|_, k| k.mapped);
            let freed = before - entry.chunks.len() as u64;
            HELD[self.class as usize].fetch_sub(freed * self.chunk, Ordering::Relaxed);
            if entry.chunks.is_empty() {
                RESERVED[self.class as usize].fetch_sub(self.width, Ordering::Relaxed);
                BUFFERS[self.class as usize].fetch_sub(1, Ordering::Relaxed);
                r.buffers.remove(&self.id).map(|e| e.resource)
            } else {
                entry.dead = true;
                r.dead.push(self.id);
                PENDING.store(true, Ordering::Release);
                None
            }
        };
        // (a submission running now may have used it)
        if let Some(resource) = ended {
            crate::host::retire(resource);
        }
    }
}

impl Span {
    /// Its chunks: the buffer's id, the first and the last.
    pub(crate) fn chunks(&self) -> (u64, u32, u32) {
        (self.sparse.id, self.first, self.last)
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        release(&mut registry(), self.sparse.id, self.first, self.last);
    }
}

/// Chunks `first` to `last` of buffer `id` count a user less (under [`SPARSE`]'s lock). One
/// left with none gives its piece back if it is not mapped (nothing on a queue maps it), else
/// stands idle from now.
fn release(r: &mut Registry, id: u64, first: u32, last: u32) {
    let Registry { buffers, to_map, idle, .. } = r;
    let Some(entry) = buffers.get_mut(&id) else { return };
    let now = crate::host::now_us();
    for c in first..=last {
        let Some(k) = entry.chunks.get_mut(&c) else { continue };
        k.users = k.users.saturating_sub(1);
        if k.users > 0 {
            continue;
        }
        if k.mapped {
            k.idle_at = Some(now);
            idle.push_back((now, id, c));
            PENDING.store(true, Ordering::Release);
        } else {
            entry.chunks.remove(&c);
            to_map.remove(&(id, c));
            HELD[entry.class as usize].fetch_sub(entry.chunk, Ordering::Relaxed);
        }
    }
}

/// A mapping to send: tiles of `resource` from `tile`, `tiles` of them, to a heap's tiles from
/// the second of `heap`, or to NULL.
struct Op {
    resource: ID3D12Resource,
    tile: u32,
    tiles: u32,
    heap: Option<(ID3D12Heap, u32)>,
}

/// The buffers' queue operations, ahead of the lists of the submission being prepared
/// (`Host::submit`, under the submission lock): every taken chunk mapped; every chunk idle for
/// [`idle_us`], and every mapped chunk of a buffer that ended, mapped to NULL, its piece going
/// back once this submission has finished (and an ended buffer with it).
pub(crate) fn send(host: &crate::host::Host) {
    if !PENDING.load(Ordering::Acquire) {
        return;
    }
    let idle_for = idle_us();
    let now = crate::host::now_us();
    let (mut maps, mut unmaps) = (Vec::new(), Vec::new());
    // Whether a chunk of the pieces' buffers is among those mapped (module comment).
    let (mut geometry, mut geometry_maps, mut geometry_unmaps) = (false, false, false);
    let mut back: Vec<crate::heaps::Tiles> = Vec::new();
    let mut ended: Vec<ID3D12Resource> = Vec::new();
    {
        let mut r = registry();
        let Registry { buffers, to_map, idle, dead, .. } = &mut *r;
        for (id, c) in std::mem::take(to_map) {
            let Some(e) = buffers.get_mut(&id) else { continue };
            let Some(k) = e.chunks.get_mut(&c) else { continue };
            if k.mapped {
                continue;
            }
            k.mapped = true;
            geometry_maps |= e.class == Class::Geometry;
            let tiles = (e.chunk / TILE) as u32;
            maps.push(Op {
                resource: e.resource.clone(),
                tile: c * tiles,
                tiles,
                heap: Some((k.tiles.heap().clone(), (k.tiles.at() / TILE) as u32)),
            });
            MAPPED[e.class as usize].fetch_add(1, Ordering::Relaxed);
            MAPS[e.class as usize].fetch_add(1, Ordering::Relaxed);
            SENT[0].fetch_add(u64::from(e.class == Class::Geometry), Ordering::Relaxed);
        }
        while let Some(&(at, id, c)) = idle.front() {
            if at + idle_for > now {
                break;
            }
            idle.pop_front();
            let Some(e) = buffers.get_mut(&id).filter(|e| !e.dead) else { continue };
            if !e.chunks.get(&c).is_some_and(|k| k.mapped && k.users == 0 && k.idle_at == Some(at)) {
                continue;
            }
            let Some(k) = e.chunks.remove(&c) else { continue };
            let tiles = (e.chunk / TILE) as u32;
            unmaps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: parked(e.class, e.chunk) });
            back.push(k.tiles);
            let class = e.class as usize;
            // An unmapping of the pieces' chunks too: later copies wait for it.
            geometry_unmaps |= e.class == Class::Geometry;
            MAPPED[class].fetch_sub(1, Ordering::Relaxed);
            UNMAPS[class].fetch_add(1, Ordering::Relaxed);
            SENT[1].fetch_add(u64::from(e.class == Class::Geometry), Ordering::Relaxed);
            HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
        }
        for id in std::mem::take(dead) {
            let Some(e) = buffers.remove(&id) else { continue };
            geometry_unmaps |= e.class == Class::Geometry && !e.chunks.is_empty();
            let (tiles, class) = ((e.chunk / TILE) as u32, e.class as usize);
            for (c, k) in e.chunks {
                unmaps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: parked(e.class, e.chunk) });
                back.push(k.tiles);
                MAPPED[class].fetch_sub(1, Ordering::Relaxed);
                UNMAPS[class].fetch_add(1, Ordering::Relaxed);
                SENT[1].fetch_add(u64::from(e.class == Class::Geometry), Ordering::Relaxed);
                HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
            }
            RESERVED[class].fetch_sub(e.width, Ordering::Relaxed);
            BUFFERS[class].fetch_sub(1, Ordering::Relaxed);
            ended.push(e.resource);
        }
        PENDING.store(!to_map.is_empty() || !idle.is_empty() || !dead.is_empty(), Ordering::Release);
    }
    geometry |= geometry_maps || geometry_unmaps;
    let began = std::time::Instant::now();
    for (what, ops) in [("tile mappings taken out", &unmaps), ("tile mappings put in", &maps)] {
        if !ops.is_empty() {
            crate::slow::event(what, ops.iter().map(|o| u64::from(o.tiles) * TILE).sum());
        }
    }
    if !unmaps.is_empty() {
        host.tiles_send(true, geometry_unmaps, |queue| update(queue, &mut unmaps));
    }
    if !maps.is_empty() {
        host.tiles_send(false, geometry_maps, |queue| update(queue, &mut maps));
    }
    if geometry {
        host.geometry_tiles_sent();
    }
    SENT[2].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    // The buffers before their pieces: no buffer left maps a piece given back.
    if !back.is_empty() || !ended.is_empty() {
        crate::host::retire((ended, back));
    }
    moves::run(host);
}

/// Chunks of the pieces' buffers moved out of a tiles heap held mostly free, into the
/// holes of the others, so that the heap empties and goes back (`crate::heaps`, "Heaps go
/// back"). A chunk's address stays: only its tiles' memory moves. On the graphics queue,
/// in order, behind every copy the copy queue was sent so far (a piece's bytes going up)
/// and every compute flight in the air: a window (a reserved buffer of a heap's size) is
/// mapped to the new pieces, each chunk's bytes are copied there, the chunks are mapped to
/// their new pieces and the window to NULL; the old pieces go back once the submission has
/// finished, as an unmapped chunk's do. Copies sent later wait for the mappings
/// (`Host::copies_behind_tiles`), compute submissions for the sends.
///
/// Only the pieces' buffers' chunks move: nothing but the copy queue writes them. Ray
/// tracing's structure memory may not ("mapping a tile into or out of an acceleration
/// structure invalidates that tile's contents"), and the positions' pool is written by
/// shaders. A heap holding any of theirs, or a chunk not mapped yet, is left. Only while
/// the card's use is past the layer's target, at most once in [`moves::EVERY_US`], one heap
/// at a time. Opt-in: `LARP_TILE_MOVES=1`.
mod moves {
    use super::*;

    /// The least time between two moves, in microseconds.
    pub(super) const EVERY_US: u64 = 1_000_000;
    /// A heap is emptied when at most this share of it is taken (in 1/8), and the other heaps
    /// have room for its chunks in runs they fit in ([`crate::heaps::room_beside`]).
    const MOST_TAKEN_EIGHTHS: u64 = 7;

    static LAST: AtomicU64 = AtomicU64::new(0);
    /// Heaps emptied, chunks moved and their bytes, since the start.
    pub(super) static MOVED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

    struct Window(ID3D12Resource);
    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for Window {}
    static WINDOW: Mutex<Option<Window>> = Mutex::new(None);

    fn on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // Opt-in (`LARP_TILE_MOVES=1`): a city session ended with the device removed ten seconds
        // after the first moves (2026-12-07, cause not found).
        *ON.get_or_init(|| std::env::var("LARP_TILE_MOVES").is_ok_and(|v| v.trim() == "1"))
    }

    /// The window: a reserved buffer of `size` bytes, nothing mapped.
    fn window(device: &ID3D12Device, size: u64) -> Option<ID3D12Resource> {
        let mut w = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Window(r)) = w.as_ref() {
            // SAFETY: a plain query.
            if unsafe { r.GetDesc() }.Width >= size {
                return Some(r.clone());
            }
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe { device.CreateReservedResource(&desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.ok()?;
        let made = made?;
        if let Some(Window(old)) = w.replace(Window(made.clone())) {
            crate::host::retire(old);
        }
        Some(made)
    }

    /// One move: the chunks of the pieces' buffers in the heap least taken, if every taken
    /// piece of it is one and the other heaps have room for them.
    pub(super) fn run(host: &crate::host::Host) {
        if !on() || crate::cardmem::may_grow(0) {
            return;
        }
        let now = crate::host::now_us();
        let last = LAST.load(Ordering::Relaxed);
        if last != 0 && now < last + EVERY_US {
            return;
        }
        LAST.store(now, Ordering::Relaxed);
        let heaps = crate::heaps::heaps_of(crate::heaps::Kind::CardTiles);
        // Per heap: bytes of chunks that may move, bytes of others.
        let mut movable: BTreeMap<usize, u64> = BTreeMap::new();
        let mut fixed: BTreeSet<usize> = BTreeSet::new();
        {
            let r = registry();
            for e in r.buffers.values() {
                for k in e.chunks.values() {
                    let n = k.tiles.number();
                    if e.class == Class::Geometry && k.mapped && !e.dead {
                        *movable.entry(n).or_default() += e.chunk;
                    } else {
                        fixed.insert(n);
                    }
                }
            }
        }
        let Some(&(source, size, _)) = heaps
            .iter()
            .filter(|&&(n, size, free)| {
                let taken = size - free;
                taken > 0
                    && taken * 8 <= size * MOST_TAKEN_EIGHTHS
                    && !fixed.contains(&n)
                    && movable.get(&n) == Some(&taken)
                    && crate::heaps::room_beside(crate::heaps::Kind::CardTiles, crate::pieces::chunk(), n) >= taken
            })
            .min_by_key(|&&(_, size, free)| size - free)
        else {
            return;
        };
        let Some(window) = window(&host.device, size) else { return };
        // The list first: a move with no list swaps nothing.
        let made = (|| -> windows::core::Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> {
            // SAFETY: plain creations.
            unsafe {
                let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                let list: ID3D12GraphicsCommandList =
                    host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                Ok((allocator, list))
            }
        })();
        let Ok((allocator, list)) = made else { return };
        // Under the registry's lock: new pieces taken, the chunks' pieces swapped, the copies
        // recorded.
        let mut window_maps: Vec<Op> = Vec::new();
        let mut maps: Vec<Op> = Vec::new();
        let mut back: Vec<crate::heaps::Tiles> = Vec::new();
        let mut swapped: Vec<(u64, u32)> = Vec::new();
        let mut placed = 0u64;
        let mut r = registry();
        'buffers: for (&id, e) in r.buffers.iter_mut() {
            if e.class != Class::Geometry || e.dead {
                continue;
            }
            let tiles = (e.chunk / TILE) as u32;
            for (&c, k) in e.chunks.iter_mut() {
                if k.tiles.number() != source || !k.mapped {
                    continue;
                }
                if placed + e.chunk > size {
                    break 'buffers;
                }
                let Some(new) = crate::heaps::tiles_beside(crate::heaps::Kind::CardTiles, e.class.pool(), e.chunk, source)
                else {
                    continue;
                };
                let heap = (new.heap().clone(), (new.at() / TILE) as u32);
                window_maps.push(Op { resource: window.clone(), tile: (placed / TILE) as u32, tiles, heap: Some(heap.clone()) });
                maps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: Some(heap) });
                // SAFETY: recording into an open list of ours; both ranges lie in their buffers.
                unsafe { list.CopyBufferRegion(&window, placed, &e.resource, u64::from(c) * e.chunk, e.chunk) };
                placed += e.chunk;
                back.push(std::mem::replace(&mut k.tiles, new));
                swapped.push((id, c));
            }
        }
        // SAFETY: a list of ours.
        if maps.is_empty() || unsafe { list.Close() }.is_err() {
            // Nothing sent: each chunk swapped takes its old piece back (the new ones go back
            // to the heaps as they drop).
            for ((id, c), old) in swapped.into_iter().zip(back) {
                if let Some(k) = r.buffers.get_mut(&id).and_then(|e| e.chunks.get_mut(&c)) {
                    drop(std::mem::replace(&mut k.tiles, old));
                }
            }
            return;
        }
        drop(r);
        let chunks = maps.len() as u64;
        host.behind_copies(crate::queues::GRAPHICS);
        let mut unmap: Vec<Op> =
            vec![Op { resource: window.clone(), tile: 0, tiles: (placed / TILE) as u32, heap: None }];
        host.tiles_send(true, true, |queue| {
            update(queue, &mut window_maps);
            // SAFETY: a closed list of ours on our queue.
            unsafe { crate::paging::execute(&queue, &[Some(list.cast().expect("a command list"))]) };
            update(queue, &mut maps);
            update(queue, &mut unmap);
        });
        host.geometry_tiles_sent();
        crate::host::retire((allocator, list, window, back));
        MOVED[1].fetch_add(chunks, Ordering::Relaxed);
        MOVED[2].fetch_add(placed, Ordering::Relaxed);
        if movable.get(&source) == Some(&placed) {
            MOVED[0].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// `ops` on `queue`: one `UpdateTileMappings` a buffer and heap (to NULL: a buffer).
fn update(queue: &ID3D12CommandQueue, ops: &mut [Op]) {
    let key = |o: &Op| (o.resource.as_raw() as usize, o.heap.as_ref().map_or(0, |h| h.0.as_raw() as usize));
    ops.sort_by_key(key);
    for group in ops.chunk_by(|a, b| key(a) == key(b)) {
        let coords: Vec<D3D12_TILED_RESOURCE_COORDINATE> =
            group.iter().map(|o| D3D12_TILED_RESOURCE_COORDINATE { X: o.tile, Y: 0, Z: 0, Subresource: 0 }).collect();
        let sizes: Vec<D3D12_TILE_REGION_SIZE> =
            group.iter().map(|o| D3D12_TILE_REGION_SIZE { NumTiles: o.tiles, UseBox: false.into(), ..Default::default() }).collect();
        let flags: Vec<D3D12_TILE_RANGE_FLAGS> = group
            .iter()
            .map(|o| if o.heap.is_some() { D3D12_TILE_RANGE_FLAG_NONE } else { D3D12_TILE_RANGE_FLAG_NULL })
            .collect();
        let offsets: Vec<u32> = group.iter().map(|o| o.heap.as_ref().map_or(0, |h| h.1)).collect();
        let counts: Vec<u32> = group.iter().map(|o| o.tiles).collect();
        let n = group.len() as u32;
        // SAFETY: our queue, a live reserved buffer and heap; arrays of `n` each; the regions lie
        // in the buffer and the heap ranges in the heap (pieces of it).
        unsafe {
            queue.UpdateTileMappings(
                &group[0].resource,
                n,
                Some(coords.as_ptr()),
                Some(sizes.as_ptr()),
                group[0].heap.as_ref().map(|h| &h.0),
                n,
                Some(flags.as_ptr()),
                Some(offsets.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            );
        }
    }
}

/// A class's counts for the ray-tracing report.
#[cfg(feature = "diagnostics")]
pub(crate) struct Counts {
    /// The device's tiled resources tier (0: none, or not asked yet).
    pub(crate) tier: i32,
    /// Reserved buffers alive, their bytes, bytes with memory (chunks taken or mapped), chunks
    /// mapped.
    pub(crate) buffers: u64,
    pub(crate) reserved: u64,
    pub(crate) held: u64,
    pub(crate) mapped: u64,
    /// Since the start: buffers made whole in place of reserved ones, spans refused for want
    /// of heap memory.
    pub(crate) whole: u64,
    pub(crate) refused: u64,
    /// Since the last report: chunks mapped, unmapped.
    pub(crate) maps: u64,
    pub(crate) unmaps: u64,
}

/// The reserved buffers line (`crate::hostmem`, any build): per class, the
/// buffers alive, their reserved (virtual) size and what of it is held and
/// mapped. The host keeps tables for a reserved buffer's whole range, so a
/// large virtual size costs card memory no pool counts.
pub(crate) fn reserved_line() -> String {
    let gb = |b: u64| b as f64 / f64::from(1u32 << 30);
    let names = ["positions' pool", "structure memory", "streamed geometry"];
    let parts: Vec<String> = (0..CLASSES)
        .map(|i| {
            format!(
                "{} {} buffers {:.1} GB reserved, {:.2} GB held, {:.2} GB mapped",
                names[i],
                BUFFERS[i].load(Ordering::Relaxed),
                gb(RESERVED[i].load(Ordering::Relaxed)),
                gb(HELD[i].load(Ordering::Relaxed)),
                gb(MAPPED[i].load(Ordering::Relaxed)),
            )
        })
        .collect();
    format!(
        "reserved buffers: {}, {} MB of it under pieces; tiles heaps emptied by moving geometry chunks {}, chunks moved {} ({} MB)",
        parts.join("; "),
        crate::pieces::taken_bytes() >> 20,
        moves::MOVED[0].load(Ordering::Relaxed),
        moves::MOVED[1].load(Ordering::Relaxed),
        moves::MOVED[2].load(Ordering::Relaxed) >> 20
    )
}

/// [`Counts`] of `class` (the report takes those since the last).
#[cfg(feature = "diagnostics")]
pub(crate) fn counts(class: Class) -> Counts {
    let i = class as usize;
    let get = |a: &[AtomicU64; CLASSES]| a[i].load(Ordering::Relaxed);
    Counts {
        tier: TIER.load(Ordering::Relaxed).max(0),
        buffers: get(&BUFFERS),
        reserved: get(&RESERVED),
        held: get(&HELD),
        mapped: get(&MAPPED),
        whole: get(&WHOLE),
        refused: get(&REFUSED),
        maps: MAPS[i].swap(0, Ordering::Relaxed),
        unmaps: UNMAPS[i].swap(0, Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that ask for spare chunks, in turn: two asking at the same first moment, one is told
    /// "not now" ([`parked`]) and its chunk goes to NULL, which is allowed but not what they look at.
    static PARKING: Mutex<()> = Mutex::new(());

    /// Ray tracing's chunks go to a spare one of their class too, and come back: many, over and over, with the
    /// card at work beside it.
    #[test]
    #[ignore = "requires a D3D12 adapter with tiled resources; takes ten seconds"]
    fn ray_tracings_chunks_are_parked_and_come_back() {
        let _turn = PARKING.lock().unwrap_or_else(|e| e.into_inner());
        let host = crate::host::host().expect("a device");
        let places: Vec<_> = [Class::Positions, Class::Structures, Class::Geometry]
            .map(|c| parked(c, c.parked_chunk()).expect("a spare chunk"))
            .into_iter()
            .map(|(heap, at)| (heap.as_raw() as usize, at))
            .collect();
        assert!(places[0] != places[1] && places[1] != places[2] && places[0] != places[2]);
        assert!(parked(Class::Structures, 1 << 20).is_none(), "no larger one");
        for (class, state) in [
            (Class::Structures, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE),
            (Class::Positions, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
        ] {
            let chunk = class.parked_chunk();
            let Some(buffer) = Sparse::new(64 * chunk, chunk, state, class) else { return };
            for _ in 0..2 {
                let spans: Vec<_> = (0..64).map(|n| buffer.span(n * chunk, chunk).expect("memory")).collect();
                send(host);
                drop(spans);
                std::thread::sleep(std::time::Duration::from_micros(IDLE_US + 200_000));
                send(host);
                assert!(registry().buffers[&buffer.id].chunks.is_empty(), "the idle chunks gave their memory back");
                // SAFETY: a plain query.
                unsafe { host.device.GetDeviceRemovedReason() }.expect("the card is there");
            }
        }
    }

    /// A chunk of streamed geometry that goes is parked on the spare one: what the others hold stands
    /// whatever is written at its address then, and mapped anew it holds what is written to it.
    #[test]
    #[ignore = "requires a D3D12 adapter with tiled resources; takes three seconds"]
    fn a_parked_chunk_disturbs_nobody_and_comes_back() {
        let _turn = PARKING.lock().unwrap_or_else(|e| e.into_inner());
        // (A small card's chunk too: `crate::pieces::chunk`.)
        for step in [PARKED_CHUNK, PARKED_CHUNK / 2] {
            a_parked_chunk_of(step);
        }
    }

    fn a_parked_chunk_of(step: u64) {
        let host = crate::host::host().expect("a device");
        let Some(buffer) = Sparse::new(3 * step, step, D3D12_RESOURCE_STATE_COMMON, Class::Geometry) else {
            return;
        };
        assert!(parked(Class::Geometry, step).is_some());
        const LEN: u64 = 64 << 10;
        let (from, up) = host.shared_buffer(crate::hostmem::Pool::Upload, 4 * LEN).unwrap();
        let (to, back) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4 * LEN).unwrap();
        // SAFETY: mapped memory of that length.
        unsafe {
            for i in 0..4usize {
                std::ptr::write_bytes(up.cast::<u8>().add(i * LEN as usize), i as u8 + 1, LEN as usize);
            }
        }
        // SAFETY: plain D3D12 calls on live objects, waited for before they go.
        let run = |record: &dyn Fn(&ID3D12GraphicsCommandList)| unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, kind, &allocator, None).unwrap();
            record(&list);
            list.Close().unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            host.queue(crate::queues::GRAPHICS).ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            host.queue(crate::queues::GRAPHICS).Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, windows::Win32::Foundation::HANDLE::default()).unwrap();
            host.device.GetDeviceRemovedReason().unwrap();
        };
        // SAFETY: live buffers, ranges in them.
        let write = |chunk: u64, value: u64| {
            run(&|l| unsafe { l.CopyBufferRegion(buffer.resource(), chunk * step, &from, (value - 1) * LEN, LEN) })
        };
        let read = |chunk: u64| {
            run(&|l| unsafe { l.CopyBufferRegion(&to, 0, buffer.resource(), chunk * step, LEN) });
            // SAFETY: mapped memory the card is done with.
            let bytes = unsafe { std::slice::from_raw_parts(back.cast::<u8>(), LEN as usize) };
            assert!(bytes.iter().all(|&b| b == bytes[0]), "chunk {chunk}");
            u64::from(bytes[0])
        };
        let goes = buffer.span(0, LEN).expect("memory");
        let stays = buffer.span(step, LEN).expect("memory");
        send(host);
        write(0, 1);
        write(1, 2);
        assert_eq!((read(0), read(1)), (1, 2));
        drop(goes);
        std::thread::sleep(std::time::Duration::from_micros(IDLE_US + 200_000));
        send(host);
        assert!(!registry().buffers[&buffer.id].chunks.contains_key(&0), "the idle chunk gave its memory back");
        // A late copy to the address that has no memory of its own any more.
        write(0, 3);
        assert_eq!(read(1), 2, "the chunk beside it stands");
        let again = buffer.span(0, LEN).expect("memory");
        send(host);
        write(0, 4);
        assert_eq!((read(0), read(1)), (4, 2), "mapped anew it is its own");
        drop((again, stays));
    }
}
