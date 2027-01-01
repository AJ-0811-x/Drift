//! Draws the items with Direct2D. All sizes in here are pixels of the real screen, and every edge lies on a whole one.
use crate::{
    lay::*,
    moves::Of,
    node::*,
    pics::Pics,
    text::{line, Words},
    tree::{kids, Item, What},
    ui::{Sheet, Ui},
};
use std::{collections::HashMap, mem::ManuallyDrop};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::{GetSysColor, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT},
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST},
        },
    },
};
use windows_numerics::{Matrix3x2, Vector2};

type Ink4 = D2D1_COLOR_F;

const fn rgb(c: u32) -> Ink4 {
    Ink4 { r: (c >> 16 & 255) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a: 1.0 }
}
const WHITE: Ink4 = rgb(0xffffff);
const BLACK: Ink4 = rgb(0);

fn clear(c: Ink4, a: f32) -> Ink4 {
    Ink4 { a: c.a * a, ..c }
}

/// From one colour to another. A clear one brings no colour of its own.
fn blend(a: Ink4, b: Ink4, t: f32) -> Ink4 {
    let alpha = a.a + (b.a - a.a) * t;
    let part = |x: f32, y: f32| (x * a.a * (1.0 - t) + y * b.a * t) / alpha.max(0.0001);
    Ink4 { r: part(a.r, b.r), g: part(a.g, b.g), b: part(a.b, b.b), a: alpha }
}

/// The colour of each role.
#[derive(Clone, Copy)]
pub(crate) struct Skin {
    side: Ink4,
    pub page: Ink4,
    card: Ink4,
    raised: Ink4,
    main: Ink4,
    second: Ink4,
    muted: Ink4,
    accent: Ink4,
    on_accent: Ink4,
    bad: Ink4,
    /// How strong the colour of the text is in a line, in the veil of the chosen row, and in the one under the mouse.
    line: f32,
    veil: f32,
    hover: f32,
    shadow: f32,
    /// A contrast theme: no veils, but lines around everything that can be pressed.
    plain: bool,
}

const DARK: Skin = Skin {
    side: rgb(0x0f0f10), page: rgb(0x141415), card: rgb(0x1b1b1d), raised: rgb(0x252528), main: rgb(0xededed), second: rgb(0xa1a1a6), muted: rgb(0x85858b),
    accent: rgb(0xf3dca4), on_accent: rgb(0x1d1a12), bad: rgb(0xff6b61), line: 0.08, veil: 0.09, hover: 0.05, shadow: 0.5, plain: false,
};
const LIGHT: Skin = Skin {
    side: rgb(0xf4f4f5), page: rgb(0xffffff), card: rgb(0xf4f4f5), raised: rgb(0xffffff), main: rgb(0x171717), second: rgb(0x525252), muted: rgb(0x6b6b70),
    accent: rgb(0x5b3a63), on_accent: rgb(0xffffff), bad: rgb(0xc3281c), line: 0.08, veil: 0.07, hover: 0.04, shadow: 0.22, plain: false,
};
/// On a picture everything is as in the dark, also in a light window.
const NIGHT: Skin = Skin { main: WHITE, second: rgb(0xd0d0d4), muted: rgb(0xb8b8bd), line: 0.12, veil: 0.16, hover: 0.12, ..DARK };

pub(crate) fn contrast() -> bool {
    let mut h = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, Some(&mut h as *mut _ as _), Default::default()).is_ok() && h.dwFlags.contains(HCF_HIGHCONTRASTON) }
}

impl Skin {
    pub fn of(colours: Colours) -> Skin {
        match colours {
            Colours::Dark => DARK,
            Colours::Light => LIGHT,
            Colours::Contrast => {
                let c = |n| { let c = unsafe { GetSysColor(n) }; rgb((c & 255) << 16 | c & 0xff00 | c >> 16 & 255) };
                // Without a contrast theme, for the pictures of a test, the colours of "Aquatic".
                let [ground, text, high, on_high] = if contrast() {
                    [c(COLOR_WINDOW), c(COLOR_WINDOWTEXT), c(COLOR_HIGHLIGHT), c(COLOR_HIGHLIGHTTEXT)]
                } else {
                    [rgb(0x202020), WHITE, rgb(0x8ee3f0), rgb(0x263b50)]
                };
                Skin {
                    side: ground, page: ground, card: ground, raised: ground, main: text, second: text, muted: text, accent: high, on_accent: on_high, bad: text,
                    line: 1.0, veil: 0.0, hover: 0.0, shadow: 0.0, plain: true,
                }
            }
        }
    }

    fn fill(&self, f: Fill) -> Ink4 {
        match f {
            Fill::None | Fill::Shade => clear(self.main, 0.0),
            Fill::Page => self.page,
            Fill::Side => self.side,
            Fill::Card => self.card,
            Fill::Raised => self.raised,
            Fill::Veil => clear(self.main, self.veil),
            Fill::Accent => self.accent,
            Fill::Dark => if self.plain { self.page } else { clear(BLACK, 0.55) },
            Fill::Light => if self.plain { self.page } else { clear(WHITE, 0.3) },
        }
    }

    fn ink(&self, i: Ink) -> Ink4 {
        match i {
            Ink::Main => self.main,
            Ink::Second => self.second,
            Ink::Muted => self.muted,
            Ink::Accent => self.accent,
            Ink::OnAccent => self.on_accent,
            Ink::Bad => self.bad,
            Ink::White => if self.plain { self.main } else { WHITE },
            Ink::WhiteSoft => if self.plain { self.main } else { clear(WHITE, 0.76) },
        }
    }
}

/// The graphics card, and what is made only once for it.
pub(crate) struct Gpu {
    pub d3d: ID3D11Device,
    /// There when the card uses the memory of the computer, and a texture can be written directly.
    direct: Option<(ID3D11Device3, ID3D11DeviceContext)>,
    pub dc: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    brush: ID2D1SolidColorBrush,
    photo: ID2D1BitmapBrush1,
    /// From clear to dark, and the other way round.
    shades: [ID2D1LinearGradientBrush; 2],
    shadows: HashMap<u32, ID2D1Bitmap1>,
}

