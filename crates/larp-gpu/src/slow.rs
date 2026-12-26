//! Calls of the title's that held a thread long ([`LIMIT_MS`]), said by name with what in them took the
//! time: a list translated behind its recording (`crate::list::thin`) that stands at one call for a
//! tenth of a second has the submission, and the frame, stand with it (180 ms at every entry into the
//! world, 2026-12-23). In every build; a call costs the reading of the processor's own counter.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// The shortest call said, and the shortest part of one kept, in milliseconds.
pub(crate) const LIMIT_MS: u64 = 8;
/// A millisecond in [`ticks`], by the slowest processor ([`LIMIT`]).
const PART: u64 = 2_500_000;
/// Lines said in a minute (80 a run were gone 25 s into the world).
const SAID_MOST: u64 = 15;

thread_local! {
    /// This thread's long parts: when each ended and what it took, in [`ticks`].
    static PARTS: RefCell<Vec<(&'static str, u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// The processor's counter: some nanoseconds to read, at one rate on all of its cores.
#[inline]
pub(crate) fn ticks() -> u64 {
    // SAFETY: every x86-64 processor has it.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// [`LIMIT_MS`] in [`ticks`], by the slowest processor that runs this (2.5 GHz): [`said`] looks again.
pub(crate) const LIMIT: u64 = LIMIT_MS * 2_500_000;

thread_local! {
    /// When this thread began its list, and what it had run on a processor by then: both in [`ticks`].
    static LIST_BEGAN: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// What this thread has run on a processor so far, in [`ticks`].
fn ran() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    // SAFETY: this thread's own handle and a place for the number.
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
    cycles
}

/// This thread begins a list: [`said`] tells how long it was off the processor since. (One question of
/// the system a list, not one a call.)
pub(crate) fn list_begins() {
    LIST_BEGAN.set((ticks(), ran()));
}

/// Of the time from `began` to `now`, what the thread did not run: it waited, or another had its place.
fn off(began: (u64, u64), now: (u64, u64)) -> u64 {
    now.0.saturating_sub(began.0).saturating_sub(now.1.saturating_sub(began.1))
}

#[test]
fn a_thread_that_sleeps_is_off_the_processor_and_one_that_works_is_on_it() {
    let began = (ticks(), ran());
    std::thread::sleep(std::time::Duration::from_millis(30));
    let slept = (ticks(), ran());
    assert!(off(began, slept) > (slept.0 - began.0) / 10 * 9);
    // (The best of several: the machine may be busy.)
    let least = (0..20)
        .map(|_| {
            let began = (ticks(), ran());
            while ticks() - began.0 < 2_000_000 {
                std::hint::spin_loop();
            }
            let now = (ticks(), ran());
            off(began, now) as f64 / (now.0 - began.0) as f64
        })
        .fold(1.0, f64::min);
    assert!(least < 0.2, "{least}");
}

/// `lock`, taken: where another thread has it, the wait is a part ([`part`]) named `what`.
#[inline]
pub(crate) fn locked<'a, T>(what: &'static str, lock: &'a std::sync::Mutex<T>) -> std::sync::MutexGuard<'a, T> {
    match lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => part(what, || lock.lock().unwrap_or_else(|e| e.into_inner())),
    }
}

/// `work`, kept for [`said`] as a part named `what` if it was long. (Two readings of the counter: it
/// stands around what runs thousands of times a frame.)
#[inline]
pub(crate) fn part<T>(what: &'static str, work: impl FnOnce() -> T) -> T {
    let began = ticks();
    let out = work();
    let ended = ticks();
    if ended.wrapping_sub(began) >= PART {
        keep(what, began, ended);
    }
    out
}

#[cold]
fn keep(what: &'static str, began: u64, ended: u64) {
    PARTS.with_borrow_mut(|p| {
        if p.len() >= 64 {
            p.clear();
        }
        p.push((what, ended, ended.saturating_sub(began)));
    });
}

/// The plan of a submission's steps on the card began at `from` ([`ticks`]) and is done, for `lists`
/// lists: said if it took a millisecond and more, with what it went through (`sizes`: the lists' steps,
/// the flights before it, the ranges those write, and the same by copy). At most 40 a run.
pub(crate) fn planned(from: u64, lists: usize, sizes: impl FnOnce() -> [usize; 4]) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let took = ticks().wrapping_sub(from);
    if took < PART || SAID.fetch_add(1, Relaxed) >= 40 {
        return;
    }
    let [steps, flights, written, by_copy] = sizes();
    tracing::info!(
        lists, steps, flights, written, by_copy,
        "a submission's plan for the card took {:.1} million ticks of the processor's counter (one of them is 0.2 to 0.4 ms)",
        took as f64 / 1e6
    );
}

/// A call of kind `what` held this thread since `from` ([`ticks`]), [`LIMIT`] and more.
#[cold]
pub(crate) fn said(what: &str, from: u64) {
    /// The counter against the clock, from the first of these on.
    static AT: std::sync::OnceLock<(u64, Instant)> = std::sync::OnceLock::new();
    static SAID: AtomicU64 = AtomicU64::new(0);
    let now = (ticks(), Instant::now());
    let began = LIST_BEGAN.get();
    let away = if began.0 == 0 { 0 } else { off(began, (now.0, ran())) };
    let &(ticks0, at0) = AT.get_or_init(|| {
        std::thread::sleep(std::time::Duration::from_millis(1));
        now
    });
    let elapsed = at0.elapsed().as_secs_f64() * 1e3;
    let rate = ticks().wrapping_sub(ticks0) as f64 / elapsed.max(0.5);
    let ms = now.0.saturating_sub(from) as f64 / rate;
    let mut parts: Vec<(&str, u64)> = Vec::new();
    PARTS.with_borrow_mut(|p| {
        for (what, _, took) in p.drain(..).filter(|p| p.1 >= from) {
            let us = (took as f64 / rate * 1e3) as u64;
            match parts.iter_mut().find(|p| p.0 == what) {
                Some(had) => had.1 += us,
                None => parts.push((what, us)),
            }
        }
    });
    static MINUTE: AtomicU64 = AtomicU64::new(0);
    let minute = at0.elapsed().as_secs() / 60;
    if MINUTE.swap(minute, Relaxed) != minute {
        SAID.store(0, Relaxed);
    }
    if ms < LIMIT_MS as f64 || SAID.fetch_add(1, Relaxed) >= SAID_MOST {
        return;
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.1));
    let parts: Vec<String> = parts.iter().map(|(what, us)| format!("{what} {:.1}", *us as f64 / 1e3)).collect();
    tracing::info!(
        thread = std::thread::current().name().unwrap_or("?"),
        "a call held its thread: {what} {ms:.1} ms; of it: {}; since its list began the thread was off the processor {:.1} ms",
        if parts.is_empty() { "nothing known".to_owned() } else { parts.join(", ") },
        away as f64 / rate
    );
}

