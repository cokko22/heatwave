//! The title's graphics heap as one buffer in the card's memory, fed from
//! title memory at the moments the title states a range of it written.
//!
//! Title memory stays what the title reads and writes. The heap's title
//! buffer (the title's resource over its transient pool, frame heaps and
//! pools) gets one buffer in the card's memory, which shaders bind and
//! which is the layer's only copy of it (`crate::shadow`, the fed heap).
//! Its whole range goes up once when it is made ([`fill`]). After that the
//! title-side hooks call [`written`] with each range the title announces:
//! the bytes are taken from title memory into upload memory at once, on the
//! caller's thread, and a copy of them into the card buffer is queued.
//! Ahead of every host submission the copies queued so far go to the copy
//! queue (`crate::host`, `Host::copy_send`), and the submission's queue
//! waits for them (`Host::behind_copies`). Nothing comes back from the card
//! and nothing is compared: the card's own writes live in the card buffer
//! alone, and the ranges the card alone writes (the title's frame heaps 4
//! and 5, [`cards_own`]) are never a copy's destination.
//!
//! The feed knows nothing of the title's structures: the hooks turn the
//! title's calls into byte ranges.
//!
//! The feed's lock protects what the feed holds; upload memory is made with
//! no lock held, since every submission takes the lock, and the range it
//! was made for is worked out again under the lock before it is cut
//! (`Feed`).
//!
//! Diagnostics builds, `LARP_HEAP_CHECK=1`: the feed keeps a model in
//! the PC's memory of every byte it queued, the first fill's included, and
//! at each flip ([`flipped`]) compares title memory with it over the heap's
//! range but the transient pool ([`transient_pool`]), whose pages of
//! contexts still recording differ rightly. A difference is a CPU write no
//! announcement carried; one in the card's own ranges is a CPU write where
//! the design has the CPU write nothing. And at each list's submission
//! ([`Reads`]) it compares title memory with the model over the ranges of
//! the heap the list's binds read, the transient pool's included: a
//! difference there is bytes a list is sent to read that had not gone up
//! as they are, announced after the list or written after their
//! announcement.
//!
//! Such a difference is one of three things, which the submission alone
//! cannot tell apart: bytes the title wrote for the list's frame and
//! announced only after the submission (the card is stale for the list);
//! bytes inside a wide view that no shader of the list reads; bytes the
//! title already wrote for a later frame, or a list submitted late (a part
//! a queue held behind a wait). So each differing range is said with the
//! list's host queue, whether it is a released part, how many frame-heap
//! flips lie between the recording of its binds and its submission, the
//! program whose bind asked and the runs of differing bytes in it (where in
//! a view they lie); and it is followed ([`Follow`]) to the announcements
//! that cover its runs afterwards: which announcement, before the list's
//! flight landed or by which flip, and whether it carried the bytes the
//! list was sent beside, or never within [`FOLLOW_FLIPS`] flips.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::host::{CopyClass, CopyUp};
use crate::shadow::Shadow;
use crate::staging::{Made, Piece, Staging, Want};

/// What the title's announcement was (for the counts only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A cache write-back of cached heap memory.
    WriteBack,
    /// The frame heaps' flip: what was allocated after the write-back job.
    Flip,
    /// A transient page released.
    TransientRelease,
    /// A kept transient page at a kick, up to its cursor.
    TransientKick,
    /// A transient page its context retired and still holds, at the enqueue
    /// of lists that read it.
    TransientRetired,
    /// The material constants pool.
    Material,
    /// The record pool.
    RecordPool,
    /// The instance lists a view's finish job fills (frame heap 5).
    InstanceLists,
    /// A write of the layer's own, or a file/storage read, into title memory ([`layer_wrote`]).
    Layer,
}

#[cfg(feature = "diagnostics")]
impl Event {
    /// The announcement in words, for the check's lines.
    fn words(self) -> &'static str {
        match self {
            Event::WriteBack => "a cache write-back",
            Event::Flip => "the frame heaps' flip",
            Event::TransientRelease => "a transient release",
            Event::TransientKick => "a transient kick",
            Event::TransientRetired => "a retired transient page at an enqueue",
            Event::Material => "the material constants",
            Event::RecordPool => "the record pool",
            Event::InstanceLists => "a view's instance lists",
            Event::Layer => "a write of ours",
        }
    }
}

/// How many [`Event`]s there are.
const EVENTS: usize = 9;

/// Whether the title-side hooks are all in ([`hooked`]).
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Whether the heap is not fed: said once, at the first ask for its title
/// buffer that finds it cannot be ([`feeding`], [`refused`]).
static NOT_FED: AtomicBool = AtomicBool::new(false);

/// The title-side hooks are all in: announcements will come. Without this
/// the heap is not fed.
pub fn hooked() {
    HOOKED.store(true, Ordering::Relaxed);
}

/// Whether the heap is fed here (or is to be, once its title buffer is
/// asked for): otherwise a hook has nothing to tell.
pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed) && !NOT_FED.load(Ordering::Acquire)
}

/// A title buffer `[start, start + len)` of the graphics heap is asked for
/// a copy (`crate::shadow`): whether the heap is fed. Says once why not.
pub(crate) fn feeding(start: u64, len: u64) -> bool {
    if NOT_FED.load(Ordering::Acquire) {
        return false;
    }
    if made() {
        return true;
    }
    if !HOOKED.load(Ordering::Relaxed) {
        refused(
            start,
            len,
            "the heap events' hooks, the title's statements that a range of the heap is written, are not all in \
             for this build (`apps/larp` `heap_events`)",
        );
        return false;
    }
    if !crate::titleviews::shown(start as usize, len as usize) {
        refused(start, len, "the runtime's views do not show all of its memory");
        return false;
    }
    true
}

/// The heap is not fed from now on, for `why`: each title buffer in it has
/// a host copy of its own, as other title memory (said once).
pub(crate) fn refused(start: u64, len: u64, why: &str) {
    if !NOT_FED.swap(true, Ordering::AcqRel) {
        tracing::warn!("the title's graphics heap {start:#x}+{len:#x} is not fed, its buffers have host copies of their own: {why}");
    }
}

/// Whether the card buffer is made ([`fill`]).
pub(crate) fn made() -> bool {
    RANGE[1].load(Ordering::Acquire) != 0
}

/// A title buffer `[start, start + len)` of the graphics heap that the fed
/// heap does not hold has a host copy of its own beside it (said once: the
/// heap has one title buffer over all of it, and that is what is fed).
pub(crate) fn beside(start: u64, len: u64) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            "the title's graphics heap: a title buffer {start:#x}+{len:#x} outside the fed heap's range has a host copy of its own (said once)"
        )
    });
}

/// A named part of the heap's title memory, `[from, to)`, for the check's
/// report ([`regions`]).
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub name: &'static str,
    pub from: usize,
    pub to: usize,
}

/// A copy queued: `len` bytes from `offset` of upload buffer `buffer` (cut
/// from arena `arena`, `crate::staging::Piece`), to offset `at` of the card
/// buffer.
pub(crate) struct Queued {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) arena: Option<usize>,
    pub(crate) at: u64,
    pub(crate) len: u64,
    /// Recorded on the feed's copy list as it was queued ([`Rec`]): it goes
    /// to the copy queue with that list, not one by one at the submission.
    pub(crate) recorded: bool,
    /// Number of [`Staging`] arena cuts coalesced into this copy, so
    /// [`Staging::taken`] is told once per cut (upstream #936).
    pieces: u32,
}

/// Whether the feed records its copies on a copy list as the title
/// announces them ([`Rec`]), on the announcing threads, so that a
/// submission sends the list as it stands: some 10,700 copies a frame
/// (30 MB) were recorded one by one under the submission lock, 5-13 ms a
/// frame of it on an RX 6650 XT (2026-12-08). Opt-in, `LARP_FEED_RECORD=1`,
/// until it has run: the first version hung the card.
fn record_on() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_FEED_RECORD").as_deref().map(str::trim) == Ok("1"));
    *ON
}

/// The feed's copy list being recorded since the last submission took it
/// ([`take_for_send`]), under the feed's lock: the copies in the order they
/// were queued, one held back to grow while the next is contiguous with it
/// in both buffers. Its copies write no byte twice: a copy that would write
/// a byte one recorded wrote is not recorded, nor any after it until the
/// list is taken (they go one by one at the submission, after the list,
/// `crate::host` dropping those later ones cover). A list with barriers
/// between overlapping copies hung the card while the world loaded
/// (2026-12-08), as did none of the old path's.
struct Rec {
    small: crate::host::Small,
    /// The ranges `[at, end)` of the card buffer the list writes, by start,
    /// apart.
    spans: std::collections::BTreeMap<u64, u64>,
    /// The copy held back: upload buffer, offset there, offset in the card
    /// buffer, length.
    pending: Option<(ID3D12Resource, u64, u64, u64)>,
    copies: u64,
    bytes: u64,
}

impl Rec {
    /// The held-back copy, recorded into the card buffer `to`.
    fn flush(&mut self, to: &ID3D12Resource) {
        let Some((from, offset, at, len)) = self.pending.take() else { return };
        // SAFETY: as above; the upload memory and the card buffer stay live
        // until the submission that sends the list has finished (the
        // staging's arenas, `Host::retire` of a buffer of its own).
        unsafe { self.small.1.CopyBufferRegion(to, at, &from, offset, len) };
        self.copies += 1;
        self.bytes += len;
    }
}

/// Whether the feed takes announced bytes into upload pages laid out as the
/// card buffer is ([`Page`]), so that a submission sends each cluster of
/// them as one copy: the title announces some 12,200 ranges a frame that
/// lie in some 160 clusters (7,700 within 4 KB of the bytes before them,
/// 2,400 within 64 bytes, 1,700 over them; 2026-12-08), one copy each
/// before. Opt-in, `LARP_FEED_PAGES=1`: in a heavier scene the title
/// announced 35,000-135,000 ranges a frame over 2,300-7,300 pages (150-470
/// MB of upload memory a frame), and making it stalled frames up to a second
/// (2026-12-08).
fn pages_on() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_FEED_PAGES").as_deref().map(str::trim) == Ok("1"));
    *ON
}

/// Since the submit path's last line (`crate::submitzones`): microseconds
/// the sends spent making their pages' copies, the ranges taken into pages,
/// the copies made of them, the pages; and the gap bytes filled from title
/// memory and microseconds spent on them.
pub(crate) static PAGE_COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// The card buffer's bytes a page covers.
const PAGE: u64 = 64 << 10;

/// The widest gap between ranges of a page that a send fills from title
/// memory to send them as one copy.
const GAP_MOST: u64 = 4096;

/// Upload memory for the card buffer's bytes `[n * PAGE, (n + 1) * PAGE)`
/// in a send's window: an announced byte at offset `at` of the card buffer
/// is taken to `data + at % PAGE`, so a later announcement of the same
/// byte overwrites it and ranges near each other lie together.
struct Page {
    buffer: ID3D12Resource,
    offset: u64,
    data: *mut u8,
    arena: Option<usize>,
}

// SAFETY: the mapping is written under the feed's lock while the page is
// the window's, and by the one submission that takes it after.
unsafe impl Send for Page {}

/// The most copies the feed's list records before the rest go at the
/// submission.
const REC_MOST: u64 = 65_536;

/// Since the submit path's last line (`crate::submitzones`): copies the
/// feed's list recorded as queued, and lists whose recording stopped at an
/// overlap or at [`REC_MOST`].
pub(crate) static REC_COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The feed's recorded list, closed, as a submission takes it.
pub(crate) struct Recorded {
    pub(crate) small: crate::host::Small,
    pub(crate) copies: u64,
    pub(crate) bytes: u64,
}

/// The card buffer and what it is of.
struct Heap {
    /// Title memory `[start, end)`: the heap's title buffer.
    start: usize,
    end: usize,
    /// Its copy, the fed heap (`Shadow::fed`), which holds the card buffer.
    shadow: Arc<Shadow>,
}

/// Maximum announcement size buffered into cached RAM for coalescing before
/// upload staging (`heapfeed` small-write coalescer).
const SMALL_MAX: usize = 4096;
/// Default maximum byte gap between two small fed-heap writes that may be
/// bridged (from CPU title memory, only when outside `cards_own`) into a single
/// sequential staging write and `CopyBufferRegion`.
const COALESCE_GAP: u64 = 512;
/// The same where the gap lies in the 4 KB pages of the writes on both its sides
/// ([`gap_readable`]: no page the title may have given back is read for it). Some 1,600 copies a frame
/// were left, all but 200 of them within 4 KB of the bytes before, 1.1 MB between them all
/// (2026-12-22): that much more to read and send, for a list of a few hundred copies.
const PAGE_GAP: u64 = 4096;
/// Maximum cached-RAM scratch buffered before forcing a flush to upload staging.
const SCRATCH_CAP: usize = 4 << 20;
/// Maximum buffered small writes. `SCRATCH_CAP` bounds the snapshotted payload
/// bytes, but each announcement also keeps a `SmallWrite` and each flush plan a
/// `CoalescedBlock` per sparse write, so the count is capped separately: the
/// metadata peak stays below `MAX_PENDING_WRITES * (16 + 40)` B (~448 KiB on
/// x64) however small the payload writes are.
const MAX_PENDING_WRITES: usize = 8192;
/// Maximum length of a single coalesced upload span (caps both `block_buf` and
/// per-block upload staging allocation even under sparse 1-byte writes).
const MAX_SPAN_BYTES: u64 = 256 << 10;
/// Maximum total gap bytes bridged across one flush batch.
const MAX_BRIDGED_GAP_BYTES: u64 = 1 << 20;

fn coalesce_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_HEAP_COALESCE")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// Whether a small write of `next` bytes must flush first: the buffered
/// metadata (write count) or the snapshot scratch (payload bytes) would exceed
/// its cap. Both are bounded independently of how small the writes are.
fn pending_over_cap(pending: usize, scratch: usize, next: usize) -> bool {
    pending >= MAX_PENDING_WRITES || scratch + next > SCRATCH_CAP
}

/// A snapshotted small fed-heap write buffered in `Feed::scratch`.
/// Every entry has `len > 0`, so `scratch_off` is strictly monotonically
/// increasing in chronological capture order across partial flush retries.
/// At most `MAX_PENDING_WRITES` entries are buffered ([`pending_over_cap`]),
/// bounding the coalescer's metadata independently of the payload bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SmallWrite {
    at: u64,
    scratch_off: u32,
    len: u32,
}

/// A coalesced `[start, end)` upload span referencing a contiguous slice
/// `writes[first..first + count]` inside the sorted `writes` buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CoalescedBlock {
    start: u64,
    end: u64,
    first: usize,
    count: usize,
    has_overlap: bool,
}

/// Returns whether `[from, to)` intersects any sorted, disjoint range in `skip`.
fn intersects_sorted(from: usize, to: usize, skip: &[(usize, usize)]) -> bool {
    let idx = skip.partition_point(|&(_, end)| end <= from);
    idx < skip.len() && skip[idx].0 < to
}

