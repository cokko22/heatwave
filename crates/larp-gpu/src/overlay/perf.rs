//! The performance panel, in a corner of the output. F9 (`larp_hle`'s gameinput) goes through its
//! sizes: small (one line: the rate, the frame time and the 1 % low, and the rate frame generation
//! shows while it runs), medium (these, and how busy the card and the processor are and what the
//! card's and the PC's memory hold), both painted by [`super::painted`], and off. Shown from the start
//! with `LARP_PERF_OVERLAY` (`mini`, or `1` or `medium`). The settings menu, in the middle, shows
//! beside it. What a frame costs in detail is in the log's frame lines.
//!
//! Hidden, a present reads one atomic here (and, at most every 50 ms, F9: [`poll_key`]). Shown, each
//! of the title's frames at the host's present notes its time ([`frame`]); all else is read and
//! painted on a thread of the panel's own.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The panel's size/detail level: off, mini, fps, frame timing, full, or ultra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Small = 1,
    Fps = 2,
    Large = 3,
    Medium = 4,
    Ultra = 5,
}

impl Size {
    pub fn of(n: u32) -> Size {
        match n % 6 {
            1 => Size::Small,
            2 => Size::Fps,
            3 => Size::Large,
            4 => Size::Medium,
            5 => Size::Ultra,
            _ => Size::Off,
        }
    }
}

/// Presses of F9 so far (the size is this modulo 3, [`Size::of`]), with the environment's start
/// size; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = match std::env::var("LARP_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => Size::Off,
        "mini" | "small" | "minimal" => Size::Small,
        "fps" => Size::Fps,
        "frame_timing" | "timing" | "large" | "wide" => Size::Large,
        "full" | "medium" => Size::Medium,
        "ultra" => Size::Ultra,
        _ => Size::Off,
    };
    let _ = TOGGLES.compare_exchange(UNREAD, start as u32, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// The panel's size now (read from `LARP_PERF_OVERLAY`: `off`, `minimal`/`small`, `large`/`medium`/`full`).
pub fn size() -> Size {
    Size::of(toggles())
}

/// The card's busy share over the last second, in percent, once known.
pub(super) fn busy() -> Option<f32> {
    let busy = f32::from_bits(BUSY.load(Ordering::Relaxed));
    (!busy.is_nan()).then_some(busy)
}

/// Whether F9 is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// F9 seen held or not: a press cycles the native overlay size.
pub fn key(held: bool) {
    if HELD.swap(held, Ordering::AcqRel) != held && held {
        toggle();
    }
}

/// F9 read while the game's window has the focus, at most every [`POLL_EVERY_MS`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now - last < POLL_EVERY_MS {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window and the key's state.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    if ours {
        // SAFETY: as above.
        key(unsafe { GetAsyncKeyState(0x78) } as u16 & 0x8000 != 0);
    }
}

/// The time between two readings of F9 by [`poll_key`].
const POLL_EVERY_MS: u64 = 50;

