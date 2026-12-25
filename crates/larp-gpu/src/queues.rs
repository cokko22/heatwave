//! The host's two queues. The title has one graphics queue and four
//! compute queues, ordered against each other only by its own fences (its
//! value waits and bottom-of-pipe writes, and its queue fences). Its
//! graphics queue's submissions run on host queue [`GRAPHICS`], those of
//! its compute queues on [`COMPUTE`], one host queue for the four, in the
//! order they are submitted.
//!
//! The copies into buffers in the card's memory that a title event says
//! are final and that no list still to run depends on as they were (the
//! fed graphics heap, buffer objects, taken buffers, the pieces' bytes)
//! go to the copy queue (`crate::host::Host::copy_send`, `pieces_send`);
//! every submission's
//! queue goes behind its fence, and neither host queue waits for the other
//! on their account. Everything else of the layer's own that goes to the
//! card ahead of a submission's lists (the readback objects' bytes,
//! textures, the sends to copies in the card's memory, the card copies
//! between host copies) goes to [`GRAPHICS`],
//! whichever queue the lists run on: those sends are numbered and ordered
//! on one queue (`crate::shadow`'s notes on the relay, `QUEUE_ORDER` in `crate::host`),
//! and the relay's fetch of card copies' pieces is ordered among them
//! there. A submission's lists run on its own host queue with their
//! preludes (the fills on the card), the copies behind them and the compare
//! of copies in the card's memory.
//!
//! The two queues are ordered against each other by host fence waits
//! (`ID3D12CommandQueue::Wait` on the other queue's fence, at a value
//! already signalled), each placed by `crate::host::Host::order`, only
//! where something asks ([`WHY_TITLE`] to [`WHY_FETCH`]), the same way
//! round for both queues where the reason is what both lists touch:
//! - a value wait of the title's that a flight's bottom-of-pipe write
//!   meets;
//! - a title list with a wait for earlier work: behind everything sent to
//!   the other queue before it;
//! - a texture or a range of a host copy both touch, one writing it, or
//!   what the layer's copies on the card, its compare or its fills read
//!   and the other writes, or two compares;
//! - a texture a submission does not write that the layer's copy of a
//!   texture read back takes to the copy layout and back: behind a flight
//!   of the other queue that names it, and, as a flight may read it
//!   through a view picked from a heap (not tracked), behind every flight
//!   of the other queue unless the newest names it (`crate::host`
//!   `untold`);
//! - the other way round, a flight of the other queue whose copy back
//!   takes a texture to the copy layout and back, which the submission
//!   does not name and may reach through a view picked from a heap: behind
//!   the whole flight, where the title's waits put the submission behind a
//!   mark inside it (the copy back follows the flight's marks) or the
//!   flight does not write the texture (`crate::host` `bracketed`). The
//!   layout changes the title's barriers state order nothing here: they
//!   stand where they stand on the console (`crate::barriers`), and the
//!   title orders them by its fences;
//! - the layer's sends to the graphics queue: one goes behind every
//!   compute flight the card may still run (what their shaders read
//!   through views picked from a heap is not tracked); compute lists go
//!   behind every send before them (the graphics queue's fence is
//!   signalled behind a submission's sends), so a compute submission with
//!   sends of its own goes behind everything sent to the graphics queue
//!   before it;
//! - the relay's fetch of card copies' pieces (on the graphics queue,
//!   behind every compute flight sent before it): compute lists sent after
//!   it go behind it, so that it never reads a piece a later flight is
//!   writing.
//!
//! Settles and the title's fence waits order the queues on the CPU: what
//! they wait for has run.

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT,
};

/// The host queue of the title's graphics queue, of the layer's own sends,
/// presents and synchronous submissions.
pub(crate) const GRAPHICS: usize = 0;
/// The host queue of the title's compute queues.
pub(crate) const COMPUTE: usize = 1;

