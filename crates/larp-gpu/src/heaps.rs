//! Host buffers cut from heaps of ours, for the buffers a frame makes and
//! lets go.
//!
//! A committed buffer is an allocation of the graphics kernel's on
//! Microsoft's runtime (`crate::made`): made and freed every frame by the
//! hundred, they keep the card at paging work. A placed buffer is a piece of
//! a heap that stays: making one maps nothing, and letting it go gives its
//! piece back for the next. vkd3d-proton cuts its buffers so by itself.
//!
//! A piece is whole multiples of 64 KiB, the alignment D3D12 places a
//! buffer on; it is given back when the host destroys the buffer, by a
//! private-data object of the buffer's that the host releases then (as
//! `crate::host`'s `Gone`). The layer lets a buffer go only once the
//! submissions that name it have finished (`crate::host::retire`, a list's
//! reset), so a piece is never taken again while the card may use it.
//!
//! What a piece holds when it is taken again is what the buffer before it
//! held: a committed buffer starts zeroed, a placed one does not. So only
//! buffers whose taker writes every byte it reads later are cut here: upload
//! memory the CPU fills, read-back buffers a copy fills, ray tracing's
//! structures, scratch, decoded inputs, instance arrays and compacted sizes
//! (zeroed by their maker), and a list's indirect arguments. Host copies of
//! title memory, which are read where nothing was written, stay committed
//! (the fed graphics heap's is placed over a heap of its own, new and
//! zeroed: `Host::uav_buffer_in_heap`).
//!
//! A piece may also be taken with no buffer in it ([`Tiles`]): the memory
//! that tiles of a reserved buffer are mapped to, ray tracing's structure
//! memory and positions' pool (`crate::sparse`), whose takers write every
//! byte before it is read too.
//!
//! **Heaps go back.** A piece is taken from the fullest heap that has room
//! for it, so that pieces gather in few heaps and the others empty. A heap
//! with every piece free is released, but for one spare of each kind kept
//! empty for the next buffers: made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap. A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap is made with no lock held; the heap is
//! installed under the lock afterwards, its number looked for again there
//! ([`take`]). A heap is released after the lock is let go ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// A heap's size, and the largest buffer cut from one (larger ones are
/// committed, as before). 64 MB, not 128: a heap goes back only when every
/// piece in it is free, and on an 8 GB card 0.5 GB of the card heaps' space
/// was held free in heaps with a piece or two still taken. (32 MB was tried:
/// little less held free, and twice the heap ends a read past a buffer may
/// run off, 2026-12-07.)
const HEAP: u64 = 64 << 20;
const MOST: u64 = 32 << 20;
/// What a buffer is placed on (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
const STEP: u64 = 64 << 10;

/// Where a buffer's memory is and how it is reached.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// The card's memory; shaders may write it.
    Card = 0,
    /// Upload memory, mapped for writing.
    Upload = 1,
    /// Read-back memory.
    ReadBack = 2,
    /// System memory the CPU maps (write-back) and shaders read and write
    /// (`Host::shared_buffer`'s).
    Shared = 3,
    /// The card's memory, for buffers let go within a few frames (ray
    /// tracing's scratch, decoded inputs and instance arrays): apart from
    /// [`Kind::Card`]'s long-lived pieces, so that their holes do not keep
    /// a heap of structures from emptying, nor a structure a heap of theirs.
    /// On an 8 GB card the one pool held 0.3 to 1.2 GB free in heaps a
    /// piece or two kept (2026-12-07).
    CardBrief = 4,
    /// The card's memory, for the tiles of reserved buffers
    /// (`crate::sparse`): pieces all of one chunk's size, which fit each
    /// other's holes.
    CardTiles = 5,
    /// The card's memory, for host copies of title memory the GPU owns
    /// (`crate::shadow`), which must start zeroed: a piece is cut only from
    /// the part of a heap no piece has had yet (a new heap is made zeroed),
    /// a piece given back is never cut again, and a heap goes once every
    /// piece of it is back. Heaps of [`FRESH_HEAP`]. Committed, each such
    /// copy of 64 KiB took an allocation of 256 KiB on an AMD card's driver,
    /// mapped whole: 1.2 GB for 4,800 copies, against 0.3 GB counted (an RMV
    /// trace, 2026-12-07).
    CardFresh = 6,
    /// As [`Kind::CardFresh`], for the title's small textures that are no
    /// targets (`crate::resource`): committed, each took 256 KiB at the least
    /// on that driver (110 MB more than asked for 800 of them).
    CardFreshTextures = 7,
    /// Small GPU-owned title-memory copies on AMD cards under 10 GiB:
    /// 64 KiB copies side by side in a heap of [`PACKED_COPY_HEAP`], with a
    /// guard after them for the title's rounded-up reads.
    CardPackedCopies = 8,
    /// The card's memory, for the layer's own scratch that comes and goes
    /// or grows (`crate::detile_gpu`'s arenas, a list's indirect-argument
    /// scratch): apart from [`Kind::Card`]'s long-lived pieces, whose heaps
    /// their churn left holed (a run: 154 MB free of 384).
    CardScratch = 9,
    /// As [`Kind::CardTiles`], for ray tracing's tiles that never move
    /// (structures, positions' pool): apart from geometry's tiles, so a heap
    /// of geometry can empty and go back (a run: 9 of 21 tile heaps held a
    /// pinned piece among geometry, never to empty).
    CardTilesPinned = 10,
    /// As [`Kind::CardPackedCopies`], for copies of [`SMALL_COPY_MOST`] and less where the driver
    /// places buffers on less than 64 KiB ([`tight`]): each on [`SMALL_STEP`]. In a drive 6,301
    /// copies of 18.6 MB lay in 393 MB, 64 KiB each (2026-12-23).
    CardSmallCopies = 11,
}

