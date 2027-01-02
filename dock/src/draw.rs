//! Pictures for Glass, drawn on the processor: 32 bits a pixel, colours already multiplied with their alpha, as Windows wants
//! them. The colours given to these functions are 0xAARRGGBB and not multiplied yet.
use crate::look::EDGE_BELOW;
use drift_common::changes::wide;
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::LazyLock,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
};

/// How much an icon grows under the mouse.
pub const GROWN: f32 = 1.4;
/// The corners of every icon, as a part of its size.
pub const CORNER: f32 = 0.235;
/// For text and for signs.
static FONTS: LazyLock<[&str; 2]> = LazyLock::new(|| [or("Segoe UI Variable Text", "Segoe UI"), or("Segoe Fluent Icons", "Segoe MDL2 Assets")]);
/// Half bold, for names and for big numbers. GDI takes no name with more than 31 letters, but answers with the whole one.
static STRONG: LazyLock<[&str; 2]> = LazyLock::new(|| [or("Segoe UI Variable Text Semibold", "Segoe UI Semibold"), or("Segoe UI Variable Display Semib", "Segoe UI Semibold")]);

/// Windows 10 does not have the new fonts. GDI says nothing about that and takes Arial, which has no signs.
fn or(new: &'static str, old: &'static str) -> &'static str {
    let mut got = [0u16; 64];
    unsafe {
        let (dc, f) = (CreateCompatibleDC(null_mut()), CreateFontW(0, 0, 0, 0, 0, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 0, 0, wide(new).as_ptr()));
        let was = SelectObject(dc, f);
        GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
        (SelectObject(dc, was), DeleteObject(f), DeleteDC(dc));
    }
    if String::from_utf16_lossy(&got).starts_with(new) { new } else { old }
}

/// `part` (0 to 1) of a colour over a pixel.
pub fn over(under: u32, colour: u32, part: f32) -> u32 {
    let a = ((colour >> 24) as f32 * part.clamp(0.0, 1.0) + 0.5) as u32;
    let mix = |s: u32, new: u32| ((new * a + (under >> s & 255) * (255 - a) + 127) / 255) << s;
    mix(24, 255) | mix(16, colour >> 16 & 255) | mix(8, colour >> 8 & 255) | mix(0, colour & 255)
}

/// One finished pixel over another.
fn lay(under: u32, top: u32) -> u32 {
    let left = 255 - (top >> 24);
    [0, 8, 16, 24].into_iter().fold(0, |sum, s| sum | ((top >> s & 255) + ((under >> s & 255) * left + 127) / 255).min(255) << s)
}

/// How far a point is outside (above 0) or inside a rounded box of this size.
pub fn distance(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (dx, dy) = ((x - w / 2.0).abs() - (w / 2.0 - r), (y - h / 2.0).abs() - (h / 2.0 - r));
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
}