/// The type of host queue [`COMPUTE`]. A second direct queue takes the
/// host lists as they are made (all direct) and every resource state the
/// layer moves textures to. A compute queue (`D3D12_COMMAND_LIST_TYPE_COMPUTE`)
/// would need the compute queues' host lists and their preludes made of
/// that type, and no move to or from a state of the graphics stages
/// (targets, depth, pixel-shader reads) on them. The waits between the
/// queues are fence waits, which a compute queue takes as they are.
pub(crate) fn compute_type() -> D3D12_COMMAND_LIST_TYPE {
    if async_compute() { D3D12_COMMAND_LIST_TYPE_COMPUTE } else { D3D12_COMMAND_LIST_TYPE_DIRECT }
}

/// `LARP_ASYNC_COMPUTE=1`: the title's compute queues run on a compute queue of the host's, whose
/// work the card does beside the graphics queue's, as the console does; two direct queues take
/// turns. Their lists, preludes and lists behind are then compute ones ([`crate::host::HostList::compute`])
/// and their barriers name nothing of the graphics stages (`crate::barriers`), after VODKA's
/// `LARP_ASYNC_COMPUTE` and its fix of the devices removed by those (#206). The title uses its
/// compute queue only with the five recording threads it was built with (`apps/larp` `subrender.rs`).
pub fn async_compute() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !one() && std::env::var("LARP_ASYNC_COMPUTE").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "host queues: the title's compute queue on a compute queue of the host's (LARP_ASYNC_COMPUTE=1)");
        on
    })
}

/// The kind (`crate::allocators`) of the lists sent to the compute queue (`compute`) or the graphics one.
pub(crate) fn list_kind(compute: bool) -> usize {
    if compute && async_compute() { crate::allocators::COMPUTE } else { crate::allocators::DIRECT }
}

/// The title's queue kind (`D3D12_COMMAND_LIST_TYPE`: 2 compute) as the
/// host queue its submissions run on.
pub(crate) fn for_kind(kind: u32) -> usize {
    if kind == 2 && !one() { COMPUTE } else { GRAPHICS }
}

/// `LARP_ONE_QUEUE=1`: the title's compute queues' submissions run on
/// the graphics host queue too, in the order they are submitted, to tell
/// whether a fault needs the two queues.
fn parse_one_queue(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

fn one() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_one_queue(std::env::var("LARP_ONE_QUEUE").ok().as_deref());
        if on {
            tracing::info!("host queues: one (LARP_ONE_QUEUE=1); the title's compute queues' submissions run on the graphics host queue");
        }
        on
    })
}

/// `LARP_SMALL_JOBS_IN_LINE=0`: off. The parts of the title's compute lists between two waits that run
/// nothing but [`IN_LINE`] go to the graphics queue, in their place.
///
/// Why: the graphics queue waits for them at once, so nothing is won beside it, and each change of the
/// queues costs what the fences take to be seen: the light atlas of the particles, 45 us of work before the
/// fog, had the card stand for 150 to 200 us in every frame (RX 6650 XT, 2026-12-25; from its end to the
/// graphics queue's next work alone 122).
///
/// How the order stays the title's: such a part begins and ends with a barrier on everything, as a call may
/// join it with its neighbours; it goes behind all that was sent to the compute queue before it, and what
/// goes there later behind it ([`IN_LINE_SENT`]); who waits for a value it writes waits for the graphics
/// queue's fence, as for any flight's (`crate::queue`).
pub(crate) fn in_line() -> bool {
    in_line_level() > 0
}

/// 0: off; 1: [`IN_LINE`]; 2 (`all`, for tests): any program.
fn in_line_level() -> u8 {
    static LEVEL: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| match std::env::var("LARP_SMALL_JOBS_IN_LINE").as_deref().map(str::trim) {
        _ if !async_compute() => 0,
        Ok("0") => 0,
        Ok("all") => 2,
        _ => 1,
    });
    *LEVEL
}

/// Whether a part that runs program `hash` may run in line ([`in_line`]).
pub(crate) fn runs_in_line(hash: &str) -> bool {
    in_line_level() == 2 || IN_LINE.contains(&hash)
}