/// What a piece of [`Kind::CardSmallCopies`] is rounded up to, and the largest.
pub(crate) const SMALL_STEP: u64 = 4 << 10;
pub(crate) const SMALL_COPY_MOST: u64 = 48 << 10;
/// `D3D12_RESOURCE_FLAG_USE_TIGHT_ALIGNMENT`: the buffer's place need not be on 64 KiB.
pub(crate) const TIGHT: D3D12_RESOURCE_FLAGS = D3D12_RESOURCE_FLAGS(0x400);

/// Whether the driver places buffers on less than 64 KiB (`LARP_TIGHT_COPIES=0`: not asked).
pub(crate) fn tight(device: &ID3D12Device) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var("LARP_TIGHT_COPIES").as_deref().map(str::trim) == Ok("0") {
            return false;
        }
        const D3D12_FEATURE_D3D12_TIGHT_ALIGNMENT: D3D12_FEATURE = D3D12_FEATURE(54);
        let mut tier = 0u32;
        // SAFETY: the answer is one 32-bit tier.
        let asked = unsafe {
            device.CheckFeatureSupport(D3D12_FEATURE_D3D12_TIGHT_ALIGNMENT, std::ptr::from_mut(&mut tier).cast(), 4)
        };
        let on = asked.is_ok() && tier >= 1;
        tracing::info!(on, "card heaps: small copies packed on 4 KiB (LARP_TIGHT_COPIES=0 off)");
        on
    })
}

/// What a piece of `kind` is placed on.
fn step(kind: Kind) -> u64 {
    if kind == Kind::CardSmallCopies { SMALL_STEP } else { STEP }
}

/// The kinds, by number.
const KINDS: usize = 12;

/// The heap size of [`Kind::CardFresh`], and the largest piece cut from one:
/// small, as a piece given back stays out of use until its whole heap is
/// back. 4 MB: heaps of 1 MB held hardly less given back (17 MB) and had
/// four times the ends (below).
const FRESH_HEAP: u64 = 4 << 20;
const FRESH_MOST: u64 = 1 << 20;
/// Of 256 KiB until 2026-12-22: with the guard behind each ([`FRESH_GUARD`])
/// half the memory was guards, 210 MB of 420 for 841 heaps. A piece given
/// back is zeroed and cut again, so a larger heap is not left dead.
const PACKED_COPY_HEAP: u64 = 4 << 20;
const PACKED_COPY_HEAP_BEFORE: u64 = 256 << 10;
const PACKED_COPY_MOST: u64 = 64 << 10;

/// Bytes past the pieces of a fresh heap that no piece is cut from. The
/// title's shaders read past a buffer's end (rounded up, as on the console,
/// where its memory runs on): committed, a copy of 64 KiB lay in 256 KiB of
/// the driver's, and such a read stayed in it; past a heap's end it is a page
/// fault (two drives with heaps of 1 MB and no guard, 2026-12-07: a fault at
/// an address no allocation had).
const FRESH_GUARD: u64 = 256 << 10;

/// What a heap of `kind` is made with past its pieces ([`FRESH_GUARD`]):
/// nothing for textures, which no read runs off the end of.
fn guard(kind: Kind) -> u64 {
    if kind.fresh() && (kind != Kind::CardFreshTextures || !small_heaps()) { FRESH_GUARD } else { 0 }
}

/// The heap size of [`Kind::CardTilesPinned`], and its largest piece. Its pieces never move
/// and are small (a structure's 64 KiB chunks, the positions' pool's 1 MB), so a heap goes back
/// only when all of them are unmapped: of 8 heaps of 64 MB a run held 164-197 MB free
/// (2026-12-18, an 8 GB card past its budget). Smaller heaps empty sooner.
///
/// 4 MB since 2026-12-22: at 16 MB a run still held 143 MB free of 384 in 24 heaps (median).
const PINNED_HEAP: u64 = 4 << 20;
const PINNED_HEAP_BEFORE: u64 = 16 << 20;
/// For pieces that fit in it (a structure's chunks, the positions' pool's): of 344 MB in heaps of
/// 4 MB a run still held 60 to 70 free (2026-12-23).
const PINNED_HEAP_SMALL: u64 = 2 << 20;
const PINNED_MOST: u64 = 4 << 20;

/// The heap size of [`Kind::CardFreshTextures`]: a piece given back stays out of use until its
/// whole heap is back, and of 96 MB in heaps of 4 MB a run held 58 MB so (median, 2026-12-19).
const TEXTURE_HEAP: u64 = 2 << 20;

/// Heaps sized for less waste (`LARP_SMALL_HEAPS=0` off): smaller ones for pinned tiles, small
/// textures and those of [`heap_size`], larger ones for packed copies. Asked once.
fn small_heaps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_SMALL_HEAPS").as_deref().map(str::trim) != Ok("0");
        tracing::info!(on, "card heaps: small heaps for small pieces (LARP_SMALL_HEAPS=0 off)");
        on
    })
}

/// The size of a new heap of `kind` made for a piece of `len` bytes. Ray tracing's structures
/// and the layer's scratch come in sizes from 64 KiB to [`MOST`]: in heaps of 64 MB a run held
/// 204 MB free of 384 and 80 of 128 (medians, 2026-12-19, an 8 GB card past its budget), kept by
/// a piece or two each. A heap is now a few of its first piece's size, and only as large as
/// [`HEAP`] for the largest. No title shader reads these, so more heap ends are no hazard
/// ([`FRESH_GUARD`]).
///
/// Of [`Kind::Card`] what is over 2 MB (ray tracing's slabs, structures with one of their own) has
/// a heap of its size: 116 to 135 MB of 300 to 340 stood free beside such pieces in heaps a few
/// times their size (medians, 2026-12-22). [`Kind::CardBrief`]'s one spare heap of 64 MB held 1 or
/// 2 MB; geometry's tiles, all of 4 MB, kept 80 to 170 MB free in heaps of 64
/// (`LARP_TILE_HEAPS=0`: those as before).
fn heap_size(kind: Kind, len: u64, small: bool) -> u64 {
    if small && kind == Kind::Card && len > 2 << 20 {
        len.next_multiple_of(STEP)
    } else if small && kind == Kind::CardBrief {
        match len {
            0..=0x80_0000 => 16 << 20,
            0x80_0001..=0x100_0000 => 32 << 20,
            _ => HEAP,
        }
    } else if small && kind == Kind::CardTiles && len <= TILE_HEAP && tile_heaps() {
        if len <= TILE_HEAP_SMALL { TILE_HEAP_SMALL } else { TILE_HEAP }
    } else if small && kind == Kind::CardTilesPinned && len <= PINNED_HEAP_SMALL && tile_heaps() {
        PINNED_HEAP_SMALL
    } else if small && matches!(kind, Kind::Card | Kind::CardScratch) {
        match len {
            0..=0x20_0000 => 8 << 20,
            0x20_0001..=0x40_0000 => 16 << 20,
            0x40_0001..=0x100_0000 => 32 << 20,
            _ => HEAP,
        }
    } else {
        sizes(kind).0
    }
}

