//! The small and the full performance panel, painted: the frame thread only records frame times ([`frame`]); a
//! thread of its own paints the panel twice a second (GDI, Windows' own fonts) into a picture the
//! overlay blends over the output. The drawing is the author's own, ported from his panels for
//! VIctory and Darner (`painted/*`).

mod canvas;
mod full;
mod large;
mod paint;
mod small;
mod telemetry;
mod vitals;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use paint::Snapshot;

/// How often the panel is painted anew.
const EVERY: Duration = Duration::from_millis(500);
/// What the 1 % low is of.
const MINUTE_MS: f64 = 60_000.0;
/// After the panel opens, frames are not counted for this long (the first frames after a load or
/// a switch are not the game's usual ones).
const WARM_MS: f64 = 2000.0;
/// What the full panel's line of frame times goes back.
const LINE_MS: f64 = 10_000.0;
/// The shortest while a rate is figured over.
const MIN_RATE_MS: f64 = 100.0;

/// The output's size the panel was last asked for, as `width << 32 | height` (0: not yet).
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// The frames recorded while the panel shows.
struct Recorder {
    start: Instant,
    /// The last minute's counted frames: when each ended (ms since `start`) and its time.
    minute: VecDeque<(f64, f32)>,
    /// The presents' count and the time at the last paint, and the title's frames since.
    counts: (u64, f64, u32),
    /// All presents Windows was given by the last paint, where another program adds to ours
    /// (`crate::truepresents`).
    all: Option<u64>,
    last_paint: f64,
    /// When the last frame was noted.
    last_frame: Option<Instant>,
    to_paint: Sender<Snapshot>,
}

static RECORDER: Mutex<Option<Recorder>> = Mutex::new(None);

/// One of the title's frames reached the host's present, while a painted panel shows.
pub(super) fn frame(presents: u64) {
    let mut held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    // The size is read again under the lock that hiding the panel takes: a present that read it
    // before F9 turned the panel off must not make a record (and a thread) anew.
    let size = super::perf::size();
    if size == super::perf::Size::Off {
        return;
    }
    let r = held.get_or_insert_with(|| Recorder {
        start: Instant::now(),
        minute: VecDeque::new(),
        counts: (presents, 0.0, 0),
        all: None,
        last_paint: -1e9,
        last_frame: None,
        to_paint: painter(),
    });
    let at = Instant::now();
    let now = at.duration_since(r.start).as_secs_f64() * 1000.0;
    // (The time since the last frame: none at the first.)
    let ms = r
        .last_frame
        .replace(at)
        .map_or(0.0, |last| at.duration_since(last).as_secs_f32() * 1000.0);
    r.counts.2 += 1;
    if ms > 0.0 && now >= WARM_MS {
        r.minute.push_back((now, ms));
        while r.minute.front().is_some_and(|f| now - f.0 > MINUTE_MS) {
            r.minute.pop_front();
        }
    }
    // (Not at the first frames: a rate over a few milliseconds is not one.)
    if now - r.last_paint < EVERY.as_secs_f64() * 1000.0 || now - r.counts.1 < MIN_RATE_MS {
        return;
    }
    r.last_paint = now;
    let snapshot = r.snapshot(now, presents, size);
    let _ = r.to_paint.send(snapshot);
}

/// F9 or the menu changed the panel's size to `size`: the record goes with the panel.
pub(super) fn sized(size: super::perf::Size) {
    // Under the record's lock, with the painting thread's showing the picture: what it paints for
    // the size left is not shown after this.
    let mut held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if size == super::perf::Size::Off {
        *held = None;
    } else if let Some(r) = held.as_mut() {
        // (From one painted size to the other the record goes on, painted anew at the next frame.)
        r.last_paint = -1e9;
    }
    if size == super::perf::Size::Off {
        super::hide_corner();
    }
}

