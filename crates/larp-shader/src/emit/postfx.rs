//! Screen effects left out of the title's programs: depth of field, the
//! composite's vignette, the screen gradient behind the dark screen edges,
//! and heat haze.
//!
//! Ported from VODKA (skuza-oss/vodka, crates/larp-shader/src/emit/postfx.rs,
//! GPL-3.0, main @ 18918459), which took it from Darner (TrustNo1, GPL-3.0),
//! which took it from VIda; the vignette after a VIctory-MTrv0-Ultra build and
//! the gradient after ZiZc3's VI-Patch "No Dark Edges". The matchers are
//! VODKA's, shape for shape and constant for constant. Here the switches are
//! read from the environment once (each effect kept unless its variable is
//! `0`/`off`). A kept translation is keyed by the words changed in its own
//! program ([`changes`], `by_hash::rules_for`): changing a switch makes only the
//! programs that have the effect anew.
//!
//! - `LARP_DEPTH_OF_FIELD=0`: the circle of confusion each depth of field
//!   program works out is made 0 (everything in focus).
//! - `LARP_VIGNETTE=0`: the composite's vignette block is skipped.
//! - `LARP_DARK_EDGES=0`: the composite's (and the local-exposure grid's)
//!   screen gradient multiplies become multiplies by 1.0.
//! - `LARP_HEAT_HAZE=0`: the built-in no-haze path is taken in the early
//!   composites and the in-scattering compute programs.
//!
//! The console code is patched before translation, and only where a program
//! has exactly the shape looked for; any other is left as it is. A program a
//! code rule by hash applies to ([`super::by_hash`]) is left as it is too.

use crate::gfx10::{self, Fields, Operand};
use crate::native::{HwStage, NativeProgram};
use std::sync::OnceLock;

/// Which effects a translation leaves out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Strips {
    pub vignette: bool,
    pub gradient: bool,
    pub dof: bool,
    pub heat_haze: bool,
}

impl Strips {
    pub fn any(self) -> bool {
        self != Strips::default()
    }
}

/// Whether the switch `name` asks for its effect to be left out.
fn left_out(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

/// The effects the environment asks to leave out, read once.
pub fn asked() -> Strips {
    static ASKED: OnceLock<Strips> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let off = |name: &str| left_out(std::env::var(name).ok().as_deref());
        Strips {
            vignette: off("LARP_VIGNETTE"),
            gradient: off("LARP_DARK_EDGES"),
            dof: off("LARP_DEPTH_OF_FIELD"),
            heat_haze: off("LARP_HEAT_HAZE"),
        }
    })
}

const GUARD: u32 = 0xbf85_0053;
const ALWAYS: u32 = 0xbf82_0053;


/// The vignette's guard (`PS_Composite*` and `PS_LateComposite` share an
/// inline `ApplyVignette` block behind one constant): `s_buffer_load_dwordx4 s[d:d+3], _, 544` ; `s_waitcnt` ;
/// `s_cmp_eq_u32 s[d+3], 0` ; `s_cbranch_scc1 +83`. The branch's byte offset.
fn vignette_branch(native: &NativeProgram) -> Option<(usize, u32)> {
    if native.stage != HwStage::Ps {
        return None;
    }
    let insns = gfx10::decode(&native.code).ok()?;
    insns.windows(4).find_map(|w| {
        let [load, wait, cmp, branch] = w else {
            return None;
        };
        if load.name() != Some("s_buffer_load_dwordx4")
            || wait.name() != Some("s_waitcnt")
            || cmp.name() != Some("s_cmp_eq_u32")
            || branch.name() != Some("s_cbranch_scc1")
            || branch.words.first().copied() != Some(GUARD)
        {
            return None;
        }
        let Fields::Smem {
            data: Some(Operand::Scalar { code: d, dwords: 4 }),
            offset: 544,
            ..
        } = load.fields(native.wave64)
        else {
            return None;
        };
        let Fields::Sop { src, .. } = cmp.fields(native.wave64) else {
            return None;
        };
        let weight = [
            Operand::Scalar {
                code: d.saturating_add(3),
                dwords: 1,
            },
            Operand::Const(128),
        ];
        (src.as_slice() == weight).then_some((branch.offset, ALWAYS))
    })
}