pub(crate) fn plain_format() -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_NONE, colorContext: ManuallyDrop::new(None),
    }
}

impl Gpu {
    pub fn new() -> Result<Gpu> {
        unsafe {
            // The small graphics card of a laptop is enough for this, and the large one may sleep.
            let adapter: Option<IDXGIAdapter> = CreateDXGIFactory2::<IDXGIFactory6>(Default::default()).and_then(|f| f.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)).ok();
            let make = |adapter: Option<&IDXGIAdapter>, kind, extra| {
                let mut d = None;
                // Without the last one the driver of Intel starts threads of its own, and those need 19 MB.
                let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS | extra;
                D3D11CreateDevice(adapter, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d), None, None).map(|_| d.unwrap())
            };
            let d3d = make(adapter.as_ref(), D3D_DRIVER_TYPE_UNKNOWN, D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
                .or_else(|_| make(None, D3D_DRIVER_TYPE_HARDWARE, Default::default()))
                .or_else(|_| make(None, D3D_DRIVER_TYPE_WARP, Default::default()))?;
            let _ = d3d.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true); // a film also uses it, on its own thread
            let mut can = D3D11_FEATURE_DATA_D3D11_OPTIONS2::default();
            let _ = d3d.CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS2, &mut can as *mut _ as _, size_of_val(&can) as u32);
            let direct = if can.MapOnDefaultTextures.as_bool() { d3d.cast().ok().zip(d3d.GetImmediateContext().ok()) } else { None };
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = dc.CreateSolidColorBrush(&BLACK, None)?;
            let photo = dc.CreateBitmapBrush(
                None, Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR }), None,
            )?;
            // Soft at both ends, or an edge can be seen where it starts.
            let shade = |strong: f32, turned: bool| {
                let stops: Vec<_> = [(0.0, 0.0), (0.25, 0.10), (0.5, 0.36), (0.75, 0.74), (1.0, 1.0)].into_iter()
                    .map(|(at, a)| D2D1_GRADIENT_STOP { position: if turned { 1.0 - at } else { at }, color: clear(BLACK, a * strong) }).collect();
                let stops = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2::zero(), endPoint: Vector2 { X: 0.0, Y: 1.0 } }, None, &stops)
            };
            let shades = [shade(0.72, false)?, shade(0.45, true)?];
            Ok(Gpu { d3d, direct, dc, factory, brush, photo, shades, shadows: HashMap::new() })
        }
    }

    pub fn bitmap(&self, w: u32, h: u32, px: Option<&[u8]>, options: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
        let how = D2D1_BITMAP_PROPERTIES1 { bitmapOptions: options, ..plain_format() };
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, px.map(|p| p.as_ptr() as _), w * 4, &how) }
    }

    /// The same for a picture of a page. The usual way leaves a second copy of it in the memory of the driver.
    pub fn picture(&self, w: u32, h: u32, px: &[u8]) -> Result<ID2D1Bitmap1> {
        let direct = |(device, cx): &(ID3D11Device3, ID3D11DeviceContext)| -> Result<ID2D1Bitmap1> {
            let how = D3D11_TEXTURE2D_DESC {
                Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, MiscFlags: 0,
            };
            unsafe {
                let mut t = None;
                self.d3d.CreateTexture2D(&how, None, Some(&mut t))?;
                let t = t.unwrap();
                cx.Map(&t, 0, D3D11_MAP_WRITE, 0, None)?;
                device.WriteToSubresource(&t, 0, None, px.as_ptr() as _, w * 4, 0);
                cx.Unmap(&t, 0);
                self.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>()?, Some(&plain_format()))
            }
        };
        match self.direct.as_ref().map(direct) {
            Some(Ok(b)) => Ok(b),
            _ => self.bitmap(w, h, Some(px), D2D1_BITMAP_OPTIONS_NONE),
        }
    }

    /// A texture of a film, to paint with it. Nothing is copied.
    pub fn wrap(&self, t: &ID3D11Texture2D) -> Result<ID2D1Bitmap1> {
        let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { alphaMode: D2D1_ALPHA_MODE_IGNORE, ..plain_format().pixelFormat }, ..plain_format() };
        unsafe { self.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>()?, Some(&how)) }
    }

    fn paint(&self, c: Ink4) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }
}

fn frect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    D2D1_ROUNDED_RECT { rect: frect(r), radiusX: radius, radiusY: radius }
}

/// What the parents of an item decide about it.
#[derive(Clone, Copy)]
struct At {
    /// How far it is moved: scrolled, or on its way to a new place.
    x: f32,
    y: f32,
    /// 0 to 1.
    seen: f32,
    clip: Rect,
    /// The nearest box around it that cuts at its round corners.
    round: (Rect, f32),
    /// On a picture.
    night: bool,
    /// There is already a picture behind it.
    bare: bool,
    /// The colour behind it, when that is one colour.
    ground: Option<Ink4>,
    /// The number of the last picture that covers the window.
    top: Option<usize>,
    /// A picture on its way out of its card: its box now, its round corners, and how much of the other things can be seen.
    grow: Option<(Rect, f32, f32)>,
}

pub(crate) struct Paint<'a> {
    pub gpu: &'a mut Gpu,
    pub pics: &'a mut Pics,
    pub ui: &'a Ui,
    pub skin: Skin,
}

