//! The console's audio chips as threads of ours: Opus packets (`super::apu`) and reverb blocks
//! (`super::dsp`) are worked on beside the title's mixer, not in its calls.
//!
//! The title's mixer has a block of sound to make every few milliseconds and is heard to crackle when
//! it is late. On the console it only hands packets and blocks to the chips and takes results up later
//! (a reverb block one block later). Worked on in its calls they were 10 of the 26 to 30 ms it was
//! busy in every 33 (2026-12-23). `LARP_AUDIO_ASYNC=0`: in its calls, as before. (After VODKA, which
//! moved them first, and larpcity #3858.)
//!
//! A stream's work goes to one worker in the order it was given.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;

/// MXCSR's flush-to-zero (results) and denormals-are-zero (inputs).
const FLUSH: u32 = 0x8000 | 0x0040;

/// This thread takes numbers near zero for zero: what its float mode was. For threads of ours that
/// make sound; the title's keep their own mode. (As sound dies away reverbs hold such numbers, slow on
/// some processors: on a Zen 3 a block took 10 to 14% longer, not the many times said of others.)
pub(crate) fn flush_denormals() -> Option<u32> {
    let mut was = 0u32;
    // SAFETY: reads and writes this thread's own SSE control word; only the two bits change.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut was, options(nostack));
        let now = was | FLUSH;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const now, options(nostack));
    }
    Some(was)
}

/// The float mode [`flush_denormals`] found, back.
pub(crate) fn float_mode_back(was: Option<u32>) {
    if let Some(was) = was {
        // SAFETY: a control word this thread had.
        unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const was, options(nostack)) };
    }
}

/// Whether packets and blocks go to the workers (not in tests, which look at results at once).
pub(crate) fn beside() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !cfg!(test) && std::env::var("LARP_AUDIO_ASYNC").as_deref().map(str::trim) != Ok("0");
        tracing::info!(on, "audio: Opus packets and reverb blocks on threads beside the title's mixer (LARP_AUDIO_ASYNC)");
        on
    })
}

/// What a kind of work's queue did since the last [`report`], in microseconds.
pub(crate) struct Counts {
    what: &'static str,
    /// Longer than this from being given to being done is said as late.
    late_us: u64,
    jobs: AtomicU64,
    worked: AtomicU64,
    longest_wait: AtomicU64,
    longest_work: AtomicU64,
    late: AtomicU64,
}

impl Counts {
    pub(crate) const fn new(what: &'static str, late_us: u64) -> Counts {
        const NONE: AtomicU64 = AtomicU64::new(0);
        Counts { what, late_us, jobs: NONE, worked: NONE, longest_wait: NONE, longest_work: NONE, late: NONE }
    }

    fn add(&self, given: Instant, begun: Instant) {
        let (wait, work) = ((begun - given).as_micros() as u64, begun.elapsed().as_micros() as u64);
        self.jobs.fetch_add(1, Relaxed);
        self.worked.fetch_add(work, Relaxed);
        self.longest_wait.fetch_max(wait, Relaxed);
        self.longest_work.fetch_max(work, Relaxed);
        self.late.fetch_add(u64::from(wait + work > self.late_us), Relaxed);
        report_each_ten_seconds();
    }

    fn line(&self) -> Option<String> {
        let [jobs, worked, wait, work, late] =
            [&self.jobs, &self.worked, &self.longest_wait, &self.longest_work, &self.late].map(|c| c.swap(0, Relaxed));
        (jobs > 0).then(|| {
            format!(
                "{} {jobs} taking {:.1} ms in all, the longest wait {:.2} ms and work {:.2} ms, {late} over {} ms",
                self.what,
                worked as f64 / 1e3,
                wait as f64 / 1e3,
                work as f64 / 1e3,
                self.late_us / 1000
            )
        })
    }
}

/// Packets are taken up a few milliseconds later at the soonest; a reverb block one block (21 ms) later.
pub(crate) static PACKETS: Counts = Counts::new("Opus packets", 5_000);
pub(crate) static BLOCKS: Counts = Counts::new("reverb blocks", 10_000);

/// The title's mixer by the reverb blocks it hands over, one stream's every 21.3 ms: how often one came
/// late, and the longest time between two.
static MIXER_LATE: AtomicU64 = AtomicU64::new(0);
static MIXER_LONGEST: AtomicU64 = AtomicU64::new(0);