#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Picture {
    pub fn new(w: i32, h: i32) -> Picture {
        Picture { w, h, px: vec![0; (w * h) as usize] }
    }

    /// An icon from Windows. Some come with colours that are not multiplied yet, and old ones without any alpha.
    pub fn from_bitmap(bitmap: HBITMAP) -> Option<Picture> {
        let mut b: BITMAP = unsafe { zeroed() };
        if unsafe { GetObjectW(bitmap, size_of::<BITMAP>() as i32, &mut b as *mut BITMAP as _) } == 0 || b.bmWidth < 1 || b.bmHeight == 0 {
            return None;
        }
        let mut p = Picture::new(b.bmWidth, b.bmHeight.abs());
        let read = unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let lines = GetDIBits(dc, bitmap, 0, p.h as u32, p.px.as_mut_ptr() as _, &mut info(p.w, p.h), DIB_RGB_COLORS);
            DeleteDC(dc);
            lines != 0
        };
        if p.px.iter().all(|c| c >> 24 == 0) {
            p.px.iter_mut().filter(|c| **c != 0).for_each(|c| *c |= 0xff00_0000);
        }
        if p.px.iter().any(|c| [0, 8, 16].iter().any(|s| c >> s & 255 > c >> 24)) {
            p.px.iter_mut().for_each(|c| *c = over(0, *c, 1.0));
        }
        read.then_some(p)
    }

    /// What the screen shows there now, made so small that one pixel is the mean of many.
    pub fn of_screen([x, y, w, h]: [i32; 4], [small, low]: [i32; 2]) -> Option<Picture> {
        let mut c = Canvas::new(small, low);
        unsafe {
            let screen = GetDC(null_mut());
            SetStretchBltMode(c.dc, HALFTONE);
            // Not with CAPTUREBLT: that lets the mouse pointer flicker, and layered windows are there without it.
            let fine = StretchBlt(c.dc, 0, 0, small, low, screen, x, y, w, h, SRCCOPY) != 0;
            ReleaseDC(null_mut(), screen);
            fine.then(|| Picture { w: small, h: low, px: c.px().iter().map(|c| c | 0xff00_0000).collect() })
        }
    }

    /// A full picture, soft: every pixel is the mean of those around it, the near ones count more. `wide` is how far that goes across and down,
    /// in pixels. The edges are mirrors, as with Windows.
    pub fn blurred(&self, wide: [f32; 2]) -> Picture {
        // Along lines of `n` pixels that are `step` apart.
        let line = |from: &[[f32; 3]], wide: f32, [n, step]: [i32; 2]| -> Vec<[f32; 3]> {
            let (far, turn) = ((3.0 * wide).ceil() as i32, (2 * n - 2).max(1));
            let part: Vec<f32> = (-far..=far).map(|d| (-0.5 * (d as f32 / wide).powi(2)).exp()).collect();
            let all: f32 = part.iter().sum();
            let place: Vec<i32> = (-far..n + far).map(|v| v.rem_euclid(turn)).map(|v| v.min(turn - v)).collect();
            let one = |i: i32| {
                let at = i / step % n;
                place[at as usize..].iter().zip(&part).fold([0.0; 3], |sum, (to, part)| {
                    let c = from[(i + (to - at) * step) as usize];
                    [0, 1, 2].map(|n| sum[n] + c[n] * part / all)
                })
            };
            (0..from.len() as i32).map(one).collect()
        };
        let px: Vec<[f32; 3]> = self.px.iter().map(|c| [0, 8, 16].map(|s| (c >> s & 255) as f32)).collect();
        let soft = line(&line(&px, wide[0], [self.w, 1]), wide[1], [self.h, self.w]);
        let whole = |c: [f32; 3]| 0xff00_0000 | (0..3).fold(0, |sum, n| sum | ((c[n] + 0.5) as u32) << (8 * n));
        Picture { px: soft.into_iter().map(whole).collect(), ..Picture::new(self.w, self.h) }
    }

    /// A box with smooth round corners. `colour` gets the row, for a soft change from top to bottom.
    pub fn round_box(&mut self, [x, y, w, h]: [i32; 4], round: f32, colour: impl Fn(i32) -> u32) {
        for row in y.max(0)..(y + h).min(self.h) {
            let c = colour(row - y);
            for col in x.max(0)..(x + w).min(self.w) {
                let part = 0.5 - distance((col - x) as f32 + 0.5, (row - y) as f32 + 0.5, w as f32, h as f32, round);
                if part > 0.0 {
                    let to = &mut self.px[(row * self.w + col) as usize];
                    *to = over(*to, c, part);
                }
            }
        }
    }

    /// `part` tells for every point how much of it is covered, for the pixels between two corners.
    fn cover(&mut self, [left, top, right, bottom]: [f32; 4], colour: u32, part: impl Fn(f32, f32) -> f32) {
        for row in (top as i32).max(0)..(bottom.ceil() as i32).min(self.h) {
            for col in (left as i32).max(0)..(right.ceil() as i32).min(self.w) {
                let part = part(col as f32 + 0.5, row as f32 + 0.5);
                if part > 0.0 {
                    let to = &mut self.px[(row * self.w + col) as usize];
                    *to = over(*to, colour, part);
                }
            }
        }
    }

    /// A piece of a ring with round ends. The radius goes to the middle of its line. The angles are in degrees: 0 is at the right, and they go round
    /// like a clock.
    pub fn arc(&mut self, [cx, cy]: [f32; 2], [radius, wide]: [f32; 2], [from, to]: [f32; 2], colour: u32) {
        let ends = [from, to].map(|a| [cx + radius * a.to_radians().cos(), cy + radius * a.to_radians().sin()]);
        let far = radius + wide;
        self.cover([cx - far, cy - far, cx + far, cy + far], colour, |x, y| {
            // The ends lie on the ring too, so nothing off its band is covered. That is most pixels, and they need no angle.
            let off = ((x - cx).hypot(y - cy) - radius).abs();
            if off >= 0.5 + wide / 2.0 {
                return 0.0;
            }
            let on = ((y - cy).atan2(x - cx).to_degrees() - from).rem_euclid(360.0) <= to - from;
            let end = || ends.iter().map(|e| (x - e[0]).hypot(y - e[1])).fold(f32::MAX, f32::min);
            0.5 + wide / 2.0 - if on { off } else { end() }
        });
    }

    /// A full shape with straight sides through these corners.
    pub fn shape(&mut self, points: &[[f32; 2]], colour: u32) {
        let end = |n: usize, start: f32, more: fn(f32, f32) -> f32| points.iter().map(|p| p[n]).fold(start, more);
        let corners = [end(0, f32::MAX, f32::min) - 1.0, end(1, f32::MAX, f32::min) - 1.0, end(0, 0.0, f32::max) + 1.0, end(1, 0.0, f32::max) + 1.0];
        self.cover(corners, colour, |x, y| {
            let (mut inside, mut far, mut a) = (false, f32::MAX, points[points.len() - 1]);
            for b in points {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                // A line to the right from here crosses the side an odd number of times when here is inside.
                if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / dy * dx {
                    inside = !inside;
                }
                let t = (((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                far = far.min((x - a[0] - t * dx).hypot(y - a[1] - t * dy));
                a = *b;
            }
            (0.5 + if inside { far } else { -far }).min(1.0)
        });
    }

    /// A line through these points, with round ends. One point alone is a dot.
    pub fn line(&mut self, points: &[[f32; 2]], wide: f32, colour: u32) {
        let end = |n: usize, start: f32, more: fn(f32, f32) -> f32| points.iter().map(|p| p[n]).fold(start, more);
        let corners = [end(0, f32::MAX, f32::min) - wide, end(1, f32::MAX, f32::min) - wide, end(0, 0.0, f32::max) + wide, end(1, 0.0, f32::max) + wide];
        // From the left to the right, so only the pieces near a pixel count.
        self.cover(corners, colour, |x, y| {
            let near = |p: &&[[f32; 2]]| p[0][0].min(p[p.len() - 1][0]) - wide < x && p[0][0].max(p[p.len() - 1][0]) + wide > x;
            let far = |p: &[[f32; 2]]| {
                let ([ax, ay], [bx, by]) = (p[0], p[p.len() - 1]);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                (x - ax - t * dx).hypot(y - ay - t * dy)
            };
            0.5 + wide / 2.0 - points.windows(points.len().min(2)).filter(near).map(far).fold(f32::MAX, f32::min)
        });
    }

    /// Lays another picture over this one.
    pub fn put(&mut self, from: &Picture, x: i32, y: i32) {
        for row in (-y).max(0)..from.h.min(self.h - y) {
            for col in (-x).max(0)..from.w.min(self.w - x) {
                let to = &mut self.px[((y + row) * self.w + x + col) as usize];
                *to = lay(*to, from.px[(row * from.w + col) as usize]);
            }
        }
    }

    /// Lays the upper left part of `wide` x `high` of another picture over this one, as strong as `part`: `fade` and `put` in one.
    pub fn put_faded(&mut self, from: &Picture, x: i32, y: i32, [wide, high]: [i32; 2], part: f32) {
        let part = part.clamp(0.0, 1.0);
        for row in (-y).max(0)..high.min(from.h).min(self.h - y) {
            for col in (-x).max(0)..wide.min(from.w).min(self.w - x) {
                let mut c = from.px[(row * from.w + col) as usize];
                if c == 0 {
                    continue;
                }
                if part < 1.0 {
                    c = [0, 8, 16, 24].into_iter().fold(0, |sum, s| sum | (((c >> s & 255) as f32 * part + 0.5) as u32) << s);
                }
                let to = &mut self.px[((y + row) * self.w + x + col) as usize];
                *to = lay(*to, c);
            }
        }
    }

    /// Lays a piece of a sheet over this picture in another size, as Windows does it on the screen.
    #[cfg(test)]
    pub fn cut(&mut self, sheet: &Picture, [x, y, w, h]: [i32; 4], [left, top, wide, high]: [f32; 4]) {
        let inside = |from: f32, size: f32, most: i32| (from - 0.5).ceil().max(0.0) as i32..((from + size - 0.5).ceil() as i32).min(most);
        for row in inside(top, high, self.h) {
            for col in inside(left, wide, self.w) {
                let from = |to: i32, start: f32, size: f32, first: i32, all: i32| first as f32 + (to as f32 + 0.5 - start) * all as f32 / size - 0.5;
                let c = sheet.between(from(col, left, wide, x, w), from(row, top, high, y, h));
                let to = &mut self.px[(row * self.w + col) as usize];
                *to = lay(*to, c);
            }
        }
    }

    /// The colour between four pixels.
    pub fn between(&self, x: f32, y: f32) -> u32 {
        let (x, y) = (x.clamp(0.0, self.w as f32 - 1.0), y.clamp(0.0, self.h as f32 - 1.0));
        let (left, top) = (x as i32, y as i32);
        let (fx, fy) = (x - left as f32, y - top as f32);
        let at = |dx: i32, dy: i32| self.px[((top + dy).min(self.h - 1) * self.w + (left + dx).min(self.w - 1)) as usize];
        let four = [(at(0, 0), (1.0 - fx) * (1.0 - fy)), (at(1, 0), fx * (1.0 - fy)), (at(0, 1), (1.0 - fx) * fy), (at(1, 1), fx * fy)];
        [0, 8, 16, 24].into_iter().fold(0, |sum, s| {
            let v: f32 = four.iter().map(|(c, part)| (c >> s & 255) as f32 * part).sum();
            sum | ((v + 0.5) as u32) << s
        })
    }

    /// The picture in another size, from the mean of all its pixels, so it stays smooth.
    pub fn sized(&self, [w, h]: [i32; 2]) -> Picture {
        let (wide, high) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        let mut p = Picture::new(w, h);
        for (i, to) in p.px.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % w) as f32 * wide, (i as i32 / w) as f32 * high);
            let (mut sum, mut all) = ([0.0f32; 4], 0.0);
            for sy in y as i32..((y + high).ceil() as i32).min(self.h) {
                for sx in x as i32..((x + wide).ceil() as i32).min(self.w) {
                    let part = ((sx as f32 + 1.0).min(x + wide) - (sx as f32).max(x)) * ((sy as f32 + 1.0).min(y + high) - (sy as f32).max(y));
                    let c = self.px[(sy * self.w + sx) as usize];
                    for (n, v) in sum.iter_mut().enumerate() {
                        *v += (c >> (n * 8) & 255) as f32 * part;
                    }
                    all += part;
                }
            }
            *to = sum.iter().enumerate().fold(0, |c, (n, v)| c | ((v / all + 0.5) as u32) << (n * 8));
        }
        p
    }

    /// Without its empty margins, as a square.
    fn trimmed(&self) -> Picture {
        let (mut from, mut to) = ([self.w, self.h], [0, 0]);
        for (i, _) in self.px.iter().enumerate().filter(|(_, c)| **c >> 24 > 40) {
            let at = [i as i32 % self.w, i as i32 / self.w];
            for n in 0..2 {
                (from[n], to[n]) = (from[n].min(at[n]), to[n].max(at[n] + 1));
            }
        }
        if to[0] == 0 {
            return self.clone(); // nothing to see at all
        }
        let (w, h) = (to[0] - from[0], to[1] - from[1]);
        let side = w.max(h);
        let mut p = Picture::new(side, side);
        for row in 0..h {
            let (a, b) = (((from[1] + row) * self.w + from[0]) as usize, ((row + (side - h) / 2) * side + (side - w) / 2) as usize);
            p.px[b..b + w as usize].copy_from_slice(&self.px[a..a + w as usize]);
        }
        p
    }

    /// An icon without its margins, and not larger than this.
    pub fn at_most(&self, size: i32) -> Picture {
        let p = self.trimmed();
        if p.w > size { p.sized([size; 2]) } else { p }
    }

    /// True for a square, so that only its corners need to be cut. The points near the corners are empty in a round icon.
    fn fills(&self) -> bool {
        let full = |x: f32, y: f32| self.px[((y * self.h as f32) as i32 * self.w + (x * self.w as f32) as i32) as usize] >> 24 > 230;
        [(0.03, 0.5), (0.97, 0.5), (0.5, 0.03), (0.5, 0.97), (0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9)].iter().all(|(x, y)| full(*x, *y))
    }

    /// Windows lays an old icon that has no big picture into the middle of an empty frame.
    pub fn framed(&self) -> bool {
        let sides = |far: i32| {
            let (mid, end) = (self.w / 2, self.w - 1 - far);
            [(far, mid), (end, mid), (mid, far), (mid, end)].map(|(x, y)| self.px[(y * self.w + x) as usize] >> 24 > 0)
        };
        self.w == self.h && sides(0) == [true; 4] && sides(self.w / 10) == [false; 4]
    }

    /// How light it is, 0 to 1, only where there is something.
    pub fn light(&self) -> f32 {
        let (sum, all) = self.px.iter().fold((0u64, 1u64), |(sum, all), c| {
            (sum + (c >> 16 & 255) as u64 + (c >> 8 & 255) as u64 + (c & 255) as u64, all + 3 * (c >> 24) as u64)
        });
        sum as f32 / all as f32
    }

    /// Shows it in a layered window with its top left corner at `x`, `y`. What is left or right of `sides` is cut off, or it would
    /// lie on the next screen. Clear pixels let the mouse through.
    pub fn show(&self, window: HWND, x: i32, y: i32, sides: [i32; 2]) -> bool {
        self.show_faded(window, x, y, sides, 255)
    }

    /// The same, as strong as `alpha`.
    pub fn show_faded(&self, window: HWND, x: i32, y: i32, sides: [i32; 2], alpha: u8) -> bool {
        let (left, right) = (x.max(sides[0]), (x + self.w).min(sides[1]));
        let mut c = Canvas::new(self.w, self.h);
        c.px().copy_from_slice(&self.px);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (at, size, from) = (POINT { x: left, y }, SIZE { cx: right - left, cy: self.h }, POINT { x: left - x, y: 0 });
        unsafe { UpdateLayeredWindow(window, null_mut(), &at, &size, c.dc, &from, 0, &blend, ULW_ALPHA) != 0 }
    }
}