/// Groups `writes` in-place into strictly disjoint coalesced `[start, end)`
/// blocks appended to `out`.
///
/// Strictly overlapping writes (`w.at < last.end`) always merge into the active
/// block so adjacent emitted blocks never overlap (preserving chronological
/// last-writer-wins across `copy_runs`). Touching writes merge while the span
/// stays within `max_span`. Gaps up to `max_gap` merge when `max_gap > 0`, the
/// title-memory gap `[heap_start + last.end, heap_start + w.at)` does not
/// intersect `cards_own`, the resulting span stays within `max_span`, and
/// cumulative bridged gap bytes stay within `max_total_gap` (reserving 25% of
/// `max_total_gap` for narrow `<= 64` B gaps so high-address pools are not
/// starved under large `max_gap`).
fn coalesce_spans_into(
    writes: &mut [SmallWrite],
    heap_start: usize,
    cards_own: &[(usize, usize)],
    max_gap: u64,
    max_span: u64,
    max_total_gap: u64,
    out: &mut Vec<CoalescedBlock>,
) {
    out.clear();
    if writes.is_empty() {
        return;
    }
    writes.sort_unstable_by_key(|w| (w.at, w.scratch_off));
    let mut bridged_gap_total: u64 = 0;
    let large_gap_budget = (max_total_gap * 3) / 4;
    for (idx, &w) in writes.iter().enumerate() {
        let w_end = w.at + u64::from(w.len);
        let merged = if let Some(last) = out.last_mut() {
            if w.at < last.end {
                if w_end > last.end {
                    last.end = w_end;
                }
                last.count += 1;
                last.has_overlap = true;
                true
            } else if w.at == last.end {
                if w_end - last.start <= max_span {
                    last.end = w_end;
                    last.count += 1;
                    true
                } else {
                    false
                }
            } else {
                let gap = w.at - last.end;
                let gap_cap = if gap <= 64 { max_total_gap } else { large_gap_budget };
                let near = gap <= max_gap
                    || gap <= PAGE_GAP
                        && gap_readable(heap_start.saturating_add(last.end as usize), heap_start.saturating_add(w.at as usize));
                if max_gap > 0
                    && near
                    && w_end - last.start <= max_span
                    && bridged_gap_total.saturating_add(gap) <= gap_cap
                {
                    let gap_from = heap_start.saturating_add(last.end as usize);
                    let gap_to = heap_start.saturating_add(w.at as usize);
                    if !intersects_sorted(gap_from, gap_to, cards_own) {
                        bridged_gap_total += gap;
                        last.end = w_end;
                        last.count += 1;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
        } else {
            false
        };
        if !merged {
            out.push(CoalescedBlock { start: w.at, end: w_end, first: idx, count: 1, has_overlap: false });
        }
    }
    // Split any oversized overlap chain into strictly disjoint `<= max_span`
    // windows so `block_buf` and upload staging stay bounded while preserving
    // chronological last-writer-wins semantics across the shared `group`.
    let cap = max_span.max(1);
    if out.iter().any(|b| b.end - b.start > cap) {
        let mut split = Vec::with_capacity(out.len());
        for b in out.drain(..) {
            if b.end - b.start <= cap {
                split.push(b);
            } else {
                let mut cur = b.start;
                while cur < b.end {
                    let next = cur.saturating_add(cap).min(b.end);
                    split.push(CoalescedBlock {
                        start: cur,
                        end: next,
                        first: b.first,
                        count: b.count,
                        has_overlap: b.has_overlap,
                    });
                    cur = next;
                }
            }
        }
        *out = split;
    }
}

/// Assembles the exact bytes for coalesced block `[span_start, span_end)` into
/// `out`: scans `group` to fill uncovered gaps via `read_gap(heap_offset, dst)`
/// (only called for gaps verified outside `cards_own`, where title memory is
/// CPU-owned), then sorts `group` by chronological `scratch_off` and replays
/// all snapshotted writes clipped to `[span_start, span_end)` so later
/// overlapping writes win byte-for-byte.
fn assemble_block(
    span_start: u64,
    span_end: u64,
    group: &mut [SmallWrite],
    scratch: &[u8],
    out: &mut Vec<u8>,
    mut read_gap: impl FnMut(u64, &mut [u8]),
) {
    let block_len = (span_end - span_start) as usize;
    out.resize(block_len, 0);
    if group.len() > 1 && !group.is_sorted_by_key(|w| w.at) {
        group.sort_unstable_by_key(|w| w.at);
    }
    let mut cursor = span_start;
    for w in group.iter() {
        let a = w.at.max(span_start);
        let b = (w.at + u64::from(w.len)).min(span_end);
        if a >= b {
            continue;
        }
        if a > cursor {
            let gap_len = (a - cursor) as usize;
            let dst_off = (cursor - span_start) as usize;
            read_gap(cursor, &mut out[dst_off..dst_off + gap_len]);
        }
        if b > cursor {
            cursor = b;
        }
    }
    if cursor < span_end {
        let gap_len = (span_end - cursor) as usize;
        let dst_off = (cursor - span_start) as usize;
        read_gap(cursor, &mut out[dst_off..dst_off + gap_len]);
    }
    if group.len() > 1 {
        group.sort_unstable_by_key(|w| w.scratch_off);
    }
    for w in group.iter() {
        let a = w.at.max(span_start);
        let b = (w.at + u64::from(w.len)).min(span_end);
        if a >= b {
            continue;
        }
        let dst_off = (a - span_start) as usize;
        let trim = (a - w.at) as usize;
        let len = (b - a) as usize;
        let src_off = w.scratch_off as usize + trim;
        out[dst_off..dst_off + len].copy_from_slice(&scratch[src_off..src_off + len]);
    }
}

/// Returns whether a direct write `[rel_from, rel_to)` intersects any buffered
/// small write or lies within `pad` bytes of one (which could be bridged during
/// coalescing). `[min_at, max_end)` is the bounding envelope of `pending`.
fn pending_conflicts(
    pending: &[SmallWrite],
    min_at: u64,
    max_end: u64,
    rel_from: u64,
    rel_to: u64,
    pad: u64,
) -> bool {
    let lo = rel_from.saturating_sub(pad);
    let hi = rel_to.saturating_add(pad);
    if lo >= max_end || hi <= min_at {
        return false;
    }
    pending.iter().any(|w| w.at < hi && w.at + u64::from(w.len) > lo)
}

/// Keeps only the un-flushed tail of `writes` starting at `first_unflushed`.
fn retain_unflushed_writes(writes: &mut Vec<SmallWrite>, first_unflushed: usize) {
    writes.drain(..first_unflushed);
}

/// The bytes of a queued range, taken when this is dropped: with the feed's lock let go, or every
/// other thread of the title's that announces waits for the copy (some 6,000 ranges of 32 MB in all
/// a frame, 3 ms under the lock, 2026-12-23).
///
/// A range's place in the order is had under the lock, its bytes are taken after. That is as good:
/// whoever writes bytes announces them behind the write, so of two announcements over the same bytes
/// the later in order took them after the last write announced before it.
///
/// Whoever sends does not wait for a thread that is at it, which may not even be running: that took
/// the submitting thread a tenth of its time (2026-12-23). It takes the bytes itself, to the same
/// place ([`help`]): title memory is the truth of them, then as later. The thread writes them there
/// again whenever it goes on, so the place is nothing else's until it has ([`Sender::late`],
/// [`Feed::late`]).
#[must_use]
struct Later {
    from: usize,
    to: *mut u8,
    len: usize,
    /// Its place in [`UNDER_WAY`].
    at: usize,
    /// The feed's turn it was queued in: the turn's bytes are all taken once no one holds it.
    _turn: Arc<()>,
    /// The upload buffer written to, where it is this range's own.
    _own: Option<ID3D12Resource>,
}

impl Drop for Later {
    fn drop(&mut self) {
        take(self.from, self.to, self.len);
        UNDER_WAY[self.at].ticket.store(0, Ordering::Release);
    }
}

/// A range whose bytes are being taken ([`Later`]). `ticket`: 0 none, [`CLAIMED`] while it is filled
/// in, else a number no other range has had.
struct UnderWay {
    ticket: AtomicU64,
    turn: AtomicUsize,
    from: AtomicUsize,
    to: AtomicUsize,
    len: AtomicUsize,
}

const CLAIMED: u64 = u64::MAX;

static UNDER_WAY: [UnderWay; 64] = [const {
    UnderWay {
        ticket: AtomicU64::new(0),
        turn: AtomicUsize::new(0),
        from: AtomicUsize::new(0),
        to: AtomicUsize::new(0),
        len: AtomicUsize::new(0),
    }
}; 64];

/// Notes a range as under way: its place, or none where all are taken.
fn under_way(turn: &Arc<()>, from: usize, to: *mut u8, len: usize) -> Option<usize> {
    static TICKETS: AtomicU64 = AtomicU64::new(0);
    let at = UNDER_WAY.iter().position(|u| {
        u.ticket.load(Ordering::Relaxed) == 0
            && u.ticket.compare_exchange(0, CLAIMED, Ordering::Acquire, Ordering::Relaxed).is_ok()
    })?;
    let u = &UNDER_WAY[at];
    u.turn.store(Arc::as_ptr(turn) as usize, Ordering::Relaxed);
    u.from.store(from, Ordering::Relaxed);
    u.to.store(to as usize, Ordering::Relaxed);
    u.len.store(len, Ordering::Relaxed);
    u.ticket.store(TICKETS.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Release);
    Some(at)
}

/// Whether every range of `turn` has its bytes, its feed having gone on to another.
fn taken_all(turn: &Weak<()>) -> bool {
    let done = turn.strong_count() == 0;
    std::sync::atomic::fence(Ordering::Acquire);
    done
}

/// Takes the bytes of the ranges of `turn` other threads are still at.
fn help(turn: &Weak<()>) {
    for u in &UNDER_WAY {
        let ticket = u.ticket.load(Ordering::Acquire);
        if ticket == 0 || ticket == CLAIMED || u.turn.load(Ordering::Relaxed) != turn.as_ptr() as usize {
            continue;
        }
        let (from, to, len) = (u.from.load(Ordering::Relaxed), u.to.load(Ordering::Relaxed), u.len.load(Ordering::Relaxed));
        std::sync::atomic::fence(Ordering::Acquire);
        // (Done meanwhile, and maybe another's: nothing to do.)
        if u.ticket.load(Ordering::Relaxed) == ticket {
            HELPED.fetch_add(1, Ordering::Relaxed);
            take(from, to as *mut u8, len);
        }
    }
}

/// Ranges [`help`] took, since the start.
static HELPED: AtomicU64 = AtomicU64::new(0);

/// What the feed holds, under one lock: an announcement has its place among the
/// others and queues its copy under it, and takes its bytes behind it ([`Later`]).
///
/// The lock protects what the feed holds; the host's calls that make memory
/// (upload memory, `crate::staging`) are made with no lock held, since every
/// submission takes this lock ([`send`]). Where a range needs upload memory
/// not yet made, the announcement lets the lock go, has it made, takes the
/// lock again and goes on from that range ([`written`], [`fill`]).
struct Feed {
    heap: Option<Heap>,
    queued: Vec<Queued>,
    /// The copy list being recorded ([`Rec`]), and whether recording failed
    /// since the last submission took the list (the copies after go one by
    /// one, after it, until then).
    rec: Option<Rec>,
    rec_off: bool,
    /// The pages of this window ([`Page`], by number) and the ranges
    /// `[at, end)` of the card buffer taken into them, each inside a page.
    pages: std::collections::BTreeMap<u64, Page>,
    spans: Vec<(u64, u64)>,
    pending_small: Vec<SmallWrite>,
    pending_min_at: u64,
    pending_max_end: u64,
    coalesced_blocks: Vec<CoalescedBlock>,
    scratch: Vec<u8>,
    /// Held by each range queued since the last [`Sender::exchange`] until its bytes are taken.
    turn: Option<Arc<()>>,
    /// Pieces of `staging` that were sent while a thread was still at bytes of their turns: said to be
    /// taken once it is not.
    late: Vec<(Vec<Weak<()>>, Vec<Option<usize>>)>,
    block_buf: Vec<u8>,
    staging: Staging,
    /// The ranges the card alone writes, `[from, to)`, sorted and apart
    /// ([`cards_own`]).
    cards_own: Vec<(usize, usize)>,
    /// The heap's named parts ([`regions`]), for the check's report.
    #[cfg(feature = "diagnostics")]
    regions: Vec<Region>,
    /// With the check ([`check_on`]): the heap's bytes as the feed queued
    /// them, from the heap's start.
    #[cfg(feature = "diagnostics")]
    model: Option<Vec<u8>>,
    /// With the check: the differing ranges of lists' reads being followed
    /// to the announcements that cover them.
    #[cfg(feature = "diagnostics")]
    follow: Follow,
}

impl Feed {
    const fn new() -> Feed {
        Feed {
            heap: None,
            queued: Vec::new(),
            rec: None,
            rec_off: false,
            pages: std::collections::BTreeMap::new(),
            spans: Vec::new(),
            pending_small: Vec::new(),
            pending_min_at: u64::MAX,
            pending_max_end: 0,
            coalesced_blocks: Vec::new(),
            scratch: Vec::new(),
            turn: None,
            late: Vec::new(),
            block_buf: Vec::new(),
            staging: Staging::new("upload memory of the fed graphics heap", uploads_made),
            cards_own: Vec::new(),
            #[cfg(feature = "diagnostics")]
            regions: Vec::new(),
            #[cfg(feature = "diagnostics")]
            model: None,
            #[cfg(feature = "diagnostics")]
            follow: Follow::new(),
        }
    }
}

static FEED: Mutex<Feed> = Mutex::new(Feed::new());

/// The transient pool's title range `[from, to)` ([`transient_pool`]).
static TRANSIENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The title's transient pool is `[range.0, range.1)` of title memory: the
/// check leaves it out ([`flipped`]).
pub fn transient_pool(range: (usize, usize)) {
    TRANSIENT[0].store(range.0 as u64, Ordering::Relaxed);
    TRANSIENT[1].store(range.1 as u64, Ordering::Relaxed);
}

/// `LARP_HEAP_CHECK=1` (diagnostics builds): the check of what went up
/// against title memory, at each flip and at each list's submission.
#[cfg(feature = "diagnostics")]
pub(crate) fn check_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_HEAP_CHECK").is_some_and(|v| v == "1"))
}

fn feed() -> std::sync::MutexGuard<'static, Feed> {
    FEED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn trim_uploads(finished: u64, now: u64) {
    let mut released = match FEED.try_lock() {
        Ok(mut feed) => feed.staging.trim(finished, now),
        Err(_) => Vec::new(),
    };
    if let Ok(mut sender) = SENDER.try_lock() {
        released.extend(sender.staging.trim(finished, now));
    }
    if !released.is_empty() {
        tracing::debug!(arenas = released.len(), "fed graphics heap: released idle upload arenas");
    }
}

/// The heap's title range `[start, end)` once its card buffer is made (0, 0
/// before): asked with no lock. Set once, under the feed's lock.
static RANGE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether copies are queued (asked at every submission).
static QUEUED: AtomicBool = AtomicBool::new(false);

/// Since the last frame line: per [`Event`], copies queued and their bytes;
/// then ranges refused (in the card's own memory) and their bytes; ranges
/// dropped before the card buffer was made and their bytes; reads of title
/// memory that faulted and went through the kernel; microseconds the
/// feed's lock was held by announcements.
static COUNTS: [AtomicU64; 2 * EVENTS + 6] = [const { AtomicU64::new(0) }; 2 * EVENTS + 6];
const REFUSED: usize = 2 * EVENTS;
const DROPPED: usize = 2 * EVENTS + 2;
const FAULTED: usize = 2 * EVENTS + 4;
const HELD_US: usize = 2 * EVENTS + 5;

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

/// Upload buffers made for the feed since the start: arenas, buffers of
/// their own; and their bytes.
static MADE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// [`Staging`]'s note of an upload buffer made.
fn uploads_made(arena: bool, bytes: u64) {
    let i = usize::from(!arena);
    MADE[i].fetch_add(1, Ordering::Relaxed);
    MADE[2 + i].fetch_add(bytes, Ordering::Relaxed);
}

/// Copies `len` bytes of title memory at `src` into `dst` (upload memory
/// of ours). The source lies in the heap's range, which the runtime's views
/// showed whole when the card buffer was made and which stays reserved for
/// the run, so it is read where it is; a fault all the same goes to the
/// kernel's read, and a range the kernel cannot read either is zeros.
pub(crate) fn take(src: usize, dst: *mut u8, len: usize) {
    if crate::safecopy::copy_known(src as *const u8, dst, len) {
        return;
    }
    count(FAULTED, 1);
    // SAFETY: `dst` is mapped upload memory of `len` bytes, written only
    // by this thread under the feed's lock.
    let into = unsafe { std::slice::from_raw_parts_mut(dst, len) };
    if !crate::host::read_title(src as *const u8, into) {
        into.fill(0);
    }
}

/// The length of a queued copy `prev` with the copy `(arena, offset, at,
/// len)` after it merged into it: both cut from the same arena, touching in
/// both upload offset and card destination (upstream #936).
#[allow(clippy::too_many_arguments)]
fn can_coalesce_span(
    prev_arena: Option<usize>,
    prev_offset: u64,
    prev_at: u64,
    prev_len: u64,
    prev_pieces: u32,
    arena: Option<usize>,
    offset: u64,
    at: u64,
    len: u64,
) -> Option<u64> {
    if arena.is_some()
        && prev_arena == arena
        && prev_offset.checked_add(prev_len) == Some(offset)
        && prev_at.checked_add(prev_len) == Some(at)
        && prev_pieces < u32::MAX
    {
        prev_len.checked_add(len)
    } else {
        None
    }
}

/// `next` behind `queued`, merged with the last where both are cut from the same arena and touch in
/// both buffers ([`can_coalesce_span`]).
fn push(queued: &mut Vec<Queued>, next: Queued) {
    if !next.recorded
        && let Some(prev) = queued.last_mut()
        && !prev.recorded
        && prev.buffer == next.buffer
        && let Some(merged_len) = can_coalesce_span(
            prev.arena, prev.offset, prev.at, prev.len, prev.pieces, next.arena, next.offset, next.at, next.len,
        )
    {
        prev.len = merged_len;
        prev.pieces += 1;
        return;
    }
    queued.push(next);
}

/// The buffered small writes and what they are assembled with.
struct Small<'a> {
    writes: &'a mut Vec<SmallWrite>,
    scratch: &'a mut Vec<u8>,
    blocks: &'a mut Vec<CoalescedBlock>,
    block_buf: &'a mut Vec<u8>,
}

/// A block whose writes lie apart, and the upload memory it goes to.
struct Apart {
    block: CoalescedBlock,
    data: *mut u8,
}

/// Bytes from which the blocks are written by several threads: a frame has some 18 MB of them, a
/// megabyte and more a submission, into write-combined memory that one core fills at 8 GB/s.
const TOGETHER: u64 = 384 << 10;
/// How many write them then, the caller among them.
const WRITERS: usize = 3;

/// The bytes of `blocks`, each its writes sorted by place and the title's memory between them, from
/// left to right.
fn write_apart(blocks: &[Apart], writes: &[SmallWrite], scratch: &[u8], heap_start: usize) {
    let write = |blocks: &[Apart]| {
        for Apart { block, data } in blocks {
            let mut cursor = block.start;
            for w in &writes[block.first..block.first + block.count] {
                if w.at > cursor {
                    // SAFETY: inside the piece's mapped bytes, the block's length.
                    let to = unsafe { data.add((cursor - block.start) as usize) };
                    take(heap_start + cursor as usize, to, (w.at - cursor) as usize);
                }
                // SAFETY: the write's own bytes of the scratch, and inside the piece.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        scratch.as_ptr().add(w.scratch_off as usize),
                        data.add((w.at - block.start) as usize),
                        w.len as usize,
                    );
                }
                cursor = w.at + u64::from(w.len);
            }
        }
    };
    let bytes = |b: &Apart| b.block.end - b.block.start;
    let total: u64 = blocks.iter().map(bytes).sum();
    if total < TOGETHER || blocks.len() < WRITERS {
        return write(blocks);
    }
    let parts = shares(blocks.iter().map(bytes), total, WRITERS);
    struct Share<'a>(&'a [Apart]);
    // SAFETY: each block's upload memory is its own, written by the one thread that has the share.
    unsafe impl Send for Share<'_> {}
    let write = &write;
    let others: Vec<_> = parts[1..]
        .iter()
        .map(|part| {
            let share = Share(&blocks[part.clone()]);
            // SAFETY: joined below, while everything borrowed stands.
            unsafe {
                crate::beside::part(Box::new(move || {
                    let share = share;
                    write(share.0)
                }))
            }
        })
        .collect();
    write(&blocks[parts[0].clone()]);
    for other in others {
        other.join();
    }
}

/// `sizes` in order as `count` runs of about `total / count` each (none empty but at the end).
pub(crate) fn shares(sizes: impl Iterator<Item = u64>, total: u64, count: usize) -> Vec<std::ops::Range<usize>> {
    let each = total.div_ceil(count as u64).max(1);
    let (mut out, mut from, mut have, mut n) = (Vec::with_capacity(count), 0, 0u64, 0);
    for size in sizes {
        have += size;
        n += 1;
        if have >= each && out.len() + 1 < count {
            out.push(from..n);
            (from, have) = (n, 0);
        }
    }
    out.push(from..n);
    out
}

#[cfg(test)]
mod apart_tests {
    use super::*;