/// The next size: small, medium, off, and small again.
pub fn toggle() {
    toggles();
    let now = Size::of(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
    super::painted::sized(now);
}

/// Shows the panel at `size` from now on (the settings menu): as F9 would after enough presses.
pub fn set_size(size: Size) {
    let t = toggles();
    let ahead = (size as u32 + 6 - t % 6) % 6;
    if ahead == 0 {
        return;
    }
    TOGGLES.store(t + ahead, Ordering::Release);
    super::painted::sized(size);
}

/// Reads NoExcuse-FG's active multiplier and latest output FPS from `fsr\rdna_mlfg.log`
/// (with fallback to `FrameGenMode` in `fsr\rdna3_mlfg.ini`). Cached for 400 ms.
pub(super) fn noexcuse_live() -> Option<(u32, f64)> {
    use std::io::{Read, Seek, SeekFrom};
    static LAST_READ_MS: AtomicU64 = AtomicU64::new(0);
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static CACHED_MULT: AtomicU32 = AtomicU32::new(0);
    static CACHED_OUT_BITS: AtomicU64 = AtomicU64::new(0);

    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST_READ_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 400 {
        let m = CACHED_MULT.load(Ordering::Relaxed);
        return (m >= 2).then(|| (m, f64::from_bits(CACHED_OUT_BITS.load(Ordering::Relaxed))));
    }
    LAST_READ_MS.store(now, Ordering::Relaxed);

    let exe = std::env::current_exe().ok()?;
    let fsr_dir = exe.parent()?.join("fsr");
    if !fsr_dir.join("fsr402_core.dll").is_file() {
        CACHED_MULT.store(0, Ordering::Relaxed);
        return None;
    }

    let mut mult: u32 = 0;
    let mut out_fps: f64 = 0.0;
    if let Ok(mut f) = std::fs::File::open(fsr_dir.join("rdna_mlfg.log")) {
        let len = f.metadata().ok().map(|m| m.len()).unwrap_or(0);
        let read_from = len.saturating_sub(8192);
        if f.seek(SeekFrom::Start(read_from)).is_ok() {
            let mut buf = String::new();
            let _ = f.read_to_string(&mut buf);
            for line in buf.lines().rev() {
                if let Some(pos) = line.find("MFG LIVE ") {
                    let rest = &line[pos + "MFG LIVE ".len()..];
                    if let Some(xpos) = rest.find('x') {
                        if let Ok(m) = rest[..xpos].trim().parse::<u32>() {
                            if (2..=8).contains(&m) {
                                mult = m;
                                if let Some(opos) = rest.find("Out=") {
                                    let orest = &rest[opos + 4..];
                                    let num: String = orest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                    out_fps = num.parse::<f64>().unwrap_or(0.0);
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    if mult < 2 {
        if let Ok(ini) = std::fs::read_to_string(fsr_dir.join("rdna3_mlfg.ini")) {
            for line in ini.lines() {
                let t = line.trim();
                if let Some(v) = t.strip_prefix("FrameGenMode=") {
                    if let Ok(m) = v.trim().parse::<u32>() {
                        if (2..=8).contains(&m) {
                            mult = m;
                        }
                    }
                }
            }
        }
    }
    CACHED_MULT.store(mult, Ordering::Relaxed);
    CACHED_OUT_BITS.store(out_fps.to_bits(), Ordering::Relaxed);
    (mult >= 2).then_some((mult, out_fps))
}

/// Frame generation now: frames shown for each of the title's (0: off), its name, whether it is
/// AMD's (one added to each), and whether Streamline/proxy presents the generated frames (our presents
/// then count only the title's).
pub(super) fn generation() -> (u32, &'static str, bool, bool) {
    if crate::slfg::live() {
        let n = crate::slfg::shown_per_frame();
        return if n > 1 { (n, "DLSS", false, true) } else { (0, "", false, true) };
    }
    match crate::dlssfg::running() {
        Some(g) => {
            if matches!(g, crate::dlssfg::Generator::Fsr) {
                if let Some((ne_mult, _)) = noexcuse_live() {
                    return (ne_mult, "MLFG", true, true);
                }
            }
            (
                crate::dlssfg::generated_each() + 1,
                g.name(),
                matches!(g, crate::dlssfg::Generator::Fsr | crate::dlssfg::Generator::Ditto),
                false,
            )
        }
        None => (0, "", false, false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The card's busy share over the frame line's last second in percent, as f32 bits (NaN before the
/// first, and while it is not known).
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figure of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: Option<f64>) {
    BUSY.store((busy_percent.unwrap_or(f64::NAN) as f32).to_bits(), Ordering::Relaxed);
}

static LIVE_SETTING_HOOK: std::sync::OnceLock<fn(&str, &str)> = std::sync::OnceLock::new();

/// Registers a callback (from `larp-hle::settings`) to apply live `settings.ini`
/// changes sent via `.hw_live.cmd` by the native `HEATWAVE` Pause Menu page.
pub fn set_live_setting_hook(f: fn(&str, &str)) {
    let _ = LIVE_SETTING_HOOK.set(f);
}

fn poll_live_cmd() {
    static LAST_CMD: AtomicU64 = AtomicU64::new(0);
    static START_CMD: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let now = START_CMD.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST_CMD.load(Ordering::Relaxed);
    if last != 0 && now - last < 50 {
        return;
    }
    LAST_CMD.store(now, Ordering::Relaxed);
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let path = dir.join(".hw_live.cmd");
    if !path.exists() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let _ = std::fs::remove_file(&path);
    let mut repaint = false;
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        match k.as_str() {
            "perf_overlay_type" | "overlay" => {
                let sz = match v.to_ascii_lowercase().as_str() {
                    "mini" | "small" | "minimal" => Size::Small,
                    "fps" => Size::Fps,
                    "frame_timing" | "timing" | "large" | "wide" => Size::Large,
                    "full" | "medium" => Size::Medium,
                    "ultra" => Size::Ultra,
                    _ => Size::Off,
                };
                set_size(sz);
                repaint = true;
            }
            "perf_overlay_corner" | "corner" => {
                super::panels::set("panel_corner", v);
                repaint = true;
            }
            "perf_overlay_scale" | "scale" => {
                super::panels::set("panel_scale", v);
                repaint = true;
            }
            "perf_overlay_opacity" | "opacity" => {
                super::panels::set("panel_opacity", v);
                repaint = true;
            }
            "perf_overlay_fg_opacity" | "fg_opacity" => {
                super::panels::set("panel_fg_opacity", v);
                repaint = true;
            }
            "display_mode" => {
                let borderless = !v.eq_ignore_ascii_case("windowed");
                let _ = crate::set_borderless(borderless);
            }
            other => {
                if let Some(hook) = LIVE_SETTING_HOOK.get() {
                    hook(other, v);
                }
            }
        }
    }
    if repaint {
        let cur = size();
        super::painted::sized(cur);
    }
}

/// One of the title's frames reached the host's present (on either path).
pub(crate) fn frame() {
    poll_key();
    poll_live_cmd();
    if size() != Size::Off {
        super::painted::frame(PRESENTS.load(Ordering::Relaxed));
    }
}

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame. Both F9
/// panels use the mean duration of the slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}