/// The programs of [`in_line`]: `ptfx_CS_lightAtlas_Sprite` and `ptfx_CS_lightAtlas_NonLocalLights_Sprite`.
const IN_LINE: [&str; 2] = ["2561af9577c47289", "cabb87599722e59a"];

/// The graphics queue's fence value behind the last part sent there by [`in_line`].
pub(crate) static IN_LINE_SENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Such parts since the last line.
pub(crate) static IN_LINE_PARTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// By wait of a list, whether what stands between it and the next runs in line: some dispatch there, and each
/// by a program that may. `calls`: the list's, in order.
pub(crate) fn parts_in_line(calls: impl Iterator<Item = PartCall>) -> Vec<bool> {
    let mut parts: Vec<(bool, bool)> = Vec::new();
    let mut may = false;
    for call in calls {
        match call {
            PartCall::Pipeline(it) => may = it,
            PartCall::Waits => parts.push((false, true)),
            PartCall::Works => {
                if let Some(p) = parts.last_mut() {
                    *p = (true, p.1 && may);
                }
            }
            PartCall::Otherwise => {
                if let Some(p) = parts.last_mut() {
                    p.1 = false;
                }
            }
        }
    }
    parts.into_iter().map(|(works, all)| works && all).collect()
}

/// A call of a compute list to [`parts_in_line`]: a pipeline set (whether it may), a wait for a value, a
/// dispatch, or work of another kind.
pub(crate) enum PartCall {
    Pipeline(bool),
    Waits,
    Works,
    Otherwise,
}

#[cfg(test)]
#[test]
fn only_parts_of_the_small_jobs_alone_run_in_line() {
    use PartCall::*;
    let of = |calls: Vec<PartCall>| parts_in_line(calls.into_iter());
    // Before the first wait nothing does; a part without work neither.
    assert_eq!(of(vec![Pipeline(true), Works, Waits, Works, Works, Waits, Waits]), [true, false, false]);
    // Another program or a copy in it, before or behind; the pipeline stands on over a wait.
    assert_eq!(of(vec![Waits, Pipeline(true), Works, Pipeline(false), Works, Waits, Works]), [false, false]);
    assert_eq!(of(vec![Waits, Otherwise, Pipeline(true), Works, Waits, Works]), [false, true]);
}

/// The other host queue.
pub(crate) const fn other(queue: usize) -> usize {
    1 - queue
}

/// A host queue's name for the log.
pub(crate) fn name(queue: usize) -> &'static str {
    if queue == COMPUTE { "compute" } else { "graphics" }
}

/// Why a host queue was told to wait for the other ([`waited`]): a value
/// wait of the title's met by a flight's bottom-of-pipe write.
pub(crate) const WHY_TITLE: usize = 0;
/// Its lists, or the layer's work in them (copies on the card, the
/// compare of copies in the card's memory, fills on the card), touch a
/// texture or a range of a host copy that a flight of the other queue
/// touches, one of the two writing it (a texture: or taking it to a copy
/// layout and back for a copy back).
pub(crate) const WHY_SHARED: usize = 1;
/// The layer's sends to the graphics queue: there, a send ahead of its
/// lists (readback objects' bytes and textures up, card copies, the
/// relay's fetch, tile mappings) touching what a compute
/// flight names; on
/// the compute queue, the lists behind the sends before them. (The copy
/// queue's are not waits for the other queue.)
pub(crate) const WHY_SEND: usize = 2;
/// A send on the graphics queue, or a texture a submission does not write
/// that the layer takes to a copy layout and back, where the layer cannot
/// tell whether a flight of the other queue
/// reads it (views picked from a heap by a computed index are not
/// tracked): behind every flight of the other queue. Or a texture a flight
/// of the other queue takes to a copy layout and back that the
/// submission may reach so: behind that flight.
pub(crate) const WHY_UNTOLD: usize = 3;
/// A title list with a wait for earlier work (its setup lists, run before
/// a list that reuses a transient page another queue released): behind
/// everything submitted before it on the other host queue.
pub(crate) const WHY_SETUP: usize = 4;
/// On the compute queue: behind the relay's fetch of card copies' pieces
/// on the graphics queue (a wait on the relay's own fence).
pub(crate) const WHY_FETCH: usize = 5;
/// The reasons counted.
const WHYS: usize = 6;

