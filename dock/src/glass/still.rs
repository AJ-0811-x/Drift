//! Glass that stands still. Windows can blur what is behind a window, but it does that anew for every picture, and while icons move it leaves out
//! every third one. So the dock takes one look at the screen before it comes, blurs that itself, and it is a picture like everything else.
use super::Screen;
use crate::draw::Picture;

/// So many pixels of the screen are one of the small picture, across and down, for a screen at 100 %. What is that soft needs no more. Down it has
/// to be as with Windows, because the edges are mirrors.
const MANY: [f32; 2] = [8.0, 4.0];
/// How far the blur of Windows goes, for a screen at 100 %.
const SOFT: f32 = 30.0;
/// So high is the part at the lower end of the screen where a dock can be, with the clock above it, for a screen at 100 %.
const HIGH: f32 = 200.0;

/// What was behind a dock when it came. It has every row of the screen, but only as many columns as the small picture.
pub struct Behind {
    raw: Picture,
    /// Left and top of it on the screen.
    at: [i32; 2],
    /// So many pixels of the screen are one of its columns.
    many: f32,
    scale: f32,
}

/// One piece of glass: a small picture that has to be made `many` times as big, across and down, and where it is on the screen.
pub struct Soft {
    pub small: Picture,
    pub at: [i32; 2],
    pub many: [f32; 2],
}

impl Behind {
    /// Only while nothing of the dock is on the screen.
    pub fn look(s: &Screen) -> Option<Behind> {
        let ([left, _, right, bottom], high) = (s.area, s.px(HIGH));
        let (wide, at) = (right - left, [left, bottom - high]);
        let w = (wide as f32 / (MANY[0] * s.scale)).ceil() as i32;
        Some(Behind { raw: Picture::of_screen([at[0], at[1], wide, high], [w, high])?, at, many: wide as f32 / w as f32, scale: s.scale })
    }

    /// The glass for these rows of the screen, under the colour `tint`. As with Windows only what is right behind it counts, not what is above
    /// or below.
    pub fn glass(&self, [top, high]: [i32; 2], tint: u32) -> Soft {
        let w = self.raw.w;
        let row = |y: i32| &self.raw.px[((y - self.at[1]).clamp(0, self.raw.h - 1) * w) as usize..][..w as usize];
        let rows = Picture { w, h: high, px: (top..top + high).flat_map(row).copied().collect() };
        let h = ((high as f32 / (MANY[1] * self.scale)).round() as i32).max(1);
        let many = [self.many, high as f32 / h as f32];
        let mut small = rows.sized([w, h]).blurred(many.map(|m| SOFT * self.scale / m));
        small.round_box([0, 0, w, h], 0.0, |_| tint);
        Soft { small, at: [self.at[0], top], many }
    }
}

impl Soft {
    /// Its colour at this place of the screen, for glass that is drawn into another picture.
    pub fn colour(&self, at: [i32; 2]) -> u32 {
        let [x, y] = [0, 1].map(|n| ((at[n] - self.at[n]) as f32 + 0.5) / self.many[n] - 0.5);
        self.small.between(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{hear, piece, screens, sheet::Stage, tests::save, window};
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            WindowsAndMessaging::{DestroyWindow, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TRANSPARENT},
        },
    };

