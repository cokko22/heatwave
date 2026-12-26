//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The card's memory in use is past the budget.
    pub(crate) fn over_budget(&self) -> bool {
        self.budget != 0 && self.used > self.budget
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    ///
    /// Past the target the reserve shrinks, linearly to [`RESERVE_PRESSED`]
    /// at the budget: free space kept in those heaps is the card's memory
    /// the use is over by (a run on the 8 GB card: 424 MB free in them, the
    /// reserve 417, while 230 MB past the budget).
    pub(crate) fn reserve(&self) -> u64 {
        let full = (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST);
        if !defrag() {
            return full;
        }
        reserve_past_target(full, self.used, self.target(), self.budget)
    }
}

/// Whether the VRAM defragmentation of 2026-12-14 is on (`LARP_VRAM_DEFRAG=0`
/// turns all of it off): the texture reserve shrinking past the target,
/// pressured compaction, spare heaps trimmed, and the scratch and pinned
/// tile heap kinds (`crate::heaps`).
pub(crate) fn defrag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_VRAM_DEFRAG").as_deref().map(str::trim) != Ok("0");
        tracing::info!(on, "card memory: defragmentation (pressured compaction, reserve shrink, spare trim, scratch/pinned heaps; LARP_VRAM_DEFRAG=0 off)");
        on
    })
}

/// The use past which `crate::detile_gpu` keeps fewer scratch arenas: the
/// target less 256 MiB (VODKA's compaction threshold, without its
/// placement cap, which this tree has not).
pub(crate) fn compaction_threshold(f: Figures) -> u64 {
    f.target().saturating_sub(256 << 20)
}

/// A card whose budget is under 10 GB (this RX 6650 XT's 8 GB is): VODKA
/// keeps `crate::detile_gpu`'s scratch small there.
pub(crate) fn tight_budget() -> bool {
    static TIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match TIGHT.get() {
        Some(&tight) => tight,
        None => figures().is_some_and(|f| *TIGHT.get_or_init(|| f.budget < (10 << 30))),
    }
}

/// The reserve while the use is between the target and the budget
/// ([`Figures::reserve`]).
const RESERVE_PRESSED: u64 = 64 << 20;

/// `full` up to `target`, then down in a line to [`RESERVE_PRESSED`] at
/// `budget` and past it.
fn reserve_past_target(full: u64, used: u64, target: u64, budget: u64) -> u64 {
    let least = RESERVE_PRESSED.min(full);
    if used <= target || budget <= target {
        return full;
    }
    if used >= budget {
        return least;
    }
    let over = (used - target) as u128;
    let span = (budget - target) as u128;
    let cut = ((full - least) as u128 * over / span) as u64;
    full - cut
}

#[test]
fn the_reserve_shrinks_from_the_target_to_the_budget() {
    let (full, target, budget) = (417 << 20, 6254 << 20, 6671 << 20);
    assert_eq!(reserve_past_target(full, target, target, budget), full);
    assert_eq!(reserve_past_target(full, budget, target, budget), RESERVE_PRESSED);
    assert_eq!(reserve_past_target(full, budget + (1 << 30), target, budget), RESERVE_PRESSED);
    let half = reserve_past_target(full, (target + budget) / 2, target, budget);
    assert!(half < full && half > RESERVE_PRESSED);
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);
/// How long they are held while the use is at least [`ROOMY`] under the target: what the layer places
/// meanwhile is counted beside them ([`PLACED_SINCE`]), and asking took the submitting thread 0.05 ms
/// a frame (2026-12-23).
const HELD_ROOMY: Duration = Duration::from_millis(120);
const ROOMY: u64 = 256 << 20;

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let roomy = l.figures.is_some_and(|f| f.used + ROOMY <= f.target());
    if l.at.map(|at| at.elapsed()).is_some_and(|age| l.frame == frame && age < HELD || roomy && age < HELD_ROOMY) {
        return (l.figures, l.heaps);
    }
    let asked = ASKED.load(Relaxed);
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| Figures {
        budget: if asked == 0 { system } else { system.min(asked) },
        system,
        used,
    });
    l.heaps = crate::texheap::bytes_now().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    (l.figures, l.heaps)
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    let f = look().0;
    if let Some(f) = f {
        reserve(f);
    }
    f
}