/// The heap size of [`Kind::CardTiles`]: one of geometry's chunks. Of four, a run held 116 MB of
/// 1,328 free beside chunks still taken (2026-12-23); of one, a heap is taken whole or free, and
/// what stands free is the spares ([`spares`]).
const TILE_HEAP: u64 = 4 << 20;
/// The same for a small card's chunks (`crate::pieces::chunk`).
const TILE_HEAP_SMALL: u64 = 2 << 20;

fn tile_heaps() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_TILE_HEAPS").as_deref().map(str::trim) != Ok("0"));
    *ON
}

/// The bytes of empty heaps `kind` keeps for its next pieces; none: one heap, whatever its size.
/// Several where the heaps are small, or a drive's comings and goings would make and release one
/// at every step.
fn spares(kind: Kind) -> Option<u64> {
    (small_heaps() && matches!(kind, Kind::Card | Kind::CardTiles | Kind::CardBrief)).then_some(16 << 20)
}

/// A heap's size for `kind` (of the kinds [`heap_size`] sizes by the piece, the largest), and
/// the largest piece cut from one.
fn sizes(kind: Kind) -> (u64, u64) {
    if kind == Kind::CardTilesPinned {
        (if small_heaps() { PINNED_HEAP } else { PINNED_HEAP_BEFORE }, PINNED_MOST)
    } else if kind == Kind::CardFreshTextures && small_heaps() {
        (TEXTURE_HEAP, FRESH_MOST)
    } else if kind == Kind::CardPackedCopies {
        (if small_heaps() { PACKED_COPY_HEAP } else { PACKED_COPY_HEAP_BEFORE }, PACKED_COPY_MOST)
    } else if kind == Kind::CardSmallCopies {
        (FRESH_HEAP, SMALL_COPY_MOST)
    } else if kind.fresh() {
        (FRESH_HEAP, FRESH_MOST)
    } else {
        (HEAP, MOST)
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn a_heap_filled_every_frame_is_not_let_go() {
        // Emptied a frame ago, and just now by a clock read before it: it stays.
        assert!(!unused(1_000_000, 1_030_000) && !unused(1_000_000, 999_000));
        assert!(!unused(1_000_000, 2_999_999) && unused(1_000_000, 3_000_000));
    }

    #[test]
    fn packed_copy_heaps_fit_64_kib_copies_and_keep_the_read_guard() {
        assert_eq!(sizes(Kind::CardPackedCopies), (4 << 20, 64 << 10));
        assert_eq!(sizes(Kind::CardTilesPinned), (4 << 20, 4 << 20));
        assert_eq!(sizes(Kind::CardFreshTextures), (2 << 20, 1 << 20));
        assert_eq!(guard(Kind::CardFreshTextures), 0);
        assert_eq!(sizes(Kind::CardTiles), (HEAP, MOST));
        assert_eq!(guard(Kind::CardPackedCopies), 256 << 10);
        assert!(Kind::of(8).on_card());
        assert!(Kind::of(8).fresh());
    }

    #[test]
    fn a_new_heap_holds_its_piece_and_is_small_for_a_small_one() {
        for kind in (0..KINDS).map(Kind::of) {
            for small in [false, true] {
                let most = sizes(kind).1;
                for len in [STEP, 1 << 20, 2 << 20, (2 << 20) + STEP, 4 << 20, 16 << 20, (16 << 20) + STEP, MOST] {
                    let size = heap_size(kind, len, small);
                    assert!(len > most || size >= len, "kind {} piece {len}", kind as usize);
                    assert!(size <= sizes(kind).0);
                }
            }
        }
        assert_eq!(heap_size(Kind::Card, STEP, true), 8 << 20);
        assert_eq!(heap_size(Kind::Card, 4 << 20, true), 4 << 20);
        assert_eq!(heap_size(Kind::Card, (17 << 20) + STEP, true), (17 << 20) + STEP);
        assert_eq!(heap_size(Kind::CardBrief, STEP, true), 16 << 20);
        assert_eq!(heap_size(Kind::CardTiles, 4 << 20, true), 4 << 20);
        assert_eq!(heap_size(Kind::CardTiles, 2 << 20, true), 2 << 20);
        assert_eq!(heap_size(Kind::CardTilesPinned, 1 << 20, true), 2 << 20);
        assert_eq!(heap_size(Kind::CardTilesPinned, 4 << 20, true), 4 << 20);
        assert_eq!(heap_size(Kind::CardScratch, MOST, true), HEAP);
        assert_eq!(heap_size(Kind::Card, STEP, false), HEAP);
        assert_eq!(heap_size(Kind::Upload, STEP, true), HEAP);
    }
}

impl Kind {
    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if self.on_card() {
            crate::hostmem::Place::Card
        } else {
            crate::hostmem::Place::Pc
        }
    }

    /// Whether its heaps are in the card's memory.
    fn on_card(self) -> bool {
        matches!(
            self,
            Kind::Card
                | Kind::CardBrief
                | Kind::CardTiles
                | Kind::CardFresh
                | Kind::CardFreshTextures
                | Kind::CardPackedCopies
                | Kind::CardScratch
                | Kind::CardTilesPinned
                | Kind::CardSmallCopies
        )
    }

    /// Whether a piece of it is cut only once (see [`Kind::CardFresh`]).
    fn fresh(self) -> bool {
        matches!(
            self,
            Kind::CardFresh | Kind::CardFreshTextures | Kind::CardPackedCopies | Kind::CardSmallCopies
        )
    }

    /// The kind numbered `n` (`n` < [`KINDS`]).
    fn of(n: usize) -> Kind {
        [
            Kind::Card,
            Kind::Upload,
            Kind::ReadBack,
            Kind::Shared,
            Kind::CardBrief,
            Kind::CardTiles,
            Kind::CardFresh,
            Kind::CardFreshTextures,
            Kind::CardPackedCopies,
            Kind::CardScratch,
            Kind::CardTilesPinned,
            Kind::CardSmallCopies,
        ][n]
    }
}

