//! The longest recording jobs first (`LARP_PHASE_ORDER=0`: the title's order).
//!
//! The title's render thread hands the frame's parallel render phases to its recording threads in
//! waves, through a ring of jobs each thread takes the next of, and waits for a wave's last job
//! before it goes on. The jobs are of very different lengths, and one of the long ones taken late
//! runs on alone: in the frames of 35 to 44 ms of a drive (2026-12-23, 922 frames sampled) one
//! thread of the eight was at work for 4.8 ms a frame and two for 2.7, with the render thread, and
//! then the card, waiting; 8.7 ms a frame in all were lost to jobs unevenly spread.
//!
//! So a thread that comes for a job takes the longest that can begin, by what each took in the
//! frames before, where it is long and longer than the next in line. Which thread records what,
//! and when, was never fixed; the lists go to the card in the title's order as before, and nothing
//! of a phase is changed. Kept from the title's way:
//! - a job whose phase waits for another (its semaphore not free) is never moved ahead;
//! - the others keep their order among themselves;
//! - two threads at least take jobs in the title's order, so that the first lists of the frame,
//!   which the card waits for, are not left for last, and a phase others wait for is come to;
//! - no job crosses the end of its wave (the empty entries behind it).
//!
//! The idea and the title's places are LarpCeption's (larpalpatin, v2) by way of VODKA's
//! `subrender.rs` (GPL-3.0-or-later). Their splits of the lighting phase and of phase 11 are left
//! out on purpose: they change what is recorded, and had faults in the picture.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::time::Instant;

use larp_game::hooks::PhaseQueue;

/// A job this long (microseconds) may go ahead of the title's order. Moving short ones only costs.
const LONG_US: u32 = 1_000;
/// Threads that always take the next in line.
const IN_ORDER: usize = 2;
/// The ring's entries.
const RING: usize = 128;

/// A job in line: whether it can begin, and how long it took lately (0: not known).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Job {
    ready: bool,
    us: u32,
}

/// Which of the wave's `jobs` in line a thread takes (its place; 0 is the next in line), with
/// `ahead` jobs under way that were moved ahead and `threads` recording threads.
fn choose(jobs: &[Job], ahead: usize, threads: usize) -> usize {
    if jobs.len() < 2 || ahead + IN_ORDER >= threads {
        return 0;
    }
    let mut best = 0;
    for (i, job) in jobs.iter().enumerate().skip(1) {
        if job.ready && (best == 0 || job.us > jobs[best].us) {
            best = i;
        }
    }
    // One that can begin instead of a wait; else only a long one, longer than the next in line.
    let head = jobs[0];
    if best != 0 && head.ready && (jobs[best].us < LONG_US || jobs[best].us <= head.us) { 0 } else { best }
}

/// Brings the entry `job` places behind the next in line to its place in `ring`, the ones between
/// each one back. The next in line is the entry behind `read`.
fn bring(ring: &mut [usize; RING], read: usize, job: usize) {
    let at = |i: usize| (read + 1 + i) % RING;
    let taken = ring[at(job)];
    for i in (1..=job).rev() {
        ring[at(i)] = ring[at(i - 1)];
    }
    ring[at(0)] = taken;
}

/// How long the phases took lately, by their function and number.
struct Lengths([(AtomicU64, AtomicU32); 1024]);

impl Lengths {
    fn slot(&self, key: u64, make: bool) -> Option<&AtomicU32> {
        let from = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 54) as usize;
        for i in 0..32 {
            let (k, us) = &self.0[(from + i) % self.0.len()];
            match k.load(Acquire) {
                now if now == key => return Some(us),
                0 if !make => return None,
                0 => match k.compare_exchange(0, key, AcqRel, Acquire) {
                    Ok(_) => return Some(us),
                    Err(now) if now == key => return Some(us),
                    Err(_) => {}
                },
                _ => {}
            }
        }
        None
    }

    fn of(&self, key: u64) -> u32 {
        self.slot(key, false).map_or(0, |us| us.load(Relaxed))
    }

    /// A quarter of the way to the new length each time, never down to 0 (not known).
    fn took(&self, key: u64, us: u32) {
        let Some(slot) = self.slot(key, true) else { return };
        let us = us.clamp(1, 100_000);
        let old = slot.load(Relaxed);
        slot.store(if old == 0 { us } else { (old * 3 + us).div_ceil(4) }, Relaxed);
    }
}