impl Paint<'_> {
    fn px(&self, v: f32) -> f32 {
        self.ui.px(v)
    }

    pub fn all(&mut self) {
        let ui = self.ui;
        self.pics.begin();
        self.ahead();
        unsafe {
            self.gpu.dc.Clear(Some(&self.skin.page));
        }
        let last = ui.sheets.len();
        // Behind a picture that covers the window nothing has to be painted: a film would do that for each of its pictures.
        let covers = |s: &Sheet| ui.moves.now(s.key, Of::Sheet, 1.0, ui.now) >= 1.0 && self.top(&ui.items, s).is_some();
        let first = (1..last).rev().find(|n| covers(&ui.sheets[*n])).unwrap_or(0);
        for n in first..last {
            self.sheet(&ui.items, &ui.sheets[n], n > 0, 1.0);
            // What goes away does so at the height where it was.
            for g in ui.ghosts.iter().filter(|g| g.place.min(last) == n + 1) {
                self.sheet(&g.items, &g.sheet, true, 0.0);
            }
        }
        self.corner();
        self.hint();
    }

    /// Reads the pictures of the next rows already, so that they are there when somebody scrolls on.
    fn ahead(&mut self) {
        let (ui, more) = (self.ui, self.px(400.0));
        let near = ui.whole().inset(-more);
        if self.pics.at_once {
            return;
        }
        // The last one that is asked for is read first, and that is the first one that can be seen.
        let (mut seen, mut later) = (vec![], vec![]);
        for (i, item) in ui.items.iter().enumerate() {
            if let What::Picture(p) = &item.what {
                let r = ui.shown(i);
                if !r.cut(near).empty() {
                    if r.cut(ui.whole()).empty() { &mut later } else { &mut seen }.push((p, item.rect));
                }
            }
        }
        for (p, r) in later.into_iter().chain(seen.into_iter().rev()) {
            let _ = self.pics.get(self.gpu, &p.still, (r.w as u32, r.h as u32), ui.now);
        }
    }

    /// The last picture of a layer that is as large as the window.
    fn top(&self, items: &[Item], s: &Sheet) -> Option<usize> {
        (s.items.0..s.items.1).rev().find(|i| items[*i].rect == self.ui.whole() && matches!(items[*i].what, What::Picture(_)))
    }

    /// The page, or a layer that may be on its way in or out. `end`: 1 when it stays.
    fn sheet(&mut self, items: &[Item], s: &Sheet, above: bool, end: f32) {
        let (ui, whole) = (self.ui, self.ui.whole());
        let (from, to) = s.items;
        let t = ui.moves.now(s.key, Of::Sheet, end, ui.now);
        let covers = items[from].rect == whole;
        let top = self.top(items, s);
        let mut at = At { x: 0.0, y: 0.0, seen: 1.0, clip: whole, round: (Rect::default(), 0.0), night: above && matches!(s.place, Place::Fill), bare: false, ground: None, top, grow: None };
        if s.modal && !covers || above && t < 1.0 && !s.from.is_empty() {
            self.fill(whole, 0.0, clear(BLACK, 0.5 * t));
        }
        if t >= 1.0 {
            return self.item(&items[..to], from, at);
        }
        if let Some(card) = ui.find(&s.from).filter(|_| covers && !s.from.is_empty() && !ui.moves.calm) {
            let (c, on) = (ui.shown(card), |a: f32, b: f32| a + (b - a) * t);
            let r = Rect::new(on(c.x, 0.0), on(c.y, 0.0), on(c.w, whole.w), on(c.h, whole.h));
            at.grow = Some((r, on(ui.items[card].look.radius * ui.scale, 0.0), ((t - 0.7) / 0.3).clamp(0.0, 1.0)));
            return self.item(&items[..to], from, at);
        }
        if !covers && !ui.moves.calm {
            at.y = 4.0 * ui.scale * (1.0 - t);
        }
        // Each thing fades by itself. A layer for all of them together needs 10 MB, and in a tenth of a second nobody sees the difference.
        at.seen = t.clamp(0.0, 1.0);
        self.item(&items[..to], from, at);
    }

    /// The three buttons of Windows.
    fn corner(&mut self) {
        let ui = self.ui;
        let covered = ui.sheets.iter().skip(1).any(|s| matches!(s.place, Place::Fill));
        for (n, glyph) in ['\u{e921}', if ui.large { '\u{e923}' } else { '\u{e922}' }, '\u{e8bb}'].into_iter().enumerate() {
            let (r, mut ink) = (ui.corner_box(n), if covered && !self.skin.plain { WHITE } else { self.skin.main });
            match ui.corner {
                Some((over, down)) if over == n => {
                    let (ground, on) = if self.skin.plain { (self.skin.accent, self.skin.on_accent) } else if n == 2 { (rgb(0xc42b1c), WHITE) } else { (clear(ink, 0.10), ink) };
                    self.fill(r, 0.0, clear(ground, if down { 0.7 } else { 1.0 }));
                    ink = on;
                }
                _ if !ui.front => ink = clear(ink, 0.45),
                _ => {}
            }
            self.sign(glyph, 10.0, r, ink);
        }
    }

    /// The short explanation of the thing under the mouse.
    fn hint(&mut self) {
        let ui = self.ui;
        let Some((text, by)) = &ui.tip else { return };
        let (whole, edge, most, seen) = (ui.whole(), self.px(8.0), self.px(320.0), ui.moves.now(1, Of::Sheet, 1.0, ui.now));
        let words = ui.fonts.words(text, Style::Small, ui.scale, most, 0, false);
        let (w, h) = (words.w.min(most) + 2.0 * self.px(10.0), words.lines as f32 * line(Style::Small, ui.scale) + 2.0 * self.px(6.0));
        let below = by.bottom() + edge;
        let y = if below + h + edge <= whole.h { below } else { (by.y - edge - h).max(0.0) };
        let r = Rect::new((by.middle().0 - w / 2.0).round().min(whole.w - edge - w).max(edge), y, w, h);
        let (radius, skin) = (self.px(8.0), self.skin);
        if skin.shadow > 0.0 {
            self.shadow(r, radius, 0.7 * skin.shadow * seen);
        }
        self.fill(r, radius, clear(skin.raised, seen));
        self.edge(r, radius, 1.0, clear(skin.main, skin.line * seen));
        self.words(&words, r.x + self.px(10.0), r.y + self.px(6.0), clear(skin.main, seen));
    }

    fn item(&mut self, items: &[Item], i: usize, mut at: At) {
        let (ui, item, scale) = (self.ui, &items[i], self.ui.scale);
        if item.shy {
            let around = items[item.parent].id;
            at.seen *= ui.over(around).max(ui.held(around));
        }
        at.seen *= ui.moves.now(item.id, Of::Shown, 1.0, ui.now);
        if item.disabled && (item.parent == i || !items[item.parent].disabled) {
            at.seen *= if self.skin.plain { 0.65 } else { 0.4 };
        }
        at.x += ui.moves.now(item.id, Of::X, 0.0, ui.now).round();
        at.y += ui.moves.now(item.id, Of::Y, 0.0, ui.now).round();
        let mut r = item.rect.moved(at.x, at.y);
        if let Some((now, _, others)) = at.grow {
            if item.rect == ui.whole() {
                r = now;
            } else {
                (at.seen, at.grow) = (at.seen * others, None);
            }
        }
        if at.seen < 0.004 || r.inset(-self.px(8.0)).cut(at.clip).empty() {
            return;
        }
        let mut radius = item.look.radius * scale;
        if r == at.round.0 {
            radius = radius.max(at.round.1);
        }
        if let Some((_, corner, _)) = at.grow {
            radius = corner;
        }
        let look = item.look;
        // From the look in the view before to this one.
        let ((was, was_ink), soft) = ui.looks.get(&item.id).map_or(((look, None), 1.0), |w| (*w, ui.moves.now(item.id, Of::Look, 1.0, ui.now)));
        let skin = if at.night { NIGHT } else { self.skin };
        let skin = if self.skin.plain { self.skin } else { skin };
        if look.shadow && skin.shadow > 0.0 {
            self.shadow(r, radius, skin.shadow * at.seen);
        }
        if look.fill == Fill::Shade {
            self.shade(0, r, radius, at.seen);
        } else {
            self.fill(r, radius, clear(blend(skin.fill(was.fill), skin.fill(look.fill), soft), at.seen));
        }
        let over = ui.over(item.id);
        if look.hover != Fill::None && over > 0.0 && item.press && !item.disabled {
            let c = if look.hover == Fill::Veil { clear(skin.main, skin.hover * (1.0 + 0.8 * ui.down(item.id))) } else { skin.fill(look.hover) };
            self.fill(r, radius, clear(c, over * at.seen));
        }
        // A contrast theme has no veils: the chosen row and the one under the mouse get a line.
        if skin.plain && item.press && (look.fill == Fill::Veil || look.hover != Fill::None && over > 0.5) {
            self.edge(r, radius, self.px(2.0), clear(skin.accent, at.seen));
        }
        // And its cards look like the page: a thin line shows where they are.
        if skin.plain && look.fill == Fill::Card {
            self.edge(r, radius, self.px(1.0), clear(skin.main, at.seen));
        }
        at.night |= look.fill == Fill::Dark;
        at.ground = match look.fill {
            Fill::None | Fill::Veil => at.ground,
            Fill::Page | Fill::Side | Fill::Card | Fill::Raised => Some(skin.fill(look.fill)),
            _ => None,
        };
        let ink = |new: Ink| was_ink.map_or(skin.ink(new), |old| blend(skin.ink(old), skin.ink(new), soft));
        self.kind(item, r, radius, &skin, at, &ink);
        if at.top == Some(i) {
            // So that the buttons of Windows can be read on a bright sky.
            self.shade(1, Rect::new(r.x, r.y, r.w, self.px(96.0).min(r.h)), 0.0, at.seen);
        }

        // Its kids, cut where they do not fit, and at its round corners.
        let mut inside = At { clip: r.cut(at.clip), bare: false, ..at };
        if look.clip && radius > 0.0 {
            inside.round = (r, radius);
        }
        if item.what == What::Scroll {
            inside.y -= ui.scroll(item.id);
        }
        let all: Vec<usize> = kids(items, i).collect();
        let over_edge = |k: &usize| { let k = items[*k].rect; k.x < item.rect.x || k.y < item.rect.y || k.right() > item.rect.right() || k.bottom() > item.rect.bottom() };
        let cut = item.what == What::Scroll || all.iter().any(over_edge);
        let mask = look.clip && radius > 0.0 && (i + 1..=i + item.below).any(|k| pokes(&items[k], item.rect, radius, scale));
        unsafe {
            if mask {
                let shape: Option<ID2D1Geometry> = self.gpu.factory.CreateRoundedRectangleGeometry(&rounded(r, radius)).and_then(|g| g.cast()).ok();
                let how = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: frect(r), geometricMask: ManuallyDrop::new(shape), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, maskTransform: Matrix3x2::identity(),
                    opacity: 1.0, opacityBrush: ManuallyDrop::new(None), layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                self.gpu.dc.PushLayer(&how, None);
                drop(ManuallyDrop::into_inner(how.geometricMask));
            } else if cut {
                self.gpu.dc.PushAxisAlignedClip(&frect(r), D2D1_ANTIALIAS_MODE_ALIASED);
            } else {
                inside.clip = at.clip;
            }
        }
        for k in all {
            self.item(items, k, inside);
            if item.what == What::Pile && matches!(items[k].what, What::Picture(_)) {
                (inside.bare, inside.ground) = (true, None);
            }
        }
        // What is scrolled away ends softly, and not as if it was cut off.
        let away = if item.what == What::Scroll { ui.scroll(item.id) } else { 0.0 };
        if let Some(ground) = at.ground.filter(|_| away > 0.0 && !skin.plain) {
            let high = self.px(12.0);
            for n in 0..high as u32 {
                let part = 1.0 - (n as f32 + 0.5) / high;
                self.fill(Rect::new(r.x, r.y + n as f32, r.w, 1.0), 0.0, clear(ground, part * (away / high).min(1.0) * at.seen));
            }
        }
        unsafe {
            if mask {
                self.gpu.dc.PopLayer();
            } else if cut {
                self.gpu.dc.PopAxisAlignedClip();
            }
        }

        if item.what == What::Scroll && items.as_ptr() == ui.items.as_ptr() {
            let strong = ui.bar(i);
            if let Some(t) = ui.thumb(i).filter(|_| strong > 0.0) {
                self.fill(t, t.w / 2.0, clear(skin.main, strong * if ui.at_bar(i) { 0.5 } else { 0.32 }));
            }
        }
        if look.line {
            self.edge(r, radius, 1.0, clear(skin.main, skin.line * at.seen));
        }
        if look.frame {
            self.edge(r, radius, (1.5 * scale).round().max(1.0), clear(skin.ink(Ink::White), 0.85 * at.seen));
        }
        // Around it, with a little space, so that it does not cover the picture.
        let part = |on: bool| on as u8 as f32;
        let ring = part(was.ring) + (part(look.ring) - part(was.ring)) * soft;
        let gap = if at.night { 0.0 } else { self.px(2.0) };
        if ring > 0.0 {
            self.edge(r.inset(-gap - self.px(2.0)), radius + gap + self.px(2.0), self.px(2.0), clear(skin.accent, ring * at.seen));
        }
        if ui.seen && ui.focus == Some(item.id) {
            let gap = self.px(2.0) + if ring > 0.0 { gap + self.px(2.0) } else { 0.0 };
            let radius = if radius > 0.0 { radius } else { 8.0 * scale };
            self.edge(r.inset(-gap - self.px(2.0)), radius + gap + self.px(2.0), self.px(2.0), clear(skin.accent, at.seen));
        }
    }

    /// What the item itself shows.
    fn kind(&mut self, item: &Item, r: Rect, radius: f32, skin: &Skin, at: At, soft: &dyn Fn(Ink) -> Ink4) {
        let (ui, scale) = (self.ui, self.ui.scale);
        let (over, down) = (ui.over(item.id), ui.down(item.id));
        let corner = if radius > 0.0 { radius } else { 8.0 * scale };
        let dim = |c: Ink4| clear(c, at.seen);
        let value = |end: f32| ui.moves.now(item.id, Of::Value, end, ui.now);
        // A contrast theme has no veils: what can be pressed has a line, and a thicker one under the mouse.
        let frame = |me: &mut Self, r: Rect, radius: f32| {
            if skin.plain {
                me.edge(r, radius, if over > 0.5 { me.px(2.0) } else { 1.0 }, dim(if over > 0.5 { skin.accent } else { skin.main }));
            }
        };
        let pad = item.lay.pad.map(|p| self.px(p));
        let inner = Rect::new(r.x + pad[0], r.y + pad[1], (r.w - pad[0] - pad[2]).max(0.0), (r.h - pad[1] - pad[3]).max(0.0));
        match &item.what {
            What::Text { text, style, ink, lines, centre } => {
                let r = inner;
                let words = ui.fonts.words(text, *style, scale, r.w, *lines, *centre);
                let x = if *centre && words.w <= r.w && words.lines == 1 { ((r.w - words.w) / 2.0).round() } else { 0.0 };
                // One line stands in the middle of its box, more of them start at the top.
                let high = words.lines as f32 * line(*style, scale);
                let y = if words.lines == 1 && r.h > high { ((r.h - high) / 2.0).round() } else { 0.0 };
                self.words(&words, r.x + x, r.y + y, dim(soft(*ink)));
            }
            What::Icon { glyph, size, ink } => self.sign(*glyph, *size, inner, dim(soft(*ink))),
            What::Picture(p) => {
                if !p.still.is_empty() || !p.film.is_empty() {
                    self.picture(p, item, r, radius, skin, at);
                }
            }
            What::Button { text, icon, how } => {
                let round = if *how == How::OnPicture { r.h / 2.0 } else { corner };
                let chosen: f32 = if item.on { 1.0 } else { 0.0 };
                let veil = |a: f32| clear(skin.main, if skin.plain { 0.0 } else { a });
                let step = 0.04 * over + 0.04 * down;
                let (ground, ink) = match how {
                    How::Main => (blend(skin.accent, skin.on_accent, 0.10 * over + 0.08 * down), skin.on_accent),
                    How::Normal => (veil(skin.veil + step), skin.main),
                    How::Quiet => (veil(skin.veil * chosen.max(over) + 0.04 * down), blend(skin.second, skin.main, over.max(chosen))),
                    How::Danger if skin.plain => (veil(0.0), skin.main),
                    How::Danger => (clear(skin.bad, 0.14 + 1.5 * step), skin.bad),
                    How::OnPicture if skin.plain => (skin.page, skin.main),
                    How::OnPicture => (blend(clear(BLACK, 0.55), clear(rgb(0x3a3a3c), 0.8), 0.7 * over + 0.3 * down), WHITE),
                };
                self.fill(r, round, dim(ground));
                if *how != How::Main && (*how != How::Quiet || over > 0.0) {
                    frame(self, r, round);
                }
                let style = if *how == How::Main { Style::Strong } else { Style::Body };
                let size = if text.is_empty() { SIGN } else { SMALL_SIGN };
                let sign = icon.map_or(0.0, |_| self.px(size) + if text.is_empty() { 0.0 } else { self.px(GAP) });
                let words = ui.fonts.words(text, style, scale, (r.w - sign - 2.0 * self.px(8.0)).max(0.0), 1, false);
                let wide = words.w.min(r.w - sign);
                let x = r.x + ((r.w - sign - wide) / 2.0).round();
                if let Some(glyph) = icon {
                    self.sign(*glyph, size, Rect::new(x, r.y, self.px(size), r.h), dim(ink));
                }
                if !text.is_empty() {
                    let high = line(style, scale);
                    self.words(&words, x + sign, r.y + ((r.h - high) / 2.0).round(), dim(ink));
                }
            }
            What::Switch(on) => {
                let on = value(*on as u8 as f32);
                let r = r.centred(self.px(SWITCH.0), self.px(SWITCH.1));
                let off = if skin.plain { skin.page } else { clear(skin.main, skin.veil + 0.04 * over) };
                self.fill(r, r.h / 2.0, dim(blend(off, skin.accent, on)));
                if on < 1.0 || skin.plain {
                    self.edge(r, r.h / 2.0, 1.0, dim(clear(skin.main, skin.line * if skin.plain { 1.0 } else { 1.0 - on })));
                }
                let (gap, size) = (self.px(3.0), r.h - 2.0 * self.px(3.0));
                let x = r.x + gap + (r.w - 2.0 * gap - size) * on;
                self.fill(Rect::new(x, r.y + gap, size, size), size / 2.0, dim(blend(blend(skin.second, skin.main, over), skin.on_accent, on)));
            }
            What::Slider(v) => {
                let v = value(*v);
                let (knob, high) = (self.px(16.0), self.px(4.0));
                let track = Rect::new(r.x, r.y + ((r.h - high) / 2.0).round(), r.w, high);
                self.fill(track, high / 2.0, dim(clear(skin.main, if skin.plain { 0.35 } else { 0.16 })));
                let x = r.x + (r.w - knob) * v;
                self.fill(Rect { w: x - r.x + knob / 2.0, ..track }, high / 2.0, dim(skin.main));
                let size = knob * (1.0 + 0.12 * over.max(down));
                self.fill(Rect::new(x - (size - knob) / 2.0, r.y + (r.h - size) / 2.0, size, size), size / 2.0, dim(skin.main));
            }
            What::Select { all, at: chosen } => {
                self.fill(r, corner, dim(clear(skin.main, if skin.plain { 0.0 } else { skin.veil + 0.04 * over + 0.04 * down })));
                frame(self, r, corner);
                let (inset, sign) = (self.px(INSET), self.px(CHEVRON));
                self.sign('\u{e70d}', CHEVRON, Rect::new(r.right() - inset - sign, r.y, sign, r.h), dim(skin.second));
                if let Some(text) = all.get(*chosen) {
                    let words = ui.fonts.words(text, Style::Body, scale, (r.w - 2.0 * inset - sign - self.px(GAP)).max(0.0), 1, false);
                    self.words(&words, r.x + inset, r.y + ((r.h - line(Style::Body, scale)) / 2.0).round(), dim(skin.main));
                }
            }
            What::Choice { all, at: chosen } if !all.is_empty() => {
                let card = if skin.plain { skin.page } else if at.night { clear(BLACK, 0.3) } else { skin.card };
                self.fill(r, corner, dim(card));
                self.edge(r, corner, 1.0, dim(clear(skin.main, skin.line)));
                let inner = r.inset(self.px(2.0));
                let part = |n: f32| (inner.w * n / all.len() as f32).round();
                let here = value(*chosen as f32);
                let pill = Rect::new(inner.x + part(here), inner.y, part(here + 1.0) - part(here), inner.h);
                self.fill(pill, corner - self.px(2.0), dim(if skin.plain { skin.accent } else { clear(skin.main, skin.veil + 0.02) }));
                for (n, text) in all.iter().enumerate() {
                    let r = Rect::new(inner.x + part(n as f32), inner.y, part(n as f32 + 1.0) - part(n as f32), inner.h);
                    let near = (1.0 - (here - n as f32).abs()).clamp(0.0, 1.0);
                    let ink = if skin.plain { blend(skin.main, skin.on_accent, near) } else { blend(skin.second, skin.main, near) };
                    let words = ui.fonts.words(text, Style::Body, scale, r.w - self.px(4.0), 1, false);
                    self.words(&words, r.x + ((r.w - words.w.min(r.w)) / 2.0).round(), r.y + ((r.h - line(Style::Body, scale)) / 2.0).round(), dim(ink));
                }
            }
            What::Field { text, hint, icon, secret } => {
                self.fill(r, corner, dim(clear(skin.main, if skin.plain { 0.0 } else { skin.veil - 0.02 + 0.02 * over })));
                frame(self, r, corner);
                if let Some(glyph) = icon {
                    self.sign(*glyph, SMALL_SIGN, Rect::new(r.x + self.px(INSET), r.y, self.px(SMALL_SIGN), r.h), dim(skin.second));
                }
                let b = ui.letters_box(item, r);
                let edit = ui.edit.as_ref().filter(|_| ui.focus == Some(item.id));
                if edit.is_some() && !ui.seen {
                    self.edge(r, corner, self.px(1.0).max(1.0), dim(clear(skin.accent, 0.7)));
                }
                match edit.and_then(|e| Some((e, ui.letters_of(item, e)?))) {
                    Some((e, letters)) if !e.text.is_empty() => unsafe {
                        self.gpu.dc.PushAxisAlignedClip(&frect(Rect { w: b.w + self.px(1.0), ..b }), D2D1_ANTIALIAS_MODE_ALIASED);
                        let x = |place: usize| b.x - e.x + crate::text::at(&letters, place).round();
                        let (from, to) = (x(e.chosen().start), x(e.chosen().end));
                        self.fill(Rect::new(from, b.y, to - from, b.h), self.px(3.0), dim(clear(skin.accent, 0.32)));
                        self.gpu.dc.DrawTextLayout(Vector2 { X: b.x - e.x, Y: b.y }, &letters, self.gpu.paint(dim(skin.main)), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                        self.gpu.dc.PopAxisAlignedClip();
                    },
                    _ => {
                        let shown = if text.is_empty() { hint.clone() } else if *secret { "●".repeat(text.chars().count()) } else { text.clone() };
                        let words = ui.fonts.words(&shown, Style::Body, scale, b.w, 1, false);
                        self.words(&words, b.x, b.y, dim(if text.is_empty() { skin.second } else { skin.main }));
                    }
                }
                if let Some(caret) = ui.caret_box().filter(|_| edit.is_some_and(|e| e.chosen().is_empty()) && ui.front && ui.caret_on()) {
                    self.fill(caret, 0.0, dim(skin.main));
                }
            }
            What::Bar(v) => {
                let track = if skin.plain { 0.35 } else { 0.16 };
                self.fill(r, r.h / 2.0, dim(clear(skin.main, track)));
                let done = match v {
                    Some(v) => Rect { w: (r.w * value(*v)).round(), ..r },
                    None => {
                        // A third of it, that goes from one end to the other.
                        let t = (ui.now / 1400.0).fract() as f32;
                        let x = r.x - r.w / 3.0 + r.w * 4.0 / 3.0 * t * t * (3.0 - 2.0 * t);
                        Rect { x, w: r.w / 3.0, ..r }.cut(r)
                    }
                };
                self.fill(done, r.h / 2.0, dim(skin.main));
            }
            What::Ring(v) => {
                let r = r.centred(r.w.min(r.h), r.w.min(r.h));
                let wide = (r.w / 9.0).round().max(1.0);
                self.edge(r, r.w / 2.0, wide, dim(clear(skin.main, if skin.plain { 0.35 } else { 0.16 })));
                let (from, part) = match v {
                    Some(v) => (0.0, value(*v)),
                    None => ((ui.now / 1000.0).fract() as f32, 0.28),
                };
                self.arc(r.inset(wide / 2.0), from, part, wide, dim(skin.main));
            }
            _ => {}
        }
    }

    fn fill(&self, r: Rect, radius: f32, c: Ink4) {
        if r.empty() || c.a <= 0.0 {
            return;
        }
        let brush = self.gpu.paint(c);
        unsafe {
            if radius > 0.0 { self.gpu.dc.FillRoundedRectangle(&rounded(r, radius), brush) } else { self.gpu.dc.FillRectangle(&frect(r), brush) }
        }
    }

    /// A line just inside the edge of a box.
    fn edge(&self, r: Rect, radius: f32, wide: f32, c: Ink4) {
        let half = wide / 2.0;
        if !r.empty() && c.a > 0.0 {
            unsafe { self.gpu.dc.DrawRoundedRectangle(&rounded(r.inset(half), (radius - half).max(0.0)), self.gpu.paint(c), wide, None) };
        }
    }

    fn words(&self, words: &Words, x: f32, y: f32, c: Ink4) {
        unsafe { self.gpu.dc.DrawTextLayout(Vector2 { X: x, Y: y }, &words.layout, self.gpu.paint(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }

    /// An icon in the middle of a box.
    fn sign(&self, glyph: char, size: f32, r: Rect, c: Ink4) {
        let size = self.px(size);
        let at = r.centred(size, size);
        self.words(&self.ui.fonts.sign(glyph, size), at.x, at.y, c);
    }

    fn shade(&self, which: usize, r: Rect, radius: f32, seen: f32) {
        let brush = &self.gpu.shades[which];
        unsafe {
            brush.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: r.h, M31: r.x, M32: r.y });
            brush.SetOpacity(seen);
            if radius > 0.0 { self.gpu.dc.FillRoundedRectangle(&rounded(r, radius), brush) } else { self.gpu.dc.FillRectangle(&frect(r), brush) }
        }
    }

    /// Part of a circle, from the top and to the right. Both numbers go from 0 to 1.
    fn arc(&self, r: Rect, from: f32, part: f32, wide: f32, c: Ink4) {
        if part <= 0.0 {
            return;
        }
        let ((x, y), radius) = (r.middle(), r.w / 2.0);
        let point = |turn: f32| { let (s, c) = (turn * std::f32::consts::TAU).sin_cos(); Vector2 { X: x + radius * s, Y: y - radius * c } };
        let draw = || -> Result<()> {
            unsafe {
                let path = self.gpu.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(point(from), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: point(from + part.min(0.9999)), size: D2D_SIZE_F { width: radius, height: radius }, rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: if part > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.gpu.dc.DrawGeometry(&path, self.gpu.paint(c), wide, None);
            }
            Ok(())
        };
        let _ = draw();
    }

    /// A soft shadow a little below the box, made once for each radius and put together from nine pieces.
    fn shadow(&mut self, r: Rect, radius: f32, strong: f32) {
        let soft = (14.0 * self.ui.scale).round(); // sigma
        let radius = radius.round().max(1.0);
        let reach = 3.0 * soft;
        let side = reach + radius.max(soft) + reach; // one corner: outside, and as far inside as it still changes
        let key = radius as u32 ^ (soft as u32) << 16;
        if !self.gpu.shadows.contains_key(&key) {
            let n = side as usize * 2 + 2;
            let half = n as f32 / 2.0 - reach;
            let mut px = vec![0u8; n * n * 4];
            let at = |v: usize| v as f32 + 0.5 - n as f32 / 2.0;
            for (y, x) in (0..n / 2).flat_map(|y| (0..=y).map(move |x| (y, x))) {
                let v = (soft_box(at(x), at(y), half, radius, soft) * 255.0 + 0.5) as u8;
                // It is the same in all eight parts.
                for (x, y) in [(x, y), (y, x)] {
                    for (x, y) in [(x, y), (n - 1 - x, y), (x, n - 1 - y), (n - 1 - x, n - 1 - y)] {
                        px[(y * n + x) * 4 + 3] = v;
                    }
                }
            }
            let Ok(b) = self.gpu.bitmap(n as u32, n as u32, Some(&px), D2D1_BITMAP_OPTIONS_NONE) else { return };
            self.gpu.shadows.insert(key, b);
        }
        let b = &self.gpu.shadows[&key];
        let n = side * 2.0 + 2.0;
        let to = r.inset(-reach).moved(0.0, self.px(8.0));
        let corner = side.min((to.w / 2.0).floor()).min((to.h / 2.0).floor());
        let cuts = |from: f32, len: f32| [(from, from + corner), (from + corner, from + len - corner), (from + len - corner, from + len)];
        for (ty, sy) in cuts(to.y, to.h).into_iter().zip(cuts(0.0, n)) {
            for (tx, sx) in cuts(to.x, to.w).into_iter().zip(cuts(0.0, n)) {
                let (t, s) = (D2D_RECT_F { left: tx.0, top: ty.0, right: tx.1, bottom: ty.1 }, D2D_RECT_F { left: sx.0, top: sy.0, right: sx.1, bottom: sy.1 });
                unsafe { self.gpu.dc.DrawBitmap(b, Some(&t), strong, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, Some(&s), None) };
            }
        }
    }

    fn picture(&mut self, p: &Picture, item: &Item, r: Rect, radius: f32, skin: &Skin, at: At) {
        let (seen, now) = (at.seen, self.ui.now);
        // As large as the box at rest: a picture that grows out of its card is read once, not for each step.
        let need = (item.rect.w as u32, item.rect.h as u32);
        let found = self.pics.get(self.gpu, &p.still, need, now);
        if found.as_ref().map_or(true, |f| f.1 < 1.0) && !at.bare {
            self.fill(r, radius, clear(skin.card, seen));
            if skin.plain {
                self.edge(r, radius, self.px(1.0), clear(skin.main, seen));
            }
            if self.pics.failed(&p.still) {
                self.sign('\u{e91b}', 20.0, r, clear(skin.muted, 0.6 * seen));
            }
        }
        if let Some((b, shown)) = found {
            self.photo(&b, r, radius, shown * seen);
        }
        if !p.film.is_empty() {
            // Behind other windows the still is enough: a film would cost as much as in front.
            let play = self.ui.front && (p.play == Play::Always || p.play == Play::Hover && self.ui.is_over(self.ui.items.get(item.parent).map_or(0, |i| i.id)));
            let film = if play { self.pics.film(item.id, &p.film, p.play == Play::Always, self.pics.longest(&p.still, need), now) } else { self.pics.after(item.id, &p.film, now) };
            if let Some((b, shown)) = film {
                self.photo(&b, r, radius, shown * seen);
            }
        }
    }

    /// Covers the box completely, cut at the edges, never squeezed.
    fn photo(&self, b: &ID2D1Bitmap1, r: Rect, radius: f32, seen: f32) {
        let size = unsafe { b.GetSize() };
        let mut k = (r.w / size.width).max(r.h / size.height);
        let mut from = (r.x + (r.w - size.width * k) / 2.0, r.y + (r.h - size.height * k) / 2.0);
        if (k - 1.0).abs() < 0.02 && size.width >= r.w && size.height >= r.h {
            // It was made for this box: pixel on pixel is sharper than one that is a little moved.
            (k, from) = (1.0, (r.x + ((r.w - size.width) / 2.0).round(), r.y + ((r.h - size.height) / 2.0).round()));
        }
        // It is much larger than its box only until the right one is read. The best way to make it smaller would keep 8 MB for that.
        let brush = &self.gpu.photo;
        unsafe {
            brush.SetBitmap(b);
            brush.SetInterpolationMode1(if k < 0.6 { D2D1_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR } else { D2D1_INTERPOLATION_MODE_LINEAR });
            brush.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: from.0, M32: from.1 });
            brush.SetOpacity(seen);
            if radius > 0.0 { self.gpu.dc.FillRoundedRectangle(&rounded(r, radius), brush) } else { self.gpu.dc.FillRectangle(&frect(r), brush) }
            brush.SetBitmap(None);
        }
    }
}