    #[test]
    fn shares_are_all_of_it_in_order_and_about_even() {
        for sizes in [vec![5u64; 90], vec![1, 1, 1], vec![1000, 1, 1, 1], (1..200).collect::<Vec<_>>()] {
            let total = sizes.iter().sum();
            let parts = shares(sizes.iter().copied(), total, 3);
            assert!(parts.len() <= 3 && parts[0].start == 0 && parts.last().unwrap().end == sizes.len());
            assert!(parts.windows(2).all(|p| p[0].end == p[1].start));
            let most = parts.iter().map(|p| sizes[p.clone()].iter().sum::<u64>()).max().unwrap();
            assert!(most <= total / 3 + 1 + sizes.iter().max().unwrap() * 2, "{parts:?}");
        }
    }

    /// Large enough for several threads, with gaps read from the title's memory: the bytes of one.
    #[test]
    fn blocks_written_together_are_the_blocks_written_alone() {
        let title: Vec<u8> = (0..4 << 20).map(|i: usize| (i * 7 ^ i >> 9) as u8).collect();
        let (mut writes, mut scratch, mut blocks) = (Vec::new(), Vec::new(), Vec::new());
        let mut at = 0u64;
        while at + 8192 < title.len() as u64 {
            let (first, start) = (writes.len(), at);
            for len in [300u32, 1000, 64] {
                writes.push(SmallWrite { at, scratch_off: scratch.len() as u32, len });
                scratch.extend((0..len).map(|i| (i ^ at as u32 >> 4) as u8));
                at += u64::from(len) + 128;
            }
            let end = at - 128;
            blocks.push(CoalescedBlock { start, end, first, count: 3, has_overlap: false });
            at = end + 700;
        }
        let run = |chunk: usize| {
            let mut out: Vec<Vec<u8>> = blocks.iter().map(|b| vec![0u8; (b.end - b.start) as usize]).collect();
            let apart: Vec<Apart> = blocks.iter().zip(&mut out).map(|(b, o)| Apart { block: *b, data: o.as_mut_ptr() }).collect();
            for part in apart.chunks(chunk) {
                write_apart(part, &writes, &scratch, title.as_ptr() as usize);
            }
            out
        };
        assert!(blocks.iter().map(|b| b.end - b.start).sum::<u64>() > TOGETHER);
        assert_eq!(run(usize::MAX), run(1));
    }
}

/// The small writes as coalesced blocks in upload memory of `staging`, their copies behind `queued`.
/// `Err`: upload memory is wanted; the writes not yet assembled stay, and the call is made again.
fn assemble(
    small: &mut Small<'_>,
    staging: &mut Staging,
    heap_start: usize,
    cards_own: &[(usize, usize)],
    max_gap: u64,
    made: &mut Option<Made>,
    queued: &mut Vec<Queued>,
) -> Result<(), Want> {
    let Small { writes, scratch, blocks, block_buf } = small;
    coalesce_spans_into(writes, heap_start, cards_own, max_gap, MAX_SPAN_BYTES, MAX_BRIDGED_GAP_BYTES, blocks);
    // The blocks whose writes lie apart, and where each goes: written together below.
    let mut apart: Vec<Apart> = Vec::with_capacity(blocks.len());
    for block in blocks.iter() {
        let block_len = (block.end - block.start) as usize;
        let Piece { buffer, offset, data, arena } = match staging.cut_from(block_len as u64, made) {
            Ok(p) => p,
            Err(want) => {
                write_apart(&apart, writes, scratch, heap_start);
                // The writes not yet assembled stay, for the same call again to emit them in order.
                retain_unflushed_writes(writes, block.first);
                blocks.clear();
                return Err(want);
            }
        };
        if !block.has_overlap {
            apart.push(Apart { block: *block, data });
        } else {
            let group = &mut writes[block.first..block.first + block.count];
            assemble_block(block.start, block.end, group, scratch, block_buf, |gap_at, dst| {
                take(heap_start + gap_at as usize, dst.as_mut_ptr(), dst.len());
            });
            // SAFETY: the piece is `block_len` mapped bytes.
            unsafe { std::ptr::copy_nonoverlapping(block_buf.as_ptr(), data, block_len) };
        }
        push(queued, Queued { buffer, offset, arena, at: block.start, len: block_len as u64, recorded: false, pieces: 1 });
    }
    write_apart(&apart, writes, scratch, heap_start);
    writes.clear();
    writes.shrink_to(65536);
    blocks.clear();
    blocks.shrink_to(65536);
    scratch.clear();
    // (Its room is kept: bytes are taken into it with no lock held, so it must not move.)
    if block_buf.capacity() > MAX_SPAN_BYTES as usize {
        block_buf.clear();
        block_buf.shrink_to(65536);
    }
    Ok(())
}

/// What goes up is made ready here, apart from the feed. An announcement holds the feed's lock while
/// it takes its bytes, on whichever of the title's threads it is made; the submitting thread held the
/// same lock while it sorted and copied all the small writes of the batch (its `taken` part, 1.0 to
/// 4.7 ms a frame, 2026-12-22), each waiting for the other. Now the feed's lock is held only to
/// exchange the buffers ([`Sender::gather`]); the rest runs under this one, which announcements never
/// take: on the submitting thread, or ahead of it on the early sender's ([`gather_early`]).
///
/// The order of the copies is the order of the announcements: everything the feed holds is taken at
/// one time, what was taken before goes first, and one lock holds both ends.
struct Sender {
    staging: Staging,
    writes: Vec<SmallWrite>,
    scratch: Vec<u8>,
    blocks: Vec<CoalescedBlock>,
    block_buf: Vec<u8>,
    cards_own: Vec<(usize, usize)>,
    /// Where the heap begins, and whether gaps are not to be bridged.
    start: usize,
    exact: bool,
    /// The feed's turn taken last, till its bytes are known to be there.
    taking: Option<Weak<()>>,
    /// The turn whose small writes lie in `scratch` where a thread was still at one: the memory is
    /// put by once they are assembled.
    scratch_turn: Option<Weak<()>>,
    /// Turns threads were still at, with the scratch memory of their small writes.
    late: Vec<(Weak<()>, Vec<u8>)>,
    /// Scratch memory no one is at any more.
    spare: Vec<Vec<u8>>,
    /// Copies ready to go, in order, and of each whether its upload memory is the feed's staging's.
    ready: Vec<(Queued, bool)>,
}

impl Sender {
    const fn new() -> Sender {
        Sender {
            staging: Staging::new("upload memory of the fed graphics heap (small writes)", uploads_made),
            writes: Vec::new(),
            scratch: Vec::new(),
            blocks: Vec::new(),
            block_buf: Vec::new(),
            cards_own: Vec::new(),
            start: 0,
            exact: false,
            taking: None,
            scratch_turn: None,
            late: Vec::new(),
            spare: Vec::new(),
            ready: Vec::new(),
        }
    }
}

static SENDER: Mutex<Sender> = Mutex::new(Sender::new());

fn sender() -> std::sync::MutexGuard<'static, Sender> {
    SENDER.lock().unwrap_or_else(|e| e.into_inner())
}

impl Sender {
    /// The small writes taken from the feed, assembled behind `ready`. False where no upload memory
    /// could be had: they stay, and nothing announced after them may go before them.
    fn assemble(&mut self) -> bool {
        if let Some(turn) = self.taking.take() {
            // (Most are done in the time it takes to look.)
            let done = (0..200).any(|_| {
                std::hint::spin_loop();
                taken_all(&turn)
            });
            if !done {
                help(&turn);
                self.scratch_turn = Some(turn);
            }
        }
        if self.writes.is_empty() {
            self.put_by();
        }
        if self.writes.is_empty() {
            return true;
        }
        let mut made: Option<Made> = None;
        let mut out: Vec<Queued> = Vec::new();
        let max_gap = if self.cards_own.is_empty() || self.exact { 0 } else { COALESCE_GAP };
        let done = loop {
            let mut small = Small {
                writes: &mut self.writes,
                scratch: &mut self.scratch,
                blocks: &mut self.blocks,
                block_buf: &mut self.block_buf,
            };
            match assemble(&mut small, &mut self.staging, self.start, &self.cards_own, max_gap, &mut made, &mut out) {
                Ok(()) => break true,
                // (No announcement waits for this lock.)
                Err(want) => match want.make() {
                    Some(m) => made = Some(m),
                    None => {
                        no_upload_memory();
                        break false;
                    }
                },
            }
        };
        self.ready.extend(out.into_iter().map(|q| (q, false)));
        if done {
            self.put_by();
        }
        done
    }

    /// The small writes are assembled: their scratch memory is the next's, but where a thread is
    /// still at it, which leaves it for other memory.
    fn put_by(&mut self) {
        let Sender { late, spare, .. } = self;
        late.retain_mut(|(turn, scratch)| {
            let done = taken_all(turn);
            if done && spare.len() < 4 && scratch.capacity() != 0 {
                scratch.clear();
                spare.push(std::mem::take(scratch));
            }
            !done
        });
        if let Some(turn) = self.scratch_turn.take()
            && !taken_all(&turn)
        {
            let next = self.spare.pop().unwrap_or_default();
            self.late.push((turn, std::mem::replace(&mut self.scratch, next)));
        }
    }

    /// The turns threads are still at bytes of.
    fn unfinished(&self) -> Vec<Weak<()>> {
        let turns = self.late.iter().map(|(turn, _)| turn).chain(&self.taking).chain(&self.scratch_turn);
        turns.filter(|turn| !taken_all(turn)).cloned().collect()
    }

    /// Takes what `feed` holds: its copies behind `ready`, its small writes for
    /// [`Sender::assemble`], which must have none left, and which waits for their bytes: it is called
    /// behind this, with the feed's lock let go, before anything is sent.
    /// `start`: where the heap begins ([`Feed::start`]); without one the small writes go nowhere.
    fn exchange(&mut self, feed: &mut Feed, start: Option<usize>) {
        debug_assert!(self.writes.is_empty() && self.scratch.is_empty() && self.taking.is_none());
        // (From here on only the ranges' own holds keep it.)
        self.taking = feed.turn.take().map(|turn| Arc::downgrade(&turn));
        self.ready.extend(feed.queued.drain(..).map(|q| (q, true)));
        std::mem::swap(&mut self.writes, &mut feed.pending_small);
        std::mem::swap(&mut self.scratch, &mut feed.scratch);
        feed.reset_pending_bounds();
        if self.cards_own != feed.cards_own {
            self.cards_own.clone_from(&feed.cards_own);
        }
        #[cfg(feature = "diagnostics")]
        {
            self.exact = feed.model.is_some();
        }
        match start {
            Some(start) => self.start = start,
            None => {
                self.writes.clear();
                self.scratch.clear();
            }
        }
    }
}

/// Bytes announced since the last send ([`take_for_send`]).
static BYTES_WAITING: AtomicU64 = AtomicU64::new(0);

/// Whether enough waits to go up that a submission sends it at its start, not with the rest at its
/// end ([`crate::host::Host`]'s submit): the card has the time the submission takes to be made to
/// copy it, and its lists wait for less.
pub(crate) fn much_waits() -> bool {
    const MUCH: u64 = 256 << 10;
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_HEAD_COPIES").as_deref().map(str::trim) != Ok("0") && early_on());
    BYTES_WAITING.load(Ordering::Relaxed) >= MUCH && *ON
}

/// The early sender's work where a submission is being made (its own lock is not to be had): what the
/// feed holds is made ready, for that submission to send. Not with the opt-in recorded lists or pages
/// ([`early_on`]).
pub(crate) fn gather_early() {
    let mut s = sender();
    if s.assemble() {
        let mut feed = feed();
        let start = feed.start();
        s.exchange(&mut feed, start);
        drop(feed);
        s.assemble();
    }
}

impl Feed {
    fn start(&self) -> Option<usize> {
        self.heap.as_ref().map(|h| h.start)
    }

    fn reset_pending_bounds(&mut self) {
        self.pending_min_at = u64::MAX;
        self.pending_max_end = 0;
    }

    fn recompute_pending_bounds(&mut self) {
        self.reset_pending_bounds();
        for w in &self.pending_small {
            self.pending_min_at = self.pending_min_at.min(w.at);
            self.pending_max_end = self.pending_max_end.max(w.at + u64::from(w.len));
        }
    }

    /// Flushes `pending_small` into `self.queued` as coalesced sequential
    /// upload-staging writes. Returns `Err(want)` if upload staging needs a new
    /// buffer; remaining blocks stay in `pending_small` to resume on retry.
    fn flush_pending(&mut self, heap_start: usize, made: &mut Option<Made>) -> Result<(), Want> {
        if self.pending_small.is_empty() {
            return Ok(());
        }
        // (Rare, and under the feed's lock: no range is queued meanwhile, and those at it finish.)
        let mut spins = 0u32;
        while self.turn.as_ref().is_some_and(|turn| Arc::strong_count(turn) != 1) {
            spins += 1;
            if spins < 2_000 { std::hint::spin_loop() } else { std::thread::yield_now() }
        }
        std::sync::atomic::fence(Ordering::Acquire);
        let check_active = {
            #[cfg(feature = "diagnostics")]
            {
                self.model.is_some()
            }
            #[cfg(not(feature = "diagnostics"))]
            {
                false
            }
        };
        // Keep gap bridging disabled while `cards_own` is empty (before the first
        // frame-heap flip registers GPU-written heaps 4 & 5) or when LARP_HEAP_CHECK=1
        // is active, so CPU-side gap reads can never overwrite GPU-owned ranges.
        let max_gap = if self.cards_own.is_empty() || check_active { 0 } else { COALESCE_GAP };
        let out = assemble(
            &mut Small {
                writes: &mut self.pending_small,
                scratch: &mut self.scratch,
                blocks: &mut self.coalesced_blocks,
                block_buf: &mut self.block_buf,
            },
            &mut self.staging,
            heap_start,
            &self.cards_own,
            max_gap,
            made,
            &mut self.queued,
        );
        if !self.queued.is_empty() {
            QUEUED.store(true, Ordering::Release);
        }
        self.recompute_pending_bounds();
        out
    }

    /// Appends a queued copy, coalescing with the previous entry when both
    /// come from the same staging arena and touch contiguously in both upload
    /// offset and card-buffer destination.
    /// A copy recorded on the feed's list ([`Feed::record`]) is never merged
    /// with another: it goes with that list, not at the submission.
    fn push_queued(&mut self, buffer: ID3D12Resource, offset: u64, arena: Option<usize>, at: u64, len: u64, recorded: bool) {
        push(&mut self.queued, Queued { buffer, offset, arena, at, len, recorded, pieces: 1 });
        QUEUED.store(true, Ordering::Release);
    }

    /// Title bytes `[from, to)` of the heap into upload memory, and their
    /// copy queued, in this one section of the feed's lock. `made`: upload
    /// memory made for this range's [`Want`] with the lock let go, taken
    /// first; what of it is not used stays there for the caller to drop
    /// with the lock let go. `Err`: the range needs upload memory not yet
    /// made, and nothing was taken or queued. The bytes are taken as the answer is dropped
    /// ([`Later`]): before the next call at the latest, which may wait for them.
    fn queue(&mut self, start: usize, from: usize, to: usize, made: &mut Option<Made>) -> Result<Option<Later>, Want> {
        #[cfg(feature = "diagnostics")]
        let model = self.model.is_some();
        #[cfg(not(feature = "diagnostics"))]
        let model = false;
        if pages_on() && self.heap.is_some() && !model {
            return self.queue_paged(start, from, to, made).map(|()| None);
        }
        let byte_len = to - from;
        debug_assert!(byte_len > 0);
        BYTES_WAITING.fetch_add(byte_len as u64, Ordering::Relaxed);
        if coalesce_on() && !record_on() && byte_len <= SMALL_MAX {
            if pending_over_cap(self.pending_small.len(), self.scratch.len(), byte_len) {
                self.flush_pending(start, made)?;
            }
            let scratch_off = self.scratch.len();
            if scratch_off == 0 {
                self.scratch.reserve_exact(SCRATCH_CAP);
            }
            debug_assert!(scratch_off + byte_len <= self.scratch.capacity());
            // SAFETY: within the capacity ([`pending_over_cap`]), bytes that are written before they
            // are read ([`Later`]).
            let later = unsafe {
                self.scratch.set_len(scratch_off + byte_len);
                let to = self.scratch.as_mut_ptr().add(scratch_off);
                self.later(from, to, byte_len, None)
            };
            #[cfg(feature = "diagnostics")]
            let later = if self.model.is_some() {
                drop(later);
                None
            } else {
                later
            };
            #[cfg(feature = "diagnostics")]
            if let Some(model) = &mut self.model {
                model[from - start..to - start].copy_from_slice(&self.scratch[scratch_off..scratch_off + byte_len]);
            }
            let at = (from - start) as u64;
            self.pending_min_at = self.pending_min_at.min(at);
            self.pending_max_end = self.pending_max_end.max(at + byte_len as u64);
            self.pending_small.push(SmallWrite {
                at,
                scratch_off: scratch_off as u32,
                len: byte_len as u32,
            });
            if self.pending_small.len() == 1 {
                QUEUED.store(true, Ordering::Release);
            }
            return Ok(later);
        }
        // Preserve strict chronological ordering only when the direct large
        // write overlaps or lies within a bridgeable gap of buffered writes.
        let rel_from = (from - start) as u64;
        let rel_to = (to - start) as u64;
        let pad = if self.cards_own.is_empty() { 0 } else { COALESCE_GAP };
        if !self.pending_small.is_empty()
            && pending_conflicts(
                &self.pending_small,
                self.pending_min_at,
                self.pending_max_end,
                rel_from,
                rel_to,
                pad,
            )
        {
            self.flush_pending(start, made)?;
        }
        let len = byte_len as u64;
        let Piece { buffer, offset, data, arena } = self.staging.cut_from(len, made)?;
        // With the check: taken into the model, and from there into the
        // upload memory (write-combined: not read back).
        #[cfg(feature = "diagnostics")]
        if let Some(model) = &mut self.model {
            let beside = &mut model[from - start..to - start];
            take(from, beside.as_mut_ptr(), byte_len);
            // SAFETY: `data` is mapped upload memory of `byte_len` bytes,
            // apart from the model.
            unsafe { std::ptr::copy_nonoverlapping(beside.as_ptr(), data, byte_len) };
            let recorded = self.record(&buffer, offset, (from - start) as u64, len);
            self.push_queued(buffer, offset, arena, (from - start) as u64, len, recorded);
            return Ok(None);
        }
        // SAFETY: a piece of mapped upload memory of `byte_len` bytes, this range's alone.
        let later = unsafe { self.later(from, data, byte_len, arena.is_none().then(|| buffer.clone())) };
        let recorded = self.record(&buffer, offset, (from - start) as u64, len);
        self.push_queued(buffer, offset, arena, (from - start) as u64, len, recorded);
        Ok(later)
    }

