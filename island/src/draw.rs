//! Pictures, drawn on the processor: 32 bits a pixel, colours already multiplied with their alpha, as Windows wants them.
//! The colours given to these functions are 0xAARRGGBB and not multiplied yet. The text comes from DirectWrite, which takes 0.25 MB.
//! Direct2D could draw all of this too, but it takes 4 MB, and the whole island may have 5.
use std::{cell::RefCell, f32::consts::TAU};
use windows::{
    core::{implement, w, ComObject, IUnknownImpl, Interface, Ref, Result, BOOL, PCWSTR},
    Win32::Graphics::DirectWrite::*,
};

pub const WHITE: u32 = 0xffff_ffff;
pub const GREY: u32 = 0xffa1_a1a6;
pub const GREEN: u32 = 0xff30_d158;
pub const ORANGE: u32 = 0xffff_9f0a;
pub const RED: u32 = 0xffff_453a;
/// The red of the line while nobody can see whether the person is still muted.
pub const DIM: u32 = 0xff8c_3029;
pub const BLUE: u32 = 0xff40_9cff;
pub const PURPLE: u32 = 0xffbf_5af2;

/// `part` (0 to 1) of a colour over a pixel.
pub fn over(under: u32, colour: u32, part: f32) -> u32 {
    let a = ((colour >> 24) as f32 * part.clamp(0.0, 1.0) + 0.5) as u32;
    let mix = |s: u32, new: u32| ((new * a + (under >> s & 255) * (255 - a) + 127) / 255) << s;
    mix(24, 255) | mix(16, colour >> 16 & 255) | mix(8, colour >> 8 & 255) | mix(0, colour & 255)
}

/// `part` (0 to 256) of a finished pixel. Two colours are multiplied at once, because this runs for every pixel of a movement.
fn some(c: u32, part: u32) -> u32 {
    (((c & 0x00ff_00ff) * part) >> 8 & 0x00ff_00ff) | ((c >> 8 & 0x00ff_00ff) * part & 0xff00_ff00)
}

/// `part` (0 to 256) of a finished pixel over another one.
pub fn lay(under: u32, top: u32, part: u32) -> u32 {
    let top = some(top, part);
    let a = top >> 24;
    top + some(under, 256 - a - (a >> 7))
}