/// What surrounds a piece of glass: a soft shadow, a dark line around it and a line of light on its edge that is stronger at the top.
/// With both lines it can be seen over a dark and over a white page. The inside is `ground`, for each pixel of the picture.
pub fn frame(w: i32, h: i32, [x, y, bw, bh]: [i32; 4], round: f32, scale: f32, ground: impl Fn(i32, i32) -> u32, [dark, bright]: [f32; 2]) -> Picture {
    let mut p = Picture::new(w, h);
    let (fw, fh) = (bw as f32, bh as f32);
    for (i, c) in p.px.iter_mut().enumerate() {
        let (fx, fy) = ((i as i32 % w - x) as f32 + 0.5, (i as i32 / w - y) as f32 + 0.5);
        let d = distance(fx, fy, fw, fh, round);
        // Deep inside there is neither shadow nor line, only the ground.
        if d <= -1.5 * scale && d <= -0.5 {
            *c = over(0, ground(i as i32 % w, i as i32 / w), 1.0);
            continue;
        }
        let outside = (d + 0.5).clamp(0.0, 1.0);
        let far = distance(fx, fy - 4.0 * scale, fw, fh, round).max(0.0) / scale;
        let line = |at: f32| (1.0 - (d / scale - at).abs()).clamp(0.0, 1.0);
        *c = over(*c, 0xff00_0000, 0.2 * (-(far / 15.0).powi(2)).exp() * outside);
        *c = over(*c, 0xff00_0000, dark * line(0.5));
        if outside < 1.0 {
            *c = over(*c, ground(i as i32 % w, i as i32 / w), 1.0 - outside);
        }
        *c = over(*c, 0xffff_ffff, bright * line(-0.5) * (1.0 - (1.0 - EDGE_BELOW) * (fy / fh).clamp(0.0, 1.0)));
    }
    p
}