impl Recorder {
    fn snapshot(&mut self, now: f64, presents: u64, size: super::perf::Size) -> Snapshot {
        // Rates over the last paint's while.
        let (presents0, at0, frames) = self.counts;
        let secs = ((now - at0) / 1000.0).max(0.001);
        let title = f64::from(frames) / secs;
        let screen = (presents - presents0) as f64 / secs;
        self.counts = (presents, now, 0);
        let lows = super::perf::frame_lows(self.minute.iter().map(|f| f.1));
        let (p50_ms, p95_ms, p99_ms) = if self.minute.len() >= 10 {
            let mut sorted: Vec<f32> = self.minute.iter().map(|f| f.1).collect();
            sorted.sort_unstable_by(|a, b| a.total_cmp(b));
            let pct = |q: f32| -> f64 {
                let idx = ((sorted.len() - 1) as f32 * q).round() as usize;
                f64::from(sorted[idx.min(sorted.len() - 1)])
            };
            (pct(0.50), pct(0.95), pct(0.99))
        } else {
            (0.0, 0.0, 0.0)
        };
        let spent: f64 = self.minute.iter().map(|f| f64::from(f.1)).sum();
        let avg_fps = if spent > 0.0 { self.minute.len() as f64 * 1000.0 / spent } else { 0.0 };
        let (mut times, _, amd, streamline) = super::perf::generation();
        // Frames another program makes behind our presents (OptiScaler's): counted at Windows' own.
        // (Not beside a generator of ours, whose presents are counted already.)
        let mut beyond = None;
        if times <= 1
            && let Some(all) = crate::truepresents::count(|| Some(crate::host::host()?.queue(crate::queues::GRAPHICS).clone()))
        {
            let made = self.all.replace(all).map_or(0.0, |was| (all - was) as f64 / secs);
            times = crate::truepresents::times(title, made);
            beyond = (times > 1).then_some(made);
        } else {
            self.all = None;
        }
        let (_, height) = output();
        Snapshot {
            fps: title,
            frame_ms: if title > 0.0 { 1000.0 / title } else { 0.0 },
            low1_fps: lows.map_or(0.0, |[ms, _, _]| 1000.0 / f64::from(ms)),
            low01_fps: lows.map_or(0.0, |[_, ms, _]| 1000.0 / f64::from(ms)),
            avg_fps,
            worst_ms: lows.map_or(0.0, |[_, _, ms]| f64::from(ms)),
            p50_ms,
            p95_ms,
            p99_ms,
            frame_count: presents,
            times: if matches!(size, super::perf::Size::Large | super::perf::Size::Medium | super::perf::Size::Ultra) {
                let from = self.minute.partition_point(|f| now - f.0 > LINE_MS);
                self.minute.range(from..).map(|f| f.1).collect()
            } else {
                Vec::new()
            },
            generation: (times, amd),
            // (Through Streamline/NoExcuse proxy our presents are the title's: prefer live proxy FPS when available.)
            screen_fps: if let Some(made) = beyond {
                made
            } else if times > 1 && streamline {
                if amd
                    && let Some((_, ne_out)) = super::perf::noexcuse_live()
                    && ne_out > 1.0
                {
                    ne_out
                } else {
                    title * f64::from(times)
                }
            } else if times > 1 {
                screen
            } else {
                title
            },
            counted: lows.is_some(),
            height,
            size,
            vitals: paint::Vitals::default(),
        }
    }
}

fn output() -> (u32, u32) {
    match OUTPUT.load(Ordering::Relaxed) {
        0 => (1920, 1080),
        v => ((v >> 32) as u32, v as u32),
    }
}

/// A painted picture: its size and straight-alpha pixels.
type Strip = Arc<(u32, u32, Vec<[u8; 4]>)>;

/// Starts the painting thread; it ends when the recorder (the sender) goes.
fn painter() -> Sender<Snapshot> {
    let (to, from) = std::sync::mpsc::channel::<Snapshot>();
    let _ = std::thread::Builder::new()
        .name("larp-perf-panel".into())
        .spawn(move || paint_loop(from));
    to
}

fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.25_f32;
    let c3 = c1 + 1.0;
    let tm = t - 1.0;
    1.0 + c3 * tm * tm * tm + c1 * tm * tm
}

