//! The small texts on the wallpaper, like the clock: one window for each corner that is used. The processor draws them, and only when
//! something is different.
use super::{
    attach::{self, Desk},
    gpu::Card,
    picture::{factory, Picture},
    Corner, Note, Res, Theme,
};
use windows::{
    core::{w, Interface, Result as Win},
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D11::{ID3D11Texture2D, D3D11_BOX},
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{
                Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM},
                IDXGIDevice,
            },
            Imaging::*,
        },
        UI::WindowsAndMessaging::DestroyWindow,
    },
};
use windows_numerics::Vector2;

/// All for a screen at 100 %: from the top, from the sides, from the bottom (clear of the taskbar), and between two notes.
const TOP: f32 = 28.0;
const SIDE: f32 = 32.0;
const BOTTOM: f32 = 76.0;
const GAP: f32 = 8.0;
/// A long text breaks before it takes half of the screen.
const WIDEST: f32 = 0.4;
/// Letters of Segoe UI above and below their line, for a size of 1.
const ABOVE: f32 = 1.079;
const BELOW: f32 = 0.251;

/// How the letters of a theme look.
struct Style {
    text: [f32; 3],
    shadow: [f32; 4],
    /// Down, and how soft.
    down: f32,
    soft: f32,
    /// Around the text, when it has a panel.
    pad: (f32, f32),
}

fn style(theme: Theme) -> Style {
    let light = Style { text: [1.0; 3], shadow: [0.0, 0.0, 0.0, 0.5], down: 1.0, soft: 1.5, pad: (0.0, 0.0) };
    match theme {
        Theme::Light => light,
        Theme::Dark => Style { text: [0x14 as f32 / 255.0, 0x17 as f32 / 255.0, 0x1a as f32 / 255.0], shadow: [1.0, 1.0, 1.0, 0.45], down: 0.0, soft: 2.5, ..light },
        Theme::Backed => Style { shadow: [0.0; 4], pad: (14.0, 8.0), ..light },
    }
}

/// How far a shadow reaches.
fn reach(s: &Style, scale: f32) -> usize {
    ((s.soft * 3.0 + s.down) * scale).ceil() as usize
}

/// One note with its shadow or panel, on nothing. Around it is room for the shadow.
fn draw(note: &Note, theme: Theme, right: bool, scale: f32, widest: f32) -> Win<Picture> {
    let s = style(theme);
    let room = reach(&s, scale) as f32;
    let (across, down) = (s.pad.0 * scale, s.pad.1 * scale);
    let size = note.size.clamp(4.0, 400.0) * scale;
    let line = size * if note.thin { 1.1 } else { 1.35 };
    let weight = if note.thin { DWRITE_FONT_WEIGHT_LIGHT } else { DWRITE_FONT_WEIGHT_NORMAL };
    unsafe {
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut fonts = None;
        write.GetSystemFontCollection(&mut fonts, false)?;
        let (mut n, mut there) = (0, windows::core::BOOL(0));
        // Windows 10 only has the older one.
        let new = fonts.is_some_and(|f| f.FindFamilyName(w!("Segoe UI Variable Display"), &mut n, &mut there).is_ok()) && there.as_bool();
        let family = if new { w!("Segoe UI Variable Display") } else { w!("Segoe UI") };
        let format = write.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
        format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, (line - (ABOVE + BELOW) * size) / 2.0 + ABOVE * size)?;
        format.SetTextAlignment(if right { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING })?;
        let text: Vec<u16> = note.text.encode_utf16().collect();
        let layout = write.CreateTextLayout(&text, &format, (widest - 2.0 * across).max(size), 1e6)?;
        // Every digit has the same width, or the clock would dance.
        let same = write.CreateTypography()?;
        same.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
        layout.SetTypography(&same, DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 })?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m)?;
        layout.SetMaxWidth(m.width.ceil().max(1.0))?;
        let (tw, th) = (m.width.ceil(), (m.lineCount as f32 * line).ceil());
        let (w, h) = ((tw + 2.0 * (across + room)).max(1.0) as u32, (th + 2.0 * (down + room)).max(1.0) as u32);

        let paper = factory()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let two: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let pen = two.CreateWicBitmapRenderTarget(&paper, &how)?;
        let colour = |[r, g, b]: [f32; 3], a| D2D1_COLOR_F { r, g, b, a };
        pen.BeginDraw();
        pen.Clear(None);
        pen.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        if theme == Theme::Backed {
            let panel = pen.CreateSolidColorBrush(&colour([12.0 / 255.0, 16.0 / 255.0, 20.0 / 255.0], 0.32), None)?;
            let rect = D2D_RECT_F { left: room, top: room, right: w as f32 - room, bottom: h as f32 - room };
            pen.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 12.0 * scale, radiusY: 12.0 * scale }, &panel);
        }
        let ink = pen.CreateSolidColorBrush(&colour(s.text, 1.0), None)?;
        pen.DrawTextLayout(Vector2 { X: room + across, Y: room + down }, &layout, &ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
        pen.EndDraw(None, None)?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        paper.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        if s.shadow[3] > 0.0 {
            put_shadow(&mut px, w as usize, &s, scale);
        }
        let opacity = note.opacity.clamp(0.0, 1.0);
        px.iter_mut().for_each(|v| *v = (*v as f32 * opacity).round() as u8);
        Ok(Picture { w, h, px })
    }
}

