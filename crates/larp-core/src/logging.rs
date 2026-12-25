//! One tracing setup for every binary.
//!
//! Filter with `LARP_LOG` (falls back to `RUST_LOG`), e.g.
//! `LARP_LOG=larp_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `LARP_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, TryLockError};
use std::time::{Duration, Instant};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `LARP_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `larp`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,larp=debug"
} else {
    "info"
};

pub fn init() {
    let filter = std::env::var("LARP_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT));
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(Behind),
        )
        .try_init();
}

/// Lines not written yet, in order.
static WAITING: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static MORE: Condvar = Condvar::new();
/// Held while lines are taken from [`WAITING`] and written, which keeps their order.
static OUT: Mutex<()> = Mutex::new(());
/// Whether the thread that writes runs.
static WRITER: AtomicBool = AtomicBool::new(false);
/// Bytes from which whoever logs writes them itself: the thread does not keep up.
const MOST: usize = 4 << 20;

/// Standard error, written by a thread of its own: the report of every fifth second was written by
/// the thread that shows the title's frames, which stood up to 55 ms in it when the file did not
/// take it at once (2026-12-23). An error is written before its call returns, with all before it.
struct Behind;

struct Line {
    now: bool,
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Behind {
    type Writer = Line;

    fn make_writer(&'a self) -> Line {
        Line { now: false }
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Line {
        Line { now: *meta.level() == tracing::Level::ERROR }
    }
}

impl Write for Line {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        waiting.extend_from_slice(bytes);
        self.now |= waiting.len() > MOST;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if self.now || !writer() {
            flush();
        } else {
            MORE.notify_one();
        }
    }
}

/// Starts the thread at the first line; whether it runs.
fn writer() -> bool {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let made = std::thread::Builder::new().name("larp-log".into()).spawn(|| {
            loop {
                let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
                while waiting.is_empty() {
                    waiting = MORE.wait(waiting).unwrap_or_else(|e| e.into_inner());
                }
                drop(waiting);
                write_waiting(OUT.lock().unwrap_or_else(|e| e.into_inner()));
            }
        });
        WRITER.store(made.is_ok(), Ordering::Release);
    });
    WRITER.load(Ordering::Acquire)
}

fn write_waiting(_out: std::sync::MutexGuard<'_, ()>) {
    let lines = std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner()));
    let _ = std::io::stderr().write_all(&lines);
}

/// Everything logged so far is written: before the process ends, and behind an error. Gives up
/// after a second, as a thread that has ended may hold the lock.
pub fn flush() {
    let began = Instant::now();
    loop {
        match OUT.try_lock() {
            Ok(out) => return write_waiting(out),
            Err(TryLockError::Poisoned(e)) => return write_waiting(e.into_inner()),
            Err(TryLockError::WouldBlock) if began.elapsed() > Duration::from_secs(1) => return,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_leaves_nothing_waiting() {
        for n in 0..200 {
            let mut line = Line { now: n % 50 == 49 };
            line.write_all(b"").unwrap();
            drop(line);
        }
        flush();
        assert!(WAITING.lock().unwrap().is_empty());
        assert!(writer());
    }
}