/// Diagnostics, since the last report, per host queue: the title's
/// submissions prepared for it, the `ExecuteCommandLists` of their lists,
/// of them those sent with work of the other queue the card may still run
/// that the queue was not told to wait for, the waits for the other queue
/// it was told by reason. (Any build: [`async_line`].)
static COUNTS: [[std::sync::atomic::AtomicU64; 3 + WHYS]; 2] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 3 + WHYS] }; 2];
/// Since the last report, per host queue: of the submissions
/// that were told to wait for [`WHY_UNTOLD`] by them, the textures
/// `crate::host`'s `untold` found in the submissions, and those its
/// `bracketed` found in the other queue's flights.
static UNTOLD: [[std::sync::atomic::AtomicU64; 2]; 2] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; 2];
/// Since the last report: the graphics queue's waits for
/// [`WHY_UNTOLD`] asked by a send of the layer's, by the send's kind (the
/// `SEND_` places).
static UNTOLD_SENDS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

/// The kinds of the layer's sends to the graphics queue that go behind the
/// compute flights (`crate::host::Host::graphics_send`): the readback
/// objects' bytes, the texture events' uploads, the mip handles' copies,
/// the uploads into title texture objects, the sends to copies in the
/// card's memory with the card copies between host copies, and the tile
/// mappings of reserved buffers taken out (`crate::sparse`).
pub(crate) const SEND_READBACK: usize = 0;
pub(crate) const SEND_EVENT_TEXTURES: usize = 1;
pub(crate) const SEND_MIP_HANDLES: usize = 2;
pub(crate) const SEND_OBJECT_TEXTURES: usize = 3;
pub(crate) const SEND_COPIES: usize = 4;
pub(crate) const SEND_TILES: usize = 5;

/// Whether a send of `kind` holds bytes the title itself keeps from what its queues still read
/// ([`crate::host::Host::graphics_send`]): the streamed textures' uploads and level copies, and the
/// texture objects' (those name their textures). Only with the compute queue the card runs beside
/// the graphics one; `LARP_SENDS_BESIDE_COMPUTE=0`: every
/// send behind every flight, as before.
pub(crate) fn title_orders(kind: usize) -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| async_compute() && std::env::var("LARP_SENDS_BESIDE_COMPUTE").as_deref().map(str::trim) != Ok("0"));
    *ON && matches!(kind, SEND_EVENT_TEXTURES | SEND_MIP_HANDLES | SEND_OBJECT_TEXTURES)
}

/// Sends of the layer's to the graphics queue since the last line that the compute queue's next lists
/// go behind, by their kind (a `SEND_` place; new tile mappings last): what to take off that queue next.
static HOLDING: [std::sync::atomic::AtomicU64; 7] = [const { std::sync::atomic::AtomicU64::new(0) }; 7];
pub(crate) const SEND_NEW_TILES: usize = 6;

pub(crate) fn holds_compute(kind: usize) {
    HOLDING[kind].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// What makes a queue wait for a flight of the other that touches the same ([`WHY_SHARED`]): the
/// bits of `crate::host`'s `Shared::causes`, by their place.
pub(crate) const CAUSES: [&str; 6] = [
    "a texture one writes",
    "a texture's layout",
    "a range of memory one writes",
    "a copy or compare of the layer's on the card",
    "ray tracing structures built and read",
    "a flight not looked at",
];
static CAUSED: [[std::sync::atomic::AtomicU64; 6]; 2] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 6] }; 2];

/// Queue `queue` was told to wait for that, by `causes`.
pub(crate) fn caused(queue: usize, causes: u32) {
    for (n, c) in CAUSED[queue].iter().enumerate() {
        c.fetch_add(u64::from(causes >> n & 1), std::sync::atomic::Ordering::Relaxed);
    }
}

