//! One line in the log for each frame that took much longer than those around it: what it was spent on.
//! (The lines every five seconds give totals and one longest time each, and a drive with thirteen frames of
//! 45 to 93 ms, 2026-12-25, could not be told from them.) In every build: a few atomics a submission.
//!
//! Read it so. The card far behind at the frame's start and still at its end: the card was slow. Nothing
//! before the card, and a long time ahead of the first submission or between two: the title's threads were.
//! A long wait in a submission: ours were, translating. All cores busy: too much ran beside the frame.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

/// A frame is looked at from this many microseconds on, and from so many times the usual one.
const LEAST_US: u32 = 40_000;
const TIMES: f32 = 1.6;
/// Submissions of a frame whose times are kept.
const KEPT: usize = 24;

/// When the last present returned, in microseconds ([`crate::host::now_us`]).
static BEGAN: AtomicU64 = AtomicU64::new(0);
/// The frame's submissions by the title: how many, and when each came after [`BEGAN`].
static SUBMITTED: AtomicU32 = AtomicU32::new(0);
static AT: [AtomicU32; KEPT] = [const { AtomicU32::new(0) }; KEPT];
/// Waits of submissions for our translating threads: all, the longest, and its submission's number.
static WAITED: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// When the present call came.
static PRESENTED: AtomicU32 = AtomicU32::new(0);

/// What was so at the last present: the processor's times, how far the card was behind, the usual frame.
struct Before {
    idle: u64,
    all: u64,
    own: u64,
    behind: [u64; 2],
    usual: f32,
    said: u32,
}
static BEFORE: Mutex<Before> = Mutex::new(Before { idle: 0, all: 0, own: 0, behind: [0; 2], usual: 0.0, said: 0 });

fn since() -> u32 {
    crate::host::now_us().saturating_sub(BEGAN.load(Relaxed)).min(u64::from(u32::MAX)) as u32
}

/// The title submits lists.
pub(crate) fn submitted() {
    let n = SUBMITTED.fetch_add(1, Relaxed) as usize;
    if let Some(at) = AT.get(n) {
        at.store(since(), Relaxed);
    }
}

/// A submission waited `us` for its lists to be translated.
pub(crate) fn waited(us: u64) {
    let us = us.min(u64::from(u32::MAX)) as u32;
    WAITED[0].fetch_add(us, Relaxed);
    if WAITED[1].fetch_max(us, Relaxed) < us {
        WAITED[2].store(SUBMITTED.load(Relaxed), Relaxed);
    }
}

/// The title calls present.
pub(crate) fn presenting() {
    PRESENTED.store(since(), Relaxed);
}

/// The processor's idle time and all of it, over its cores, and this program's, in 100 ns.
fn processor() -> [u64; 3] {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};
    let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    let mut t = [FILETIME::default(); 7];
    let [idle, kernel, user, a, b, own_kernel, own_user] = &mut t;
    // SAFETY: plain queries into our own values.
    unsafe {
        let _ = GetSystemTimes(Some(idle), Some(kernel), Some(user));
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, own_kernel, own_user);
    }
    // (The kernel's time holds the idle one.)
    [n(t[0]), n(t[1]) + n(t[2]), n(t[5]) + n(t[6])]
}

/// Whether a frame of `us` is told, where the usual one takes `usual` milliseconds.
fn long(us: u32, usual: f32) -> bool {
    us >= LEAST_US && us as f32 / 1e3 > usual * TIMES
}

/// Present returned, `us` after it did the frame before; `behind`: how many values each queue of the card's
/// has before it.
pub(crate) fn frame(us: u32, behind: [u64; 2]) {
    let [idle, all, own] = processor();
    let submissions = SUBMITTED.swap(0, Relaxed);
    let [waited, longest, number] = WAITED.each_ref().map(|w| w.swap(0, Relaxed));
    let presented = PRESENTED.swap(0, Relaxed);
    let mut b = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
    if crate::frame::in_world() && b.usual > 0.0 && long(us, b.usual) && b.said < 400 {
        b.said += 1;
        let at: Vec<String> = AT[..(submissions as usize).min(KEPT)].iter().map(|a| format!("{:.0}", f64::from(a.load(Relaxed)) / 1e3)).collect();
        let part = |x: u64, y: u64| 100.0 * x as f64 / y.max(1) as f64;
        let spent = all.saturating_sub(b.all);
        tracing::info!(
            "a long frame: {:.1} ms where {:.1} is usual; the title's {submissions} submissions at {} ms, its present at {:.0}, back after {:.1}; \
             waited for translated lists {:.1} ms, {:.1} at most (submission {number}); the card behind by {:?} values at its start, {behind:?} at its \
             end; the processor {:.0}% busy, {:.0}% with this program",
            f64::from(us) / 1e3,
            b.usual,
            at.join(" "),
            f64::from(presented) / 1e3,
            f64::from(us.saturating_sub(presented)) / 1e3,
            f64::from(waited) / 1e3,
            f64::from(longest) / 1e3,
            b.behind,
            100.0 - part(idle.saturating_sub(b.idle), spent),
            part(own.saturating_sub(b.own), spent),
        );
    }
    // (A long frame moves the usual one little.)
    let ms = (us as f32 / 1e3).min(100.0);
    b.usual = if b.usual == 0.0 { ms } else { b.usual + (ms.min(b.usual * 1.5) - b.usual) * 0.05 };
    (b.idle, b.all, b.own, b.behind) = (idle, all, own, behind);
    BEGAN.store(crate::host::now_us(), Relaxed);
}

#[cfg(test)]
#[test]
fn only_frames_far_over_the_usual_are_told() {
    assert!(long(93_000, 24.0) && long(45_000, 24.0));
    assert!(!long(36_000, 21.0), "one in twenty is as long: the lines every five seconds have those");
    assert!(!long(45_000, 30.0));
}
