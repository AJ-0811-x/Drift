//! What moves on a dock. Windows does not take a picture evenly when it is drawn anew for every picture of the screen: up to ten times a
//! second it leaves one out, however early it was there. So everything is drawn once, side by side on one sheet in a window that nobody
//! sees. After that Windows only hears which pieces of the sheet go where and how big, and the graphics card does the rest.
use super::{still::Soft, window};
use crate::draw::Picture;
use windows::{
    core::{Error, IUnknown, Interface, Result},
    Win32::{
        Foundation::HWND,
        Graphics::{Direct2D::Common::D2D_RECT_F, DirectComposition::*},
    },
};
use windows_numerics::Matrix3x2;
use windows_sys::Win32::{
    Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_CLOAK},
    UI::WindowsAndMessaging::{DestroyWindow, ShowWindow, SW_SHOWNOACTIVATE, WS_EX_LAYERED, WS_EX_TRANSPARENT},
};

/// Pictures side by side, in rows. Around each of them one pixel stays clear, so its edge is smooth in every size.
pub struct Sheet {
    pub all: Picture,
    /// Where the next one goes, and how high its row is until now.
    x: i32,
    y: i32,
    high: i32,
}

impl Sheet {
    /// Every picture has to be narrower than this by 2.
    pub fn new(wide: i32) -> Sheet {
        Sheet { all: Picture::new(wide, 0), x: 0, y: 0, high: 0 }
    }

    /// Left, top, width and height of its place.
    pub fn add(&mut self, p: &Picture) -> [i32; 4] {
        if self.x + p.w + 2 > self.all.w {
            (self.x, self.y, self.high) = (0, self.y + self.high, 0);
        }
        self.high = self.high.max(p.h + 2);
        self.all.h = self.y + self.high;
        self.all.px.resize((self.all.w * self.all.h) as usize, 0);
        let (x, y) = (self.x + 1, self.y + 1);
        self.all.put(p, x, y);
        self.x += p.w + 2;
        [x, y, p.w, p.h]
    }
}

/// A piece of the sheet, and where it shows in the window of the dock. Both are left, top, width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub from: [i32; 4],
    pub to: [f32; 4],
    /// How strong it is, from 0 to 1.
    pub clear: f32,
}

impl Cut {
    /// A whole picture with its upper left corner there, made so wide.
    pub fn whole([x, y, w, h]: [i32; 4], left: f32, top: f32, wide: f32) -> Cut {
        let one = wide / w as f32; // the clear pixels around it come along
        Cut { from: [x - 1, y - 1, w + 2, h + 2], to: [left - one, top - one, (w + 2) as f32 * one, (h + 2) as f32 * one], clear: 1.0 }
    }

    /// A whole picture stretched to this place.
    pub fn fit([x, y, w, h]: [i32; 4], [left, top, wide, high]: [f32; 4], clear: f32) -> Cut {
        let (a, b) = (wide / w as f32, high / h as f32);
        Cut { from: [x - 1, y - 1, w + 2, h + 2], to: [left - a, top - b, (w + 2) as f32 * a, (h + 2) as f32 * b], clear }
    }
}

/// A window with this picture that nobody sees. It counts as visible, or it would have no picture, and the mouse goes through.
fn unseen(p: &Picture, x: i32, y: i32) -> Result<windows_sys::Win32::Foundation::HWND> {
    let w = window(WS_EX_LAYERED | WS_EX_TRANSPARENT, [x, y, p.w, p.h], "Drift sheet");
    unsafe {
        if DwmSetWindowAttribute(w, DWMWA_CLOAK as u32, &1i32 as *const i32 as _, 4) == 0 {
            ShowWindow(w, SW_SHOWNOACTIVATE);
            if p.show(w, x, y, [x, x + p.w]) {
                return Ok(w);
            }
        }
        DestroyWindow(w);
    }
    Err(Error::empty())
}

/// The window of a dock, as Windows puts it together.
pub struct Stage {
    device: IDCompositionDesktopDevice,
    root: IDCompositionVisual2,
    /// The glass, when it is a picture: its window, and the round box that shows of it.
    glass: Option<(isize, IDCompositionRectangleClip)>,
    /// All pieces, in front of the glass.
    front: IDCompositionVisual2,
    _target: IDCompositionTarget,
    sheet: Option<IUnknown>,
    /// The windows with the last two sheets. The older one stays until the next one comes, its pieces can still be on the screen.
    hidden: Vec<isize>,
    pieces: Vec<(IDCompositionVisual2, Option<Cut>)>,
}

impl Stage {
    pub fn new(window: isize) -> Result<Stage> {
        unsafe {
            let device: IDCompositionDesktopDevice = DCompositionCreateDevice2(None::<&IUnknown>)?;
            let (target, root, front) = (device.CreateTargetForHwnd(HWND(window as _), true)?, device.CreateVisual()?, device.CreateVisual()?);
            root.AddVisual(&front, true, None)?;
            target.SetRoot(&root)?;
            Ok(Stage { device, root, glass: None, front, _target: target, sheet: None, hidden: vec![], pieces: vec![] })
        }
    }