    /// The bytes at `from`, to be taken to `to` as the answer is dropped; none where they were taken
    /// at once. `own`: the upload buffer `to` lies in, if it is this range's alone.
    ///
    /// # Safety
    /// `to` is `len` bytes nothing else writes, which stay until the turn's are all taken.
    unsafe fn later(&mut self, from: usize, to: *mut u8, len: usize, own: Option<ID3D12Resource>) -> Option<Later> {
        let turn = self.turn.get_or_insert_with(|| Arc::new(()));
        let Some(at) = under_way(turn, from, to, len) else {
            take(from, to, len);
            return None;
        };
        Some(Later { from, to, len, at, _turn: turn.clone(), _own: own })
    }

    /// [`Feed::queue`] into the window's pages ([`Page`]): every page the
    /// range touches is had first (`Err` while one needs upload memory not
    /// yet made; those had stay for the range's next try), then its bytes
    /// are taken into them.
    fn queue_paged(&mut self, start: usize, from: usize, to: usize, made: &mut Option<Made>) -> Result<(), Want> {
        let (first, last) = ((from - start) as u64, (to - start) as u64);
        for n in first / PAGE..last.div_ceil(PAGE) {
            if !self.pages.contains_key(&n) {
                let Piece { buffer, offset, data, arena } = self.staging.cut_from(PAGE, made)?;
                self.pages.insert(n, Page { buffer, offset, data, arena });
            }
        }
        let mut at = first;
        while at < last {
            let n = at / PAGE;
            let end = ((n + 1) * PAGE).min(last);
            let page = &self.pages[&n];
            // SAFETY: inside the page's PAGE bytes of mapped upload memory.
            take(start + at as usize, unsafe { page.data.add((at - n * PAGE) as usize) }, (end - at) as usize);
            self.spans.push((at, end));
            at = end;
        }
        QUEUED.store(true, Ordering::Release);
        Ok(())
    }

    /// A copy just queued, recorded on the feed's list ([`Rec`]); false
    /// where it was not (recording off or failed: it goes at the submission).
    fn record(&mut self, from: &ID3D12Resource, offset: u64, at: u64, len: u64) -> bool {
        if !record_on() || self.rec_off {
            return false;
        }
        // A byte the list writes already, or a list grown past the most: not
        // recorded, nor any copy after it until the list is taken.
        let end = at + len;
        if let Some(rec) = &self.rec
            && (rec.copies >= REC_MOST || rec.spans.range(..end).next_back().is_some_and(|(_, &e)| e > at))
        {
            self.rec_off = true;
            REC_COUNTS[1].fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let Some(heap) = &self.heap else { return false };
        if self.rec.is_none() {
            let opened = crate::host::host_if_initialized().and_then(|h| h.feed_list());
            let Some(small) = opened else {
                self.rec_off = true;
                return false;
            };
            self.rec = Some(Rec { small, spans: Default::default(), pending: None, copies: 0, bytes: 0 });
        }
        let rec = self.rec.as_mut().expect("opened above");
        if let Some((f, o, a, l)) = &mut rec.pending
            && f.as_raw() == from.as_raw()
            && *o + *l == offset
            && *a + *l == at
        {
            *l += len;
            rec.spans.insert(at, end);
            REC_COUNTS[0].fetch_add(1, Ordering::Relaxed);
            return true;
        }
        rec.flush(&heap.shadow.buffer);
        rec.pending = Some((from.clone(), offset, at, len));
        rec.spans.insert(at, end);
        REC_COUNTS[0].fetch_add(1, Ordering::Relaxed);
        true
    }
}

/// No upload memory could be made for a range of the heap: it did not go
/// up (said once).
fn no_upload_memory() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::warn!("the fed graphics heap: no upload memory; a range did not go up (said once)"));
}

/// The fed heap `shadow` (`Shadow::fed`) is made: it is registered, and its
/// whole range goes up from title memory, under the feed's lock (an
/// announcement is then either before it, and inside it, or after it, and
/// queued). Its upload memory is made first with no lock held
/// ([`Feed`]); the lock is then taken again, and if another fill came first
/// what was made is dropped with the lock let go. False if no upload memory
/// could be had for it (the heap is then not fed), or if another fill came
/// first.
pub(crate) fn fill(shadow: &Arc<Shadow>) -> bool {
    let (start, len) = shadow.span();
    let (start, end) = (start as usize, (start + len) as usize);
    let mut made: Option<Made> = None;
    loop {
        let mut feed = feed();
        if feed.heap.is_some() {
            drop(feed);
            drop(made);
            return false;
        }
        // Card memory the CPU maps: filled here, and written by the announcements from now on.
        if let Some(card) = shadow.on_card_at() {
            let began = std::time::Instant::now();
            let direct = crate::heapdirect::begin(start, end, card, &feed.cards_own);
            direct.fill();
            feed.heap = Some(Heap { start, end, shadow: shadow.clone() });
            let _ = FED.set(shadow.clone());
            RANGE[0].store(start as u64, Ordering::Release);
            RANGE[1].store(end as u64, Ordering::Release);
            tracing::info!(
                "the title's graphics heap {start:#x}+{len:#x}: in card memory the CPU maps, filled in {:.1} ms and written by \
                 the title's announcements themselves; no copies, nothing waited for (LARP_HEAP_DIRECT=0: fed by copies)",
                began.elapsed().as_secs_f64() * 1e3
            );
            return true;
        }
        #[cfg(feature = "diagnostics")]
        if check_on() {
            feed.model = Some(vec![0; end - start]);
        }
        if let Err(want) = feed.queue(start, start, end, &mut made) {
            #[cfg(feature = "diagnostics")]
            {
                feed.model = None;
            }
            drop(feed);
            drop(made.take());
            match want.make() {
                Some(m) => {
                    made = Some(m);
                    continue;
                }
                None => {
                    no_upload_memory();
                    return false;
                }
            }
        }
        #[cfg(feature = "diagnostics")]
        if check_on() {
            tracing::debug!(
                "the fed graphics heap's check (LARP_HEAP_CHECK=1): title memory against what went up, at each flip and at \
                 each list's submission over the ranges its binds read"
            );
        }
        feed.heap = Some(Heap { start, end, shadow: shadow.clone() });
        // (Before the range: a caller that finds the range finds the copy.)
        let _ = FED.set(shadow.clone());
        RANGE[0].store(start as u64, Ordering::Release);
        RANGE[1].store(end as u64, Ordering::Release);
        drop(feed);
        drop(made);
        tracing::info!(
            "the title's graphics heap {start:#x}+{len:#x}: one buffer in the card's memory, fed from title memory at the \
             title's announcements through the copy queue; nothing compared, nothing fetched back, no guards"
        );
        return true;
    }
}

/// The fed heap, if it holds title memory `[start, start + len)`: another
/// title buffer inside the heap's shares its copy.
pub(crate) fn holding(start: u64, len: u64) -> Option<Arc<Shadow>> {
    holds(start, len).then(|| feed().heap.as_ref().map(|h| h.shadow.clone())).flatten()
}

/// Whether title memory `[at, at + len)` lies in the fed heap (two loads).
pub(crate) fn holds(at: u64, len: u64) -> bool {
    let end = RANGE[1].load(Ordering::Acquire);
    end != 0 && at >= RANGE[0].load(Ordering::Acquire) && at.saturating_add(len) <= end
}

/// The fed heap's copy once its card buffer is made, with no lock: it is
/// made once and never let go (the feed holds it for the run), so what
/// is made on its buffer or answers with it needs no count of its own.
static FED: OnceLock<Arc<Shadow>> = OnceLock::new();

/// [`FED`], if title memory `[at, at + len)` lies in the fed heap.
pub(crate) fn copy_holding(at: u64, len: u64) -> Option<&'static Arc<Shadow>> {
    if !holds(at, len) {
        return None;
    }
    FED.get()
}

/// The card buffer, with the title range it is of (start, bytes), once it
/// is made.
pub(crate) fn card_buffer() -> Option<(ID3D12Resource, u64, u64)> {
    let feed = feed();
    let heap = feed.heap.as_ref()?;
    Some((heap.shadow.buffer.clone(), heap.start as u64, (heap.end - heap.start) as u64))
}

/// `[from, to)` without the ranges in `skip` (sorted and apart), in order.
fn outside(from: usize, to: usize, skip: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    for &(a, b) in skip.iter().filter(|&&(a, b)| a < to && b > from) {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

pub use crate::heapdirect::hold;

/// These bytes of title memory, `[address, address + len)`, are final now
/// (`event`: what the title's announcement was). Cut to the heap's range:
/// their copy into the card buffer is queued, with the bytes as they are
/// now, ahead of the next host submission; what lies in the card's own
/// ranges ([`cards_own`]) is refused (counted). Before the card buffer is
/// made they are dropped (counted): its first fill carries them. Called
/// from any title thread.
///
/// Where a range needs upload memory not yet made, the feed's lock is let
/// go while it is made ([`Feed`]) and the announcement goes on from that
/// range with the lock taken again, the ranges worked out again with the
/// card's own ranges as they are then. Each range's bytes are taken and
/// its copy queued in one section of the lock, so a later copy of the same
/// bytes holds later bytes.
pub fn written(address: usize, len: usize, event: Event) {
    if len == 0 || !on() {
        return;
    }
    let end = address.saturating_add(len);
    if let Some(direct) = crate::heapdirect::heap() {
        if let Some((put, passed)) = direct.written(address, end) {
            if crate::cardzones::times() {
                count(2 * event as usize, 1);
                count(2 * event as usize + 1, put as u64);
            }
            if passed > 0 {
                count(REFUSED, 1);
                count(REFUSED + 1, passed as u64);
            }
        }
        return;
    }
    // Whatever this queues goes up early ([`early`]), after the section.
    let _early = EarlyOnReturn;
    // Outside the heap, once its range is known: no lock.
    let (start, stop) = (RANGE[0].load(Ordering::Acquire) as usize, RANGE[1].load(Ordering::Acquire) as usize);
    if stop != 0 && (address >= stop || end <= start) {
        return;
    }
    // Where the bytes not yet queued begin, and upload memory made for the
    // range there.
    let mut at = address;
    let mut made: Option<Made> = None;
    // Whether this announcement is counted among those refused in part.
    let mut refused = false;
    loop {
        let mut feed = feed();
        // (One in 64 is timed for all: the clock's two readings were a good part of the section, which
        // the title's threads wait for, 6,000 times a frame, 2026-12-23.)
        let held = one_in_64().then(std::time::Instant::now);
        let Some(heap) = &feed.heap else {
            drop(feed);
            drop(made);
            count(DROPPED, 1);
            count(DROPPED + 1, len as u64);
            return;
        };
        let (start, from, to) = (heap.start, at.max(heap.start), end.min(heap.end));
        // The range that wants upload memory, and where it begins.
        let mut wanted: Option<(Want, usize)> = None;
        // The last piece's bytes, taken with the lock let go.
        let mut later: Option<Later> = None;
        if from < to {
            let whole = !intersects_sorted(from, to, &feed.cards_own);
            let cut = if whole { Vec::new() } else { outside(from, to, &feed.cards_own) };
            let mut kept = 0;
            for (a, b) in whole.then_some((from, to)).into_iter().chain(cut) {
                drop(later.take());
                match feed.queue(start, a, b, &mut made) {
                    Ok(bytes) => {
                        later = bytes;
                        kept += b - a;
                        count(2 * event as usize, 1);
                        count(2 * event as usize + 1, (b - a) as u64);
                        // With the check: the differing runs this covers are stated.
                        #[cfg(feature = "diagnostics")]
                        if let Feed { follow, model: Some(model), .. } = &mut *feed {
                            follow.stated(a, b, event, model, start);
                        }
                    }
                    Err(want) => {
                        wanted = Some((want, a));
                        break;
                    }
                }
            }
            // The card's own bytes passed over in this section.
            let passed = wanted.as_ref().map_or(to, |w| w.1) - from;
            if kept < passed {
                if !refused {
                    count(REFUSED, 1);
                    refused = true;
                }
                count(REFUSED + 1, (passed - kept) as u64);
            }
        }
        let held = held.map(|at| at.elapsed());
        drop(feed);
        drop(later);
        if let Some(held) = held {
            count(HELD_US, (held.as_nanos() * 64 / 1000) as u64);
        }
        // Made for a range that came out otherwise: dropped unlocked.
        drop(made.take());
        let Some((want, a)) = wanted else { return };
        match want.make() {
            Some(m) => made = Some(m),
            None => {
                no_upload_memory();
                return;
            }
        }
        at = a;
    }
}

/// True at every 64th asking of this thread's.
fn one_in_64() -> bool {
    thread_local! {
        static ASKED: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    }
    ASKED.with(|n| {
        n.set(n.get().wrapping_add(1));
        n.get() % 64 == 0
    })
}

/// Whether the fed heap's queued copies go to the copy queue between
/// submissions (`crate::host::Host::early_heap_send`): on unless
/// `LARP_EARLY_COPIES=0`, and only with the plain queue (not the opt-in
/// recorded lists or pages, `LARP_FEED_RECORD`, `LARP_FEED_PAGES`).
fn early_on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = std::env::var("LARP_EARLY_COPIES").as_deref().map(str::trim) != Ok("0") && !record_on() && !pages_on();
        tracing::info!(on, "fed heap: copies sent to the copy queue as announced, between submissions (LARP_EARLY_COPIES=0: at the submission)");
        on
    });
    *ON
}

/// Wakes the early sender ([`early`]) when an announcement returns.
struct EarlyOnReturn;
impl Drop for EarlyOnReturn {
    fn drop(&mut self) {
        if queued() && early_on() {
            early();
        }
    }
}

/// The early sender: a thread of ours woken by announcements; after a short
/// gather (more announcements of the same burst join), it has the host send
/// what is queued ([`crate::host::Host::early_heap_send`]).
fn early() {
    /// (No lock: every announcement comes here.)
    static WOKEN: AtomicBool = AtomicBool::new(false);
    static THREAD: OnceLock<Option<std::thread::Thread>> = OnceLock::new();
    let thread = THREAD.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("larp-feed-early".into()).spawn(|| loop {
            while !WOKEN.swap(false, Ordering::Acquire) {
                std::thread::park();
            }
            std::thread::sleep(std::time::Duration::from_micros(300));
            if queued()
                && let Some(host) = crate::host::host()
            {
                host.early_heap_send();
            }
        });
        match spawned {
            Ok(made) => Some(made.thread().clone()),
            Err(e) => {
                tracing::warn!(error = %e, "fed heap: no early sender; copies go at the submission");
                None
            }
        }
    });
    if !WOKEN.load(Ordering::Relaxed)
        && !WOKEN.swap(true, Ordering::Release)
        && let Some(thread) = thread
    {
        thread.unpark();
    }
}

/// The layer itself wrote title memory `[at, at + len)` on the CPU (a value
/// a title list writes when it has run, what a card wrote put back, a title
/// copy carried out in memory, a file or storage read into it:
/// `crate::watch::our_write`, `crate::watch::writing`,
/// `crate::watch::kernel_wrote`, `crate::queue::Written`): what of it lies
/// in the fed heap goes up to the card buffer as an announcement does, since
/// title memory is the truth of every byte the CPU writes there.
pub(crate) fn layer_wrote(at: usize, len: usize) {
    let (start, end) = (RANGE[0].load(Ordering::Acquire) as usize, RANGE[1].load(Ordering::Acquire) as usize);
    if end != 0 && at < end && at.saturating_add(len) > start {
        written(at, len, Event::Layer);
    }
}

/// The set of title address ranges `[from, to)` the card alone writes (the
/// title's frame heaps 4 and 5) is now `ranges`: what an announcement holds
/// there is refused ([`written`]). The hooks tell it at each frame flip.
pub fn cards_own(ranges: &[(usize, usize)]) {
    let mut own: Vec<(usize, usize)> = ranges.iter().copied().filter(|&(a, b)| a < b).collect();
    own.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::with_capacity(own.len());
    for (a, b) in own {
        match joined.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => joined.push((a, b)),
        }
    }
    let mut feed = feed();
    if let Some(direct) = crate::heapdirect::heap() {
        direct.cards_own(&joined);
    }
    feed.cards_own = joined;
}