/// Puts a soft copy of the letters behind them.
fn put_shadow(px: &mut [u8], w: usize, s: &Style, scale: f32) {
    let h = px.len() / 4 / w;
    let far = (s.soft * scale * 3.0).ceil() as isize;
    let weights: Vec<f32> = (-far..=far).map(|d| (-0.5 * (d as f32 / (s.soft * scale)).powi(2)).exp()).collect();
    let all: f32 = weights.iter().sum();
    let letters: Vec<f32> = px.chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect();
    let blur = |from: &[f32], step: usize, count: usize, lines: usize, next: usize| {
        let mut to = vec![0f32; from.len()];
        for line in 0..lines {
            for i in 0..count as isize {
                let range = (-far).max(-i)..=far.min(count as isize - 1 - i);
                to[line * next + i as usize * step] = range.map(|d| from[line * next + (i + d) as usize * step] * weights[(d + far) as usize]).sum::<f32>() / all;
            }
        }
        to
    };
    let soft = blur(&blur(&letters, 1, w, h, w), w, h, w, 1);
    let down = (s.down * scale).round() as usize;
    for y in 0..h {
        for x in 0..w {
            let dark = if y >= down { soft[(y - down) * w + x] * s.shadow[3] } else { 0.0 };
            let p = &mut px[(y * w + x) * 4..][..4];
            let rest = (1.0 - p[3] as f32 / 255.0) * dark * 255.0;
            // Blue, green, red: the shadow has no colour, so the order does not matter.
            (0..3).for_each(|n| p[n] = (p[n] as f32 + rest * s.shadow[n]).round().min(255.0) as u8);
            p[3] = (p[3] as f32 + rest).round().min(255.0) as u8;
        }
    }
}

/// All notes of one corner below each other. Says also how much room for shadows is around them.
pub fn pile(notes: &[Note], theme: Theme, right: bool, scale: f32, widest: f32) -> Win<(Picture, i32)> {
    let room = reach(&style(theme), scale);
    let gap = (GAP * scale).round() as usize;
    let all = notes.iter().map(|n| draw(n, theme, right, scale, widest)).collect::<Win<Vec<_>>>()?;
    let w = all.iter().map(|p| p.w as usize).max().unwrap_or(1);
    let h = all.iter().map(|p| p.h as usize - 2 * room + gap).sum::<usize>().saturating_sub(gap) + 2 * room;
    let mut px = vec![0u8; w * h * 4];
    let mut top = 0;
    for p in &all {
        let left = if right { w - p.w as usize } else { 0 };
        for (y, line) in p.px.chunks_exact(p.w as usize * 4).enumerate() {
            let place = &mut px[((top + y) * w + left) * 4..][..line.len()];
            // The shadow of one note can reach into the next.
            for (to, from) in place.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                let rest = 255 - from[3] as u32;
                (0..4).for_each(|n| to[n] = (from[n] as u32 + (to[n] as u32 * rest + 127) / 255).min(255) as u8);
            }
        }
        top += p.h as usize - 2 * room + gap;
    }
    Ok((Picture { w: w as u32, h: h as u32, px }, room as i32))
}

const CORNERS: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

