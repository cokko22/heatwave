//! Where the title's recording threads spend their time in the layer: each
//! command list method of the title's, timed by the clock from its call to
//! its return and summed over the threads, as ms a frame with the frame-rate
//! line (`crate::host`). The draw state's work (`crate::list::with_state`)
//! is timed as a whole too: what of it is not a draw's, a dispatch's or a
//! mesh dispatch's is the state setters' (tables, constants, views, targets).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// What a timed call was.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// The draw state's work, every setter and command through it.
    State = 0,
    Draw,
    Dispatch,
    Mesh,
    Barrier,
    Copy,
    Pipeline,
    ResetClose,
    Indirect,
    // Inside the commands: `crate::draw::State::bind` and its parts.
    Bind,
    BindTables,
    BindSamplers,
    BindMemory,
    BindRootViews,
    BindHeapTables,
    // Inside the tables: `crate::draw::State::stand` and its per-entry work.
    Stand,
    ListEntry,
    ReadEntry,
    BytesWord,
    PutList,
}

const KINDS: usize = Kind::PutList as usize + 1;

/// Nanoseconds and calls of each kind since the last [`line`].
static NS: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static CALLS: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];

/// Whether the calls are timed: opt-in, `LARP_RECORD_TIMES=1`. Some
/// 350,000 calls a frame each read the clock twice and the line's other
/// counts hash every fresh table's records (`crate::draw::TABLE_REPEATS`):
/// work for the measure alone.
pub(crate) fn on() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_RECORD_TIMES").as_deref().map(str::trim) == Ok("1"));
    *ON
}

/// A call being timed: its time is added when it goes (none where the
/// calls are not timed, [`on`]).
pub(crate) struct Timed(Kind, Option<Instant>);

thread_local! {
    /// This thread's sums not yet added to [`NS`] and [`CALLS`], and its
    /// calls since it last added them: eight recording threads adding to the
    /// shared sums at every call (some 350,000 a frame) kept their cache
    /// line moving between the cores.
    static LOCAL: std::cell::RefCell<([u64; KINDS], [u64; KINDS], u32)> =
        const { std::cell::RefCell::new(([0; KINDS], [0; KINDS], 0)) };
}

/// Calls a thread times before it adds its sums to the shared ones.
const FLUSH_EVERY: u32 = 1024;

impl Drop for Timed {
    fn drop(&mut self) {
        let Some(start) = self.1 else { return };
        let ns = start.elapsed().as_nanos() as u64;
        let k = self.0 as usize;
        LOCAL.with_borrow_mut(|(ns_local, calls, n)| {
            ns_local[k] += ns;
            calls[k] += 1;
            *n += 1;
            if *n >= FLUSH_EVERY {
                *n = 0;
                for i in 0..KINDS {
                    if calls[i] != 0 {
                        NS[i].fetch_add(std::mem::take(&mut ns_local[i]), Relaxed);
                        CALLS[i].fetch_add(std::mem::take(&mut calls[i]), Relaxed);
                    }
                }
            }
        });
    }
}

/// Times the call of `kind` until the guard goes.
#[inline]
pub(crate) fn time(kind: Kind) -> Timed {
    Timed(kind, on().then(Instant::now))
}

/// The kinds' times since the last call as ms a frame over `frames`, with
/// calls a frame.
pub(crate) fn line(frames: f64) -> String {
    let frames = frames.max(1.0);
    let take = |k: Kind| {
        let ns = NS[k as usize].swap(0, Relaxed) as f64;
        let n = CALLS[k as usize].swap(0, Relaxed) as f64;
        (ns / 1e6 / frames, n / frames)
    };
    let state = take(Kind::State);
    let draw = take(Kind::Draw);
    let dispatch = take(Kind::Dispatch);
    let mesh = take(Kind::Mesh);
    let rest: Vec<(f64, f64, &str)> = [
        (Kind::Barrier, "barriers"),
        (Kind::Copy, "copies"),
        (Kind::Pipeline, "pipeline sets"),
        (Kind::ResetClose, "list resets and closes"),
        (Kind::Indirect, "indirect executions"),
    ]
    .into_iter()
    .map(|(k, name)| {
        let (ms, n) = take(k);
        (ms, n, name)
    })
    .collect();
    // The commands' own time is inside the state's (they go through it), and
    // so is the pipeline sets', the indirect executions' and the resets'
    // (a close does not: counted with the resets, a slight overcount).
    let through: (f64, f64) = rest
        .iter()
        .filter(|r| matches!(r.2, "pipeline sets" | "indirect executions" | "list resets and closes"))
        .fold((0.0, 0.0), |a, r| (a.0 + r.0, a.1 + r.1));
    let setters = (state.0 - draw.0 - dispatch.0 - mesh.0 - through.0).max(0.0);
    let setter_calls = (state.1 - draw.1 - dispatch.1 - mesh.1 - through.1).max(0.0);
    let mut parts = vec![
        format!("state setters {setters:.2} ({setter_calls:.0} calls)"),
        format!("draws {:.2} ({:.0})", draw.0, draw.1),
        format!("mesh dispatches {:.2} ({:.0})", mesh.0, mesh.1),
        format!("dispatches {:.2} ({:.0})", dispatch.0, dispatch.1),
    ];
    parts.extend(rest.iter().map(|(ms, n, name)| format!("{name} {ms:.2} ({n:.0})")));
    let all = setters + draw.0 + mesh.0 + dispatch.0 + rest.iter().map(|r| r.0).sum::<f64>();
    let inner: Vec<String> = [
        (Kind::Bind, "bind"),
        (Kind::BindTables, "descriptor tables"),
        (Kind::BindSamplers, "sampler tables"),
        (Kind::BindMemory, "title memory ready"),
        (Kind::BindRootViews, "root views"),
        (Kind::BindHeapTables, "heap buffer and shift tables"),
        (Kind::Stand, "table lists stood or built"),
        (Kind::ListEntry, "entries resolved"),
        (Kind::ReadEntry, "entries made readable"),
        (Kind::BytesWord, "bytes' place looks"),
        (Kind::PutList, "lists put in scratch"),
    ]
    .into_iter()
    .map(|(k, name)| {
        let (ms, n) = take(k);
        format!("{name} {ms:.2} ({n:.0})")
    })
    .collect();
    format!(
        "the title's recording in the layer as ms a frame (summed over its threads; calls a frame): all {all:.2}; {};          inside the commands: {}",
        parts.join(", "),
        inner.join(", ")
    ) + &{
        let [hit, miss] = [0, 1].map(|i| crate::draw::MEMO_COUNTS[i].swap(0, Relaxed) as f64 / frames);
        let why: Vec<String> = (1..8)
            .map(|i| format!("{:.0}", crate::draw::MEMO_WHY[i].swap(0, Relaxed) as f64 / frames))
            .collect();
        let [fresh, repeat] = [0, 1].map(|i| crate::draw::TABLE_REPEATS[i].swap(0, Relaxed) as f64 / frames);
        format!("; fresh tables built {fresh:.0} a frame new, {repeat:.0} repeating one built before in the list") +
        &format!(
            "; table lists taken from the memo {hit:.0} a frame, made {miss:.0} (why made: no memo, other list, other              live/heap, counts moved, key length, table, selected entry: {})",
            why.join("/")
        )
    }
}
