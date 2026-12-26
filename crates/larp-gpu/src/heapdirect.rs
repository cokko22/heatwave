//! The title's graphics heap in card memory the CPU maps: what the title states written goes into the
//! card's buffer at once, on the thread that states it.
//!
//! On the console the heap is memory both processors share. Fed by copies (`crate::heapfeed`), each
//! statement took the feed's one lock, its bytes went into upload memory, the submission gathered
//! them into copies for the copy queue, and the queues of the card waited for that one: 28 MB in some
//! 4,000 statements a frame. Where the driver gives card memory the CPU maps and shaders write
//! (`LARP_REBAR`, `crate::host::Host::uav_buffer_in_heap`), the card reads it as fast as its own
//! (`feedbench.rs`) and none of that is needed: no lock, no copy, nothing waited for. The bytes are
//! there before the statement returns, so before any submission made behind it.
//!
//! That the card may still run lists of before is as it was: copies on the copy queue waited for none
//! of them either. The title writes no byte a list in flight reads, as on the console it could not.
//!
//! **Two threads that state the same bytes** (two write-backs that share a cache line) had their order
//! from the queue. Here each looked again once its bytes were on the card ([`put_looking`]): if title memory has
//! changed since they were read, they are written again. Whoever changes a byte states it behind the
//! change, so either the look sees the change, or the change came after the bytes were on the card and
//! its own statement's come after them. The last bytes on the card are the title's last.
//!
//! **The look costs a wait** for the bytes to leave the core for the card, at each statement: a quarter of a
//! core while driving (2026-12-25). Where one call of the title's makes several small statements that nothing
//! uses before it returns, they are held ([`hold`]) and put together behind it, with one wait and one look.
//!
//! **No look, and no standing still for it**, since 2026-12-26 ([`Regions`]): that wait was 92 of 100 of a
//! statement's time, 9,500 times a frame. Now a statement holds the lock of the part of the heap its bytes lie
//! in while it reads title memory and writes the card. Statements of the same byte then come one behind the
//! other: the later one reads title memory behind the earlier one, which was made behind its change, so the
//! last to write has the title's last bytes. The bytes leave the core before the lock is let go ([`sent`]): that
//! orders the two stores and lets the thread go on. Every way to the card takes these locks: one that did not
//! could put old bytes behind them.
//!
//! `LARP_HEAP_LOCKS=0`: the look, as before. `LARP_HEAP_DIRECT=0`: fed by copies. `LARP_HELD_STATEMENTS=0`: each statement put at once.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering, fence};
use std::cell::{Cell, RefCell};
use std::sync::{OnceLock, RwLock};

/// Whether the heap's card buffer should be one the CPU maps.
pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    #[cfg(feature = "diagnostics")]
    if crate::heapfeed::check_on() {
        return false;
    }
    *ON.get_or_init(|| std::env::var("LARP_HEAP_DIRECT").as_deref().map(str::trim) != Ok("0"))
}

/// Whether the heaps the copies of title memory are cut from are card memory the CPU maps too, so that
/// a buffer object's bytes go into its copy at its close (`crate::shadow`).
pub(crate) fn copies() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(&on) = ON.get() {
        return on;
    }
    // (Not while the host is being made.)
    let Some(host) = crate::host::host_if_initialized() else { return false };
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_COPIES_DIRECT").as_deref().map(str::trim) != Ok("0") && wanted() && host.maps_card();
        tracing::info!(on, "buffer objects' bytes written into their copies on the card at their closes (LARP_COPIES_DIRECT=0: by copies)");
        on
    })
}

/// `buffer`'s bytes as the CPU maps them, if it lies in such a heap.
pub(crate) fn mapped(buffer: &windows::Win32::Graphics::Direct3D12::ID3D12Resource) -> Option<*mut u8> {
    use windows::Win32::Graphics::Direct3D12::*;
    if !copies() {
        return None;
    }
    let (mut heap, mut flags) = (D3D12_HEAP_PROPERTIES::default(), D3D12_HEAP_FLAG_NONE);
    let mut data = std::ptr::null_mut();
    // SAFETY: plain questions of a live buffer; it stays mapped while it lives.
    unsafe {
        buffer.GetHeapProperties(Some(&mut heap), Some(&mut flags)).ok()?;
        if heap.CPUPageProperty != D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE {
            return None;
        }
        buffer.Map(0, None, Some(&mut data)).ok()?;
    }
    (!data.is_null()).then_some(data.cast())
}

/// Title memory `[start, end)` and the card's buffer of it as the CPU maps it.
pub(crate) struct Direct {
    start: usize,
    end: usize,
    card: *mut u8,
    own: Own,
    /// None: each statement looks again ([`Direct::put_looking`]).
    regions: Option<Regions>,
}
// SAFETY: the mapping stands for the run and is only written, any thread at any place of it.
unsafe impl Send for Direct {}
unsafe impl Sync for Direct {}

static DIRECT: OnceLock<Direct> = OnceLock::new();

/// The heap, once its card buffer is one the CPU maps.
pub(crate) fn heap() -> Option<&'static Direct> {
    DIRECT.get()
}

/// The heap `[start, end)` is written through `card` from now on. The caller fills it behind this
/// ([`Direct::fill`]): what is stated meanwhile and what the fill takes of the same bytes end as the
/// title's last, as two statements' do.
pub(crate) fn begin(start: usize, end: usize, card: *mut u8, own: &[(usize, usize)]) -> &'static Direct {
    let direct = DIRECT.get_or_init(|| {
        let locks = std::env::var("LARP_HEAP_LOCKS").as_deref().map(str::trim) != Ok("0");
        tracing::info!(on = locks, "the title's heap on the card: statements one behind the other by region, none looks again (LARP_HEAP_LOCKS=0: each looks)");
        Direct { start, end, card, own: Own::new(), regions: locks.then(|| Regions::of(end - start)) }
    });
    direct.own.set(own);
    direct
}

