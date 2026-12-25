//! A cube sample by the direction the title sampled it by.
//!
//! The console's code turns a direction into a cube's face and the place on it itself (`v_cubeid`,
//! `v_cubesc` and `v_cubetc` over `|v_cubema|`, plus 1.5) and samples by those. The host samples by a
//! direction and its driver writes the same four instructions. Made here out of compares and selects,
//! and turned back into a direction by more of them, they were some 50 vector instructions a sample,
//! in 19 of the 75 programs a frame spends most in (2026-12-24). Where a sample's three coordinates
//! are the four's of one direction, untouched, the direction itself is what the host is given.

use super::bitcode::{Bin, Module, Part, V, pred};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Of {
    Face,
    S,
    T,
    Axis,
}

/// What each value made for one of the four instructions is, and of which direction.
#[derive(Default)]
pub(super) struct Cubes(HashMap<V, (Of, [V; 3])>);

/// `LARP_CUBE_DIRECT=0`: every sample's direction is made from its face and place, as before. Part of
/// the translation.
fn direct() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_CUBE_DIRECT").as_deref().map(str::trim) != Ok("0"));
    *ON
}

impl Cubes {
    pub(super) fn note(&mut self, name: &str, made: V, from: [V; 3]) {
        let of = match name {
            "v_cubeid_f32" => Of::Face,
            "v_cubesc_f32" => Of::S,
            "v_cubetc_f32" => Of::T,
            _ => Of::Axis,
        };
        self.0.insert(made, (of, from));
    }

    /// Whether `v` is the magnitude of a direction's longest axis: 0 only where all three are.
    pub(super) fn is_axis(&self, m: &Module, v: V) -> bool {
        matches!(m.part(v), Part::Abs(x) if self.known(m, x, Of::Axis).is_some())
    }

    fn known(&self, m: &Module, v: V, of: Of) -> Option<[V; 3]> {
        self.0.get(&m.unwrapped(v)).filter(|k| k.0 == of).map(|k| k.1)
    }

    /// The direction whose face and place `s`, `t` and `face` are. With `array` the face has 8 times
    /// the slice added; the slice then.
    pub(super) fn direction(&self, m: &Module, s: V, t: V, face: V, array: bool) -> Option<([V; 3], Option<V>)> {
        if self.0.is_empty() || !direct() {
            return None;
        }
        let from = self.place(m, s, Of::S)?;
        let same = |d: [V; 3]| d.iter().zip(&from).all(|(&a, &b)| m.alike(a, b, 4));
        if !same(self.place(m, t, Of::T)?) {
            return None;
        }
        if !array {
            return same(self.known(m, face, Of::Face)?).then_some((from, None));
        }
        const EIGHT: u32 = 0x4100_0000;
        let (a, b, f) = sum_of_product(m, face)?;
        let (slice, f) = [(a, b, f), (b, a, f)].into_iter().find(|x| m.f32_bits(x.1) == Some(EIGHT)).map(|x| (x.0, x.2))?;
        same(self.known(m, f, Of::Face)?).then_some((from, Some(slice)))
    }

    /// The direction `x` is the place along `of` of: the coordinate over the axis' magnitude, plus 1.5.
    fn place(&self, m: &Module, x: V, of: Of) -> Option<[V; 3]> {
        const ONE_AND_HALF: u32 = 0x3FC0_0000;
        let (a, b, half) = sum_of_product(m, x)?;
        if m.f32_bits(half) != Some(ONE_AND_HALF) {
            return None;
        }
        [(a, b), (b, a)].into_iter().find_map(|(along, over)| {
            let from = self.known(m, along, of)?;
            let Part::Over(one, axis) = m.part(over) else { return None };
            let Part::Abs(axis) = m.part(axis) else { return None };
            let axis = self.known(m, axis, Of::Axis)?;
            (m.f32_bits(one) == Some(1.0f32.to_bits()) && axis.iter().zip(&from).all(|(&a, &b)| m.alike(a, b, 4))).then_some(from)
        })
    }
}

/// `v` as `a * b + c`, by one multiply-add or by two operations; the constant last where one is.
fn sum_of_product(m: &Module, v: V) -> Option<(V, V, V)> {
    match m.part(v) {
        Part::MulAdd(a, b, c) => Some((a, b, c)),
        Part::Sum(x, y) => {
            let product = |p: V| match m.part(p) {
                Part::Product(a, b) => Some((a, b)),
                _ => None,
            };
            if let Some((a, b)) = product(x) {
                return Some((a, b, y));
            }
            product(y).map(|(a, b)| (a, b, x))
        }
        _ => None,
    }
}

