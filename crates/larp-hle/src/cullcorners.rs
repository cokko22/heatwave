//! The far corners of the title's near-detail area worked out in double
//! precision (retail build 1.0.2.1 only; RVAs from the image's base).
//!
//! Each frame the build of the title's cull view (`0xa1c600`) asks a function
//! (`0x55ca220`) for the points under the viewport's four corners at depth 0
//! and at depth 1, twice (an area of five points and one of eight). The
//! function inverts camera x projection x viewport in f32 from reciprocal
//! estimates. With a near plane at 0.05 and a far one some 10,000 units out
//! the point at depth 1 has a `w` of about 1e-4, so its rounding swings the
//! far corners by hundreds of units from frame to frame, with the camera
//! still. What the title draws at its most detailed level is tested against
//! that area: things at its edge drop out for single frames.
//!
//! The eight calls go to [`corner`], which lets the title's function run and
//! then writes the far point again from the same matrices in f64. The near
//! point and everything else stay the title's. `LARP_CULL_CORNERS=0` leaves
//! the calls alone.
//!
//! The fault, the addresses and the approach are PengVIn's (`cull_area.rs`
//! at 0.3.1, GPL-3.0); written anew for this tree.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// BLAKE3 of the retail build 1.0.2.1's image, as `crate::weather` has it.
const RETAIL_BUILD: &str = crate::weather::RETAIL_BUILD;

/// The corner function and the first of its bytes.
const CORNER: usize = 0x55c_a220;
const CORNER_BYTES: [u8; 27] = [
    0x48, 0x81, 0xec, 0x88, 0x00, 0x00, 0x00, 0xc5, 0x78, 0x29, 0x6c, 0x24, 0x70, 0xc5, 0x78, 0x29, 0x64, 0x24, 0x60,
    0xc5, 0x78, 0x29, 0x5c, 0x24, 0x50, 0xc5, 0x78,
];
/// The cull view build's direct calls of it.
const CALLS: [usize; 8] =
    [0xa1_c6c9, 0xa1_c6e6, 0xa1_c703, 0xa1_c720, 0xa1_c8ab, 0xa1_c8cd, 0xa1_c8ef, 0xa1_c914];

/// Where a view slot keeps its matrices (f32, row vectors).
const CAMERA: usize = 0x40;
const PROJECTION: usize = 0x80;
const VIEWPORT: usize = 0x200;

/// (the view slot, x and y in the viewport, the point at depth 0, at depth 1).
type CornerFn = unsafe extern "win64" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);

static TITLE: AtomicUsize = AtomicUsize::new(0);
/// Calls so far, and the farthest a corner was moved (f32 bits), for one line in the log.
static SEEN: AtomicU32 = AtomicU32::new(0);
static FARTHEST: AtomicU32 = AtomicU32::new(0);
/// Calls before that line: eight a frame, about a minute.
const SAY_AT: u32 = 8 * 30 * 60;

type M4 = [[f64; 4]; 4];

fn wide(m: &[f32; 16]) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[r * 4 + c])))
}

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

/// The row vector `p` with `p x m = at`, by elimination with row pivoting.
fn solve(m: &M4, at: [f64; 4]) -> Option<[f64; 4]> {
    // The transposed system, its right side in the fifth column.
    let mut a: [[f64; 5]; 4] = std::array::from_fn(|r| std::array::from_fn(|c| if c < 4 { m[c][r] } else { at[r] }));
    for i in 0..4 {
        let best = (i..4).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))?;
        a.swap(i, best);
        let row = a[i];
        if row[i] == 0.0 || !row[i].is_finite() {
            return None;
        }
        for below in &mut a[i + 1..] {
            let k = below[i] / row[i];
            for c in i..5 {
                below[c] -= k * row[c];
            }
        }
    }
    let mut p = [0.0; 4];
    for i in (0..4).rev() {
        let known: f64 = (i + 1..4).map(|c| a[i][c] * p[c]).sum();
        p[i] = (a[i][4] - known) / a[i][i];
    }
    Some(p)
}

/// The world point seen at `(x, y)` of the viewport at depth 1.
fn far_point(camera: &[f32; 16], projection: &[f32; 16], viewport: &[f32; 16], x: f32, y: f32) -> Option<[f32; 4]> {
    let m = mul(&mul(&wide(camera), &wide(projection)), &wide(viewport));
    let p = solve(&m, [f64::from(x), f64::from(y), 1.0, 1.0])?;
    let point = [(p[0] / p[3]) as f32, (p[1] / p[3]) as f32, (p[2] / p[3]) as f32, 1.0];
    point.iter().all(|v| v.is_finite()).then_some(point)
}