/// True when something below a box with round corners would be seen outside of them.
fn pokes(item: &Item, b: Rect, radius: f32, scale: f32) -> bool {
    let r = item.rect;
    let draws = !matches!(item.look.fill, Fill::None) || item.look.line || item.look.frame || matches!(item.what, What::Picture(_) | What::Bar(_));
    if !draws || r == b || r.empty() {
        return false;
    }
    let own = (item.look.radius * scale).max(if let What::Bar(_) = item.what { r.h / 2.0 } else { 0.0 }) * 0.29;
    let (x, y) = ((r.x + own - b.x).min(b.right() - r.right() + own), (r.y + own - b.y).min(b.bottom() - r.bottom() + own));
    x < radius && y < radius && (radius - x).hypot(radius - y) > radius + 0.5
}

/// How strong the shadow of a square with round corners is at a point, seen from its middle.
fn soft_box(x: f32, y: f32, half: f32, corner: f32, sigma: f32) -> f32 {
    let bell = |v: f32| (-v * v / (2.0 * sigma * sigma)).exp() / (std::f32::consts::TAU.sqrt() * sigma);
    let (from, to) = ((y - half).max(-3.0 * sigma), (y + half).min(3.0 * sigma));
    let steps = 12;
    let step = (to - from) / steps as f32;
    (0..steps).map(|n| {
        let v = from + step * (n as f32 + 0.5);
        let inside = (half - corner - (y - v).abs()).min(0.0);
        let wide = half - corner + (corner * corner - inside * inside).max(0.0).sqrt();
        let part = |w: f32| erf((x + w) * std::f32::consts::FRAC_1_SQRT_2 / sigma);
        0.5 * (part(wide) - part(-wide)) * bell(v) * step
    }).sum::<f32>().clamp(0.0, 1.0)
}

fn erf(x: f32) -> f32 {
    let t = 1.0 + (0.278393 + (0.230389 + 0.078108 * x.abs() * x.abs()) * x.abs()) * x.abs();
    x.signum() * (1.0 - 1.0 / t.powi(4))
}
