// Ported from the author's own panel (crates/darner-gpu/src/host/blend.rs, their Darner branch).
//! What the performance panels are drawn with: Windows' own Segoe UI, smoothed, and thin bars, into a
//! premultiplied RGBA picture on the processor, blended over the swap chain's buffer by a small pixel
//! program (a picture copied over the frame could not be translucent).

use std::cell::RefCell;

/// A premultiplied RGBA picture (bytes R, G, B, A).
pub(crate) struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    /// The layout's scale (pixels a reference unit).
    pub k: f32,
    /// How dark the soft shade under the letters is, 0 to 1: for a panel with little or no background.
    pub halo: f32,
}

/// A text's face, by its weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Face {
    Light,
    Plain,
    Strong,
}

impl Face {
    fn of(weight: i32) -> Face {
        match weight {
            ..400 => Face::Light,
            400..600 => Face::Plain,
            _ => Face::Strong,
        }
    }

    /// The name Windows knows it by (it gives its nearest for one it has not got).
    fn name(self) -> &'static str {
        match self {
            Face::Light => "Segoe UI Light",
            Face::Plain => "Segoe UI",
            Face::Strong => "Segoe UI Semibold",
        }
    }
}

/// Horizontal placement of a text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Align {
    Left,
    /// Ends at the place given.
    Right,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![0; (w * h * 4) as usize],
            k: 1.0,
            halo: 0.0,
        }
    }

    /// `color` at `alpha` over what is there, at one pixel.
    fn put(&mut self, x: i32, y: i32, [r, g, b]: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha <= 0.0 {
            return;
        }
        let a = alpha.min(1.0);
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let keep = 1.0 - a;
        let p = &mut self.px[i..i + 4];
        p[0] = (f32::from(r) * a + f32::from(p[0]) * keep).round() as u8;
        p[1] = (f32::from(g) * a + f32::from(p[1]) * keep).round() as u8;
        p[2] = (f32::from(b) * a + f32::from(p[2]) * keep).round() as u8;
        p[3] = (255.0 * a + f32::from(p[3]) * keep).round() as u8;
    }

    /// A bar, its edges smoothed where they fall between pixels.
    pub fn bar(&mut self, x: f32, y: f32, w: f32, h: f32, color: [u8; 3], alpha: f32) {
        for yy in y.floor() as i32..(y + h).ceil() as i32 {
            let down = ((y + h).min(yy as f32 + 1.0) - y.max(yy as f32)).clamp(0.0, 1.0);
            for xx in x.floor() as i32..(x + w).ceil() as i32 {
                let across = ((x + w).min(xx as f32 + 1.0) - x.max(xx as f32)).clamp(0.0, 1.0);
                self.put(xx, yy, color, alpha * down * across);
            }
        }
    }

    /// A smooth line through `heights` (0 to 1 of the box's height, evenly over its width), `thick` pixels,
    /// over a faint wash down to the box's foot.
    pub fn line(&mut self, (x, y, w, h): (f32, f32, f32, f32), heights: &[f32], thick: f32, color: [u8; 3]) {
        if heights.len() < 2 || w < 2.0 {
            return;
        }
        let at = |px: f32| {
            let t = ((px - x) / w).clamp(0.0, 1.0) * (heights.len() - 1) as f32;
            let i = (t as usize).min(heights.len() - 2);
            let f = t - i as f32;
            // (Eased between the points: no corners.)
            let f = f * f * (3.0 - 2.0 * f);
            y + h * (1.0 - (heights[i] + (heights[i + 1] - heights[i]) * f).clamp(0.0, 1.0))
        };
        for xx in x.ceil() as i32..(x + w).floor() as i32 {
            let mid = xx as f32 + 0.5;
            let (here, slope) = (at(mid), at(mid + 0.5) - at(mid - 0.5));
            // The distance to the line across its slope, not straight up.
            let lean = 1.0 / slope.hypot(1.0);
            for yy in (y - thick).floor() as i32..(y + h + thick).ceil() as i32 {
                let off = yy as f32 + 0.5 - here;
                if off > 0.0 {
                    self.put(xx, yy, color, 0.10 * off.min(1.0) * f32::from(u8::from((yy as f32) < y + h)));
                }
                self.put(xx, yy, color, (thick / 2.0 + 0.5 - off.abs() * lean).clamp(0.0, 1.0));
            }
        }
    }

    /// `text` in Segoe UI of `size` pixels and `weight` (300 light, 400 normal, 600 semibold),
    /// its cell's top at `y`; returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        size: f32,
        weight: i32,
        color: [u8; 3],
        alpha: f32,
        align: Align,
        text: &str,
    ) -> f32 {
        let Some(found) = GDI.with(|g| {
            let mut g = g.borrow_mut();
            let g = g.get_or_insert_with(Gdi::new);
            g.face = Face::of(weight);
            g.cached(size, weight, text)
        }) else {
            return 0.0;
        };
        let (w, h, mask) = (found.0, found.1, &found.2);
        let x0 = match align {
            Align::Left => x,
            // (The picture of a text has four pixels of room past its end: `Gdi::draw`.)
            Align::Right => x - (w as f32 - 4.0),
        }
        .round() as i32;
        let y0 = y.round() as i32;
        // A soft shade first where there is little background, so that small text reads over a bright
        // picture.
        let off = (size / 14.0).round().clamp(1.0, 2.0) as i32;
        let shade = self.halo * alpha;
        for (dx, dy, c, a) in [
            (off, off, [0u8, 0, 0], 0.45 * shade),
            (off, 0, [0u8, 0, 0], 0.35 * shade),
            (0, off, [0u8, 0, 0], 0.35 * shade),
            (-off, 0, [0u8, 0, 0], 0.25 * shade),
            (0, -off, [0u8, 0, 0], 0.25 * shade),
            (0, 0, color, alpha),
        ] {
            if a <= 0.0 {
                continue;
            }
            for yy in 0..h {
                for xx in 0..w {
                    let m = mask[(yy * w + xx) as usize];
                    if m > 0 {
                        self.put(
                            x0 + xx as i32 + dx,
                            y0 + yy as i32 + dy,
                            c,
                            a * f32::from(m) / 255.0,
                        );
                    }
                }
            }
        }
        w as f32
    }
}