/// Renders a single clean glass card (`cur_w x cur_h`, `cur_r`) with ONE background shade,
/// ONE rim border, and the unshaded `target_fg` content blended smoothly inside it — no
/// double-card, no double-shading, no empty box pop-in.
fn morph_shape_frame(
    target_fg: &canvas::Canvas,
    cur_w: u32,
    cur_h: u32,
    cur_r: f32,
    content_alpha: f32,
    strength: f32,
) -> Vec<[u8; 4]> {
    let w = cur_w.max(8);
    let h = cur_h.max(8);
    let mut px = vec![0u8; (w as usize) * (h as usize) * 4];
    if strength > 0.0 {
        shade(&mut px, w, |_| strength);
    }

    // Center-blend only the unshaded foreground pixels (text, bars, graphs) onto the single card.
    let ca = content_alpha.clamp(0.0, 1.0);
    if ca > 0.01 {
        let ox = (w as i32 - target_fg.w as i32) / 2;
        let oy = (h as i32 - target_fg.h as i32) / 2;
        for y in 0..h {
            let ty = y as i32 - oy;
            if ty < 0 || ty >= target_fg.h as i32 {
                continue;
            }
            for x in 0..w {
                let tx = x as i32 - ox;
                if tx < 0 || tx >= target_fg.w as i32 {
                    continue;
                }
                let si = (ty as usize * target_fg.w as usize + tx as usize) * 4;
                let di = (y as usize * w as usize + x as usize) * 4;
                let src_a = target_fg.px[si + 3];
                if src_a == 0 {
                    continue;
                }
                let sa = (f32::from(src_a) / 255.0) * ca;
                let inv = 1.0 - sa;
                for c in 0..3 {
                    let v = f32::from(target_fg.px[si + c]) * ca + f32::from(px[di + c]) * inv;
                    px[di + c] = v.round().clamp(0.0, 255.0) as u8;
                }
                let da = (f32::from(px[di + 3]) / 255.0) * inv + sa;
                px[di + 3] = (da * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    draw_border(&mut px, w, h, cur_r, [255, 255, 255], 0.22);
    round_corners(&mut px, w, h, cur_r);
    straight(&px)
}

fn radius_for(size: super::perf::Size, h: u32, k: f32) -> f32 {
    match size {
        super::perf::Size::Medium | super::perf::Size::Ultra => 12.0 * k,
        super::perf::Size::Large | super::perf::Size::Fps => 10.0 * k,
        _ => (h as f32 / 2.0).min(14.0 * k),
    }
}

fn bg_strength() -> f32 {
    let mode = super::panels::glass_mode();
    let op = super::panels::opacity();
    if op <= 0.005 {
        0.0
    } else if mode == "solid" {
        0.96
    } else {
        (op * 0.92).clamp(0.0, 0.96)
    }
}

fn paint_loop(from: Receiver<Snapshot>) {
    let mut meter = vitals::Meter::new();
    let mut last_size: Option<super::perf::Size> = None;
    let mut last_geom: Option<(u32, u32, f32)> = None;
    while let Ok(mut s) = from.recv() {
        // Only the newest.
        while let Ok(newer) = from.try_recv() {
            s = newer;
        }
        if RECORDER.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            continue;
        }
        if s.size == super::perf::Size::Medium || s.size == super::perf::Size::Large || s.size == super::perf::Size::Fps || s.size == super::perf::Size::Ultra {
            s.vitals = meter.read(s.size == super::perf::Size::Ultra);
        }
        let fg_canvas = foreground(&s);
        let strength = bg_strength();
        let target_r = radius_for(s.size, fg_canvas.h, fg_canvas.k);
        let size_changed = last_size != Some(s.size);
        let prev_geom = last_geom;
        last_size = Some(s.size);
        last_geom = Some((fg_canvas.w, fg_canvas.h, target_r));

        // Real-time bouncy shape morph when switching overlay types in-game.
        if size_changed {
            let (sw, sh, sr) = prev_geom.unwrap_or((
                ((fg_canvas.w as f32) * 0.72).round().max(32.0) as u32,
                ((fg_canvas.h as f32) * 0.72).round().max(24.0) as u32,
                target_r,
            ));
            let morph_start = Instant::now();
            let morph_dur = Duration::from_millis(280);
            loop {
                let elapsed = morph_start.elapsed();
                if elapsed >= morph_dur {
                    break;
                }
                let t = (elapsed.as_secs_f32() / morph_dur.as_secs_f32()).clamp(0.0, 1.0);
                let e = ease_out_back(t);
                let cur_w = (sw as f32 + (fg_canvas.w as f32 - sw as f32) * e).round().max(24.0) as u32;
                let cur_h = (sh as f32 + (fg_canvas.h as f32 - sh as f32) * e).round().max(20.0) as u32;
                let cur_r = (sr + (target_r - sr) * e).max(4.0);
                // Reveal content smoothly right as the card begins settling (no empty box flash).
                let ca = ((t - 0.08) / 0.70).clamp(0.0, 1.0);
                let ca_eased = 1.0 - (1.0 - ca).powi(3);
                let frame = Arc::new((cur_w, cur_h, morph_shape_frame(&fg_canvas, cur_w, cur_h, cur_r, ca_eased, strength)));
                let held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
                if held.is_none() || super::perf::size() != s.size {
                    break;
                }
                super::show_painted_in_corner(shows(frame));
                drop(held);
                std::thread::sleep(Duration::from_millis(16));
            }
        }

        let canvas = finish_card(fg_canvas, strength, target_r);
        let strip = Arc::new((canvas.w, canvas.h, straight(&canvas.px)));
        // Under the record's lock, which a change of size takes: a picture made as the panel is
        // hidden is not shown after.
        let held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_some() && super::perf::size() == s.size {
            super::show_painted_in_corner(shows(strip));
        }
    }
}

/// Paints only the unshaded foreground content (text, bars, graphs) with Overlay Opacity applied.
fn foreground(s: &Snapshot) -> canvas::Canvas {
    let fg = if s.size == super::perf::Size::Ultra {
        super::panels::fg_opacity().min(0.95)
    } else {
        super::panels::fg_opacity()
    };
    let mut canvas = match s.size {
        super::perf::Size::Small => small::paint(s, s.height),
        super::perf::Size::Fps => telemetry::paint_fps(s, s.height),
        super::perf::Size::Large => telemetry::paint_frame_timing(s, s.height),
        super::perf::Size::Medium => telemetry::paint_full(s, s.height),
        super::perf::Size::Ultra => telemetry::paint_ultra(s, s.height),
        super::perf::Size::Off => small::paint(s, s.height),
    };
    if fg < 0.995 {
        for p in canvas.px.chunks_exact_mut(4) {
            for c in 0..4 {
                p[c] = (f32::from(p[c]) * fg).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    canvas
}

/// Applies the single background shade, crisp rim border, and rounded corners onto `canvas`.
fn finish_card(mut canvas: canvas::Canvas, strength: f32, r: f32) -> canvas::Canvas {
    if strength > 0.0 {
        shade(&mut canvas.px, canvas.w, |_| strength);
    }
    draw_border(&mut canvas.px, canvas.w, canvas.h, r, [255, 255, 255], 0.22);
    round_corners(&mut canvas.px, canvas.w, canvas.h, r);
    canvas
}

/// The panel of `s`, with its glassy background (0% = pure transparent!), independent fg opacity,
/// crisp subtle border outline, and smooth rounded corners.
#[cfg(test)]
fn picture(s: &Snapshot) -> canvas::Canvas {
    let fg = foreground(s);
    let r = radius_for(s.size, fg.h, fg.k);
    finish_card(fg, bg_strength(), r)
}

/// Draws a razor-thin rounded glass rim border around the panel (keeps 0% background readable).
fn draw_border(px: &mut [u8], w: u32, h: u32, radius: f32, rgb: [u8; 3], alpha: f32) {
    if w < 4 || h < 4 {
        return;
    }
    let wf = w as f32;
    let hf = h as f32;
    let r = radius.min(wf * 0.5).min(hf * 0.5);
    for y in 0..h {
        let yf = y as f32 + 0.5;
        let dy = if yf < r { r - yf } else if yf > hf - r { yf - (hf - r) } else { 0.0 };
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let dx = if xf < r { r - xf } else if xf > wf - r { xf - (wf - r) } else { 0.0 };
            let dist = if dx > 0.0 || dy > 0.0 {
                (dx * dx + dy * dy).sqrt() - r
            } else {
                let edge = xf.min(wf - xf).min(yf).min(hf - yf);
                -edge
            };
            if dist >= -1.2 && dist <= 0.2 {
                let i = ((y * w + x) * 4) as usize;
                let inv = 1.0 - alpha;
                px[i] = (f32::from(px[i]) * inv + f32::from(rgb[0]) * alpha).round().min(255.0) as u8;
                px[i + 1] = (f32::from(px[i + 1]) * inv + f32::from(rgb[1]) * alpha).round().min(255.0) as u8;
                px[i + 2] = (f32::from(px[i + 2]) * inv + f32::from(rgb[2]) * alpha).round().min(255.0) as u8;
                px[i + 3] = (f32::from(px[i + 3]) * inv + 255.0 * alpha).round().min(255.0) as u8;
            }
        }
    }
}

/// Smoothly rounds the corners of a premultiplied RGBA picture with a subtle frosted edge highlight.
fn round_corners(px: &mut [u8], w: u32, h: u32, radius: f32) {
    if w == 0 || h == 0 || radius <= 0.5 {
        return;
    }
    let wf = w as f32;
    let hf = h as f32;
    let r = radius.min(wf * 0.5).min(hf * 0.5);
    for y in 0..h {
        let yf = y as f32 + 0.5;
        let dy = if yf < r { r - yf } else if yf > hf - r { yf - (hf - r) } else { 0.0 };
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let dx = if xf < r { r - xf } else if xf > wf - r { xf - (wf - r) } else { 0.0 };
            let d = (dx * dx + dy * dy).sqrt();
            let idx = ((y * w + x) * 4) as usize;
            if d > r + 0.7 {
                px[idx] = 0;
                px[idx + 1] = 0;
                px[idx + 2] = 0;
                px[idx + 3] = 0;
            } else if d > r - 0.7 {
                let cov = ((r + 0.7) - d) / 1.4;
                let cov = cov.clamp(0.0, 1.0);
                px[idx] = (f32::from(px[idx]) * cov).round() as u8;
                px[idx + 1] = (f32::from(px[idx + 1]) * cov).round() as u8;
                px[idx + 2] = (f32::from(px[idx + 2]) * cov).round() as u8;
                px[idx + 3] = (f32::from(px[idx + 3]) * cov).round() as u8;
            }
        }
    }
}

/// The background's colour gradient under a premultiplied picture `w` wide, `strength(row)` (0 to
/// 1) at each row.
fn shade(px: &mut [u8], w: u32, strength: impl Fn(usize) -> f32) {
    // The colour chosen in the menu, at the picture's corners (top left, top right, bottom left,
    // bottom right).
    let colour = super::panels::background();
    let rows = px.len() / (w as usize * 4).max(1);
    for (y, row) in px.chunks_exact_mut((w * 4) as usize).enumerate() {
        let s = strength(y).clamp(0.0, 1.0);
        if s <= 0.0 {
            continue;
        }
        let fy = y as f32 / rows.max(2).saturating_sub(1) as f32;
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let fx = x as f32 / w.max(2).saturating_sub(1) as f32;
            let a = f32::from(p[3]) / 255.0;
            let under = s * (1.0 - a);
            for i in 0..3 {
                let top = colour[0][i] + (colour[1][i] - colour[0][i]) * fx;
                let bottom = colour[2][i] + (colour[3][i] - colour[2][i]) * fx;
                let at = top + (bottom - top) * fy;
                p[i] = (f32::from(p[i]) + under * at).round().min(255.0) as u8;
            }
            p[3] = ((a + under) * 255.0).round() as u8;
        }
    }
}

/// Premultiplied RGBA bytes as straight-alpha pixels.
fn straight(px: &[u8]) -> Vec<[u8; 4]> {
    px.chunks_exact(4)
        .map(|p| {
            let a = p[3];
            if a == 0 {
                [0, 0, 0, 0]
            } else {
                let un =
                    |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                [un(p[0]), un(p[1]), un(p[2]), a]
            }
        })
        .collect()
}

/// A painter for the overlay giving `strip`, if it was painted for that output.
fn shows(strip: Strip) -> super::Painter {
    let painted_for = output();
    Arc::new(move |w, h| {
        OUTPUT.store((u64::from(w) << 32) | u64::from(h), Ordering::Relaxed);
        // (Whether it fits is the overlay's to say, once squeezed as the picture is.)
        ((w, h) == painted_for && strip.1 > 0).then(|| (strip.0, strip.1, strip.2.clone()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recorder with `frames` counted frames in its last minute, as 10 ms ones.
    fn recorder_with(frames: usize) -> Recorder {
        let (to_paint, _) = std::sync::mpsc::channel();
        Recorder {
            start: Instant::now(),
            minute: (0..frames).map(|i| (i as f64, 10.0)).collect(),
            counts: (0, 0.0, 0),
            all: None,
            last_paint: -1e9,
            last_frame: None,
            to_paint,
        }
    }

    /// The 1 % low is shown from 100 frames and includes the whole slow tail.
    #[test]
    fn low_needs_enough_frames() {
        assert!(!recorder_with(0).snapshot(1000.0, 0, super::super::perf::Size::Small).counted);
        assert!(!recorder_with(1).snapshot(1000.0, 0, super::super::perf::Size::Small).counted);
        assert!(!recorder_with(99).snapshot(1000.0, 0, super::super::perf::Size::Small).counted);
        assert!(recorder_with(100).snapshot(1000.0, 0, super::super::perf::Size::Small).counted);
        let mut r = recorder_with(200);
        r.minute[0].1 = 90.0;
        assert_eq!(r.snapshot(2000.0, 0, super::super::perf::Size::Small).low1_fps, 20.0);
    }

    /// The panel over a grey picture, at several screens' sizes, written where
    /// `LARP_PANEL_PICTURES` says (nothing is written without it).
    #[test]
    fn pictures() {
        let Some(dir) = std::env::var_os("LARP_PANEL_PICTURES") else {
            return;
        };
        for (w, h) in [
            (1280u32, 720u32),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (2560, 1600),
        ] {
            for (size, name) in [(super::super::perf::Size::Small, "small"), (super::super::perf::Size::Medium, "full")] {
            let s = Snapshot {
                fps: 46.0,
                frame_ms: 21.7,
                low1_fps: 31.0,
                low01_fps: 24.0,
                avg_fps: 43.0,
                worst_ms: 58.0,
                p50_ms: 21.5,
                p95_ms: 24.8,
                p99_ms: 36.2,
                frame_count: 1234,
                times: (0..460).map(|i| 21.0 + 2.5 * (i as f32 * 0.21).sin() + (i * 37 % 11) as f32 * 0.25 + if i % 170 == 120 { 21.0 } else { 0.0 }).collect(),
                generation: (0, false),
                screen_fps: 46.0,
                counted: true,
                height: h,
                size,
                vitals: paint::Vitals {
                    gpu_name: "AMD Radeon RX 6650 XT".to_owned(),
                    cpu_name: "AMD Ryzen 7 5700X3D".to_owned(),
                    upscaler: "FSR 4.1.2".to_owned(),
                    output: (1920, 1080),
                    render: Some((1280, 720)),
                    quality: Some("Quality"),
                    gpu: Some(97.0),
                    cpu: Some(41.0),
                    gpu_temp: Some(62),
                    gpu_clock: Some(2610),
                    gpu_power: Some(128),
                    cpu_own: Some(35.0),
                    ram_own: Some(11 << 30),
                    compiling: 14,
                    vram: Some((6 << 30, 7270 << 20)),
                    ram: Some((30 << 30, 32 << 30)),
                    vram_pools: [0; 9],
                    rt_on: false,
                    build: "d3709fb9".to_owned(),
                    cpu_cores: 12,
                    top_threads: Vec::new(),
                },
            };
            let canvas = picture(&s);
            let shown = straight(&canvas.px);
            let mut px = vec![[70u8, 80, 90]; (w * h) as usize];
            let (x0, y0) =
                super::super::panels::place((canvas.w, canvas.h), (w, h), (14 * h).div_ceil(941));
            for y in 0..canvas.h.min(h.saturating_sub(y0)) {
                for x in 0..canvas.w.min(w.saturating_sub(x0)) {
                    let [r, g, b, a] = shown[(y * canvas.w + x) as usize];
                    let d = &mut px[((y0 + y) * w + x0 + x) as usize];
                    let mix = |o: u8, c: u8| {
                        ((u32::from(c) * u32::from(a) + u32::from(o) * (255 - u32::from(a))) / 255)
                            as u8
                    };
                    *d = [mix(d[0], r), mix(d[1], g), mix(d[2], b)];
                }
            }
            let mut out = format!("P6 {w} {h} 255\n").into_bytes();
            out.extend(px.iter().flatten());
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}-{w}x{h}.ppm")),
                out,
            )
            .expect("written");
            }
        }
    }
}