/// The heap's named parts are now `named` (the title's frame heaps' buffers
/// and pools, as the hooks know them): the check reports the bytes that
/// differ by them. The hooks tell it at each frame flip.
pub fn regions(named: &[Region]) {
    #[cfg(feature = "diagnostics")]
    if check_on() {
        let mut feed = feed();
        if feed.regions.len() != named.len() || feed.regions.iter().zip(named).any(|(a, b)| (a.from, a.to) != (b.from, b.to)) {
            feed.regions = named.to_vec();
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = named;
}

/// The title's frame heaps flipped (after the flip's own [`written`]
/// calls): with the check, title memory is compared with what went up, the
/// flip is counted ([`FLIPS`]), and the differing ranges of lists' reads
/// that are followed far enough are settled ([`Follow::flipped`]).
pub fn flipped() {
    #[cfg(feature = "diagnostics")]
    crate::passrec::flip();
    #[cfg(feature = "diagnostics")]
    if check_on() && on() {
        check();
        let flips = FLIPS.fetch_add(1, Ordering::Relaxed) + 1;
        let lines = feed().follow.flipped(flips);
        for line in lines {
            tracing::debug!("{line}");
        }
    }
}

/// The check's counts since the last report: flips checked, bytes that
/// differed, the 4 KiB pages they lay in, and of the bytes those in the
/// card's own ranges.
#[cfg(feature = "diagnostics")]
static CHECKED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// At a flip, with the check: title memory over the heap's range but the
/// transient pool against the model, under the feed's lock (no announcement
/// changes either meanwhile). One line when something differs: the bytes,
/// the 4 KiB pages they lie in, those in the card's own ranges, and the
/// first sixteen differing bytes with what went up and what is there now.
#[cfg(feature = "diagnostics")]
fn check() {
    const CHUNK: usize = 1 << 20;
    let feed = feed();
    let (Some(heap), Some(model)) = (&feed.heap, &feed.model) else { return };
    let transient = (TRANSIENT[0].load(Ordering::Relaxed) as usize, TRANSIENT[1].load(Ordering::Relaxed) as usize);
    // Not before the transient pool is known: its pages would be compared.
    if transient.0 >= transient.1 {
        return;
    }
    let skip = [transient];
    // The bytes that differ, by named part; the last count is of those in
    // none.
    let mut by_part = vec![0u64; feed.regions.len() + 1];
    let own = |at: usize| {
        let i = feed.cards_own.partition_point(|&(_, b)| b <= at);
        feed.cards_own.get(i).is_some_and(|&(a, _)| a <= at)
    };
    let mut now = vec![0u8; CHUNK];
    let (mut bytes, mut pages, mut in_own, mut unread) = (0u64, 0u64, 0u64, 0u64);
    let mut last_page = usize::MAX;
    // The first differing bytes: the address, what went up, what title
    // memory holds.
    let mut first: Vec<(usize, u8, u8)> = Vec::new();
    for (a, b) in outside(heap.start, heap.end, &skip) {
        let mut at = a;
        while at < b {
            let n = (b - at).min(CHUNK);
            let now = &mut now[..n];
            if !crate::safecopy::copy_known(at as *const u8, now.as_mut_ptr(), n) && !crate::host::read_title(at as *const u8, now) {
                unread += n as u64;
                at += n;
                continue;
            }
            let was = &model[at - heap.start..at - heap.start + n];
            if now != was {
                for (i, (&is, &went)) in now.iter().zip(was).enumerate().filter(|(_, (x, y))| x != y) {
                    let address = at + i;
                    bytes += 1;
                    if address >> 12 != last_page {
                        last_page = address >> 12;
                        pages += 1;
                    }
                    in_own += u64::from(own(address));
                    let part = feed.regions.iter().position(|r| (r.from..r.to).contains(&address));
                    by_part[part.unwrap_or(feed.regions.len())] += 1;
                    if first.len() < 16 {
                        first.push((address, went, is));
                    }
                }
            }
            at += n;
        }
    }
    let parts: Vec<String> = by_part
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 0)
        .map(|(i, n)| format!("{} {n}", feed.regions.get(i).map_or("elsewhere in the heap", |r| r.name)))
        .collect();
    drop(feed);
    for (c, v) in CHECKED.iter().zip([1, bytes, pages, in_own]) {
        c.fetch_add(v, Ordering::Relaxed);
    }
    if bytes > 0 || unread > 0 {
        let first: Vec<String> = first.iter().map(|(a, went, is)| format!("{a:#x} {went:02x}>{is:02x}")).collect();
        tracing::debug!(
            "the fed graphics heap at the flip: {bytes} bytes of title memory differ from what went up, in {pages} pages \
             of 4 KiB, {in_own} of them in the card's own ranges; by part: {}; the first (address, the byte that went \
             up > the byte there now) {}; {unread} bytes could not be read",
            parts.join(", "),
            first.join(", ")
        );
    }
}

/// The frame heaps' flips since the check began ([`flipped`]): the clock
/// the check measures lists and announcements by. The title records the
/// lists of frame k between the flip that begins k and the next one, and
/// states frame k's frame-heap bytes final at its write-back job (after
/// the first flip) and at the next flip's ranges.
#[cfg(feature = "diagnostics")]
static FLIPS: AtomicU64 = AtomicU64::new(0);

/// A program whose bind asked for a range: its stage and the first 8 bytes
/// of its hash, as other lines print programs.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Program {
    stage: &'static str,
    hash: u64,
}

#[cfg(feature = "diagnostics")]
fn program_words(program: Option<Program>) -> String {
    match program {
        Some(p) => format!("{} {:016x}", p.stage, p.hash),
        None => "no program (a bind outside a stage's roots and tables)".to_owned(),
    }
}

#[cfg(feature = "diagnostics")]
thread_local! {
    /// With the check: the program whose stage this thread binds
    /// ([`Binding`]).
    static PROGRAM: std::cell::Cell<Option<Program>> = const { std::cell::Cell::new(None) };
    /// With the check: the submission this thread prepares: its host
    /// queue ([`Submitting`], `usize::MAX` none), and whether its lists are
    /// a part a queue held behind a wait and released ([`Released`]).
    static SUBMITTING: std::cell::Cell<(usize, bool)> = const { std::cell::Cell::new((usize::MAX, false)) };
}

/// With the check, while a stage of a draw or dispatch is bound
/// (`crate::draw`, `State::bind`): the asks of the fed heap this thread
/// makes meanwhile are that stage's program's. Nothing without the check.
#[cfg(feature = "diagnostics")]
#[must_use]
pub(crate) struct Binding(Option<Option<Program>>);

#[cfg(feature = "diagnostics")]
impl Binding {
    /// The stage `stage` of the program whose hash is `hash` (as logged).
    pub(crate) fn stage(stage: &'static str, hash: &str) -> Binding {
        if !check_on() {
            return Binding(None);
        }
        let hash = hash.get(..16).and_then(|h| u64::from_str_radix(h, 16).ok()).unwrap_or(0);
        Binding(Some(PROGRAM.replace(Some(Program { stage, hash }))))
    }
}

#[cfg(feature = "diagnostics")]
impl Drop for Binding {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            PROGRAM.set(before);
        }
    }
}

/// With the check, while `Host::submit` prepares a submission on this
/// thread: the host queue its lists go to (`crate::queues`).
#[cfg(feature = "diagnostics")]
#[must_use]
pub(crate) struct Submitting(Option<usize>);

#[cfg(feature = "diagnostics")]
impl Submitting {
    pub(crate) fn to(queue: usize) -> Submitting {
        if !check_on() {
            return Submitting(None);
        }
        let (before, held) = SUBMITTING.get();
        SUBMITTING.set((queue, held));
        Submitting(Some(before))
    }
}

#[cfg(feature = "diagnostics")]
impl Drop for Submitting {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            SUBMITTING.set((before, SUBMITTING.get().1));
        }
    }
}

/// With the check, while a part a queue held behind a wait is submitted
/// (`crate::queue::release_held`): its lists are such a part.
#[cfg(feature = "diagnostics")]
#[must_use]
pub(crate) struct Released(Option<bool>);

#[cfg(feature = "diagnostics")]
impl Released {
    pub(crate) fn part() -> Released {
        if !check_on() {
            return Released(None);
        }
        let (queue, before) = SUBMITTING.get();
        SUBMITTING.set((queue, true));
        Released(Some(before))
    }
}

#[cfg(feature = "diagnostics")]
impl Drop for Released {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            SUBMITTING.set((SUBMITTING.get().0, before));
        }
    }
}

/// Who asked for a range: the bind's kind (`crate::askwhy`), and the
/// program whose bind it was.
#[cfg(feature = "diagnostics")]
type Asker = (&'static str, Option<Program>);

/// With the check: the ranges of the fed heap a list's binds read (each
/// ask of the fed heap's copy, `Shadow::refresh`), each once, compared with
/// the model at the list's submission ([`Reads::check`]). Left out: asks
/// that declare no size, asks of what the card writes (unordered views, a
/// copy's destination), asks spanning a whole copy, and asks of more than
/// [`reads::WIDEST`] bytes (a view of a pool, a frame heap or the heap
/// itself that its stage reads a part of by an index: most of it is other
/// lists' memory, some still being written), each counted. A range asked
/// for twice in a list is its first asker's.
#[cfg(feature = "diagnostics")]
#[derive(Default)]
pub(crate) struct Reads {
    /// The first address, the bytes, and who asked.
    ranges: Vec<(u64, u64, Asker)>,
    seen: std::collections::HashSet<(u64, u64)>,
    /// [`FLIPS`] when the first range was noted: the frame the list's
    /// binds were recorded in.
    recorded: u64,
}

/// The reads' counts since the last report: ranges compared and their
/// bytes; ranges that differed, their differing bytes, and of the ranges
/// those in the transient pool; asks left out for no size, for their kind;
/// ranges cut for the card's own memory; ranges that could not be read;
/// asks left out for their width.
#[cfg(feature = "diagnostics")]
static READS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
#[cfg(feature = "diagnostics")]
mod reads {
    pub(super) const RANGES: usize = 0;
    pub(super) const BYTES: usize = 1;
    pub(super) const DIFFER: usize = 2;
    pub(super) const DIFFER_BYTES: usize = 3;
    pub(super) const DIFFER_TRANSIENT: usize = 4;
    pub(super) const NO_SIZE: usize = 5;
    pub(super) const KIND: usize = 6;
    pub(super) const OWN: usize = 7;
    pub(super) const UNREAD: usize = 8;
    pub(super) const WIDE: usize = 9;
    /// The bytes of the widest ask compared.
    pub(super) const WIDEST: u64 = 1 << 20;
    /// The differing ranges said in full between two reports, at most:
    /// this many for each part of the heap, none of them said before (the
    /// ranges of a run's start do not use up the world's).
    pub(super) const SAID_MOST: u32 = 8;
    /// And in a whole run, at most: each differing range is looked for
    /// among those said.
    pub(super) const SAID_IN_ALL: usize = 1024;
    /// The readers the report names, the most differing ranges first.
    pub(super) const READERS_SAID: usize = 16;
}

/// The list being submitted, for the check ([`Reads::check`]): its host
/// queue (`usize::MAX`: not known), whether it is a part a queue held and
/// released, its submission's number (`crate::host::started`), and
/// [`FLIPS`] when its binds were recorded.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Sent {
    queue: usize,
    held: bool,
    number: u64,
    recorded: u64,
}