    /// Hard edges from black to white and from red to blue, lines like those of a page, and a soft change of colours.
    fn hard(w: i32, h: i32) -> Picture {
        let mut p = Picture::new(w, h);
        for (i, c) in p.px.iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            *c = match x * 8 / w {
                0 => 0xff00_0000,
                1 => 0xffff_ffff,
                2 => 0xffe0_2020,
                3 => 0xff20_40e0,
                4 | 5 => if y / 9 % 2 == 0 && x / 60 % 3 != 0 { 0xff30_3440 } else { 0xffff_ffff },
                _ => if y < h * 3 / 5 { 0xffff_ffff } else { 0xff20_2228 },
            };
        }
        p
    }

    fn rest(ms: u64) {
        (0..ms / 20).for_each(|_| { hear(); std::thread::sleep(Duration::from_millis(20)) });
    }

    #[test]
    fn a_blurred_page_is_soft_and_has_the_same_light() {
        let mut page = Picture::new(100, 12);
        page.px.iter_mut().enumerate().for_each(|(i, c)| *c = if i % 100 < 50 { 0xff00_0000 } else { 0xffff_ffff });
        let soft = page.blurred([4.0; 2]);
        let row: Vec<i32> = (0..100).map(|x| (soft.px[600 + x] & 255) as i32).collect();
        assert!(row.windows(2).all(|w| w[0] <= w[1] && w[1] - w[0] < 30), "one soft way from dark to bright: {row:?}");
        assert_eq!((row[0], row[99], row[49] + row[50]), (0, 255, 255), "far from the edge nothing changes, and the edge stays in the middle");
        assert!((0..12).all(|y| soft.px[y * 100 + 40] == soft.px[40]) && soft.px.iter().all(|c| c >> 24 == 255));
        // A bright row at the upper edge fades downwards. The blur goes further than this page is high.
        page.px.iter_mut().enumerate().for_each(|(i, c)| *c = if i < 100 { 0xffff_ffff } else { 0xff00_0000 });
        let soft = page.blurred([1.0, 6.0]);
        let column: Vec<u32> = (0..12).map(|y| soft.px[y * 100 + 50] & 255).collect();
        assert!(column.windows(2).all(|w| w[0] >= w[1]) && column[0] < 40 && column[11] > 0, "{column:?}");
        assert!(Picture { w: 100, h: 1, px: page.px[..100].to_vec() }.blurred([4.0; 2]).px.iter().all(|c| *c == 0xffff_ffff), "one row");
    }

    #[test]
    fn the_glass_has_the_colours_that_are_behind_it() {
        // The left half of the screen is red, the right one blue, and right below the glass everything is black.
        let mut raw = Picture::new(100, 200);
        let one = |i: usize| if i >= 18000 { 0xff00_0000 } else if i % 100 < 50 { 0xffff_0000 } else { 0xff00_00ff };
        raw.px.iter_mut().enumerate().for_each(|(i, c)| *c = one(i));
        let b = Behind { raw, at: [1000, 500], many: 8.0, scale: 1.0 };
        let clear = b.glass([604, 76], 0);
        assert_eq!((clear.at, clear.small.h, clear.many), ([1000, 604], 19, [8.0, 4.0]));
        assert_eq!([[1004, 604], [1796, 679], [900, 400]].map(|at| clear.colour(at)), [0xffff_0000, 0xff00_00ff, 0xffff_0000], "what is below it does not count");
        let middle = clear.colour([1399, 640]);
        assert!((0x70..0x90).contains(&(middle & 255)) && (0x70..0x90).contains(&(middle >> 16 & 255)), "the edge between them is soft: {middle:x}");
        assert_eq!(b.glass([604, 76], 0x8000_0000).colour([1796, 640]), 0xff00_007f, "under a colour that lets half of it through");
        assert_eq!(b.glass([690, 44], 0).colour([1004, 700]), 0xff00_0000, "outside of the look the last row goes on");
    }

    /// The glass that is a picture beside the one of Windows, over the same ground. PICS: a folder for the pictures.
    /// cargo test -p drift-taskbar looks_like_the_glass_of_windows -- --ignored --nocapture
    #[test]
    #[ignore]
    fn still_glass_looks_like_the_glass_of_windows() {
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let show = |w: HWND| unsafe { SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        let mut far = 0f32;
        for (n, s) in screens().into_iter().enumerate() {
            let [left, _, right, bottom] = s.area;
            let (wide, high) = (right - left, s.px(260.0));
            let begin = Instant::now();
            Behind::look(&s).expect("a look at the screen");
            let first = begin.elapsed();
            let ground = window(WS_EX_LAYERED, [left, bottom - high, wide, high], "Drift ground");
            show(ground);
            assert!(hard(wide, high).show(ground, left, bottom - high, [left, right]));
            rest(300);
            let area = [left + s.px(60.0), bottom - s.px(86.0), wide - 2 * s.px(60.0), s.px(76.0)];
            let begin = Instant::now();
            let behind = Behind::look(&s).expect("a look at the screen");
            println!("screen {n}: one look takes {:.1} ms, the first one {:.1}", begin.elapsed().as_secs_f32() * 1000.0, first.as_secs_f32() * 1000.0);
            let raw = Picture::of_screen([left, behind.at[1], wide, bottom - behind.at[1]], [wide, bottom - behind.at[1]]).unwrap();
            let at = |part: i32| raw.px[(raw.h / 2 * raw.w + wide * part / 16) as usize];
            assert_eq!([at(1), at(3), at(5)], [0xff00_0000, 0xffff_ffff, 0xffe0_2020], "a layered window is missing in the look at the screen");
            let live = piece(area, 24.0 * s.scale, 0).expect("glass of Windows");
            show(live.window);
            rest(600);
            let seen = Picture::of_screen(area, [area[2], area[3]]).unwrap();
            unsafe { DestroyWindow(live.window) };
            let over = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT, area, "Drift dock");
            let mut stage = Stage::new(over as isize).unwrap();
            let begin = Instant::now();
            let glass = behind.glass([area[1], area[3]], 0);
            println!("  the glass takes {:.1} ms", begin.elapsed().as_secs_f32() * 1000.0);
            stage.glass(&glass, [area[0], area[1]], [0.0, area[3] as f32, 24.0 * s.scale]).unwrap();
            stage.show(&[], [0.0, area[2] as f32]).unwrap();
            show(over);
            rest(300);
            let still = Picture::of_screen(area, [area[2], area[3]]).unwrap();
            drop(stage);
            unsafe { (DestroyWindow(over), DestroyWindow(ground)) };
            // Windows also leaves out what is left and right of its window, so the ends are another matter.
            let (edge, mut sum, mut most, mut all) = (s.px(90.0), 0u64, 0, 0u64);
            for (i, (a, b)) in still.px.iter().zip(&seen.px).enumerate() {
                let x = i as i32 % still.w;
                if x > edge && x < still.w - edge {
                    let d = [0, 8, 16].map(|s| (a >> s & 255).abs_diff(b >> s & 255)).into_iter().max().unwrap();
                    (sum, most, all) = (sum + d as u64, most.max(d), all + 1);
                }
            }
            let mean = sum as f32 / all as f32;
            println!("  {mean:.1} of 255 away from the glass of Windows in the mean, {most} at most, before the dark colour comes over it");
            far = far.max(most as f32);
            if let Ok(folder) = std::env::var("PICS") {
                save(&std::path::Path::new(&folder).join(format!("glass-{n}-windows.bmp")), &seen);
                save(&std::path::Path::new(&folder).join(format!("glass-{n}-still.bmp")), &still);
            }
        }
        assert!(far < 12.0, "the glass looks different, by {far}"); // 5 and 7, at hard edges. With repeated edges it was 48.
    }
}
