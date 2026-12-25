//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `LARP_EVEN_PACING=1`: frames begin at least one interval apart, never
/// sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_EVEN_PACING").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("frame pacing: even (a frame begins at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    REQUESTED_US.store(u64::try_from(interval.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
    let selected = selected_interval(interval);
    tracing::info!(?interval, ?selected, "frame interval: requested and selected");
    start_clock(selected);
    S_OK
}

/// The interval the title last asked for, in microseconds (0: none yet).
static REQUESTED_US: AtomicU64 = AtomicU64::new(0);
/// The frame-rate cap of the title's settings as last applied (the F10
/// menu's or `settings.ini`'s `frame_rate`), 0 before any.
static SETTING_RATE: AtomicU32 = AtomicU32::new(0);

/// A cap above 60 frames a second, if one is asked for: `LARP_FRAME_RATE`
/// when set (it fixes the setting), else the settings' `frame_rate`.
fn rate_above_sixty() -> Option<u32> {
    std::env::var("LARP_FRAME_RATE")
        .ok()
        .and_then(|rate| rate.trim().parse::<u32>().ok())
        .or_else(|| Some(SETTING_RATE.load(Ordering::Relaxed)))
        .filter(|rate| (61..=1000).contains(rate))
}

/// The clock's interval for a requested one. The title still requests a
/// 60 Hz device clock with a higher setting; requests for longer intervals,
/// such as a 30 Hz sequence, are kept.
fn selected_interval(interval: Duration) -> Duration {
    rate_above_sixty()
        .filter(|_| interval <= SIXTIETH)
        .map_or(interval, |rate| interval.min(Duration::from_secs(1) / rate))
}

/// The clock runs at `interval` from now, after the last tick handed out.
fn start_clock(interval: Duration) {
    let first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    *clock() = Some(Clock { start: Instant::now(), interval, first });
}

/// The title's settings applied a frame-rate cap of `rate` frames a second
/// (`frame_rate`, field 0x660). The title keeps asking for a 60 Hz device
/// clock whatever its cap, so a cap of 120 or 240 takes effect here: the
/// clock is set again from the interval the title asked for.
pub fn setting_rate(rate: u32) {
    if SETTING_RATE.swap(rate, Ordering::Relaxed) == rate {
        return;
    }
    let requested = REQUESTED_US.load(Ordering::Relaxed);
    if requested == 0 {
        return; // set_interval has not run yet; it reads the rate then.
    }
    let interval = Duration::from_micros(requested);
    let selected = selected_interval(interval);
    if clock_interval() != selected {
        tracing::info!(rate, ?interval, ?selected, "frame interval: the settings' frame-rate cap changed");
        start_clock(selected);
    }
}

/// When the title's in-game tick last ran (`crate::host::now_us`), 0: never.
static INGAME_AT_US: AtomicU64 = AtomicU64::new(0);

/// How long without an in-game tick counts as the menus (the pause menu, the
/// map, a loading screen, the title's front end).
const MENUS_AFTER_US: u64 = 500_000;

/// The title's in-game tick ran (`apps/larp` `hooks::ingame_ticking`): the
/// world is running, so the frame-rate cap of the settings holds.
pub fn ingame_tick() {
    INGAME_AT_US.store(crate::host::now_us(), Ordering::Relaxed);
}

/// Whether the world runs and is drawn: the title's in-game tick ran lately, and the frames are
/// no menu's ([`few_draws`]).
pub(crate) fn in_world() -> bool {
    let now = crate::host::now_us();
    let at = INGAME_AT_US.load(Ordering::Relaxed);
    at != 0 && now.saturating_sub(at) <= MENUS_AFTER_US && !few_draws(now)
}

/// Whether frames in the menus run at least at 60 a second whatever the
/// cap (`LARP_MENU_UNCAP=0`: the cap holds there too).
fn menu_uncap() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_MENU_UNCAP").as_deref().map(str::trim) != Ok("0"));
    *ON
}