/// Text as the strength of each pixel. GDI knows no alpha, so it is drawn white on black, and how bright it got is the alpha.
pub struct Words {
    pub w: i32,
    pub h: i32,
    strength: Vec<u8>,
}

impl Words {
    /// One line. Longer than `most` it ends with three dots.
    pub fn new(text: &str, size: f32, most: i32) -> Words {
        Words::with(FONTS[0], text, size, most)
    }

    /// Half bold. From 20 points on in the letters for big sizes.
    pub fn strong(text: &str, size: f32, most: i32, big: bool) -> Words {
        Words::with(STRONG[big as usize], text, size, most)
    }

    /// One sign of the font for signs.
    pub fn sign(sign: &str, size: f32, most: i32) -> Words {
        Words::with(FONTS[1], sign, size, most)
    }

    fn with(font: &str, text: &str, size: f32, most: i32) -> Words {
        let mut text = wide(text); // with a zero at its end: DrawTextW looks at the first letter also when it is told that there is none
        let how = DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        unsafe {
            let smooth = ANTIALIASED_QUALITY as u32;
            let f = CreateFontW(-(size.round() as i32), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, smooth, 0, wide(font).as_ptr());
            let mut draw = |dc: HDC, r: &mut RECT, how: u32| {
                let old = SelectObject(dc, f);
                SetTextColor(dc, 0x00ff_ffff);
                SetBkMode(dc, TRANSPARENT as i32);
                DrawTextW(dc, text.as_mut_ptr(), text.len() as i32 - 1, r, how);
                SelectObject(dc, old);
            };
            let mut r: RECT = zeroed();
            let measure = CreateCompatibleDC(null_mut());
            draw(measure, &mut r, (how & !DT_END_ELLIPSIS) | DT_CALCRECT); // with the dots it would measure the dots
            DeleteDC(measure);
            let (w, h) = (r.right.clamp(1, most.max(1)), r.bottom.max(1));
            let mut c = Canvas::new(w, h);
            draw(c.dc, &mut RECT { left: 0, top: 0, right: w, bottom: h }, how);
            DeleteObject(f);
            let strength = c.px().iter().map(|p| *p as u8).collect();
            Words { w, h, strength }
        }
    }