/// The PostFX composite's screen gradient (the dark screen edges, `LARP_DARK_EDGES=0`,
/// the timecycle's `postfx_grad_*`: at night its top is multiplied by 0.1
/// and its bottom by 0.3, with a part the card works out from the picture;
/// the "dark edges" VI-Patch takes away on the PS5). In
/// `PS_Composite*_97148495` a colour from top to bottom (constants from
/// 0x290, sixteen dwords; lerps on the pixel's height, `v_fmac_f32 g, x,
/// v5`) and one from left to right (from 0x2d0; lerps on its width, `...,
/// v4`) are made at the pixel's place, and before the first
/// `s_cbranch_scc1` after the second load the scene's colour is multiplied
/// by both, a channel at a time, in six one-word `v_mul_legacy_f32` (in a
/// row in some variants, among other instructions in others): `a = gv * c`
/// (`gv` last written by a lerp on v5, `c` not) and `a' = a * gh` (`a` last
/// written by one of those, `gh` by a lerp on v4). Returns the six
/// instructions' byte offsets and their replacements, the same multiplies
/// by 1.0 (`a = 1.0 * c`, `a' = 1.0 * a`), so the colour goes on unchanged.
/// Anything else (not three of each, a product taken twice) is left alone.
fn find_postfx_gradient_muls(native: &NativeProgram) -> Option<[(usize, u32); 6]> {
    if native.stage != HwStage::Ps {
        return None;
    }
    let insns = gfx10::decode(&native.code).ok()?;
    let load16 = |i: &gfx10::Instruction, at: i32| {
        i.name() == Some("s_buffer_load_dwordx16")
            && matches!(i.fields(native.wave64), Fields::Smem { data: Some(Operand::Scalar { dwords: 16, .. }), offset, .. } if offset == at)
    };
    let start = insns.iter().position(|i| load16(i, 0x290))?;
    let horizontal = start + insns[start..].iter().position(|i| load16(i, 0x2d0))?;
    let end = horizontal
        + insns[horizontal..]
            .iter()
            .position(|i| i.name() == Some("s_cbranch_scc1"))?;
    let last_writer = |k: usize, r: u32| (start..k).rev().find(|&j| writes_vgpr(&insns[j], r));
    let lerp_on = |k: usize, r: u32, uv: u32| {
        last_writer(k, r).is_some_and(|j| matches!(insns[j].words.as_slice(), &[w] if w >> 25 == 0x2b && (w >> 9) & 0xff == uv))
    };
    // (vdst, vsrc1, src0 as a VGPR) of a one-word VOP2 v_mul_legacy_f32.
    let mul = |i: &gfx10::Instruction| -> Option<(u32, u32, u32)> {
        let &[w] = i.words.as_slice() else {
            return None;
        };
        let src0 = w & 0x1ff;
        (i.name() == Some("v_mul_legacy_f32") && w >> 25 == 0x07 && src0 >= 256)
            .then(|| ((w >> 17) & 0xff, (w >> 9) & 0xff, src0 - 256))
    };
    let mut firsts: Vec<(usize, u32, u32)> = Vec::new();
    let mut seconds: Vec<(usize, u32, u32, usize)> = Vec::new();
    for k in horizontal..end {
        let Some((d, s1, s0)) = mul(&insns[k]) else {
            continue;
        };
        let pair = [(s0, s1), (s1, s0)];
        if let Some(&(_, c)) = pair
            .iter()
            .find(|&&(g, c)| lerp_on(k, g, 5) && !lerp_on(k, c, 5))
        {
            firsts.push((k, d, c));
        } else if let Some((a, j)) = pair.iter().find_map(|&(a, h)| {
            let j = last_writer(k, a)?;
            (lerp_on(k, h, 4) && firsts.iter().any(|f| f.0 == j)).then_some((a, j))
        }) {
            seconds.push((k, d, a, j));
        }
    }
    if firsts.len() != 3 || seconds.len() != 3 {
        return None;
    }
    let mut paired: Vec<usize> = seconds.iter().map(|s| s.3).collect();
    paired.sort_unstable();
    paired.dedup();
    if paired.len() != 3 {
        return None;
    }
    const ONE: u32 = 0xf2; // the inline constant 1.0
    let op = |vdst: u32, vsrc1: u32| 0x0e00_0000 | (vdst << 17) | (vsrc1 << 9) | ONE;
    let mut out = [(0, 0); 6];
    for (n, (k, d, src)) in firsts
        .iter()
        .copied()
        .chain(seconds.iter().map(|&(k, d, a, _)| (k, d, a)))
        .enumerate()
    {
        out[n] = (insns[k].offset, op(d, src));
    }
    Some(out)
}