impl Direct {
    pub(crate) fn fill(&self) {
        self.put(self.start, self.end);
    }

    /// Title memory `[from, to)`, inside the heap, on the card as it is behind the call at the earliest.
    fn put(&self, from: usize, to: usize) {
        debug_assert!(self.start <= from && from <= to && to <= self.end);
        let Some(regions) = &self.regions else {
            // SAFETY: inside the heap's range and the mapping of its buffer.
            return unsafe { put_looking(from, self.card.add(from - self.start), to - from) };
        };
        PIECES.with_borrow_mut(|pieces| {
            let bytes = &mut pieces[0].0;
            let mut at = from;
            while at < to {
                // (No piece lies in two regions: one lock each.)
                let region = (at - self.start) / REGION;
                let end = to.min(at + PIECE).min(self.start + (region + 1) * REGION);
                let bytes = &mut bytes[..end - at];
                let held = regions.hold(region);
                read(at, bytes);
                // SAFETY: as above.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.card.add(at - self.start), bytes.len()) };
                sent();
                drop(held);
                at = end;
            }
        });
    }

    /// The ranges the card alone writes are `ranges`, sorted and apart.
    pub(crate) fn cards_own(&self, ranges: &[(usize, usize)]) {
        self.own.set(ranges);
    }

    /// `[from, to)` of title memory is as it should be: on the card behind this, but for the card's own
    /// ranges. The bytes put there and those passed over; `None` outside the heap.
    pub(crate) fn written(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let (from, to) = (from.max(self.start), to.min(self.end));
        if from >= to {
            return None;
        }
        if held(from, to) {
            // (Told as put whole: what of it is the card's own is known when it is put.)
            return Some((to - from, 0));
        }
        self.put_outside_own(from, to)
    }

    fn put_outside_own(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let (mut at, mut put_there) = (from, 0);
        self.own.with(|own| {
            // (Statements inside one range of the card's, or in none, are nearly all.)
            for &(a, b) in own.iter().filter(|&&(a, b)| a < to && b > from) {
                if a > at {
                    self.put(at, a);
                    put_there += a - at;
                }
                at = at.max(b);
            }
        });
        if at < to {
            self.put(at, to);
            put_there += to - at;
        }
        Some((put_there, to - from - put_there))
    }

    /// Puts `ranges` with one wait and one look for all: at most [`HELD`] of them, inside the heap,
    /// [`PIECE`] bytes together.
    fn put_held(&self, ranges: &[(usize, usize)]) {
        if let Some(regions) = &self.regions {
            return self.put_held_by_region(regions, ranges);
        }
        // Which of them touch the card's own bytes: put one by one.
        let mut alone = [false; HELD];
        self.own.with(|own| {
            for (alone, &(from, to)) in alone.iter_mut().zip(ranges) {
                *alone = own.iter().any(|&(a, b)| a < to && b > from);
            }
        });
        // Which of them changed under the look: put again, as a statement of their own.
        let mut again = alone;
        PIECES.with_borrow_mut(|pieces| {
            let [now, look] = &mut **pieces;
            let mut used = 0;
            for (&(from, to), _) in ranges.iter().zip(alone).filter(|r| !r.1) {
                let bytes = &mut now.0[used..used + to - from];
                read(from, bytes);
                // SAFETY: inside the heap's range and the mapping of its buffer.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.card.add(from - self.start), bytes.len()) };
                used += to - from;
            }
            // (As in [`put`]: every byte on its way to the card before title memory is looked at.)
            written_through();
            used = 0;
            for (&(from, to), again) in ranges.iter().zip(&mut again).filter(|r| !*r.1) {
                let at = used..used + to - from;
                used = at.end;
                read(from, &mut look.0[at.clone()]);
                *again = now.0[at.clone()] != look.0[at];
            }
        });
        for (&(from, to), _) in ranges.iter().zip(again).filter(|r| r.1) {
            self.put_outside_own(from, to);
        }
    }
}

impl Direct {
    /// [`Direct::put_held`] with the locks of all the regions the ranges lie in: one leave for the card.
    fn put_held_by_region(&self, regions: &Regions, ranges: &[(usize, usize)]) {
        let mut alone = [false; HELD];
        self.own.with(|own| {
            for (alone, &(from, to)) in alone.iter_mut().zip(ranges) {
                *alone = own.iter().any(|&(a, b)| a < to && b > from);
            }
        });
        // Their regions, each once and in order: two threads that want the same ones never wait for each other.
        const { assert!(HELD_BYTES <= REGION) };
        let (mut wanted, mut n) = ([0; 2 * HELD], 0);
        for (&(from, to), _) in ranges.iter().zip(alone).filter(|r| !r.1) {
            for at in [from, to - 1] {
                wanted[n] = (at - self.start) / REGION;
                n += 1;
            }
        }
        wanted[..n].sort_unstable();
        let mut held: [Option<Hold<'_>>; 2 * HELD] = [const { None }; 2 * HELD];
        for i in 0..n {
            if i == 0 || wanted[i] != wanted[i - 1] {
                held[i] = Some(regions.hold(wanted[i]));
            }
        }
        PIECES.with_borrow_mut(|pieces| {
            for (&(from, to), _) in ranges.iter().zip(alone).filter(|r| !r.1) {
                let bytes = &mut pieces[0].0[..to - from];
                read(from, bytes);
                // SAFETY: inside the heap's range and the mapping of its buffer.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.card.add(from - self.start), bytes.len()) };
            }
        });
        sent();
        drop(held);
        for (&(from, to), _) in ranges.iter().zip(alone).filter(|r| r.1) {
            self.put_outside_own(from, to);
        }
    }
}

/// The bytes one lock of [`Regions`] stands for.
const REGION: usize = 16 << 10;

/// A lock for each part of the heap, held by the statement that brings bytes of it to the card.
struct Regions(Box<[AtomicBool]>);

struct Hold<'a>(&'a AtomicBool);