static LENGTHS: Lengths = Lengths([const { (AtomicU64::new(0), AtomicU32::new(0)) }; 1024]);

static QUEUE: std::sync::OnceLock<(usize, PhaseQueue)> = std::sync::OnceLock::new();
/// Jobs under way that were moved ahead.
static AHEAD: AtomicUsize = AtomicUsize::new(0);
/// Since the last line: jobs moved ahead for their length, and those because the next in line had to wait.
static MOVED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

thread_local! {
    /// The job this thread took was moved ahead.
    static MINE_AHEAD: Cell<bool> = const { Cell::new(false) };
}

/// What names a phase from frame to frame, never 0. A phase: its semaphore (0: none), its function
/// at 8, its number at 0x1C.
///
/// # Safety
/// `phase` is a live phase of the title's.
unsafe fn key(phase: usize, base: usize) -> u64 {
    // SAFETY: by contract.
    let (function, number) = unsafe { (((phase + 8) as *const usize).read(), ((phase + 0x1C) as *const u32).read()) };
    (function.wrapping_sub(base) as u64) << 32 | u64::from(number & 0x7FFF_FFFF) << 1 | 1
}

/// In place of a recording thread's taking of the ring's lock, before it takes the next job.
extern "system" fn lock_and_choose(mutex: usize) -> usize {
    let Some(&(base, q)) = QUEUE.get() else { std::process::abort() };
    // SAFETY: the function the call named.
    let lock: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + q.lock) };
    let locked = lock(mutex);
    let word = |rva: usize| {
        // SAFETY: a word of the title's data, written under the lock held here.
        unsafe { ((base + rva) as *const u32).read_volatile() as usize }
    };
    let (count, read, threads) = (word(q.count), word(q.read), word(q.workers));
    if !(2..=RING).contains(&count) || read > RING || AHEAD.load(Relaxed) + IN_ORDER >= threads {
        return locked;
    }
    // SAFETY: the ring, which only the holder of its lock touches.
    let ring = unsafe { &mut *((base + q.ring) as *mut [usize; RING]) };
    let mut jobs = [Job::default(); RING];
    let mut n = 0;
    while n < count {
        let job = ring[(read + 1 + n) % RING];
        if job == 0 {
            break;
        }
        // SAFETY: a job in the ring names its phase, both live until it has run.
        jobs[n] = unsafe {
            let phase = (job as *const usize).read();
            if phase == 0 {
                break;
            }
            let semaphore = (phase as *const usize).read();
            // (Taken by counting up; at 0 or above the taker waits.)
            let ready = semaphore == 0 || (*(semaphore as *const AtomicI32)).load(Acquire) < 0;
            Job { ready, us: LENGTHS.of(key(phase, base)) }
        };
        n += 1;
    }
    let taken = choose(&jobs[..n], AHEAD.load(Relaxed), threads);
    if taken != 0 {
        bring(ring, read, taken);
        AHEAD.fetch_add(1, Relaxed);
        MINE_AHEAD.set(true);
        MOVED[usize::from(!jobs[0].ready)].fetch_add(1, Relaxed);
    }
    locked
}

/// In place of a recording thread's call that runs the job it took.
extern "system" fn run_job(job: usize, context: usize, compute: usize) -> usize {
    let Some(&(base, q)) = QUEUE.get() else { std::process::abort() };
    // SAFETY: the job this thread took names its phase.
    let key = unsafe {
        let phase = (job as *const usize).read();
        (phase != 0).then(|| key(phase, base))
    };
    // SAFETY: the function the call named, with its arguments.
    let run: extern "system" fn(usize, usize, usize) -> usize = unsafe { std::mem::transmute(base + q.run) };
    let ahead = MINE_AHEAD.take();
    LOAD.lock().unwrap_or_else(|e| e.into_inner()).moved(1, Instant::now());
    let began = Instant::now();
    let result = run(job, context, compute);
    let ended = Instant::now();
    if ahead {
        AHEAD.fetch_sub(1, Relaxed);
    }
    if let Some(key) = key {
        LENGTHS.took(key, (ended - began).as_micros().min(u128::from(u32::MAX)) as u32);
    }
    let line = LOAD.lock().unwrap_or_else(|e| e.into_inner()).moved(-1, ended);
    if let Some(line) = line {
        say(line);
    }
    result
}