/// The local-exposure grid's copy of the screen gradient: the PostFX
/// composite picks its local exposure out of a bilateral grid by the
/// brightness of its colour after the gradient, and
/// `BilateralGrid:CS_ComputeLuminanceBilateralGrid_fd055897` builds that grid
/// from the scene multiplied by the same gradient (worked out again from the
/// same constants and lerped on the pixel's place). With the gradient taken
/// out of the composite alone the brightness looked up is not the one the
/// grid was built from: blocks of the grid's size, lighter or darker, show
/// wherever bright and dark meet (the sky at trees, poles, clouds and the
/// sun; seen 2026-11-30). So it is taken out here too: three
/// `v_mul_legacy_f32 a = g * c` (`c` last written by an image sample, `g` by
/// a one-word `v_fmac_f32` lerp on one register) and three `a' = a * h` (`a`
/// one of those products, `h` a lerp on another register) in the program,
/// made multiplies by 1.0 as in [`find_postfx_gradient_muls`]. Anything else
/// is left alone.
fn find_grid_gradient_muls(native: &NativeProgram) -> Option<[(usize, u32); 6]> {
    if native.stage != HwStage::Cs {
        return None;
    }
    let insns = gfx10::decode(&native.code).ok()?;
    let last_writer = |k: usize, r: u32| (0..k).rev().find(|&j| writes_vgpr(&insns[j], r));
    // The register a one-word `v_fmac_f32` that last wrote `r` lerps on.
    let lerp_on = |k: usize, r: u32| {
        last_writer(k, r).and_then(|j| match insns[j].words.as_slice() {
            &[w] if w >> 25 == 0x2b => Some((w >> 9) & 0xff),
            _ => None,
        })
    };
    let sampled = |k: usize, r: u32| {
        last_writer(k, r).is_some_and(|j| insns[j].words.first().is_some_and(|w| w >> 26 == 0x3c))
    };
    let mul = |i: &gfx10::Instruction| -> Option<(u32, u32, u32)> {
        let &[w] = i.words.as_slice() else {
            return None;
        };
        let src0 = w & 0x1ff;
        (i.name() == Some("v_mul_legacy_f32") && w >> 25 == 0x07 && src0 >= 256)
            .then(|| ((w >> 17) & 0xff, (w >> 9) & 0xff, src0 - 256))
    };
    // (index, vdst, colour, lerp register) and (index, vdst, product, its first's index, lerp register).
    let mut firsts: Vec<(usize, u32, u32, u32)> = Vec::new();
    let mut seconds: Vec<(usize, u32, u32, usize, u32)> = Vec::new();
    for k in 0..insns.len() {
        let Some((d, s1, s0)) = mul(&insns[k]) else {
            continue;
        };
        let pair = [(s0, s1), (s1, s0)];
        if let Some((c, x)) = pair
            .iter()
            .find_map(|&(g, c)| Some((c, lerp_on(k, g).filter(|_| sampled(k, c))?)))
        {
            firsts.push((k, d, c, x));
        } else if let Some((a, j, y)) = pair.iter().find_map(|&(a, h)| {
            let j = last_writer(k, a)?;
            firsts.iter().any(|f| f.0 == j).then_some(())?;
            Some((a, j, lerp_on(k, h)?))
        }) {
            seconds.push((k, d, a, j, y));
        }
    }
    if firsts.len() != 3 || seconds.len() != 3 {
        return None;
    }
    let (x, y) = (firsts[0].3, seconds[0].4);
    if x == y || firsts.iter().any(|f| f.3 != x) || seconds.iter().any(|s| s.4 != y) {
        return None;
    }
    let mut paired: Vec<usize> = seconds.iter().map(|s| s.3).collect();
    paired.sort_unstable();
    paired.dedup();
    if paired.len() != 3 {
        return None;
    }
    const ONE: u32 = 0xf2; // the inline constant 1.0
    let op = |vdst: u32, vsrc1: u32| 0x0e00_0000 | (vdst << 17) | (vsrc1 << 9) | ONE;
    let mut out = [(0, 0); 6];
    for (n, (k, d, src)) in firsts
        .iter()
        .map(|&(k, d, c, _)| (k, d, c))
        .chain(seconds.iter().map(|&(k, d, a, _, _)| (k, d, a)))
        .enumerate()
    {
        out[n] = (insns[k].offset, op(d, src));
    }
    Some(out)
}