/// A stream's block came `us` after its last one.
pub(crate) fn mixer_came(us: u64) {
    // (Longer than a third of a second: the stream was not fed meanwhile.)
    if us < 330_000 {
        MIXER_LONGEST.fetch_max(us, Relaxed);
        MIXER_LATE.fetch_add(u64::from(us > 32_000), Relaxed);
    }
}

/// XMA voices whose input ran out and went on when more came (`super::audio`): each was a click.
static WENT_ON: AtomicU64 = AtomicU64::new(0);

pub(crate) fn voice_went_on() {
    WENT_ON.fetch_add(1, Relaxed);
}

/// From the workers as they work: a line of what they did and how late the mixer was.
fn report_each_ten_seconds() {
    static FROM: OnceLock<Instant> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(10_000);
    let now = FROM.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let next = NEXT.load(Relaxed);
    if now < next || NEXT.compare_exchange(next, now + 10_000, Relaxed, Relaxed).is_err() {
        return;
    }
    let lines: Vec<String> = [&PACKETS, &BLOCKS].into_iter().filter_map(Counts::line).collect();
    let (late, longest) = (MIXER_LATE.swap(0, Relaxed), MIXER_LONGEST.swap(0, Relaxed));
    if !lines.is_empty() {
        tracing::info!(
            "audio since the last line: {}; the mixer's blocks came at most {:.1} ms apart (21.3 is even), {late} over 32 ms; XMA voices out of \
             input that went on {}",
            lines.join("; "),
            longest as f64 / 1e3,
            WENT_ON.swap(0, Relaxed)
        );
    }
}

/// Threads of ours for one kind of work.
pub(crate) struct Workers<J>(Vec<Sender<(Instant, J)>>);

impl<J: Send + 'static> Workers<J> {
    /// `count` of them, above every thread but the title's mixer, named `name`.
    pub(crate) fn new(name: &str, count: usize, counts: &'static Counts, run: fn(J)) -> Workers<J> {
        let queues = (0..count)
            .filter_map(|n| {
                let (to, from) = channel::<(Instant, J)>();
                let made = std::thread::Builder::new().name(format!("{name}-{n}")).spawn(move || {
                    flush_denormals();
                    // SAFETY: this thread's own priority.
                    #[cfg(windows)]
                    unsafe {
                        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
                        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                    }
                    while let Ok((given, job)) = from.recv() {
                        let begun = Instant::now();
                        run(job);
                        counts.add(given, begun);
                    }
                });
                match made {
                    Ok(_) => Some(to),
                    Err(e) => {
                        tracing::warn!(error = %e, "audio: a worker thread could not be made");
                        None
                    }
                }
            })
            .collect();
        Workers(queues)
    }

    /// `job` of `stream`, behind the stream's earlier ones; done here if there is no thread for it.
    pub(crate) fn give(&self, stream: usize, job: J, run: fn(J)) {
        if self.0.is_empty() {
            return run(job);
        }
        if let Err(back) = self.0[stream % self.0.len()].send((Instant::now(), job)) {
            run(back.0.1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_near_zero_are_zero_until_the_mode_is_back() {
        let tiny = std::hint::black_box(1e-39f32);
        let half = || std::hint::black_box(std::hint::black_box(tiny) * 0.5);
        assert_ne!(half(), 0.0);
        let was = flush_denormals();
        assert_eq!(half().to_bits(), 0);
        float_mode_back(was);
        assert_ne!(half(), 0.0);
    }

    #[test]
    fn a_streams_work_is_done_in_order() {
        static DONE: std::sync::Mutex<Vec<(usize, u32)>> = std::sync::Mutex::new(Vec::new());
        static SEEN: Counts = Counts::new("test", 1);
        fn run((stream, n): (usize, u32)) {
            DONE.lock().unwrap().push((stream, n));
        }
        let workers = Workers::new("test", 3, &SEEN, run);
        for n in 0..200 {
            (0..5).for_each(|stream| workers.give(stream, (stream, n), run));
        }
        while DONE.lock().unwrap().len() < 1000 {
            std::thread::yield_now();
        }
        let done = DONE.lock().unwrap();
        for stream in 0..5 {
            assert!(done.iter().filter(|d| d.0 == stream).map(|d| d.1).eq(0..200));
        }
        let none: Workers<(usize, u32)> = Workers(Vec::new());
        drop(done);
        none.give(9, (9, 9), run);
        assert_eq!(DONE.lock().unwrap().last(), Some(&(9, 9)));
    }
}
