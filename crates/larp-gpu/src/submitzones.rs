//! The submit path's zones in the profiler (builds that are its client,
//! `larp_tracy::ON`; nothing otherwise): the title's queue calls and
//! present, the frame event wait, the layer's places around a submission
//! ([`enter`]), the stages of a submission one after another inside it
//! ([`submission`], [`to`]), and the waits and host calls inside those
//! ([`within`], [`host`]).
//!
//! A place entered is a zone until its guard goes; a stage is a zone from
//! its [`to`] until the next one or the end of the place it is in. A place
//! entered inside a stage is a zone inside the stage's, its own stages end
//! with it, and the stage goes on after it: zones end in the order they
//! began.
//! A reader of the trace finds the frames by "the title's present".
//!
//! In every build the same places and stages are also timed by the clock
//! ([`line`]): each place's time with the places entered inside it taken
//! out, summed over the threads, and the layer's own host calls
//! ([`host`]), as ms a frame with the frame-rate line.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;
use larp_tracy::Zone;

/// The places, by number ([`Place`]'s order).
const PLACES: usize = Place::FrameWait as usize + 1;

/// Microseconds spent in each place since the last [`line`], and in the
/// layer's own host calls.
static US: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
static HOST_US: AtomicU64 = AtomicU64::new(0);
/// The longest single stay in each place since the last [`line`]: what a long frame was.
static LONGEST_US: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
/// Microseconds of `texture_send`'s parts: the mip handles' send (with the
/// store's trim and moves), the events' drain, the due slots, the lingered.
pub(crate) static TEXTURE_PARTS_US: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Of the events' drain: microseconds of reading what no texture worker had (and waiting for
/// those they were in), and of making the slots the events wrote; and those slots. The rest is the copies' list.
pub(crate) static DRAIN_SUB_US: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The mip handles' send, in parts: microseconds of the store's trim and
/// compaction, of recording and sending the handles' copies, of making the
/// slots that show them again; and the ops and the slots made again.
pub(crate) static MIP_PARTS_US: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// The mip handles' copies, in steps: microseconds of the queue's order
/// against compute flights, of working out the commands (the textures had
/// or made), of recording them, of closing and sending the list, of what
/// follows (the handles' bookkeeping, the lists kept, the buffers retired).
pub(crate) static MIP_SUB_US: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Nanoseconds of the landed lists' resets (`crate::list::recycle`): their recording's state, their
/// upload memory, what the host list held and its allocators.
pub(crate) static LAND_PARTS_NS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Microseconds of `small_send`'s parts (with copy batching): the sends
/// taken, the pieces' tile mappings, the copies recorded and sent, the
/// retirement, the readback objects' list, the submission's tile send after.
pub(crate) static SMALL_PARTS_US: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

thread_local! {
    /// The place or stage this thread's clock runs for, and since when.
    static CLOCK: Cell<Option<(Place, Instant)>> = const { Cell::new(None) };
}

/// The clock stops for the place it ran for (its time added) and runs for
/// `next` from now; what it ran for is returned.
fn clock_to(next: Option<Place>) -> Option<Place> {
    let now = Instant::now();
    // (A wait for the frame and the lander's own work hold up no submission.)
    crate::whereat::at(match next {
        None | Some(Place::FrameWait | Place::Land) => 0,
        Some(p) => p as u8 + 1,
    });
    CLOCK.with(|c| {
        let before = c.replace(next.map(|p| (p, now)));
        before.map(|(p, at)| {
            let took = now.duration_since(at).as_micros() as u64;
            US[p as usize].fetch_add(took, Relaxed);
            LONGEST_US[p as usize].fetch_max(took, Relaxed);
            p
        })
    })
}

/// Names of the places for [`line`].
const NAMES: [&str; PLACES] = [
    "submission lock",
    "plan_card_order",
    "late_blocked",
    "sweep",
    "make_waiting",
    "write-watch asking",
    "steps",
    "preludes",
    "flushes",
    "snapshots",
    "pieces_send",
    "texture_send",
    "small_send",
    "card_before",
    "execute and signal",
    "after the send",
    "waited-for submission",
    "title ExecuteCommandLists",
    "execute_late join",
    "execute_late wait under 256 lists",
    "land",
    "release_held",
    "title present",
    "title queue Signal",
    "title queue Wait",
    "frame event wait",
];