/// For how long how many threads were at work at once.
struct Load {
    now: usize,
    since: Option<Instant>,
    /// Microseconds with so many at work.
    us: [u64; 9],
    said: Option<(Instant, u64)>,
}

static LOAD: Mutex<Load> = Mutex::new(Load { now: 0, since: None, us: [0; 9], said: None });

impl Load {
    /// One more or one fewer at work; every five seconds what was summed, with the frames.
    fn moved(&mut self, by: isize, at: Instant) -> Option<([u64; 9], u64)> {
        if let Some(since) = self.since {
            self.us[self.now.min(8)] += at.saturating_duration_since(since).as_micros() as u64;
        }
        (self.now, self.since) = (self.now.saturating_add_signed(by), Some(at));
        let frame = larp_hle::frames();
        let &mut (said, from) = self.said.get_or_insert((at, frame));
        if by > 0 || at.saturating_duration_since(said).as_secs() < 5 {
            return None;
        }
        self.said = Some((at, frame));
        Some((std::mem::take(&mut self.us), frame.saturating_sub(from)))
    }
}

fn say((us, frames): ([u64; 9], u64)) {
    let frames = frames.max(1) as f64;
    let at_work: Vec<String> = (1..9).map(|n| format!("{n}: {:.1}", us[n] as f64 / 1e3 / frames)).collect();
    let [long, waits] = MOVED.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames);
    let mut longest: Vec<(u32, u64)> =
        LENGTHS.0.iter().map(|(k, us)| (us.load(Relaxed), k.load(Relaxed))).filter(|l| l.0 >= LONG_US).collect();
    longest.sort_unstable_by_key(|l| std::cmp::Reverse(l.0));
    let longest: Vec<String> = longest
        .iter()
        .take(10)
        .map(|&(us, key)| format!("+{:#x}/{} {:.1}", key >> 32, (key as u32) >> 1, f64::from(us) / 1e3))
        .collect();
    tracing::info!(
        "recording jobs: ms a frame by how many threads record at once {}; taken ahead a frame {long:.1} for their length, \
         {waits:.1} as the next in line had to wait; the longest, ms: {}",
        at_work.join(", "),
        longest.join(", ")
    );
}