/// A discrete card has more than this of its own (an integrated one names a few hundred MB).
const DISCRETE_LEAST: u64 = 3 << 30;
/// How often the reservation is looked at, in microseconds, and the change that sets it again.
const RESERVE_EVERY_US: u64 = 1_000_000;
const RESERVE_STEP: u64 = 32 << 20;

/// `LARP_VRAM_RESERVE` (`0` off): on a card under 10 GiB the process asks the system to keep its
/// card memory, up to the layer's budget, as its own (`SetVideoMemoryReservation`, after
/// larpcity/larp, where it is opt-in). It gives no memory: what is under the reservation is the last
/// the system moves to the PC's memory when other programs want the card.
fn reserves(asked: Option<&str>, card: u64) -> bool {
    !matches!(asked.map(str::trim), Some("0" | "off" | "false")) && (DISCRETE_LEAST..10 << 30).contains(&card)
}

/// What to reserve: the `budget`, at most the `most` the system says can be reserved in all; `None`
/// where that is within [`RESERVE_STEP`] of what is held (`now`).
fn reservation(budget: u64, most: u64, now: u64) -> Option<u64> {
    let to = budget.min(most);
    (to.abs_diff(now) >= RESERVE_STEP).then_some(to)
}

/// The reservation, looked at once in [`RESERVE_EVERY_US`], with no lock held; not asked again after a
/// refusal.
fn reserve(f: Figures) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let (now, next) = (crate::host::now_us(), NEXT.load(Relaxed));
    if now < next || NEXT.compare_exchange(next, now + RESERVE_EVERY_US, Relaxed, Relaxed).is_err() {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    if f.budget == 0 || !*ON.get_or_init(|| reserves(std::env::var("LARP_VRAM_RESERVE").ok().as_deref(), host.adapter_memory())) {
        return;
    }
    let Some([[_, _, most, held], _]) = host.video_memory_groups() else { return };
    let Some(to) = reservation(f.budget, most, held) else { return };
    let made = host.reserve_video_memory(to);
    if made.is_err() {
        NEXT.store(u64::MAX, Relaxed);
    }
    tracing::info!(
        reserved_mb = to >> 20,
        before_mb = held >> 20,
        most_mb = most >> 20,
        budget_mb = f.budget >> 20,
        error = ?made.err(),
        "card memory: kept for the game before other programs (LARP_VRAM_RESERVE=0 off)"
    );
}

/// What the streamed textures' heaps keep free as a matter of course.
const TRAPPED_LEAST: u64 = 96 << 20;

/// The card's use as the title's streaming should answer for it: less what stands free in the
/// streamed textures' heaps past [`TRAPPED_LEAST`]. Textures let go leave their place in a heap,
/// which goes back to the system only when it is empty, so the system's count hardly falls as the
/// title streams less: by it, the pool was taken from 3584 to 3088 MB and detail to a third of its
/// distance for 60 MB too much, with 423 MB free in those heaps and 3.1 million loads refused in the
/// minute (2026-12-22). What is lent for that space goes into it, not on top of the use.
pub(crate) fn streaming_use(f: Figures) -> u64 {
    let free = crate::texheap::bytes().map_or(0, |[heaps, taken]| heaps.saturating_sub(taken));
    less_trapped(f, free)
}