/// Whether `i` may write VGPR `r` (by encoding; memory loads counted as
/// writing four registers, so that a doubt never makes a match).
fn writes_vgpr(i: &gfx10::Instruction, r: u32) -> bool {
    let Some(&w) = i.words.first() else {
        return false;
    };
    let w1 = i.words.get(1).copied().unwrap_or(0);
    let span = |base: u32, n: u32| (base..base + n).contains(&r);
    if w >> 31 == 0 {
        // VOP2, VOP1 (0x3f; v_readfirstlane writes an SGPR), VOPC (0x3e: VCC).
        return match w >> 25 {
            0x3e => false,
            0x3f => (w >> 9) & 0xff != 2 && (w >> 17) & 0xff == r,
            _ => (w >> 17) & 0xff == r,
        };
    }
    match w >> 26 {
        0x35 => (w >> 16) & 0x3ff >= 0x100 && w & 0xff == r, // VOP3 (compares write SGPRs)
        0x33 => w & 0xff == r,                               // VOP3P
        0x32 => (w >> 18) & 0xff == r,                       // VINTRP
        0x3c => span((w1 >> 8) & 0xff, ((w >> 8) & 0xf).count_ones().max(1)), // MIMG
        0x38 => span((w1 >> 8) & 0xff, 4),                   // MUBUF / MTBUF
        0x36 | 0x37 => span(w1 >> 24, 4),                    // DS, FLAT / GLOBAL
        _ => false,
    }
}

/// The gradient multiplies [`apply`] makes into multiplies by 1.0
/// in `native`: the composite's or the grid's.
fn gradient_muls(native: &NativeProgram) -> Option<[(usize, u32); 6]> {
    find_postfx_gradient_muls(native).or_else(|| find_grid_gradient_muls(native))
}

/// Depth of field (`LARP_DEPTH_OF_FIELD=0`): the programs that need a pixel's
/// circle of confusion work it out inline and end with a clamp to 23 pixels,
/// `v_med3_f32 coc, x, low, 23.0`, `low` being -23.0 (`s_mov_b32 low, -23.0`
/// earlier) or, where one side only is wanted, 0. Each such clamp becomes
/// `v_mov_b32 coc, 0` and two `s_nop` (the same three dwords): everything is
/// in focus. The branches that skip the sum already give 0. Seen in
/// `PS_CopyColorAndCoC`, `PS_DownsampleColorAndCoC`, the tile
/// classifications, the `DOFAware` temporal resolves and some composites.
fn dof_clamps(native: &NativeProgram) -> Vec<(usize, u32)> {
    const MAX: u32 = 0x41b8_0000; // 23.0
    const MIN: u32 = 0xc1b8_0000; // -23.0
    const LITERAL: u32 = 0xff;
    const ZERO: u32 = 0x80; // the inline constant 0
    const NOP: u32 = 0xbf80_0000;
    if !matches!(native.stage, HwStage::Ps | HwStage::Cs) {
        return Vec::new();
    }
    let Ok(insns) = gfx10::decode(&native.code) else {
        return Vec::new();
    };
    let mut lows: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for i in &insns {
        match *i.words.as_slice() {
            // s_mov_b32 s<d>, -23.0
            [w, MIN] if w & 0xff80_ffff == 0xbe80_03ff => lows.push((w >> 16) & 0x7f),
            // v_med3_f32, no abs, clamp or output modifiers
            [w0, w1, MAX] if w0 >> 8 == 0x00d5_5700 && w1 >> 27 == 0 => {
                let (low, high) = ((w1 >> 9) & 0x1ff, (w1 >> 18) & 0x1ff);
                if high == LITERAL && (low == ZERO || lows.contains(&low)) {
                    let mov = 0x7e00_0200 | ((w0 & 0xff) << 17) | ZERO;
                    out.extend([(i.offset, mov), (i.offset + 4, NOP), (i.offset + 8, NOP)]);
                }
            }
            _ => {}
        }
    }
    out
}

