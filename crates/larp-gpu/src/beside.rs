//! One job of a submission's run on a second thread beside the submitting one.
//!
//! In the slow frames of a drive (40 ms, 2026-12-22) the thread that submits
//! had 33 ms of work of its own, 12 of them the textures' uploads and slots
//! and 5 the buffers' copies, one after the other though neither needs the
//! other. [`run`] hands a job to a thread that waits for one; [`Beside::join`]
//! returns when it is done, and does it itself if the thread has not begun:
//! a job never costs more than doing it in turn.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

type Job = Box<dyn FnOnce() + Send>;

struct Task {
    job: Mutex<Option<Job>>,
    done: AtomicBool,
}

impl Task {
    fn work(&self) {
        let job = self.job.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(job) = job {
            /// Done also where the job unwinds: the join must not wait for ever.
            struct Done<'a>(&'a AtomicBool);
            impl Drop for Done<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }
            let _done = Done(&self.done);
            job();
        }
    }
}

/// A job handed over ([`run`]); joined at the latest where it is dropped.
#[must_use]
pub(crate) struct Beside(Arc<Task>);

impl Beside {
    pub(crate) fn join(self) {}
}

impl Drop for Beside {
    fn drop(&mut self) {
        self.0.work();
        let mut spins = 0u32;
        while !self.0.done.load(Ordering::Acquire) {
            spins += 1;
            if spins < 4_000 { std::hint::spin_loop() } else { std::thread::yield_now() }
        }
    }
}

/// `job`, which borrows, on one of three threads kept for parts of a recording: the calling
/// thread's own part goes on meanwhile. Threads made for it each time took longer than they saved
/// (2026-12-09); 860 texture copies recorded 0.73 ms on one thread, 0.26 on three (2026-12-22,
/// `recording_copies_on_more_threads`).
///
/// # Safety
/// The answer is joined or dropped, not forgotten, before anything `job` borrows ends.
pub(crate) unsafe fn part<'a>(job: Box<dyn FnOnce() + Send + 'a>) -> Beside {
    static POOL: LazyLock<Option<Arc<crate::work_queue::WorkQueue<Arc<Task>>>>> = LazyLock::new(|| {
        crate::work_queue::spawn_pool("larp-record-parts", 3, None, crate::host::waited_for_thread, |t: Arc<Task>| {
            crate::cardzones::apart();
            t.work()
        })
    });
    // SAFETY: the job runs, if at all, before the join ends (it is taken once, there or on the
    // thread), and by the contract that is within `'a`.
    let job = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'a>, Job>(job) };
    hand(&POOL, job)
}

/// Whether jobs run beside (`LARP_SUBMIT_BESIDE=0`: all in turn).
pub(crate) fn on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_SUBMIT_BESIDE").as_deref().map(str::trim) != Ok("0"));
    *ON
}

/// `job` on another thread, from now: of two kept for a submission's textures and its buffers'
/// copies, which go at once.
pub(crate) fn run(job: Job) -> Beside {
    static POOL: LazyLock<Option<Arc<crate::work_queue::WorkQueue<Arc<Task>>>>> = LazyLock::new(|| {
        crate::work_queue::spawn_pool("larp-beside", 2, None, crate::host::frame_thread, |t: Arc<Task>| {
            crate::cardzones::apart();
            t.work()
        })
    });
    hand(&POOL, job)
}

fn hand(pool: &Option<Arc<crate::work_queue::WorkQueue<Arc<Task>>>>, job: Job) -> Beside {
    let task = Arc::new(Task { job: Mutex::new(Some(job)), done: AtomicBool::new(false) });
    if let Some(pool) = pool {
        let _ = pool.push(task.clone());
    }
    Beside(task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn a_part_runs_at_the_priority_of_the_thread_that_waits_for_it() {
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        let me = std::thread::current().id();
        // (The caller does a part itself that no helper has taken yet: until one was a helper's.)
        for _ in 0..1_000 {
            let seen = Mutex::new((me, 0));
            // SAFETY: joined below, while `seen` stands.
            let part = unsafe {
                part(Box::new(|| {
                    *seen.lock().unwrap() = (std::thread::current().id(), GetThreadPriority(GetCurrentThread()));
                }))
            };
            std::thread::sleep(std::time::Duration::from_millis(1));
            part.join();
            let (who, level) = *seen.lock().unwrap();
            if who != me {
                assert_eq!(level, 1, "above normal");
                return;
            }
        }
        panic!("no helper took a part");
    }

    #[test]
    fn a_job_is_done_once_by_the_join() {
        static RAN: AtomicU32 = AtomicU32::new(0);
        for n in 1..=2_000 {
            let beside = run(Box::new(|| {
                RAN.fetch_add(1, Ordering::Relaxed);
            }));
            if n % 3 == 0 {
                std::thread::yield_now();
            }
            beside.join();
            assert_eq!(RAN.load(Ordering::Relaxed), n);
        }
    }
}