impl Regions {
    fn of(bytes: usize) -> Regions {
        Regions((0..bytes.div_ceil(REGION)).map(|_| AtomicBool::new(false)).collect())
    }

    #[inline]
    fn hold(&self, region: usize) -> Hold<'_> {
        let lock = &self.0[region];
        if lock.swap(true, Ordering::Acquire) {
            Self::wait(lock);
        }
        Hold(lock)
    }

    /// Held for some hundred nanoseconds; longer only where its holder lost its processor, which then gets
    /// this thread's, whatever their priorities.
    #[cold]
    fn wait(lock: &AtomicBool) {
        let mut tries = 0u32;
        while lock.load(Ordering::Relaxed) || lock.swap(true, Ordering::Acquire) {
            tries += 1;
            match tries {
                0..200 => std::hint::spin_loop(),
                200..232 => std::thread::yield_now(),
                _ => std::thread::sleep(std::time::Duration::from_micros(100)),
            }
        }
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Every store before this, write-combined ones too, is seen by others before any store after it is.
#[inline]
pub(crate) fn sent() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE, in every x86-64.
    unsafe {
        std::arch::x86_64::_mm_sfence()
    };
    #[cfg(not(target_arch = "x86_64"))]
    fence(Ordering::SeqCst);
}

/// The statements one call holds at most, and the bytes of the longest it does.
const HELD: usize = 16;
const HELD_BYTES: usize = 1 << 10;

struct Held {
    /// How many [`hold`]s this thread is in.
    deep: Cell<u32>,
    /// Statements held, and their bytes together.
    ranges: RefCell<([(usize, usize); HELD], usize, usize)>,
}

thread_local! {
    static HOLDS: Held = const { Held { deep: Cell::new(0), ranges: RefCell::new(([(0, 0); HELD], 0, 0)) } };
}

/// Runs `f`, a call of the title's, holding this thread's small statements until it returns: only for a
/// call whose bytes no submission can want before its return. They are read when they are put, so they
/// are at least as new as they were stated.
pub fn hold<R>(f: impl FnOnce() -> R) -> R {
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            HOLDS.with(|h| {
                h.deep.set(h.deep.get() - 1);
                if h.deep.get() == 0 {
                    put_all(h);
                }
            });
        }
    }
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("LARP_HELD_STATEMENTS").as_deref().map(str::trim) != Ok("0")) {
        return f();
    }
    HOLDS.with(|h| h.deep.set(h.deep.get() + 1));
    let _leave = Leave;
    f()
}

/// Whether the statement `[from, to)` of the heap is held; the ones held go first where there is no room.
fn held(from: usize, to: usize) -> bool {
    HOLDS.with(|h| {
        if h.deep.get() == 0 || to - from > HELD_BYTES {
            return false;
        }
        let full = {
            let (_, n, bytes) = &*h.ranges.borrow();
            *n == HELD || bytes + (to - from) > PIECE
        };
        if full {
            put_all(h);
        }
        let (ranges, n, bytes) = &mut *h.ranges.borrow_mut();
        // (Two that touch or overlap, one behind the other, are one.)
        match ranges[..*n].last_mut() {
            Some((a, b)) if from >= *a && from <= *b && to.max(*b) - *a <= HELD_BYTES => {
                *bytes += to.max(*b) - *b;
                *b = to.max(*b);
            }
            _ => {
                ranges[*n] = (from, to);
                *n += 1;
                *bytes += to - from;
            }
        }
        true
    })
}

fn put_all(h: &Held) {
    let (ranges, n, _) = std::mem::replace(&mut *h.ranges.borrow_mut(), ([(0, 0); HELD], 0, 0));
    if n > 0
        && let Some(direct) = heap()
    {
        direct.put_held(&ranges[..n]);
    }
}

/// The card's own ranges, read at every statement and set at a flip, mostly to what they were: up to
/// [`Own::FEW`] of them are read with nothing written that other threads read.
struct Own {
    /// Odd while they are being set.
    turn: AtomicUsize,
    /// How many, or `usize::MAX`: they are in `many`.
    count: AtomicUsize,
    few: [[AtomicUsize; 2]; Own::FEW],
    many: RwLock<Vec<(usize, usize)>>,
}

impl Own {
    const FEW: usize = 16;

    fn new() -> Own {
        Own {
            turn: AtomicUsize::new(0),
            count: AtomicUsize::new(0),
            few: [const { [const { AtomicUsize::new(0) }; 2] }; Own::FEW],
            many: RwLock::new(Vec::new()),
        }
    }

    fn set(&self, ranges: &[(usize, usize)]) {
        // (One sets them at a time.)
        let mut many = self.many.write().unwrap_or_else(|e| e.into_inner());
        if *many == ranges {
            return;
        }
        many.clear();
        many.extend_from_slice(ranges);
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        for (to, &(a, b)) in self.few.iter().zip(ranges) {
            to[0].store(a, Ordering::Relaxed);
            to[1].store(b, Ordering::Relaxed);
        }
        self.count.store(if ranges.len() > Own::FEW { usize::MAX } else { ranges.len() }, Ordering::Relaxed);
        self.turn.store(turn.wrapping_add(2), Ordering::Release);
    }