fn far(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// How far a point is outside (above 0) or inside a box with round corners. The box is left, top, width and height.
pub fn distance(x: f32, y: f32, [left, top, w, h]: [f32; 4], round: f32) -> f32 {
    let (dx, dy) = ((x - left - w / 2.0).abs() - (w / 2.0 - round), (y - top - h / 2.0).abs() - (h / 2.0 - round));
    far(dx.max(0.0), dy.max(0.0)) + dx.max(dy).min(0.0) - round
}

#[derive(Clone, Default, PartialEq)]
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Picture {
    pub fn new(w: i32, h: i32) -> Picture {
        Picture { w, h, px: vec![0; (w * h) as usize] }
    }

    /// Colours what is inside, with soft edges. `distance` says how far a point is outside of the shape, and `area` has all of it.
    pub fn fill(&mut self, [left, top, w, h]: [f32; 4], colour: u32, distance: impl Fn(f32, f32) -> f32) {
        for y in (top.floor() as i32).max(0)..((top + h).ceil() as i32).min(self.h) {
            for x in (left.floor() as i32).max(0)..((left + w).ceil() as i32).min(self.w) {
                let part = 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5);
                if part > 0.0 {
                    let to = &mut self.px[(y * self.w + x) as usize];
                    *to = over(*to, colour, part);
                }
            }
        }
    }

    /// A box with round corners: left, top, width and height.
    pub fn round_box(&mut self, area: [f32; 4], round: f32, colour: u32) {
        self.fill(area, colour, |x, y| distance(x, y, area, round));
    }

    /// A part (0 to 1) of a ring in this square, from the top and clockwise, with round ends.
    pub fn ring(&mut self, area: [f32; 4], wide: f32, part: f32, colour: u32) {
        let (radius, end) = ((area[2] - wide) / 2.0, part.clamp(0.0, 1.0) * TAU);
        let (cx, cy, tip) = (area[0] + area[2] / 2.0, area[1] + area[3] / 2.0, [end.sin() * radius, -end.cos() * radius]);
        self.fill(area, colour, |x, y| {
            let (x, y) = (x - cx, y - cy);
            if x.atan2(-y).rem_euclid(TAU) <= end {
                (far(x, y) - radius).abs() - wide / 2.0
            } else {
                far(x, y + radius).min(far(x - tip[0], y - tip[1])) - wide / 2.0
            }
        });
    }

    /// A cross with round ends. The one in the icon font is too thin for a button.
    pub fn cross(&mut self, [left, top, w, h]: [f32; 4], wide: f32, colour: u32) {
        let (cx, cy, end) = (left + w / 2.0, top + h / 2.0, (w - wide) / 2.0);
        self.fill([left, top, w, h], colour, |x, y| {
            let (x, y) = ((x - cx).abs(), (y - cy).abs()); // all four arms are alike
            let on = ((x + y) / 2.0).min(end);
            far(x - on, y - on) - wide / 2.0
        });
    }

    /// `part` (0 to 1) of a picture over this one.
    pub fn lay(&mut self, from: &Picture, x: i32, y: i32, part: f32) {
        let part = (part.clamp(0.0, 1.0) * 256.0) as u32;
        for row in (-y).max(0)..from.h.min(self.h - y) {
            for col in (-x).max(0)..from.w.min(self.w - x) {
                let c = from.px[(row * from.w + col) as usize];
                if c != 0 {
                    let to = &mut self.px[((y + row) * self.w + x + col) as usize];
                    *to = lay(*to, c, part);
                }
            }
        }
    }

    /// The same with another size, for a picture that is on its way to another place.
    pub fn lay_in(&mut self, from: &Picture, [left, top, w, h]: [f32; 4], part: f32) {
        let part = (part.clamp(0.0, 1.0) * 256.0) as u32;
        for y in (top.floor() as i32).max(0)..((top + h).ceil() as i32).min(self.h) {
            for x in (left.floor() as i32).max(0)..((left + w).ceil() as i32).min(self.w) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let edge = (px - left + 0.5).min(left + w - px + 0.5).min(py - top + 0.5).min(top + h - py + 0.5).clamp(0.0, 1.0);
                let c = from.between((px - left) / w * from.w as f32 - 0.5, (py - top) / h * from.h as f32 - 0.5);
                let to = &mut self.px[(y * self.w + x) as usize];
                *to = lay(*to, c, (part as f32 * edge) as u32);
            }
        }
    }

    /// The colour between four pixels.
    fn between(&self, x: f32, y: f32) -> u32 {
        let (x, y) = (x.clamp(0.0, self.w as f32 - 1.0), y.clamp(0.0, self.h as f32 - 1.0));
        let (left, top) = (x as i32, y as i32);
        let (fx, fy) = (((x - left as f32) * 256.0) as u32, ((y - top as f32) * 256.0) as u32);
        let at = |x: i32, y: i32| self.px[(y.min(self.h - 1) * self.w + x.min(self.w - 1)) as usize];
        let row = |y: i32| some(at(left, y), 256 - fx) + some(at(left + 1, y), fx);
        some(row(top), 256 - fy) + some(row(top + 1), fy)
    }

    /// In a smaller size, from the mean of all its pixels, so it stays smooth.
    pub fn sized(&self, w: i32, h: i32) -> Picture {
        let step = [self.w as f32 / w as f32, self.h as f32 / h as f32];
        let mut p = Picture::new(w, h);
        for (i, to) in p.px.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % w) as f32 * step[0], (i as i32 / w) as f32 * step[1]);
            let (mut sum, mut all) = ([0.0f32; 4], 0.0);
            for sy in y as i32..((y + step[1]).ceil() as i32).min(self.h) {
                for sx in x as i32..((x + step[0]).ceil() as i32).min(self.w) {
                    let part = ((sx as f32 + 1.0).min(x + step[0]) - (sx as f32).max(x)) * ((sy as f32 + 1.0).min(y + step[1]) - (sy as f32).max(y));
                    let c = self.px[(sy * self.w + sx) as usize];
                    (0..4).for_each(|n| sum[n] += (c >> (n * 8) & 255) as f32 * part);
                    all += part;
                }
            }
            *to = (0..4).fold(0, |c, n| c | ((sum[n] / all + 0.5) as u32) << (n * 8));
        }
        p
    }

    /// With more room at its right side.
    pub fn wider(&self, w: i32) -> Picture {
        let mut p = Picture::new(w, self.h);
        p.lay(self, 0, 0, 1.0);
        p
    }

    /// Cuts its corners round.
    pub fn rounded(mut self, round: f32) -> Picture {
        let area = [0.0, 0.0, self.w as f32, self.h as f32];
        for (i, c) in self.px.iter_mut().enumerate() {
            let part = 0.5 - distance((i as i32 % self.w) as f32 + 0.5, (i as i32 / self.w) as f32 + 0.5, area, round);
            *c = some(*c, (part.clamp(0.0, 1.0) * 256.0) as u32);
        }
        self
    }
}

