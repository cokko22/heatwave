//! The small performance panel: one line in the style of the others, the frame rate (and with frame
//! generation the rate shown), then unless hidden the frame time and the 1 % low.

use super::super::panels::{self, Part};
use super::canvas::{Align, Canvas};
use super::paint::{LABEL, LEAF, MINT, Snapshot, TEXT};

/// The reference's height: layouts are drawn for a screen of this many pixels and scaled to the
/// screen's own.
const REF_H: f32 = 941.0;

/// Reference units to pixels for a screen `height` high.
pub(super) fn scale(height: u32) -> f32 {
    (height as f32 / REF_H).max(0.5)
}

/// The small panel: one line in the medium panel's style, the frame rate (and with frame
/// generation the rate shown), then unless hidden the frame time and the 1 % low.
pub(super) fn paint(s: &Snapshot, height: u32) -> Canvas {
    let k = scale(height) * panels::scale();
    let accent = panels::accent_rgb();
    let mut parts: Vec<(String, i32, [u8; 3])> = vec![
        (format!("{:.0}", s.fps), 600, accent),
        ("fps".into(), 400, LABEL),
    ];
    if s.generation.0 > 1 {
        parts.push(("FG".into(), 400, LABEL));
        parts.push((format!("{:.0}", s.screen_fps), 600, LEAF));
    }
    if panels::shows(Part::SmallDetail) {
        parts.push((format!("{:.1}", s.frame_ms), 600, TEXT));
        parts.push(("ms".into(), 400, LABEL));
        if s.counted {
            parts.push(("1%".into(), 400, LABEL));
            parts.push((format!("{:.0}", s.low1_fps), 600, TEXT));
        }
    }
    let size = 15.0;
    let pad = 16.0;
    let gaps: Vec<f32> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == 0 {
                0.0
            } else if p.0 == "FG" || p.0 == "1%" || p.1 == 600
                && parts[i - 1].1 == 400
                && parts[i - 1].0 != "FG"
                && parts[i - 1].0 != "1%"
            {
                16.0
            } else {
                4.0
            }
        })
        .collect();
    // Drawn on a wide picture first, then cut to what it took: the same room at both ends.
    let h = ((16.0 + 18.0) * k).ceil() as u32;
    let mut c = Canvas::new((1400.0 * k).ceil() as u32, h);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    let mut x = pad;
    for (i, (t, weight, colour)) in parts.iter().enumerate() {
        x += gaps[i];
        x += c.text(
            x * k,
            (h as f32 / k - size * 1.33) / 2.0 * k,
            size * k,
            *weight,
            *colour,
            1.0,
            Align::Left,
            t,
        ) / k;
    }
    let w = (((x + pad) * k).ceil() as u32).min(c.w);
    let mut out = Canvas::new(w, h);
    out.k = k;
    for row in 0..h {
        let from = (row * c.w * 4) as usize;
        let to = (row * w * 4) as usize;
        out.px[to..to + (w * 4) as usize].copy_from_slice(&c.px[from..from + (w * 4) as usize]);
    }
    out
}