fn is_digit(unit: u16) -> bool {
    (u16::from(b'0')..=u16::from(b'9')).contains(&unit)
}

/// Whether a text is laid out digit by digit, every digit as wide (not every weight's are).
/// (Not with a surrogate pair, which must not be split.)
fn tabular(wide: &[u16]) -> bool {
    wide.iter().any(|&u| is_digit(u)) && !wide.iter().any(|u| (0xD800..0xE000).contains(u))
}

thread_local! {
    static GDI: RefCell<Option<Gdi>> = const { RefCell::new(None) };
}

/// A memory device context with a 32-bit picture to draw text into, and the fonts made so far.
struct Gdi {
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    bits: *mut u8,
    bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
    bw: u32,
    bh: u32,
    fonts: Vec<((Face, u32, i32), windows_sys::Win32::Graphics::Gdi::HFONT)>,
    /// The face of the texts now.
    face: Face,
    /// Texts drawn before (labels repeat every picture; numbers often do).
    cache: std::collections::HashMap<(Face, u32, i32, String), std::rc::Rc<(u32, u32, Vec<u8>)>>,
}

impl Drop for Gdi {
    /// The painting thread ends with its panel: what it made is given back.
    fn drop(&mut self) {
        use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject};
        // SAFETY: our DC, deleted first so that nothing of ours is selected into a live one,
        // then the bitmap and the fonts we made; none is used after.
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
            for &(_, font) in &self.fonts {
                DeleteObject(font);
            }
        }
    }
}

