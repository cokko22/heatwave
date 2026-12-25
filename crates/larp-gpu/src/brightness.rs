//! Where the picture's brightness jumps: the values the title goes by, watched.
//!
//! The title measures the picture on the card, reads the result on its CPU a frame or more later
//! (`crate::copyback`, a read Map of a small target) and sets the exposure of the frames after by it;
//! it hands the upscaler that exposure with each frame. A jump of the picture from dark to bright
//! with neither of them moving is the lighting's; with the exposure alone, the title's own
//! adaptation; with a value read that jumps back and forth, the read's. Said at each jump, the first
//! [`SAID_MOST`] of a run, and the least and the greatest of both with the frame lines.

use std::collections::HashMap;
use std::sync::Mutex;

const SAID_MOST: u32 = 300;
/// A jump: this many times what it was, or one part in it.
const JUMP: f32 = 1.35;

#[derive(Default)]
struct Watch {
    said: u32,
    /// The exposure of the last frame, and the least and greatest since the last line.
    exposure: Option<f32>,
    range: Option<[f32; 2]>,
    /// By the texture read: its last first texel.
    read: HashMap<usize, [f32; 4]>,
}

static WATCH: std::sync::LazyLock<Mutex<Watch>> = std::sync::LazyLock::new(Mutex::default);

fn jumps(from: f32, to: f32) -> bool {
    let (a, b) = (from.abs(), to.abs());
    if !(a.is_finite() && b.is_finite()) {
        return a.is_finite() != b.is_finite();
    }
    let (low, high) = (a.min(b), a.max(b));
    high > 1e-4 && low * JUMP < high
}

/// The exposure of the frame the title gives the upscaler.
pub(crate) fn frame(exposure: f32) {
    let mut w = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let w = &mut *w;
    if exposure.is_finite() {
        let r = w.range.get_or_insert([exposure; 2]);
        *r = [r[0].min(exposure), r[1].max(exposure)];
    }
    if let Some(was) = w.exposure.replace(exposure).filter(|&was| jumps(was, exposure))
        && w.said < SAID_MOST
    {
        w.said += 1;
        tracing::info!(frame = crate::frame::current(), was, now = exposure, "brightness: the exposure jumped from one frame to the next");
    }
}

/// The first texel of a small target the title reads on its CPU (`resource`, its buffer's bytes),
/// and how many frames ago the copy it reads was sent (`None`: no copy has run yet).
pub(crate) fn read(resource: usize, texel: [f32; 4], age: Option<u64>) {
    let mut w = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let w = &mut *w;
    let was = w.read.insert(resource, texel);
    if w.said < SAID_MOST
        && (age.is_none() || was.is_some_and(|was| was.iter().zip(&texel).any(|(&a, &b)| jumps(a, b))))
    {
        w.said += 1;
        tracing::info!(
            frame = crate::frame::current(),
            resource = format_args!("{resource:#x}"),
            ?was,
            now = ?texel,
            copy_age = ?age,
            "brightness: a value the title reads back from the card jumped"
        );
    }
}

/// With the frame lines: the exposure's least and greatest since the last.
pub(crate) fn line() {
    let range = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner).range.take();
    if let Some([least, most]) = range {
        tracing::info!("brightness: the frames' exposure from {least} to {most}");
    }
}

/// A half float.
pub(crate) fn half(bits: u16) -> f32 {
    let (sign, exp, frac) = (u32::from(bits >> 15) << 31, u32::from(bits >> 10 & 31), u32::from(bits & 1023));
    match exp {
        0 => f32::from_bits(sign) + frac as f32 * 2f32.powi(-24) * if sign == 0 { 1.0 } else { -1.0 },
        31 => f32::from_bits(sign | 0x7F80_0000 | frac << 13),
        _ => f32::from_bits(sign | (exp + 112) << 23 | frac << 13),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_is_a_third_up_or_down_and_not_noise_near_zero() {
        assert!(jumps(1.0, 1.4) && jumps(1.4, 1.0) && jumps(0.0, 1.0) && jumps(1.0, f32::NAN));
        assert!(!jumps(1.0, 1.2) && !jumps(0.0, 1e-5) && !jumps(-2.0, -2.0));
    }

    #[test]
    fn halves_are_read() {
        assert_eq!([half(0x3C00), half(0xC000), half(0x0001), half(0)], [1.0, -2.0, 2f32.powi(-24), 0.0]);
        assert!(half(0x7C00).is_infinite() && half(0x7E00).is_nan());
    }
}