    pub fn draw(&self, to: &mut Picture, x: i32, y: i32, colour: u32) {
        for (i, s) in self.strength.iter().enumerate().filter(|(_, s)| **s > 0) {
            let (px, py) = (x + i as i32 % self.w, y + i as i32 / self.w);
            if px >= 0 && py >= 0 && px < to.w && py < to.h {
                let c = &mut to.px[(py * to.w + px) as usize];
                *c = over(*c, colour, *s as f32 / 255.0);
            }
        }
    }
}

/// An icon in the size it has on the dock, and as big as it grows.
#[derive(PartialEq, Eq)]
pub struct Tile {
    pub rest: Picture,
    pub big: Picture,
}

impl Tile {
    /// `make` gives a full square. Here it gets its round corners, and a thin line of light on the edge, or a black icon would melt
    /// into a dark window behind the dock.
    fn both(size: i32, make: impl Fn(i32) -> Picture) -> Tile {
        let one = |s: i32| {
            let (mut p, f) = (make(s), s as f32);
            for (i, c) in p.px.iter_mut().enumerate() {
                let d = distance((i as i32 % s) as f32 + 0.5, (i as i32 / s) as f32 + 0.5, f, f, f * CORNER);
                let part = (0.5 - d).clamp(0.0, 1.0);
                *c = over(*c, 0x2eff_ffff, 1.0 - (d + 0.5).abs());
                *c = [0, 8, 16, 24].into_iter().fold(0, |sum, n| sum | (((*c >> n & 255) as f32 * part + 0.5) as u32) << n);
            }
            p
        };
        Tile { rest: one(size), big: one((size as f32 * GROWN).round() as i32) }
    }