    fn with(&self, f: impl FnOnce(&[(usize, usize)])) {
        loop {
            let turn = self.turn.load(Ordering::Acquire);
            let count = self.count.load(Ordering::Relaxed);
            if turn % 2 == 0 && count <= Own::FEW {
                let mut own = [(0, 0); Own::FEW];
                for (to, from) in own.iter_mut().zip(&self.few[..count]) {
                    *to = (from[0].load(Ordering::Relaxed), from[1].load(Ordering::Relaxed));
                }
                fence(Ordering::Acquire);
                if self.turn.load(Ordering::Relaxed) == turn {
                    return f(&own[..count]);
                }
            } else if turn % 2 == 0 {
                return f(&self.many.read().unwrap_or_else(|e| e.into_inner()));
            }
            std::hint::spin_loop();
        }
    }
}

/// Bytes put at a time: both copies of them stay in the core's first cache.
const PIECE: usize = 8 << 10;

#[repr(C, align(64))]
struct Bytes([u8; PIECE]);

thread_local! {
    static PIECES: std::cell::RefCell<Box<[Bytes; 2]>> =
        std::cell::RefCell::new(Box::new([const { Bytes([0; PIECE]) }; 2]));
}

/// Title memory `[from, from + len)` at `to` on the card, as it is behind the call at the earliest, by looking
/// again (the module's words on two threads).
///
/// # Safety
/// `to` is writable for `len` bytes, mapped card memory that no one reads through the mapping.
unsafe fn put_looking(from: usize, to: *mut u8, len: usize) {
    PIECES.with_borrow_mut(|pieces| {
        let [now, look] = &mut **pieces;
        let (mut now, mut look) = (&mut now.0, &mut look.0);
        let mut done = 0;
        while done < len {
            let n = (len - done).min(PIECE);
            read(from + done, &mut now[..n]);
            loop {
                // SAFETY: inside `to`'s bytes.
                unsafe { std::ptr::copy_nonoverlapping(now.as_ptr(), to.add(done), n) };
                // The bytes out of the core's write-combining buffers, before title memory is looked at.
                written_through();
                read(from + done, &mut look[..n]);
                if now[..n] == look[..n] {
                    break;
                }
                std::mem::swap(&mut now, &mut look);
            }
            done += n;
        }
    });
}

/// Every store before this, write-combined ones too, is made before any load after it.
fn written_through() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2, in every x86-64.
    unsafe {
        std::arch::x86_64::_mm_mfence()
    };
    #[cfg(not(target_arch = "x86_64"))]
    fence(Ordering::SeqCst);
}