struct Heap {
    heap: ID3D12Heap,
    /// Free pieces: offset to length, none touching another. For
    /// [`Kind::CardFresh`] only the part no piece has had.
    free: BTreeMap<u64, u64>,
    /// The bytes no piece holds (of [`Kind::CardFresh`], with the pieces
    /// given back).
    free_bytes: u64,
    /// The heap's size.
    size: u64,
    /// Bytes of its pieces that may never move (`crate::sparse`: ray tracing's tiles): such a
    /// heap is filled first ([`take`]), so that the others are left with pieces that move.
    pinned: u64,
    /// When its last piece came back, in microseconds ([`crate::host::now_us`]; while it is empty).
    emptied: u64,
}

impl Heap {
    fn empty(&self) -> bool {
        self.free_bytes == self.size
    }
}

/// How long a heap stands empty before it goes back for the card's use alone ([`trim_spares`]). One that
/// is filled and emptied every frame, a scratch heap, went back each time it was empty and was made again
/// a frame later as long as the use was past the target: some 19 MB a frame, 550 MB a second by the
/// system's count, from the second the target was passed to the end of a drive, and a heap made held a
/// recording thread for up to 6.4 ms (2026-12-26).
const EMPTY_US: u64 = 2_000_000;

/// Whether an empty heap, its last piece back at `emptied`, has stood so for [`EMPTY_US`] at `now`.
fn unused(emptied: u64, now: u64) -> bool {
    now.saturating_sub(emptied) >= EMPTY_US
}

#[derive(Default)]
struct Pool {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap>>,
    /// Said once: no more heaps of this kind can be made.
    refused: bool,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

static POOLS: Mutex<[Pool; KINDS]> = Mutex::new(
    [const {
        Pool {
            heaps: Vec::new(),
            refused: false,
        }
    }; KINDS],
);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released.
static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn pools() -> std::sync::MutexGuard<'static, [Pool; KINDS]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A piece of `len` bytes of a heap of `kind`: the heap, its number and the
/// offset. Taken from the fullest heap with a free piece that long (module
/// comment, "Heaps go back"), first fit within it; a heap is made when none
/// has room.
///
/// `POOLS` protects the table only: the heap is made with no lock held, so
/// that a creation (a driver call of 128 MiB) never holds up the buffers the
/// host gives back ([`put_back`]) or another take that finds room. The made
/// heap is then installed under the lock, in a free number looked for again
/// (one may have been released meanwhile), with its first piece cut from it.
/// A heap is in `POOLS` only once installed, so nothing cuts from it or
/// releases it before. Two takes short of room at once make a heap each; one
/// that empties goes by the rule for empty heaps, as any other.
#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    take_pinned(device, kind, len, false)
}

/// [`take`], the piece counted `pinned` (never moved) in its heap if so. A heap holding pinned
/// pieces is taken from first, whichever the piece: it cannot empty, so its holes are the ones
/// to fill.
#[track_caller]
fn take_pinned(
    device: &ID3D12Device,
    kind: Kind,
    len: u64,
    pinned: bool,
) -> Option<(ID3D12Heap, usize, u64)> {
    if matches!(kind, Kind::CardFresh | Kind::CardPackedCopies | Kind::CardSmallCopies) {
        zero::run(device);
    }
    let size = heap_size(kind, len, small_heaps());
    {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let fullest = pool
            .heaps
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let h = h.as_ref()?;
                // A pinned piece only where pieces are pinned already (or in a new heap): one in
                // a heap of pieces that move would keep that heap from ever emptying.
                if pinned && h.pinned == 0 && h.free_bytes < h.size {
                    return None;
                }
                let (&at, &n) = h.free.iter().find(|&(_, &n)| n >= len)?;
                // (A larger heap than the piece would get made for it is taken from last: a
                // small piece in it would keep it from emptying.)
                Some(((h.pinned == 0, h.size > size, h.free_bytes), i, at, n))
            })
            .min_by_key(|&(key, ..)| key);
        if let Some((_, i, at, n)) = fullest
            && let Some(h) = pool.heaps[i].as_mut()
        {
            h.free.remove(&at);
            if n > len {
                h.free.insert(at + len, n - len);
            }
            h.free_bytes -= len;
            if pinned {
                h.pinned += len;
            }
            return Some((h.heap.clone(), i, at));
        }
        if pool.refused {
            return None;
        }
    }
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size + guard(kind),
        Properties: match kind {
            // (The copies of title memory: the CPU writes buffer objects' where they are.)
            Kind::CardFresh | Kind::CardSmallCopies if crate::heapdirect::copies() => crate::host::Host::NAMED_HEAP,
            Kind::Card
            | Kind::CardBrief
            | Kind::CardTiles
            | Kind::CardFresh
            | Kind::CardFreshTextures
            | Kind::CardPackedCopies
            | Kind::CardScratch
            | Kind::CardTilesPinned
            | Kind::CardSmallCopies => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Kind::Upload => crate::host::Host::upload_heap(),
            Kind::ReadBack => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_READBACK,
                ..Default::default()
            },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: if kind == Kind::CardFreshTextures {
            D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES
        } else {
            D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS
        },
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    let made = crate::slow::part("a heap made", || unsafe { device.CreateHeap(&desc, &mut heap) });
    let Some(heap) = made.ok().and(heap) else {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        if !pool.refused {
            pool.refused = true;
            tracing::warn!(
                kind = kind as usize,
                "no heap for placed buffers: buffers of this kind are committed from now on"
            );
        }
        return None;
    };
    crate::made::at("heap of placed buffers", size);
    crate::slow::event("heaps made", size);
    crate::hostmem::heap_of_pieces(kind.place(), size + guard(kind));
    crate::host::name(&heap, || "a heap of placed buffers".into());
    // Its pieces are ray tracing's, the geometry's and binding's: kept on
    // the card past the budget (`crate::hostmem::kept_on_card`).
    if kind.on_card() {
        crate::hostmem::prioritize(crate::hostmem::Pool::RayTracing, &heap);
    }
    let mut free = BTreeMap::new();
    if size > len {
        free.insert(len, size - len);
    }
    let made = Heap {
        heap: heap.clone(),
        free,
        free_bytes: size - len,
        size,
        pinned: if pinned { len } else { 0 },
        emptied: 0,
    };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
    Some((heap, number, 0))
}