/// A reader of a differing range in the tally: who asked, the heap's part,
/// the host queue, whether the list was a released part, and whether it was
/// submitted after a flip that followed the recording of its binds.
#[cfg(feature = "diagnostics")]
type ReaderKey = (Asker, &'static str, usize, bool, bool);

/// The differing ranges and their differing bytes since the last report, by
/// reader.
#[cfg(feature = "diagnostics")]
static READS_BY: Mutex<Vec<(ReaderKey, (u64, u64))>> = Mutex::new(Vec::new());

/// The differing ranges said in full so far (their first address and
/// bytes), and how many of each part of the heap since the last report
/// ([`reads::SAID_MOST`]).
#[cfg(feature = "diagnostics")]
type Said = (Vec<(usize, usize)>, Vec<(&'static str, u32)>);
#[cfg(feature = "diagnostics")]
static READS_SAID: Mutex<Said> = Mutex::new((Vec::new(), Vec::new()));

/// Whether the differing range `[a, b)` in `part` is to be said in full:
/// not said before, and its part's count not full.
#[cfg(feature = "diagnostics")]
fn say(a: usize, b: usize, part: &'static str) -> bool {
    let mut said = READS_SAID.lock().unwrap_or_else(|e| e.into_inner());
    let (ranges, parts) = &mut *said;
    if ranges.len() >= reads::SAID_IN_ALL || ranges.contains(&(a, b - a)) {
        return false;
    }
    let at = match parts.iter().position(|(p, _)| *p == part) {
        Some(at) => at,
        None => {
            parts.push((part, 0));
            parts.len() - 1
        }
    };
    if parts[at].1 >= reads::SAID_MOST {
        return false;
    }
    parts[at].1 += 1;
    ranges.push((a, b - a));
    true
}

#[cfg(feature = "diagnostics")]
impl Reads {
    /// A bind asks for `len` bytes at title address `address` of the fed
    /// heap (cut to the heap's end), by `ask`, for the program this thread
    /// binds ([`Binding`]).
    pub(crate) fn note(&mut self, address: u64, len: u64, ask: crate::askwhy::Ask) {
        use crate::askwhy::Who;
        if matches!(ask.who(), Who::RootUav | Who::TableUav | Who::CopyDest | Who::HeapViews | Who::RtWhole) {
            READS[reads::KIND].fetch_add(1, Ordering::Relaxed);
            return;
        }
        let Some(declared) = ask.declared() else {
            READS[reads::NO_SIZE].fetch_add(1, Ordering::Relaxed);
            return;
        };
        let len = len.min(declared);
        if len > reads::WIDEST {
            READS[reads::WIDE].fetch_add(1, Ordering::Relaxed);
            return;
        }
        if len != 0 && self.seen.insert((address, len)) {
            if self.ranges.is_empty() {
                self.recorded = FLIPS.load(Ordering::Relaxed);
            }
            self.ranges.push((address, len, (ask.who_words(), PROGRAM.get())));
        }
    }

    /// At the list's submission, before the copies queued are sent: each
    /// range's bytes in title memory against the model, the submission
    /// as this thread prepares it ([`Submitting`], [`Released`]).
    pub(crate) fn check(&mut self) {
        if !self.ranges.is_empty() {
            let (queue, held) = SUBMITTING.get();
            compare(&self.ranges, Sent { queue, held, number: crate::host::started(), recorded: self.recorded });
        }
        self.ranges.clear();
        self.seen.clear();
    }

    /// At the list's reset.
    pub(crate) fn reuse(&mut self) {
        use crate::host::Reuse;
        self.ranges.reuse();
        self.seen.reuse();
    }
}

/// Differing bytes less than this far apart are one run.
#[cfg(feature = "diagnostics")]
const RUN_GAP: usize = 16;
/// The runs of a differing range said and followed, at most: its first.
#[cfg(feature = "diagnostics")]
const RUNS: usize = 8;
/// The bytes of title memory kept from a run's start at the submission,
/// against which an announcement's are held ([`Stated::same`]).
#[cfg(feature = "diagnostics")]
const SAMPLE: usize = 16;
/// The flips after a submission over which its differing ranges are
/// followed: as many as a frame heap has buffers at most, so a range of a
/// frame heap is not followed into its buffer's next frame.
#[cfg(feature = "diagnostics")]
const FOLLOW_FLIPS: u64 = 3;
/// The differing ranges followed at once, at most; more are counted.
#[cfg(feature = "diagnostics")]
const FOLLOW_MOST: usize = 4096;

/// An announcement ([`written`]) that covered the first byte of a run of
/// differing bytes after the list's submission.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Stated {
    event: Event,
    /// Whether the list's flight had landed (`crate::host::finished`).
    landed: bool,
    /// Flips between the submission and the announcement.
    flips: u64,
    /// Whether the announcement carried, from the run's start, the bytes
    /// title memory held at the submission: the bytes the list was sent
    /// beside are the ones the title stated final then.
    same: bool,
}

/// A run of differing bytes of a followed range: title memory `[from, to)`,
/// the first [`SAMPLE`] bytes from `from` at the submission (`n` of them),
/// and the first announcement that covered `from`.
#[cfg(feature = "diagnostics")]
struct Run {
    from: usize,
    to: usize,
    now: [u8; SAMPLE],
    n: u8,
    stated: Option<Stated>,
}

/// A differing range of a list's reads, followed from the list's
/// submission until each of its runs is stated or [`FOLLOW_FLIPS`] flips
/// have passed.
#[cfg(feature = "diagnostics")]
struct Followed {
    /// Its number in the lines.
    id: u64,
    /// Whether the range was said in full: its outcome is said too.
    said: bool,
    /// Title memory `[at, at + len)`, in the heap's part `part`.
    at: usize,
    len: usize,
    part: &'static str,
    asker: Asker,
    sent: Sent,
    /// [`FLIPS`] at the submission.
    flip: u64,
    runs: Vec<Run>,
    /// The range's runs beyond those followed.
    more: u32,
}

#[cfg(feature = "diagnostics")]
impl Followed {
    /// The line said when a range said in full is settled.
    fn line(&self) -> String {
        let stated = self.runs.iter().filter(|r| r.stated.is_some()).count();
        let runs: Vec<String> = self
            .runs
            .iter()
            .map(|r| {
                let place = format!("+{:#x} ({} bytes)", r.from - self.at, r.to - r.from);
                match r.stated {
                    None => format!("{place}: not stated"),
                    Some(s) => format!(
                        "{place}: {} {} {} flips after the submission, {} bytes",
                        s.event.words(),
                        if s.landed { "after its flight landed," } else { "before its flight landed," },
                        s.flips,
                        if s.same { "the same" } else { "other" },
                    ),
                }
            })
            .collect();
        format!(
            "the fed graphics heap's range {} ({:#x} bytes at {:#x} in {}, read by a {} of {}, submission {}) followed to the \
             title's statements: {stated} of its first {} runs of differing bytes (of {}) stated by the flip {FOLLOW_FLIPS} \
             after the submission: {}",
            self.id,
            self.len,
            self.at,
            self.part,
            self.asker.0,
            program_words(self.asker.1),
            self.sent.number,
            self.runs.len(),
            self.runs.len() + self.more as usize,
            runs.join(", "),
        )
    }
}

/// The outcome of a settled range, by its first run: stated before the
/// list's flight landed (the same bytes, other bytes), after it landed and
/// before the next flip (same, other), by flip [`FOLLOW_FLIPS`] (same,
/// other), or not by then.
#[cfg(feature = "diagnostics")]
const OUTCOMES: usize = 7;

#[cfg(feature = "diagnostics")]
fn outcome(stated: Option<Stated>) -> usize {
    match stated {
        Some(s) if !s.landed => usize::from(!s.same),
        Some(s) if s.flips == 0 => 2 + usize::from(!s.same),
        Some(s) => 4 + usize::from(!s.same),
        None => 6,
    }
}

/// The ranges settled since the last report, by the heap's part, whether
/// the list was submitted after a flip that followed its recording, and
/// whether it was a released part ([`outcome`]); and the differing ranges
/// not followed ([`FOLLOW_MOST`]).
#[cfg(feature = "diagnostics")]
type OutcomeKey = (&'static str, bool, bool);
#[cfg(feature = "diagnostics")]
static SETTLED: Mutex<Vec<(OutcomeKey, [u64; OUTCOMES])>> = Mutex::new(Vec::new());
#[cfg(feature = "diagnostics")]
static UNFOLLOWED: AtomicU64 = AtomicU64::new(0);

/// The differing ranges being followed, under the feed's lock: a range is
/// added at its list's submission ([`compare`]), every announcement queued
/// marks the runs whose first byte it covers ([`Follow::stated`]), and at
/// each flip the ranges whose runs are all stated, or whose
/// [`FOLLOW_FLIPS`] flips have passed, are settled ([`Follow::flipped`]).
#[cfg(feature = "diagnostics")]
struct Follow {
    ranges: Vec<Followed>,
    /// Each followed run's first byte, its range's place in `ranges` and
    /// its place in that range's runs; sorted by the first byte when
    /// `sorted`.
    index: Vec<(usize, u32, u8)>,
    sorted: bool,
    next: u64,
}

#[cfg(feature = "diagnostics")]
impl Follow {
    const fn new() -> Follow {
        Follow { ranges: Vec::new(), index: Vec::new(), sorted: true, next: 0 }
    }

    /// A differing range `[at, at + now.len())` of a list's reads at its
    /// submission: `runs` its first runs of differing bytes (offsets from
    /// `at`), `more` the others, `now` title memory over it. Its number,
    /// unless [`FOLLOW_MOST`] are followed already.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        at: usize,
        now: &[u8],
        part: &'static str,
        asker: Asker,
        sent: Sent,
        runs: &[(usize, usize)],
        more: u32,
        said: bool,
    ) -> Option<u64> {
        if self.ranges.len() >= FOLLOW_MOST {
            UNFOLLOWED.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let id = self.next;
        self.next += 1;
        let place = self.ranges.len() as u32;
        let index = &mut self.index;
        let runs = runs
            .iter()
            .enumerate()
            .map(|(k, &(from, to))| {
                let n = SAMPLE.min(now.len() - from);
                let mut sample = [0; SAMPLE];
                sample[..n].copy_from_slice(&now[from..from + n]);
                index.push((at + from, place, k as u8));
                Run { from: at + from, to: at + to, now: sample, n: n as u8, stated: None }
            })
            .collect();
        self.sorted = false;
        self.ranges.push(Followed {
            id,
            said,
            at,
            len: now.len(),
            part,
            asker,
            sent,
            flip: FLIPS.load(Ordering::Relaxed),
            runs,
            more,
        });
        Some(id)
    }

    /// An announcement `event` of `[from, to)` was queued, its bytes now in
    /// `model` (the heap's from `start`): each followed run whose first
    /// byte it covers and that nothing stated yet is stated by it.
    fn stated(&mut self, from: usize, to: usize, event: Event, model: &[u8], start: usize) {
        if self.index.is_empty() {
            return;
        }
        if !self.sorted {
            self.index.sort_unstable_by_key(|r| r.0);
            self.sorted = true;
        }
        let Follow { ranges, index, .. } = self;
        let (flips, finished) = (FLIPS.load(Ordering::Relaxed), crate::host::finished());
        let first = index.partition_point(|r| r.0 < from);
        for &(at, place, k) in index[first..].iter().take_while(|r| r.0 < to) {
            let range = &mut ranges[place as usize];
            let run = &mut range.runs[usize::from(k)];
            if run.stated.is_some() {
                continue;
            }
            let n = usize::from(run.n).min(to - at);
            run.stated = Some(Stated {
                event,
                landed: finished >= range.sent.number,
                flips: flips.saturating_sub(range.flip),
                same: model[at - start..at - start + n] == run.now[..n],
            });
        }
    }

    /// Flip `now` ([`FLIPS`]): the ranges whose runs are all stated, or
    /// whose [`FOLLOW_FLIPS`] flips have passed, are settled and counted;
    /// the lines of those said in full come back.
    fn flipped(&mut self, now: u64) -> Vec<String> {
        let mut lines = Vec::new();
        let before = self.ranges.len();
        let mut settled = SETTLED.lock().unwrap_or_else(|e| e.into_inner());
        self.ranges.retain(|r| {
            if now < r.flip + FOLLOW_FLIPS && r.runs.iter().any(|run| run.stated.is_none()) {
                return true;
            }
            let key = (r.part, r.flip > r.sent.recorded, r.sent.held);
            let at = match settled.iter().position(|(k, _)| *k == key) {
                Some(at) => at,
                None => {
                    settled.push((key, [0; OUTCOMES]));
                    settled.len() - 1
                }
            };
            settled[at].1[outcome(r.runs.first().and_then(|run| run.stated))] += 1;
            if r.said {
                lines.push(r.line());
            }
            false
        });
        if self.ranges.len() != before {
            self.index.clear();
            for (place, r) in self.ranges.iter().enumerate() {
                for (k, run) in r.runs.iter().enumerate() {
                    self.index.push((run.from, place as u32, k as u8));
                }
            }
            self.sorted = false;
        }
        lines
    }
}

/// The ranges a list being submitted reads in the fed heap (the first
/// address, the bytes, who asked), outside the card's own: title memory now
/// against the model, under the feed's lock (every announcement so far is
/// in the model, and its copy goes ahead of the submission). A range that
/// differs is counted by its reader ([`ReaderKey`]), followed ([`Follow`]),
/// and the first [`reads::SAID_MOST`] apart ones of each part since the
/// last report are said with
/// the list's submission, the runs of differing bytes, and sixteen bytes of
/// both from the first that differs.
#[cfg(feature = "diagnostics")]
fn compare(ranges: &[(u64, u64, Asker)], sent: Sent) {
    let add = |at: usize, n: u64| {
        READS[at].fetch_add(n, Ordering::Relaxed);
    };
    let mut feed = feed();
    let Feed { heap, model, follow, cards_own, regions, .. } = &mut *feed;
    let (Some(heap), Some(model)) = (heap.as_ref(), model.as_ref()) else { return };
    let transient = (TRANSIENT[0].load(Ordering::Relaxed) as usize, TRANSIENT[1].load(Ordering::Relaxed) as usize);
    let late = FLIPS.load(Ordering::Relaxed).saturating_sub(sent.recorded);
    let mut now: Vec<u8> = Vec::new();
    for &(address, len, asker) in ranges {
        let (from, to) = ((address as usize).max(heap.start), (address.saturating_add(len) as usize).min(heap.end));
        if from >= to {
            continue;
        }
        let pieces = outside(from, to, cards_own.as_slice());
        if pieces.iter().map(|&(a, b)| b - a).sum::<usize>() < to - from {
            add(reads::OWN, 1);
        }
        for (a, b) in pieces {
            now.resize(b - a, 0);
            if !crate::safecopy::copy_known(a as *const u8, now.as_mut_ptr(), b - a) && !crate::host::read_title(a as *const u8, &mut now) {
                add(reads::UNREAD, 1);
                continue;
            }
            add(reads::RANGES, 1);
            add(reads::BYTES, (b - a) as u64);
            let went = &model[a - heap.start..b - heap.start];
            if now.as_slice() == went {
                continue;
            }
            // The differing bytes, and their runs (offsets from `a`): the
            // first [`RUNS`] kept, the others counted.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            let (mut differing, mut more, mut end, mut kept) = (0u64, 0u32, None::<usize>, false);
            for (i, _) in now.iter().zip(went).enumerate().filter(|(_, (x, y))| x != y) {
                differing += 1;
                if end.is_some_and(|e| i < e + RUN_GAP) {
                    if kept && let Some(run) = runs.last_mut() {
                        run.1 = i + 1;
                    }
                } else {
                    kept = runs.len() < RUNS;
                    if kept {
                        runs.push((i, i + 1));
                    } else {
                        more += 1;
                    }
                }
                end = Some(i + 1);
            }
            let first = runs.first().map_or(0, |r| r.0);
            let in_transient = (transient.0..transient.1).contains(&a);
            let part = if in_transient {
                "the transient pool"
            } else {
                regions.iter().find(|r| (r.from..r.to).contains(&a)).map_or("elsewhere in the heap", |r| r.name)
            };
            add(reads::DIFFER, 1);
            add(reads::DIFFER_BYTES, differing);
            add(reads::DIFFER_TRANSIENT, u64::from(in_transient));
            {
                let key = (asker, part, sent.queue, sent.held, late > 0);
                let mut by = READS_BY.lock().unwrap_or_else(|e| e.into_inner());
                match by.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, n)) => {
                        n.0 += 1;
                        n.1 += differing;
                    }
                    None => by.push((key, (1, differing))),
                }
            }
            let said = say(a, b, part);
            let id = follow.add(a, &now, part, asker, sent, &runs, more, said);
            if said {
                let hex = |bytes: &[u8]| bytes[first..bytes.len().min(first + 16)].iter().map(|b| format!("{b:02x}")).collect::<String>();
                let places: Vec<String> = runs.iter().map(|&(x, y)| format!("+{x:#x} ({} bytes)", y - x)).collect();
                tracing::warn!(
                    "the fed graphics heap at a list's submission (frame {}, submission {} to the {} queue{}, {late} flips after \
                     its binds were recorded): the {:#x} bytes at {a:#x} in {part} that a {} of {} reads differ from what \
                     went up in {differing} bytes, in {} runs (bytes under {RUN_GAP} apart are one run), the first {}; at \
                     +{first:#x}: went up {}, there now {}; the ask was {len:#x} bytes at {address:#x}; {}",
                    crate::frame::current(),
                    sent.number,
                    queue_words(sent.queue),
                    if sent.held { ", a part held behind a wait and released" } else { "" },
                    b - a,
                    asker.0,
                    program_words(asker.1),
                    runs.len() + more as usize,
                    places.join(", "),
                    hex(went),
                    hex(&now),
                    match id {
                        Some(id) => format!("followed as range {id}"),
                        None => format!("not followed ({FOLLOW_MOST} are)"),
                    },
                );
            }
        }
    }
}

/// A host queue's name for the check's lines.
#[cfg(feature = "diagnostics")]
fn queue_words(queue: usize) -> &'static str {
    if queue == usize::MAX { "unknown" } else { crate::queues::name(queue) }
}

/// The diagnostics report's lines of the check ([`CHECKED`], [`READS`],
/// [`SETTLED`]), per frame.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if !check_on() {
        return;
    }
    let [flips, bytes, pages, own] = CHECKED.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "the fed graphics heap's check per frame: {flips:.2} flips checked, {bytes:.0} bytes of title memory differing \
         from what went up, in {pages:.1} pages of 4 KiB, {own:.0} of the bytes in the card's own ranges"
    );
    let r = READS.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    let mut by = std::mem::take(&mut *READS_BY.lock().unwrap_or_else(|e| e.into_inner()));
    by.sort_unstable_by_key(|&(_, (ranges, _))| std::cmp::Reverse(ranges));
    let (named, rest) = by.split_at(by.len().min(reads::READERS_SAID));
    let mut readers: Vec<String> = named
        .iter()
        .map(|&(((who, program), part, queue, held, late), (ranges, bytes))| {
            format!(
                "a {who} of {} in {part}, {} queue{}{}: {ranges} ({bytes} bytes)",
                program_words(program),
                queue_words(queue),
                if held { ", released parts" } else { "" },
                if late { ", submitted after a flip since their recording" } else { "" },
            )
        })
        .collect();
    if !rest.is_empty() {
        readers.push(format!(
            "{} other readers: {} ({} bytes)",
            rest.len(),
            rest.iter().map(|(_, (n, _))| n).sum::<u64>(),
            rest.iter().map(|(_, (_, b))| b).sum::<u64>()
        ));
    }
    tracing::debug!(
        "the fed graphics heap's reads at lists' submissions per frame: {:.1} ranges ({:.2} MB) of binds compared with \
         what went up, {:.2} differing ({:.1} bytes), {:.2} of them in the transient pool; not compared: {:.1} asks with \
         no size, {:.1} of what the card writes or of a whole copy, {:.1} wider than {} bytes, {:.2} ranges cut for the \
         card's own memory, {:.2} not readable; differing since the last line, by reader (ranges, not per frame): [{}]; \
         said in full since the start {} (at most {} apart ones of each part between two lines)",
        r[reads::RANGES],
        r[reads::BYTES] / 1e6,
        r[reads::DIFFER],
        r[reads::DIFFER_BYTES],
        r[reads::DIFFER_TRANSIENT],
        r[reads::NO_SIZE],
        r[reads::KIND],
        r[reads::WIDE],
        reads::WIDEST,
        r[reads::OWN],
        r[reads::UNREAD],
        readers.join(", "),
        READS_SAID.lock().unwrap_or_else(|e| e.into_inner()).0.len(),
        reads::SAID_MOST,
    );
    READS_SAID.lock().unwrap_or_else(|e| e.into_inner()).1.clear();
    let settled = std::mem::take(&mut *SETTLED.lock().unwrap_or_else(|e| e.into_inner()));
    let settled: Vec<String> = settled
        .iter()
        .map(|&((part, late, held), n)| {
            format!(
                "{part}, lists submitted {}{}: before their flights landed {}/{}, after and before the next flip {}/{}, by \
                 flip {FOLLOW_FLIPS} {}/{}, not stated {}",
                if late { "after a flip since their recording" } else { "in the frame they were recorded in" },
                if held { ", released parts" } else { "" },
                n[0],
                n[1],
                n[2],
                n[3],
                n[4],
                n[5],
                n[6],
            )
        })
        .collect();
    tracing::debug!(
        "the fed graphics heap's differing ranges settled since the last line (ranges, not per frame), by the first \
         announcement after the submission that covered the first byte of their first run of differing bytes, the \
         same/other bytes as title memory held there at the submission: [{}]; {} differing ranges not followed",
        settled.join("; "),
        UNFOLLOWED.swap(0, Ordering::Relaxed),
    );
}