/// `LARP_TITLE_ORDERS_QUEUES=1`: between the two host queues the title's own fences are trusted, as on
/// the console: a texture one queue's title commands write and the other touches is no reason for a
/// wait of ours ([`crate::host`] `meet`), nor are the bytes of streamed textures sent ahead of a
/// graphics submission a reason for the compute queue's lists to stand behind everything the graphics
/// queue was given before them. In a drive of 2026-12-24 the title asked its compute queue to wait
/// 1.9 times a frame and the layer 9.2 times more. Off: a texture read a moment early shows for a
/// frame, which only a drive can tell.
pub(crate) fn title_orders_queues() -> bool {
    title_orders_level() >= 1
}

/// `LARP_TITLE_ORDERS_QUEUES=2`: ray tracing's builds and traces too, but for the layer's compactions.
pub(crate) fn title_orders_rays() -> bool {
    title_orders_level() >= 2
}

fn title_orders_level() -> u8 {
    static LEVEL: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| {
        let asked = std::env::var("LARP_TITLE_ORDERS_QUEUES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        if async_compute() { asked } else { 0 }
    });
    *LEVEL
}

/// Diagnostics, since the last report, per host queue: of its
/// submissions against the flights of the other queue the card may still
/// run that the title's waits leave unordered, the pairs where one writes
/// a texture the other touches, a range of a host copy the other touches,
/// and the pairs that both name a copy of memory the GPU owns or a buffer
/// object.
static UNORDERED: [[std::sync::atomic::AtomicU64; 3]; 2] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 3] }; 2];
/// Diagnostics, since the last report: settles that waited for compute
/// flights.
#[cfg(feature = "diagnostics")]
static SETTLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Diagnostics, since the last report, per host queue: title lists
/// submitted again with no reset since their last submission; of them,
/// those with a wait for earlier work; and those whose first submission
/// did work besides (not run again).
#[cfg(feature = "diagnostics")]
static REPEATS: [[std::sync::atomic::AtomicU64; 3]; 2] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 3] }; 2];