impl Gdi {
    fn new() -> Gdi {
        use windows_sys::Win32::Graphics::Gdi::*;
        let (bw, bh) = (4096u32, 512u32);
        // SAFETY: a memory DC and a DIB section of our own, selected into it for the run.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = bw as i32;
            bi.bmiHeader.biHeight = -(bh as i32);
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            Gdi {
                dc,
                bits: bits.cast(),
                bitmap: bmp,
                bw,
                bh,
                fonts: Vec::new(),
                face: Face::Plain,
                cache: std::collections::HashMap::new(),
            }
        }
    }

    fn font(&mut self, size: f32, weight: i32) {
        use windows_sys::Win32::Graphics::Gdi::*;
        let key = (self.face, size.round() as u32, weight);
        let font = match self.fonts.iter().find(|f| f.0 == key) {
            Some(f) => f.1,
            None => {
                let face: Vec<u16> = self.face.name().encode_utf16().chain([0]).collect();
                // SAFETY: a plain font creation; kept for the run.
                let f = unsafe {
                    CreateFontW(
                        -(key.1 as i32),
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        u32::from(DEFAULT_CHARSET),
                        u32::from(OUT_TT_PRECIS),
                        u32::from(CLIP_DEFAULT_PRECIS),
                        u32::from(ANTIALIASED_QUALITY),
                        u32::from(VARIABLE_PITCH | FF_SWISS),
                        face.as_ptr(),
                    )
                };
                self.fonts.push((key, f));
                f
            }
        };
        // SAFETY: our DC and a font of ours.
        unsafe { SelectObject(self.dc, font) };
    }

    /// How many times as large a text of `size` is drawn before it is brought down: GDI fits
    /// small letters to the pixels, which opened holes in words ("Tem p"); drawn large and
    /// averaged down they keep their shapes. Less for a text too tall for the picture.
    fn times(&self, size: f32) -> u32 {
        (self.bh / (size.round().max(1.0) as u32 * 2)).clamp(1, 4)
    }

    /// Where each character of `wide` goes in the font selected when every digit takes the same
    /// room (a narrower one in its middle), and the whole width: a live figure
    /// keeps its size and place as it changes.
    fn places(&self, wide: &[u16]) -> (Vec<i32>, u32) {
        use windows_sys::Win32::Graphics::Gdi::GetTextExtentPoint32W;
        let width = |unit: u16| {
            let mut sz = windows_sys::Win32::Foundation::SIZE::default();
            // SAFETY: our DC; one character.
            unsafe { GetTextExtentPoint32W(self.dc, &unit, 1, &mut sz) };
            sz.cx.max(0)
        };
        let cell = (u16::from(b'0')..=u16::from(b'9'))
            .map(width)
            .max()
            .unwrap_or(0);
        let mut x = 0;
        let places = wide
            .iter()
            .map(|&unit| {
                let own = width(unit);
                let room = if is_digit(unit) { cell } else { own };
                let at = x + (room - own) / 2;
                x += room;
                at
            })
            .collect();
        (places, x.max(0) as u32)
    }

    /// [`Gdi::draw`], kept: a text drawn before is not drawn again.
    fn cached(
        &mut self,
        size: f32,
        weight: i32,
        text: &str,
    ) -> Option<std::rc::Rc<(u32, u32, Vec<u8>)>> {
        let key = (
            self.face,
            (size * 4.0).round() as u32,
            weight,
            text.to_owned(),
        );
        if let Some(found) = self.cache.get(&key) {
            return Some(found.clone());
        }
        if self.cache.len() > 2000 {
            self.cache.clear();
        }
        let made = std::rc::Rc::new(self.draw(size, weight, text)?);
        self.cache.insert(key, made.clone());
        Some(made)
    }

    /// The text's coverage, one byte a pixel: (width, height, mask).
    fn draw(&mut self, size: f32, weight: i32, text: &str) -> Option<(u32, u32, Vec<u8>)> {
        use windows_sys::Win32::Graphics::Gdi::*;
        if self.dc.is_null() || self.bits.is_null() || text.is_empty() {
            return None;
        }
        let times = self.times(size);
        self.font(size.round() * times as f32, weight);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut sz = windows_sys::Win32::Foundation::SIZE::default();
        // SAFETY: our DC, its DIB's memory (bw x bh x 4 bytes), the string and its length.
        unsafe {
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut sz);
            let places =
                tabular(&wide).then(|| self.places(&wide));
            if let Some((_, total)) = &places {
                sz.cx = *total as i32;
            }
            // The picture's size once brought down (a little room right and under for what
            // reaches past the text's own), and the large one that gives it.
            let (w, h) = (
                ((sz.cx.max(1) as u32).div_ceil(times) + 4).min(self.bw / times),
                ((sz.cy.max(1) as u32).div_ceil(times) + 2).min(self.bh / times),
            );
            let (lw, lh) = (w * times, h * times);
            for row in 0..lh {
                std::ptr::write_bytes(
                    self.bits.add((row * self.bw * 4) as usize),
                    0,
                    (lw * 4) as usize,
                );
            }
            if let Some((places, _)) = &places {
                for (unit, &at) in wide.iter().zip(places) {
                    TextOutW(self.dc, at, 0, unit, 1);
                }
            } else {
                TextOutW(self.dc, 0, 0, wide.as_ptr(), wide.len() as i32);
            }
            GdiFlush();
            let mut sum = vec![0u32; (w * h) as usize];
            for row in 0..lh {
                for col in 0..lw {
                    let p = self.bits.add(((row * self.bw + col) * 4) as usize);
                    let cover = (*p).max(*p.add(1)).max(*p.add(2));
                    sum[((row / times) * w + col / times) as usize] += u32::from(cover);
                }
            }
            // (Thin strokes averaged down look faint: lifted a little.)
            let whole = (times * times * 255) as f32;
            let mask = sum
                .iter()
                .map(|&v| ((v as f32 / whole).powf(0.8) * 255.0).round() as u8)
                .collect();
            Some((w, h, mask))
        }
    }
}