/// Gives a placed buffer's piece back ([`put_back`]), counted.
fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

/// A piece free again: joined with the free pieces beside it. A heap it
/// leaves empty is released unless it is its kind's spare (module comment,
/// "Heaps go back").
fn put_back(kind: usize, heap: usize, at: u64, len: u64) {
    put_back_pinned(kind, heap, at, len, false);
}

/// [`put_back`] of a piece counted pinned in its heap if `pinned`.
fn put_back_pinned(kind: usize, heap: usize, mut at: u64, mut len: u64, pinned: bool) {
    // (Past the layer's target on the card a spare goes back too, once nothing took it for a while:
    // [`trim_spares`].)
    let fresh = Kind::of(kind).fresh();
    // A fresh copy's piece to be zeroed on the card and cut again ([`zero`]).
    let mut dirty = None;
    let released = {
        let mut pools = pools();
        let pool = &mut pools[kind];
        let Some(Some(h)) = pool.heaps.get_mut(heap) else {
            return;
        };
        h.free_bytes += len;
        if pinned {
            h.pinned = h.pinned.saturating_sub(len);
        }
        // A fresh heap's piece is not cut again (it is not zeroed now): the
        // heap goes once all of it is back.
        if fresh {
            if h.empty() {
                pool.heaps[heap].take()
            } else {
                if matches!(Kind::of(kind), Kind::CardFresh | Kind::CardPackedCopies | Kind::CardSmallCopies) {
                    dirty = Some(h.heap.clone());
                }
                None
            }
        } else {
            (at, len) = insert_free(h, at, len);
            let other_empty = || {
                let mut others = pool
                    .heaps
                    .iter()
                    .enumerate()
                    .filter_map(|(i, h)| h.as_ref().filter(|h| i != heap && h.empty()).map(|h| h.size));
                match spares(Kind::of(kind)) {
                    Some(bytes) => others.sum::<u64>() >= bytes,
                    None => others.next().is_some(),
                }
            };
            if pool.heaps[heap].as_ref().is_some_and(Heap::empty) {
                if other_empty() {
                    pool.heaps[heap].take()
                } else {
                    if let Some(h) = pool.heaps[heap].as_mut() {
                        h.emptied = crate::host::now_us();
                    }
                    None
                }
            } else {
                None
            }
        }
    };
    // Dropped outside the lock: the host's release of the heap.
    if let Some(h) = released {
        released_heap(kind, h);
    }
    if let Some(h) = dirty {
        zero::dirty(kind, heap, h, at, len);
    }
}

/// `at..at + len` free in `h` again: joined with the free pieces beside it;
/// the joined piece.
fn insert_free(h: &mut Heap, mut at: u64, mut len: u64) -> (u64, u64) {
    if let Some((&before, &n)) = h.free.range(..at).next_back()
        && before + n == at
    {
        h.free.remove(&before);
        at = before;
        len += n;
    }
    if let Some(&n) = h.free.get(&(at + len)) {
        h.free.remove(&(at + len));
        len += n;
    }
    h.free.insert(at, len);
    (at, len)
}

/// Pieces of [`Kind::CardFresh`] given back, zeroed on the card and cut
/// again. Never cut again, they kept 328 MB of 756 MB of fresh heaps dead in
/// a drive through the city (2026-12-07): a heap goes back only once every
/// piece of it is back. A piece given back waits here; at the next take of
/// the kind a list of ours copies zeros over each waiting piece (through a
/// buffer placed over it, from a committed buffer, which starts zeroed) on
/// the graphics queue, and signals a fence of ours; once the fence has
/// passed, the piece is free in its heap again ([`insert_free`]), if the
/// heap is still the one it was given back to (an emptied heap is released
/// at once, and its number may be another heap's since). A buffer placed
/// there later inherits the zeros: D3D12 keeps a buffer's bytes across the
/// buffers placed over the same memory.
mod zero {
    use super::*;

    /// A piece waiting or being zeroed: its kind, heap number and heap,
    /// offset and length.
    struct Waiting {
        kind: usize,
        number: usize,
        heap: ID3D12Heap,
        at: u64,
        len: u64,
    }

    /// A list sent: the value its fence signal sets, what it holds alive,
    /// the pieces it zeroes.
    struct Sent {
        value: u64,
        _allocator: ID3D12CommandAllocator,
        _list: ID3D12GraphicsCommandList,
        _targets: Vec<ID3D12Resource>,
        pieces: Vec<Waiting>,
    }

    struct State {
        waiting: Vec<Waiting>,
        sent: Vec<Sent>,
        fence: Option<ID3D12Fence>,
        zeros: Option<ID3D12Resource>,
        value: u64,
        /// Said once: no list or buffer could be made; pieces are dropped
        /// as before (dead until their heap empties).
        broken: bool,
    }

    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for State {}