/// Where a pile stands on the screen: x and y of its left top corner, without the room for shadows.
fn place(corner: Corner, [x, y, w, h]: [i32; 4], (pw, ph): (i32, i32), scale: f32) -> (i32, i32) {
    let far = |v: f32| (v * scale).round() as i32;
    let left = if matches!(corner, Corner::TopLeft | Corner::BottomLeft) { x + far(SIDE) } else { x + w - far(SIDE) - pw };
    let top = if matches!(corner, Corner::TopLeft | Corner::TopRight) { y + far(TOP) } else { y + h - far(BOTTOM) - ph };
    (left, top)
}

/// Shows pictures with holes behind the icons, and Windows keeps them. The processor makes them, so a restart of the graphics driver does not
/// touch them.
pub struct Glass {
    card: Card,
    maker: IDCompositionDevice,
}

impl Glass {
    pub fn new() -> Win<Glass> {
        let card = Card::none()?;
        let maker = unsafe { DCompositionCreateDevice(&card.device.cast::<IDXGIDevice>()?)? };
        Ok(Glass { card, maker })
    }

    pub fn works(&self) -> bool {
        unsafe { self.maker.CheckDeviceState() }.is_ok_and(|yes| yes.as_bool())
    }
}

/// The window of one corner. It is larger than its picture, because a window and its picture cannot change their size in the same moment.
struct Pane {
    window: HWND,
    /// Where on the screens.
    at: [i32; 4],
    visual: IDCompositionVisual,
    _target: IDCompositionTarget,
}

impl Pane {
    fn new(desk: &Desk, glass: &Glass, at: [i32; 4]) -> Res<Pane> {
        let window = desk.window(at, true)?;
        let make = || unsafe {
            let target = glass.maker.CreateTargetForHwnd(window, true)?;
            let visual = glass.maker.CreateVisual()?;
            target.SetRoot(&visual)?;
            Win::Ok(Pane { window, at, visual, _target: target })
        };
        make().map_err(|e| {
            unsafe {
                let _ = DestroyWindow(window);
            }
            e.message()
        })
    }

    /// `x`, `y`: where on the screens the left top corner of the picture is.
    fn show(&self, glass: &Glass, p: &Picture, x: i32, y: i32) -> Win<()> {
        unsafe {
            let surface = glass.maker.CreateSurface(p.w, p.h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            // Windows may put many small ones into one texture and says where this one is.
            let mut at = POINT::default();
            let to: ID3D11Texture2D = surface.BeginDraw(None, &mut at)?;
            let place = D3D11_BOX { left: at.x as u32, top: at.y as u32, front: 0, right: at.x as u32 + p.w, bottom: at.y as u32 + p.h, back: 1 };
            glass.card.context.UpdateSubresource(&to, 0, Some(&place), p.px.as_ptr() as _, p.w * 4, 0);
            surface.EndDraw()?;
            self.visual.SetOffsetX2((x - self.at[0]) as f32)?;
            self.visual.SetOffsetY2((y - self.at[1]) as f32)?;
            self.visual.SetContent(&surface)?;
            glass.maker.Commit()
        }
    }
}

/// What decides how a corner looks.
#[derive(PartialEq)]
struct Look {
    notes: Vec<Note>,
    theme: Theme,
    at: [i32; 4],
    scale: f32,
}

/// The notes of one screen.
#[derive(Default)]
pub struct Notes {
    corners: [Option<(Pane, Look)>; 4],
}

impl Notes {
    /// Only what is different costs something.
    pub fn show(&mut self, desk: &Desk, glass: &Glass, notes: &[Note], theme: Theme, at: [i32; 4], scale: f32) -> Res<()> {
        for (corner, there) in CORNERS.into_iter().zip(&mut self.corners) {
            let mine: Vec<Note> = notes.iter().filter(|n| n.corner == corner && !n.text.is_empty()).cloned().collect();
            let look = Look { notes: mine, theme, at, scale };
            if there.as_ref().is_some_and(|t| t.1 == look) {
                continue;
            }
            if look.notes.is_empty() {
                end(there);
                continue;
            }
            let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
            let widest = at[2] as f32 * WIDEST;
            let (picture, room) = pile(&look.notes, theme, right, scale, widest).map_err(|e| e.message())?;
            let (w, h) = (picture.w as i32, picture.h as i32);
            let (x, y) = place(corner, at, (w - 2 * room, h - 2 * room), scale);
            let (x, y) = (x - room, y - room);
            // The clock grows from 9:59 to 10:00. There is room for the widest text from the start, or the clock could be gone for a moment
            // between two windows.
            let more = (widest as i32 + 2 * room - w).max(0);
            let fits = |[px, py, pw, ph]: [i32; 4]| px <= x && py <= y && px + pw >= x + w && py + ph >= y + h;
            if let Some((pane, old)) = there.as_mut().filter(|t| (t.1.at, t.1.scale) == (at, scale) && fits(t.0.at)) {
                pane.show(glass, &picture, x, y).map_err(|e| e.message())?;
                *old = look;
                continue;
            }
            // The old window goes when the new one is there.
            let new = Pane::new(desk, glass, [if right { x - more } else { x }, y, w + more, h])?;
            let shown = new.show(glass, &picture, x, y);
            attach::fade(new.window, 255);
            attach::appear(new.window);
            end(&mut there.replace((new, look)));
            shown.map_err(|e| e.message())?;
        }
        Ok(())
    }