/// Since when each thread that translates stands at one call ([`ticks`]; 0: at none).
static STANDING: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

/// This thread's place in [`STANDING`] while it translates.
pub(crate) struct Standing(Option<&'static AtomicU64>);

impl Standing {
    pub(crate) fn here() -> Standing {
        thread_local! {
            static MINE: usize = {
                static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                NEXT.fetch_add(1, Relaxed)
            };
        }
        Standing(STANDING.get(MINE.with(|m| *m)))
    }

    /// A call begins at `now`.
    #[inline]
    pub(crate) fn at(&self, now: u64) {
        if let Some(place) = self.0 {
            place.store(now, Relaxed);
        }
    }
}

impl Drop for Standing {
    fn drop(&mut self) {
        self.at(0);
    }
}

/// How long a call stands before every thread's stack is taken, and how often in a run.
const STANDS_MS: u64 = 40;
const TAKEN_MOST: u32 = 3;

/// Has `dump` (`larp_loader::dump_stacks_at_once`) print every thread's stack, all stopped at one
/// moment, when a call of the world's has stood for [`STANDS_MS`]: [`said`] tells that a call was
/// long, not what it waited for (all eight threads stood 79 ms behind one that stood 155,
/// 2026-12-24). At most [`TAKEN_MOST`] times a run, and only with `LARP_STAND_STACKS=1`: with every
/// thread stopped, a look at one that another stopped one held in the kernel did not come back for 3.8
/// seconds, and the game stood (2026-12-24).
pub fn stacks_when_standing(dump: fn()) {
    if std::env::var("LARP_STAND_STACKS").as_deref().map(str::trim) != Ok("1") {
        return;
    }
    let work = move || {
        let mut taken = 0;
        let (from, at) = (ticks(), Instant::now());
        while taken < TAKEN_MOST {
            std::thread::sleep(std::time::Duration::from_millis(8));
            if !crate::frame::in_world() {
                continue;
            }
            let ran = at.elapsed().as_millis().max(1) as u64;
            let now = ticks();
            let limit = now.wrapping_sub(from) / ran * STANDS_MS;
            let stood = STANDING.iter().map(|s| s.load(Relaxed)).filter(|&s| s != 0 && now.saturating_sub(s) >= limit).count();
            if stood == 0 {
                continue;
            }
            taken += 1;
            tracing::info!("{stood} of the threads that translate stand at one call for {STANDS_MS} ms; every thread's stack at this moment:");
            dump();
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    };
    let _ = std::thread::Builder::new().name("larp-stand".into()).spawn(work);
}

/// What the layer asked of the system lately that may have it stop the card: kind, when, how much.
static EVENTS: std::sync::Mutex<std::collections::VecDeque<(&'static str, Instant, u64)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
const EVENTS_KEPT: usize = 4096;

/// Notes one, for [`around`]: `amount` in bytes.
pub(crate) fn event(what: &'static str, amount: u64) {
    let mut events = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if events.len() >= EVENTS_KEPT {
        events.pop_front();
    }
    events.push_back((what, Instant::now(), amount));
}

/// What was noted ([`event`]) from `from` to `to`: by kind, how many and their megabytes.
pub(crate) fn around(from: Instant, to: Instant) -> String {
    let events = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut kinds: Vec<(&str, u64, u64)> = Vec::new();
    for &(what, _, amount) in events.iter().filter(|e| e.1 >= from && e.1 <= to) {
        match kinds.iter_mut().find(|k| k.0 == what) {
            Some(k) => (k.1, k.2) = (k.1 + 1, k.2 + amount),
            None => kinds.push((what, 1, amount)),
        }
    }
    if kinds.is_empty() {
        return "nothing noted".to_owned();
    }
    let kinds: Vec<String> = kinds.iter().map(|(what, n, bytes)| format!("{n} {what} ({:.1} MB)", *bytes as f64 / 1048576.0)).collect();
    kinds.join(", ")
}

/// Makes what the layer makes of its own at first use (programs compiled from their source, 40 to 300 ms
/// each) on a thread beside, as the host's device is there: asked for first by a list of the world's
/// first frames, the frame stood for all of it. `LARP_WARM_OWN=0`: at first use, as before.
pub(crate) fn warm() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("LARP_WARM_OWN").as_deref().map(str::trim) == Ok("0") {
            return;
        }
        let work = || {
            let Some(host) = crate::host::host() else { return };
            let time = |make: &dyn Fn()| {
                let began = Instant::now();
                make();
                began.elapsed().as_secs_f64() * 1e3
            };
            let rt = time(&|| crate::rt::warm());
            let copies = time(&|| {
                host.card_ready();
            });
            let clamp = time(&|| {
                crate::indirect::own_pipeline();
            });
            let queries = time(&|| crate::querypool::warm());
            let detile = time(&|| {
                crate::detile_gpu::made();
            });
            tracing::info!(
                "the layer's own programs made ahead (LARP_WARM_OWN=0 off), ms: ray tracing {rt:.0}, copies in the card's memory \
                 {copies:.0}, indirect clamp {clamp:.0}, detiling {detile:.0}, host queries {queries:.0}"
            );
        };
        if let Err(e) = std::thread::Builder::new().name("larp-warm-own".into()).spawn(work) {
            tracing::warn!(error = %e, "the layer's own programs are made at first use");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_noted_is_told_by_its_time() {
        let before = Instant::now();
        event("test heaps", 3 << 20);
        event("test heaps", 1 << 20);
        let after = Instant::now();
        assert!(around(before, after).contains("2 test heaps (4.0 MB)"));
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert!(!around(Instant::now(), Instant::now()).contains("test heaps"));
    }

    #[test]
    fn a_thread_stands_only_while_it_translates() {
        let here = Standing::here();
        let place = here.0;
        here.at(7);
        assert!(place.is_none_or(|p| p.load(Relaxed) == 7));
        drop(here);
        assert!(place.is_none_or(|p| p.load(Relaxed) == 0));
    }

    /// A long call is timed right by the processor's counter, with its parts and none of an earlier call's.
    #[test]
    fn parts_are_the_calls_own() {
        part("before", || std::thread::sleep(std::time::Duration::from_millis(3)));
        std::thread::sleep(std::time::Duration::from_millis(2));
        let from = ticks();
        part("within", || std::thread::sleep(std::time::Duration::from_millis(12)));
        part("short", || ());
        PARTS.with_borrow(|p| assert_eq!(p.iter().map(|p| p.0).collect::<Vec<_>>(), ["before", "within"]));
        assert!(ticks() - from >= 12 * 1_000_000, "12 ms is more than 12 million ticks");
        said("test", from);
        PARTS.with_borrow(|p| assert!(p.is_empty(), "taken by the line"));
    }
}