/// For the frame line, when the heap is fed: per frame, the copies queued
/// and their megabytes by [`Event`], the ranges refused and dropped, and
/// the microseconds announcements held the feed's lock. (What the copy
/// queue was sent, and the submissions put behind it: `crate::host`
/// `copy_line`.)
pub(crate) fn line(frames: f64) {
    let c: [u64; 2 * EVENTS + 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    if !made() {
        return;
    }
    let n = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / 1e6 / frames;
    let e = |event: Event| (n(c[2 * event as usize]), mb(c[2 * event as usize + 1]));
    let [w, f, r, k, t, m, p, i, l] = [
        Event::WriteBack,
        Event::Flip,
        Event::TransientRelease,
        Event::TransientKick,
        Event::TransientRetired,
        Event::Material,
        Event::RecordPool,
        Event::InstanceLists,
        Event::Layer,
    ]
    .map(e);
    tracing::info!(
        "the fed graphics heap per frame: copies queued (MB) at cache write-backs {:.1} ({:.2}), the frame heaps' flip \
         {:.1} ({:.2}), transient releases {:.1} ({:.2}), transient kicks {:.1} ({:.2}), retired transient pages still held at an \
         enqueue {:.1} ({:.2}), the material constants {:.1} \
         ({:.2}), the record pool {:.1} ({:.2}), views' instance lists {:.1} ({:.2}), writes of ours {:.1} ({:.2}); ranges refused in the card's own \
         memory {:.2} ({:.3} MB), dropped before \
         the card buffer was made {:.2} ({:.3} MB); the feed's lock held by announcements {:.0} microseconds; reads of \
         title memory that faulted {:.2}",
        w.0,
        w.1,
        f.0,
        f.1,
        r.0,
        r.1,
        k.0,
        k.1,
        t.0,
        t.1,
        m.0,
        m.1,
        p.0,
        p.1,
        i.0,
        i.1,
        l.0,
        l.1,
        n(c[REFUSED]),
        mb(c[REFUSED + 1]),
        n(c[DROPPED]),
        mb(c[DROPPED + 1]),
        n(c[HELD_US]),
        n(c[FAULTED]),
    );
    lie_line(frames);
}

/// How the copies of the sends since the last line lie in the card buffer
/// ([`lie`]): sends, their copies; of the copies, sorted by where they go
/// in their send and each held against the furthest byte those before it
/// reach, those that begin before it, at it (and of these, those whose
/// upload piece also begins where that copy's ends), within [`LIE_NEAR`]
/// bytes behind it and those bytes, within [`LIE_CLOSE`] and those bytes,
/// and further.
static LIE: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
const LIE_NEAR: u64 = 64;
const LIE_CLOSE: u64 = 4096;

/// Counts how the copies of one send lie in the card buffer ([`LIE`]), for
/// what fewer and larger copies could be: copies that touch are one copy
/// if their upload pieces touch as well; copies with a gap between are one
/// only by a copy that writes the gap too.
fn lie(queued: &[Queued]) {
    let mut order: Vec<&Queued> = queued.iter().collect();
    order.sort_unstable_by_key(|q| q.at);
    let mut counts = [0u64; 10];
    (counts[0], counts[1]) = (1, order.len() as u64);
    // The copy before that reaches furthest.
    let mut reach: Option<&Queued> = None;
    for q in order {
        if let Some(r) = reach {
            let end = r.at + r.len;
            match q.at.checked_sub(end) {
                None => counts[2] += 1,
                Some(0) => {
                    counts[3] += 1;
                    counts[4] += u64::from(q.buffer == r.buffer && q.offset == r.offset + r.len);
                }
                Some(gap) if gap <= LIE_NEAR => (counts[5], counts[6]) = (counts[5] + 1, counts[6] + gap),
                Some(gap) if gap <= LIE_CLOSE => (counts[7], counts[8]) = (counts[7] + 1, counts[8] + gap),
                Some(_) => counts[9] += 1,
            }
            if q.at + q.len <= end {
                continue;
            }
        }
        reach = Some(q);
    }
    for (sum, n) in LIE.iter().zip(counts) {
        sum.fetch_add(n, Ordering::Relaxed);
    }
}

/// Behind [`line`], where sends were counted ([`lie`]).
fn lie_line(frames: f64) {
    let c = LIE.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    if c[0] == 0.0 {
        return;
    }
    tracing::info!(
        "the fed graphics heap's copies by where they lie (LARP_CARD_TIMES), per frame: {:.1} sends of {:.1} copies; sorted by where they go in their send, each against the furthest byte those before it reach: {:.1} begin          before it, {:.1} at it ({:.1} of them with their upload pieces touching too), {:.1} within {LIE_NEAR} bytes          behind it ({:.0} bytes between), {:.1} within {LIE_CLOSE} ({:.1} KB between), {:.1} further; the first of          each send and those further make {:.1} blocks",
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
        c[7],
        c[8] / 1e3,
        c[9],
        c[0] + c[9],
    );
}

/// Whether copies wait for a submission ([`send`]).
pub(crate) fn queued() -> bool {
    QUEUED.load(Ordering::Acquire)
}

/// Invokes `on_taken(arena)` once per original staging cut represented by
/// `queued` (accounting for coalesced [`Queued::pieces`]).
fn take_queued_pieces<T>(
    queued: impl IntoIterator<Item = T>,
    mut arena_and_pieces: impl FnMut(T) -> (Option<usize>, u32),
    mut on_taken: impl FnMut(Option<usize>),
) {
    for q in queued {
        let (arena, pieces) = arena_and_pieces(q);
        for _ in 0..pieces {
            on_taken(arena);
        }
    }
}

/// Drains queued fed-heap copies for submission `number` so `Host::submit`
/// can batch them with disjoint `small_send` copies in one `copy_send` call.
pub(crate) fn take_for_send(number: u64) -> Option<(Vec<Queued>, ID3D12Resource, Option<Recorded>)> {
    let mut sender = sender();
    // Writes left without upload memory last time go before anything after them.
    if !sender.assemble() {
        return None;
    }
    let (buffer, recorded, paged) = {
        let mut feed = feed();
        // (Under the feed's lock: an announcement after this puts it up again.)
        QUEUED.store(false, Ordering::Release);
        BYTES_WAITING.store(0, Ordering::Relaxed);
        let start = feed.start();
        sender.exchange(&mut feed, start);
        {
            let Feed { staging, late, .. } = &mut *feed;
            // Those of before whose threads are done now: this submission is after theirs.
            late.retain(|(turns, arenas)| {
                let done = turns.iter().all(taken_all);
                if done {
                    arenas.iter().for_each(|&arena| staging.taken(arena, number));
                }
                !done
            });
            let unfinished = sender.unfinished();
            let its = sender.ready.iter().filter(|(_, feeds)| *feeds);
            if unfinished.is_empty() {
                take_queued_pieces(its, |(q, _)| (q.arena, q.pieces), |arena| staging.taken(arena, number));
            } else {
                let mut arenas = Vec::new();
                take_queued_pieces(its, |(q, _)| (q.arena, q.pieces), |arena| arenas.extend(arena.map(Some)));
                if !arenas.is_empty() {
                    late.push((unfinished, arenas));
                }
            }
        }
        feed.rec_off = false;
        let to = feed.heap.as_ref().map(|h| h.shadow.buffer.clone());
        let recorded = feed.rec.take().map(|rec| close(rec, to.as_ref()));
        // The window's pages, taken by this submission (once each).
        let pages = std::mem::take(&mut feed.pages);
        let spans = std::mem::take(&mut feed.spans);
        for page in pages.values() {
            feed.staging.taken(page.arena, number);
        }
        let heap = feed.heap.as_ref()?;
        let paged = (!spans.is_empty()).then(|| (pages, spans, heap.start, feed.cards_own.clone()));
        (heap.shadow.buffer.clone(), recorded, paged)
    };
    if !sender.assemble() {
        // Small writes still buffered (no upload memory) keep the flag up.
        QUEUED.store(true, Ordering::Release);
    }
    let mut queued: Vec<Queued> = Vec::with_capacity(sender.ready.len());
    {
        let Sender { staging, ready, .. } = &mut *sender;
        let its = ready.iter().filter(|(_, feeds)| !*feeds);
        take_queued_pieces(its, |(q, _)| (q.arena, q.pieces), |arena| staging.taken(arena, number));
        queued.extend(ready.drain(..).map(|(q, _)| q));
    }
    drop(sender);
    // The pages' clusters, one copy each, after the ranges queued before
    // the pages (none but at the first fill's window).
    if let Some((pages, spans, start, cards_own)) = paged {
        let clustering = std::time::Instant::now();
        let ranges = spans.len() as u64;
        let before = queued.len();
        clusters(&pages, spans, start, &cards_own, &mut queued);
        PAGE_COUNTS[0].fetch_add(clustering.elapsed().as_micros() as u64, Ordering::Relaxed);
        PAGE_COUNTS[1].fetch_add(ranges, Ordering::Relaxed);
        PAGE_COUNTS[2].fetch_add((queued.len() - before) as u64, Ordering::Relaxed);
        PAGE_COUNTS[3].fetch_add(pages.len() as u64, Ordering::Relaxed);
    }
    if queued.is_empty() && recorded.is_none() {
        return None;
    }
    if crate::cardzones::times() {
        lie(&queued);
    }
    Some((queued, buffer, recorded))
}

/// The window's ranges in its pages as copies into `queued`: sorted, those
/// of a page that meet, cover each other or lie within [`GAP_MOST`] of each
/// other are one copy, the bytes between them taken from title memory now
/// (never across the card's own ranges, which no copy writes). The pages
/// are this submission's alone by now: no announcement writes them.
fn clusters(
    pages: &std::collections::BTreeMap<u64, Page>,
    mut spans: Vec<(u64, u64)>,
    start: usize,
    cards_own: &[(usize, usize)],
    queued: &mut Vec<Queued>,
) {
    spans.sort_unstable();
    let mut gap_bytes = 0u64;
    let mut i = 0;
    while i < spans.len() {
        let (a, mut e) = spans[i];
        let n = a / PAGE;
        let page = &pages[&n];
        i += 1;
        while let Some(&(na, ne)) = spans.get(i) {
            if na / PAGE != n {
                break;
            }
            if na > e {
                let (gap_from, gap_to) = (start + e as usize, start + na as usize);
                if na - e > GAP_MOST || !gap_readable(gap_from, gap_to) || touches_own(gap_from, gap_to, cards_own) {
                    break;
                }
                // SAFETY: inside the page's mapped upload memory.
                take(gap_from, unsafe { page.data.add((e - n * PAGE) as usize) }, gap_to - gap_from);
                gap_bytes += (gap_to - gap_from) as u64;
            }
            e = e.max(ne);
            i += 1;
        }
        queued.push(Queued {
            buffer: page.buffer.clone(),
            offset: page.offset + (a - n * PAGE),
            arena: page.arena,
            at: a,
            len: e - a,
            recorded: false,
            // The pages' staging is taken once per page ([`take_for_send`]).
            pieces: 0,
        });
    }
    PAGE_COUNTS[4].fetch_add(gap_bytes, Ordering::Relaxed);
}

/// Whether the title memory `[from, to)` between two ranges announced in
/// this window lies in the 4 KB pages of those ranges' last and first
/// bytes alone: pages the announcements just read. A gap reaching into a
/// page of its own may reach memory the title gave back (a transient page
/// released, a pool's unused tail), whose read faults and goes through the
/// exception handlers and the kernel, some 10-20 us each.
fn gap_readable(from: usize, to: usize) -> bool {
    const OS_PAGE: usize = 4096;
    let (left, right) = ((from - 1) / OS_PAGE, to / OS_PAGE);
    let (first, last) = (from / OS_PAGE, (to - 1) / OS_PAGE);
    last - first <= 1 && (first == left || first == right) && (last == left || last == right)
}

/// Whether `[from, to)` meets one of the card's own ranges (sorted, apart),
/// which no copy writes.
fn touches_own(from: usize, to: usize, cards_own: &[(usize, usize)]) -> bool {
    cards_own.iter().any(|&(a, b)| a < to && b > from)
}

/// The feed's list closed for a submission, its held-back copy recorded
/// (under the feed's lock: nothing records on it after).
fn close(mut rec: Rec, to: Option<&ID3D12Resource>) -> Recorded {
    if let Some(to) = to {
        rec.flush(to);
    }
    // SAFETY: an open list of the feed's.
    if let Err(e) = unsafe { rec.small.1.Close() } {
        crate::host::fail(format_args!("the fed heap's copy list could not be closed ({e})"));
    }
    Recorded { small: rec.small, copies: rec.copies, bytes: rec.bytes }
}

/// Ahead of host submission `number`'s lists: every copy queued so far goes
/// to the copy queue (`Host::copy_send`), in the order queued, the staging
/// pieces taken by `number`. The submission's queue goes behind them where
/// its lists are sent (`Host::behind_copies`).
pub(crate) fn send(host: &crate::host::Host, number: u64) {
    send_as(host, number, false);
}

/// Upload buffers of their own of copies sent early ([`send_early`]): kept
/// until the next submission has started ([`retire_early`]), which runs
/// behind those copies. Retired at the early send, they would wait only
/// for the submissions started then, which do not wait for the copy queue.
static EARLY_OWN: Mutex<Vec<ID3D12Resource>> = Mutex::new(Vec::new());

/// [`send`] between submissions, for `number`, the next to start
/// (`crate::host::Host::early_heap_send`).
pub(crate) fn send_early(host: &crate::host::Host, number: u64) {
    send_as(host, number, true);
}

/// Called by a submission once it has started (its number taken): the
/// buffers of copies sent early go with it ([`EARLY_OWN`]).
pub(crate) fn retire_early() {
    let own = std::mem::take(&mut *EARLY_OWN.lock().unwrap_or_else(|e| e.into_inner()));
    for buffer in own {
        crate::host::retire(buffer);
    }
}

fn send_as(host: &crate::host::Host, number: u64, early: bool) {
    let Some((queued, buffer, recorded)) = take_for_send(number) else { return };
    // The copies recorded as they were queued first: those not recorded
    // were queued after them ([`Feed::record`]).
    if let Some(recorded) = recorded {
        host.feed_list_send(number, recorded);
    }
    let copies: Vec<CopyUp> = queued
        .iter()
        .filter(|q| !q.recorded)
        .map(|q| CopyUp {
            class: CopyClass::Heap,
            to: buffer.clone(),
            from: q.buffer.clone(),
            offset: q.offset,
            at: q.at,
            len: q.len,
        })
        .collect();
    host.copy_send(number, &copies);
    // A buffer of its own is kept until this submission has finished (its
    // queue ran behind the copy); an arena's piece by its arena.
    for q in queued {
        if q.arena.is_none() {
            if early {
                EARLY_OWN.lock().unwrap_or_else(|e| e.into_inner()).push(q.buffer);
            } else {
                crate::host::retire(q.buffer);
            }
        }
    }
}

#[cfg(test)]
mod page_gap_tests {
    use super::{gap_readable, touches_own};

    #[test]
    fn gaps_inside_the_neighbours_pages_are_readable() {
        // Inside one page.
        assert!(gap_readable(0x1010, 0x1200));
        // Across the boundary of the two neighbours' pages.
        assert!(gap_readable(0x1f00, 0x2100));
        // Starting at a page boundary: the left neighbour's last byte is in
        // the page before, the gap's first page is the right one's.
        assert!(gap_readable(0x2000, 0x2100));
        // A page of its own between them.
        assert!(!gap_readable(0x1f00, 0x3100));
        // Ending at a boundary with the right neighbour in the next page,
        // the gap in a page neither neighbour reads.
        assert!(!gap_readable(0x2000, 0x3000));
    }

    #[test]
    fn card_own_ranges_are_met() {
        let own = [(0x100, 0x200), (0x400, 0x500)];
        assert!(touches_own(0x150, 0x160, &own));
        assert!(touches_own(0x1f0, 0x300, &own));
        assert!(!touches_own(0x200, 0x400, &own));
    }
}

#[cfg(test)]
mod coalesce_tests {
    use super::*;

    #[test]
    fn coalesces_overlapping_touching_and_nearby_outside_cards_own() {
        let heap_start = 0x1000_0000usize;
        let cards_own = vec![(heap_start + 500, heap_start + 600)];
        let mut writes = vec![
            SmallWrite { at: 0, scratch_off: 0, len: 64 },
            // Overlaps first write (later scratch_off wins)
            SmallWrite { at: 32, scratch_off: 64, len: 64 },
            // Gap of 128 bytes (<= 512, outside cards_own) -> merges
            SmallWrite { at: 224, scratch_off: 128, len: 64 },
            // Gap crosses cards_own [500, 600) -> MUST NOT merge
            SmallWrite { at: 620, scratch_off: 192, len: 32 },
            // Touching [620, 652) -> merges
            SmallWrite { at: 652, scratch_off: 224, len: 32 },
            // Gap > 512, both sides in one page -> merges with the one before
            SmallWrite { at: 2000, scratch_off: 256, len: 16 },
            // Gap over a page of its own -> separate block
            SmallWrite { at: 9000, scratch_off: 272, len: 16 },
        ];
        let mut blocks = Vec::new();
        coalesce_spans_into(&mut writes, heap_start, &cards_own, 512, MAX_SPAN_BYTES, MAX_BRIDGED_GAP_BYTES, &mut blocks);
        assert_eq!(blocks.len(), 3);
        assert_eq!((blocks[0].start, blocks[0].end, blocks[0].has_overlap), (0, 288, true));
        assert_eq!(
            writes[blocks[0].first..blocks[0].first + blocks[0].count]
                .iter()
                .map(|w| w.scratch_off)
                .collect::<Vec<_>>(),
            vec![0, 64, 128]
        );
        assert_eq!((blocks[1].start, blocks[1].end, blocks[1].has_overlap), (620, 2016, false));
        assert_eq!(
            writes[blocks[1].first..blocks[1].first + blocks[1].count]
                .iter()
                .map(|w| w.scratch_off)
                .collect::<Vec<_>>(),
            vec![192, 224, 256]
        );
        assert_eq!((blocks[2].start, blocks[2].end, blocks[2].has_overlap), (9000, 9016, false));
    }

    #[test]
    fn assemble_block_replays_snapshots_chronologically_and_bridges_gaps() {
        let heap_start = 0x2000_0000usize;
        // Simulated CPU title memory (mutated after snapshots to prove snapshot isolation).
        let mut title_mem = vec![0xAAu8; 64];
        // cards_own covers [40, 48): must never be bridged or read.
        let cards_own = vec![(heap_start + 40, heap_start + 48)];
        let mut scratch = Vec::new();
        let mut push_write = |at: u64, bytes: &[u8]| -> SmallWrite {
            let off = scratch.len() as u32;
            scratch.extend_from_slice(bytes);
            SmallWrite { at, scratch_off: off, len: bytes.len() as u32 }
        };
        // 0: [0..8) = 0x11
        let w0 = push_write(0, &[0x11; 8]);
        // 1: [4..12) = 0x22 (overlaps w0 on [4..8), must win)
        let w1 = push_write(4, &[0x22; 8]);
        // gap [12..20) in CPU title_mem = 0x77 (outside cards_own)
        title_mem[12..20].fill(0x77);
        // 2: [20..28) = 0x33
        let w2 = push_write(20, &[0x33; 8]);
        // 3: late write landing inside the gap [14..18) = 0x44 (must override gap read!)
        let w3 = push_write(14, &[0x44; 4]);
        // Touching write [28..32) = 0x55
        let w4 = push_write(28, &[0x55; 4]);
        // Separate write after cards_own [50..54) = 0x66
        let w5 = push_write(50, &[0x66; 4]);

        // Mutate title_mem at snapshotted offsets to prove snapshots (not live memory) win.
        title_mem[0..12].fill(0xEE);
        title_mem[14..18].fill(0xEE);
        title_mem[20..32].fill(0xEE);

        let mut writes = vec![w0, w1, w2, w3, w4, w5];
        let mut blocks = Vec::new();
        coalesce_spans_into(&mut writes, heap_start, &cards_own, 64, MAX_SPAN_BYTES, MAX_BRIDGED_GAP_BYTES, &mut blocks);
        assert_eq!(blocks.len(), 2, "cards_own must split the two blocks");
        assert_eq!((blocks[0].start, blocks[0].end), (0, 32));
        assert_eq!((blocks[1].start, blocks[1].end), (50, 54));

        let mut out = Vec::new();
        let mut gap_reads = Vec::new();
        let group = &mut writes[blocks[0].first..blocks[0].first + blocks[0].count];
        assemble_block(blocks[0].start, blocks[0].end, group, &scratch, &mut out, |at, dst| {
            gap_reads.push((at, at + dst.len() as u64));
            dst.copy_from_slice(&title_mem[at as usize..at as usize + dst.len()]);
        });
        // Only uncovered gaps [12..14) and [18..20) are read from title_mem (never [40..48)).
        assert_eq!(gap_reads, vec![(12, 14), (18, 20)]);
        let mut expected = Vec::new();
        expected.extend_from_slice(&[0x11; 4]); // [0..4)
        expected.extend_from_slice(&[0x22; 8]); // [4..12) w1 overwrote w0 on [4..8)
        expected.extend_from_slice(&[0x77; 2]); // [12..14) bridged gap from title_mem
        expected.extend_from_slice(&[0x44; 4]); // [14..18) w3 snapshot wins over title_mem
        expected.extend_from_slice(&[0x77; 2]); // [18..20) bridged gap from title_mem
        expected.extend_from_slice(&[0x33; 8]); // [20..28) w2
        expected.extend_from_slice(&[0x55; 4]); // [28..32) w4 touching
        assert_eq!(out, expected);
    }

    #[test]
    fn caps_coalesced_span_and_total_bridged_gap_budget() {
        let heap_start = 0x3000_0000usize;
        // 2,000 sparse 1-byte writes separated by COALESCE_GAP (512 B):
        // without caps this would amplify 2 KiB of scratch into a ~1 MiB single span!
        let mut writes: Vec<SmallWrite> = (0..2000u32)
            .map(|i| SmallWrite { at: u64::from(i) * (COALESCE_GAP + 1), scratch_off: i, len: 1 })
            .collect();
        let max_span = 64 << 10;
        let max_total_gap = 128 << 10;
        let mut blocks = Vec::new();
        coalesce_spans_into(&mut writes, heap_start, &[], COALESCE_GAP, max_span, max_total_gap, &mut blocks);
        let mut total_gap = 0u64;
        for b in &blocks {
            assert!(b.end - b.start <= max_span, "span {} exceeded cap {}", b.end - b.start, max_span);
            let group = &writes[b.first..b.first + b.count];
            let payload: u64 = group.iter().map(|w| u64::from(w.len)).sum();
            total_gap += (b.end - b.start).saturating_sub(payload);
        }
        assert!(total_gap <= max_total_gap, "total bridged gap {total_gap} exceeded budget {max_total_gap}");
        assert!(blocks.len() > 2, "sparse writes must split once span/gap caps are hit");
    }

    #[test]
    fn pending_metadata_cap_bounds_sparse_one_byte_writes() {
        // The predicate `queue()` uses: the count cap flips exactly at
        // `MAX_PENDING_WRITES`, the scratch cap still bounds payload bytes.
        assert!(!pending_over_cap(MAX_PENDING_WRITES - 1, 0, 1));
        assert!(pending_over_cap(MAX_PENDING_WRITES, 0, 1));
        assert!(!pending_over_cap(0, SCRATCH_CAP - 1, 1));
        assert!(pending_over_cap(0, SCRATCH_CAP, 1));

        // Adversarial feed: 1-byte writes over two pages apart (a gap past PAGE_GAP),
        // so none merge and each one needs its own `CoalescedBlock`. 16,384
        // writes is two full cap windows plus change.
        let step = 2 * PAGE_GAP + 2;
        let mut pending: Vec<SmallWrite> = Vec::new();
        let mut scratch: Vec<u8> = Vec::new();
        let mut peak_writes = 0usize;
        let mut peak_metadata = 0usize;
        let mut flushes = 0usize;
        for i in 0..(MAX_PENDING_WRITES as u64 * 2) {
            if pending_over_cap(pending.len(), scratch.len(), 1) {
                // What `flush_pending` plans before handing blocks to staging.
                let mut blocks = Vec::new();
                coalesce_spans_into(
                    &mut pending,
                    0,
                    &[],
                    COALESCE_GAP,
                    MAX_SPAN_BYTES,
                    MAX_BRIDGED_GAP_BYTES,
                    &mut blocks,
                );
                assert_eq!(blocks.len(), pending.len(), "sparse writes must not merge");
                let retained = pending.len() * std::mem::size_of::<SmallWrite>()
                    + blocks.len() * std::mem::size_of::<CoalescedBlock>();
                assert!(retained <= 1 << 20, "flush metadata {retained} B over 1 MiB");
                pending.clear();
                scratch.clear();
                flushes += 1;
            }
            let off = scratch.len() as u32;
            scratch.push(0);
            pending.push(SmallWrite { at: i * step, scratch_off: off, len: 1 });
            peak_writes = peak_writes.max(pending.len());
            assert!(pending.len() <= MAX_PENDING_WRITES, "buffered {} writes over the cap", pending.len());
            // Worst-case plan for this buffered state: one block per write.
            let metadata = pending.len()
                * (std::mem::size_of::<SmallWrite>() + std::mem::size_of::<CoalescedBlock>());
            peak_metadata = peak_metadata.max(metadata);
            assert!(metadata <= 1 << 20, "buffered metadata {metadata} B over 1 MiB");
        }
        assert_eq!(peak_writes, MAX_PENDING_WRITES, "the cap must actually be reached");
        assert_eq!(flushes, 1, "two cap windows need exactly one early flush");
        assert_eq!(
            peak_metadata,
            MAX_PENDING_WRITES
                * (std::mem::size_of::<SmallWrite>() + std::mem::size_of::<CoalescedBlock>())
        );
        assert_eq!(peak_metadata, 458_752, "x64 metadata budget changed");
    }

    #[test]
    fn retry_after_partial_flush_preserves_chronological_order() {
        let heap_start = 0x4000_0000usize;
        let mut scratch = Vec::new();
        let mut pending = Vec::new();
        let push = |pending: &mut Vec<SmallWrite>, scratch: &mut Vec<u8>, at: u64, bytes: &[u8]| {
            let off = scratch.len() as u32;
            scratch.extend_from_slice(bytes);
            pending.push(SmallWrite { at, scratch_off: off, len: bytes.len() as u32 });
        };
        // 3 early blocks that will "flush" before Err(want)
        push(&mut pending, &mut scratch, 0, &[0x01; 16]);
        push(&mut pending, &mut scratch, 2000, &[0x02; 16]);
        push(&mut pending, &mut scratch, 4000, &[0x03; 16]);
        // 2 later blocks that stay pending after Err(want)
        push(&mut pending, &mut scratch, 10_000, &[0xAA; 16]);
        push(&mut pending, &mut scratch, 20_000, &[0xBB; 16]);

        let mut blocks = Vec::new();
        coalesce_spans_into(&mut pending, heap_start, &[], 0, MAX_SPAN_BYTES, MAX_BRIDGED_GAP_BYTES, &mut blocks);
        assert_eq!(blocks.len(), 5);
        // Simulate Err(want) on block index 3: keep remaining tail [3..].
        retain_unflushed_writes(&mut pending, blocks[3].first);
        assert_eq!(pending.len(), 2);

        // While the Feed lock is dropped for want.make(), another thread writes
        // newer bytes overlapping the pending write at 10_000.
        push(&mut pending, &mut scratch, 10_000, &[0xCC; 16]);

        coalesce_spans_into(&mut pending, heap_start, &[], 0, MAX_SPAN_BYTES, MAX_BRIDGED_GAP_BYTES, &mut blocks);
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].start, blocks[0].end, blocks[0].has_overlap), (10_000, 10_016, true));

        let mut out = Vec::new();
        let group = &mut pending[blocks[0].first..blocks[0].first + blocks[0].count];
        assemble_block(blocks[0].start, blocks[0].end, group, &scratch, &mut out, |_, _| unreachable!());
        assert_eq!(out, vec![0xCCu8; 16], "newer write arriving during retry must beat older pending snapshot");
    }

    #[test]
    fn overlapping_writes_across_max_span_boundary_keep_last_writer_wins() {
        let heap_start = 0x5000_0000usize;
        let max_span = 128u64;
        let mut scratch = Vec::new();
        let mut push = |at: u64, bytes: &[u8]| -> SmallWrite {
            let off = scratch.len() as u32;
            scratch.extend_from_slice(bytes);
            SmallWrite { at, scratch_off: off, len: bytes.len() as u32 }
        };
        // Older write straddling the max_span boundary [104..144) = 0x11
        let w_old = push(104, &[0x11; 40]);
        // Leading write [0..96) = 0x22
        let w_head = push(0, &[0x22; 96]);
        // Newer write [96..120) = 0x99 (touching w_head, overlapping w_old on [104..120))
        let w_new = push(96, &[0x99; 24]);

        let mut writes = vec![w_old, w_head, w_new];
        let mut blocks = Vec::new();
        coalesce_spans_into(&mut writes, heap_start, &[], 0, max_span, MAX_BRIDGED_GAP_BYTES, &mut blocks);

        // Emitted blocks must be strictly disjoint so copy_runs never reorders overlaps.
        for pair in blocks.windows(2) {
            assert!(pair[0].end <= pair[1].start, "emitted blocks overlapped: {:?} vs {:?}", pair[0], pair[1]);
        }

        // Apply all blocks sequentially to a simulated GPU buffer and verify byte-for-byte result.
        let mut gpu = vec![0u8; 160];
        let mut out = Vec::new();
        for b in &blocks {
            let group = &mut writes[b.first..b.first + b.count];
            assemble_block(b.start, b.end, group, &scratch, &mut out, |_, _| unreachable!());
            gpu[b.start as usize..b.end as usize].copy_from_slice(&out);
        }
        assert_eq!(&gpu[0..96], &[0x22; 96]);
        assert_eq!(&gpu[96..120], &[0x99; 24], "newer write must win over older write on [104..120)");
        assert_eq!(&gpu[120..144], &[0x11; 24]);
    }

    #[test]
    fn zero_max_gap_merges_only_overlapping_and_touching() {
        let heap_start = 0x6000_0000usize;
        let mut writes = vec![
            SmallWrite { at: 0, scratch_off: 0, len: 32 },
            SmallWrite { at: 16, scratch_off: 32, len: 32 },  // overlaps -> merges
            SmallWrite { at: 48, scratch_off: 64, len: 16 },  // touching -> merges
            SmallWrite { at: 65, scratch_off: 80, len: 16 },  // 1-byte gap -> MUST NOT merge when max_gap == 0
        ];
        let mut blocks = Vec::new();
        coalesce_spans_into(&mut writes, heap_start, &[], 0, MAX_SPAN_BYTES, MAX_BRIDGED_GAP_BYTES, &mut blocks);
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].start, blocks[0].end, blocks[0].has_overlap), (0, 64, true));
        assert_eq!((blocks[1].start, blocks[1].end, blocks[1].has_overlap), (65, 81, false));
    }

    #[test]
    fn pending_conflicts_skips_disjoint_large_writes_and_catches_overlap_or_gap() {
        let pending = vec![
            SmallWrite { at: 1000, scratch_off: 0, len: 64 },
            SmallWrite { at: 5000, scratch_off: 64, len: 32 },
        ];
        // Far away in both directions -> no flush needed (O(1) envelope skip)
        assert!(!pending_conflicts(&pending, 1000, 5032, 20_000, 30_000, 512));
        assert!(!pending_conflicts(&pending, 1000, 5032, 0, 400, 512));
        // Strictly outside pad (1064 + 512 = 1576) -> no conflict
        assert!(!pending_conflicts(&pending, 1000, 5032, 1576, 4488, 512));
        // Within pad of [1000, 1064) -> conflict
        assert!(pending_conflicts(&pending, 1000, 5032, 1500, 4000, 512));
        // Direct overlap with [5000, 5032) even with pad == 0 -> conflict
        assert!(pending_conflicts(&pending, 1000, 5032, 5016, 12_000, 0));
    }

    #[test]
    fn long_overlap_chain_stays_within_max_span_and_preserves_order() {
        let heap_start = 0x7000_0000usize;
        let max_span = 128u64;
        let mut scratch = Vec::new();
        let mut writes = Vec::new();
        let mut expected = vec![0u8; 512];

        // Build an overlapping staircase [0..448) > 3 * max_span, then add an
        // older write straddling a split boundary followed by a newer override.
        for i in 0..27u64 {
            let at = i * 16;
            let val = (i as u8).wrapping_add(1);
            let bytes = [val; 32];
            let off = scratch.len() as u32;
            scratch.extend_from_slice(&bytes);
            writes.push(SmallWrite { at, scratch_off: off, len: 32 });
            expected[at as usize..at as usize + 32].fill(val);
        }
        // Newer write straddling the 128-byte and 256-byte boundaries ([120..264)).
        let override_bytes = [0xFEu8; 144];
        let off = scratch.len() as u32;
        scratch.extend_from_slice(&override_bytes);
        writes.push(SmallWrite { at: 120, scratch_off: off, len: 144 });
        expected[120..264].fill(0xFE);

        let mut blocks = Vec::new();
        coalesce_spans_into(&mut writes, heap_start, &[], 0, max_span, MAX_BRIDGED_GAP_BYTES, &mut blocks);
        assert!(blocks.len() >= 4, "long overlap chain must split into <= max_span windows");
        for pair in blocks.windows(2) {
            assert!(pair[0].end <= pair[1].start, "split blocks overlapped: {:?} vs {:?}", pair[0], pair[1]);
        }

        let mut gpu = vec![0u8; 512];
        let mut out = Vec::new();
        for b in &blocks {
            assert!(b.end - b.start <= max_span, "span {} exceeded cap {max_span}", b.end - b.start);
            let group = &mut writes[b.first..b.first + b.count];
            assemble_block(b.start, b.end, group, &scratch, &mut out, |_, _| unreachable!());
            gpu[b.start as usize..b.end as usize].copy_from_slice(&out);
        }
        assert_eq!(gpu, expected);
    }
}