    /// Glass that is a picture. Of it shows a round box, `high` from `top` on, and its left and its right side come with show(). `from` is the
    /// upper left corner of the window on the screen.
    pub fn glass(&mut self, Soft { small, at, many }: &Soft, from: [i32; 2], [top, high, round]: [f32; 3]) -> Result<()> {
        unsafe {
            let (w, clip) = (unseen(small, at[0], at[1])?, self.device.CreateRectangleClip()?);
            let (round_box, picture) = (self.device.CreateVisual()?, self.device.CreateVisual()?);
            (clip.SetTop2(top)?, clip.SetBottom2(top + high)?);
            (clip.SetTopLeftRadiusX2(round)?, clip.SetTopLeftRadiusY2(round)?, clip.SetTopRightRadiusX2(round)?, clip.SetTopRightRadiusY2(round)?);
            (clip.SetBottomLeftRadiusX2(round)?, clip.SetBottomLeftRadiusY2(round)?, clip.SetBottomRightRadiusX2(round)?, clip.SetBottomRightRadiusY2(round)?);
            picture.SetContent(&self.device.CreateSurfaceFromHwnd(HWND(w))?)?;
            picture.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            picture.SetTransform2(&Matrix3x2 { M11: many[0], M12: 0.0, M21: 0.0, M22: many[1], M31: (at[0] - from[0]) as f32, M32: (at[1] - from[1]) as f32 })?;
            round_box.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            round_box.SetClip(&clip)?;
            round_box.AddVisual(&picture, true, None)?;
            self.root.AddVisual(&round_box, false, &self.front)?;
            self.glass = Some((w as isize, clip));
        }
        Ok(())
    }

    /// Another sheet. What is on the screen stays there until show() has the new pieces. `x` and `y` only have to be on the same screen.
    pub fn take(&mut self, sheet: &Picture, x: i32, y: i32) -> Result<()> {
        let w = unseen(sheet, x, y)?;
        self.hidden.push(w as isize);
        unsafe {
            if self.hidden.len() > 2 {
                DestroyWindow(self.hidden.remove(0) as _);
            }
            // Windows needs a moment until the new sheet has its picture. Without this wait the dock was empty for that long.
            let old = self.sheet.replace(self.device.CreateSurfaceFromHwnd(HWND(w))?);
            if old.is_some() {
                DwmFlush();
            }
            self.front.RemoveAllVisuals()?;
        }
        self.pieces.clear();
        Ok(())
    }

    /// From the back to the front. `sides` are the left and the right side of the glass.
    pub fn show(&mut self, cuts: &[Cut], sides: [f32; 2]) -> Result<()> {
        unsafe {
            if let Some((_, clip)) = &self.glass {
                (clip.SetLeft2(sides[0])?, clip.SetRight2(sides[1])?);
            }
            while self.pieces.len() < cuts.len() {
                let new = self.device.CreateVisual()?;
                new.SetContent(self.sheet.as_ref())?;
                new.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                self.front.AddVisual(&new, true, self.pieces.last().map(|p| &*p.0))?;
                self.pieces.push((new, None));
            }
            for (n, (piece, now)) in self.pieces.iter_mut().enumerate() {
                let new = cuts.get(n).copied();
                if new == *now {
                    continue;
                }
                let old = now.map_or(1.0, |c| c.clear);
                *now = new;
                let Cut { from, to: [left, top, wide, high], clear } = new.unwrap_or(Cut { from: [0, 0, 1, 1], to: [0.0; 4], clear: 1.0 }); // of no size when it is not needed
                let [x, y, w, h] = from.map(|v| v as f32);
                let (a, b) = (wide / w, high / h);
                piece.SetClip2(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h })?;
                piece.SetTransform2(&Matrix3x2 { M11: a, M12: 0.0, M21: 0.0, M22: b, M31: left - x * a, M32: top - y * b })?;
                if clear != old {
                    piece.cast::<IDCompositionVisual3>()?.SetOpacity2(clear)?;
                }
            }
            self.device.Commit()
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.hidden.drain(..).chain(self.glass.take().map(|g| g.0)).for_each(|w| unsafe {
            DestroyWindow(w as _);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_of_the_sheet_looks_like_its_picture() {
        let full = |w, h, colour| Picture { px: vec![colour; (w * h) as usize], ..Picture::new(w, h) };
        let (red, blue) = (full(4, 3, 0xffff_0000), full(6, 2, 0xff00_00ff));
        let mut sheet = Sheet::new(10);
        let places = [&red, &blue, &red].map(|p| sheet.add(p));
        assert_eq!(places, [[1, 1, 4, 3], [1, 6, 6, 2], [1, 10, 4, 3]], "what has no room beside the others starts a new row");
        let (mut put, mut cut) = (Picture::new(20, 12), Picture::new(20, 12));
        for (p, place, x, y) in [(&red, places[0], 2, 1), (&blue, places[1], 5, 4)] {
            put.put(p, x, y);
            let Cut { from, to, .. } = Cut::whole(place, x as f32, y as f32, p.w as f32);
            cut.cut(&sheet.all, from, to);
        }
        assert!(put == cut);
        assert_eq!(Cut::whole(places[0], 2.0, 1.0, 8.0).to, [0.0, -1.0, 12.0, 10.0], "twice as wide is twice as high, and the clear pixels around it too");
    }
}