unsafe extern "win64" fn corner(slot: *const u8, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
    // SAFETY: set to the title's function before the calls were aimed here.
    let title = unsafe { std::mem::transmute::<usize, CornerFn>(TITLE.load(Relaxed)) };
    // SAFETY: the caller's own arguments.
    unsafe { title(slot, x, y, near, far) };
    // SAFETY: the slot whose matrices the title's function has just read.
    let matrix = |at: usize| unsafe { slot.add(at).cast::<[f32; 16]>().read_unaligned() };
    let Some(point) = far_point(&matrix(CAMERA), &matrix(PROJECTION), &matrix(VIEWPORT), x, y) else {
        return;
    };
    // SAFETY: the point the title's function has just written.
    let was = unsafe { far.read_unaligned() };
    // SAFETY: as above.
    unsafe { far.write_unaligned(point) };
    let n = SEEN.load(Relaxed);
    if n < SAY_AT {
        let moved = (0..3).map(|i| (was[i] - point[i]).powi(2)).sum::<f32>().sqrt();
        // The bits of positive floats order as the floats do.
        if moved.is_finite() {
            FARTHEST.fetch_max(moved.to_bits(), Relaxed);
        }
        if SEEN.fetch_add(1, Relaxed) + 1 == SAY_AT {
            tracing::info!(
                farthest = f32::from_bits(FARTHEST.load(Relaxed)),
                calls = SAY_AT,
                "cull corners: how far the title's far corners were from where they belong"
            );
        }
    }
}

/// Aims the eight calls at [`corner`], all or none.
///
/// # Safety
/// `base` is the mapped title image of `size` bytes; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize, size: usize) {
    if std::env::var("LARP_CULL_CORNERS").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("cull corners: not for this game build (1.0.2.1 only), nothing placed");
        return;
    }
    // SAFETY: the caller's image, the range checked.
    let bytes = |at: usize, len: usize| {
        (at + len <= size).then(|| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) })
    };
    if bytes(CORNER, CORNER_BYTES.len()) != Some(&CORNER_BYTES[..])
        || CALLS.iter().any(|&at| bytes(at, 5) != Some(&call_bytes(at)[..]))
    {
        tracing::warn!("cull corners: the title's bytes are not the ones expected, nothing placed");
        return;
    }
    TITLE.store(base + CORNER, Relaxed);
    for (done, &at) in CALLS.iter().enumerate() {
        // SAFETY: a direct call just compared; `corner` takes its arguments; nothing runs yet.
        if let Err(error) = unsafe { larp_loader::call_site(base + at, &call_bytes(at), corner as *const () as usize) } {
            tracing::warn!(%error, done, "cull corners: a call could not be aimed; the rest stay the title's");
            return;
        }
    }
    tracing::info!("cull corners: the near-detail area's far corners in double precision");
}

/// `call CORNER` as it stands at `at`.
fn call_bytes(at: usize) -> [u8; 5] {
    let mut b = [0xe8; 5];
    b[1..].copy_from_slice(&((CORNER as i64 - (at as i64 + 5)) as i32).to_le_bytes());
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_are_the_builds() {
        // Read from the image: the first and the last.
        assert_eq!(call_bytes(CALLS[0]), [0xe8, 0x52, 0xdb, 0xba, 0x04]);
        assert_eq!(call_bytes(CALLS[7]), [0xe8, 0x07, 0xd9, 0xba, 0x04]);
    }

    #[test]
    fn a_far_corner_projects_back_onto_its_corner() {
        // The title's projection, far from the world's origin, the camera turned by 0.7 rad.
        let (s, c) = 0.7f32.sin_cos();
        let at = [-3805.5f32, -6096.5, 2592.6];
        let camera = [
            c, 0.0, s, 0.0, //
            s, 0.0, -c, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            -(at[0] * c + at[1] * s), -at[2], -(at[0] * s - at[1] * c), 1.0,
        ];
        let projection = [
            1.21875, 0.0, 0.0, 0.0, //
            0.0, 2.166_667, 0.0, 0.0, //
            0.0, 0.0, -1.000_005, -1.0, //
            0.0, 0.0, -0.050_000_25, 0.0,
        ];
        let viewport = [
            208.0, 0.0, 0.0, 0.0, //
            0.0, -120.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            208.0, 120.0, 0.0, 1.0,
        ];
        let far = f64::from(projection[14]) / (f64::from(projection[11]) - f64::from(projection[10]));
        for (x, y) in [(0.0, 0.0), (416.0, 0.0), (0.0, 240.0), (416.0, 240.0)] {
            let p = far_point(&camera, &projection, &viewport, x, y).unwrap();
            let v = [p[0], p[1], p[2], 1.0].map(f64::from);
            let m = mul(&mul(&wide(&camera), &wide(&projection)), &wide(&viewport));
            let h: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| v[k] * m[k][c]).sum());
            assert!((h[0] / h[3] - f64::from(x)).abs() < 1e-3, "{h:?}");
            assert!((h[1] / h[3] - f64::from(y)).abs() < 1e-3, "{h:?}");
            assert!((h[3] / -far - 1.0).abs() < 0.001, "{h:?} not at the far plane, {far}");
        }
    }

    #[test]
    fn a_view_without_an_inverse_gives_no_point() {
        assert_eq!(far_point(&[0.0; 16], &[0.0; 16], &[0.0; 16], 1.0, 1.0), None);
    }
}
