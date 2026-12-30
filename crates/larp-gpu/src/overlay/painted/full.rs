//! The full performance panel: the frame rate, its frame time and the lows; the last ten seconds'
//! frame times as a fine line, where a stutter is a peak; then how busy the card and the processor are
//! and how full the card's memory and the PC's are, a thin bar each; and pipelines while they are made.

use super::super::panels;
use super::canvas::{Align, Canvas};
use super::paint::{LABEL, LEAF, LIMIT, MINT, Snapshot, TEXT};

/// The panel's width, its margin and its rows' heights, in the reference's units (`small::scale`).
const WIDTH: f32 = 300.0;
const PAD: f32 = 18.0;
const HEAD: f32 = 62.0;
const LINE: f32 = 46.0;
const ROW: f32 = 34.0;
const FOOT: f32 = 22.0;
/// A name under a row's label, and the lines of figures at the end.
const NAME: f32 = 17.0;
const FACT: f32 = 22.0;
/// The line's top: a frame at 30 a second, or the longest shown.
const TOP_MS: f32 = 1000.0 / 30.0;

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

/// A row with a bar: its label, a quiet word before what it says, how full the bar is (0 to 1), and
/// whether that is its limit.
struct Meter {
    label: &'static str,
    aside: String,
    says: String,
    full: f32,
    limit: bool,
}

/// The card's memory in use, and what Windows allows the game of it now: other programs' use comes off, and it
/// changes as they come and go. To a tenth, the most cut and not rounded: 6.66 GB was shown as 7, and the card
/// was full at "6.5 of 7" (2026-12-26).
fn card_memory((used, of): (u64, u64)) -> String {
    format!("{:.1} / {:.1} GB", gb(used), (gb(of) * 10.0).floor() / 10.0)
}