/// Heat haze (`LARP_HEAT_HAZE=0`) in `PS_EarlyComposite_HeatHaze_*`: the
/// four early-composite variants (`Simple`, `Double`, and their `Downsample`
/// counterparts) test the heat-haze intensity constants at CB offset `0x118`,
/// preload the undistorted `(uv.x, uv.y)` into the export VGPRs, and guard
/// the entire 8-sample spherical-noise UV distortion block with
/// `s_cbranch_vccnz +rel16`. Turning that conditional branch into an
/// unconditional `s_branch +rel16` takes the shader's own built-in no-haze
/// fast path, exporting clean undistorted UVs while leaving the rest of the
/// early composite intact.
fn early_composite_heat_haze_branch(native: &NativeProgram) -> Option<(usize, u32)> {
    if native.stage != HwStage::Ps {
        return None;
    }
    let insns = gfx10::decode(&native.code).ok()?;
    insns.windows(11).find_map(|w| {
        let [load, wait, or, cmp, csel, mov_f, vcmp, mov_y, mov_x, andn2, branch] = w else {
            return None;
        };
        if load.name() != Some("s_buffer_load_dwordx2")
            || wait.name() != Some("s_waitcnt")
            || or.name() != Some("s_or_b32")
            || cmp.name() != Some("s_cmp_lg_u32")
            || csel.name() != Some("s_cselect_b32")
            || mov_f.name() != Some("v_mov_b32")
            || vcmp.name() != Some("v_cmp_eq_u32")
            || mov_y.name() != Some("v_mov_b32")
            || mov_x.name() != Some("v_mov_b32")
            || andn2.name() != Some("s_andn2_b64")
            || branch.name() != Some("s_cbranch_vccnz")
        {
            return None;
        }
        let Fields::Smem {
            data: Some(Operand::Scalar { dwords: 2, .. }),
            offset: 0x118,
            ..
        } = load.fields(native.wave64)
        else {
            return None;
        };
        let &[word] = branch.words.as_slice() else {
            return None;
        };
        let rel = word & 0xffff;
        if word >> 16 != 0xbf87 || rel == 0 || rel >= 0x8000 {
            return None;
        }
        Some((branch.offset, 0xbf82_0000 | rel))
    })
}