/// The places' times since the last call, as ms a frame over `frames`,
/// largest first (those under 0.05 ms left out), and the host calls'.
pub(crate) fn line(frames: f64) -> String {
    let frames = frames.max(1.0);
    let mut parts: Vec<(f64, &str)> =
        US.iter().zip(NAMES).map(|(us, name)| (us.swap(0, Relaxed) as f64 / 1000.0 / frames, name)).collect();
    let host = HOST_US.swap(0, Relaxed) as f64 / 1000.0 / frames;
    let [mips, drain, due, lingered] =
        std::array::from_fn::<f64, 4, _>(|i| TEXTURE_PARTS_US[i].swap(0, Relaxed) as f64 / 1000.0 / frames);
    let small: Vec<String> = ["taken", "tiles", "copies", "retired", "readback list", "tile send"]
        .iter()
        .zip(&SMALL_PARTS_US)
        .map(|(name, us)| format!("{name} {:.2}", us.swap(0, Relaxed) as f64 / 1000.0 / frames))
        .collect();
    let land: Vec<String> = ["state", "uploads", "list and allocators"]
        .iter()
        .zip(&LAND_PARTS_NS)
        .map(|(name, ns)| format!("{name} {:.2}", ns.swap(0, Relaxed) as f64 / 1e6 / frames))
        .collect();
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    let listed: Vec<String> =
        parts.iter().filter(|p| p.0 >= 0.05).map(|(ms, name)| format!("{name} {ms:.2}")).collect();
    let mut longest: Vec<(u64, &str)> =
        LONGEST_US.iter().zip(NAMES).map(|(us, name)| (us.swap(0, Relaxed), name)).filter(|l| l.0 >= 5_000 && l.1 != "frame event wait").collect();
    longest.sort_unstable_by(|a, b| b.cmp(a));
    longest.truncate(4);
    let longest: Vec<String> = longest.iter().map(|(us, name)| format!("{name} {:.1}", *us as f64 / 1000.0)).collect();
    format!(
        "the submit path's places as ms a frame (summed over threads, places inside others taken out): {}; of them \
         the layer's own host calls {host:.2}; texture_send's parts: mip handles {mips:.2}, events' drain \
         {drain:.2} [read {:.2}, slots {:.2} for {:.0}], due slots {due:.2}, lingered {lingered:.2} (mip handles: trim and compaction {:.2}, copies          {:.2} [order {:.2}, commands {:.2}, recording {:.2}, close and send {:.2}, after {:.2}], slots made again          {:.2}; {:.0} ops, {:.0} slots); small_send's parts: {}; land's parts: {}; the fed heap's copies          recorded as queued {:.0} a frame, recordings stopped {:.1}; the fed heap's pages: {:.2} ms a frame making \
         copies ({:.0} ranges into {:.0} copies, {:.0} pages; gaps filled {:.0} KB); longest single stays, ms: {}",
        listed.join(", "),
        DRAIN_SUB_US[0].swap(0, Relaxed) as f64 / 1000.0 / frames,
        DRAIN_SUB_US[1].swap(0, Relaxed) as f64 / 1000.0 / frames,
        DRAIN_SUB_US[2].swap(0, Relaxed) as f64 / frames,
        MIP_PARTS_US[0].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_PARTS_US[1].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_SUB_US[0].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_SUB_US[1].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_SUB_US[2].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_SUB_US[3].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_SUB_US[4].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_PARTS_US[2].swap(0, Relaxed) as f64 / 1000.0 / frames,
        MIP_PARTS_US[3].swap(0, Relaxed) as f64 / frames,
        MIP_PARTS_US[4].swap(0, Relaxed) as f64 / frames,
        small.join(", "),
        land.join(", "),
        crate::heapfeed::REC_COUNTS[0].swap(0, Relaxed) as f64 / frames,
        crate::heapfeed::REC_COUNTS[1].swap(0, Relaxed) as f64 / frames,
        crate::heapfeed::PAGE_COUNTS[0].swap(0, Relaxed) as f64 / 1000.0 / frames,
        crate::heapfeed::PAGE_COUNTS[1].swap(0, Relaxed) as f64 / frames,
        crate::heapfeed::PAGE_COUNTS[2].swap(0, Relaxed) as f64 / frames,
        crate::heapfeed::PAGE_COUNTS[3].swap(0, Relaxed) as f64 / frames,
        crate::heapfeed::PAGE_COUNTS[4].swap(0, Relaxed) as f64 / 1024.0 / frames,
        longest.join(", ")
    )
}