/// The interval the clock should run at now: the selected one for the
/// title's request, and in the menus (no in-game tick for
/// [`MENUS_AFTER_US`]) at most a sixtieth; `None` before the title asked.
/// In a menu over the running world (the in-game tick runs, few draws:
/// the pause menu, the map) half the selected interval, at least a
/// hundred-twentieth: the title holds the world at every second tick of a
/// sixtieth, its pause menu and map with it, at 30 a second (2026-12-08).
fn wanted_interval() -> Option<Duration> {
    let requested = REQUESTED_US.load(Ordering::Relaxed);
    if requested == 0 {
        return None;
    }
    let selected = selected_interval(Duration::from_micros(requested));
    if !menu_uncap() {
        return Some(selected);
    }
    let now = crate::host::now_us();
    let at = INGAME_AT_US.load(Ordering::Relaxed);
    let ticking = at != 0 && now.saturating_sub(at) <= MENUS_AFTER_US;
    // The front end, a loading screen, or a menu over the world: at least
    // a sixtieth (half the selected interval in a menu over the world with
    // [`menu_half`]).
    if !ticking {
        return Some(selected.min(SIXTIETH));
    }
    // (Asked each time: it keeps the look at the draws going.)
    let few = few_draws(now);
    // The title says its pause menu or map is up: the menus' rate from this frame on. By the draws
    // alone it came 0.6 to 0.7 s after the menu, the whole of its opening at the world's rate, then a
    // jump (2026-12-23).
    if few || title_paused() {
        return Some(if menu_half() { (selected / 2).max(HUNDRED_TWENTIETH) } else { selected.min(SIXTIETH) });
    }
    // In the world: at least the interval of `LARP_WORLD_FPS`, if set.
    Some(world_interval().map_or(selected, |w| selected.max(w)))
}

/// `LARP_WORLD_FPS`: the most frames a second in the world (the menus and
/// front end keep the title's cap). With the title's cap at 60 the world
/// runs at this, its menus at 60; OptiScaler's own limit, with frame
/// generation on, had held both at half its value (2026-12-08).
pub(crate) fn world_interval() -> Option<Duration> {
    static AT: std::sync::LazyLock<Option<Duration>> = std::sync::LazyLock::new(|| {
        let fps = std::env::var("LARP_WORLD_FPS").ok()?.trim().parse::<u32>().ok().filter(|f| (10..=240).contains(f))?;
        tracing::info!(fps, "frame interval: the world held to a rate of its own (LARP_WORLD_FPS)");
        Some(Duration::from_secs(1) / fps)
    });
    *AT
}

/// Whether the clock runs at half the interval in a menu over the world:
/// opt-in, `LARP_MENU_HALF=1`. The pause menu and map stayed at 30 a
/// second with it on (2026-12-08): the title holds them by the time, not by
/// the ticks.
fn menu_half() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_MENU_HALF").as_deref().map(str::trim) == Ok("1"));
    *ON
}

/// The shortest interval of the clock in a menu over the world.
const HUNDRED_TWENTIETH: Duration = Duration::from_micros(8_333);

/// Below this many draws a frame the picture may be a menu: the map and the
/// pause menu keep the in-game tick running (the world simulates behind
/// them), but draw 2 to 600 a frame where the world draws 2,000 to 14,000
/// (2026-12-08). Counted a frame, not a second: the menu's rate changes
/// with the clock's.
///
/// Only the title's own word that it is paused makes it one: a look through binoculars or at
/// something close draws as little, and there the world ran on at 60 (2026-12-23).
const MENU_DRAWS_PER_FRAME: u64 = 1_000;

/// The draw rate's look: when it was taken, the draws and frames then, and
/// since when the rate has stood under [`MENU_DRAWS_PER_FRAME`].
struct DrawLook {
    at_us: u64,
    drawn: u64,
    frames: u64,
    low_since: Option<u64>,
}

static DRAW_LOOK: std::sync::Mutex<DrawLook> =
    std::sync::Mutex::new(DrawLook { at_us: 0, drawn: 0, frames: 0, low_since: None });