    /// As on a Mac every icon is the same rounded square. One that is a square already only gets its corners cut. Any other shape
    /// stands on a plate that is `light` or dark like the taskbar, or on another one when nobody would see the icon there.
    pub fn new(icon: &Picture, size: i32, light: bool) -> Tile {
        let icon = icon.trimmed();
        let square = icon.fills();
        let on = match (light, icon.light()) {
            (true, own) if own <= 0.7 => LIGHT,
            (false, own) if own < 0.12 => GREY,
            _ => DARK,
        };
        Tile::both(size, |s| {
            if square {
                return icon.sized([s; 2]);
            }
            let mut p = plate(s, on);
            let inner = (s as f32 * 0.74 / 2.0).round() as i32 * 2 + s % 2; // the same space on both sides
            p.put(&icon.sized([inner; 2]), (s - inner) / 2, (s - inner) / 2);
            p
        })
    }

    /// The sign of Windows on a plate.
    pub fn start(size: i32, light: bool) -> Tile {
        Tile::both(size, |s| {
            let mut p = plate(s, if light { LIGHT } else { DARK });
            let gap = (s as f32 * 0.04).round().max(1.0) as i32;
            let one = ((s as f32 * 0.6) as i32 - gap) / 2;
            let from = (s - 2 * one - gap) / 2;
            for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                p.round_box([from + x * (one + gap), from + y * (one + gap), one, one], s as f32 * 0.02, |_| if light { 0xff00_78d4 } else { 0xff4c_c2ff });
            }
            p
        })
    }

    /// The end of the apps when not all of them have room.
    pub fn more(size: i32, light: bool) -> Tile {
        Tile::signed(size, "\u{e712}", light)
    }

    /// An app without an icon.
    pub fn blank(size: i32, light: bool) -> Tile {
        Tile::signed(size, "\u{ecaa}", light)
    }

    /// One sign on a plate.
    pub fn signed(size: i32, sign: &str, light: bool) -> Tile {
        Tile::both(size, |s| {
            let mut p = plate(s, if light { LIGHT } else { DARK });
            let sign = Words::sign(sign, s as f32 * 0.5, s);
            sign.draw(&mut p, (s - sign.w) / 2, (s - sign.h) / 2, if light { 0xff3c_3f48 } else { 0xffe4_e5ea });
            p
        })
    }
}

/// How light a plate is at its top and at its bottom.
const LIGHT: [i32; 2] = [0xfc, 0xe4];
const DARK: [i32; 2] = [0x34, 0x1e];
/// For a black icon on a dark taskbar, where a light plate would glare.
const GREY: [i32; 2] = [0x92, 0x7a];

fn plate(size: i32, [top, bottom]: [i32; 2]) -> Picture {
    let mut p = Picture::new(size, size);
    p.round_box([0, 0, size, size], 0.0, |row| {
        let g = (top + (bottom - top) * row / size) as u32;
        0xff00_0000 | g << 16 | g << 8 | (g + 3).min(255)
    });
    p
}

/// Memory that GDI can draw in and Windows can show.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    px: *mut u32,
    len: usize,
}