/// Text as the strength of each pixel, so it can have any colour.
#[derive(Default)]
pub struct Words {
    pub w: i32,
    h: i32,
    /// The row of the line on which the letters stand.
    base: i32,
    /// So far above that line is the middle of a capital letter or a number.
    middle: i32,
    strength: Vec<u8>,
}

impl Words {
    /// `y` is the middle of the capital letters: what stands beside it is centred on the same row.
    pub fn draw(&self, to: &mut Picture, x: i32, y: i32, colour: u32) {
        let top = y + self.middle - self.base;
        for (i, s) in self.strength.iter().enumerate().filter(|(_, s)| **s > 0) {
            let (px, py) = (x + i as i32 % self.w, top + i as i32 / self.w);
            if px >= 0 && py >= 0 && px < to.w && py < to.h {
                let c = &mut to.px[(py * to.w + px) as usize];
                *c = over(*c, colour, *s as f32 / 255.0);
            }
        }
    }
}

/// Windows 10 does not have the new fonts, and without them every sign would be an empty box.
fn or(factory: &IDWriteFactory2, new: PCWSTR, old: PCWSTR) -> PCWSTR {
    let (mut all, mut n, mut yes) = (None, 0, BOOL(0));
    unsafe {
        let _ = factory.GetSystemFontCollection(&mut all, false);
        let _ = all.as_ref().map(|a| a.FindFamilyName(new, &mut n, &mut yes));
    }
    if yes.as_bool() { new } else { old }
}

/// Writes text and signs.
pub struct Pen {
    factory: IDWriteFactory2,
    /// For small text, for large text, and for signs.
    fonts: [PCWSTR; 3],
    /// All numbers are equally wide, or a running clock would tremble.
    figures: IDWriteTypography,
}

impl Pen {
    pub fn new() -> Result<Pen> {
        unsafe {
            let factory = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)?.cast::<IDWriteFactory2>()?;
            let figures = factory.CreateTypography()?;
            figures.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let text = |new| or(&factory, new, w!("Segoe UI"));
            let signs = or(&factory, w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"));
            let fonts = [text(w!("Segoe UI Variable Text")), text(w!("Segoe UI Variable Display")), signs];
            Ok(Pen { factory, fonts, figures })
        }
    }

    /// One line in this size and strength (400 is normal, 600 half bold). Longer than `most` it ends with three dots.
    pub fn words(&self, text: &str, size: f32, weight: i32, most: i32) -> Words {
        self.write(self.fonts[(size >= 20.0) as usize], text, size, weight, most).unwrap_or_default()
    }

    /// One sign of the icon font. It is as wide and as high as its size, and its middle is the middle of that box.
    pub fn sign(&self, sign: &str, size: f32) -> Words {
        let words = self.write(self.fonts[2], sign, size, 400, size as i32 * 2).unwrap_or_default();
        Words { middle: words.base - words.h / 2, ..words }
    }

    /// The same with its closed lines filled, as the signs on a phone are.
    pub fn solid(&self, sign: &str, size: f32) -> Words {
        const FINE: i32 = 8; // drawn so many times bigger, so that no thin line has a hole
        let big = self.sign(sign, size * FINE as f32);
        let (mut outside, mut next) = (vec![false; big.strength.len()], vec![[0, 0]]);
        while let Some([x, y]) = next.pop() {
            let i = (y * big.w + x) as usize;
            if x >= 0 && y >= 0 && x < big.w && y < big.h && !outside[i] && big.strength[i] < 128 {
                outside[i] = true;
                next.extend([[x - 1, y], [x + 1, y], [x, y - 1], [x, y + 1]]);
            }
        }
        let (w, h) = ((big.w + FINE - 1) / FINE, (big.h + FINE - 1) / FINE);
        let mut sum = vec![0u32; (w * h) as usize];
        for (i, strength) in big.strength.iter().enumerate() {
            let (x, y) = (i as i32 % big.w / FINE, i as i32 / big.w / FINE);
            sum[(y * w + x) as usize] += if outside[i] { *strength as u32 } else { 255 };
        }
        Words { w, h, base: h, middle: h - h / 2, strength: sum.into_iter().map(|s| (s / (FINE * FINE) as u32) as u8).collect() }
    }