/// Places the hooks, if it is a build whose places we have. Before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    if std::env::var("LARP_PHASE_ORDER").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("recording jobs: in the title's order (LARP_PHASE_ORDER=0)");
        return;
    }
    let Some(q) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.phase_queue) else {
        tracing::warn!("hook: none for this build (recording jobs); they are taken in the title's order");
        return;
    };
    if QUEUE.set((base, q)).is_err() {
        return;
    }
    // SAFETY: the places are for this exact image (its hash), mapped at `base`, and compared with it;
    // the hooks have the functions' signatures; no title code runs yet. The timing alone changes
    // nothing, so it goes in first.
    let placed = unsafe {
        larp_loader::call_site(base + q.run_call.0, &q.run_call.1, run_job as *const () as usize)
            .and_then(|()| larp_loader::call_site(base + q.lock_call.0, &q.lock_call.1, lock_and_choose as *const () as usize))
    };
    match placed {
        Ok(()) => tracing::info!("recording jobs: the longest that can begin first (LARP_PHASE_ORDER=0: the title's order)"),
        Err(e) => tracing::warn!("recording jobs: {e}; they are taken in the title's order"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(us: u32) -> Job {
        Job { ready: true, us }
    }

    #[test]
    fn a_long_job_goes_ahead_and_a_short_or_waiting_one_does_not() {
        assert_eq!(choose(&[job(200), job(9_000), job(12_000)], 0, 8), 2);
        assert_eq!(choose(&[job(200), job(900), job(300)], 0, 8), 0, "none is long");
        assert_eq!(choose(&[job(5_000), job(5_000)], 0, 8), 0, "a tie stays in order");
        assert_eq!(choose(&[job(200), Job { ready: false, us: 9_000 }], 0, 8), 0, "it could not begin");
        assert_eq!(choose(&[job(200)], 0, 8), 0);
        assert_eq!(choose(&[], 0, 8), 0);
        // The next in line would wait: one that can begin is taken, long or not.
        assert_eq!(choose(&[Job { ready: false, us: 9_000 }, job(0), job(50)], 0, 8), 2);
        assert_eq!(choose(&[Job { ready: false, us: 9_000 }; 3], 0, 8), 0, "none can begin");
    }

    #[test]
    fn two_threads_keep_the_titles_order() {
        let jobs = [job(100), job(9_000)];
        assert_eq!((0..8).map(|ahead| choose(&jobs, ahead, 8)).collect::<Vec<_>>(), [1, 1, 1, 1, 1, 1, 0, 0]);
        assert_eq!(choose(&jobs, 0, 2), 0);
    }

    #[test]
    fn bringing_a_job_ahead_keeps_the_others_order_round_the_rings_end() {
        for read in [0, 3, 120, 126, 127] {
            for job in 0..9 {
                let mut ring = [usize::MAX; RING];
                for i in 0..9 {
                    ring[(read + 1 + i) % RING] = i;
                }
                bring(&mut ring, read, job);
                let line: Vec<usize> = (0..9).map(|i| ring[(read + 1 + i) % RING]).collect();
                let mut wanted: Vec<usize> = (0..9).filter(|&i| i != job).collect();
                wanted.insert(0, job);
                assert_eq!(line, wanted, "read {read}, job {job}");
                assert_eq!(ring.iter().filter(|&&e| e == usize::MAX).count(), RING - 9);
            }
        }
    }

    #[test]
    fn lengths_are_kept_by_phase_and_follow_what_they_take() {
        let lengths = Lengths([const { (AtomicU64::new(0), AtomicU32::new(0)) }; 1024]);
        assert_eq!(lengths.of(77), 0);
        for k in 1..=200u64 {
            lengths.took(k << 32 | 1, k as u32 * 10);
        }
        assert!((1..=200u64).all(|k| lengths.of(k << 32 | 1) == k as u32 * 10));
        for _ in 0..40 {
            lengths.took(5 << 32 | 1, 4_000);
        }
        assert_eq!(lengths.of(5 << 32 | 1), 4_000);
        for _ in 0..80 {
            lengths.took(5 << 32 | 1, 0);
        }
        assert!((1..5).contains(&lengths.of(5 << 32 | 1)), "known, if short");
    }

    /// A wave of eight threads taking jobs, by the title's order and by ours: every job runs once,
    /// no thread takes one that cannot begin while another can, and the wave ends sooner.
    #[test]
    fn a_wave_ends_sooner() {
        let wave = |jobs: &[u32], ours: bool| -> u32 {
            let mut line: Vec<u32> = jobs.to_vec();
            let mut free: Vec<(u32, bool)> = vec![(0, false); 8];
            let mut done = 0;
            while !line.is_empty() {
                let t = (0..8).min_by_key(|&t| free[t].0).unwrap();
                let now = free[t].0;
                let ahead = free.iter().filter(|f| f.1 && f.0 > now).count();
                let look: Vec<Job> = line.iter().map(|&us| job(us)).collect();
                let pick = if ours { choose(&look, ahead, 8) } else { 0 };
                let us = line.remove(pick);
                free[t] = (now + us, pick != 0);
                done += 1;
            }
            assert_eq!(done, jobs.len());
            free.iter().map(|f| f.0).max().unwrap()
        };
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let (mut before, mut after) = (0u64, 0u64);
        for _ in 0..500 {
            // Some long phases among many short ones, in no order.
            let jobs: Vec<u32> = (0..40)
                .map(|_| if next() % 6 == 0 { 3_000 + (next() % 8_000) as u32 } else { 50 + (next() % 900) as u32 })
                .collect();
            before += u64::from(wave(&jobs, false));
            after += u64::from(wave(&jobs, true));
        }
        println!("a wave: {} us in the title's order, {} the longest first", before / 500, after / 500);
        assert!(after * 100 < before * 95);
    }
}