/// What `v_cubeid`, `v_cubesc`, `v_cubetc` or `v_cubema` (`name`) gives of the direction `[x, y, z]`,
/// whose absolute values are the last three:
/// the major axis is z when |z| >= |x| and |z| >= |y|, else y when |y| >= |x|, else x.
/// (The same choices whichever is asked, so that what one shares with another is made once: the
/// sign is that of the major axis alone, and a coordinate is picked, then turned.)
pub(super) fn value(m: &mut Module, c: usize, name: &str, [x, y, z]: [V; 3], [ax, ay, az]: [V; 3]) -> V {
    let zx = m.cmp(c, pred::OGE, az, ax);
    let zy = m.cmp(c, pred::OGE, az, ay);
    let on_z = m.bin(c, Bin::And, zx, zy);
    let over_x = m.cmp(c, pred::OGE, ay, ax);
    let other = m.select(c, over_x, y, x);
    let major = m.select(c, on_z, z, other);
    if name == "v_cubema_f32" {
        let two = m.f32(2.0f32.to_bits());
        return m.bin(c, Bin::Mul, major, two);
    }
    let (zero, minus_zero, yes) = (m.f32(0), m.f32(0x8000_0000), m.bool(true));
    let below = m.cmp(c, pred::OLT, major, zero);
    let on_z_or_y = m.bin(c, Bin::Or, on_z, over_x);
    match name {
        "v_cubeid_f32" => {
            // +x, -x, +y, -y, +z, -z.
            let [two, four, one] = [2.0f32, 4.0, 1.0].map(|k| m.f32(k.to_bits()));
            let first = m.select(c, over_x, two, zero);
            let first = m.select(c, on_z, four, first);
            let second = m.select(c, below, one, zero);
            m.bin(c, Bin::Add, first, second)
        }
        "v_cubesc_f32" => {
            // x on the faces of z (turned on -z) and y, z on those of x (turned on +x).
            let along = m.select(c, on_z_or_y, x, z);
            let turned_z = m.bin(c, Bin::And, on_z, below);
            let (not_below, on_x) = (m.bin(c, Bin::Xor, below, yes), m.bin(c, Bin::Xor, on_z_or_y, yes));
            let turned_x = m.bin(c, Bin::And, on_x, not_below);
            let turned = m.bin(c, Bin::Or, turned_z, turned_x);
            let back = m.bin(c, Bin::Sub, minus_zero, along);
            m.select(c, turned, back, along)
        }
        _ => {
            // z on the faces of y (turned on -y), -y on the others.
            let not_z = m.bin(c, Bin::Xor, on_z, yes);
            let on_y = m.bin(c, Bin::And, not_z, over_x);
            let along = m.select(c, on_y, z, y);
            let not_y = m.bin(c, Bin::Xor, on_y, yes);
            let turned = m.bin(c, Bin::Or, not_y, below);
            let back = m.bin(c, Bin::Sub, minus_zero, along);
            m.select(c, turned, back, along)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AMD's rule as the instructions are written (RDNA2 ISA, "Cube instructions").
    fn rule(name: &str, x: f32, y: f32, z: f32) -> f32 {
        let on_z = z.abs() >= x.abs() && z.abs() >= y.abs();
        let on_y = !on_z && y.abs() >= x.abs();
        match (name, on_z, on_y) {
            ("v_cubeid_f32", true, _) => if z < 0.0 { 5.0 } else { 4.0 },
            ("v_cubeid_f32", _, true) => if y < 0.0 { 3.0 } else { 2.0 },
            ("v_cubeid_f32", ..) => if x < 0.0 { 1.0 } else { 0.0 },
            ("v_cubesc_f32", true, _) => if z < 0.0 { -x } else { x },
            ("v_cubesc_f32", _, true) => x,
            ("v_cubesc_f32", ..) => if x < 0.0 { z } else { -z },
            ("v_cubetc_f32", false, true) => if y < 0.0 { -z } else { z },
            ("v_cubetc_f32", ..) => -y,
            (_, true, _) => 2.0 * z,
            (_, _, true) => 2.0 * y,
            _ => 2.0 * x,
        }
    }

    #[test]
    fn the_four_values_are_the_rules_for_every_sign_tie_and_odd_number() {
        let values = [0.0f32, -0.0, 0.5, -0.5, 1.0, -1.0, 3.0, -3.0, 1e-30, -1e30, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        for name in ["v_cubeid_f32", "v_cubesc_f32", "v_cubetc_f32", "v_cubema_f32"] {
            for x in values {
                for y in values {
                    for z in values {
                        let mut m = Module::default();
                        let c = m.new_block();
                        let v = [x, y, z].map(|k| m.f32(k.to_bits()));
                        let sizes = [x, y, z].map(|k| m.f32(k.abs().to_bits()));
                        let made = value(&mut m, c, name, v, sizes);
                        let (got, want) = (f32::from_bits(m.worked_out(made)), rule(name, x, y, z));
                        assert!(got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(), "{name} of {x} {y} {z}: {got}, not {want}");
                    }
                }
            }
        }
    }
}