#[cfg(test)]
mod sender_tests {
    use super::*;

    /// What the card's copies would leave in a buffer that held `card`: each in its order.
    fn run(ready: &[(Queued, bool)], card: &mut [u8]) {
        for (q, _) in ready {
            let mut data = std::ptr::null_mut();
            // SAFETY: an upload buffer of ours, mapped as it always is.
            unsafe {
                q.buffer.Map(0, None, Some(&mut data)).unwrap();
                let from = std::slice::from_raw_parts(data.cast::<u8>().add(q.offset as usize), q.len as usize);
                card[q.at as usize..(q.at + q.len) as usize].copy_from_slice(from);
                q.buffer.Unmap(0, None);
            }
        }
    }

    /// Writes of every size, over each other and near each other, gathered at any time and sent at
    /// any time: after each send the card holds what the title announced last of every byte.
    #[test]
    fn the_card_ends_with_the_last_announced_bytes_however_they_are_gathered() {
        if crate::host::host().is_none() {
            return;
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        const HEAP: usize = 256 << 10;
        for exact in [false, true] {
            let mut title = vec![0u8; HEAP];
            let mut card = vec![0u8; HEAP];
            let start = title.as_ptr() as usize;
            let (mut feed, mut sender) = (Feed::new(), Sender::new());
            // The card's own bytes: never announced, never to be written by a copy.
            let own = (start + (100 << 10), start + (108 << 10));
            feed.cards_own = vec![own];
            title[100 << 10..108 << 10].fill(0xee);
            for round in 0..200 {
                for _ in 0..next(60) {
                    let len = 1 + if next(8) == 0 { next(12 << 10) } else { next(300) };
                    let at = next(HEAP - len);
                    if at < 108 << 10 && at + len > 100 << 10 {
                        continue;
                    }
                    let value = 1 + next(200) as u8;
                    title[at..at + len].fill(value);
                    let mut made = None;
                    while let Err(want) = feed.queue(start, start + at, start + at + len, &mut made) {
                        made = Some(want.make().unwrap());
                    }
                }
                if next(2) == 0 {
                    assert!(sender.assemble());
                    sender.exchange(&mut feed, Some(start));
                }
                if next(3) == 0 {
                    sender.exact = exact;
                    assert!(sender.assemble());
                    sender.exchange(&mut feed, Some(start));
                    assert!(sender.assemble());
                    run(&sender.ready, &mut card);
                    sender.ready.clear();
                    assert!(card[100 << 10..108 << 10].iter().all(|&b| b == 0), "the card's own bytes were written");
                    let differs = (0..HEAP).find(|&i| !(100 << 10..108 << 10).contains(&i) && card[i] != title[i]);
                    assert_eq!(differs, None, "round {round}");
                }
            }
        }
    }

    /// Threads that write and announce over each other's bytes while others gather: what goes up
    /// last of every byte is what the title holds in the end.
    #[test]
    fn announcements_of_many_threads_leave_the_card_with_the_titles_bytes() {
        if crate::host::host().is_none() {
            return;
        }
        const HEAP: usize = 128 << 10;
        const WRITERS: usize = 4;
        let title: Vec<AtomicU64> = (0..HEAP / 8).map(|_| AtomicU64::new(0)).collect();
        let start = title.as_ptr() as usize;
        let mut card = vec![0u8; HEAP];
        let feed = Mutex::new(Feed::new());
        let writing = AtomicUsize::new(WRITERS);
        let mut sender = Sender::new();
        std::thread::scope(|scope| {
            for thread in 0..WRITERS {
                let (title, feed, writing) = (&title, &feed, &writing);
                scope.spawn(move || {
                    let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (thread as u64 + 1);
                    for n in 0..3_000u64 {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        let words = 1 + (seed >> 8) as usize % if n % 16 == 0 { 1_200 } else { 60 };
                        let first = (seed >> 32) as usize % (HEAP / 8 - words);
                        for word in &title[first..first + words] {
                            word.store(seed ^ n, Ordering::Relaxed);
                        }
                        // As [`written`] does it.
                        let (from, to) = (start + 8 * first, start + 8 * (first + words));
                        let mut made = None;
                        loop {
                            let queued = feed.lock().unwrap().queue(start, from, to, &mut made);
                            match queued {
                                Ok(later) => break drop(later),
                                Err(want) => made = Some(want.make().unwrap()),
                            }
                        }
                    }
                    writing.fetch_sub(1, Ordering::Release);
                });
            }
            loop {
                let last = writing.load(Ordering::Acquire) == 0;
                assert!(sender.assemble());
                sender.exchange(&mut feed.lock().unwrap(), Some(start));
                assert!(sender.assemble());
                run(&sender.ready, &mut card);
                sender.ready.clear();
                if last {
                    break;
                }
            }
        });
        let differs = (0..HEAP).find(|&i| card[i] != title[i / 8].load(Ordering::Relaxed).to_le_bytes()[i % 8]);
        assert_eq!(differs, None);
    }

    /// A thread that stopped before it took its bytes holds up no send: what goes up has them, and
    /// what it writes when it goes on spoils nothing sent after.
    #[test]
    fn a_thread_that_stopped_at_its_bytes_holds_up_no_send() {
        if crate::host::host().is_none() {
            return;
        }
        const HEAP: usize = 64 << 10;
        let mut title = vec![0u8; HEAP];
        let start = title.as_ptr() as usize;
        let mut card = vec![0u8; HEAP];
        let (mut feed, mut sender) = (Feed::new(), Sender::new());
        let mut stopped = Vec::new();
        for round in 1..40u8 {
            // One small range and one large, whose bytes no one takes yet; then others that are taken.
            for (at, len, stops) in [(100, 700, true), (20_000, 9_000, round % 3 == 0), (900, 300, false), (31_000, 5_000, false)] {
                title[at..at + len].fill(round);
                let mut made = None;
                let later = loop {
                    match feed.queue(start, start + at, start + at + len, &mut made) {
                        Ok(later) => break later,
                        Err(want) => made = Some(want.make().unwrap()),
                    }
                };
                if stops { stopped.push(later) } else { drop(later) }
            }
            assert!(sender.assemble());
            sender.exchange(&mut feed, Some(start));
            assert!(sender.assemble());
            run(&sender.ready, &mut card);
            sender.ready.clear();
            assert!(card == title, "round {round}");
            if round % 4 == 0 {
                assert!(!sender.unfinished().is_empty());
                stopped.clear();
                assert!(sender.unfinished().is_empty());
            }
        }
    }
}

/// [`crate::heapdirect`]'s measurement of a frame's statements, for the feed: each queued as
/// [`written`] does, and what the submission gathers of them (not the copies' recording and sending).
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub(crate) fn bench_statements(start: usize, run: &dyn Fn(&(dyn Fn(usize, usize) + Sync), &mut dyn FnMut()) -> (f64, f64)) {
    let (feed, mut sender) = (Mutex::new(Feed::new()), Sender::new());
    let mut copies = 0;
    let (threads, gather) = run(
        &|from, len| {
            let mut made = None;
            loop {
                let queued = feed.lock().unwrap().queue(start, from, from + len, &mut made);
                match queued {
                    Ok(later) => break drop(later),
                    Err(want) => made = Some(want.make().unwrap()),
                }
            }
        },
        &mut || {
            sender.exchange(&mut feed.lock().unwrap(), Some(start));
            assert!(sender.assemble());
            copies = sender.ready.len();
            // (The card is done with them at once: their arenas are free again.)
            let Sender { staging, ready, .. } = &mut sender;
            let mut feed = feed.lock().unwrap();
            for (q, feeds) in ready.drain(..) {
                let staging = if feeds { &mut feed.staging } else { &mut *staging };
                (0..q.pieces).for_each(|_| staging.taken(q.arena, 0));
            }
        },
    );
    println!("fed by copies: {threads:.2} ms over the title's threads, {gather:.2} ms at the submission for {copies} copies, and their sending");
}