    fn write(&self, font: PCWSTR, text: &str, size: f32, weight: i32, most: i32) -> Result<Words> {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
            let format = self.factory.CreateTextFormat(font, None, DWRITE_FONT_WEIGHT(weight), style, stretch, size, w!(""))?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trimming, &self.factory.CreateEllipsisTrimmingSign(&format)?)?;
            let layout = self.factory.CreateTextLayout(&text, &format, most.max(1) as f32, 4.0 * size)?;
            layout.SetTypography(&self.figures, DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 })?;
            let (mut all, mut line, mut lines) = (DWRITE_TEXT_METRICS::default(), [DWRITE_LINE_METRICS::default()], 0);
            layout.GetMetrics(&mut all)?;
            layout.GetLineMetrics(Some(&mut line), &mut lines)?;
            // A pixel more on each side: some letters lean out of their box.
            let (w, h, base) = (all.width.ceil() as i32 + 2, line[0].height.ceil() as i32 + 4, line[0].baseline.ceil() as i32 + 2);
            let strength = RefCell::new(vec![0; (w * h) as usize]);
            let ink = ComObject::new(Ink { factory: self.factory.clone(), w, strength });
            layout.Draw(None, &ink.to_interface::<IDWriteTextRenderer>(), 1.0, base as f32 - line[0].baseline)?;
            Ok(Words { w, h, base, middle: (size * 0.35).round() as i32, strength: ink.strength.take() })
        }
    }
}

/// Hears from DirectWrite which letters stand where, and keeps how strong each pixel gets.
#[implement(IDWriteTextRenderer)]
struct Ink {
    factory: IDWriteFactory2,
    w: i32,
    strength: RefCell<Vec<u8>>,
}

impl IDWritePixelSnapping_Impl for Ink_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const core::ffi::c_void) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(&self, _: *const core::ffi::c_void, to: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *to = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const core::ffi::c_void) -> Result<f32> {
        Ok(1.0)
    }
}

type Effect<'a> = Ref<'a, windows::core::IUnknown>;

impl IDWriteTextRenderer_Impl for Ink_Impl {
    fn DrawGlyphRun(&self, _: *const core::ffi::c_void, x: f32, y: f32, measure: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Effect) -> Result<()> {
        unsafe {
            let (mode, fit) = (DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_GRID_FIT_MODE_DEFAULT);
            let analysis = self.factory.CreateGlyphRunAnalysis(run, None, mode, measure, fit, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, x, y)?;
            let r = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w <= 0 || h <= 0 {
                return Ok(()); // only spaces
            }
            let mut alpha = vec![0; (w * h) as usize];
            analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &r, &mut alpha)?;
            let mut all = self.strength.borrow_mut();
            for (i, a) in alpha.into_iter().enumerate().filter(|(_, a)| *a > 0) {
                let (x, y) = (r.left + i as i32 % w, r.top + i as i32 / w);
                if x >= 0 && x < self.w && y >= 0 {
                    if let Some(to) = all.get_mut((y * self.w + x) as usize) {
                        *to = a.max(*to);
                    }
                }
            }
        }
        Ok(())
    }

    fn DrawUnderline(&self, _: *const core::ffi::c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Effect) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(&self, _: *const core::ffi::c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Effect) -> Result<()> {
        Ok(())
    }

    /// The three dots at the end of a text that is too long.
    fn DrawInlineObject(&self, _: *const core::ffi::c_void, x: f32, y: f32, dots: Ref<IDWriteInlineObject>, sideways: BOOL, left: BOOL, _: Effect) -> Result<()> {
        unsafe { dots.ok()?.Draw(None, &self.to_interface::<IDWriteTextRenderer>(), x, y, sideways.into(), left.into(), None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_without_the_new_fonts_gets_its_own_signs() {
        let (pen, name) = (Pen::new().unwrap(), |font: PCWSTR| unsafe { font.to_string() }.unwrap());
        assert_eq!(pen.fonts.map(name), ["Segoe UI Variable Text", "Segoe UI Variable Display", "Segoe Fluent Icons"], "Windows 11 has them");
        assert_eq!(name(or(&pen.factory, w!("A font that nobody has"), w!("Segoe MDL2 Assets"))), "Segoe MDL2 Assets");
    }
}
