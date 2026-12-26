//! The card's own time from one finished frame to the next, for the log: how even the pictures come, whatever the
//! processor's clock says. The times between presents are taken where the title's present call returns, and its
//! longest ones were mostly the title's own waiting before a frame's first submission, with the card some frames'
//! work behind (31 of 56 in a drive, 2026-12-26): nothing the screen showed.
//!
//! A thread of ours waits for the value each frame's work ends with and reads the clock: nothing is sent to the
//! card for it.

use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// The times between the ends of two frames since the last line, in microseconds.
static TIMES: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// A frame behind a stop (a load, the pause) starts anew.
const STOP_US: u64 = 1_000_000;

struct End(ID3D12Fence, u64);

/// A frame was presented; its work is done when `fence` reaches `value`.
pub(crate) fn presented(fence: &ID3D12Fence, value: u64) {
    static TO: OnceLock<Option<SyncSender<End>>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let (to, ends) = sync_channel::<End>(16);
        std::thread::Builder::new()
            .name("larp-card-pace".into())
            .spawn(move || {
                // SAFETY: an event of this thread's, for the run.
                let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
                let mut before = None;
                for End(fence, value) in ends {
                    // SAFETY: a live fence and event.
                    unsafe {
                        if fence.GetCompletedValue() < value {
                            if fence.SetEventOnCompletion(value, event).is_err() {
                                return;
                            }
                            WaitForSingleObject(event, 2_000);
                        }
                    }
                    let now = crate::host::now_us();
                    if let Some(us) = step(before, now) {
                        TIMES.lock().unwrap_or_else(|e| e.into_inner()).push(us);
                    }
                    before = Some(now);
                }
            })
            .ok()
            .map(|_| to)
    });
    if let Some(to) = to {
        // (Full: the card is far behind; a frame is left out.)
        let _: Result<(), TrySendError<End>> = to.try_send(End(fence.clone(), value));
    }
}

/// The time from a frame's end at `before` to the next one's at `now`; `None` with none before it or a stop between.
fn step(before: Option<u64>, now: u64) -> Option<u32> {
    let us = now.saturating_sub(before?);
    (us < STOP_US).then_some(us as u32)
}

/// The line of `times`: how long, how even, and the share of them a rate of 40 a second is held in.
fn text(mut times: Vec<u32>) -> Option<String> {
    if times.len() < 2 {
        return None;
    }
    let mut steps: Vec<u32> = times.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
    // (A twentieth over: the clock is read by a thread that has to wake.)
    let held = times.iter().filter(|&&t| t <= 26_250).count() * 100 / times.len();
    times.sort_unstable();
    steps.sort_unstable();
    let at = |v: &[u32], share: f64| f64::from(v[((v.len() - 1) as f64 * share).round() as usize]) / 1e3;
    Some(format!(
        "the card's own times between finished frames, {}: median {:.1} ms, 95th percentile {:.1}, 99th {:.1}, longest {:.1}; \
         change from one to the next: median {:.1}, 95th percentile {:.1}; within 40 a second: {held}%",
        times.len(),
        at(&times, 0.5),
        at(&times, 0.95),
        at(&times, 0.99),
        at(&times, 1.0),
        at(&steps, 0.5),
        at(&steps, 0.95),
    ))
}

/// With the frame lines.
pub(crate) fn line() {
    let times = std::mem::take(&mut *TIMES.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(text) = text(times) {
        tracing::info!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_timed_from_end_to_end_but_not_over_a_stop() {
        assert_eq!((step(None, 5_000), step(Some(0), 25_000), step(Some(1_000), 3_000_000)), (None, Some(25_000), None));
    }

    #[test]
    fn the_line_says_how_much_of_the_time_40_is_held() {
        assert_eq!(text(vec![25_000]), None);
        let said = text(vec![25_000, 25_000, 25_000, 41_000]).unwrap();
        assert!(said.contains("median 25.0 ms") && said.contains("longest 41.0") && said.contains("40 a second: 75%"), "{said}");
    }

    #[test]
    #[ignore = "needs a card"]
    fn a_frame_done_already_and_one_done_later_are_both_timed() {
        let host = crate::host::host().expect("a device");
        // SAFETY: a fence of the test's.
        let fence: ID3D12Fence = unsafe { host.device.CreateFence(1, windows::Win32::Graphics::Direct3D12::D3D12_FENCE_FLAG_NONE) }.unwrap();
        presented(&fence, 1);
        presented(&fence, 2);
        std::thread::sleep(std::time::Duration::from_millis(60));
        // SAFETY: as above.
        unsafe { fence.Signal(2) }.unwrap();
        std::thread::sleep(std::time::Duration::from_millis(60));
        let t = TIMES.lock().unwrap().clone();
        assert!(t.len() == 1 && (50_000..110_000).contains(&t[0]), "{t:?}");
    }
}