/// A place or stage that has a zone.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    // `Host::submit`, stage by stage.
    /// Waiting for the submission lock.
    Lock,
    /// `plan_card_order`.
    Plan,
    /// `late_blocked` and the settle or wait it asks for.
    Blocked,
    /// The sweep, with the settle made for it.
    Sweep,
    /// `make_waiting`, `shadow::preparing`.
    Begin,
    /// The one write-watch asking, its rechecks and the settles they ask for.
    AskOnce,
    /// `run_deferred` of each list (with its planned fills' wait).
    Steps,
    /// `prelude` of each list.
    Preludes,
    /// `Batch::flush`.
    Flush,
    /// `ask_once_end`, `take_snapshots`, the settle for card results.
    Snapshots,
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,
    /// The host's `ExecuteCommandLists` of the lists, its `Signal`, the
    /// card clock's signal.
    Execute,
    /// After the send: the ranges the flight declares, until the return.
    After,
    /// A submission that is waited for: from its execute to the return.
    Sync,
    // Outside `Host::submit`.
    /// The title's `ExecuteCommandLists`, outside what is below.
    Queue,
    /// `execute_late` around its submission: joining the line of flights.
    Join,
    /// `execute_late` after the join: the settle or wait it asks for
    /// (fewer than 256 lists in the air; bottom-of-pipe writes).
    Most,
    /// `land`: landed flights' lists reset and kept.
    Land,
    /// `queue::release_held`, outside the submissions it makes.
    Release,
    /// The title's present, outside the above.
    Present,
    /// The title's queue `Signal`.
    Signal,
    /// The title's queue `Wait`.
    Wait,
    /// The frame event wait (`frame::wait`, sleeping to the tick).
    FrameWait,
}

/// A wait or host call inside a place ([`within`]).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Waiting for flights to land, or for the card.
    Landings,
    /// Waiting for the submission lock outside a submission.
    Lock,
    /// A host call of the layer's own: list resets and closes,
    /// `ExecuteCommandLists`, `UpdateTileMappings`, signals.
    Host,
}

thread_local! {
    /// The zone of the stage this thread is in.
    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };
}

fn of(place: Place) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Queue => at!("the title's ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under 256 lists"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("the title's present"),
        Place::Signal => at!("the title's queue Signal"),
        Place::Wait => at!("the title's queue Wait"),
        Place::FrameWait => at!("frame event wait"),
    })
}

/// A place's zone and the stage it interrupts, until the guard goes.
#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
    /// The place the clock ran for before, which it runs for again.
    clock: Option<Place>,
}

/// In `place` until the guard goes.
pub(crate) fn enter(place: Place) -> Opened {
    let clock = clock_to(Some(place));
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, clock };
    }
    let zone = of(place);
    let outer = STAGE.with(|s| s.take());
    Opened { zone: Some(zone), outer, clock }
}

/// `Host::submit` until the guard goes: its first stage is the lock.
pub(crate) fn submission() -> Opened {
    let clock = clock_to(Some(Place::Lock));
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, clock };
    }
    let zone = larp_tracy::zone!("submission");
    let outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    Opened { zone: Some(zone), outer, clock }
}

impl Drop for Opened {
    fn drop(&mut self) {
        clock_to(self.clock);
        if !larp_tracy::ON {
            return;
        }
        // Its last stage, then itself, then the stage it interrupted
        // goes on: zones end in the order they began.
        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

/// The next stage of a submission (or the next part of a place).
pub(crate) fn to(place: Place) {
    clock_to(Some(place));
    if !larp_tracy::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

/// A wait or host call, a zone until it goes.
pub(crate) fn within(kind: Kind) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match kind {
        Kind::Landings => at!("wait: landings or the card"),
        Kind::Lock => at!("wait: the submission lock"),
        Kind::Host => at!("host call"),
    })
}

/// `f`, a host call of the layer's own ([`Kind::Host`]).
pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    let at = Instant::now();
    let r = f();
    HOST_US.fetch_add(at.elapsed().as_micros() as u64, Relaxed);
    r
}