    static STATE: Mutex<State> = Mutex::new(State {
        waiting: Vec::new(),
        sent: Vec::new(),
        fence: None,
        zeros: None,
        value: 0,
        broken: false,
    });

    /// Pieces zeroed and cut again, and their bytes.
    pub(super) static ZEROED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

    fn state() -> std::sync::MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A piece of `kind`'s heap `number` (`heap`) given back (called with
    /// no lock of ours held).
    pub(super) fn dirty(kind: usize, number: usize, heap: ID3D12Heap, at: u64, len: u64) {
        let mut s = state();
        if s.broken {
            return;
        }
        s.waiting.push(Waiting {
            kind,
            number,
            heap,
            at,
            len,
        });
    }

    /// Pieces whose zeroing has run are free again; the waiting ones are
    /// sent to be zeroed. Called before a take of [`Kind::CardFresh`], with
    /// no lock of ours held.
    pub(super) fn run(device: &ID3D12Device) {
        let mut s = state();
        if s.broken {
            return;
        }
        if let Some(fence) = &s.fence {
            // SAFETY: a plain query.
            let done = unsafe { fence.GetCompletedValue() };
            if done == u64::MAX {
                // The device was removed: nothing more is sent.
                s.broken = true;
                s.waiting.clear();
                return;
            }
            let (ready, rest): (Vec<Sent>, Vec<Sent>) = std::mem::take(&mut s.sent)
                .into_iter()
                .partition(|b| b.value <= done);
            s.sent = rest;
            if !ready.is_empty() {
                let mut pools = pools();
                for b in &ready {
                    for w in &b.pieces {
                        let Some(Some(h)) = pools[w.kind].heaps.get_mut(w.number) else {
                            continue;
                        };
                        if h.heap != w.heap {
                            continue;
                        }
                        insert_free(h, w.at, w.len);
                        ZEROED[0].fetch_add(1, Ordering::Relaxed);
                        ZEROED[1].fetch_add(w.len, Ordering::Relaxed);
                    }
                }
            }
        }
        if s.waiting.is_empty() {
            return;
        }
        let Some(host) = crate::host::host() else {
            return;
        };
        let waiting = std::mem::take(&mut s.waiting);
        match send(device, host.queue(crate::queues::GRAPHICS), &mut s, waiting) {
            Ok(()) => {}
            Err(e) => {
                s.broken = true;
                tracing::warn!(error = %e, "fresh copies' heaps: a piece given back could not be zeroed: none is cut again (said once)");
            }
        }
    }

    fn send(
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        s: &mut State,
        pieces: Vec<Waiting>,
    ) -> windows::core::Result<()> {
        // SAFETY: plain creations and recording on objects of ours; each
        // target is placed over a piece no buffer lies in now, and is held
        // until the fence passes.
        unsafe {
            if s.fence.is_none() {
                s.fence = Some(device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?);
            }
            if s.zeros.is_none() {
                let heap = D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    ..Default::default()
                };
                let desc = whole(FRESH_MOST);
                let mut zeros: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut zeros,
                )?;
                s.zeros = zeros;
            }
            let zeros = s.zeros.clone().ok_or(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ))?;
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
            let mut targets = Vec::with_capacity(pieces.len());
            let mut kept = Vec::with_capacity(pieces.len());
            for w in pieces {
                let mut desc = whole(w.len);
                if step(Kind::of(w.kind)) < STEP {
                    desc.Flags = TIGHT;
                }
                let mut target: Option<ID3D12Resource> = None;
                if device
                    .CreatePlacedResource(
                        &w.heap,
                        w.at,
                        &desc,
                        D3D12_RESOURCE_STATE_COMMON,
                        None,
                        &mut target,
                    )
                    .is_err()
                {
                    continue;
                }
                let Some(target) = target else { continue };
                let mut done = 0;
                while done < w.len {
                    let n = (w.len - done).min(FRESH_MOST);
                    list.CopyBufferRegion(&target, done, &zeros, 0, n);
                    done += n;
                }
                targets.push(target);
                kept.push(w);
            }
            list.Close()?;
            crate::paging::execute(&queue, &[Some(list.cast()?)]);
            s.value += 1;
            let fence = s.fence.as_ref().ok_or(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ))?;
            queue.Signal(fence, s.value)?;
            let value = s.value;
            s.sent.push(Sent {
                value,
                _allocator: allocator,
                _list: list,
                _targets: targets,
                pieces: kept,
            });
        }
        Ok(())
    }

    /// A plain buffer of `len` bytes.
    fn whole(len: u64) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: len,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        }
    }
}

/// A heap of `kind` taken out of its pool: counted and released (call with
/// no lock of ours held).
/// Once a second: while the card's use is past the layer's target, every
/// heap on the card that stood empty for [`EMPTY_US`] goes back, the kinds' spares too. A spare is
/// otherwise released only when a piece given back empties a heap (`put_back`),
/// so one kept empty held its 64 MB through a whole drive over the target.
pub(crate) fn trim_spares() {
    if !crate::cardmem::defrag() {
        return;
    }
    // A spare stays only while one more heap of it would still fit under
    // the target.
    if crate::cardmem::may_grow(HEAP) {
        return;
    }
    // List scratch in the card's memory no list took for a second (no lock of ours held).
    crate::host::trim_idle_list_buffers(1_000);
    let now = crate::host::now_us();
    let released: Vec<(usize, Heap)> = {
        let mut pools = pools();
        let mut out = Vec::new();
        for (kind, pool) in pools.iter_mut().enumerate() {
            if !Kind::of(kind).on_card() || Kind::of(kind).fresh() {
                continue;
            }
            for slot in &mut pool.heaps {
                if slot.as_ref().is_some_and(|h| h.empty() && unused(h.emptied, now)) {
                    out.push((kind, slot.take().expect("an empty heap")));
                }
            }
        }
        out
    };
    // Dropped outside the lock: the host's release of the heaps.
    for (kind, h) in released {
        released_heap(kind, h);
    }
}