fn read(from: usize, into: &mut [u8]) {
    crate::heapfeed::take(from, into.as_mut_ptr(), into.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    fn direct(title: &[AtomicU64], card: &mut [u8], locks: bool) -> Direct {
        let start = title.as_ptr() as usize;
        Direct { start, end: start + card.len(), card: card.as_mut_ptr(), own: Own::new(), regions: locks.then(|| Regions::of(card.len())) }
    }

    fn holds(title: &[AtomicU64], card: &[u8], skip: std::ops::Range<usize>) {
        let differs = (0..card.len()).find(|i| !skip.contains(i) && card[*i] != title[i / 8].load(Ordering::Relaxed).to_le_bytes()[i % 8]);
        assert_eq!(differs, None);
    }

    /// The same where some threads put several statements together ([`Direct::put_held`]), some of them over
    /// the card's own bytes and over each other.
    #[test]
    fn statements_put_together_leave_the_card_with_the_titles_bytes() {
        [true, false].into_iter().for_each(statements_put_together_leave_the_by);
    }

    fn statements_put_together_leave_the_by(locks: bool) {
        const WORDS: usize = 1 << 10;
        let title: Vec<AtomicU64> = (0..WORDS).map(|_| AtomicU64::new(0)).collect();
        let mut card = vec![0u8; 8 * WORDS];
        let start = title.as_ptr() as usize;
        let d = direct(&title, &mut card, locks);
        let own = 8 * WORDS - 512..8 * WORDS - 256;
        d.cards_own(&[(start + own.start, start + own.end)]);
        std::thread::scope(|scope| {
            for thread in 0..6u64 {
                let (title, d) = (&title, &d);
                scope.spawn(move || {
                    let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (thread + 1);
                    let mut next = |most: usize| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        (seed >> 20) as usize % most
                    };
                    for n in 0..30_000u64 {
                        let mut ranges = Vec::new();
                        for _ in 0..1 + next(HELD) {
                            let first = if n % 2 == 0 { next(48) } else { next(WORDS) };
                            let last = (first + 1 + next(16)).min(WORDS);
                            title[first..last].iter().for_each(|w| w.store(n << 8 | thread, Ordering::Relaxed));
                            ranges.push((start + 8 * first, start + 8 * last));
                        }
                        if thread % 3 == 0 {
                            ranges.iter().for_each(|&(a, b)| drop(d.written(a, b)));
                        } else {
                            d.put_held(&ranges);
                        }
                    }
                });
            }
        });
        holds(&title, &card, own.clone());
        assert!(card[own].iter().all(|&b| b == 0), "the card's own bytes are never written");
    }

    /// What a draw's few small statements cost put one by one and together, into card memory.
    #[test]
    #[ignore = "a measurement on the card (LARP_REBAR=1)"]
    fn what_small_statements_cost() {
        const HEAP: usize = 16 << 20;
        let host = crate::host::host().expect("a device");
        let buffer = host.mapped_uav_buffer(crate::hostmem::Pool::RayTracing, HEAP as u64).expect("card memory the CPU maps");
        let card = mapped(&buffer).expect("its mapping");
        let title: Vec<AtomicU64> = (0..HEAP / 8).map(|n| AtomicU64::new(n as u64)).collect();
        let start = title.as_ptr() as usize;
        // (The title's own work between two of its calls, some 500 ns of it, is taken off again.)
        let work = |rounds: usize| (0..rounds).fold(1.0f64, |x, _| std::hint::black_box(x * 1.000_001 + 0.1));
        let median = |mut t: Vec<f64>| { t.sort_by(f64::total_cmp); t[t.len() / 2] };
        for rounds in [0usize, 500] {
            for (few, bytes) in [(1, 92), (1, 320), (1, 2048), (4, 92), (8, 92)] {
                let mut line = format!("{} work between, {few} of {bytes} bytes:", if rounds == 0 { "no" } else { "with" });
                for (name, locks) in [("look", false), ("locks", true)] {
                    let d = Direct { start, end: start + HEAP, card, own: Own::new(), regions: locks.then(|| Regions::of(HEAP)) };
                    d.cards_own(&[(start + HEAP - 4096, start + HEAP)]);
                    for together in [false, true] {
                        let took = |put: bool| {
                            median((0..30).map(|_| {
                                let began = std::time::Instant::now();
                                for n in 0..2_000usize {
                                    let ranges: [(usize, usize); HELD] = std::array::from_fn(|k| {
                                        let at = start + ((n * HELD + k) * 7919 * 64) % (HEAP - 8192);
                                        (at, at + bytes)
                                    });
                                    std::hint::black_box(&ranges);
                                    if put && together {
                                        d.put_held(&ranges[..few]);
                                    } else if put {
                                        ranges[..few].iter().for_each(|&(a, b)| drop(d.written(a, b)));
                                    }
                                    std::hint::black_box(work(rounds));
                                }
                                began.elapsed().as_nanos() as f64 / 2_000.0
                            }).collect())
                        };
                        if few > 1 || !together {
                            line += &format!("  {name}{} {:.0} ns", if together { " together" } else { "" }, took(true) - took(false));
                        }
                    }
                }
                println!("{line}");
            }
        }
    }

    /// Rounds of six threads that each change the same few lines once and state them, then stand still: how
    /// often the card did not have the title's bytes then. (Going on writing, as the tests above do, a stale
    /// line is soon written over: they pass with no lock at all.) `apart`: each thread has locks of its own,
    /// which is as good as none.
    fn stale_after_rounds(card: *mut u8, bytes: usize, rounds: usize, locks: bool, apart: bool) -> usize {
        const THREADS: usize = 6;
        let title: Vec<AtomicU64> = (0..bytes / 8).map(|_| AtomicU64::new(0)).collect();
        let start = title.as_ptr() as usize;
        let of = || Direct { start, end: start + bytes, card, own: Own::new(), regions: locks.then(|| Regions::of(bytes)) };
        let all: Vec<Direct> = (0..if apart { THREADS } else { 1 }).map(|_| of()).collect();
        all[0].fill();
        // (Spun at, not slept at: they are to meet within nanoseconds.)
        let (turn, there, shown) = (AtomicUsize::new(0), AtomicUsize::new(0), card as usize);
        let stale = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for thread in 0..THREADS {
                let (title, d, turn, there, stale) = (&title, &all[thread % all.len()], &turn, &there, &stale);
                scope.spawn(move || {
                    let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (thread as u64 + 1);
                    let meet = |round: usize, last: &dyn Fn()| {
                        if there.fetch_add(1, Ordering::AcqRel) + 1 == THREADS {
                            last();
                            there.store(0, Ordering::Relaxed);
                            turn.store(round, Ordering::Release);
                        } else {
                            while turn.load(Ordering::Acquire) != round {
                                std::hint::spin_loop();
                            }
                        }
                    };
                    for round in 0..rounds {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        // The round's lines, the same for all: over a region's end, now and then.
                        let first = if round % 4 == 0 { REGION / 8 - 12 } else { round * 53 % (bytes / 8 - 32) };
                        let words = 8 + round % 17;
                        meet(2 * round + 1, &|| ());
                        (0..seed % 40).for_each(|_| std::hint::spin_loop());
                        title[first..first + words].iter().for_each(|w| w.store(seed, Ordering::Relaxed));
                        let (a, b) = (start + 8 * first, start + 8 * (first + words));
                        if (round + thread) % 3 == 0 { d.put_held(&[(a, a + 64), (a + 64, b.max(a + 72))]) } else { drop(d.written(a, b)) }
                        meet(2 * round + 2, &|| {
                            // SAFETY: the mapping's own bytes, which no one writes now.
                            let differs = (first..first + words).any(|i| unsafe { (shown as *const u64).add(i).read_volatile() } != title[i].load(Ordering::Relaxed));
                            stale.fetch_add(usize::from(differs), Ordering::Relaxed);
                        });
                    }
                });
            }
        });
        stale.into_inner()
    }

    #[test]
    fn statements_of_the_same_bytes_end_as_the_title_does() {
        let mut memory = vec![0u64; (64 << 10) / 8];
        for locks in [true, false] {
            assert_eq!(stale_after_rounds(memory.as_mut_ptr().cast(), 64 << 10, 30_000, locks, false), 0, "locks {locks}");
        }
    }

    /// The same in the card's own memory; and that these rounds would tell: with locks that are not shared
    /// some lines do end stale.
    #[test]
    #[ignore = "the card (LARP_REBAR=1)"]
    fn statements_of_the_same_bytes_end_as_the_title_does_on_the_card() {
        const HEAP: usize = 64 << 10;
        let host = crate::host::host().expect("a device");
        let (_buffer, _heap, card) = host.mapped_uav_buffer_in_heap(crate::hostmem::Pool::FedHeap, HEAP as u64, 0).expect("LARP_REBAR=1");
        let without = stale_after_rounds(card, HEAP, 200_000, true, true);
        println!("locks not shared: {without} of 200,000 rounds end stale");
        assert!(without > 0, "the rounds find nothing: they prove nothing either");
        for locks in [true, false] {
            assert_eq!(stale_after_rounds(card, HEAP, 600_000, locks, false), 0, "locks {locks}");
        }
    }

    /// Threads that write and state over each other's bytes, in the card's own memory, whose stores leave each
    /// core on their own: the card ends with the title's bytes.
    #[test]
    #[ignore = "the card (LARP_REBAR=1)"]
    fn many_threads_leave_real_card_memory_with_the_titles_bytes() {
        const HEAP: usize = 256 << 10;
        let host = crate::host::host().expect("a device");
        let (_buffer, _heap, card) = host.mapped_uav_buffer_in_heap(crate::hostmem::Pool::FedHeap, HEAP as u64, 0).expect("LARP_REBAR=1");
        for locks in [true, false] {
            for round in 0..60u64 {
                let title: Vec<AtomicU64> = (0..HEAP / 8).map(|_| AtomicU64::new(0)).collect();
                let start = title.as_ptr() as usize;
                let d = Direct { start, end: start + HEAP, card, own: Own::new(), regions: locks.then(|| Regions::of(HEAP)) };
                d.fill();
                std::thread::scope(|scope| {
                    for thread in 0..6u64 {
                        let (title, d) = (&title, &d);
                        scope.spawn(move || {
                            let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (thread + 1 + round * 8);
                            for n in 0..6_000u64 {
                                seed ^= seed << 13;
                                seed ^= seed >> 7;
                                seed ^= seed << 17;
                                // (Most on the same few lines on both sides of a region's end, some long ones.)
                                let long = n % 512 == 0;
                                let words = 1 + (seed >> 8) as usize % if long { 5_000 } else { 24 };
                                let first = if long { (seed >> 32) as usize % (HEAP / 8 - words) } else { REGION / 8 - 40 + (seed >> 32) as usize % 64 };
                                let range = |first: usize, words: usize| {
                                    title[first..first + words].iter().for_each(|w| w.store(seed ^ n, Ordering::Relaxed));
                                    (start + 8 * first, start + 8 * (first + words))
                                };
                                if thread % 2 == 0 && !long {
                                    d.put_held(&[range(first, words), range(first + REGION / 8, words), range(first + 8, words)]);
                                } else {
                                    let (a, b) = range(first, words);
                                    d.written(a, b);
                                }
                            }
                        });
                    }
                });
                written_through();
                // SAFETY: the mapping's own bytes, which no one writes now.
                let differs = (0..HEAP / 8).filter(|&i| unsafe { card.cast::<u64>().add(i).read_volatile() } != title[i].load(Ordering::Relaxed)).count();
                assert_eq!(differs, 0, "round {round}, locks {locks}");
            }
        }
    }

    /// What is held: small statements inside [`hold`], those that touch as one, and never more than fit.
    #[test]
    fn small_statements_are_held_until_the_call_returns() {
        let now = || HOLDS.with(|h| { let (r, n, bytes) = &*h.ranges.borrow(); (r[..*n].to_vec(), *bytes) });
        assert!(!held(0, 92), "outside a call each is put at once");
        hold(|| {
            assert!(held(4096, 4188) && held(8192, 8256) && held(8256, 8300));
            assert!(!held(0, HELD_BYTES + 1), "a long one is put at once");
            assert_eq!(now(), (vec![(4096, 4188), (8192, 8300)], 92 + 108));
            hold(|| assert!(held(0, 16)));
            assert_eq!(now().0.len(), 3, "a call inside a call puts nothing");
            for k in 0..100 {
                assert!(held(k << 16, (k << 16) + HELD_BYTES));
                assert!(now().0.len() <= HELD && now().1 <= PIECE);
            }
        });
        assert_eq!(now(), (vec![], 0));
        assert!(!held(0, 92));
    }

    /// Threads that write and state over each other's bytes, many on the same lines: the card ends with
    /// the title's bytes, and the card's own are never touched, while those move too.
    #[test]
    fn many_threads_leave_the_card_with_the_titles_bytes() {
        [true, false].into_iter().for_each(many_threads_leave_the_card_with_t_by);
    }

    fn many_threads_leave_the_card_with_t_by(locks: bool) {
        const HEAP: usize = 64 << 10;
        for (words_most, places) in [(6, 64), (3_000, HEAP / 8)] {
            let title: Vec<AtomicU64> = (0..HEAP / 8).map(|_| AtomicU64::new(0)).collect();
            let mut card = vec![0u8; HEAP];
            let start = title.as_ptr() as usize;
            let d = direct(&title, &mut card, locks);
            // The last 4 KiB are the card's own.
            let own = [(start + HEAP - 4096, start + HEAP)];
            d.cards_own(&own);
            std::thread::scope(|scope| {
                for thread in 0..6u64 {
                    let (title, d) = (&title, &d);
                    scope.spawn(move || {
                        let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (thread + 1);
                        for n in 0..20_000u64 {
                            seed ^= seed << 13;
                            seed ^= seed >> 7;
                            seed ^= seed << 17;
                            let words = 1 + (seed >> 8) as usize % if n % 64 == 0 { words_most } else { words_most.min(24) };
                            let first = (seed >> 32) as usize % (places - words.min(places - 1));
                            let last = (first + words).min(HEAP / 8);
                            title[first..last].iter().for_each(|w| w.store(seed ^ n, Ordering::Relaxed));
                            d.written(start + 8 * first, start + 8 * last);
                        }
                    });
                }
                let d = &d;
                scope.spawn(move || {
                    for n in 0..20_000 {
                        // (Set again and again, with one more that no statement meets.)
                        let more = [own[0], (start + HEAP + 64, start + HEAP + 128 + n)];
                        d.cards_own(if n % 2 == 0 { &more } else { &own });
                    }
                });
            });
            holds(&title, &card, HEAP - 4096..HEAP);
            assert!(card[HEAP - 4096..].iter().all(|&b| b == 0), "the card's own bytes were written");
        }
    }

    /// What is passed over is what the card owns, however many ranges there are.
    #[test]
    fn the_cards_own_ranges_are_passed_over() {
        [true, false].into_iter().for_each(the_cards_own_ranges_are_passed_ov_by);
    }

    fn the_cards_own_ranges_are_passed_ov_by(locks: bool) {
        const HEAP: usize = 64 << 10;
        for ranges in [0usize, 1, 5, Own::FEW, Own::FEW + 1, 60] {
            let title: Vec<AtomicU64> = (0..HEAP / 8).map(|i| AtomicU64::new(0x0101_0101_0101_0101 * (1 + i as u64 % 200))).collect();
            let mut card = vec![0u8; HEAP];
            let start = title.as_ptr() as usize;
            let d = direct(&title, &mut card, locks);
            let own: Vec<_> = (0..ranges).map(|i| (start + i * 1000 + 100, start + i * 1000 + 100 + 7 * i + 1)).collect();
            d.cards_own(&own);
            let passed: usize = own.iter().map(|(a, b)| b - a).sum();
            assert_eq!(d.written(start - 50, start + HEAP + 50), Some((HEAP - passed, passed)));
            assert_eq!(d.written(start + HEAP, start + HEAP + 50), None);
            for (i, &b) in card.iter().enumerate() {
                let owned = own.iter().any(|&(x, y)| (x..y).contains(&(start + i)));
                assert_eq!(b, if owned { 0 } else { (1 + i / 8 % 200) as u8 }, "byte {i} of {ranges}");
            }
        }
    }

    /// The card's own buffer of such a heap, the CPU's place of it and a copy of it to look at.
    struct OnCard {
        buffer: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
        _heap: windows::Win32::Graphics::Direct3D12::ID3D12Heap,
        data: *mut u8,
    }

    /// Bytes stated while and after the card reads the heap are what lists sent behind the statement
    /// read: through shaders that had the old ones in the card's caches, on both queues.
    #[test]
    #[ignore = "the card (LARP_REBAR=1)"]
    fn the_card_reads_what_was_stated_before_its_lists_were_sent() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::core::{Interface, s};
        const HEAP: usize = 4 << 20;
        const SOURCE: &str = "ByteAddressBuffer from : register(t0); RWByteAddressBuffer to : register(u0);