fn info(w: i32, h: i32) -> BITMAPINFO {
    let mut i: BITMAPINFO = unsafe { zeroed() };
    i.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    (i.bmiHeader.biWidth, i.bmiHeader.biHeight) = (w, -h); // the first row is the top one
    (i.bmiHeader.biPlanes, i.bmiHeader.biBitCount) = (1, 32);
    i
}

impl Canvas {
    fn new(w: i32, h: i32) -> Canvas {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut px = null_mut();
            let bitmap = CreateDIBSection(dc, &info(w, h), DIB_RGB_COLORS, &mut px, null_mut(), 0);
            assert!(!bitmap.is_null(), "no room for a picture of {w} x {h}"); // then the watchdog brings the taskbar back
            Canvas { dc, bitmap, old: SelectObject(dc, bitmap), px: px as *mut u32, len: (w * h) as usize }
        }
    }

    fn px(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, self.len)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_is_the_same_as_when_every_pixel_had_its_angle() {
        for (scale, [from, to]) in [1.0, 1.5, 2.0f32].into_iter().flat_map(|s| [[135.0, 405.0], [135.0, 135.0], [135.0, 200.3], [-30.0, 10.0f32]].map(|a| (s, a))) {
            let ([cx, cy], wide) = ([30.0 * scale + 0.3, 30.0 * scale + 0.7], 3.5 * scale);
            let (radius, side) = (17.25 * scale, (64.0 * scale) as i32);
            let ends = [from, to].map(|a: f32| [cx + radius * a.to_radians().cos(), cy + radius * a.to_radians().sin()]);
            let (mut new, mut old) = (Picture::new(side, side), Picture::new(side, side));
            new.arc([cx, cy], [radius, wide], [from, to], 0xc0ff_8040);
            let far = radius + wide;
            old.cover([cx - far, cy - far, cx + far, cy + far], 0xc0ff_8040, |x, y| {
                let on = ((y - cy).atan2(x - cx).to_degrees() - from).rem_euclid(360.0) <= to - from;
                let end = || ends.iter().map(|e| (x - e[0]).hypot(y - e[1])).fold(f32::MAX, f32::min);
                0.5 + wide / 2.0 - if on { ((x - cx).hypot(y - cy) - radius).abs() } else { end() }
            });
            assert!(new.px == old.px, "{from} to {to} at {scale}");
        }
    }

    #[test]
    fn a_frame_is_the_same_as_when_every_pixel_had_all_of_it() {
        for (scale, ground) in [1.0, 1.25, 2.0f32].into_iter().flat_map(|s| [0x0100_0000, 0xfff2_f2f5, 0x80ff_8040u32].map(|g| (s, g))) {
            let ([w, h], [x, y, bw, bh], round, [dark, bright]) = ([200, 160], [30, 30, 140, 100], 14.0 * scale, [0.4, 0.3]);
            let new = frame(w, h, [x, y, bw, bh], round, scale, |_, _| ground, [dark, bright]);
            let mut old = Picture::new(w, h);
            for (i, c) in old.px.iter_mut().enumerate() {
                let (fx, fy) = ((i as i32 % w - x) as f32 + 0.5, (i as i32 / w - y) as f32 + 0.5);
                let d = distance(fx, fy, bw as f32, bh as f32, round);
                let outside = (d + 0.5).clamp(0.0, 1.0);
                let far = distance(fx, fy - 4.0 * scale, bw as f32, bh as f32, round).max(0.0) / scale;
                let line = |at: f32| (1.0 - (d / scale - at).abs()).clamp(0.0, 1.0);
                *c = over(*c, 0xff00_0000, 0.2 * (-(far / 15.0).powi(2)).exp() * outside);
                *c = over(*c, 0xff00_0000, dark * line(0.5));
                if outside < 1.0 {
                    *c = over(*c, ground, 1.0 - outside);
                }
                *c = over(*c, 0xffff_ffff, bright * line(-0.5) * (1.0 - (1.0 - EDGE_BELOW) * (fy / bh as f32).clamp(0.0, 1.0)));
            }
            assert!(new.px == old.px, "{ground:x} at {scale}");
        }
    }

    #[test]
    fn a_windows_without_the_new_fonts_gets_its_own_signs() {
        assert_eq!(*FONTS, ["Segoe UI Variable Text", "Segoe Fluent Icons"], "Windows 11 has them");
        assert_eq!(*STRONG, ["Segoe UI Variable Text Semibold", "Segoe UI Variable Display Semib"]);
        assert_eq!(or("A font that nobody has", "Segoe MDL2 Assets"), "Segoe MDL2 Assets");
    }

    fn icon(round: f32, margin: i32) -> Picture {
        let mut p = Picture::new(256, 256);
        let side = 256 - 2 * margin;
        p.round_box([margin, margin, side, side], side as f32 * round, |_| 0xffd0_2020);
        p
    }

    /// The colour of a tile in the middle of its left edge: the icon itself, or the plate behind it.
    fn at_the_side(icon: &Picture, light: bool) -> u32 {
        let t = Tile::new(icon, 52, light).rest;
        t.px[(26 * t.w + 2) as usize]
    }

    #[test]
    fn only_a_square_icon_goes_without_a_plate() {
        let round = |colour: u32| Picture { px: icon(0.5, 0).px.iter().map(|c| if c >> 24 == 255 { colour } else { 0 }).collect(), ..icon(0.5, 0) };
        let (red, white, black) = (round(0xffd0_2020), round(0xffff_ffff), round(0xff0a_0a0a));
        for light in [true, false] {
            assert_eq!(at_the_side(&icon(0.1, 0), light), 0xffd0_2020, "a square fills the tile");
            assert_eq!(at_the_side(&icon(0.1, 40), light), 0xffd0_2020, "also when it came with empty margins");
            assert!(at_the_side(&white, light) & 0xff < 0x50, "a white one always stands on a dark plate");
        }
        assert!(at_the_side(&red, true) & 0xff > 0xe0, "a round one stands on a plate, as Chrome does");
        assert!(at_the_side(&red, false) & 0xff < 0x50, "which is dark on a dark taskbar, or it would glare");
        assert!((0x70..0xa0).contains(&(at_the_side(&black, false) & 0xff)), "a black one can still be seen there");
        for size in [32, 52, 65, 78] {
            let t = Tile::new(&icon(0.1, 0), size, true);
            assert!(t.rest.w == size && t.rest.px[0] == 0 && t.big.w == (size as f32 * GROWN).round() as i32, "round corners, at {size} px");
        }
    }

    #[test]
    fn a_small_icon_in_a_big_empty_frame_is_noticed() {
        let mut p = Picture::new(256, 256);
        p.round_box([104, 104, 48, 48], 0.0, |_| 0xffd0_2020);
        assert!(!p.framed(), "small, but without a frame");
        for [x, y, w, h] in [[0, 0, 256, 2], [0, 254, 256, 2], [0, 0, 2, 256], [254, 0, 2, 256]] {
            p.round_box([x, y, w, h], 0.0, |_| 0x2600_0000);
        }
        assert!(p.framed());
        assert!([icon(0.1, 0), icon(0.5, 0), icon(0.1, 40)].iter().all(|p| !p.framed()), "a square, a round one, and one with margins");
    }

    #[test]
    fn a_text_without_letters_is_nothing_to_see_and_no_crash() {
        let none = Words::new("", 13.0, 100); // the line in a menu, or a window without a title
        assert!(none.w == 1 && none.strength.iter().all(|s| *s == 0));
        assert!(Words::new("A", 13.0, 100).strength.iter().any(|s| *s > 0), "one letter is still drawn");
    }

    #[test]
    fn a_ring_goes_round_like_a_clock_and_a_line_through_its_points() {
        let there = |p: &Picture, x: i32, y: i32| p.px[(y * p.w + x) as usize] >> 24 > 128;
        let mut p = Picture::new(60, 60);
        p.arc([30.0, 30.0], [20.0, 6.0], [135.0, 270.0], 0xffff_ffff); // from the lower left up to the top
        assert_eq!([[15, 44], [10, 30], [30, 10], [50, 30], [30, 30]].map(|[x, y]| there(&p, x, y)), [true, true, true, false, false]);
        assert!(there(&p, 32, 10) && !there(&p, 34, 10), "its ends are round");
        let mut p = Picture::new(60, 60);
        p.line(&[[10.0, 50.0], [30.0, 10.0], [50.0, 50.0]], 3.0, 0xffff_ffff);
        assert_eq!([[20, 30], [30, 10], [40, 30], [30, 40]].map(|[x, y]| there(&p, x, y)), [true, true, true, false]);
        p.line(&[[30.0, 40.0]], 4.0, 0xffff_ffff);
        assert!(there(&p, 30, 40), "one point is a dot");
        p.line(&[], 4.0, 0xffff_ffff); // nothing, and no crash
    }

    #[test]
    fn the_inside_of_a_frame_catches_the_mouse() {
        let p = frame(301, 90, [40, 10, 221, 60], 24.0, 1.0, |_, _| 0x0100_0000, [0.4, 0.4]);
        assert!(p.px[40 * 301 + 150] >> 24 > 0);
        assert_eq!(p.px[0], 0, "far outside it does not");
    }
}