fn released_heap(kind: usize, h: Heap) {
    crate::hostmem::heap_of_pieces_gone(Kind::of(kind).place(), h.size + guard(Kind::of(kind)));
    COUNT[3].fetch_add(1, Ordering::Relaxed);
    drop(h);
}

/// The piece a placed buffer lies in, given back when the host destroys the
/// buffer: private data of the buffer, a minimal COM object (its first
/// field the table of `IUnknown`'s three methods). Its bytes are counted in
/// `pool` (`crate::hostmem`) while it is taken.
#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::hostmem::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods {
    query: Piece::query,
    add_ref: Piece::add_ref,
    release: Piece::release,
};

/// The key of a [`Piece`] in a buffer's private data.
const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: the caller's pointers; `this` is a live `Piece`.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `buffer`.
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::hostmem::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind as usize, piece.heap, piece.at, piece.len);
        }
        left
    }
}

/// A buffer of `size` bytes of `kind` for `pool`, placed in a heap of ours,
/// starting in `state` with `flags`; `None` where it is too large for one
/// or no heap can be made (the caller makes a committed one, as before).
/// Its bytes are not zeroed.
#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if step(kind) < STEP { flags | TIGHT } else { flags },
        ..Default::default()
    };
    placed_with(device, kind, pool, size, |heap, at| {
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a heap of ours and a piece of it nothing else lies in.
        let placed =
            unsafe { device.CreatePlacedResource(heap, at, &desc, state, None, &mut made) };
        if let Err(e) = &placed {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    error = ?e,
                    size,
                    kind = kind as usize,
                    "a buffer could not be placed in a heap of ours: committed instead (said once)"
                );
            });
        }
        placed.ok().and(made)
    })
}

/// As [`buffer`], with the buffer made by `make` in the heap and at the
/// offset it is given (a buffer of `size` bytes, nothing else lying there).
#[track_caller]
pub(crate) fn placed_with(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    make: impl FnOnce(&ID3D12Heap, u64) -> Option<ID3D12Resource>,
) -> Option<ID3D12Resource> {
    let len = size.max(1).next_multiple_of(step(kind));
    if len > sizes(kind).1 {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    let Some(buffer) = make(&heap, at) else {
        give(kind as usize, number, at, len);
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: a COM object of ours, its first field its method table; the
    // `IUnknown` made here owns the reference it was made with.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: a plain call on a live buffer; the host takes a reference of
    // its own, and releases it when it destroys the buffer.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        // The piece is given back when `unknown` goes, right here: keep it
        // out of the heap instead, so that nothing else is placed in it
        // while this buffer lives.
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }
    // Counted while taken; a lost piece stays counted, as it stays taken.
    crate::hostmem::piece(pool, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

/// A piece of a heap of ours with no buffer placed in it: memory that tiles of a reserved
/// resource are mapped to (`crate::sparse`). Counted in its pool (`crate::hostmem`) while it is
/// held, and given back when it is dropped: its holder drops it only once no tile is mapped to
/// it and no submission that may use it is running, so a piece is never another buffer's while
/// the card may reach it through a mapping.
/// A piece that was one buffer's is another's only in a later submission: D3D12 needs no
/// aliasing barrier there ("the synchronization definition of ExecuteCommandLists is equivalent
/// to an aliasing barrier", `CreatePlacedResource`), and a buffer needs no initialization.
pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::hostmem::Pool,
    /// Counted pinned in its heap ([`Heap::pinned`]).
    pinned: bool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    /// The heap it lies in.
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    /// Its offset in the heap, in bytes (on 64 KiB, a tile's size).
    pub(crate) fn at(&self) -> u64 {
        self.at
    }

    /// The number of the heap it lies in (its kind's).
    pub(crate) fn number(&self) -> usize {
        self.number
    }
}

/// As [`tiles`], from a heap of `kind` there is already, other than heap `avoid`, with
/// room for it (the fullest such): no heap is made. For `crate::sparse`'s moves of chunks
/// out of a heap held mostly free, into the holes of the others.
pub(crate) fn tiles_beside(
    kind: Kind,
    pool: crate::hostmem::Pool,
    len: u64,
    avoid: usize,
) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > MOST || kind.fresh() {
        return None;
    }
    let (heap, number, at) = {
        let mut pools = pools();
        let p = &mut pools[kind as usize];
        let (_, i, at, n) = p
            .heaps
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != avoid)
            .filter_map(|(i, h)| {
                let h = h.as_ref()?;
                let (&at, &n) = h.free.iter().find(|&(_, &n)| n >= len)?;
                Some(((h.pinned == 0, h.free_bytes), i, at, n))
            })
            .min_by_key(|&(key, ..)| key)?;
        let h = p.heaps[i].as_mut()?;
        h.free.remove(&at);
        if n > len {
            h.free.insert(at + len, n - len);
        }
        h.free_bytes -= len;
        (h.heap.clone(), i, at)
    };
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles {
        heap,
        number,
        at,
        len,
        kind,
        pool,
        pinned: false,
    })
}

/// Bytes of `len`-long pieces the heaps of `kind` other than `avoid` could still give
/// ([`tiles_beside`]): each free run's whole pieces.
pub(crate) fn room_beside(kind: Kind, len: u64, avoid: usize) -> u64 {
    if len == 0 {
        return 0;
    }
    pools()[kind as usize]
        .heaps
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != avoid)
        .filter_map(|(_, h)| h.as_ref())
        .map(|h| h.free.values().map(|&n| n / len * len).sum::<u64>())
        .sum()
}