/// The four rows.
fn meters(s: &Snapshot) -> [Meter; 4] {
    let v = &s.vitals;
    let none = || "\u{2013}".to_owned();
    let percent = |label, p: Option<f32>, limit: f32| Meter {
        label,
        aside: String::new(),
        says: p.map_or_else(none, |p| format!("{p:.0}%")),
        full: p.unwrap_or(0.0) / 100.0,
        limit: p.is_some_and(|p| p >= limit),
    };
    let memory = |label, m: Option<(u64, u64)>, limit: f32| {
        let full = m.map_or(0.0, |(used, of)| (used as f64 / of.max(1) as f64) as f32);
        Meter {
            label,
            aside: String::new(),
            says: m.map_or_else(none, |(used, of)| format!("{:.1} / {:.0} GB", gb(used), gb(of))),
            full,
            limit: full >= limit,
        }
    };
    // (A card at 100 % is what is wanted: never marked.)
    let mut gpu = percent("GPU", v.gpu, f32::INFINITY);
    gpu.aside = [
        v.gpu_temp.map(|t| format!("{t}\u{b0}")),
        v.gpu_clock.map(|c| format!("{:.1} GHz", f64::from(c) / 1000.0)),
        v.gpu_power.map(|p| format!("{p} W")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  ");
    let mut cpu = percent("CPU", v.cpu, 95.0);
    cpu.aside = v.cpu_own.map_or_else(String::new, |p| format!("game {p:.0}%"));
    let mut ram = memory("RAM", v.ram, 0.92);
    ram.aside = v.ram_own.map_or_else(String::new, |b| format!("game {:.1}", gb(b)));
    // (Marked from where the pool is given no more, `crate::pager`: some 290 MB before the end.)
    let mut vram = memory("VRAM", v.vram, 0.96);
    vram.says = v.vram.map_or_else(none, card_memory);
    [gpu, cpu, vram, ram]
}

/// `times` as heights for the line, a point each few units: the longest of its frames, so that no
/// stutter falls between two points.
fn heights(times: &[f32], points: usize) -> Vec<f32> {
    let top = times.iter().copied().fold(TOP_MS, f32::max) * 1.05;
    let points = points.min(times.len());
    (0..points)
        .map(|i| times[i * times.len() / points..(i + 1) * times.len() / points].iter().copied().fold(0.0, f32::max) / top)
        .collect()
}

pub(super) fn paint(s: &Snapshot, height: u32) -> Canvas {
    let k = super::small::scale(height) * panels::scale();
    let rows = meters(s);
    let v = &s.vitals;
    // The card's and the processor's names stand under their rows' labels.
    let names = [v.gpu_name.as_str(), v.cpu_name.as_str(), "", ""];
    let under: f32 = names.iter().filter(|n| !n.is_empty()).count() as f32 * NAME;
    let size = |(w, h): (u32, u32)| format!("{w} \u{d7} {h}");
    let facts = [
        ("Resolution", v.render.filter(|&r| r != v.output).map_or_else(|| size(v.output), |r| format!("{} from {}", size(v.output), size(r)))),
        ("Upscaler", v.upscaler.clone()),
        ("Last minute", if s.counted { format!("{:.0} fps average, longest {:.0} ms", s.avg_fps, s.worst_ms) } else { "\u{2013}".to_owned() }),
        (if v.upscaler.starts_with("DLSS") { "DLSS quality" } else { "FSR quality" }, v.quality.map_or_else(|| "\u{2013}".to_owned(), str::to_owned)),
    ];
    let tall = PAD + HEAD + LINE + ROW * rows.len() as f32 + under + FACT * facts.len() as f32 + 6.0 + PAD - 8.0;
    let mut c = Canvas::new((WIDTH * k).ceil() as u32, (tall * k).ceil() as u32);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    let (left, right) = (PAD * k, (WIDTH - PAD) * k);
    let mut text = |x: f32, y: f32, size: f32, weight: i32, colour, align, t: &str| {
        c.text(x, y * k, size * k, weight, colour, 1.0, align, t)
    };

    // The rate, large and light; while frames are generated the rate shown after it. At the right the
    // frame time over the 1 % low.
    let accent = panels::accent_rgb();
    let rate = text(left - 2.0 * k, PAD - 16.0, 48.0, 300, accent, Align::Left, &format!("{:.0}", s.fps));
    let x = left + rate;
    text(x, PAD + 18.5, 13.0, 400, LABEL, Align::Left, "fps");
    if s.generation.0 > 1 {
        text(x, PAD + 1.0, 13.0, 600, LEAF, Align::Left, &format!("{:.0}", s.screen_fps));
    }
    text(right, PAD - 1.5, 14.0, 400, TEXT, Align::Right, &format!("{:.1} ms", s.frame_ms));
    let low = if s.counted { format!("1% {:.0}   0.1% {:.0}", s.low1_fps, s.low01_fps) } else { "1% \u{2013}   0.1% \u{2013}".to_owned() };
    text(right, PAD + 18.5, 13.0, 400, LABEL, Align::Right, &low);

    let mut y = PAD + HEAD + LINE - 8.0;
    for m in &rows {
        text(left, y, 13.0, 400, LABEL, Align::Left, m.label);
        let wide = text(right, y - 0.5, 14.0, 400, if m.limit { LIMIT } else { TEXT }, Align::Right, &m.says);
        if !m.aside.is_empty() {
            text(right - wide - 6.0 * k, y, 13.0, 400, LABEL, Align::Right, &m.aside);
        }
        let name = names[rows.iter().position(|r| r.label == m.label).unwrap_or(2)];
        if !name.is_empty() {
            text(left, y + 17.0, 12.0, 600, MINT, Align::Left, name);
            y += NAME;
        }
        y += ROW;
    }
    y += 6.0;
    for (label, says) in &facts {
        text(left, y, 13.0, 400, LABEL, Align::Left, label);
        text(right, y, 13.0, 400, TEXT, Align::Right, says);
        y += FACT;
    }

    c.line((left, (PAD + HEAD - 14.0) * k, right - left, 34.0 * k), &heights(&s.times, 80), (1.5 * k).max(1.4), accent);
    let mut y = PAD + HEAD + LINE + 13.5;
    let (wide, thick) = (right - left, (3.0 * k).max(2.5));
    let vram_col: [u8; 3] = [143, 123, 255]; // #8f7bff purple
    let ram_col: [u8; 3] = [79, 216, 196];   // #4fd8c4 teal
    for (i, m) in rows.iter().enumerate() {
        if !names[i].is_empty() {
            y += NAME;
        }
        c.bar(left, y * k, wide, thick, TEXT, 0.14);
        let full = m.full.clamp(0.0, 1.0) * wide;
        let col = if m.limit {
            LIMIT
        } else if m.label == "VRAM" {
            vram_col
        } else if m.label == "RAM" {
            ram_col
        } else {
            accent
        };
        c.bar(left, y * k, full, thick, col, 1.0);
        y += ROW;
    }
    c
}

#[cfg(test)]
mod tests {
    /// Every frame is in a point, a stutter is the point's height, and nothing gives no line.
    #[test]
    fn a_stutter_stays_in_the_line() {
        let mut times = vec![20.0; 461];
        times[300] = 100.0;
        let line = super::heights(&times, 80);
        assert_eq!(line.len(), 80);
        assert_eq!(line.iter().filter(|&&h| h > 0.9).count(), 1);
        assert!(super::heights(&[], 80).is_empty());
    }
}

#[cfg(test)]
mod memory_tests {
    #[test]
    fn the_most_card_memory_is_what_windows_allows_never_more() {
        let says = |used: u64, of: u64| super::card_memory((used << 20, of << 20));
        assert_eq!(says(6683, 6824), "6.5 / 6.6 GB");
        assert_eq!(says(6853, 7203), "6.7 / 7.0 GB");
        assert_eq!(says(6000, 7165), "5.9 / 6.9 GB");
    }
}