[numthreads(64,1,1)] void main(uint3 id : SV_DispatchThreadID) { to.Store4(id.x * 16, from.Load4(id.x * 16)); }";
        let host = crate::host::host().expect("a device");
        let Some((buffer, _heap, data)) = host.mapped_uav_buffer_in_heap(crate::hostmem::Pool::FedHeap, HEAP as u64, 0) else {
            panic!("LARP_REBAR=1, on a card that has it");
        };
        let on = OnCard { buffer, _heap, data };
        let title: Vec<AtomicU64> = (0..HEAP / 8).map(|_| AtomicU64::new(0)).collect();
        let start = title.as_ptr() as usize;
        let d = Direct { start, end: start + HEAP, card: on.data, own: Own::new(), regions: Some(Regions::of(HEAP)) };
        d.fill();
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let view = |kind| D3D12_ROOT_PARAMETER {
                ParameterType: kind,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR::default() },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            };
            let root = crate::host::root_signature_from_params(&host.device, &[view(D3D12_ROOT_PARAMETER_TYPE_SRV), view(D3D12_ROOT_PARAMETER_TYPE_UAV)]).unwrap();
            let code = crate::host::compile(SOURCE, s!("main"), s!("cs_5_1")).unwrap();
            let pipeline: ID3D12PipelineState = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            for kind in [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE] {
                let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap();
                let out = host.uav_buffer(crate::hostmem::Pool::Bind, HEAP as u64).unwrap();
                let (back, read) = host.shared_buffer(crate::hostmem::Pool::ReadBack, HEAP as u64).unwrap();
                let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(kind).unwrap();
                let l: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, kind, &allocator, None).unwrap();
                l.SetComputeRootSignature(&root);
                l.SetPipelineState(&pipeline);
                l.SetComputeRootShaderResourceView(0, on.buffer.GetGPUVirtualAddress());
                l.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                l.Dispatch((HEAP / 16 / 64) as u32, 1, 1);
                l.ResourceBarrier(&[crate::host::transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                l.CopyBufferRegion(&back, 0, &out, 0, HEAP as u64);
                l.ResourceBarrier(&[crate::host::transition(&out, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                l.Close().unwrap();
                let lists = [Some(l.cast::<ID3D12CommandList>().unwrap())];
                let mut seed = 0x1234_5678_9abc_def1u64;
                let before = fence.GetCompletedValue();
                for round in 1..=300u64 {
                    // (Now and then the list before is still at it, its lines in the caches.)
                    if round % 2 == 0 {
                        queue.ExecuteCommandLists(&lists);
                    }
                    for _ in 0..200 {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        let words = 1 + (seed >> 8) as usize % 40;
                        let first = (seed >> 32) as usize % (HEAP / 8 - words);
                        title[first..first + words].iter().for_each(|w| w.store(seed ^ round, Ordering::Relaxed));
                        d.written(start + 8 * first, start + 8 * (first + words));
                    }
                    queue.ExecuteCommandLists(&lists);
                    queue.Signal(&fence, before + round).unwrap();
                    while fence.GetCompletedValue() < before + round {
                        std::thread::yield_now();
                    }
                    let got = std::slice::from_raw_parts(read.cast::<u64>(), HEAP / 8);
                    let stale = got.iter().zip(&title).filter(|(a, b)| **a != b.load(Ordering::Relaxed)).count();
                    assert_eq!(stale, 0, "round {round} of queue kind {}", kind.0);
                }
            }
            host.device.GetDeviceRemovedReason().unwrap();
        }
    }

    /// Bytes to the card with a wait and a look after every so many: what waiting less often is worth, and what
    /// the bus itself takes (no look at all).
    #[test]
    #[ignore = "a measurement (LARP_REBAR=1)"]
    fn what_the_wait_after_each_piece_costs() {
        const HEAP: usize = 32 << 20;
        let host = crate::host::host().expect("a device");
        let (_buffer, _heap, card) = host.mapped_uav_buffer_in_heap(crate::hostmem::Pool::FedHeap, HEAP as u64, 0).expect("LARP_REBAR=1");
        let title = vec![7u8; HEAP];
        for (what, len, times) in [("1.6 MB", 1_600_000usize, 12usize), ("130 KB", 130_000, 150), ("8 KB", 8_192, 2_000), ("320 bytes", 320, 20_000)] {
            let mut line = format!("{what}:");
            for piece in [8usize << 10, 32 << 10, 128 << 10, 0] {
                let size = if piece == 0 { len } else { piece.min(len) };
                let (mut now, mut look) = (vec![0u8; size], vec![0u8; size]);
                let mut took: Vec<f64> = (0..25)
                    .map(|round| {
                        let at = std::time::Instant::now();
                        for n in 0..times {
                            let from = ((n * 7919 + round) * 4096) % (HEAP - len);
                            let mut done = 0;
                            while done < len {
                                let n = (len - done).min(size);
                                // SAFETY: inside both.
                                unsafe {
                                    std::ptr::copy_nonoverlapping(title.as_ptr().add(from + done), now.as_mut_ptr(), n);
                                    std::ptr::copy_nonoverlapping(now.as_ptr(), card.add(from + done), n);
                                    if piece != 0 {
                                        written_through();
                                        std::ptr::copy_nonoverlapping(title.as_ptr().add(from + done), look.as_mut_ptr(), n);
                                        assert!(now[..n] == look[..n]);
                                    }
                                }
                                done += n;
                            }
                        }
                        written_through();
                        at.elapsed().as_secs_f64() * 1e6 / times as f64
                    })
                    .collect();
                took.sort_by(f64::total_cmp);
                line += &format!("  {} {:.2} us ({:.1} GB/s)", if piece == 0 { "no look".into() } else { format!("{} KB", piece >> 10) }, took[12], len as f64 / took[12] / 1e3);
            }
            println!("{line}");
        }
    }

    /// A frame's statements as the title makes them (10 of 1.6 MB, 90 of 130 KB, 3,900 of a line or
    /// two), by five threads: into the card's memory, and into the feed with its gathering.
    #[test]
    #[ignore = "a measurement (LARP_REBAR=1)"]
    fn what_a_frames_statements_take() {
        const HEAP: usize = 64 << 20;
        let host = crate::host::host().expect("a device");
        let (_buffer, _heap, data) = host.mapped_uav_buffer_in_heap(crate::hostmem::Pool::FedHeap, HEAP as u64, 0).expect("LARP_REBAR=1");
        let title = vec![1u8; HEAP];
        let start = title.as_ptr() as usize;
        let of = |locks: bool| Direct { start, end: start + HEAP, card: data, own: Own::new(), regions: locks.then(|| Regions::of(HEAP)) };
        let (d, looking) = (of(true), of(false));
        d.fill();
        let mut all: Vec<(usize, usize)> = Vec::new();
        all.extend((0..10).map(|i| (i * (3 << 20), 1_600_000)));
        all.extend((0..90).map(|i| ((32 << 20) + i * 200_000, 130_000)));
        all.extend((0..3_900).map(|i| ((52 << 20) + (i * 7919 % 3_900) * 2048, 64 + i % 5 * 128)));
        // (Each thread its share of every kind.)
        let shares: Vec<Vec<(usize, usize)>> = (0..5).map(|t| all.iter().copied().skip(t).step_by(5).collect()).collect();
        let run = |what: &(dyn Fn(usize, usize) + Sync), after: &mut dyn FnMut()| {
            let mut took = Vec::new();
            for _ in 0..40 {
                let gate = std::sync::Barrier::new(5);
                let longest = std::thread::scope(|s| {
                    let threads: Vec<_> = shares
                        .iter()
                        .map(|share| {
                            let gate = &gate;
                            s.spawn(move || {
                                gate.wait();
                                let at = std::time::Instant::now();
                                share.iter().for_each(|&(from, len)| what(start + from, len));
                                at.elapsed().as_secs_f64() * 1e3
                            })
                        })
                        .collect();
                    threads.into_iter().map(|t| t.join().unwrap()).sum::<f64>()
                });
                let at = std::time::Instant::now();
                after();
                took.push((longest, at.elapsed().as_secs_f64() * 1e3));
            }
            took.sort_by(|a, b| a.0.total_cmp(&b.0));
            took[20]
        };
        let (threads, _) = run(&|from, len| drop(d.written(from, from + len)), &mut || {});
        println!("into the card's memory: {threads:.2} ms over the title's threads, nothing after");
        let (threads, _) = run(&|from, len| drop(looking.written(from, from + len)), &mut || {});
        println!("the same, each looking again: {threads:.2} ms");
        crate::heapfeed::bench_statements(start, &run);
    }
}