    pub fn windows(&self) -> impl Iterator<Item = HWND> + '_ {
        self.places().map(|p| p.0)
    }

    /// Every window, and where on the screens it belongs.
    pub fn places(&self) -> impl Iterator<Item = (HWND, [i32; 4])> + '_ {
        self.corners.iter().flatten().map(|c| (c.0.window, c.0.at))
    }

    pub fn end(&mut self) {
        self.corners.iter_mut().for_each(end);
    }
}

fn end(there: &mut Option<(Pane, Look)>) {
    if let Some((pane, _)) = there.take() {
        unsafe {
            let _ = DestroyWindow(pane.window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_corner_keeps_its_distance_on_every_screen() {
        let tall = [2560, -304, 1080, 1920];
        assert_eq!(place(Corner::TopLeft, tall, (200, 90), 1.0), (2592, -276));
        assert_eq!(place(Corner::BottomRight, tall, (200, 90), 1.0), (2560 + 1080 - 32 - 200, -304 + 1920 - 76 - 90));
        assert_eq!(place(Corner::TopRight, [0, 0, 2560, 1440], (300, 120), 1.5), (2560 - 48 - 300, 42), "a screen at 150 %");
    }

    #[test]
    fn the_clock_gets_wider_without_a_new_window() {
        super::super::picture::com();
        let (desktop, glass) = (attach::ear().unwrap(), Glass::new().unwrap());
        let desk = Desk { parent: desktop, icons: windows::Win32::UI::WindowsAndMessaging::HWND_TOP };
        for (corner, scale) in [(Corner::TopLeft, 1.0), (Corner::BottomRight, 1.0), (Corner::TopRight, 2.0)] {
            let mut all = Notes::default();
            let mut show = |text: &str| {
                let clock = Note { text: text.into(), corner, size: 72.0, thin: true, opacity: 1.0 };
                all.show(&desk, &glass, &[clock], Theme::Light, [0, 0, 2560, 1440], scale).unwrap();
                all.windows().collect::<Vec<_>>()
            };
            assert_eq!(show("9:59"), show("10:00"), "between two windows the clock can be gone for a moment: {corner:?}");
        }
        let _ = unsafe { DestroyWindow(desktop) };
    }

    #[test]
    fn notes_stand_below_each_other_and_a_panel_is_larger_than_its_text() {
        super::super::picture::com();
        let note = |text: &str| Note { text: text.into(), corner: Corner::TopRight, size: 20.0, thin: false, opacity: 1.0 };
        let (one, room) = pile(&[note("10:42")], Theme::Light, true, 1.0, 900.0).unwrap();
        let (two, _) = pile(&[note("10:42"), note("Sunday")], Theme::Light, true, 1.0, 900.0).unwrap();
        assert_eq!(one.h as i32, 27 + 2 * room, "one line of 20 pixels is 27 high");
        assert_eq!(two.h as i32, 27 + 8 + 27 + 2 * room);
        let (panel, none) = pile(&[note("10:42")], Theme::Backed, true, 1.0, 900.0).unwrap();
        assert_eq!((panel.w as i32 - 2 * none, panel.h as i32 - 2 * none), (one.w as i32 - 2 * room + 28, 27 + 16));
        let (long, _) = pile(&[note(&"word ".repeat(40))], Theme::Light, true, 1.0, 400.0).unwrap();
        assert!(long.w <= 400 + 2 * room as u32 && long.h > 100, "it breaks into lines: {} x {}", long.w, long.h);
    }
}