/// Heat haze (`LARP_HEAT_HAZE=0`) in `CS_ApplyDiffusionInScattering_HeatHaze`
/// and `CS_IndirectApplyDiffusionInScattering_HeatHaze`: both compute shaders
/// split lanes into a "no heat haze" `if` branch (`v_mov_b32 v<h>, 0;
/// s_waitcnt vmcnt(0)`) and a heat-haze `else` branch (`s_andn2_b64 exec,
/// s[save], exec; s_cbranch_execz +rel`) containing the 6-sample spherical
/// noise distortion guarded by the `1e-5` (`0x3727c5ac`) amplitude threshold,
/// followed by the atmospheric sky/in-scattering pass. Making every active
/// lane take the `if` branch (`s_and_saveexec_b64 s[d:d+1], vcc` ->
/// `s_mov_b64 s[d:d+1], exec`, or `v_cmpx_eq_u32 exec, 0, v<m>` -> `s_nop`)
/// zeros the haze factor, skips the entire heat-haze distortion & motion
/// perturbation block, preserves `vcc`, and leaves sky/atmosphere scattering
/// untouched.
fn scattering_heat_haze_guard(native: &NativeProgram) -> Option<(usize, u32)> {
    const THRESHOLD: u32 = 0x3727_c5ac; // 1e-5f heat-haze amplitude threshold
    const NOP: u32 = 0xbf80_0000;
    if native.stage != HwStage::Cs {
        return None;
    }
    let insns = gfx10::decode(&native.code).ok()?;
    let has_threshold = insns.iter().any(|i| {
        i.name() == Some("v_cmpx_lt_f32") && matches!(i.words.as_slice(), [_, THRESHOLD])
    });
    if !has_threshold {
        return None;
    }
    insns.windows(6).find_map(|w| {
        let [guard, skip_if, zero, wait, flip, skip_else] = w else {
            return None;
        };
        if skip_if.name() != Some("s_cbranch_execz")
            || skip_if.words.first().copied() != Some(0xbf88_0002)
            || zero.name() != Some("v_mov_b32")
            || !matches!(zero.words.as_slice(), &[z] if z & 0xfe01_ffff == 0x7e00_0280)
            || wait.name() != Some("s_waitcnt")
            || flip.name() != Some("s_andn2_b64")
            || skip_else.name() != Some("s_cbranch_execz")
        {
            return None;
        }
        let &[else_w] = skip_else.words.as_slice() else {
            return None;
        };
        let rel = else_w & 0xffff;
        if else_w >> 16 != 0xbf88 || rel < 0x100 || rel >= 0x8000 {
            return None;
        }
        let &[gw] = guard.words.as_slice() else {
            return None;
        };
        if guard.name() == Some("s_and_saveexec_b64") && gw & 0xff80_ffff == 0xbe80_246a {
            let sdst = (gw >> 16) & 0x7f;
            // s_mov_b64 s[sdst:sdst+1], exec (preserves vcc and keeps all active lanes in `if`)
            return Some((guard.offset, 0xbe80_047e | (sdst << 16)));
        }
        if guard.name() == Some("v_cmpx_eq_u32") && gw & 0xfffe_00ff == 0x7da4_0080 {
            // exec already equals the saved mask (from the prior s_mov_b64 s[save], exec)
            return Some((guard.offset, NOP));
        }
        None
    })
}

/// Heat haze patch for either early-composite pixel shaders or atmospheric
/// scattering compute shaders.
fn heat_haze_patch(native: &NativeProgram) -> Option<(usize, u32)> {
    early_composite_heat_haze_branch(native).or_else(|| scattering_heat_haze_guard(native))
}

/// Whether a code rule by hash applies to `native` on this host
/// ([`super::by_hash`]): such a program is left as it is, as the rule is
/// keyed by the code as stored, which a strip would change.
fn ruled(native: &NativeProgram) -> bool {
    super::by_hash::code_rules(&native.code).next().is_some()
}

/// Every word `strips` changes in `native`: byte offset and replacement.

/// Every word `strips` changes in `native`: byte offset and replacement.
/// All are found in the program as it was.
fn patches(native: &NativeProgram, strips: Strips) -> Vec<(usize, u32)> {
    let mut out = Vec::new();
    if !strips.any() {
        return out;
    }
    let strips = worth_a_look(native, strips);
    if !strips.any() || ruled(native) {
        return out;
    }
    if strips.vignette {
        out.extend(vignette_branch(native));
    }
    if strips.gradient {
        out.extend(gradient_muls(native).into_iter().flatten());
    }
    if strips.dof {
        out.extend(dof_clamps(native));
    }
    if strips.heat_haze {
        out.extend(heat_haze_patch(native));
    }
    out
}