/// The heaps of `kind`: number, size and bytes free.
pub(crate) fn heaps_of(kind: Kind) -> Vec<(usize, u64, u64)> {
    pools()[kind as usize]
        .heaps
        .iter()
        .enumerate()
        .filter_map(|(i, h)| h.as_ref().map(|h| (i, h.size, h.free_bytes)))
        .collect()
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::hostmem::piece_back(self.pool, self.kind.place(), self.len);
        put_back_pinned(
            self.kind as usize,
            self.number,
            self.at,
            self.len,
            self.pinned,
        );
    }
}

/// A piece of `len` bytes (whole 64 KiB tiles, at most the largest piece a buffer is cut from)
/// of a heap of `kind` for `pool`, with no buffer in it; `None` where it is larger or no heap
/// has room and none can be made.
///
/// `pinned`: its tiles may never move to another piece (ray tracing's): counted so in its heap.
pub(crate) fn tiles(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    len: u64,
    pinned: bool,
) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > sizes(kind).1 {
        return None;
    }
    let (heap, number, at) = take_pinned(device, kind, len, pinned)?;
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles {
        heap,
        number,
        at,
        len,
        kind,
        pool,
        pinned,
    })
}

/// The card's heaps of ours by kind, for the memory line: heaps, their MB,
/// MB free; of a fresh kind also MB given back and not cut again.
pub(crate) fn free_line() -> String {
    let names = [
        "card",
        "",
        "",
        "",
        "card brief",
        "tiles",
        "fresh copies",
        "fresh textures",
        "packed copies",
        "scratch",
        "pinned tiles",
        "small copies",
    ];
    let pools = pools();
    let parts: Vec<String> = (0..KINDS)
        .filter(|&k| Kind::of(k).on_card())
        .map(|k| {
            let heaps: Vec<&Heap> = pools[k].heaps.iter().flatten().collect();
            let all: u64 = heaps.iter().map(|h| h.size).sum();
            let free: u64 = heaps.iter().map(|h| h.free_bytes).sum();
            let tail: u64 = heaps.iter().map(|h| h.free.values().sum::<u64>()).sum();
            let pinned = heaps.iter().filter(|h| h.pinned > 0).count();
            let dead = if Kind::of(k).fresh() {
                format!(", {} given back", (free - tail) >> 20)
            } else if pinned > 0 {
                format!(" ({pinned} heaps with pieces that never move)")
            } else {
                String::new()
            };
            format!(
                "{} {} heaps {} MB, {} free{dead}",
                names[k],
                heaps.len(),
                all >> 20,
                free >> 20
            )
        })
        .collect();
    format!(
        "the layer's heaps of buffers on the card: {}; let go since the start: {}; fresh copies' pieces zeroed and cut again {} ({} MB)",
        parts.join("; "),
        COUNT[3].load(Ordering::Relaxed),
        zero::ZEROED[0].load(Ordering::Relaxed),
        zero::ZEROED[1].load(Ordering::Relaxed) >> 20
    )
}

/// For the line of `crate::made`: buffers placed and given back since the
/// start, pieces lost, heaps held, heaps released since the start.
pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools()
        .iter()
        .map(|p| p.heaps.iter().flatten().count() as u64)
        .sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}

#[cfg(test)]
mod small_copy_tests {
    use super::*;

    /// Small copies lie side by side, each zeroed memory of its own, and a place given back is had again.
    #[test]
    fn small_copies_lie_side_by_side() {
        let Some(host) = crate::host::host() else { return };
        if !tight(&host.device) {
            return;
        }
        let make = |size| {
            let buffer = host.zeroed_buffer(crate::hostmem::Pool::Copies, size).expect("a small copy");
            // SAFETY: a live buffer.
            let (at, desc) = unsafe { (buffer.GetGPUVirtualAddress(), buffer.GetDesc()) };
            assert_eq!(desc.Width, size);
            assert!(at.is_multiple_of(SMALL_STEP));
            (at, size, buffer)
        };
        let made: Vec<_> = [4 << 10, 8 << 10, SMALL_COPY_MOST, 4 << 10].map(make).into();
        // As the title's copies are made, with enhanced barriers.
        let owned = placed_with(&host.device, Kind::CardSmallCopies, crate::hostmem::Pool::Copies, 12 << 10, |heap, at| {
            host.owned_title_buffer(12 << 10, Some((heap, at)))
        });
        // SAFETY: a live buffer.
        let owned = owned.map(|b| (unsafe { b.GetGPUVirtualAddress() }, 12 << 10, b)).expect("a title copy");
        let mut spans: Vec<(u64, u64)> = made.iter().chain([&owned]).map(|&(at, len, _)| (at, at + len)).collect();
        spans.sort_unstable();
        assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0), "{spans:x?}");
        assert!(spans[4].1 - spans[0].0 < FRESH_HEAP * 2, "{spans:x?}");
    }
}

#[cfg(test)]
mod making_bench {
    use super::*;

    /// What the caller waits for a new heap of each size, and for letting it go.
    #[test]
    #[ignore = "timing; needs a card"]
    fn heaps_made_by_size() {
        let Some(host) = crate::host::host() else { return };
        for (size, zeroed) in [2u64 << 20, 4 << 20, 8 << 20, 16 << 20, 32 << 20].into_iter().flat_map(|s| [(s, true), (s, false)]) {
            let mut took = Vec::new();
            let mut kept = Vec::new();
            for _ in 0..24 {
                let desc = D3D12_HEAP_DESC {
                    SizeInBytes: size,
                    Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    Alignment: 0,
                    Flags: if zeroed { D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS } else { D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED },
                };
                let mut heap: Option<ID3D12Heap> = None;
                let began = std::time::Instant::now();
                // SAFETY: plain creation.
                unsafe { host.device.CreateHeap(&desc, &mut heap) }.unwrap();
                took.push(began.elapsed().as_micros());
                kept.push(heap);
            }
            let began = std::time::Instant::now();
            let n = kept.len() as u128;
            drop(kept);
            let gone = began.elapsed().as_micros() / n;
            took.sort_unstable();
            println!("{} MB, zeroed {zeroed}: made in {} us (median), {} at most; let go in {gone}", size >> 20, took[12], took[23]);
        }
    }
}