/// A title list is submitted to host queue `queue` again with no reset
/// since; whether it holds a wait for earlier work, and whether its first
/// submission did other work (diagnostics).
pub(crate) fn repeated(queue: usize, syncs: bool, worked: bool) {
    #[cfg(feature = "diagnostics")]
    for (i, on) in [true, syncs, worked].into_iter().enumerate() {
        if on {
            REPEATS[queue][i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = (queue, syncs, worked);
}

fn count(queue: usize, at: usize) {
    COUNTS[queue][at].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// A submission is prepared for host queue `queue` (diagnostics).
pub(crate) fn submitted(queue: usize) {
    count(queue, 0);
}

/// A submission's lists went to host queue `queue`; `beside`: the other
/// queue had work the card may still run that this one was not told to
/// wait for (diagnostics).
pub(crate) fn sent(queue: usize, beside: bool) {
    count(queue, 1);
    if beside {
        count(queue, 2);
    }
}

/// Host queue `queue` was told to wait for the other, for `why`
/// (diagnostics).
pub(crate) fn waited(queue: usize, why: usize) {
    count(queue, 3 + why);
}

/// The textures `crate::host`'s `untold` and `bracketed` found for a
/// submission to host queue `queue`; `waited`: the queue was told to wait
/// for [`WHY_UNTOLD`] by them (diagnostics).
pub(crate) fn untold_textures(queue: usize, found: [u32; 2], waited: bool) {
    if waited {
        for (c, n) in UNTOLD[queue].iter().zip(found) {
            c.fetch_add(u64::from(n), std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// The graphics queue was told to wait for [`WHY_UNTOLD`] by a send of the
/// layer's of `kind` (a `SEND_` place; diagnostics).
pub(crate) fn untold_send(kind: usize) {
    UNTOLD_SENDS[kind].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// A settle waited while compute flights were in the air (diagnostics).
pub(crate) fn settled() {
    #[cfg(feature = "diagnostics")]
    SETTLED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Pairs of a submission to host queue `queue` and flights of the other
/// queue that the title's waits leave unordered: one writing a texture the
/// other touches, one writing a range of a host copy the other touches,
/// both naming a copy of memory the GPU owns or a buffer object
/// (diagnostics).
pub(crate) fn unordered(queue: usize, pairs: [u64; 3]) {
    for (c, n) in UNORDERED[queue].iter().zip(pairs) {
        c.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Kinds of the title's bottom-of-pipe writes ([`write`]): a value of 32
/// or 64 bits, the GPU clock, the system clock.
pub(crate) const WRITE_VALUE32: usize = 0;
pub(crate) const WRITE_VALUE64: usize = 1;
pub(crate) const WRITE_GPU_CLOCK: usize = 2;
pub(crate) const WRITE_SYSTEM_CLOCK: usize = 3;
/// What became of a value write ([`write`]): at memory a value wait has
/// named; of those, the host list ended at it, the write joined to the
/// host list before (nothing recorded between), left to its flight's end
/// for want of a host list.
pub(crate) const WRITE_WAITED: usize = 4;
pub(crate) const WRITE_ENDED: usize = 5;
pub(crate) const WRITE_JOINED: usize = 6;
pub(crate) const WRITE_NO_LIST: usize = 7;

/// Diagnostics, since the last report: the title's bottom-of-pipe writes by
/// kind and what became of them (the `WRITE_` places); per host queue, the
/// groups its submissions were sent in beyond one each (each an
/// `ExecuteCommandLists` and a fence signal: a list ending at a value
/// write); waits for memory values met by a flight's write at a mark
/// before the flight's end, and at its end.
#[cfg(feature = "diagnostics")]
static WRITES: [std::sync::atomic::AtomicU64; 12] = [const { std::sync::atomic::AtomicU64::new(0) }; 12];

/// A bottom-of-pipe write of the title's, or what became of one (a
/// `WRITE_` place; diagnostics).
pub(crate) fn write(what: usize) {
    #[cfg(feature = "diagnostics")]
    WRITES[what].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = what;
}

/// A submission to host queue `queue` was sent in one more group
/// (diagnostics).
pub(crate) fn marked(queue: usize) {
    #[cfg(feature = "diagnostics")]
    WRITES[8 + queue].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = queue;
}

/// A wait for a memory value was met by the write of a flight in the air;
/// `early`: from a mark before the flight's end (diagnostics).
pub(crate) fn met_at(early: bool) {
    #[cfg(feature = "diagnostics")]
    WRITES[if early { 10 } else { 11 }].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = early;
}

/// The diagnostics report's line of the bottom-of-pipe writes, per frame.
#[cfg(feature = "diagnostics")]
fn writes_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let w = WRITES.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames);
    tracing::debug!(
        "  bottom-of-pipe writes of the title per frame: values of 32 bits {:.1}, of 64 bits {:.1}, the GPU clock \
         {:.1}, the system clock {:.1}; of the values, {:.1} at memory a value wait has named: their host list \
         ended there {:.1}, joined to the host list before with nothing between {:.1}, left to their flight's end \
         for want of a host list {:.1}; groups the submissions were sent in beyond one each (an \
         ExecuteCommandLists and a fence signal each): graphics {:.1}, compute {:.1}; waits for memory values met \
         by a flight's write: from a mark before the flight's end {:.1}, from its end {:.1}",
        w[WRITE_VALUE32],
        w[WRITE_VALUE64],
        w[WRITE_GPU_CLOCK],
        w[WRITE_SYSTEM_CLOCK],
        w[WRITE_WAITED],
        w[WRITE_ENDED],
        w[WRITE_JOINED],
        w[WRITE_NO_LIST],
        w[8 + GRAPHICS],
        w[8 + COMPUTE],
        w[10],
        w[11],
    );
}

/// With the frame lines while the title's compute work has a queue of its own: what each queue was
/// sent and told to wait for, a frame ([`COUNTS`]).
#[cfg(not(feature = "diagnostics"))]
pub(crate) fn async_line(frames: f64) -> Option<String> {
    if !async_compute() {
        return None;
    }
    let of = |queue: usize| {
        let a_frame = |c: &std::sync::atomic::AtomicU64| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames.max(1.0);
        let c = COUNTS[queue].each_ref().map(a_frame);
        let shared = UNORDERED[queue].each_ref().map(a_frame);
        let causes: Vec<String> =
            CAUSED[queue].each_ref().map(a_frame).iter().zip(CAUSES).filter(|(n, _)| **n >= 0.05).map(|(n, of)| format!("{of} {n:.1}")).collect();
        format!(
            "{} {:.1} submissions, {:.1} beside work of the other queue; told to wait for it {:.1} times: the title's values {:.1}, a \
             texture or range both touch {:.1} ({}), sends {:.1}, could not tell {:.1}, setup lists {:.1}, fetches {:.1}; pairs of \
             submissions the title left unordered that share a texture one writes {:.1}, a buffer's range {:.1}",
            name(queue),
            c[1],
            c[2],
            c[3..].iter().sum::<f64>(),
            c[3 + WHY_TITLE],
            c[3 + WHY_SHARED],
            causes.join(", "),
            c[3 + WHY_SEND],
            c[3 + WHY_UNTOLD],
            c[3 + WHY_SETUP],
            c[3 + WHY_FETCH],
            shared[0],
            shared[1],
        )
    };
    let h = HOLDING.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames.max(1.0));
    let a_frame = |c: &std::sync::atomic::AtomicU64| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames.max(1.0);
    let t = UNTOLD.each_ref().map(|q| q.each_ref().map(a_frame));
    let s = UNTOLD_SENDS.each_ref().map(a_frame);
    let untold = format!(
        "could not tell, for: graphics {:.1} textures of its own copied back and {:.1} of the compute flights', compute {:.1} and {:.1}; \
         asked by sends: readbacks {:.1}, texture uploads {:.1}, mip copies {:.1}, texture objects {:.1}, copies {:.1}, tiles {:.1}",
        t[GRAPHICS][0], t[GRAPHICS][1], t[COMPUTE][0], t[COMPUTE][1], s[0], s[1], s[2], s[3], s[4], s[5]
    );
    Some(format!(
        "the two queues a frame: {}; {}; {untold}; sends on the graphics queue the compute queue's lists go behind: texture read-backs {:.1}, streamed \
         textures {:.1}, texture levels {:.1}, texture objects {:.1}, buffers {:.1}, tiles taken out {:.1}, tiles put in {:.1}; small jobs of the compute \
         queue run on the graphics one {:.1}",
        of(GRAPHICS), of(COMPUTE), h[0], h[1], h[2], h[3], h[4], h[5], h[6], a_frame(&IN_LINE_PARTS)
    ))
}

/// The diagnostics report's line, per frame.
#[cfg(feature = "diagnostics")]
pub(crate) fn line(frames: f64) {
    writes_line(frames);
    use std::sync::atomic::Ordering::Relaxed;
    let c = COUNTS.each_ref().map(|q| q.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames));
    let u = UNORDERED.each_ref().map(|q| q.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames));
    let settled = SETTLED.swap(0, Relaxed) as f64 / frames;
    let r = REPEATS.each_ref().map(|q| q.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames));
    let (g, k) = (&c[GRAPHICS], &c[COMPUTE]);
    let why = |q: &[f64; 3 + WHYS], why: usize| q[3 + why];
    let t = UNTOLD.each_ref().map(|q| q.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames));
    let sends = UNTOLD_SENDS.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames);
    let untold = |q: usize| {
        format!(
            "{:.1} textures of the submissions told to wait by theirs, taken to a copy layout for a copy back and not \
             written, {:.1} of the flights they were told to wait for, taken to a copy layout for a copy back behind \
             the flight and not named by the submission",
            t[q][0], t[q][1]
        )
    };
    let (untold_g, untold_k) = (untold(GRAPHICS), untold(COMPUTE));
    tracing::debug!(
        "  host queues per frame: graphics {:.1} submissions prepared, {:.1} sent with their lists, {:.1} of them \
         with compute work on the card they were not told to wait for; {:.1} waits for compute flights (the title's \
         value waits {:.1}, a texture or range both touch {:.1}, a send touching what a flight names {:.1}, could \
         not tell {:.1} ({untold_g}; of the waits, asked by the layer's sends: {:.1} readback objects' bytes, {:.1} \
         the texture events' uploads, {:.1} the mip handles' copies, {:.1} uploads into texture objects, {:.1} sends \
         to copies in the card's memory and card copies, {:.1} tile mappings taken out), a title list's wait for \
         earlier work {:.1}); {settled:.1} settles with compute flights in the air; compute {:.1} prepared, {:.1} \
         sent, {:.1} of them with graphics work on the card they were not told to wait for; {:.1} waits for the \
         graphics queue, each by what asked the furthest (the title's value waits {:.1}, the sends ahead of them \
         {:.1}, a texture or range both touch {:.1}, could not tell {:.1} ({untold_k}), a title list's wait for earlier work {:.1}, the relay's fetch of card \
         copies' pieces {:.1}); title lists submitted again with no reset since: graphics {:.1} ({:.1} with a wait \
         for earlier work, {:.1} whose first submission did other work, not run again), compute {:.1} ({:.1}, \
         {:.1}); pairs the title's waits leave unordered, one writing what the other touches (0 if the title's \
         fences order all it shares between its queues; the layer orders those it sees): a graphics submission \
         against compute flights {:.1} by textures, {:.1} by ranges of host copies, a compute submission against \
         graphics flights {:.1}, {:.1}; such pairs that both name a copy of memory the GPU owns or a buffer object \
         (reads and writes not told apart; the layer does nothing to those in a list and leaves them to the \
         title's fences): {:.1}, {:.1}",
        g[0],
        g[1],
        g[2],
        g[3..].iter().sum::<f64>(),
        why(g, WHY_TITLE),
        why(g, WHY_SHARED),
        why(g, WHY_SEND),
        why(g, WHY_UNTOLD),
        sends[SEND_READBACK],
        sends[SEND_EVENT_TEXTURES],
        sends[SEND_MIP_HANDLES],
        sends[SEND_OBJECT_TEXTURES],
        sends[SEND_COPIES],
        sends[SEND_TILES],
        why(g, WHY_SETUP),
        k[0],
        k[1],
        k[2],
        k[3..].iter().sum::<f64>(),
        why(k, WHY_TITLE),
        why(k, WHY_SEND),
        why(k, WHY_SHARED),
        why(k, WHY_UNTOLD),
        why(k, WHY_SETUP),
        why(k, WHY_FETCH),
        r[GRAPHICS][0],
        r[GRAPHICS][1],
        r[GRAPHICS][2],
        r[COMPUTE][0],
        r[COMPUTE][1],
        r[COMPUTE][2],
        u[GRAPHICS][0],
        u[GRAPHICS][1],
        u[COMPUTE][0],
        u[COMPUTE][1],
        u[GRAPHICS][2],
        u[COMPUTE][2],
    );
}

#[cfg(test)]
mod tests {
    use super::parse_one_queue;

    /// Without the compute queue beside the graphics one every send keeps its wait; with it, those of
    /// the layer's own copies and of tile mappings do.
    #[test]
    fn only_texture_bytes_are_left_to_the_title() {
        for kind in [super::SEND_READBACK, super::SEND_COPIES, super::SEND_TILES] {
            assert!(!super::title_orders(kind));
        }
        for kind in [super::SEND_EVENT_TEXTURES, super::SEND_MIP_HANDLES, super::SEND_OBJECT_TEXTURES] {
            assert_eq!(super::title_orders(kind), super::async_compute());
        }
    }

    #[test]
    fn one_queue_flag_trims_environment_whitespace() {
        assert!(parse_one_queue(Some("1")));
        assert!(parse_one_queue(Some(" 1 \r\n")));
        assert!(!parse_one_queue(None));
        assert!(!parse_one_queue(Some("0 ")));
        assert!(!parse_one_queue(Some("true")));
    }
}