/// What the environment asks ([`asked`]) changes in `native`: byte offset and new word.
pub(super) fn changes(native: &NativeProgram) -> Vec<(usize, u32)> {
    patches(native, asked())
}

/// Which of `strips` may find something in `code`, by words each of their shapes has: a look that
/// is much cheaper than decoding, for the many programs that have none.
fn worth_a_look(native: &NativeProgram, strips: Strips) -> Strips {
    let (mut guard, mut at_290, mut at_118, mut vccnz, mut max, mut threshold, mut muls) = (false, false, false, false, false, false, 0);
    for w in native.code.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) {
        guard |= w == GUARD;
        at_290 |= w & 0x1f_ffff == 0x290;
        at_118 |= w & 0x1f_ffff == 0x118;
        vccnz |= w >> 16 == 0xbf87;
        max |= w == 0x41b8_0000;
        threshold |= w == 0x3727_c5ac;
        muls += u32::from(w >> 25 == 0x07 && w & 0x1ff >= 256);
    }
    let (ps, cs) = (native.stage == HwStage::Ps, native.stage == HwStage::Cs);
    Strips {
        vignette: strips.vignette && ps && guard,
        gradient: strips.gradient && muls >= 6 && (cs || ps && at_290),
        dof: strips.dof && max,
        heat_haze: strips.heat_haze && (ps && at_118 && vccnz || cs && threshold),
    }
}

