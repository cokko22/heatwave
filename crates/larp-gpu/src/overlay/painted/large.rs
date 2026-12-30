//! The large performance panel (compact horizontal card):
//! FPS / AVG / 1% LOW / 0.1% LOW KPI row, frame-time graph, GPU / CPU strip,
//! and side-by-side VRAM (#8f7bff purple) & RAM (#4fd8c4 teal) bars.

use super::super::panels;
use super::canvas::{Align, Canvas};
use super::paint::{LABEL, LIMIT, Snapshot, TEXT};

const WIDTH: f32 = 390.0;
const PAD: f32 = 14.0;
const TOP_MS: f32 = 1000.0 / 30.0;

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

fn heights(times: &[f32], points: usize) -> Vec<f32> {
    if times.is_empty() || points == 0 {
        return Vec::new();
    }
    let top = times.iter().copied().fold(TOP_MS, f32::max) * 1.12;
    let points = points.min(times.len());
    (0..points)
        .map(|i| {
            times[i * times.len() / points..(i + 1) * times.len() / points]
                .iter()
                .copied()
                .fold(0.0, f32::max)
                / top
        })
        .collect()
}

pub(super) fn paint(s: &Snapshot, height: u32) -> Canvas {
    let k = super::small::scale(height) * panels::scale();
    let v = &s.vitals;
    let accent = panels::accent_rgb();
    let vram_col: [u8; 3] = [143, 123, 255]; // #8f7bff purple
    let ram_col: [u8; 3] = [79, 216, 196];   // #4fd8c4 teal

    let tall: f32 = 152.0;
    let mut c = Canvas::new((WIDTH * k).ceil() as u32, (tall * k).ceil() as u32);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };

    let left = PAD * k;
    let right = (WIDTH - PAD) * k;
    let inner_w = right - left;

    // 1. Top KPI row: FPS / AVG / 1% LOW / 0.1% LOW
    let col_w = inner_w / 4.0;
    c.text(left, (PAD - 2.0) * k, 9.0 * k, 500, LABEL, 1.0, Align::Left, "FPS");
    c.text(left - 1.0 * k, (PAD + 6.0) * k, 26.0 * k, 700, accent, 1.0, Align::Left, &format!("{:.0}", s.fps));

    let avg_s = if s.counted { format!("{:.1}", s.avg_fps) } else { "\u{2013}".to_owned() };
    let l1_s = if s.counted { format!("{:.1}", s.low1_fps) } else { "\u{2013}".to_owned() };
    let l01_s = if s.counted { format!("{:.1}", s.low01_fps) } else { "\u{2013}".to_owned() };

    let c1 = left + col_w * 1.12;
    c.text(c1, (PAD - 2.0) * k, 9.0 * k, 500, LABEL, 1.0, Align::Left, "AVG");
    c.text(c1, (PAD + 11.0) * k, 16.0 * k, 600, TEXT, 1.0, Align::Left, &avg_s);

    let c2 = left + col_w * 2.12;
    c.text(c2, (PAD - 2.0) * k, 9.0 * k, 500, LABEL, 1.0, Align::Left, "1% LOW");
    c.text(c2, (PAD + 11.0) * k, 16.0 * k, 600, TEXT, 1.0, Align::Left, &l1_s);

    let c3 = left + col_w * 3.12;
    c.text(c3, (PAD - 2.0) * k, 9.0 * k, 500, LABEL, 1.0, Align::Left, "0.1% LOW");
    c.text(c3, (PAD + 11.0) * k, 16.0 * k, 600, LABEL, 1.0, Align::Left, &l01_s);

    // 2. Compact frame-time graph area
    let g_top = (PAD + 38.0) * k;
    let g_h = 42.0 * k;
    c.bar(left, g_top, inner_w, g_h, [0, 0, 0], 0.24);
    c.text(
        left + 6.0 * k,
        g_top + 3.0 * k,
        9.0 * k,
        500,
        LABEL,
        1.0,
        Align::Left,
        &format!("FRAME TIME  \u{b7}  {:.1} ms", s.frame_ms),
    );
    let pts = heights(&s.times, 90);
    c.line((left + 5.0 * k, g_top + 15.0 * k, inner_w - 10.0 * k, g_h - 19.0 * k), &pts, (1.6 * k).max(1.3), accent);

    // 3. GPU / CPU quick strip
    let strip_y = (PAD + 87.0) * k;
    let gpu_txt = match (v.gpu, v.gpu_temp) {
        (Some(p), Some(t)) => format!("GPU  {p:.0}%  \u{b7}  {t}\u{b0}"),
        (Some(p), None) => format!("GPU  {p:.0}%"),
        _ => "GPU  \u{2013}".to_owned(),
    };
    let cpu_txt = match v.cpu {
        Some(p) => format!("CPU  {p:.0}%  \u{b7}  {}\u{d7}{}", v.output.0, v.output.1),
        None => format!("CPU  \u{2013}  \u{b7}  {}\u{d7}{}", v.output.0, v.output.1),
    };
    c.text(left, strip_y, 10.5 * k, 600, TEXT, 1.0, Align::Left, &gpu_txt);
    c.text(right, strip_y, 10.5 * k, 500, LABEL, 1.0, Align::Right, &cpu_txt);

    // 4. Side-by-side VRAM & RAM bars
    let bar_y = (PAD + 106.0) * k;
    let gap = 12.0 * k;
    let half_w = (inner_w - gap) * 0.5;
    let bar_h = (4.0 * k).max(3.0);

    // Left: VRAM (#8f7bff)
    let (vram_says, vram_pct, vram_lim) = match v.vram {
        Some((used, of)) => {
            let p = (used as f64 / of.max(1) as f64) as f32;
            (format!("{:.1} / {:.1} GB", gb(used), (gb(of) * 10.0).floor() / 10.0), p, p >= 0.96)
        }
        None => ("\u{2013}".to_owned(), 0.0, false),
    };
    c.text(left, bar_y, 9.5 * k, 600, LABEL, 1.0, Align::Left, "VRAM");
    c.text(left + half_w, bar_y, 9.5 * k, 500, if vram_lim { LIMIT } else { TEXT }, 1.0, Align::Right, &vram_says);
    c.bar(left, bar_y + 15.0 * k, half_w, bar_h, TEXT, 0.14);
    c.bar(left, bar_y + 15.0 * k, half_w * vram_pct.clamp(0.0, 1.0), bar_h, if vram_lim { LIMIT } else { vram_col }, 1.0);

    // Right: RAM (#4fd8c4)
    let rx = left + half_w + gap;
    let (ram_says, ram_pct, ram_lim) = match v.ram {
        Some((used, of)) => {
            let p = (used as f64 / of.max(1) as f64) as f32;
            (format!("{:.1} / {:.0} GB", gb(used), gb(of)), p, p >= 0.92)
        }
        None => ("\u{2013}".to_owned(), 0.0, false),
    };
    c.text(rx, bar_y, 9.5 * k, 600, LABEL, 1.0, Align::Left, "RAM");
    c.text(rx + half_w, bar_y, 9.5 * k, 500, if ram_lim { LIMIT } else { TEXT }, 1.0, Align::Right, &ram_says);
    c.bar(rx, bar_y + 15.0 * k, half_w, bar_h, TEXT, 0.14);
    c.bar(rx, bar_y + 15.0 * k, half_w * ram_pct.clamp(0.0, 1.0), bar_h, if ram_lim { LIMIT } else { ram_col }, 1.0);

    c
}