/// Whether the draws a frame have stood under [`MENU_DRAWS_PER_FRAME`] for
/// [`MENUS_AFTER_US`]: measured over at least a tenth of a second; back
/// over it, the world holds again at once.
fn few_draws(now: u64) -> bool {
    let mut l = DRAW_LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let span = now.saturating_sub(l.at_us);
    if span >= 100_000 {
        let drawn = crate::draw::drawn();
        let frames = current();
        let n = frames.saturating_sub(l.frames);
        if l.at_us != 0 && n > 0 {
            let rate = drawn.saturating_sub(l.drawn) / n;
            l.low_since = if rate < MENU_DRAWS_PER_FRAME { l.low_since.or(Some(now)) } else { None };
        }
        (l.at_us, l.drawn, l.frames) = (now, drawn, frames);
    }
    l.low_since.is_some_and(|since| now.saturating_sub(since) >= MENUS_AFTER_US) && crate::pager::menu_paused() != Some(false)
}

/// Whether the title says its pause menu or map is up (false where the build cannot be asked).
fn title_paused() -> bool {
    crate::pager::menu_paused() == Some(true)
}

/// How long before its time a wait stops sleeping and watches the clock. Sleep alone woke up to 1.3 ms
/// late, 0.7 in one of twenty: at 60 frames a second a picture then stood for two or four refreshes of
/// a fast screen in place of three. With 0.6 ms one of twenty was still 0.3 late, with this 0.004.
const WATCHED: Duration = Duration::from_millis(1);

/// Whether waits end on time to a few microseconds; `LARP_EXACT_WAITS=0`: by sleep alone, as before.
fn exact_waits() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_EXACT_WAITS").map_or(true, |v| v.trim() != "0"));
    *ON
}

/// Waits for `wait`, to end when it is over and not at the system's next look at its timers.
fn wait_exactly(wait: Duration) {
    if wait.is_zero() {
        return;
    }
    if !exact_waits() {
        return std::thread::sleep(wait);
    }
    let end = Instant::now() + wait;
    if let Some(asleep) = wait.checked_sub(WATCHED).filter(|d| !d.is_zero()) {
        std::thread::sleep(asleep);
    }
    while Instant::now() < end {
        std::hint::spin_loop();
    }
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration) {
    let wanted = wanted_interval();
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: SIXTIETH,
        first: 0,
    });
    // Into or out of the menus ([`wanted_interval`]): the clock goes on from
    // the last tick handed out at the other interval.
    if let Some(w) = wanted.filter(|w| *w != c.interval) {
        let first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
        tracing::info!(from = ?c.interval, to = ?w, "frame interval: menus or world (LARP_MENU_UNCAP)");
        *c = Clock { start: Instant::now(), interval: w, first };
    }
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < clock_interval() {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    let even = origin && even_pacing() && limit >= clock_interval();
    if even {
        // Even pacing (`LARP_EVEN_PACING=1`): a frame begins one interval after the last one
        // began, or at once if it is late, but never sooner. On the grid a late frame is
        // followed by one begun at once to catch up (presents 14 ms apart after 45 ms ones at a
        // 33 ms cap), which frame generation shows as a judder.
        let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        wait = begun.map_or(Duration::ZERO, |b| (b + clock_interval()).saturating_duration_since(now));
    } else if limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        wait_exactly(wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if even {
            // The begin kept on the even schedule when on time (the sleep's few hundred
            // microseconds over do not add up), moved to now when late.
            let now = Instant::now();
            let mut begun = LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            let target = begun.map_or(now, |b| b + clock_interval());
            *begun = Some(if now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now });
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod waiting {
    use super::*;

    #[test]
    fn a_wait_is_never_cut_short_and_none_is_no_wait() {
        for us in [0u64, 1, 300, 999, 1_000, 1_001, 2_500] {
            let (began, wait) = (Instant::now(), Duration::from_micros(us));
            wait_exactly(wait);
            assert!(began.elapsed() >= wait, "{us} us");
        }
    }

    #[test]
    #[ignore = "timing; needs a quiet machine"]
    fn waits_end_on_time() {
        let mut late: Vec<Duration> = (0..200)
            .map(|i| {
                let (began, wait) = (Instant::now(), Duration::from_micros(9_000 + i * 37));
                wait_exactly(wait);
                began.elapsed() - wait
            })
            .collect();
        late.sort_unstable();
        println!("late: median {:?}, one of twenty {:?}, most {:?}", late[100], late[190], late[199]);
        assert!(late[180] < Duration::from_micros(100));
    }
}