/// Patches `native` with what the environment asks ([`asked`]).
pub(super) fn apply(native: &mut NativeProgram) {
    let found = changes(native);
    for &(at, word) in &found {
        native.code[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::left_out;

    #[test]
    fn only_explicit_off_values_strip() {
        assert!(left_out(Some("0")));
        assert!(left_out(Some(" OFF ")));
        assert!(!left_out(Some("1")));
        assert!(!left_out(Some("")));
        assert!(!left_out(None));
    }

    /// Over every program of a run's list: where each strip finds its shape, and the programs named
    /// for depth of field in which it finds none.
    #[test]
    #[ignore = "offline: LARP_LISTED_SHADERS is a run's created-shaders.bin"]
    fn the_strips_find_their_programs() {
        use super::*;
        let Some(file) = std::env::var_os("LARP_LISTED_SHADERS") else { return };
        let bytes = std::fs::read(file).unwrap();
        let name = |c: &[u8]| {
            let at = c.windows(8).position(|w| w == b"_Wrapped").unwrap_or(0);
            let from = c[..at].iter().rposition(|b| !b.is_ascii_alphanumeric() && *b != b'_').map_or(0, |i| i + 1);
            String::from_utf8_lossy(&c[from..at]).into_owned()
        };
        let mut found: [std::collections::BTreeMap<String, usize>; 4] = Default::default();
        let (mut at, mut programs, mut fog_tiles) = (0, 0, 0);
        let (mut changed, mut took, mut counted) = (0, std::time::Duration::ZERO, 0usize);
        let (part, parts) = std::env::var("LARP_LISTED_PART")
            .ok()
            .and_then(|v| v.split_once('/').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
            .unwrap_or((0usize, 1usize));
        while let Some(i) = bytes[at..].windows(4).position(|w| w == b"DXBC") {
            let start = at + i;
            at = start + 4;
            let Some(size) = bytes.get(start + 24..start + 28).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize) else { break };
            let Some(container) = bytes.get(start..start + size) else { continue };
            let Ok(c) = crate::dxbc::Container::parse(container) else { continue };
            // (A part of the list, "2/8": the parts can run side by side.)
            let nth = counted;
            counted += 1;
            if nth % parts != part {
                at = start + size;
                continue;
            }
            let name = name(container);
            let of_blur = ["DOF", "CoC", "DepthOfField", "Bokeh"].iter().any(|n| name.contains(n));
            let Ok(native) = crate::emit::translated_program(&c) else {
                if of_blur { println!("not read: {name}") }
                continue;
            };
            at = start + size;
            programs += 1;
            fog_tiles += usize::from(crate::emit::by_hash::code_key(&native.code) == 0x344d_95a2_00f6_26b7 && ruled(&native));
            let has = [
                vignette_branch(&native).is_some() as usize,
                gradient_muls(&native).is_some() as usize,
                dof_clamps(&native).len() / 3,
                heat_haze_patch(&native).is_some() as usize,
            ];
            let all = Strips { vignette: true, gradient: true, dof: true, heat_haze: true };
            let seen = worth_a_look(&native, all);
            for (n, seen) in has.iter().zip([seen.vignette, seen.gradient, seen.dof, seen.heat_haze]) {
                assert!(*n == 0 || seen, "{name}: has an effect the quick look misses");
            }
            let started = std::time::Instant::now();
            changed += usize::from(!patches(&native, all).is_empty());
            took += started.elapsed();
            let kept = if ruled(&native) { " LEFT AS IT IS (rule by hash)" } else { "" };
            for (n, found) in has.into_iter().zip(&mut found) {
                if n > 0 {
                    found.insert(format!("{name}{kept}"), n);
                }
            }
            let limit = native.code.chunks_exact(4).filter(|w| *w == 0x41b8_0000u32.to_le_bytes()).count();
            if (of_blur || limit > 0) && has[2] < limit.max(1) {
                println!("blur not switched off: {name}: {limit} limits of 23, {} found{kept}", has[2]);
            }
        }
        println!("{changed} of {programs} programs change with all effects off, found in {took:?} on one thread");
        println!("{programs} programs; the fog's classifier with its bounds: {fog_tiles}");
        for (what, found) in ["vignette", "dark edges", "depth of field", "heat haze"].iter().zip(&found) {
            println!("== {what}: {} programs", found.len());
            for (name, n) in found {
                println!("   {n} {name}");
            }
        }
    }

    /// How many programs of a run's list branch on a negated condition on their way to an AMD host
    /// (`bitcode::opt` turns them round), and whether the sun tiles' classifier is one. A part of the
    /// list: every `LARP_LISTED_SHARE`th program (16).
    #[test]
    #[ignore = "offline: LARP_LISTED_SHADERS is a run's created-shaders.bin"]
    fn programs_with_negated_branches() {
        use crate::emit::bitcode::NEGATIONS_UNDONE;
        let Some(file) = std::env::var_os("LARP_LISTED_SHADERS") else { return };
        let share: usize = std::env::var("LARP_LISTED_SHARE").ok().and_then(|v| v.parse().ok()).unwrap_or(16);
        let bytes = std::fs::read(file).unwrap();
        crate::emit::set_host_amd(true);
        crate::emit::set_host_max_wave(64);
        let (mut list, mut at) = (Vec::new(), 0);
        while let Some(i) = bytes[at..].windows(4).position(|w| w == b"DXBC") {
            let start = at + i;
            let size = u32::from_le_bytes(bytes[start + 24..start + 28].try_into().unwrap()) as usize;
            let Some(container) = bytes.get(start..start + size) else { break };
            list.push(container);
            at = start + size;
        }
        const SUN_TILES: u64 = 0x9991_e29f_eaa2_6e3e;
        let of = |c: &[u8]| crate::dxbc::Container::parse(c).map_or(0, |c| crate::emit::by_hash::hash(&c));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let found = std::sync::Mutex::new((0usize, 0usize, 0u32, None));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(c) = list.get(i) else { return };
                        let sun = of(c) == SUN_TILES;
                        if i % share != 0 && !sun {
                            continue;
                        }
                        NEGATIONS_UNDONE.set(0);
                        if crate::emit::translate(c).is_err() {
                            continue;
                        }
                        let n = NEGATIONS_UNDONE.get();
                        let mut f = found.lock().unwrap();
                        (f.0, f.1, f.2) = (f.0 + 1, f.1 + usize::from(n > 0), f.2 + n);
                        if sun {
                            f.3 = Some(n);
                        }
                    }
                });
            }
        });
        let (programs, with, branches, sun) = found.into_inner().unwrap();
        println!("{with} of {programs} programs, {branches} branches; the sun tiles' classifier: {sun:?}");
    }
}
