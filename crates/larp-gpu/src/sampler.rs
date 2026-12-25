//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    secondary_bias: f32,
    border: [f32; 4],
}

impl Fields {
    /// Logs each kind of sampler the title makes once (64 at most): D3D12 cannot say all a console's can,
    /// and what ours does more than it is time on the card and another picture.
    fn seen(&self) {
        static SEEN: std::sync::Mutex<Vec<[u32; 7]>> = std::sync::Mutex::new(Vec::new());
        let kind = [self.mag, self.min, self.mip, self.mode, self.anisotropy, self.bias.to_bits(), self.secondary_bias.to_bits()];
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() < 64 && !seen.contains(&kind) {
            seen.push(kind);
            tracing::info!(
                mag = self.mag, min = self.min, mip = self.mip, mode = self.mode, anisotropy = self.anisotropy,
                bias = self.bias, secondary_bias = self.secondary_bias, "samplers: a kind the title makes"
            );
        }
    }

    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        // (At a ratio of 1 the anisotropic kinds are the plain ones: point stays point, and the mip filter is
        // the sampler's. The title makes such, point with the nearest mip; as the host's anisotropic filter,
        // which is linear in all three, they blended eight texels where the console takes one.)
        let aniso = (self.mag >= 2 || self.min >= 2) && (self.anisotropy > 1 || !plain_at_one());
        self.seen();
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let filter = reduction << 7 | filter;
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER(filter as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: lod_bias(
                self.mip,
                compares,
                self.bias,
                self.secondary_bias,
                crate::perf_flags::secondary_bias(),
                extra_bias(),
            ),
            MaxAnisotropy: if aniso {
                ratio(filter, self.anisotropy.clamp(1, 16), aniso16())
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            // Without a mip filter the console samples mip 0 only.
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

/// `LARP_PLAIN_AT_ONE=0`: a sampler of an anisotropic kind at a ratio of 1 is the host's anisotropic one, as
/// before 2026-12-25, to hold the pictures against each other.
fn plain_at_one() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_PLAIN_AT_ONE").as_deref().map(str::trim) != Ok("0"));
    *ON
}

/// `LARP_ANISO_16=1`: the title's anisotropic samplers filter at 16x, not at its own 2 to 8 (most
/// 4), which leaves a road seen at a shallow angle soft a few metres ahead. Off without it: the
/// console's picture. Asked once: the static samplers are part of the pipelines.
pub(crate) fn aniso16() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = std::env::var("LARP_ANISO_16").as_deref().map(str::trim) == Ok("1");
        tracing::info!(on, "samplers: 16x anisotropic filtering (LARP_ANISO_16)");
        on
    });
    *ON
}

/// The anisotropy of a sampler with this `D3D12_FILTER`, `own` the title's: 16 for each that takes
/// more than one tap already. Point, linear, comparison, minimum and maximum ones stay as they are.
/// (The choice of samplers is larp-more-better's, by VODKA 951d0324.)
pub(crate) fn ratio(filter: u32, own: u32, aniso16: bool) -> u32 {
    if aniso16 && own > 1 && filter == D3D12_FILTER_ANISOTROPIC.0 as u32 { 16 } else { own }
}

fn lod_bias(
    mip: u32,
    compares: bool,
    bias: f32,
    secondary: f32,
    use_secondary: bool,
    extra: f32,
) -> f32 {
    if mip == 0 || compares {
        return bias;
    }
    // The console's sampler adds the second to the level whatever upscales the picture (its field is
    // signed 1.4: -2 to 1.9375); the title gives one with its own upscaler too.
    let secondary = if use_secondary && secondary.is_finite() { secondary.clamp(-2.0, 1.9375) } else { 0.0 };
    // Only where the title itself sharpens for its upscaler: the bias moves
    // explicit levels too, and depth pyramids, roughness levels and other
    // looked-up levels are to stay the ones the shader names.
    let extra = if secondary == 0.0 { 0.0 } else { extra };
    (bias + secondary + extra).clamp(-16.0, 15.99)
}

/// A level-of-detail bias added to the title's own for its upscaler
/// (`LARP_MIP_BIAS`, e.g. 0.5; none unset). The title's, the secondary bias,
/// is log2(render/output) - 1: a whole level finer than the output's size
/// asks for, which rough surfaces under a low light show as speckle that
/// breaks up in motion. Samplers without it, and comparison samplers
/// (shadows), are left as they are.
fn extra_bias() -> f32 {
    static BIAS: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| {
        let bias = std::env::var("LARP_MIP_BIAS")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        let bias = if bias.is_finite() {
            bias.clamp(-3.0, 3.0)
        } else {
            0.0
        };
        if bias != 0.0 {
            tracing::info!(bias, "samplers: level-of-detail bias added (LARP_MIP_BIAS)");
        }
        bias
    });
    *BIAS
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: f(11),
        secondary_bias: f(12),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[cfg(test)]
mod tests {
    use super::lod_bias;

    /// An anisotropic kind at a ratio of 1 is the plain filter it names; above it, the host's anisotropic one.
    #[test]
    fn a_ratio_of_one_is_no_anisotropic_filter() {
        let of = |mag, min, mip, anisotropy| {
            let f = super::Fields {
                mag, min, mip, mode: 0, address: [1; 3], anisotropy, compare: 0, min_lod: 0.0, max_lod: 12.0,
                bias: 0.0, secondary_bias: 0.0, border: [0.0; 4],
            };
            let d = f.host();
            (d.Filter.0, d.MaxAnisotropy)
        };
        assert_eq!(of(2, 2, 1, 1), (0, 1), "point, the nearest mip");
        assert_eq!(of(3, 3, 2, 1), (0x15, 1), "linear in all");
        assert_eq!(of(3, 3, 2, 4), (0x55, 4));
        assert_eq!(of(1, 1, 1, 1), (0x14, 1));
    }

    #[test]
    fn the_secondary_bias_reaches_samplers_between_mip_levels() {
        assert_eq!(lod_bias(2, false, 0.25, -1.5, true, 0.0), -1.25);
        assert_eq!(lod_bias(2, false, 0.25, -1.5, false, 0.0), 0.25);
        assert_eq!(lod_bias(2, false, 0.0, -3.0, true, 0.0), -2.0, "the field's least");
        assert_eq!(lod_bias(2, false, 0.25, f32::NAN, true, 0.0), 0.25);
        assert_eq!(lod_bias(0, false, 0.25, -1.5, true, -0.75), 0.25);
        assert_eq!(lod_bias(2, true, 0.25, -1.5, true, -0.75), 0.25);
    }

    #[test]
    fn only_samplers_that_filter_anisotropically_are_raised() {
        use super::ratio;
        assert_eq!(ratio(0x55, 4, true), 16);
        assert_eq!(ratio(0x55, 4, false), 4);
        // One tap, linear, comparing: as they are.
        assert_eq!(ratio(0x55, 1, true), 1);
        assert_eq!(ratio(0x15, 1, true), 1);
        assert_eq!(ratio(0xd5, 4, true), 4);
    }

    #[test]
    fn the_added_bias_only_reaches_samplers_the_title_sharpens() {
        assert_eq!(lod_bias(2, false, 0.0, -1.5, true, 0.5), -1.0);
        assert_eq!(lod_bias(2, false, 0.0, 0.0, true, 0.5), 0.0);
        assert_eq!(lod_bias(2, false, 0.0, -1.5, false, 0.5), 0.0);
    }
}