fn less_trapped(f: Figures, free: u64) -> u64 {
    // (Past the budget itself the system moves memory out, whatever is free in it.)
    if f.over_budget() { f.used } else { f.used.saturating_sub(free.saturating_sub(TRAPPED_LEAST)) }
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice, or
/// [`DETAIL_AUTO`].
pub fn ask_texture_drop(levels: u32) {
    let auto = levels == DETAIL_AUTO;
    if AUTO.swap(auto, Relaxed) != auto && auto {
        tracing::info!("card memory: streamed textures at the title's own detail as far out as the card has room");
    }
    let levels = if auto { 0 } else { levels };
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// The texture detail that goes by the card's room ([`tune_detail`]).
const DETAIL_AUTO: u32 = 3;
static AUTO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// With [`DETAIL_AUTO`], how far the bands are drawn in, in sixteenths of a
/// level: at 0 the title's own choice at every distance, at 16 each band
/// ends at half its distance (every texture past the nearest band's as one
/// level down), at 24 at a third. The nearest textures keep every level
/// at each of them. A step moves the bands by a few percent, so that few
/// textures change at a time.
static DETAIL_STEPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(DETAIL_START);
/// The title's own distances from the start: begun a level down (16), every run showed blurred
/// textures that sharpened step by step over its first 16 s in the world with 800 MB of the card's
/// room free (2026-12-22). Where the room is short, or loads are refused, it goes coarser from here.
const DETAIL_START: u32 = 0;
const DETAIL_MOST: u32 = 24;

/// What a texture's squared distance is taken times before its band is
/// chosen: the title's thresholds are four times apart, a level each.
pub fn texture_reach() -> f32 {
    if !AUTO.load(Relaxed) {
        return 1.0;
    }
    reach_of(DETAIL_STEPS.load(Relaxed))
}

fn reach_of(steps: u32) -> f32 {
    4f32.powf(steps as f32 / 16.0)
}

/// The card's use this far under the target lets textures get finer, this far over it coarser.
// (Less than the pool leaves when it is lent room, `crate::pager` `ROOM_FREE`: the pool took what
// finer textures waited for.)
const CARD_ROOM: u64 = 64 << 20;
const CARD_OVER: u64 = 32 << 20;
/// The shortest time between two steps coarser and two finer, and from a
/// coarser one to a finer.
const COARSER_MS: u64 = 2_000;
const FINER_MS: u64 = 1_000;
const SETTLE_MS: u64 = 15_000;
/// Where loads were refused, detail stays this many steps coarser than it was then, and comes a
/// step nearer to it again each [`FORGET_MS`].
const LEARNED: u32 = 3;
const FORGET_MS: u64 = 15_000;

/// The steps after a look: `refused` is whether the title's streaming budgets refuse loads,
/// `least` the finest that is allowed ([`LEARNED`]), `coarser` and `finer` the times since the last
/// step of each kind.
///
/// How full the title's pool is says nothing: the title fills it and lets go as it needs room. Taken
/// for want, it drew the bands in from the title's own distance to a quarter of it in 100 s with the
/// pool as full as before (2026-12-22: textures and far foliage blurred).
fn next_detail(steps: u32, used: u64, target: u64, refused: bool, least: u32, coarser: u64, finer: u64) -> u32 {
    if used > target + CARD_OVER || refused {
        if coarser >= COARSER_MS { (steps + 1).min(DETAIL_MOST) } else { steps }
    } else if used + CARD_ROOM < target
        // (Not in the menu or a load: that room is the world's to come.)
        && used >= target / 4 * 3
        && steps > least
        && coarser >= SETTLE_MS
        && finer >= FINER_MS
    {
        steps - 1
    } else {
        steps
    }
}

/// With [`DETAIL_AUTO`]: a look at the card's room and at whether the title's budgets refuse
/// loads with no more room to give the pool (refused while it is still being given, detail stood at
/// 59% of its distance for the whole of a run by what the world's coming in had refused, 2026-12-22),
/// at most four a second (the pager's calls, under the title's lock).
pub(crate) fn tune_detail(refused: bool) {
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    static COARSER: AtomicU64 = AtomicU64::new(0);
    static FINER: AtomicU64 = AtomicU64::new(0);
    static SAID: AtomicU64 = AtomicU64::new(DETAIL_START as u64);
    static LEAST: AtomicU64 = AtomicU64::new(0);
    static FORGOT: AtomicU64 = AtomicU64::new(0);
    if !AUTO.load(Relaxed) {
        return;
    }
    let now = crate::host::now_us() / 1000;
    if now.saturating_sub(LOOKED.load(Relaxed)) < 250 {
        return;
    }
    LOOKED.store(now, Relaxed);
    let Some(f) = figures().filter(|f| f.budget != 0) else { return };
    let steps = DETAIL_STEPS.load(Relaxed);
    let since = |at: &AtomicU64| now.saturating_sub(at.load(Relaxed));
    if refused {
        LEAST.fetch_max(u64::from((steps + LEARNED).min(DETAIL_MOST / 2)), Relaxed);
        FORGOT.store(now, Relaxed);
    } else if since(&FORGOT) >= FORGET_MS {
        FORGOT.store(now, Relaxed);
        LEAST.store(LEAST.load(Relaxed).saturating_sub(1), Relaxed);
    }
    let least = LEAST.load(Relaxed) as u32;
    let next = next_detail(steps, streaming_use(f), f.target(), refused, least, since(&COARSER), since(&FINER));
    if next == steps {
        return;
    }
    if next > steps { &COARSER } else { &FINER }.store(now, Relaxed);
    DETAIL_STEPS.store(next, Relaxed);
    if SAID.load(Relaxed).abs_diff(u64::from(next)) >= 4 || next == 0 || next == DETAIL_MOST {
        SAID.store(u64::from(next), Relaxed);
        tracing::info!(
            reach_percent = (100.0 / reach_of(next).sqrt()).round(),
            card_used_mb = f.used >> 20,
            streaming_use_mb = streaming_use(f) >> 20,
            card_target_mb = f.target() >> 20,
            refused,
            least,
            "card memory: texture detail by the card's room: the title's own levels this far out, of its own distance"
        );
    }
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn detail_goes_by_the_room_and_the_refusals_and_waits_after_going_coarser() {
        const MIB: u64 = 1 << 20;
        let target = 6539 * MIB;
        let long = 60_000;
        let at = |used: u64, refused, least, coarser, finer| next_detail(16, used * MIB, target, refused, least, coarser, finer);
        assert_eq!(at(6300, false, 0, long, long), 15);
        assert_eq!(at(6300, false, 0, 5_000, long), 16, "just went coarser");
        assert_eq!(at(6300, false, 0, long, 500), 16, "a step at a time");
        assert_eq!(at(6300, false, 16, long, long), 16, "loads were refused there");
        assert_eq!(at(6300, true, 0, long, long), 17, "loads are refused");
        assert_eq!(at(6500, false, 0, long, long), 16, "near the target");
        assert_eq!(at(6600, false, 0, long, long), 17, "past the target");
        assert_eq!(at(6600, true, 0, 100, long), 16);
        assert_eq!(at(2000, false, 0, long, long), 16, "a load");
        assert_eq!(next_detail(0, 6300 * MIB, target, false, 0, long, long), 0);
        assert_eq!(next_detail(DETAIL_MOST, 7000 * MIB, target, true, 0, long, long), DETAIL_MOST);
    }

    #[test]
    fn free_space_in_the_textures_heaps_is_not_the_streamings_use() {
        let f = |used: u64| Figures { budget: 6808 << 20, system: 6808 << 20, used: used << 20 };
        // The run of 2026-12-22 that shrank the pool: over the target by the system's count, under it by this one.
        assert!(f(6414).used > f(6414).target());
        assert_eq!(less_trapped(f(6414), 423 << 20), (6414 - 327) << 20);
        assert_eq!(less_trapped(f(6414), 90 << 20), 6414 << 20);
        assert_eq!(less_trapped(f(6900), 423 << 20), 6900 << 20);
    }

    #[test]
    fn sixteen_steps_are_a_level() {
        assert_eq!((reach_of(0), reach_of(16)), (1.0, 4.0));
    }
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        larp_core::i18n::text("status.texture_drop_inactive").to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
///
/// The copies [`may_place`] let be made since the look count too: a load makes many between
/// two looks, and the heaps grew past the target with them (vodka 0f331e08, vodka-rdna #249;
/// `LARP_GROW_COUNTS_COPIES=0` leaves them out).
pub(crate) fn may_grow(bytes: u64) -> bool {
    static COUNT_COPIES: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_GROW_COUNTS_COPIES").map_or(true, |v| v.trim() != "0"));
    let (Some(f), at_look) = look() else { return true };
    // (With nothing to be made it is a question of every submission.)
    let heaps = if bytes == 0 { crate::texheap::bytes() } else { crate::texheap::bytes_now() };
    let grown = heaps.map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    let placed = if *COUNT_COPIES { PLACED_SINCE.load(Relaxed) } else { 0 };
    growth_fits(f, placed, grown, bytes)
}

/// The use, the copies admitted and the heaps' growth since the look, and `bytes` more, at
/// or under the target (summed wide: none of them overflows the test).
fn growth_fits(f: Figures, placed: u64, grown: u64, bytes: u64) -> bool {
    u128::from(f.used) + u128::from(placed) + u128::from(grown) + u128::from(bytes) <= u128::from(f.target())
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the budget. Copies are made as the world loads,
/// before its textures and targets are on the card: the fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let may = f.used + PLACED_SINCE.load(Relaxed) + bytes <= f.budget / 10 * 8;
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `LARP_ALIAS_SHARE=1` or `0` (also `true`/`on`/`yes` or `false`/`off`/`no`)
/// says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| parse_alias_share_override(std::env::var_os("LARP_ALIAS_SHARE").as_deref()));
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // What is kept from frame to frame needs memory nothing else is written in (`crate::turns`).
    if crate::turns::on() {
        return false;
    }
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// Parses `LARP_ALIAS_SHARE` using the shared switch words (case-insensitive,
/// surrounding whitespace ignored). Blank or unrecognised values return `None`
/// so the automatic `< 10 GiB` budget rule applies.
fn parse_alias_share_override(value: Option<&std::ffi::OsStr>) -> Option<bool> {
    match larp_core::switch::word_in("LARP_ALIAS_SHARE", value, &["1", "true", "on", "yes", "0", "false", "off", "no"]) {
        Some("1" | "true" | "on" | "yes") => Some(true),
        Some("0" | "false" | "off" | "no") => Some(false),
        _ => None,
    }
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

/// The bytes [`may_place`] allowed since the last look at the system.
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::texheap::BLOCK),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn texture_growth_counts_copies_admitted_since_the_sample() {
        const GIB: u64 = 1 << 30;
        let f = Figures { budget: 8 * GIB, system: 8 * GIB, used: 6 * GIB };
        let block = 128 << 20;
        let placed = 64 << 20;
        let grown = f.target() - f.used - placed - block;
        assert!(growth_fits(f, placed, grown, block));
        assert!(!growth_fits(f, placed + 1, grown, block));
        assert!(!growth_fits(f, placed, grown + 1, block));
        assert!(growth_fits(f, 0, grown + 1, block));
        assert!(!growth_fits(f, u64::MAX, grown, block));
    }

    #[test]
    fn alias_share_override_accepts_switch_words_and_whitespace() {
        for on in ["1", "true", "TRUE", "on", " yes ", " 1 "] {
            assert_eq!(parse_alias_share_override(Some(OsStr::new(on))), Some(true), "{on:?}");
        }
        for off in ["0", "false", "FALSE", "off", " no ", " 0 "] {
            assert_eq!(parse_alias_share_override(Some(OsStr::new(off))), Some(false), "{off:?}");
        }
        for auto in [None, Some(""), Some("   "), Some("auto"), Some("maybe")] {
            assert_eq!(parse_alias_share_override(auto.map(OsStr::new)), None, "{auto:?}");
        }
    }
}

#[cfg(test)]
mod reserve_tests {
    use super::*;

    #[test]
    fn a_small_card_of_its_own_is_reserved_up_to_what_the_system_allows() {
        const MIB: u64 = 1 << 20;
        assert!(reserves(None, 8146 * MIB) && reserves(Some("1"), 8146 * MIB));
        assert!(!reserves(Some(" 0 "), 8146 * MIB));
        assert!(!reserves(None, 512 * MIB), "an integrated card");
        assert!(!reserves(None, 12 << 30) && !reserves(None, 0));
        assert_eq!(reservation(6884 * MIB, 3700 * MIB, 0), Some(3700 * MIB));
        assert_eq!(reservation(6884 * MIB, 7500 * MIB, 0), Some(6884 * MIB));
        assert_eq!(reservation(6884 * MIB, 7500 * MIB, 6870 * MIB), None);
        assert_eq!(reservation(6884 * MIB, 7500 * MIB, 7378 * MIB), Some(6884 * MIB));
        assert_eq!(reservation(6884 * MIB, 0, 0), None);
    }

    #[test]
    #[ignore = "needs a card"]
    fn the_system_keeps_what_is_asked_and_takes_it_back() {
        let host = crate::host::host().expect("a device");
        let of = || host.video_memory_groups().expect("figures")[0];
        let [budget, used, most, before] = of();
        println!("budget {} MB, used {}, can be reserved {}, reserved {}", budget >> 20, used >> 20, most >> 20, before >> 20);
        let to = reservation(budget, most, before).expect("something to reserve");
        host.reserve_video_memory(to).unwrap();
        let [after, _, most, held] = of();
        println!("asked {} MB: held {}, budget now {}, can be reserved {}", to >> 20, held >> 20, after >> 20, most >> 20);
        assert_eq!(held, to);
        host.reserve_video_memory(0).unwrap();
        assert_eq!(of()[3], 0);
    }
}
