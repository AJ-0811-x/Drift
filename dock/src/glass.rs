//! Glass: a dock of our own, as on a Mac. The Windows taskbar is away meanwhile, see What::Glass in changes.rs.
//! Every screen has its own dock. It only exists while the mouse is there: when the mouse touches the bottom edge, everything is
//! read and drawn, and 0.1 s later it shows. Its glass is a blurred picture of what was behind it then, see still.rs. When another window
//! comes to the front, a second window below it takes over, which is nothing but glass of Windows. All of it runs on the engine's
//! thread, so the watchdog notices when it hangs.
mod cross;
mod free;
mod full;
pub(crate) mod grow;
mod motion;
mod previews;
mod sheet;
pub(crate) mod size;
pub(crate) mod stage;
mod status;
mod still;
#[cfg(test)]
mod acceptance;
#[cfg(test)]
mod hits;
mod pinned;

use crate::{
    desk::sign::Sign,
    app,
    apps::{self, Apps, Who},
    desk,
    draw::{frame, Picture, Tile, Words, CORNER, GROWN},
    heat::{self, Heat},
    look,
    signs::{Reader, Signs},
    taskbar,
    tray::{self, Small},
    widgets::{self, Instance, Want},
};
use drift_common::{
    changes::{wide, Changes, What},
    test_dir, Parts,
};
use drift_engine::Beat;
use sheet::{Cut, Sheet, Stage};
use status::{Part, Status, AWAY};
use still::Behind;
use std::{
    cell::{Cell, OnceCell, RefCell},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        mpsc::Receiver,
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Interface},
    System::DispatcherQueueController,
    Win32::System::WinRT::{
        Composition::ICompositorDesktopInterop, CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
    },
    UI::{
        Color,
        Composition::{Compositor, Desktop::DesktopWindowTarget, RectangleClip, SpriteVisual},
    },
};
use windows_numerics::Vector2;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_USE_HOSTBACKDROPBRUSH},
        Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
            MONITOR_DEFAULTTONULL,
        },
    },
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL},
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::*,
    },
};

// All sizes for a screen at 100 %.
const ICON: f32 = 52.0;
const SMALLEST: f32 = 32.0;
const GAP: f32 = 12.0; // between icons of 52 px, see `gap`
const PAD: f32 = 10.0;
const FEET: f32 = 14.0; // below the icons, where the dots are
const ROUND: f32 = 24.0;
const LIFT: f32 = 10.0; // between the dock and the edge of the screen
const SIDE: f32 = 100.0; // room left and right of it in the picture, for the shadow and for long names
const ABOVE: f32 = 60.0; // the same above it, enough for the name over the largest icon
const ROW: f32 = 28.0; // of the list
const LOW: f32 = 20.0; // the same when there are many
const BREAK: f32 = 9.0; // the line between two parts of a menu
const SMALL: f32 = 20.0; // the icons in the list of the small ones
const INSET: f32 = 6.0;
/// The mouse may move this far while a button is down, and it is still a click.
const SLIPS: f32 = 6.0;

pub(crate) use crate::look::{Colours, DARK, LIGHT};

/// ms the mouse rests on the edge before the dock comes. It is meant to be 100, but until the next look at the mouse it was there for up
/// to 47 ms already.
const RESTS: u64 = 80;
const HIDES: u64 = 400; // ms after the mouse left
/// ms the mouse presses against the edge of a full-screen app before a dock is made there. With the rest from above it shows after 400.
const PRESSES: u64 = 400 - RESTS;
const LOOKS: u64 = 300; // ms between two looks at the open windows while it shows
const VISIT: Duration = Duration::from_millis(1000); // so long the Windows taskbar has to get in front when somebody wants it
const SLIDE: Duration = Duration::from_millis(200);
const GROW: Duration = Duration::from_millis(150);
const SETTLE: Duration = Duration::from_millis(250); // icons on the way to their new places

thread_local! {
    /// One for the whole thread, made when it is first needed: Windows allows no second queue on a thread.
    static COMPOSITOR: OnceCell<Option<(DispatcherQueueController, Compositor)>> = const { OnceCell::new() };
    /// What the buttons of the mouse did since the last look.
    static CLICKS: RefCell<Vec<Click>> = const { RefCell::new(vec![]) };
    /// How far the wheel went since the last look, and over which window.
    static WHEEL: Cell<(isize, i32)> = const { Cell::new((0, 0)) };
    /// Windows that asked for attention and were not in front since then.
    static WANTS: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
}

/// Somebody chose the temperatures in the menu of the icon near the clock.
static ASKED: AtomicBool = AtomicBool::new(false);

/// Shows the panel with the temperatures without the mouse, on the screen where that is.
pub fn show_heat() {
    ASKED.store(true, SeqCst);
}

/// What the settings want from the free widgets: see `free::want`.
pub fn widgets(gone: Option<u64>) {
    free::want(gone);
}

/// The choices for the island were saved. One of them is for the widgets too.
pub fn saved() {
    free::saved();
}

/// Others see the widgets, because Windows did not hide them.
pub fn exposed() -> bool {
    free::bare()
}

/// The message, the window that got it, and where the mouse was then.
type Click = (u32, isize, [i32; 2]);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub(crate) id: isize,
    pub(crate) area: [i32; 4],
    pub(crate) scale: f32,
}

impl Screen {
    pub(crate) fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }
}

/// For tests of the whole program: invented screens instead of the real ones. screens.txt in the test profile has a line for each one, with left,
/// top, right, bottom and the scale in percent. So a test can take a screen away, turn it or scale it, and the real ones stay as they are.
fn invented() -> Option<Vec<Screen>> {
    if let Some(all) = stage::screens() {
        return Some(all);
    }
    let text = std::fs::read_to_string(test_dir()?.join("screens.txt")).ok()?;
    let read = |(n, line): (usize, &str)| {
        let numbers: Vec<i32> = line.split_whitespace().map_while(|v| v.parse().ok()).collect();
        let [left, top, right, bottom, percent] = numbers[..] else { return None };
        Some(Screen { id: n as isize + 1, area: [left, top, right, bottom], scale: percent as f32 / 100.0 })
    };
    Some(text.lines().enumerate().filter_map(read).collect())
}

fn area(id: isize) -> Option<[i32; 4]> {
    if let Some(all) = invented() {
        return all.iter().find(|s| s.id == id).map(|s| s.area);
    }
    let mut i: MONITORINFO = unsafe { zeroed() };
    i.cbSize = size_of::<MONITORINFO>() as u32;
    let RECT { left, top, right, bottom } = (unsafe { GetMonitorInfoW(id as HMONITOR, &mut i) } != 0).then_some(i.rcMonitor)?;
    Some([left, top, right, bottom])
}

fn screen(id: isize) -> Option<Screen> {
    if let Some(all) = invented() {
        return all.into_iter().find(|s| s.id == id);
    }
    let (area, mut x, mut y) = (area(id)?, 96, 96);
    unsafe { GetDpiForMonitor(id as HMONITOR, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    Some(Screen { id, area, scale: x as f32 / 96.0 })
}

fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        (*(list as *mut Vec<isize>)).push(m as isize);
        1
    }
    if let Some(all) = invented() {
        return all;
    }
    let mut ids: Vec<isize> = vec![];
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(add), &mut ids as *mut Vec<isize> as LPARAM) };
    ids.into_iter().filter_map(screen).collect()
}

/// The screen at this place, 0 when there is none.
fn screen_at([x, y]: [i32; 2]) -> isize {
    if let Some(all) = invented() {
        return all.iter().find(|s| x >= s.area[0] && x < s.area[2] && y >= s.area[1] && y < s.area[3]).map_or(0, |s| s.id);
    }
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) as isize }
}

/// The screen a window is on, for a minimised one the screen where it was.
pub fn screen_of(w: isize) -> isize {
    unsafe {
        if invented().is_some() {
            let mut r: RECT = zeroed();
            GetWindowRect(w as HWND, &mut r);
            return screen_at([(r.left + r.right) / 2, (r.top + r.bottom) / 2]);
        }
        MonitorFromWindow(w as HWND, MONITOR_DEFAULTTONEAREST) as isize
    }
}

/// The screen whose bottom edge the mouse touches.
fn touched(at: [i32; 2]) -> Option<Screen> {
    let id = screen_at(at);
    if at[1] < area(id)?[3] - 1 {
        return None; // nearly every look while the dock is hidden ends here
    }
    screen(id)
}

/// One of the switches on Windows' page for colours. On when it was never touched.
fn theme(name: &str) -> bool {
    #[cfg(test)]
    if let Ok(set) = std::env::var(name) {
        return set == "1";
    }
    apps::value(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", name).first() != Some(&0)
}

fn colours() -> &'static Colours {
    if theme("SystemUsesLightTheme") { &LIGHT } else { &DARK }
}

/// When the dock of one screen comes and goes.
#[derive(Default)]
struct Shows {
    on: bool,
    /// Since when the mouse wants the opposite.
    since: Option<u64>,
}

impl Shows {
    fn step(&mut self, now: u64, wanted: bool) -> bool {
        if wanted == self.on {
            self.since = None;
        } else if now - *self.since.get_or_insert(now) >= if self.on { HIDES } else { RESTS } {
            *self = Shows { on: wanted, since: None };
        }
        self.on
    }
}

/// A value on its way to another one, like a weight on a spring that never swings over. When it turns round in the middle it keeps its speed.
/// The `_at` methods take the time from the caller, for widgets, which read no clock.
pub(crate) struct Move {
    from: f32,
    to: f32,
    /// How fast it was at the start, for one second.
    speed: f32,
    start: Instant,
    time: Duration,
}

impl Move {
    fn new() -> Move {
        Move::new_at(0.0, stage::now())
    }

    /// At rest at this value.
    pub(crate) fn new_at(value: f32, now: Instant) -> Move {
        Move { from: value, to: value, speed: 0.0, start: now, time: Duration::ZERO }
    }

    /// From 1 to 0.
    fn down(time: Duration) -> Move {
        Move { from: 1.0, time, ..Move::new() }
    }

    fn now(&self) -> f32 {
        self.look()[0]
    }

    /// Where it is, and its speed.
    fn look(&self) -> [f32; 2] {
        self.look_at(stage::now())
    }

    pub(crate) fn look_at(&self, now: Instant) -> [f32; 2] {
        if !self.runs_at(now) {
            return [self.to, 0.0];
        }
        // So strong that less than one percent is left at the end.
        let (t, pull) = (now.saturating_duration_since(self.start).as_secs_f32(), 7.4 / self.time.as_secs_f32());
        let (far, left) = (self.from - self.to, (-pull * t).exp());
        let push = self.speed + pull * far;
        let at = self.to + (far + push * t) * left;
        // Sent to a near goal at high speed it would swing beyond it and come back. It stops there instead.
        if (at - self.to) * far <= 0.0 {
            return [self.to, 0.0];
        }
        [at, (push - pull * (far + push * t)) * left]
    }

    fn runs(&self) -> bool {
        self.runs_at(stage::now())
    }

    pub(crate) fn runs_at(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.time
    }

    fn go(&mut self, to: f32, time: Duration) {
        self.go_at(to, time, stage::now());
    }

    pub(crate) fn go_at(&mut self, to: f32, time: Duration, now: Instant) {
        if to != self.to {
            let [from, speed] = self.look_at(now);
            *self = Move { from, to, speed, start: now, time };
        }
    }
}

/// How much an icon grows, from its distance to the mouse in icons: 1 under the mouse, 0.45 and 0.1 for the next two, then 0.
/// One smooth curve through these points, flat at both ends.
fn near(far: f32) -> f32 {
    let u = (far / 3.0).min(1.0);
    (1.0 - u).powi(2) * (1.0 + 2.0 * u - 8.55 * u * u + 7.9875 * u * u * u)
}

/// Where everything on the dock is, in pixels of the screen.
#[derive(Clone, Debug, Default, PartialEq)]
struct Spots {
    left: i32,
    right: i32,
    /// The left side and the width of each item. While icons grow, parts of a pixel count, or they would tremble.
    items: Vec<[f32; 2]>,
}

impl Spots {
    /// `widths` are those at rest, and what is narrower than an icon never grows. What is under the mouse stays under it.
    fn new(widths: &[i32], [icon, pad, gap]: [i32; 3], middle: i32, mouse: i32, grow: f32) -> Spots {
        let (pad, gap, mouse) = (pad as f32, gap as f32, mouse as f32);
        let all = 2.0 * pad + widths.iter().sum::<i32>() as f32 + gap * (widths.len() as f32 - 1.0);
        let start = (middle as f32 - all / 2.0).round();
        let (mut old, mut new, mut held) = (start + pad, pad, mouse - start);
        let mut items = vec![];
        for w in widths.iter().map(|w| *w as f32) {
            let more = if w < icon as f32 { 0.0 } else { (GROWN - 1.0) * grow * near((mouse - old - w / 2.0).abs() / (icon as f32 + gap)) };
            let size = w * (1.0 + more);
            if mouse >= old {
                held = new + if mouse < old + w { (mouse - old) / w * size } else { size + mouse - old - w };
            }
            items.push([new, size]);
            (old, new) = (old + w + gap, new + size + gap);
        }
        let left = mouse - held;
        let place = |v: f32| if grow > 0.0 { left + v } else { (left + v).round() };
        let items = items.into_iter().map(|[a, w]| [place(a), w]).collect();
        Spots { left: left.round() as i32, right: (left + new - gap + pad).round() as i32, items }
    }

    /// The item at this place. Half of each gap belongs to the item beside it.
    fn at(&self, x: i32, gap: i32) -> Option<usize> {
        self.items.iter().position(|[left, w]| x as f32 >= left - (gap / 2) as f32 && (x as f32) < left + w + (gap - gap / 2) as f32)
    }

    /// How far everything is from these places when it is seen at `seen`: every item, and at the end both sides of the dock.
    fn late(&self, seen: &Spots) -> Vec<[f32; 2]> {
        let ends = |s: &Spots| [s.left as f32, s.right as f32];
        let from = seen.items.iter().copied().chain([ends(seen)]);
        self.items.iter().copied().chain([ends(self)]).zip(from).map(|([a, b], [c, d])| [c - a, d - b]).collect()
    }

    /// Puts everything so far away from its place, `part` of what `late` found.
    fn shift(&mut self, late: &[[f32; 2]], part: f32) {
        if let ([items @ .., [left, right]], true) = (late, part != 0.0) {
            self.items.iter_mut().zip(items).for_each(|([a, w], [b, more])| (*a, *w) = (*a + b * part, *w + more * part));
            (self.left, self.right) = (self.left + (left * part).round() as i32, self.right + (right * part).round() as i32);
        }
    }
}

/// The gap between icons of this size, in real pixels. It shrinks with them.
fn gap(icon: i32) -> i32 {
    (icon as f32 * GAP / ICON).round() as i32
}

/// The size of the icons, and how many apps get a place of their own. Start, the line and the bin are always there.
/// `grown`: so many icons wider the dock gets when they grow. `icon`: the size that the person chose.
fn fits(apps: usize, room: i32, grown: f32, scale: f32, icon: u32) -> (i32, usize) {
    let px = |v: f32| (v * scale).round() as i32;
    let width = |icon: i32, icons: i32| 2 * px(PAD) + icons * (icon + gap(icon)) + px(1.0) + (icon as f32 * grown).ceil() as i32;
    let icons = apps as i32 + 2;
    if let Some(size) = (px(SMALLEST)..=px(icon as f32)).rev().find(|size| width(*size, icons) <= room) {
        return (size, apps);
    }
    // Then one more is needed, for the list of those without a place.
    let most = (3..icons).rev().find(|n| width(px(SMALLEST), *n) <= room).unwrap_or(3);
    (px(SMALLEST), most as usize - 3)
}

/// The name above an icon or a sign, its text not wider than `most`.
fn label(s: &Screen, text: &str, most: f32, colours: [u32; 3]) -> Picture {
    let words = Words::new(text, look::TEXT[0] * s.scale, s.px(most));
    let (one, round) = (s.px(1.0), look::NAME * s.scale);
    let (high, wide) = (s.px(look::ROW) - 2 * one, words.w + 2 * (s.px(look::SPACES[2]) - one));
    let mut p = Picture::new(wide + 2 * one, high + 2 * one);
    p.round_box([0, 0, p.w, p.h], round, |_| colours[0]); // or it melts into a dark window
    p.round_box([one, one, wide, high], round - one as f32, |_| colours[1]);
    words.draw(&mut p, s.px(look::SPACES[2]), one + (high - words.h) / 2, colours[2]);
    p
}

/// After this nothing more is asked of the widget: its panel goes.
fn ends(want: &Result<Want, String>) -> bool {
    matches!(want, Ok(Want::Close) | Err(_))
}

/// The left side of a name of this width above this middle. It stays between `sides`.
fn label_from(s: &Screen, wide: i32, middle: i32, sides: [i32; 2]) -> i32 {
    let first = sides[0] + s.px(3.0);
    (middle - wide / 2).clamp(first, (sides[1] - s.px(3.0) - wide).max(first))
}

unsafe extern "system" fn on_message(w: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    static SHELL: OnceLock<u32> = OnceLock::new();
    match message {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT, // the keyboard stays where it is
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => {
            if matches!(message, WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN) {
                SetCapture(w); // so that letting go outside is heard too
            } else if a & 0x13 == 0 {
                // no button is down any more (MK_LBUTTON, MK_RBUTTON, MK_MBUTTON)
                ReleaseCapture();
            }
            let at = stage::clicked_at();
            CLICKS.with_borrow_mut(|all| all.push((message, w as isize, at)));
        }
        WM_MOUSEWHEEL => {
            let (before, by) = (WHEEL.get(), (a >> 16) as i16 as i32);
            WHEEL.set((w as isize, if before.0 == w as isize { before.1 + by } else { by }));
        }
        m if m == *SHELL.get_or_init(|| RegisterWindowMessageW(wide("SHELLHOOK").as_ptr())) => WANTS.with_borrow_mut(|all| {
            let (what, flashes) = (a as u32, a as u32 == HSHELL_REDRAW | HSHELL_HIGHBIT);
            if flashes || what == HSHELL_WINDOWDESTROYED || what & !HSHELL_HIGHBIT == HSHELL_WINDOWACTIVATED {
                all.retain(|w| *w != b);
            }
            if flashes && !apps::in_front(b) {
                all.push(b);
            }
        }),
        WM_SETCURSOR if free::cursor(w) => return 1,
        WM_WINDOWPOSCHANGING => {
            free::hold(w, b);
            return DefWindowProcW(w, message, a, b);
        }
        _ => return DefWindowProcW(w, message, a, b),
    }
    0
}

/// `area` is left, top, width and height. The tests of the whole program know the windows by their names.
fn window(ex: u32, [x, y, w, h]: [i32; 4], name: &str) -> HWND {
    unsafe {
        let class = wide("DriftDock");
        let kind = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&kind); // the second time it is there already
        let ex = ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        CreateWindowExW(ex, class.as_ptr(), wide(name).as_ptr(), WS_POPUP, x, y, w, h, null_mut(), null_mut(), kind.hInstance, null())
    }
}

/// A window that is nothing but glass. It keeps its size, only the round clip changes.
struct Piece {
    window: HWND,
    clip: RectangleClip,
    target: DesktopWindowTarget,
    /// The blur and the colour, for a panel that fades.
    sprites: [SpriteVisual; 2],
    size: [i32; 2],
}

impl Piece {
    fn gone(self) {
        drop(self.target);
        unsafe { DestroyWindow(self.window) };
    }
}

fn compositor() -> Option<Compositor> {
    COMPOSITOR.with(|c| {
        let made = c.get_or_init(|| {
            let size = size_of::<DispatcherQueueOptions>() as u32;
            let how = DispatcherQueueOptions { dwSize: size, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
            Some((unsafe { CreateDispatcherQueueController(how) }.ok()?, Compositor::new().ok()?))
        });
        made.as_ref().map(|(_, c)| c.clone())
    })
}

fn piece(area: [i32; 4], round: f32, tint: u32) -> windows::core::Result<Piece> {
    let c = compositor().ok_or_else(Error::empty)?;
    let window = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT, area, "Drift glass");
    let make = || {
        let yes = 1i32;
        if unsafe { DwmSetWindowAttribute(window, DWMWA_USE_HOSTBACKDROPBRUSH as u32, &yes as *const i32 as _, 4) } != 0 {
            return Err(Error::empty());
        }
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(windows::Win32::Foundation::HWND(window), false)? };
        let (size, r) = (Vector2 { X: area[2] as f32, Y: area[3] as f32 }, Vector2 { X: round, Y: round });
        let clip = c.CreateRectangleClipWithSidesAndRadius(0.0, 0.0, size.X, size.Y, r, r, r, r)?;
        let root = c.CreateContainerVisual()?;
        root.SetSize(size)?;
        root.SetClip(&clip)?;
        let blur = c.CreateSpriteVisual()?;
        blur.SetSize(size)?;
        blur.SetBrush(&c.CreateHostBackdropBrush()?)?;
        let colour = c.CreateSpriteVisual()?;
        colour.SetSize(size)?;
        let [a, r, g, b] = tint.to_be_bytes();
        colour.SetBrush(&c.CreateColorBrushWithColor(Color { A: a, R: r, G: g, B: b })?)?;
        root.Children()?.InsertAtTop(&blur)?;
        root.Children()?.InsertAtTop(&colour)?;
        target.SetRoot(&root)?;
        Ok(Piece { window, clip, target, sprites: [blur, colour], size: [area[2], area[3]] })
    };
    let made = make();
    if made.is_err() {
        unsafe { DestroyWindow(window) };
    }
    made
}

/// The glass, and above it the window with the picture.
struct Layer {
    glass: Option<Piece>,
    over: HWND,
    /// Instead of `glass`: then it belongs to the picture above.
    still: Option<Rc<Behind>>,
}

impl Layer {
    /// Without glass when transparency is off in Windows, or when Windows does not give any.
    fn new(over: HWND, area: [i32; 4], round: f32, tint: u32, still: Option<Rc<Behind>>) -> Layer {
        let glass = if still.is_none() && theme("EnableTransparency") { piece(area, round, tint).ok() } else { None };
        Layer { glass, over, still }
    }

    /// Makes the glass of Windows, still below the picture that is there. False when there is no picture, or no glass.
    fn wake(&mut self, area: [i32; 4], round: f32, tint: u32) -> bool {
        self.glass = self.still.as_ref().and_then(|_| piece(area, round, tint).ok());
        self.glass.is_some()
    }

    /// The ground of the picture: over glass as good as clear, but it catches the mouse. Without glass it is `plain`.
    fn ground(&self, plain: u32) -> u32 {
        if self.glass.is_some() || self.still.is_some() { 0x0100_0000 } else { plain }
    }

    /// Everything here is only a picture. So the window has the name of what is under the mouse, and a screen reader can say it.
    fn name(&self, text: &str) {
        unsafe { SetWindowTextW(self.over, wide(text).as_ptr()) };
    }

    /// Only the dock takes the mouse, not the shadow around it.
    fn catch(&self, yes: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.over, GWL_EXSTYLE);
            let new = if yes { ex & !(WS_EX_TRANSPARENT as isize) } else { ex | WS_EX_TRANSPARENT as isize };
            if new != ex {
                SetWindowLongPtrW(self.over, GWL_EXSTYLE, new);
            }
            // Without this Windows looks for the mouse only where the window was when it was made, so a click on a panel that grew went to what is behind.
            if new != ex && yes && ex & WS_EX_NOREDIRECTIONBITMAP as isize != 0 {
                SetLayeredWindowAttributes(self.over, 0, 255, LWA_ALPHA);
            }
        }
    }

    /// Both windows in one step, so that the picture never leaves its glass.
    fn place(&self, picture: [i32; 2], glass: [i32; 2]) {
        unsafe {
            let how = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let all = DeferWindowPos(BeginDeferWindowPos(2), self.over, HWND_TOPMOST, picture[0], picture[1], 0, 0, how);
            let all = match &self.glass {
                Some(g) => DeferWindowPos(all, g.window, self.over, glass[0], glass[1], 0, 0, how),
                None => all,
            };
            EndDeferWindowPos(all);
        }
    }

    /// Windows puts both windows together as always, only nobody sees them while this is on.
    fn cloak(&self, on: bool) {
        for w in [Some(self.over), self.glass.as_ref().map(|g| g.window)].into_iter().flatten() {
            unsafe { DwmSetWindowAttribute(w, DWMWA_CLOAK as u32, &(on as i32) as *const i32 as _, 4) };
        }
    }

    /// Moves the glass, directly below its picture, and leaves the picture where it lies among the windows.
    fn follow(&self, [x, y]: [i32; 2]) {
        if let Some(g) = &self.glass {
            unsafe { SetWindowPos(g.window, self.over, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.glass.take().into_iter().for_each(Piece::gone);
        unsafe { DestroyWindow(self.over) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Start,
    App,
    More,
    Line,
    Bin,
}

#[derive(Clone, PartialEq)]
struct Item {
    kind: Kind,
    name: String,
    open: String,
    who: Who,
    pinned: bool,
    /// Those on this screen, or on every one. See Parts.
    windows: Vec<isize>,
    wants: bool,
    tile: Arc<Tile>,
    /// The apps that found no place.
    more: Vec<Item>,
}

impl Item {
    fn own(kind: Kind, name: &str, tile: &Arc<Tile>) -> Item {
        let (name, open, who, tile) = (name.into(), String::new(), Who::default(), tile.clone());
        Item { kind, name, open, who, pinned: false, windows: vec![], wants: false, tile, more: vec![] }
    }

    fn label(&self) -> String {
        let windows = if self.windows.len() > 1 { format!(", {} windows", self.windows.len()) } else { String::new() };
        format!("{}{windows}{}", self.name, if self.wants { ", needs attention" } else { "" })
    }

    /// Opens the app, or brings its window.
    fn go(&self) {
        match self.windows.first() {
            Some(w) => grow::bring(*w),
            None => apps::open(&self.open),
        }
    }

    fn title(&self, w: isize) -> String {
        previews::shorten(&apps::title(w), &self.name)
    }

    /// Its windows, or the apps without a place.
    fn list(&self) -> Vec<(String, Row)> {
        match self.kind {
            Kind::More => self.more.iter().map(|a| (a.label(), Row::App(a.clone()))).collect(),
            _ => self.windows.iter().map(|w| (self.title(*w), Row::Window(*w))).collect(),
        }
    }

    /// What the right button offers for an app. A protected program does not tell how to open it, so it can only be closed.
    fn menu(&self) -> Vec<(String, Row)> {
        let mut rows = vec![];
        if !self.open.is_empty() {
            rows.push((if self.windows.is_empty() { "Open" } else { "New window" }.into(), Row::New(self.open.clone())));
        }
        if self.pinned {
            rows.push(("Unpin from dock".into(), Row::Pin(self.who.clone(), false)));
        } else if !self.open.is_empty() {
            rows.push(("Pin to dock".into(), Row::Pin(self.who.clone(), true)));
        }
        if !rows.is_empty() && !self.windows.is_empty() {
            rows.push((String::new(), Row::Line));
        }
        match self.windows.as_slice() {
            [] => {}
            [one] => rows.push(("Close window".into(), Row::Close(vec![*one]))),
            all => {
                let last = apps::last_used(all).unwrap_or(all[0]);
                rows.push((format!("Close \u{201c}{}\u{201d}", self.title(last)), Row::Close(vec![last])));
                let both = if all.len() == 2 { "Close both windows".into() } else { format!("Close all {} windows", all.len()) };
                rows.push((both, Row::Close(all.to_vec())));
            }
        }
        rows
    }
}

/// What only changes with the size of the icons.
struct Base {
    size: i32,
    stage: Stage,
    layer: Layer,
    frame: Picture,
    colours: &'static Colours,
    start: Arc<Tile>,
    more: Arc<Tile>,
}

impl Base {
    fn new(s: &Screen, size: i32, behind: Option<Rc<Behind>>) -> Option<Base> {
        let (high, wide) = (s.px(PAD) + size + s.px(FEET), s.area[2] - s.area[0]);
        let (top, below) = (s.area[3] - s.px(LIFT) - high - s.px(ABOVE), s.px(ABOVE) + high + s.px(LIFT));
        // As wide as the screen, like the glass. It takes the mouse only while that is on the dock.
        let over = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT, [s.area[0], top, wide, below], "Drift dock");
        let (light, colours) = (theme("SystemUsesLightTheme"), colours());
        let (mut stage, round) = (Stage::new(over as isize).ok()?, ROUND * s.scale);
        let still = behind.filter(|b| {
            let glass = b.glass([top + s.px(ABOVE), high], colours.tint);
            stage.glass(&glass, [s.area[0], top], [s.px(ABOVE) as f32, high as f32, round]).is_ok()
        });
        let layer = Layer::new(over, [s.area[0], top + s.px(ABOVE), wide, high], round, colours.tint, still);
        // Only its two ends. The column between them is the same up to the other end, however wide the dock is.
        let w = 2 * (s.px(SIDE + ROUND) + 2) + 1;
        let ground = layer.ground(colours.plain);
        let frame = frame(w, below, [s.px(SIDE), s.px(ABOVE), w - 2 * s.px(SIDE), high], round, s.scale, |_, _| ground, colours.edge);
        let (start, more) = (Arc::new(Tile::start(size, light)), Arc::new(Tile::more(size, light)));
        Some(Base { size, stage, layer, frame, colours, start, more })
    }
}

/// Everything the picture depends on, so that it is only drawn when something changed.
#[derive(Clone, Default, PartialEq)]
struct Seen {
    spots: Spots,
    hover: Option<usize>,
    down: Option<usize>,
    /// Without growing the icon under the mouse gets lighter instead.
    lit: bool,
}

/// Where the pictures of a dock are on its sheet.
#[derive(Default)]
struct Pics {
    frame: [i32; 4],
    line: [i32; 4],
    dot: [i32; 4],
    sign: [i32; 4],
    /// Over the icon that is pressed, and over a dark and any other one under the mouse while icons do not grow.
    shades: [[i32; 4]; 3],
    /// Every item at rest, as big as it gets, and its name.
    items: Vec<[[i32; 4]; 3]>,
    /// The icons that are going.
    ghosts: Vec<[i32; 4]>,
}

/// The small icons behind the arrow. They are asked for as soon as the mouse rests on it, so the list is there at the click.
struct Asked {
    at: Instant,
    answer: Receiver<Vec<Small>>,
    clicked: bool,
}

struct Dock {
    screen: Screen,
    /// The mouse called it over a full-screen app, so that one does not send it away.
    over_full: bool,
    /// What was behind it when it came, and the window that was in front then. None once that is not true any more.
    behind: Option<(Rc<Behind>, HWND)>,
    parts: Parts,
    status: Option<Status>,
    /// The left side of the status piece, when there is one.
    beside: Option<i32>,
    /// The room that the chip with the temperature has there. 0 while it has none.
    chip: i32,
    /// What the numbers in the bar would like, at the last look.
    rooms: Vec<i32>,
    /// What is pressed on the status piece.
    part: Option<Part>,
    /// The right button is down on it, and letting go opens its menu.
    menu: bool,
    small: Option<Asked>,
    /// When the mouse was not on the arrow for the last time.
    passed: u64,
    /// Somebody wants the Windows taskbar.
    taskbar: bool,
    base: Base,
    /// The one with icons of another size, until the new one can be seen.
    old: Option<Base>,
    items: Vec<Item>,
    pics: Pics,
    seen: Seen,
    shows: Shows,
    slide: Move,
    grow: Move,
    /// Where the mouse was last, for icons that shrink after it left.
    mouse: i32,
    /// The message of the button that is held, the item it was pressed on, and how far right the mouse was then.
    down: Option<(u32, Option<usize>, i32)>,
    /// The pinned app that is dragged: its place now, and how far from its left side the mouse holds it.
    drag: Option<(usize, i32)>,
    /// After some changed places: how far everything was from its new place then, and how much of that is left.
    late: Vec<[f32; 2]>,
    way: Move,
    /// False when animations are off.
    moves: bool,
    list: Option<List>,
    /// Borrowed from `Glass::aside` while the dock is on the same screen.
    aside: Option<List>,
    /// The panels with pictures of windows: the open one, and those on their way out.
    cards: Vec<previews::Cards>,
    rest: previews::Rest,
    motion: motion::Motion,
    /// It has just opened a new panel.
    opened: bool,
    /// Pressing closed the list of this one, so letting go must not open it again.
    shut: Option<usize>,
    looked: u64,
    /// How far down it is while it slides. None before it shows for the first time.
    low: Option<i32>,
    /// shortcut: a screen right below this one would show the dock on its way, so there it comes at once, clip it when somebody has that.
    still: bool,
}

/// Reads the windows and gets the icons. Gives the size of the icons, how many apps have a place, and the room that the numbers in the bar get.
/// `status` is the left side of the status piece without them, and `rooms` what they would like: the first, the first two, and so on.
fn look(s: &Screen, parts: Parts, apps: &mut Apps, status: Option<i32>, rooms: &[i32]) -> (i32, usize, i32) {
    apps.look();
    let all = apps.on((!parts.everywhere).then_some(s.id)).len();
    let room = |right: i32| right - s.area[0] - s.px(12.0);
    let beside = |chip: i32| status.map(|left| fits(all, room(left - chip - s.px(AWAY)), 1.25, s.scale, parts.icon)).filter(|(_, most)| *most == all);
    // For them the icons may be a bit smaller, but they never send an app or the status piece out of the row, or leave the screen.
    let rooms: Vec<i32> = rooms.iter().copied().filter(|r| status.is_none_or(|left| left - r >= s.area[0] + s.px(AWAY))).collect();
    let ((size, most), chip) = rooms.iter().rev().chain([&0]).find_map(|r| Some((beside(*r)?, *r))).unwrap_or_else(|| {
        (fits(all, room(s.area[2] - s.px(12.0)), 0.84, s.scale, parts.icon), rooms.last().copied().unwrap_or(0)) // too many for one row with the status piece
    });
    apps.load(size, theme("SystemUsesLightTheme"));
    (size, most, chip)
}

fn items(s: &Screen, parts: Parts, apps: &Apps, base: &Base, most: usize) -> Vec<Item> {
    let (wants, screen) = (WANTS.with_borrow(Vec::clone), (!parts.everywhere).then_some(s.id));
    let app = |a: &apps::App| {
        let windows = a.on(screen);
        let wants = windows.iter().any(|w| wants.contains(w));
        let (name, open) = a.known_as();
        Item { open, who: a.who.clone(), pinned: a.pinned, windows, wants, ..Item::own(Kind::App, &name, &a.tile(base.size)) }
    };
    let mut apps_here: Vec<Item> = apps.on(screen).into_iter().map(app).collect();
    let more = apps_here.split_off(most.min(apps_here.len()));
    let mut all = vec![];
    if parts.start || !parts.bin && apps_here.is_empty() { // an empty dock could not be seen
        all.push(Item::own(Kind::Start, "Start", &base.start));
    }
    all.append(&mut apps_here);
    if !more.is_empty() {
        let wants = more.iter().any(|i| i.wants);
        all.push(Item { wants, ..Item::own(Kind::More, &format!("{} more apps", more.len()), &base.more) });
        all.last_mut().expect("just added").more = more;
    }
    if parts.bin {
        all.push(Item::own(Kind::Line, "", &base.start));
        all.push(Item::own(Kind::Bin, &apps.bin.name, &apps.bin.tile(base.size)));
    }
    all
}

impl Dock {
    fn new(screen: Screen, parts: Parts, signs: &Signs, apps: &mut Apps, now: u64) -> Option<Dock> {
        // Windows needs 20 to 50 ms for a look at the screen. Everything else is read meanwhile.
        let behind = theme("EnableTransparency").then(|| std::thread::spawn(move || Behind::look(&screen)));
        let front = stage::front();
        let (bare, rooms) = (status::left(&screen, parts, signs), status::rooms(&screen, parts, signs));
        let (size, most, chip) = look(&screen, parts, apps, bare, &rooms);
        let beside = bare.map(|left| left - chip);
        let still = behind.and_then(|b| b.join().ok().flatten()).map(Rc::new);
        let base = Base::new(&screen, size, still.clone())?;
        let items = items(&screen, parts, apps, &base, most);
        let below = [(screen.area[0] + screen.area[2]) / 2, screen.area[3] + 20];
        let mut dock = Dock {
            screen,
            over_full: false,
            behind: still.clone().map(|b| (b, front)),
            parts,
            status: None,
            beside,
            chip,
            rooms,
            part: None,
            menu: false,
            small: None,
            passed: now,
            taskbar: false,
            base,
            old: None,
            items,
            pics: Pics::default(),
            seen: Seen::default(),
            shows: Shows { on: false, since: Some(now) }, // what this took belongs to the time that the mouse has to rest
            slide: Move::new(),
            grow: Move::new(),
            mouse: 0,
            down: None,
            drag: None,
            late: vec![],
            way: Move::new(),
            moves: false,
            list: None,
            aside: None,
            cards: vec![],
            rest: Default::default(),
            motion: Default::default(),
            opened: false,
            shut: None,
            looked: now,
            low: None,
            still: screen_at(below) != 0,
        };
        let (on, shown) = status::fit(&screen, parts, signs, chip);
        dock.status = Status::new(screen, on, &shown, dock.widest(), still);
        dock.begin().then_some(dock)
    }

    /// The upper edge of the dock.
    fn top(&self) -> i32 {
        let s = &self.screen;
        s.area[3] - s.px(LIFT) - s.px(FEET) - self.base.size - s.px(PAD)
    }

    /// Left, top and right, with the room that growing icons can take on one side.
    fn widest(&self) -> [i32; 3] {
        let (rest, more) = (self.spots_grown(0.0), self.base.size * 5 / 8);
        [rest.left - more, self.top(), rest.right + more]
    }

    /// On the status piece, or on the way there from the dock.
    fn beside(&self, at: [i32; 2]) -> bool {
        let way = |s: &Status| at[0] >= self.seen.spots.right && at[0] < s.left() && at[1] >= self.top().max(s.top());
        self.status.as_ref().is_some_and(|s| s.contains(at) || way(s))
    }

    fn spots(&self) -> Spots {
        let mut spots = self.spots_grown(self.grow.now());
        spots.shift(&self.late, self.way.now());
        spots
    }

    /// Everything slides from where it is seen now to its new place.
    fn settle(&mut self) {
        (self.late, self.way) = (vec![], Move::new());
        if self.moves {
            (self.late, self.way) = (self.spots().late(&self.seen.spots), Move::down(SETTLE));
        }
    }

    fn spots_grown(&self, grow: f32) -> Spots {
        let s = &self.screen;
        let widths: Vec<i32> = self.items.iter().map(|i| if i.kind == Kind::Line { s.px(1.0) } else { self.base.size }).collect();
        let (centre, all) = ((s.area[0] + s.area[2]) / 2, 2 * s.px(PAD) + widths.iter().sum::<i32>() + gap(self.base.size) * (widths.len() as i32 - 1));
        // On a narrow screen it moves to the left, so that the status piece stands in the same row. When that is not enough, the piece goes above it.
        let half = (all + 1) / 2 + self.base.size * 5 / 8;
        let most = self.beside.map(|left| left - s.px(AWAY) - half).filter(|most| most - half >= s.area[0]);
        Spots::new(&widths, [self.base.size, s.px(PAD), gap(self.base.size)], most.map_or(centre, |most| most.min(centre)), self.mouse, grow)
    }

    /// The icon that is dragged stays under the mouse. Once it is nearer to the place of another pinned app, the two change places.
    fn pull(&mut self, spots: &mut Spots, apps: &mut Apps) {
        let (Some((from, grab)), Some(first)) = (self.drag, self.items.iter().position(|i| i.pinned)) else { return };
        let last = first + self.items.iter().filter(|i| i.pinned).count() - 1;
        let (rest, step) = (self.spots_grown(self.grow.now()), (self.base.size + gap(self.base.size)) as f32);
        let start = rest.items[first][0];
        let left = ((self.mouse - grab) as f32).clamp(start, rest.items[last][0].max(start));
        let to = (first + ((left - start) / step + 0.5) as usize).min(last);
        if to != from {
            apps.put(&self.items[from].who, to - first);
            // What is seen now moves along, so that every icon starts from where it is.
            let (item, pics, spot) = (self.items.remove(from), self.pics.items.remove(from), self.seen.spots.items.remove(from));
            self.items.insert(to, item);
            self.pics.items.insert(to, pics);
            self.seen.spots.items.insert(to, spot);
            (self.drag, self.down) = (Some((to, grab)), None); // it has a new place, so this is no click any more
            self.settle();
            *spots = self.spots();
        }
        spots.items[to] = [left, self.base.size as f32];
    }

    /// Another window is in front, so the picture of what is behind the dock is not true any more. From now on Windows makes the glass.
    fn wake(&mut self) {
        let ([left, _, right, bottom], top, low) = (self.screen.area, self.top(), self.low.unwrap_or(0));
        let (high, round, tint) = (self.base.size + self.screen.px(PAD) + self.screen.px(FEET), ROUND * self.screen.scale, self.base.colours.tint);
        self.behind = None;
        let woke = [self.base.layer.wake([left, top, right - left, high], round, tint), self.status.as_mut().is_some_and(Status::wake)];
        if woke[0] {
            self.base.layer.place([left, bottom - self.base.frame.h + low], [left, top + low]);
            self.paint(self.seen.clone());
        }
        unsafe { (DwmFlush(), DwmFlush()) }; // until then the new glass is empty, and the picture above it stays
        if woke[0] {
            self.base.layer.still = None;
            self.paint(self.seen.clone());
        }
        if let (true, Some(status)) = (woke[1], &mut self.status) {
            status.woke();
        }
    }

    /// The end of a drag. The order stays as it is seen.
    fn let_go(&mut self, apps: &Apps) {
        if self.drag.take().is_some() {
            apps.keep();
            self.settle();
        }
    }

    fn contains(&self, [x, y]: [i32; 2]) -> bool {
        let (top, spots) = (self.top(), &self.seen.spots);
        let (foot, at) = ((top + self.screen.px(PAD) + self.base.size) as f32, [x as f32, y as f32]);
        (y >= top && x >= spots.left && x < spots.right) || spots.items.iter().any(|[left, w]| at[0] >= *left && at[0] < left + w && at[1] >= foot - w)
    }

    /// Looks at the windows again. False when nothing can be drawn any more.
    fn refresh(&mut self, apps: &mut Apps, signs: &Signs) -> bool {
        let rooms = status::rooms(&self.screen, self.parts, signs);
        let bare = self.beside.map(|left| left + self.chip);
        let (size, most, chip) = look(&self.screen, self.parts, apps, bare, &rooms);
        let other = chip != self.chip;
        (self.beside, self.chip) = (bare.map(|left| left - chip), chip);
        let shown = self.low.is_some();
        if size != self.base.size {
            let Some(base) = Base::new(&self.screen, size, self.behind.as_ref().map(|b| b.0.clone())) else { return false };
            (self.old, self.low) = (Some(std::mem::replace(&mut self.base, base)), None);
        }
        let new = items(&self.screen, self.parts, apps, &self.base, most);
        if new != self.items || self.low.is_none() {
            let old = std::mem::replace(&mut self.items, new);
            self.list = None;
            // A window that opens or a sign that comes just now takes no click away.
            self.down = self.down.and_then(|(message, on, x)| {
                let on = on.map(|i| self.items.iter().position(|n| (n.kind, &n.who) == (old[i].kind, &old[i].who)));
                (on != Some(None)).then_some((message, on.flatten(), x))
            });
            (self.late, self.way) = (vec![], Move::new());
            if shown {
                // Icons that were there already slide to their new places, and a new one grows on its own.
                let places = self.spots_grown(self.grow.now()).items;
                let was = |item: &Item| old.iter().position(|o| (o.kind, &o.who) == (item.kind, &item.who)).and_then(|i| self.seen.spots.items.get(i));
                let seen = self.items.iter().zip(places).map(|(item, [left, w])| was(item).copied().unwrap_or([left + w / 2.0, 0.0])).collect();
                self.motion.changed(&old, &self.items, &self.seen.spots.items, self.moves);
                self.seen.spots.items = seen;
                self.settle();
            }
            return self.begin();
        }
        if other {
            self.settle(); // the same icons, but the row makes room for the chip, or takes it back
        }
        true
    }

    /// One look at the mouse, and what follows from it. False when the dock can go. `busy` while something moves.
    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, now: u64, mouse: Option<[i32; 2]>, clicks: &[Click], apps: &mut Apps, signs: &Signs, moves: bool, busy: &mut bool) -> bool {
        self.moves = moves;
        // The clicks come first, because they belong to what was on the screen until now.
        for &(message, window, at) in clicks {
            self.press(message, window, at, apps);
        }
        // Only after all of them, so that Esc or another window in front in the same step does not close it.
        if let Some(pinned) = self.list.take_if(|l| l.stays()) {
            self.aside = Some(pinned);
        }
        self.hear_small();
        let front = stage::front();
        if !front.is_null() && self.low.is_some() && self.behind.as_ref().is_some_and(|b| b.1 != front) {
            self.wake();
        }
        if !self.status.as_ref().is_some_and(|s| s.window() == stage::captured() as isize) {
            (self.part, self.menu) = (None, false);
        }
        if stage::captured() != self.base.layer.over {
            self.down = None; // Windows took the mouse away, for example for a question of its own
            self.let_go(apps);
        }
        // Another number in the bar gets its room at once.
        let rooms = status::rooms(&self.screen, self.parts, signs);
        if rooms != self.rooms {
            (self.rooms, self.looked) = (rooms, 0);
        }
        if now >= self.looked + LOOKS && !self.slide.runs() {
            self.looked = now;
            let bare = self.cards.iter().all(|c| c.peeks.is_empty()); // a window that is shown in its place can fill the screen
            let held = self.list.is_some() || self.down.is_some() || self.drag.is_some(); // then nothing may change its place under the mouse
            let hidden = bare && {
                let full = stage::full_screen(self.screen.area);
                self.over_full &= full; // the next full-screen app sends it away again
                full && !(self.over_full && full::may(self.screen.area)) || stage::covered(self.screen.area)
            };
            if screen(self.screen.id) != Some(self.screen) || hidden || !held && !self.refresh(apps, signs) {
                return false;
            }
        }
        let [left, top, right, bottom] = self.screen.area;
        let mouse = mouse.filter(|[x, y]| *x >= left && *x < right && *y >= top && *y < bottom);
        let edge = mouse.is_some_and(|m| m[1] == bottom - 1);
        let over = mouse.filter(|m| self.contains(*m)).map(|m| m[0]);
        let target = over.and_then(|x| self.seen.spots.at(x, gap(self.base.size)));
        // Also what was pressed and let go since the last look. It asks every time, or an old press would close the next list.
        let [esc, left_button, right_button] = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON].map(stage::key);
        let (time, mut wants, stand) = (stage::now(), vec![], self.stand());
        // Or a pinned panel would lie over a dock that came back wider.
        if let Some(pinned) = self.aside.as_mut().filter(|l| !l.leaving()) {
            pinned.renew(stand, moves);
        }
        if esc {
            self.aside.take_if(|l| l.leaving());
        }
        if let Some(list) = &mut self.list {
            list.renew(stand, moves);
            let hover = list.step(mouse, time);
            // On the status piece press() closes it, so that a second click on the same part does not open it again.
            // A press that began on the panel is not outside it, also when the panel got smaller or the mouse was dragged out.
            let own = list.layer.over as isize;
            let pressed = stage::captured() == list.layer.over || clicks.iter().any(|c| c.1 == own);
            let outside = !pressed && over.is_none() && !mouse.is_some_and(|m| list.contains(m) || self.status.as_ref().is_some_and(|s| s.contains(m)));
            if esc {
                self.list = None;
            } else if stage::another_in_front(&mut list.front) || outside && (left_button || right_button) {
                self.close_list();
            } else {
                wants = list.listen(hover, signs, time, moves);
            }
        }
        wants.into_iter().for_each(|want| self.note(want));
        if self.list.as_mut().is_some_and(|l| !l.tidy(time, busy)) {
            self.list = None;
        }
        // The mouse on a list above it is not on the pinned panel.
        let beneath = mouse.filter(|m| !self.list.as_ref().is_some_and(|l| l.contains(*m)) && !self.cards.iter().any(|c| c.contains(*m)));
        pinned::turn(&mut self.aside, beneath, signs, time, moves, busy);
        self.step_cards(mouse, esc, over.is_some(), left_button || right_button, clicks, busy);
        let free = self.shows.on && self.slide.now() == 1.0 && self.list.is_none() && self.drag.is_none() && self.down.is_none();
        self.rest_cards(target, mouse, free, esc || left_button || right_button || !clicks.is_empty(), busy);
        let held = self.list.is_some() || self.down.is_some() || self.drag.is_some() || self.cards_hold(mouse);
        let beside = self.part.is_some() || mouse.is_some_and(|m| self.beside(m));
        let on = self.shows.step(now, edge || self.shows.on && (over.is_some() || beside || held));
        self.slide.go(on as u8 as f32, if moves && !self.still { SLIDE } else { Duration::ZERO });
        let up = self.slide.now();
        if !on {
            (self.list, self.down) = (None, None);
            self.cards.clear();
            if up == 0.0 && !edge {
                return false;
            }
        }
        if let (Some((WM_LBUTTONDOWN, Some(i), from)), None, Some([x, _])) = (self.down, self.drag, mouse) {
            if self.items[i].pinned && (x - from).abs() >= self.screen.px(SLIPS) {
                let [left, wide] = self.seen.spots.items[i];
                self.drag = Some((i, ((from as f32 - left) * self.base.size as f32 / wide) as i32));
                self.close_cards();
            }
        }
        let ready = on && up == 1.0 && self.list.is_none() && self.drag.is_none() && self.cards_let_grow();
        if let Some(x) = over.filter(|_| ready).or(mouse.map(|m| m[0]).filter(|_| self.drag.is_some())) {
            self.mouse = x;
        }
        if !(ready && over.is_none() && mouse.is_some_and(|m| self.status.as_ref().is_some_and(|s| s.part(m) == Some(Part::Arrow)))) {
            self.passed = now;
            self.small.take_if(|s| !s.clicked);
        } else if self.small.is_none() && now >= self.passed + RESTS && tray::panel().is_some() {
            self.small = Some(self.ask()); // without the panel the question takes the keyboard for a moment, so that waits for the click
        }
        self.grow.go((moves && ready && over.is_some()) as u8 as f32, if moves { GROW } else { Duration::ZERO });
        let hover = target.filter(|t| ready && !self.cards_open() && self.items[*t].kind != Kind::Line);
        let down = self.down.filter(|d| d.0 == WM_LBUTTONDOWN && d.1 == target && self.drag.is_none()).and(target);
        let mut spots = self.spots();
        self.pull(&mut spots, apps);
        let seen = Seen { spots, hover, down, lit: !moves };
        let stirs = self.motion.step(down.map(|i| &self.items[i]), moves);
        *busy |= stirs;
        if on || up > 0.0 {
            if (stirs || seen != self.seen) && !self.paint(seen) {
                return false;
            }
            self.base.layer.catch(over.is_some() || self.down.is_some() || self.drag.is_some());
            let (widest, highest) = (self.widest(), self.status.as_ref().map_or(self.top(), |s| s.top().min(self.top())));
            let low = ((1.0 - up) * (bottom - highest + self.screen.px(16.0)) as f32).round() as i32;
            if let Some(status) = &mut self.status {
                // On an upright screen a big icon reaches into the gap below the status piece. There the dock comes first.
                let (parts, shown) = status::fit(&self.screen, self.parts, signs, self.chip);
                status.step(&shown, parts, widest, mouse.filter(|_| over.is_none()), ready, self.part);
                status.place(low); // before the dock, so that the names above its icons lie on top
                // Also the room of the chip: its number can have gone. Then the row slides to its new place.
                let now = (Some(status.left()), status.room());
                if now != (self.beside, self.chip) {
                    (self.beside, self.chip) = now;
                    self.settle();
                }
            }
            if self.low != Some(low) {
                self.low = Some(low);
                self.base.layer.cloak(self.old.is_some()); // or a larger old one is seen behind the new one
                self.base.layer.place([left, bottom - self.base.frame.h + low], [left, self.top() + low]);
            }
            if self.old.is_some() {
                unsafe { (DwmFlush(), DwmFlush()) }; // Windows needs up to two pictures until a new window has something in it
                self.base.layer.cloak(false);
                self.old = None;
                self.way.start = stage::now();
            }
        }
        *busy |= self.slide.runs() || self.grow.runs() || self.way.runs() || self.drag.is_some() || moves && over.is_some();
        true
    }

    fn press(&mut self, message: u32, window: isize, at: [i32; 2], apps: &mut Apps) {
        if self.press_cards(message, window, at) {
            return;
        }
        // A widget takes the left button itself and knows no other.
        if let Some(list) = self.list.as_mut().filter(|l| l.layer.over as isize == window) {
            let local = list.local(at);
            if let Some(widget) = &mut list.widget {
                if matches!(message, WM_LBUTTONDOWN | WM_LBUTTONUP) {
                    let want = widget.button(&list.screen, message == WM_LBUTTONDOWN, local, stage::now());
                    self.note(want);
                    self.list.iter_mut().for_each(List::read_pin);
                }
                return;
            }
        }
        if self.aside.as_ref().is_some_and(|l| l.layer.over as isize == window) {
            return self.press_aside(message, at);
        }
        if let Some(list) = self.list.as_ref().filter(|l| l.layer.over as isize == window) {
            match (message, list.row(at).map(|row| &list.rows[row].1)) {
                (WM_LBUTTONUP, Some(_)) => self.pick(at, apps),
                (WM_RBUTTONUP, Some(Row::App(app))) => self.show_list(list.item, app.menu()),
                (WM_RBUTTONUP, Some(Row::Small(one))) => {
                    tray::press(one.clone(), true);
                    self.list = None;
                }
                _ => {}
            }
            return;
        }
        if let Some(status) = self.status.as_ref().filter(|s| s.window() == window) {
            let part = status.part(at);
            let own = part.and_then(|p| status.pin(p)).map(|p| serde_json::json!([p.n, [at[0], status.top()]]));
            match message {
                WM_LBUTTONDOWN => {
                    let of = self.list.as_ref().filter(|l| l.item.is_none() && !l.of_widgets()).map(|l| if l.widget.is_some() { Part::Heat } else { Part::Arrow });
                    self.close_list();
                    self.part = part.filter(|_| of != part); // a second click on the same part only closes it
                    // The chip also closes a pinned panel, and that click opens no other.
                    if let Some(pinned) = self.aside.take_if(|l| part == Some(Part::Heat) && l.stays()) {
                        (self.aside, self.part) = (pinned.dismiss(), None);
                    }
                    let fresh = self.small.take().filter(|s| s.at.elapsed() < Duration::from_secs(2));
                    self.small = (self.part == Some(Part::Arrow)).then(|| fresh.unwrap_or_else(|| self.ask()));
                }
                WM_LBUTTONUP if self.part.take() == part => match part {
                    Some(Part::Heat) => {
                        let heat = status.signs.heat.clone();
                        self.show_heat(heat, false);
                    }
                    Some(Part::Arrow) => self.small.iter_mut().for_each(|s| s.clicked = true),
                    Some(Part::Signs) => taskbar::open_signs(self.screen.id, self.status.as_ref().map_or(i32::MAX, |s| s.top())),
                    Some(Part::Clock) => taskbar::open_calendar(self.screen.id),
                    Some(Part::Pin(sign)) => own.into_iter().for_each(|own| free::told(if sign == Sign::Music { "play" } else { "bar" }, own)),
                    None => {}
                },
                WM_RBUTTONDOWN => {
                    self.menu = !self.list.as_ref().is_some_and(|l| l.item.is_none() && l.of_widgets()); // a second click only closes it
                    self.close_list();
                    self.small = None;
                }
                WM_RBUTTONUP if std::mem::take(&mut self.menu) && part.is_some() => match own {
                    Some(own) => free::told("bar", own),
                    None => self.show_list(None, Dock::own_rows()),
                },
                _ => {}
            }
            return;
        }
        if self.base.layer.over as isize != window {
            return;
        }
        let inside = self.contains(at);
        // Icons grow and slide below the mouse. Who did not move it lets go what they pressed.
        let same = self.down.filter(|d| d.0 + 1 == message && (at[0] - d.2).abs() < self.screen.px(SLIPS)).map(|d| d.1);
        let target = same.unwrap_or_else(|| self.seen.spots.at(at[0], gap(self.base.size))).filter(|_| inside);
        if self.drag.is_some() {
            // Every button ends it. An icon that never left its place was clicked with a hand that moved.
            self.let_go(apps);
            if message != WM_LBUTTONUP || self.down.is_none() {
                self.down = None;
                return;
            }
        }
        if matches!(message, WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN) {
            // The right button goes from the windows of an app on to its menu. Every other press on an open panel only closes it.
            self.shut = self.list.as_ref().filter(|l| message != WM_RBUTTONDOWN || List::is_menu(&l.rows)).and_then(|l| l.item);
            // Pictures that came by themselves stay below the finger: the click that lets go decides.
            if message != WM_LBUTTONDOWN || !self.cards_rest(target) {
                self.shut = self.shut.or(self.cards_item().filter(|_| message != WM_RBUTTONDOWN));
                self.close_list();
            }
            self.down = Some((message, target, at[0]));
            return;
        }
        let (down, shut) = (self.down.take(), self.shut.take());
        if !inside || down.map(|d| (d.0, d.1)) != Some((message - 1, target)) {
            return; // only a button that is let go where it was pressed is a click
        }
        match (message, target.map(|t| (t, self.items[t].kind))) {
            (WM_LBUTTONUP, Some((t, _))) if shut != target => self.click(t),
            (WM_MBUTTONUP, Some((t, Kind::App))) => apps::open(&self.items[t].open),
            (WM_RBUTTONUP, Some((t, Kind::App))) => {
                let item = self.items[t].clone();
                if shut != target {
                    self.show_list(Some(t), item.menu());
                }
            }
            // The dock's own places. Each part of the status piece can be off or have no room, this way in is always there. It is also the
            // way out while the icon near the clock is hidden with the taskbar.
            (WM_RBUTTONUP, _) => {
                let left = at[0] < (self.seen.spots.left + self.seen.spots.right) / 2;
                let near = target.unwrap_or(if left { 0 } else { self.items.len() - 1 });
                if shut != Some(near) {
                    self.show_list(Some(near), Dock::own_rows());
                }
            }
            _ => {}
        }
    }

    /// Takes the row at this place, if there is one.
    fn pick(&mut self, at: [i32; 2], apps: &mut Apps) {
        let Some(row) = self.list.as_ref().and_then(|l| l.row(at)) else { return };
        let Some(List { item, rows, .. }) = self.list.take() else { return };
        match rows.into_iter().nth(row).map(|r| r.1) {
            Some(Row::Window(w)) => grow::bring(w),
            Some(Row::App(a)) if a.windows.len() > 1 => self.show_windows(item, &a),
            Some(Row::App(a)) => a.go(),
            Some(Row::Small(one)) => tray::press(one, false),
            Some(Row::New(open)) => apps::open(&open),
            Some(Row::Pin(who, on)) => {
                apps.pin(&who, on);
                self.looked = 0; // so that it shows at once
            }
            Some(Row::Close(all)) => all.into_iter().for_each(apps::close),
            Some(Row::Settings) => app::open_window(),
            Some(Row::Add) => free::ask(),
            Some(Row::Line) | None => {}
        }
    }

    fn ask(&self) -> Asked {
        Asked { at: Instant::now(), answer: tray::ask(self.screen.px(SMALL), theme("SystemUsesLightTheme")), clicked: false }
    }

    /// Shows the small icons as soon as they are read. Without any the arrow still leads to the Windows taskbar.
    fn hear_small(&mut self) {
        let Some(Asked { answer, clicked: true, .. }) = &self.small else { return };
        let Ok(all) = answer.try_recv() else { return };
        self.small = None;
        self.taskbar = all.is_empty();
        if !all.is_empty() {
            self.show_list(None, small_rows(all));
        }
    }

    fn show_list(&mut self, item: Option<usize>, rows: Vec<(String, Row)>) {
        let new = List::new(self, item, rows);
        self.close_list();
        self.list = new;
        self.list.iter().for_each(List::show);
    }

    /// The panel with the temperatures, or none when there is nothing to tell.
    /// `open` is with the last hour and the other numbers.
    fn show_heat(&mut self, heat: Option<Arc<Heat>>, open: bool) {
        // There is one already, pinned or on its way out: it turns round and stays as it was.
        if let Some(mut list) = self.aside.take_if(|l| l.widget.is_some() && l.id == HEAT) {
            if list.leaving() {
                list.back();
            }
            if list.stays() {
                self.aside = Some(list);
            } else {
                self.adopt(list);
            }
            return;
        }
        self.open_widget(HEAT, &serde_json::json!({ "open": open }), &Signs { heat, ..Signs::default() });
    }

    /// The panel of a widget instead of the one there was, or none when it has nothing to show.
    fn open_widget(&mut self, id: &'static str, config: &serde_json::Value, signs: &Signs) {
        self.aside = None;
        self.list = self.made(id, config, signs).and_then(|widget| List::panel(self, widget));
        if let Some(list) = &mut self.list {
            list.id = id;
            list.read_pin();
        }
        self.opened = self.list.is_some();
    }

    /// A new widget, or none when it has nothing to show.
    fn made(&self, id: &str, config: &serde_json::Value, signs: &Signs) -> Option<Instance> {
        let now = stage::now();
        let mut widget = widgets::list::all().make(id, config).ok()?;
        let open = widget.update(signs, now).ok()? != Want::Close && widget.tick(now, self.moves).ok()? != Want::Close;
        open.then_some(widget)
    }

    /// The menu of the status piece and of the dock's own places.
    fn own_rows() -> Vec<(String, Row)> {
        vec![("Add widgets".into(), Row::Add), ("Settings".into(), Row::Settings)]
    }

    /// What `note` does, and it is seen at once.
    #[cfg(test)]
    fn heed(&mut self, want: Result<Want, String>) {
        self.note(want);
        if self.list.as_mut().is_some_and(|l| !l.tidy(stage::now(), &mut false)) {
            self.list = None;
        }
    }

    /// Takes in what a widget wants, the end of the step draws it. An error closes its panel, and nothing else.
    fn note(&mut self, want: Result<Want, String>) {
        let stand = self.stand();
        let Some(list) = &mut self.list else { return };
        list.renew(stand, self.moves);
        if !list.obey(want) {
            self.list = None;
        } else if list.panel.is_some() && list.widget.is_none() {
            self.close_list();
        }
    }

    fn click(&mut self, i: usize) {
        let item = self.items[i].clone();
        match (item.kind, item.windows.as_slice()) {
            (Kind::Start, _) => taskbar::open_start(self.screen.id),
            (Kind::Bin, _) => apps::open_bin(),
            (Kind::Line, _) => {}
            (Kind::App, [one]) if apps::asks(*one) => {}
            (Kind::App, [one]) if grow::in_sight(*one) => grow::minimise(*one),
            (Kind::App, []) => {
                self.motion.starts(&item);
                item.go();
            }
            (Kind::App, [_]) => item.go(),
            (Kind::App, _) => self.show_windows(Some(i), &item),
            (Kind::More, _) => self.show_list(Some(i), item.list()),
        }
    }

    /// Everything that the dock can show while it has these items.
    fn sheet(&self) -> (Sheet, Pics) {
        let (s, base, colours) = (&self.screen, &self.base, self.base.colours);
        let (px, big) = (|v| s.px(v), base.start.big.w);
        let mut sheet = Sheet::new(px(600.0));
        let (one, high) = (px(1.0), base.size * 10 / 13);
        let mut line = Picture::new(2 * one, high);
        line.round_box([0, 0, one, high], 0.0, |_| colours.line[0]);
        line.round_box([one, 0, one, high], 0.0, |_| colours.line[1]);
        let d = px(4.0);
        let mut dot = Picture::new(d, d);
        dot.round_box([0, 0, d, d], d as f32 / 2.0, |_| colours.dot);
        // A round sign at the corner of an app that wants something. The "!" says it too, so nobody needs to see that it is red.
        let d = px(16.0);
        let mut sign = Picture::new(d + 2 * one, d + 2 * one);
        sign.round_box([0, 0, sign.w, sign.h], sign.w as f32 / 2.0, |_| 0xffff_ffff);
        sign.round_box([one, one, d, d], d as f32 / 2.0, |_| 0xffd7_0015);
        sign.round_box([one + px(7.0), one + px(4.0), px(2.0), px(5.0)], 0.0, |_| 0xffff_ffff);
        sign.round_box([one + px(7.0), one + px(10.0), px(2.0), px(2.0)], 0.0, |_| 0xffff_ffff);
        let mut shade = |light: f32| {
            let mut p = Picture::new(big, big);
            let colour = ((light.abs() * 255.0) as u32) << 24 | if light > 0.0 { 0x00ff_ffff } else { 0 };
            p.round_box([0, 0, big, big], big as f32 * CORNER, |_| colour);
            sheet.add(&p)
        };
        let shades = [-0.3, DARK.lit, colours.lit].map(&mut shade);
        let [frame, line, dot, sign] = [&base.frame, &line, &dot, &sign].map(|p| sheet.add(p));
        let names = |i: &Item| label(s, &i.label(), 240.0, colours.label);
        let items = self.items.iter().map(|i| [&i.tile.rest, &i.tile.big, &names(i)].map(|p| sheet.add(p))).collect();
        let ghosts = self.motion.tiles().map(|t| sheet.add(&t.rest)).collect();
        (sheet, Pics { frame, line, dot, sign, shades, items, ghosts })
    }

    /// The pieces of the sheet that make up the dock, from the back to the front, in pixels of its window.
    fn cuts(&self, seen: &Seen) -> Vec<Cut> {
        let (s, spots, pics, size) = (&self.screen, &seen.spots, &self.pics, self.base.size as f32);
        let px = |v| s.px(v) as f32;
        let (from, foot) = (s.area[0], px(ABOVE) + px(PAD) + size);
        let ([x, y, w, h], left, right) = (pics.frame, spots.left - s.px(SIDE) - from, spots.right + s.px(SIDE) - from);
        let half = w / 2;
        let part = |x, w, to: i32, wide: i32| Cut { from: [x, y, w, h], to: [to as f32, 0.0, wide as f32, h as f32], clear: 1.0 };
        let mut all = vec![part(x, half, left, half), part(x + half, 1, left + half, right - left - 2 * half), part(x + half + 1, half, right - half, half)];
        all.extend(self.motion.leaving(&pics.ghosts).map(|(pic, x, w, clear)| Cut { clear, ..Cut::whole(pic, x - from as f32, foot - w, w) }));
        let held = self.drag.map(|d| d.0); // comes last, so it lies above the others
        for i in (0..self.items.len()).filter(|i| Some(*i) != held).chain(held) {
            let (item, [rest, big, _], [x, w]) = (&self.items[i], pics.items[i], spots.items[i]);
            let x = x - from as f32;
            if item.kind == Kind::Line {
                all.push(Cut::whole(pics.line, x.round(), foot - ((size + pics.line[3] as f32) / 2.0).floor(), pics.line[2] as f32));
                continue;
            }
            let [up, clear] = self.motion.icon(item, s.scale);
            all.push(Cut { clear, ..Cut::whole(if w == size { rest } else { big }, x, foot - w - up, w) });
            let shade = match () {
                _ if !seen.lit || seen.down == Some(i) || seen.hover != Some(i) => None,
                _ if item.tile.rest.light() < 0.3 => Some(1), // a black icon cannot get darker
                _ => Some(2),
            };
            all.extend(shade.map(|n: usize| Cut::whole(pics.shades[n], x, foot - w - up, w)));
            let (dark, dot) = (self.motion.dark(item), self.motion.dot(item));
            if dark > 0.0 {
                all.push(Cut { clear: dark, ..Cut::whole(pics.shades[0], x, foot - w - up, w) });
            }
            if dot > 0.0 {
                let d = pics.dot[2] as f32 * (w / size).min(1.0); // it comes with a new icon
                let middle = x + (w - d) / 2.0;
                let left = if w == size { middle.floor() } else { middle };
                all.push(Cut { clear: dot, ..Cut::whole(pics.dot, left, foot + px(7.0) - (d / 2.0).floor(), d) });
            }
            if item.wants {
                all.push(Cut::whole(pics.sign, x + w - px(12.0) - px(1.0), foot - w - up - px(4.0) - px(1.0), pics.sign[2] as f32));
            }
        }
        if let Some(h) = seen.hover.filter(|h| !self.motion.hops(&self.items[*h])) {
            let name = pics.items[h][2];
            let [left, top] = self.name_at(spots.items[h], name);
            all.push(Cut::whole(name, left, top, name[2] as f32));
        }
        all
    }

    /// Where the name of an icon stands on the stage. `spot`: the left side of the icon on the screen, and its width.
    fn name_at(&self, [x, w]: [f32; 2], name: [i32; 4]) -> [f32; 2] {
        let (s, from) = (&self.screen, self.screen.area[0]);
        let left = label_from(s, name[2], (x + w / 2.0) as i32 - from, [0, s.area[2] - from]);
        let foot = s.px(ABOVE) + s.px(PAD) + self.base.size;
        let bottom = (foot as f32 - w).min(s.px(ABOVE) as f32).round() as i32 - s.px(look::SPACES[1]);
        [left as f32, (bottom - name[3]) as f32]
    }

    /// The name that is seen above this icon, on the screen.
    fn name_of(&self, i: usize) -> Option<[f32; 4]> {
        let (spot, name) = (*self.seen.spots.items.get(i)?, self.pics.items.get(i)?[2]);
        let [left, top] = self.name_at(spot, name);
        let [x, y] = [self.screen.area[0], self.top() - self.screen.px(ABOVE)].map(|v| v as f32);
        Some([x + left, y + top, name[2] as f32, name[3] as f32])
    }

    /// Draws the sheet for new items and shows them at rest.
    fn begin(&mut self) -> bool {
        let ((sheet, pics), rest) = (self.sheet(), self.spots_grown(0.0));
        self.pics = pics;
        // For the tests of the whole program: where the dock is at rest.
        unsafe { SetWindowLongPtrW(self.base.layer.over, GWLP_USERDATA, (rest.left & 0xffff | rest.right << 16) as isize) };
        let [left, _, _, bottom] = self.screen.area;
        let fine = self.base.stage.take(&sheet.all, left, bottom - sheet.all.h).is_ok();
        self.way.start = stage::now(); // drawing took a moment, and nothing may have moved in it
        fine && self.paint(Seen { spots: self.spots(), ..Seen::default() })
    }

    fn paint(&mut self, seen: Seen) -> bool {
        let left = self.screen.area[0];
        let sides = [seen.spots.left, seen.spots.right].map(|v| (v - left) as f32);
        let shown = self.base.stage.show(&self.cuts(&seen), if self.base.layer.still.is_some() { sides } else { [0.0; 2] }).is_ok();
        if seen.hover != self.seen.hover {
            self.base.layer.name(&seen.hover.map_or("Drift dock".into(), |h| self.items[h].label()));
        }
        if let Some(g) = &self.base.layer.glass {
            let _ = g.clip.SetLeft(sides[0]).and_then(|_| g.clip.SetRight(sides[1]));
        }
        self.seen = seen;
        shown
    }
}

enum Row {
    Window(isize),
    App(Item),
    Small(Small),
    // The rest is for the menu of an app.
    New(String),
    Pin(Who, bool),
    Close(Vec<isize>),
    Line,
    // The dock's own menu has these.
    /// The library of the free widgets.
    Add,
    /// The window of this app.
    Settings,
}

/// The widget that the chip opens.
const HEAT: &str = "temperatures";

fn small_rows(all: Vec<Small>) -> Vec<(String, Row)> {
    all.into_iter().map(|s| (s.text.clone(), Row::Small(s))).collect()
}

/// The windows of one app, the apps without a place, the menu of an app, the small icons, or a widget. It takes no keyboard, so nothing in front
/// of the person changes.
struct List {
    /// The icon it stands above. None for a part of the status piece.
    item: Option<usize>,
    /// What it shows instead of rows.
    widget: Option<Instance>,
    /// The id of that widget.
    id: &'static str,
    /// Pin and movement, only for a widget. It stays when the widget has gone and the panel only fades.
    panel: Option<pinned::Panel>,
    rows: Vec<(Words, Row)>,
    /// The upper side and the height of each row, from the upper side of the panel.
    places: Vec<[i32; 2]>,
    area: [i32; 4],
    screen: Screen,
    layer: Layer,
    frame: Picture,
    light: bool,
    hover: Option<usize>,
    /// What the rows say, for a screen reader.
    texts: Vec<String>,
    /// The window that was in front when it opened. When another one comes there, the person has gone on.
    front: HWND,
}

impl List {
    fn is_menu(rows: &[(Words, Row)]) -> bool {
        !matches!(rows.first(), Some((_, Row::Window(_) | Row::App(_) | Row::Small(_))))
    }

    /// The dock's own menu.
    fn of_widgets(&self) -> bool {
        matches!(self.rows.first(), Some((_, Row::Add | Row::Settings)))
    }

    /// Where the words start: behind the dot of the window in front, or behind the small icons.
    fn indent<T>(rows: &[(T, Row)]) -> f32 {
        match rows.first() {
            Some((_, Row::Window(_) | Row::App(_))) => 22.0,
            Some((_, Row::Small(_))) => SMALL + 16.0,
            _ => 10.0,
        }
    }

    fn new(dock: &Dock, item: Option<usize>, rows: Vec<(String, Row)>) -> Option<List> {
        let (screen, light) = (dock.screen, theme("SystemUsesLightTheme"));
        let px = |v: f32| screen.px(v);
        // The left side and the width of what it stands above, and where that starts.
        let ([spot, size], below) = match item {
            Some(i) => (dock.seen.spots.items[i].map(|v| v.round() as i32), dock.top()),
            // The parts can be switched off one by one.
            None => [Part::Arrow, Part::Heat, Part::Signs, Part::Clock].into_iter().find_map(|p| dock.status.as_ref()?.spot(p)).or_else(|| dock.status.as_ref()?.first())?,
        };
        let room = below - screen.area[1] - px(60.0);
        let one = (room / rows.len().max(1) as i32).clamp(px(LOW), px(ROW));
        // shortcut: what is still higher than the screen is left out, let it scroll when somebody has so many windows of one app.
        let (texts, longest) = (rows.iter().map(|r| r.0.clone()).collect(), px(360.0) - 2 * px(INSET) - px(List::indent(&rows)) - px(10.0));
        let rows = rows.into_iter().take((room / one).max(1) as usize);
        let rows: Vec<(Words, Row)> = rows.map(|(text, row)| (Words::new(&text, 13.0 * screen.scale, longest.min(px(310.0))), row)).collect();
        let (mut end, mut places) = (px(INSET), vec![]);
        for (_, row) in &rows {
            let high = if matches!(row, Row::Line) { px(BREAK) } else { one };
            places.push([end, high]);
            end += high;
        }
        let wide = rows.iter().map(|r| r.0.w).max().unwrap_or(0) + 2 * px(INSET) + px(List::indent(&rows)) + px(10.0);
        let area = List::area(&screen, [spot, size, below], [wide.clamp(px(200.0), px(360.0)), end + px(INSET)]);
        let mut list = List { item, rows, places, texts, ..List::empty(screen, area, light, crate::look::SMALL) };
        list.paint().then_some(list)
    }

    /// The glass of a panel. None without transparency, or when Windows does not give any.
    fn glass(screen: &Screen, area: [i32; 4], light: bool, round: f32) -> Option<Piece> {
        let tint = if light { 0xd9ff_ffff } else { 0xcc1e_1f26 };
        theme("EnableTransparency").then(|| piece(area, round * screen.scale, tint).ok()).flatten()
    }

    /// What is around and below the picture of a panel of this size.
    fn shadow(screen: &Screen, [w, h]: [i32; 2], light: bool, glass: bool, round: f32) -> Picture {
        let (round, around) = (round * screen.scale, screen.px(30.0));
        // Over glass as good as clear, but it catches the mouse.
        let ground = match glass {
            true => 0x0100_0000,
            false if light => 0xfff2_f2f5,
            false => 0xff26_272e,
        };
        frame(w + 2 * around, h + 2 * around, [around, around, w, h], round, screen.scale, |_, _| ground, colours().edge)
    }

    /// Where a panel of this size stands: above this place, which has a left side, a width and an upper edge.
    fn area(s: &Screen, [spot, size, below]: [i32; 3], [w, h]: [i32; 2]) -> [i32; 4] {
        let first = s.area[0] + s.px(12.0);
        let x = (spot + (size - w) / 2).clamp(first, (s.area[2] - s.px(12.0) - w).max(first));
        [x, below - s.px(10.0) - h, w, h]
    }

    fn empty(screen: Screen, area: [i32; 4], light: bool, round: f32) -> List {
        let over = window(WS_EX_LAYERED | WS_EX_TRANSPARENT, area, "Drift dock");
        let glass = List::glass(&screen, area, light, round);
        let frame = List::shadow(&screen, [area[2], area[3]], light, glass.is_some(), round);
        let layer = Layer { glass, over, still: None };
        let front = stage::front();
        List { item: None, widget: None, id: "", panel: None, rows: vec![], places: vec![], area, screen, layer, frame, light, hover: None, texts: vec![], front }
    }

    /// A widget is only a picture too, so the window has its words as its name, or the name of what is under the mouse.
    fn say(&self) {
        self.layer.name(&self.widget.as_ref().map_or("Drift dock".into(), |widget| widget.label(&self.screen)));
    }

    fn show(&self) {
        let ([x, y, ..], around) = (self.area, self.screen.px(30.0));
        self.layer.place([x - around, y - around], [x, y]);
    }

    /// The small gap to the dock belongs to it, unless it is pinned and stays when the dock goes.
    fn contains(&self, [x, y]: [i32; 2]) -> bool {
        let ([left, top, w, h], y) = (self.area, y - self.low());
        let gap = if self.stays() { 0 } else { self.screen.px(10.0) };
        x >= left && x < left + w && y >= top && y < top + h + gap
    }

    /// From the corner of the panel. None when it is not on it.
    fn local(&self, [x, y]: [i32; 2]) -> Option<[i32; 2]> {
        self.contains([x, y]).then(|| [x - self.area[0], y - self.area[1] - self.low()])
    }

    fn row(&self, at: [i32; 2]) -> Option<usize> {
        let y = at[1] - self.area[1];
        let row = self.places.iter().position(|[top, high]| y >= *top && y < top + high)?;
        (self.contains(at) && !matches!(self.rows[row].1, Row::Line)).then_some(row)
    }

    /// What a widget wants after the mouse moved.
    fn step(&mut self, mouse: Option<[i32; 2]>, now: Instant) -> Option<Result<Want, String>> {
        self.layer.catch(mouse.is_some_and(|m| self.contains(m)));
        let (local, held) = (mouse.and_then(|m| self.local(m)), stage::captured() == self.layer.over);
        if let Some(widget) = &mut self.widget {
            let want = widget.mouse(&self.screen, local, held, now)?;
            if !ends(&want) {
                self.say();
            }
            return Some(want);
        }
        let hover = mouse.and_then(|m| self.row(m));
        if hover != self.hover {
            self.hover = hover;
            match hover {
                Some(h) => self.layer.name(&self.texts[h]),
                None => self.say(),
            }
            self.paint();
        }
        None
    }

    /// None when its widget cannot be drawn.
    fn draw(&self) -> Option<Picture> {
        let px = |v: f32| self.screen.px(v);
        let around = px(30.0);
        let mut p = pinned::cut(&self.frame, [self.area[2] + 2 * around, self.area[3] + 2 * around]);
        if let Some(widget) = &self.widget {
            widget.draw(&self.screen, if self.light { &LIGHT } else { &DARK }, &mut p, [around, around]).ok()?;
            return Some(p);
        }
        let (wide, indent) = (self.area[2] - 2 * px(INSET), px(List::indent(&self.rows)));
        for (i, ((words, row), [top, high])) in self.rows.iter().zip(&self.places).enumerate() {
            let (x, y) = (around + px(INSET), around + top);
            if matches!(row, Row::Line) {
                let (colour, side) = (if self.light { 0x2600_0000 } else { 0x33ff_ffff }, px(10.0));
                p.round_box([x + side, y + high / 2, wide - 2 * side, px(1.0)], 0.0, |_| colour);
                continue;
            }
            let chosen = self.hover == Some(i);
            if chosen {
                p.round_box([x, y, wide, *high], crate::look::ROW_SMALL * self.screen.scale, |_| 0xff0a_64d8);
            }
            let ink = if self.light && !chosen { 0xff1c_1c1e } else { 0xffff_ffff };
            if matches!(row, Row::Window(w) if apps::in_front(*w)) {
                p.round_box([x + px(8.0), y + (high - px(6.0)) / 2, px(6.0), px(6.0)], px(6.0) as f32 / 2.0, |_| ink);
            }
            if let Row::Small(Small { icon, .. }) = row {
                p.put(&icon.rest, x + px(8.0), y + (high - icon.rest.h) / 2);
            }
            words.draw(&mut p, x + indent, y + (high - words.h) / 2, ink);
        }
        Some(p)
    }

    /// A panel only keeps its new picture, `present` shows it. Without its widget it keeps the old one.
    fn paint(&mut self) -> bool {
        if self.panel.is_some() {
            if self.widget.is_none() {
                return true;
            }
            let picture = self.draw();
            return picture.zip(self.panel.as_mut()).map(|(picture, panel)| panel.keep(picture)).is_some();
        }
        let around = self.screen.px(30.0);
        let sides = [self.screen.area[0], self.screen.area[2]];
        self.draw().is_some_and(|p| p.show(self.layer.over, self.area[0] - around, self.area[1] - around, sides))
    }
}

/// Lets the windows of this thread read what Windows has to say to them.
fn hear() {
    unsafe {
        let mut m: MSG = zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&m);
        }
    }
}

pub struct Glass {
    apps: Apps,
    docks: Vec<Dock>,
    /// The widget panel that is pinned, or on its way out. There is never a second one.
    aside: Option<List>,
    /// Hears which windows want attention. Never visible.
    ear: HWND,
    beat: Beat,
    start: Instant,
    /// Before that time it does not look again for a full-screen window under a mouse that rests at the edge.
    later: u64,
    /// The screen whose edge the mouse touches, and since when. u64::MAX once a dock was there: after it the mouse has to come again, or
    /// a dock that left for a film would be back at once.
    pressed: Option<(isize, u64)>,
    /// Moves also when animations are off in Windows.
    pub always: bool,
    pub parts: Parts,
    reader: Reader,
    /// Reads the temperatures while the chip is on.
    heat: Option<heat::Reader>,
    /// Since when the Windows taskbar is back, because somebody wanted it.
    visit: Option<Instant>,
    panel: tray::Forgotten,
    free: free::Free,
    trying: size::Trying,
}

impl Glass {
    /// Draws the dock of every screen once, before the taskbar goes. None when that does not work, and then the taskbar stays.
    pub fn new() -> Option<Glass> {
        let (apps, ear) = (Apps::new()?, window(0, [0; 4], "Drift ear"));
        if ear.is_null() {
            return None;
        }
        unsafe { RegisterShellHookWindow(ear) };
        let (parts, reader) = (Parts::default(), Reader::new());
        let mut glass = Glass { apps, docks: vec![], aside: None, ear, beat: Beat::default(), start: stage::now(), later: 0, pressed: None, always: false, parts, reader, heat: None, visit: None, panel: tray::Forgotten::default(), free: free::Free::new(drift_common::data_dir()), trying: size::Trying::default() };
        // It does very little, but when it moves every picture has to be there in time, also while the computer is busy.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        let signs = stage::signs(&mut glass.reader).into_owned();
        let screens = screens();
        let fine = !screens.is_empty() && screens.into_iter().all(|s| Dock::new(s, parts, &signs, &mut glass.apps, 0).is_some());
        fine.then_some(glass)
    }

    /// Looks after the docks for so long. In between the engine tells the watchdog that it lives, and hears new wishes.
    pub fn work(&mut self, changes: &Changes, bars: &[isize], time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            if self.visit.is_some_and(|since| since.elapsed() > VISIT && !taskbar::visited()) {
                self.visit = None;
            }
            if self.visit.is_none() {
                changes.during(What::Glass, || taskbar::away(bars));
                self.panel.look();
            }
            let busy = self.step();
            hear(); // before the wait: only then Windows sends the new width of the glass, and it belongs to the icons that were just shown
            // While something moves it waits for the next picture of the screen, on two screens for that of the newer dock.
            let moving = grow::moving().or(self.docks.last().map(|d| d.screen.id)).or(self.aside.as_ref().map(|l| l.screen.id)).or(self.free.moving());
            if !busy || !moving.is_some_and(|id| self.beat.wait(windows::Win32::Graphics::Gdi::HMONITOR(id as _))) {
                unsafe { MsgWaitForMultipleObjects(0, null(), 0, if self.docks.is_empty() { 40 } else { 10 }, QS_ALLINPUT) };
            }
            hear();
        }
    }

    /// What the person chose in the settings. The temperatures are not there any more: they are in the bar when their widget is.
    pub fn wish(&mut self, motion: bool, parts: Parts) {
        self.free.before = parts.heat;
        (self.always, self.parts) = (motion, Parts { heat: self.parts.heat, ..parts });
    }

    /// Whether the temperatures are in the bar. Without them a pinned panel fades away.
    fn chip(&mut self, on: bool) {
        if std::mem::replace(&mut self.parts.heat, on) && !on {
            if let Some(list) = self.aside.take_if(|l| !l.leaving()) {
                self.aside = list.dismiss();
            }
        }
    }

    fn step(&mut self) -> bool {
        full::remember();
        if let Some(pins) = self.free.bar() {
            self.chip(pins.iter().any(|p| p.sign == Sign::Temperatures));
        }
        let panel = self.aside.is_some() || self.docks.iter().any(|d| d.list.as_ref().is_some_and(|l| l.widget.is_some()));
        let wants = self.parts.heat || panel || self.free.wants_heat();
        if wants != self.heat.is_some() {
            self.heat = wants.then(heat::Reader::new);
        }
        let now = stage::now().saturating_duration_since(self.start).as_millis() as u64;
        let mouse = stage::mouse();
        let (moves, mut busy, mut lent) = (self.always || stage::animations(), false, false);
        let clicks = if self.visit.is_some() { CLICKS.take() } else { self.docks_step(now, mouse, moves, &mut busy, &mut lent) };
        let there = self.aside.as_ref().is_some_and(|l| self.docks.iter().any(|d| d.screen.id == l.screen.id));
        if self.aside.is_some() && !lent && !there {
            let signs = stage::signs(&mut self.reader);
            pinned::alone(&mut self.aside, &clicks, mouse, &signs, moves, &mut busy);
        }
        desk::room_for(self.parts.icon);
        self.free.step(mouse, &clicks, moves, &mut busy);
        grow::step(&self.docks, moves, &mut busy);
        busy
    }

    /// Brings the docks and gives them their step. Gives the clicks of this step, and in `lent` whether one of them had the pinned panel.
    fn docks_step(&mut self, now: u64, mouse: Option<[i32; 2]>, moves: bool, busy: &mut bool, lent: &mut bool) -> Vec<Click> {
        // The menu leaves a pinned panel as it is.
        let pinned = self.aside.as_ref().is_some_and(List::stays);
        let asked = mouse.filter(|_| ASKED.swap(false, SeqCst) && !pinned).and_then(|m| screen(screen_at(m)));
        let trying = self.trying.runs(self.parts.icon, now);
        let touch = mouse.and_then(touched);
        if touch.map(|s| s.id) != self.pressed.map(|p| p.0) {
            self.pressed = touch.map(|s| (s.id, now));
        }
        let edge = if trying && self.docks.is_empty() { mouse.and_then(|m| screen(screen_at(m))) } else { touch };
        if let Some(s) = asked.or(edge.filter(|_| now >= self.later)) {
            if !self.docks.iter().any(|d| d.screen.id == s.id) {
                let full = stage::full_screen(s.area);
                // Who draws or selects at the edge does not want a dock.
                let holds = full && [VK_LBUTTON, VK_RBUTTON].map(stage::key).contains(&true);
                if let Some(pressed) = self.pressed.as_mut().filter(|p| holds && p.0 == s.id) {
                    pressed.1 = now;
                }
                let ready = self.pressed.filter(|p| p.0 == s.id).map_or(u64::MAX, |p| p.1.saturating_add(PRESSES));
                let hidden = full && (now < ready || !full::may(s.area)) || stage::covered(s.area);
                let dock = if hidden { None } else { Dock::new(s, self.parts, &self.free.signs(&mut self.reader), &mut self.apps, now) };
                match dock {
                    Some(mut dock) => {
                        dock.over_full = full;
                        self.docks.push(dock);
                    }
                    None if holds => {} // the next step looks again
                    None => self.later = if full && now < ready { ready.min(now + 500) } else { now + 500 },
                }
            }
        }
        if let Some(pressed) = self.pressed.as_mut().filter(|p| self.docks.iter().any(|d| d.screen.id == p.0)) {
            pressed.1 = u64::MAX;
        }
        if let Some(dock) = asked.and_then(|s| self.docks.iter_mut().find(|d| d.screen.id == s.id)) {
            // What was pressed while the dock was away does not close the panel again at once.
            let _ = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON].map(stage::key);
            dock.shows.on = true; // the open panel holds it
            dock.moves = moves; // a new dock does not know it yet
            if let Some(open) = dock.list.as_mut().filter(|l| l.widget.is_some()) {
                open.front = stage::front(); // or the closing menu, which was in front, takes it away in the next step
            } else {
                dock.aside = self.aside.take_if(|l| l.screen.id == dock.screen.id);
                dock.show_heat(stage::signs(&mut self.reader).heat.clone(), false);
                self.aside = dock.aside.take().or(self.aside.take());
            }
        }
        let clicks = CLICKS.take();
        if self.docks.is_empty() {
            return clicks;
        }
        let (parts, held, signs, aside) = (self.parts, self.free.holds(), self.free.signs(&mut self.reader), &mut self.aside);
        // Another size changes the dock that is there. It does not go and come again.
        for d in &mut self.docks {
            if (d.parts.icon, d.parts.heat) != (parts.icon, parts.heat) {
                (d.parts.icon, d.parts.heat, d.looked) = (parts.icon, parts.heat, 0);
            }
            if trying || held == Some(d.screen.id) {
                d.shows = Shows { on: true, since: None };
            }
        }
        self.docks.retain(|d| d.parts == parts); // something was switched on or off, so it comes again
        let apps = &mut self.apps;
        self.docks.retain_mut(|d| {
            if let Some(mine) = aside.take_if(|l| l.screen.id == d.screen.id) {
                (d.aside, *lent) = (Some(mine), true);
            }
            let stays = d.step(now, mouse, &clicks, apps, &signs, moves, busy);
            // A dock that goes leaves it, also to finish its fade. Not one that fades on a screen that changed.
            let gone = || screen(d.screen.id) != Some(d.screen);
            if let Some(mine) = d.aside.take().filter(|l| stays || l.stays() || !gone()) {
                *aside = Some(mine);
            }
            stays
        });
        size::tell(&self.docks);
        // A new panel is the only one.
        if let Some(new) = self.docks.iter().position(|d| d.opened) {
            // One that opened pinned is in there itself.
            if self.docks[new].list.is_some() {
                self.aside = None;
            }
            for (i, d) in self.docks.iter_mut().enumerate() {
                d.opened = false;
                if i != new {
                    d.list.take_if(|l| l.panel.is_some());
                    d.close_cards();
                }
            }
        }
        if self.docks.iter().any(|d| d.taskbar) {
            self.docks.clear();
            taskbar::visit();
            self.visit = Some(Instant::now());
        }
        clicks
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        grow::clear();
        unsafe {
            DestroyWindow(self.ear);
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::stage::{Script, SCRIPT};
    use crate::widgets::Event;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture;
    use super::*;
    use crate::apps::invented;

    /// Invented screens, so far away from the real ones that nobody sees a window there. The first one lies, the other stands upright.
    fn far(scale: f32) -> [Screen; 2] {
        // Every test has its own thread. Between two of them Windows would unload its glass, and the next one would crash. In the program signs.rs holds it.
        static HELD: OnceLock<bool> = OnceLock::new();
        HELD.get_or_init(|| unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }.is_ok());
        let all = [([20000, 20000, 22560, 21440], 1), ([22560, 19696, 23640, 21616], 2)].map(|(area, id)| Screen { id, area, scale });
        SCRIPT.with_borrow_mut(|script| script.screens = Some(all.to_vec()));
        all
    }

    fn signs() -> Signs {
        Signs { sound: Some((40, false)), battery: Some((80, true)), clock: "27/12/2026  11:04 PM".into(), day: "Sunday, 27 December 2026".into(), ..Signs::default() }
    }

    /// So many apps, each with one window. Five are pinned.
    fn many(n: usize) -> Apps {
        let names: Vec<String> = (1..=n).map(|n| format!("App number {n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        invented::open(&names.iter().enumerate().map(|(n, name)| (*name, 100 + n as isize, 1 + n as isize % 2)).collect::<Vec<_>>());
        invented::apps(&names[..5.min(n)])
    }

    #[test]
    fn many_apps_stay_on_the_screen_and_every_one_can_be_hit() {
        let mut wrong = vec![];
        for (scale, n) in [1.0, 1.25, 1.5].into_iter().flat_map(|s| [25, 40, 60].map(|n| (s, n))) {
            for s in far(scale) {
                let mut apps = many(n);
                let mut dock = Dock::new(s, Parts::default(), &signs(), &mut apps, 0).expect("a dock");
                let at = format!("{n} apps on screen {} at {scale}", s.id);
                let icons = dock.items.iter().filter(|i| i.kind == Kind::App).count();
                let more = dock.items.iter().find(|i| i.kind == Kind::More).map_or(0, |i| i.more.len());
                println!("{at}: icons of {} px, {icons} have a place, {more} in the list, from {} to {}", dock.base.size, dock.widest()[0] - s.area[0], dock.widest()[2] - s.area[0]);
                assert_eq!(icons + more, n, "{at}");
                let status = dock.status.as_ref().expect("a status piece");
                if status.left() < dock.widest()[2] && status.top() + s.px(44.0) > dock.top() {
                    wrong.push(format!("{at}: the status piece lies on the dock"));
                }
                let rest = dock.spots_grown(0.0);
                for (i, [left, w]) in rest.items.iter().enumerate() {
                    dock.mouse = (left + w / 2.0) as i32;
                    let spots = dock.spots_grown(1.0);
                    if spots.left < s.area[0] || spots.right > s.area[2] {
                        wrong.push(format!("{at}: the dock leaves the screen, mouse on {i}"));
                    }
                    if dock.items[i].kind != Kind::Line && spots.at(dock.mouse, gap(dock.base.size)) != Some(i) {
                        wrong.push(format!("{at}: icon {i} cannot be hit"));
                    }
                }
                dock.mouse = 0;
                if let Some(i) = dock.items.iter().position(|i| i.kind == Kind::More) {
                    let list = List::new(&dock, Some(i), dock.items[i].list()).expect("a list");
                    let [x, y, w, h] = list.area;
                    if x < s.area[0] || x + w > s.area[2] || y < s.area[1] || y + h > dock.top() {
                        wrong.push(format!("{at}: the list is at {x},{y} and {w} x {h}"));
                    }
                    if list.rows.len() != more {
                        wrong.push(format!("{at}: the list has {} of {more} apps", list.rows.len()));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The person saw the clock hang above the end of the dock, like a step.
    #[test]
    fn on_an_upright_screen_the_dock_and_the_clock_stand_in_one_row() {
        let s = far(1.0)[1];
        for n in 1..=16 {
            let mut dock = Dock::new(s, Parts::default(), &signs(), &mut many(n), 0).expect("a dock");
            let ([left, _, right], status) = (dock.widest(), dock.status.as_ref().expect("a status piece"));
            let row = status.top() + s.px(44.0) == s.area[3] - s.px(LIFT);
            println!("{n} apps: icons of {} px, the dock from {} to {}, the clock from {}, one row: {row}", dock.base.size, left - s.area[0], right - s.area[0], status.left() - s.area[0]);
            assert!(row && right <= status.left() && left >= s.area[0], "{n} apps");
            assert!(n > 8 || dock.base.size == s.px(ICON), "{n} apps have room without smaller icons");
            assert!(dock.items.iter().filter(|i| i.kind == Kind::App).count() == n, "{n} apps, and one is missing");
            let rest = dock.spots_grown(0.0);
            assert!(n > 4 || (rest.left + rest.right - s.area[0] - s.area[2]).abs() <= 1, "{n} apps fit in the middle");
            dock.mouse = rest.right - 1;
            assert!(dock.spots_grown(1.0).right <= status_left(&dock), "{n} apps: a grown icon reaches the clock");
        }
    }

    /// A computer with all of its numbers, or one without HWiNFO.
    fn warm(all: bool) -> Signs {
        let whole = [[Some(62), Some(14)], [Some(47), Some(1)], [Some(42), Some(88)], [Some(44), Some(61)], [Some(51), None]];
        let windows = [[None, Some(14)], [None; 2], [None; 2], [None, Some(61)], [None; 2]];
        Signs { heat: Some(heat::tests::invented(if all { whole } else { windows }).into()), ..signs() }
    }

    /// The chip takes room, but never the place of an app, and never that of the status piece.
    #[test]
    fn on_an_upright_screen_the_chip_sends_nothing_out_of_the_row() {
        for (scale, s) in [1.0, 1.25, 1.5].into_iter().map(|scale| (scale, far(scale)[1])) {
            for n in 1..=20 {
                let mut apps = many(n);
                let look = |signs: &Signs, apps: &mut Apps| {
                    let dock = Dock::new(s, Parts::default(), signs, apps, 0).expect("a dock");
                    let status = dock.status.as_ref().expect("a status piece");
                    let row = status.top() + s.px(44.0) == s.area[3] - s.px(LIFT);
                    let icons = dock.items.iter().filter(|i| i.kind == Kind::App).count();
                    assert!(!row || dock.widest()[2] <= status.left() && dock.widest()[0] >= s.area[0], "{n} apps at {scale}: the chip lies on the dock");
                    (row, icons, dock.base.size, status.spot(Part::Heat).is_some())
                };
                let (without, with) = (look(&signs(), &mut apps), look(&warm(true), &mut apps));
                println!("{n} apps at {scale}: without the chip {without:?}, with it {with:?}");
                assert_eq!((without.0, without.1), (with.0, with.1), "{n} apps at {scale}");
                assert!(with.3 || with.2 == without.2, "{n} apps at {scale}: the icons are smaller for nothing");
            }
        }
    }

    #[test]
    fn the_chip_goes_and_comes_with_its_room() {
        let s = far(1.0)[1];
        let (signs, mut apps, mut busy, mut now) = (warm(true), many(5), false, 1000);
        let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
        let chip = |dock: &Dock| dock.status.as_ref().expect("a status piece").spot(Part::Heat).is_some();
        let edge = Some([s.area[0] + 500, s.area[3] - 1]);
        let mut seen = vec![];
        for n in [5, 5, 15, 16, 17, 18, 5, 5] {
            drop(many(n));
            for _ in 0..3 {
                now += LOOKS;
                assert!(dock.step(now, edge, &[], &mut apps, &signs, false, &mut busy));
                let (status, widest) = (dock.status.as_ref().unwrap(), dock.widest());
                assert!(widest[2] <= status.left() || status.top() + s.px(44.0) <= dock.top(), "{n} apps: the status piece lies on the dock");
                assert_eq!(dock.beside, Some(status.left()), "{n} apps");
            }
            seen.push((n, chip(&dock), dock.base.size));
            let fresh = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
            assert_eq!((chip(&fresh), fresh.base.size), (chip(&dock), dock.base.size), "{n} apps: a new dock is the same");
        }
        println!("apps, chip, icons: {seen:?}");
        assert!(seen[0].1 && seen[7] == seen[0]);
    }

    #[test]
    fn the_number_comes_and_goes_while_the_dock_is_there_and_nothing_jumps() {
        for (s, n) in far(1.0).into_iter().flat_map(|s| [5, 8, 9, 14, 15, 16, 18].map(|n| (s, n))) {
            let (mut apps, mut busy, mut now) = (many(n), false, 1000);
            let mut dock = Dock::new(s, Parts::default(), &signs(), &mut apps, 0).expect("a dock");
            let was = dock.status.as_ref().unwrap().top();
            // It comes, goes for a long time, comes again, is a percent (HWiNFO ended), and degrees again.
            for (turn, signs) in [warm(true), signs(), warm(true), warm(false), warm(true), signs()].iter().enumerate() {
                let fresh = Dock::new(s, Parts::default(), signs, &mut apps, 0).expect("a dock");
                let least = dock.base.size.min(fresh.base.size);
                for look in 0..5 {
                    now += if look == 0 { 10 } else { LOOKS }; // the first one is too early to look at the windows again
                    assert!(dock.step(now, Some([s.area[0] + 500, s.area[3] - 1]), &[], &mut apps, signs, false, &mut busy));
                    let status = dock.status.as_ref().unwrap();
                    assert_eq!((status.top(), dock.beside), (was, Some(status.left())), "{n} apps, turn {turn}, look {look}: the status piece jumps");
                    assert!(dock.base.size >= least, "{n} apps, turn {turn}, look {look}: icons of {} px on the way to {}", dock.base.size, fresh.base.size);
                }
                assert_eq!((dock.chip, dock.base.size), (fresh.chip, fresh.base.size), "{n} apps, turn {turn}: a new dock is the same");
            }
        }
    }

    /// The mouse waits at the edge beside the dock, so that no icon grows.
    #[test]
    fn the_row_slides_when_the_chip_comes_or_goes() {
        let s = far(1.0)[1];
        let (mut apps, mut busy, start, mut ms) = (many(5), false, Instant::now(), 0);
        let at = move |ms: u64| SCRIPT.with_borrow_mut(|script| script.now = Some(start + Duration::from_millis(ms)));
        at(ms);
        let mut dock = Dock::new(s, Parts::default(), &warm(true), &mut apps, 0).expect("a dock");
        let mut lefts = |dock: &mut Dock, signs: &Signs| {
            let mut all = vec![(stage::now(), dock.seen.spots.left)];
            for _ in 0..180 {
                ms += 5;
                at(ms);
                assert!(dock.step(1000 + ms, Some([s.area[0] + 5, s.area[3] - 1]), &[], &mut apps, signs, true, &mut busy));
                all.push((stage::now(), dock.seen.spots.left));
            }
            all
        };
        let first = lefts(&mut dock, &warm(true)).last().unwrap().1;
        for (what, signs) in [("goes", signs()), ("comes", warm(true))] {
            let all = lefts(&mut dock, &signs);
            let way = (all.last().unwrap().1 - all[0].1).abs();
            assert!(way >= s.px(15.0), "it {what}: the row moves only {way} px, that is no test");
            for ((before, a), (after, b)) in all.iter().zip(&all[1..]) {
                let most = 3.0 * way as f32 * (*after - *before).as_secs_f32() / SETTLE.as_secs_f32() + 2.0; // it starts three times as fast as on average
                assert!((a - b).abs() as f32 <= most, "it {what}: {} of {way} px in one step", (a - b).abs());
            }
        }
        assert_eq!(dock.seen.spots.left, first, "and back to where it was");
        SCRIPT.take();
    }

    /// The names of the parts with 7 apps and with as many as still have the piece beside them: PICS is the folder. It also tells how much of each name was
    /// behind the dock when it stood in the middle of its part, and the same without the chip, as in the docks before it.
    #[test]
    #[ignore]
    fn names_beside_the_dock() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        for (side, what) in ["wide", "upright"].into_iter().enumerate() {
            for (chip, n) in [(true, 7), (true, 0), (false, 7), (false, 0)] {
                let (s, parts) = (far(1.0)[side], Parts { heat: chip, ..Parts::default() });
                let signs = Signs { battery: Some((78, true)), ..warm(true) };
                let beside = |n: usize| Dock::new(s, parts, &signs, &mut many(n), 0).is_some_and(|d| d.status.as_ref().is_some_and(|p| p.top() > d.top()) && (!chip || d.chip > 0));
                let n = if n > 0 { n } else { (8..60).take_while(|n| beside(*n)).last().unwrap() };
                let (mut apps, mut busy) = (many(n), false);
                let mut dock = Dock::new(s, parts, &signs, &mut apps, 0).expect("a dock");
                for (name, part) in [("chip", Part::Heat), ("arrow", Part::Arrow), ("signs", Part::Signs), ("clock", Part::Clock)] {
                    let Some(([x, w], _)) = dock.status.as_ref().unwrap().spot(part) else { continue };
                    for now in [1000, 1010, 1020] {
                        assert!(dock.step(now, Some([x + w / 2, s.area[3] - 1]), &[], &mut apps, &signs, false, &mut busy));
                    }
                    let (status, right) = (dock.status.as_ref().unwrap(), dock.seen.spots.right);
                    let wide = label(&s, &status.says(part), 400.0, dock.base.colours.label).w;
                    let old = label_from(&s, wide, x + w / 2, [status::from(&s), s.area[2]]);
                    println!("{what}, {n} apps, chip {chip}, {name}: {wide} px wide, in the middle {} px of it were behind the dock", (right - old).max(0));
                    save(&folder.join(format!("{what}-{}-{n:02}-{name}.bmp", if chip { "chip" } else { "without" })), &strip(&dock, &dock.seen, None, "dark", 200));
                }
            }
        }
    }

    #[test]
    fn the_temperatures_stay_on_every_screen_and_above_the_dock() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for (s, all) in far(scale).into_iter().flat_map(|s| [(s, true), (s, false)]) {
                for apps in [8, 16] { // with 16 the chip has no room on the upright screen, and the menu leads there all the same
                    let mut dock = Dock::new(s, Parts::default(), &warm(all), &mut many(apps), 0).expect("a dock");
                    for open in [false, true] {
                        dock.show_heat(warm(all).heat, open);
                        let ([x, y, w, h], at) = (dock.list.as_ref().expect("the panel").area, format!("screen {} at {scale}, all numbers: {all}, open: {open}", s.id));
                        println!("{at}: {w} x {h}");
                        assert!(x >= s.area[0] && x + w <= s.area[2] && y >= s.area[1], "{at}: {x},{y} and {w} x {h}");
                        let below = if x < dock.widest()[2] { dock.top() } else { dock.status.as_ref().unwrap().top() };
                        assert!(y + h < below, "{at}: it lies on the dock");
                    }
                }
            }
        }
    }

    #[test]
    fn a_click_on_the_chip_opens_the_temperatures_and_the_next_one_closes_them() {
        SCRIPT.with_borrow_mut(|script| script.front = Some(1)); // the window that is really in front can change while this runs
        for s in far(1.0) {
            let (signs, mut apps, mut busy, mut now) = (warm(true), many(5), false, 1000);
            let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
            let place = |dock: &Dock, part| {
                let ([x, w], top) = dock.status.as_ref().unwrap().spot(part).expect("this part");
                [x + w / 2, top + 20]
            };
            let window = |dock: &Dock| dock.status.as_ref().unwrap().window();
            let mut step = |dock: &mut Dock, signs: &Signs, at: [i32; 2], clicks: &[Click]| {
                now += RESTS;
                assert!(dock.step(now, Some(at), clicks, &mut apps, signs, false, &mut busy));
                let look = |l: &List| (l.widget.is_some(), unsafe { IsWindowVisible(l.layer.over) } != 0);
                dock.list.as_ref().map(look)
            };
            let edge = [s.area[0] + 500, s.area[3] - 1];
            (0..3).for_each(|_| assert!(step(&mut dock, &signs, edge, &[]).is_none()));
            let (at, me) = (place(&dock, Part::Heat), window(&dock));
            let click = [(WM_LBUTTONDOWN, me, at), (WM_LBUTTONUP, me, at)];
            assert_eq!(step(&mut dock, &signs, at, &click), Some((true, true)), "it opens");
            assert_eq!(unsafe { GetWindowLongPtrW(me as HWND, GWL_EXSTYLE) } & WS_EX_TRANSPARENT as isize, 0, "a click on the chip does not go to the window behind");
            // New numbers come while it is open, and then HWiNFO ends.
            let mut heat = Heat::clone(signs.heat.as_ref().unwrap());
            heat.now[0][0] = Some(100);
            let area = dock.list.as_ref().unwrap().area;
            assert_eq!(step(&mut dock, &Signs { heat: Some(heat.into()), ..signs.clone() }, at, &[]), Some((true, true)));
            let shown = |dock: &Dock| {
                let mut name = [0u16; 2048];
                let n = unsafe { GetWindowTextW(dock.list.as_ref().unwrap().layer.over, name.as_mut_ptr(), name.len() as i32) };
                String::from_utf16_lossy(&name[..n.max(0) as usize])
            };
            let says = |heat: &Heat| format!("Temperatures and use. {}", heat.words());
            let new = Heat { now: { let mut now = signs.heat.as_ref().unwrap().now; now[0][0] = Some(100); now }, ..Heat::clone(signs.heat.as_ref().unwrap()) };
            assert_eq!((shown(&dock), dock.list.as_ref().unwrap().area), (says(&new), area), "the same window, with the new number");
            // The row at the lower end shows everything, and makes it small again.
            let more = |dock: &Dock| {
                let list = dock.list.as_ref().unwrap();
                let ([x, y, w, h], me) = (list.area, list.layer.over as isize);
                let at = [x + w - s.px(60.0), y + h - s.px(22.0)];
                (at, [(WM_LBUTTONDOWN, me, at), (WM_LBUTTONUP, me, at)], [w, h])
            };
            let ((there, press, small), top) = (more(&dock), [area[0] + 20, area[1] + 40]);
            let row = press[0].1;
            assert_eq!(step(&mut dock, &signs, top, &[(WM_LBUTTONDOWN, row, top), (WM_LBUTTONUP, row, top)]), Some((true, true)), "a click on a gauge does nothing");
            assert_eq!(more(&dock).2, small);
            assert_eq!(step(&mut dock, &signs, there, &press), Some((true, true)), "it stays there");
            let (again, press, big) = more(&dock);
            assert!(big[0] > small[0] && big[1] > small[1] && dock.list.as_ref().unwrap().widget.as_ref().unwrap().state()["open"] == true, "{small:?} and then {big:?}");
            // On the upright screen the big panel reaches over the dock, so it stands above that, and the row with it.
            let lifted = if dock.list.as_ref().unwrap().area[0] < dock.widest()[2] { there[1].min(dock.top() - s.px(10.0) - s.px(22.0)) } else { there[1] };
            assert_eq!(again, [there[0], lifted], "the mouse is still on the arrow");
            assert_eq!(step(&mut dock, &signs, again, &press), Some((true, true)));
            assert_eq!(more(&dock).2, small);
            assert_eq!(step(&mut dock, &warm(false), at, &[]), Some((true, true)));
            assert!(shown(&dock) == says(warm(false).heat.as_ref().unwrap()) && dock.list.as_ref().unwrap().area[3] < area[3], "fewer rows");
            assert_eq!(step(&mut dock, &warm(false), at, &[(WM_LBUTTONDOWN, me, at)]), None, "the next click closes it");
            assert_eq!(step(&mut dock, &warm(false), at, &[(WM_LBUTTONUP, me, at)]), None, "and does not open it again");
            assert_eq!(step(&mut dock, &signs, at, &[(WM_LBUTTONDOWN, me, at)]), None);
            let clock = place(&dock, Part::Clock);
            assert_eq!(step(&mut dock, &signs, clock, &[(WM_LBUTTONUP, me, clock)]), None, "let go somewhere else is no click");
            assert_eq!(step(&mut dock, &signs, at, &click), Some((true, true)));
            assert_eq!(step(&mut dock, &Signs { heat: None, ..signs.clone() }, at, &[]), None, "nobody reads any more");
        }
    }

    /// A Glass with invented apps, without the taskbar and the shell hook of Glass::new.
    fn glass(apps: Apps) -> Glass {
        let ear = window(0, [0; 4], "Drift ear");
        Glass { apps, docks: vec![], aside: None, ear, beat: Beat::default(), start: stage::now(), later: 0, pressed: None, always: false, parts: Parts::default(), reader: Reader::new(), heat: None, visit: None, panel: tray::Forgotten::default(), free: free::Free::new(None), trying: Default::default() }
    }

    fn browser() -> full::Filling {
        full::Filling { window: 1, class: "Chrome_WidgetWin_1".into(), exe: r"C:\Apps\Web\web.exe".into() }
    }

    /// A Glass whose first screen shows a film that nobody plays with, and the way to let time go by with the mouse at a place.
    fn over_film() -> (Glass, [Screen; 2], impl FnMut(&mut Glass, u64, [i32; 2])) {
        let s = far(1.0);
        let start = Instant::now();
        full::forget();
        SCRIPT.with_borrow_mut(|script| {
            *script = Script { now: Some(start), mouse: Some([0; 2]), keys: Some(vec![]), front: Some(1), captured: Some(0), screens: script.screens.take(), full: Some(vec![s[0].area]), cover: Some(vec![]), game: Some(stage::FILM), filling: Some(browser()), titled: Some(false), games: Some(vec![]), animations: Some(false), signs: Some(signs()) };
        });
        let mut later = 0;
        let run = move |glass: &mut Glass, ms: u64, at: [i32; 2]| {
            for _ in 0..ms / 20 {
                later += 20;
                SCRIPT.with_borrow_mut(|script| (script.now, script.mouse) = (Some(start + Duration::from_millis(later)), Some(at)));
                glass.step();
            }
        };
        (glass(many(5)), s, run)
    }

    /// The screens with a dock that shows.
    fn shown(glass: &Glass) -> Vec<isize> {
        glass.docks.iter().filter(|d| d.shows.on).map(|d| d.screen.id).collect()
    }

    fn bottom(s: &Screen) -> [i32; 2] {
        [s.area[0] + 500, s.area[3] - 1]
    }

    #[test]
    fn over_a_film_the_dock_comes_only_when_the_mouse_presses_against_the_edge() {
        let (mut glass, s, mut run) = over_film();
        let (edge, middle) = (bottom(&s[0]), [s[0].area[0] + 500, s[0].area[1] + 300]);
        run(&mut glass, 2000, middle);
        assert!(glass.docks.is_empty(), "a still mouse");
        for _ in 0..4 {
            run(&mut glass, 200, edge);
            run(&mut glass, 40, middle);
            assert!(glass.docks.is_empty(), "quick touches do not add up");
        }
        run(&mut glass, 360, edge);
        assert!(shown(&glass).is_empty(), "not yet");
        run(&mut glass, 100, edge);
        assert_eq!(shown(&glass), [s[0].id], "only on the screen of the mouse");
        run(&mut glass, 2000, edge);
        let icons = [(s[0].area[0] + s[0].area[2]) / 2, s[0].area[3] - 30];
        run(&mut glass, 2000, icons);
        assert_eq!(shown(&glass), [s[0].id], "it stays while the mouse is on it");
        run(&mut glass, HIDES + 100, middle);
        assert!(glass.docks.is_empty(), "and goes after the mouse");
    }

    #[test]
    fn over_a_game_or_a_screenshot_no_dock_comes() {
        let (state, pointer, clip, desktop) = stage::FILM;
        let [l, t, r, b] = clip;
        let games = [(3, pointer, clip, desktop), (state, false, clip, desktop), (state, pointer, [l, t, r - 1, b], desktop)];
        for (n, game) in games.into_iter().enumerate() {
            let (mut glass, s, mut run) = over_film();
            let edge = bottom(&s[0]);
            SCRIPT.with_borrow_mut(|script| script.game = Some(game));
            run(&mut glass, 2000, edge);
            assert!(glass.docks.is_empty(), "sign {n}");
            SCRIPT.with_borrow_mut(|script| script.game = Some(stage::FILM));
            run(&mut glass, 700, edge);
            assert_eq!(shown(&glass), [s[0].id], "without sign {n}");
            SCRIPT.with_borrow_mut(|script| script.game = Some(game));
            run(&mut glass, 2000, edge);
            assert!(glass.docks.is_empty(), "sign {n} sends it away");
        }
        let (mut glass, s, mut run) = over_film();
        SCRIPT.with_borrow_mut(|script| script.cover = Some(vec![s[0].area]));
        run(&mut glass, 2000, bottom(&s[0]));
        assert!(glass.docks.is_empty(), "a screenshot");
    }

    /// A game can look like any other window. So a dock comes only over what is surely none.
    #[test]
    fn over_full_screen_the_dock_comes_only_where_it_is_surely_a_normal_app() {
        let own = || full::Filling { class: "Own window".into(), exe: r"C:\Apps\Film\film.exe".into(), ..browser() };
        let of = |class: &str| full::Filling { class: class.into(), ..own() };
        let games = || vec![r"c:\apps\FILM\Film.exe".to_string()];
        let cases = [
            ("a game without a border from its first moment", own(), 0, vec![], false),
            ("one that had a title bar for a moment while it started", own(), 1000, vec![], false),
            ("a window that was a normal one before", own(), 4000, vec![], true),
            ("the same, but Windows knows it as a game", own(), 4000, games(), false),
            ("an app that is made like a browser", browser(), 0, vec![], true),
            ("a game that is made like a browser", full::Filling { exe: own().exe, ..browser() }, 0, games(), false),
            ("a program that Windows does not name", full::Filling { exe: String::new(), ..browser() }, 4000, vec![], false),
            ("another computer", of("TscShellContainerClass"), 4000, vec![], false),
            ("an app from the Store", of("ApplicationFrameWindow"), 4000, vec![], false),
        ];
        for (what, filling, title, games, comes) in cases {
            let (mut glass, s, mut run) = over_film();
            let middle = [s[0].area[0] + 500, s[0].area[1] + 300];
            SCRIPT.with_borrow_mut(|script| (script.full, script.titled, script.filling, script.games) = (Some(vec![]), Some(true), Some(filling), Some(games)));
            run(&mut glass, title, middle);
            SCRIPT.with_borrow_mut(|script| (script.full, script.titled) = (Some(vec![s[0].area]), Some(false)));
            run(&mut glass, 2000, bottom(&s[0]));
            assert_eq!(!shown(&glass).is_empty(), comes, "{what}");
            SCRIPT.with_borrow_mut(|script| script.filling = Some(of("Another")));
            run(&mut glass, 2000, bottom(&s[0]));
            assert!(title > 3000 || glass.docks.is_empty(), "a game that takes the place of {what}");
        }
    }

    #[test]
    fn who_draws_or_selects_at_the_edge_of_a_full_screen_app_gets_no_dock() {
        let (mut glass, s, mut run) = over_film();
        let edge = bottom(&s[0]);
        for button in [VK_LBUTTON, VK_RBUTTON] {
            SCRIPT.with_borrow_mut(|script| script.keys = Some(vec![button]));
            run(&mut glass, 2000, edge);
            assert!(glass.docks.is_empty());
        }
        SCRIPT.with_borrow_mut(|script| script.keys = Some(vec![]));
        run(&mut glass, 300, edge);
        assert!(glass.docks.is_empty(), "the time begins when the button is up");
        run(&mut glass, 200, edge);
        assert_eq!(shown(&glass), [s[0].id]);
    }

    #[test]
    fn a_film_sends_a_dock_away_until_the_mouse_comes_again_and_leaves_the_other_screen_alone() {
        let (mut glass, s, mut run) = over_film();
        run(&mut glass, 200, bottom(&s[1]));
        assert_eq!(shown(&glass), [s[1].id], "no film there, so it comes as always");
        run(&mut glass, HIDES + 100, [s[1].area[0] + 500, s[1].area[1] + 300]);
        SCRIPT.with_borrow_mut(|script| script.full = Some(vec![]));
        run(&mut glass, 200, bottom(&s[0]));
        assert_eq!(shown(&glass), [s[0].id]);
        SCRIPT.with_borrow_mut(|script| script.full = Some(vec![s[0].area]));
        run(&mut glass, 3000, bottom(&s[0]));
        assert!(glass.docks.is_empty(), "the film began under a mouse that rests at the edge");
        run(&mut glass, 40, [s[0].area[0] + 500, s[0].area[1] + 300]);
        run(&mut glass, 1000, bottom(&s[0]));
        assert_eq!(shown(&glass), [s[0].id], "the mouse came again");
    }

    #[test]
    fn a_moment_without_a_window_in_front_closes_nothing() {
        let (mut before, front) = (1 as HWND, |w| SCRIPT.with_borrow_mut(|script| script.front = Some(w)));
        for (w, other) in [(1, false), (0, false), (1, false), (2, true)] {
            front(w);
            assert_eq!(stage::another_in_front(&mut before), other, "{w}");
        }
        // Opened in such a moment: the next window counts as the one before.
        before = null_mut();
        for (w, other) in [(0, false), (3, false), (0, false), (4, true)] {
            front(w);
            assert_eq!(stage::another_in_front(&mut before), other, "{w}");
        }
    }

    /// The whole way through Glass::step: the script has the mouse and the time, and the clicks are real messages to the windows.
    #[test]
    fn a_scripted_glass_opens_the_temperatures_shows_more_and_closes_them() {
        let s = far(1.0)[0];
        let (start, edge, signs) = (Instant::now(), [s.area[0] + 500, s.area[3] - 1], warm(true));
        SCRIPT.with_borrow_mut(|script| {
            *script = Script { now: Some(start), mouse: Some(edge), keys: Some(vec![]), front: Some(1), captured: Some(0), screens: script.screens.take(), full: Some(vec![]), cover: Some(vec![]), game: None, filling: None, titled: None, games: None, animations: Some(false), signs: Some(signs.clone()) };
        });
        let mut glass = glass(many(5));
        let mut later = 0;
        let mut step = |glass: &mut Glass, at: [i32; 2]| {
            later += RESTS;
            SCRIPT.with_borrow_mut(|script| (script.now, script.mouse) = (Some(start + Duration::from_millis(later)), Some(at)));
            glass.step();
        };
        let outside = |area| outside(&s, area);
        (0..3).for_each(|_| step(&mut glass, edge));
        let status = glass.docks.first().expect("a dock").status.as_ref().expect("a status piece");
        let (([x, w], top), chip) = (status.spot(Part::Heat).expect("the chip"), status.window() as HWND);
        let chip_at = [x + w / 2, top + 20];
        step(&mut glass, chip_at);
        click(chip, chip_at);
        step(&mut glass, chip_at);
        let panel = |glass: &Glass| {
            let list = glass.docks[0].list.as_ref().expect("the panel");
            (list.layer.over, list.area)
        };
        let (window, small) = panel(&glass);
        let says = format!("Temperatures and use. {}", signs.heat.as_ref().unwrap().words());
        assert_eq!(seen(window), (says.clone(), outside(small), true, true), "open, and the mouse is not on it");
        let more = [small[0] + small[2] - 60, small[1] + small[3] - 22];
        step(&mut glass, more);
        assert_eq!(seen(window), ("Show more".into(), outside(small), true, false), "the mouse is on the button");
        click(window, more);
        step(&mut glass, more);
        let (window, big) = panel(&glass);
        assert!(big[2] > small[2] && big[3] > small[3], "{small:?} and then {big:?}");
        assert_eq!(seen(window), ("Show less".into(), outside(big), true, false));
        step(&mut glass, chip_at);
        assert_eq!(seen(window), (format!("{says} The lines show the last hour."), outside(big), true, true), "the mouse left it");
        click(chip, chip_at);
        step(&mut glass, chip_at);
        assert!(glass.docks[0].list.is_none() && unsafe { IsWindow(window) } == 0, "closed");
        SCRIPT.take();
    }

    thread_local! {
        /// The presses and releases that a probe got.
        static HEARD: RefCell<Vec<Event>> = const { RefCell::new(vec![]) };
        /// What was asked of a probe, in order.
        static ASKED_OF: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
    }

    /// Grows with every press, and three times more with the time; with "shrink" a press only makes it smaller. With "fail" it fails there, with
    /// "close " before a call it wants to go there, and with "redraw " to be drawn. Several of these have ", " between them.
    struct Probe {
        size: [i32; 2],
        fail: String,
        grows: u8,
    }

    impl Probe {
        /// In place of the widget of the open panel.
        fn put(glass: &mut Glass, fail: &str, size: [i32; 2]) {
            let mut all = widgets::Registry::default();
            all.add(widgets::Entry { id: "probe", name: "Probe", make: Probe::make }).unwrap();
            let probe = all.make("probe", &serde_json::json!({ "fail": fail, "w": size[0], "h": size[1] })).unwrap();
            glass.docks[0].list.as_mut().expect("the panel").widget = Some(probe);
        }

        fn make(config: &serde_json::Value) -> Result<Box<dyn widgets::Widget>, String> {
            let side = |key: &str| config[key].as_i64().unwrap() as i32;
            Ok(Box::new(Probe { size: [side("w"), side("h")], fail: config["fail"].as_str().unwrap().into(), grows: 0 }))
        }

        fn fails(&self, here: &'static str) -> Result<(), String> {
            ASKED_OF.with_borrow_mut(|all| all.push(here));
            if self.does(here) { Err(format!("{here} fails")) } else { Ok(()) }
        }

        fn does(&self, what: &str) -> bool {
            self.fail.split(", ").any(|one| one == what)
        }

        /// What a call gives that has nothing else to do.
        fn answer(&self, here: &str) -> widgets::Want {
            match () {
                _ if self.does(&format!("close {here}")) => widgets::Want::Close,
                _ if self.does(&format!("redraw {here}")) => widgets::Want::Redraw,
                _ => widgets::Want::Nothing,
            }
        }

        fn grow(&mut self) -> widgets::Want {
            self.size = self.size.map(|side| side + 20);
            widgets::Want::Resize
        }
    }

    impl widgets::Widget for Probe {
        fn update(&mut self, _signs: &Signs, _now: Instant) -> Result<widgets::Want, String> {
            self.fails("update")?;
            Ok(self.answer("update"))
        }

        fn tick(&mut self, _now: Instant, _moves: bool) -> Result<widgets::Want, String> {
            self.fails("tick")?;
            if self.grows > 0 {
                self.grows -= 1;
                return Ok(self.grow());
            }
            Ok(if self.fail == "draw" { widgets::Want::Redraw } else { self.answer("tick") })
        }

        fn event(&mut self, event: Event, _now: Instant) -> Result<widgets::Want, String> {
            self.fails("event")?;
            if self.answer("event") != widgets::Want::Nothing {
                return Ok(self.answer("event"));
            }
            if !matches!(event, Event::Hover(_)) {
                HEARD.with_borrow_mut(|all| all.push(event));
            }
            if !matches!(event, Event::Press(_)) {
                return Ok(widgets::Want::Nothing);
            }
            if self.fail == "shrink" {
                self.size = self.size.map(|side| side - 100);
                return Ok(widgets::Want::Resize);
            }
            self.grows = 3;
            Ok(self.grow())
        }

        fn moving(&self) -> bool {
            false
        }

        fn size(&self, _s: &Screen) -> Result<[i32; 2], String> {
            ASKED_OF.with_borrow_mut(|all| all.push("size"));
            Ok(self.size)
        }

        fn state(&self) -> serde_json::Value {
            serde_json::Value::Null
        }

        /// All of it but the upper left corner.
        fn areas(&self, _s: &Screen) -> Vec<widgets::Area> {
            ASKED_OF.with_borrow_mut(|all| all.push("areas"));
            vec![widgets::Area { id: 0, rect: [10, 10, self.size[0] - 10, self.size[1] - 10], name: "Probe".into() }]
        }

        fn draw(&self, _s: &Screen, _c: &Colours, _p: &mut Picture, _at: [i32; 2]) -> Result<(), String> {
            self.fails("draw")
        }

        fn words(&self) -> String {
            ASKED_OF.with_borrow_mut(|all| all.push("words"));
            "Probe".into()
        }
    }

    /// A Glass with a dock, the mouse on the chip, and the temperatures open. `captured` None is the real one. Gives also the way to the next look, the
    /// chip and where it is.
    fn opened(captured: Option<isize>) -> (Glass, impl FnMut(&mut Glass, [i32; 2]), HWND, [i32; 2]) {
        let s = far(1.0)[0];
        let (start, edge) = (Instant::now(), [s.area[0] + 500, s.area[3] - 1]);
        SCRIPT.with_borrow_mut(|script| {
            *script = Script { now: Some(start), mouse: Some(edge), keys: Some(vec![]), front: Some(1), captured, screens: script.screens.take(), full: Some(vec![]), cover: Some(vec![]), game: None, filling: None, titled: None, games: None, animations: Some(false), signs: Some(warm(true)) };
        });
        let mut glass = glass(many(5));
        let mut later = 0;
        let mut step = move |glass: &mut Glass, at: [i32; 2]| {
            later += RESTS;
            SCRIPT.with_borrow_mut(|script| (script.now, script.mouse) = (Some(start + Duration::from_millis(later)), Some(at)));
            glass.step();
        };
        (0..3).for_each(|_| step(&mut glass, edge));
        let status = glass.docks.first().expect("a dock").status.as_ref().expect("a status piece");
        let (([x, w], top), chip) = (status.spot(Part::Heat).expect("the chip"), status.window() as HWND);
        let at = [x + w / 2, top + 20];
        step(&mut glass, at);
        click(chip, at);
        step(&mut glass, at);
        assert!(glass.docks[0].list.is_some(), "open");
        (glass, step, chip, at)
    }

    fn click(w: HWND, at: [i32; 2]) {
        SCRIPT.with_borrow_mut(|script| script.mouse = Some(at));
        unsafe { (SendMessageW(w, WM_LBUTTONDOWN, 0, 0), SendMessageW(w, WM_LBUTTONUP, 0, 0)) };
    }

    /// The name, the place, and whether it is seen and lets the mouse through.
    fn seen(w: HWND) -> (String, [i32; 4], bool, bool) {
        let (mut name, mut r) = ([0u16; 2048], unsafe { zeroed::<RECT>() });
        let n = unsafe { GetWindowTextW(w, name.as_mut_ptr(), name.len() as i32) };
        unsafe { GetWindowRect(w, &mut r) };
        let through = unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) } & WS_EX_TRANSPARENT as isize != 0;
        (String::from_utf16_lossy(&name[..n.max(0) as usize]), [r.left, r.top, r.right, r.bottom], unsafe { IsWindowVisible(w) } != 0, through)
    }

    /// Where the window of a panel with this area is: with its shadow, and cut at the side of the screen.
    fn outside(s: &Screen, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
        let around = s.px(30.0);
        [x - around, y - around, (x + w + around).min(s.area[2]), y + h + around]
    }

    #[test]
    fn a_widget_that_fails_closes_only_its_own_panel() {
        for fail in ["tick", "event", "draw"] {
            let (mut glass, mut step, chip, at) = opened(Some(0));
            let (window, area) = (glass.docks[0].list.as_ref().unwrap().layer.over, glass.docks[0].list.as_ref().unwrap().area);
            Probe::put(&mut glass, fail, [area[2], area[3]]);
            step(&mut glass, [area[0] + 20, area[1] + 20]);
            assert!(glass.docks.len() == 1 && glass.docks[0].list.is_none() && unsafe { IsWindow(window) } == 0, "{fail}: only the panel goes");
            assert!(unsafe { IsWindowVisible(chip) } != 0 && glass.docks[0].status.as_ref().unwrap().window() as HWND == chip, "{fail}: the dock stays");
            step(&mut glass, at);
            click(chip, at);
            step(&mut glass, at);
            let again = glass.docks[0].list.as_ref().expect("open again");
            assert!(seen(again.layer.over).0.starts_with("Temperatures and use. "), "{fail}");
            SCRIPT.take();
        }
    }

    /// With the real capture: a button that is held stays held while the panel changes its size, and the right button does not end it.
    #[test]
    fn a_press_stays_through_new_sizes_and_has_one_release() {
        let (mut glass, mut step, _, _) = opened(None);
        let s = glass.docks[0].screen;
        let panel = |glass: &Glass| {
            let list = glass.docks[0].list.as_ref().expect("the panel");
            (list.layer.over, list.area)
        };
        let (window, first) = panel(&glass);
        Probe::put(&mut glass, "", [first[2], first[3]]);
        let at = [first[0] + first[2] - 20, first[1] + first[3] - 20]; // the lower right corner stays where it is
        step(&mut glass, at);
        HEARD.take();
        unsafe { SendMessageW(window, WM_LBUTTONDOWN, 1, 0) };
        let mut sizes = vec![first];
        for _ in 0..3 {
            step(&mut glass, at);
            let (now, area) = panel(&glass);
            assert!(now == window && unsafe { GetCapture() } == window, "the same window, and it still has the mouse");
            assert_eq!(seen(window), ("Probe".into(), outside(&s, area), true, false));
            sizes.push(area);
        }
        assert!(sizes.windows(2).all(|two| two[1][2] > two[0][2] && two[1][3] > two[0][3]), "{sizes:?}");
        unsafe { (SendMessageW(window, WM_RBUTTONDOWN, 3, 0), SendMessageW(window, WM_RBUTTONUP, 1, 0)) };
        step(&mut glass, at);
        assert!(unsafe { GetCapture() } == window && HEARD.with_borrow(Clone::clone) == [Event::Press(0)], "the left one is still down");
        unsafe { SendMessageW(window, WM_LBUTTONUP, 0, 0) };
        step(&mut glass, at);
        assert!(unsafe { GetCapture() }.is_null());
        assert_eq!(HEARD.take(), [Event::Press(0), Event::Release(Some(0))]);
        SCRIPT.take();
    }

    #[test]
    fn after_an_end_nothing_more_is_asked_of_a_widget() {
        let cases = [
            ("event", "event", true),
            ("close event", "event", true),
            ("update", "update", false),
            ("close update", "update", false),
            // Also when a call before the end wanted to be drawn.
            ("redraw update, tick", "tick", false),
            ("redraw update, close tick", "tick", false),
            ("redraw event, update", "update", true),
            ("redraw event, close tick", "tick", true),
        ];
        for (fail, last, hover) in cases {
            let (mut glass, mut step, _, at) = opened(Some(0));
            let area = glass.docks[0].list.as_ref().unwrap().area;
            Probe::put(&mut glass, fail, [area[2], area[3]]);
            ASKED_OF.take();
            step(&mut glass, if hover { [area[0] + 20, area[1] + 20] } else { at });
            assert!(glass.docks[0].list.is_none(), "{fail}");
            let asked = ASKED_OF.take();
            assert_eq!(asked.last(), Some(&last), "{fail}: {asked:?}");
            SCRIPT.take();
        }
    }

    /// The whole dock with the real capture and scripted keys: a press on the panel is never a click outside it.
    #[test]
    fn a_press_on_the_panel_is_never_a_click_outside() {
        let (mut glass, mut step, _, _) = opened(None);
        let keys = |down: &[u16]| SCRIPT.with_borrow_mut(|script| script.keys = Some(down.to_vec()));
        let s = glass.docks[0].screen;
        let far_away = [s.area[0] + 500, s.area[1] + 100];
        let panel = |glass: &Glass| glass.docks[0].list.as_ref().map(|list| (list.layer.over, list.area));
        let (window, first) = panel(&glass).expect("the panel");
        // Held while the panel shrinks away from the mouse, let go, and one more look.
        Probe::put(&mut glass, "shrink", [first[2], first[3]]);
        let at = [first[0] + 20, first[1] + 20];
        step(&mut glass, at);
        keys(&[VK_LBUTTON]);
        unsafe { SendMessageW(window, WM_LBUTTONDOWN, 1, 0) };
        step(&mut glass, at);
        let small = panel(&glass).expect("held: it stays").1;
        assert!(at[0] < small[0] && at[1] < small[1], "the mouse is beside it now");
        keys(&[]);
        unsafe { SendMessageW(window, WM_LBUTTONUP, 0, 0) };
        step(&mut glass, at);
        step(&mut glass, at);
        assert!(panel(&glass).is_some(), "let go: it stays");
        // Down and up between two looks: the key still says that it was pressed.
        Probe::put(&mut glass, "shrink", [first[2], first[3]]);
        glass.docks[0].heed(Ok(widgets::Want::Resize)); // large again
        step(&mut glass, at);
        keys(&[VK_LBUTTON]);
        click(window, at);
        step(&mut glass, at);
        keys(&[]);
        let small = panel(&glass).expect("a quick click: it stays").1;
        assert!(at[0] < small[0] && at[1] < small[1]);
        // Held and dragged out.
        let at = [small[0] + 20, small[1] + 20];
        step(&mut glass, at);
        keys(&[VK_LBUTTON]);
        SCRIPT.with_borrow_mut(|script| script.mouse = Some(at));
        unsafe { SendMessageW(window, WM_LBUTTONDOWN, 1, 0) };
        step(&mut glass, far_away);
        step(&mut glass, far_away);
        assert!(panel(&glass).is_some(), "dragged out: it stays");
        unsafe { SendMessageW(window, WM_LBUTTONUP, 0, 0) };
        step(&mut glass, far_away);
        keys(&[]);
        step(&mut glass, far_away);
        assert!(panel(&glass).is_some(), "let go outside: it stays");
        // A new click beside the panel.
        keys(&[VK_LBUTTON]);
        step(&mut glass, far_away);
        assert!(panel(&glass).is_none(), "a click outside closes it");
        SCRIPT.take();
    }

    fn status_left(dock: &Dock) -> i32 {
        dock.status.as_ref().map_or(i32::MAX, Status::left)
    }

    #[test]
    fn forty_small_icons_stay_on_every_screen() {
        let mut wrong = vec![];
        for (scale, n) in [1.0, 1.25, 1.5].into_iter().flat_map(|s| [1, 12, 40].map(|n| (s, n))) {
            for s in far(scale) {
                let dock = Dock::new(s, Parts::default(), &signs(), &mut many(8), 0).expect("a dock");
                let small = (1..=n).map(|n| Small::invented(&format!("Small icon {n}, with a long name that does not fit into the list in any way"), s.px(SMALL))).collect();
                let list = List::new(&dock, None, small_rows(small)).expect("a list");
                let [x, y, w, h] = list.area;
                let name = list.rows.iter().map(|r| r.0.w).max().unwrap_or(0);
                if s.px(INSET) + s.px(List::indent(&list.rows)) + name > w - s.px(INSET) - s.px(10.0) {
                    wrong.push(format!("{n} on screen {} at {scale}: the longest name runs into the end of its row", s.id));
                }
                if list.rows.len() != n || x < s.area[0] || x + w > s.area[2] || y < s.area[1] || y + h > s.area[3] {
                    wrong.push(format!("{n} on screen {} at {scale}: {} rows at {x},{y} and {w} x {h}", s.id, list.rows.len()));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_dock_with_smaller_icons_does_not_go_before_the_new_one_is_there() {
        let s = far(1.0)[1];
        let mut apps = many(12);
        let mut dock = Dock::new(s, Parts::default(), &signs(), &mut apps, 0).expect("a dock");
        let (window, size) = (dock.base.layer.over, dock.base.size);
        invented::OPEN.with_borrow_mut(|all| all.as_mut().unwrap().push((invented::who("One more"), 999, 1)));
        assert!(dock.refresh(&mut apps, &signs()) && dock.base.size < size, "the icons have to get smaller for one more app");
        assert!(unsafe { IsWindow(window) } != 0, "for some pictures nothing is there");
        let (mut busy, edge) = (false, Some([s.area[0] + 500, s.area[3] - 1]));
        for now in [1000, 1000 + RESTS, 1010 + RESTS] {
            assert!(dock.step(now, edge, &[], &mut apps, &signs(), false, &mut busy));
        }
        assert!(unsafe { IsWindow(window) } == 0 && dock.low == Some(0), "and then only the new one");
    }

    #[test]
    /// Needs the normal desktop: on a hidden one no window is ever in front.
    fn windows_makes_the_glass_when_another_window_comes_to_the_front() {
        for s in far(1.0) {
            let (mut apps, signs, mut busy) = (many(8), signs(), false);
            let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
            let edge = Some([s.area[0] + 500, s.area[3] - 1]);
            let mut turn = |dock: &mut Dock, now| assert!(dock.step(now, edge, &[], &mut apps, &signs, false, &mut busy));
            // The window that is really in front can change while this runs.
            let same = |dock: &mut Dock| dock.behind.iter_mut().for_each(|b| b.1 = unsafe { GetForegroundWindow() });
            for now in [1000, 1000 + RESTS] {
                same(&mut dock);
                turn(&mut dock, now);
            }
            let glass = |dock: &Dock| {
                let of = |l: &Layer| (l.still.is_some(), l.glass.is_some());
                [of(&dock.base.layer), of(&dock.status.as_ref().expect("a status piece").layer)]
            };
            assert_eq!(glass(&dock), [(true, false); 2], "it comes with a picture of what is behind it");
            same(&mut dock);
            turn(&mut dock, 1010 + RESTS);
            assert_eq!(glass(&dock), [(true, false); 2], "and keeps it while the same window is in front");
            dock.behind.as_mut().expect("a picture").1 = 1 as HWND; // as if it had been another one
            turn(&mut dock, 1020 + RESTS);
            assert_eq!(glass(&dock), [(false, true); 2]);
            let window = dock.base.layer.glass.as_ref().unwrap().window;
            assert!(unsafe { IsWindowVisible(window) } != 0 && dock.behind.is_none());
            // Icons of another size need new windows. They get the glass of Windows at once.
            let size = dock.base.size;
            drop(many(12));
            assert!(dock.refresh(&mut apps, &signs) && (s.id == 1 || dock.base.size < size));
            assert_eq!(glass(&dock)[0], (false, true));
        }
    }

    #[test]
    fn the_app_in_front_never_needs_attention() {
        let shell = unsafe { RegisterWindowMessageW(wide("SHELLHOOK").as_ptr()) };
        let flashes = |w: isize| unsafe { on_message(null_mut(), shell, (HSHELL_REDRAW | HSHELL_HIGHBIT) as usize, w) };
        flashes(7);
        flashes(unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) } as isize);
        assert_eq!(WANTS.take(), [7], "it is in front already, so nothing would take its sign away again");
    }

    #[test]
    fn it_comes_after_a_short_rest_and_goes_after_a_longer_one() {
        let mut s = Shows::default();
        assert!(!s.step(0, true) && !s.step(RESTS - 1, true), "only passing by");
        assert!(!s.step(90, false) && !s.step(100, true) && !s.step(99 + RESTS, true), "the time starts again");
        assert!(s.step(100 + RESTS, true));
        assert!(s.step(300, false) && s.step(699, false), "still there");
        assert!(s.step(700, true) && s.step(800, false) && s.step(1199, false), "came back in time");
        assert!(!s.step(1200, false));
    }

    #[test]
    fn a_move_can_turn_round_without_a_jump() {
        // As if it had started so long ago.
        let at = |m: &Move, ms: u64| Move { start: Instant::now() - Duration::from_millis(ms), ..*m };
        let mut m = Move::new();
        m.go(1.0, Duration::from_secs(1));
        let way: Vec<f32> = (0..100).map(|n| at(&m, n * 10).now()).collect();
        assert!(way.windows(2).all(|w| w[0] <= w[1]) && way[0] < 0.01 && (0.99..=1.0).contains(&way[99]), "it never goes back: {way:.2?}");
        // In the middle of its way up it has to turn round.
        let mut m = at(&m, 150);
        let [before, up] = m.look();
        m.go(0.0, Duration::from_secs(1));
        let [after, still] = m.look();
        assert!((0.2..0.5).contains(&before) && (after - before).abs() < 0.01, "no jump: {before} -> {after}");
        assert!(up > 1.0 && (still - up).abs() < 0.1 * up, "it keeps its speed: {up} -> {still}");
        let way: Vec<f32> = (0..100).map(|n| at(&m, n * 10).now()).collect();
        assert!(way.iter().all(|v| (0.0..1.0).contains(v)) && way[99] < 0.01, "{way:.2?}");
        let end = at(&m, 1000);
        assert!(end.now() == 0.0 && !end.runs());
        m.go(1.0, Duration::ZERO);
        assert_eq!(m.now(), 1.0, "at once when animations are off");
    }

    #[test]
    fn icons_grow_in_one_smooth_curve_and_the_one_under_the_mouse_stays_there() {
        for (far, want) in [(0.0, 1.0), (1.0, 0.45), (2.0, 0.1), (3.0, 0.0), (9.0, 0.0)] {
            assert!((near(far) - want).abs() < 0.001, "{far}: {}", near(far));
        }
        assert!((0..60).all(|n| near(n as f32 / 20.0) >= near((n + 1) as f32 / 20.0)));
        let widths = [52, 52, 52, 52, 52, 52, 1, 52];
        let rest = Spots::new(&widths, [52, 10, 8], 1280, 0, 0.0);
        assert_eq!(rest.right - rest.left, 2 * 10 + 7 * 52 + 1 + 7 * 8);
        assert!((rest.left + rest.right - 2560).abs() == 1, "an odd width is half a pixel off the middle, and no more");
        for x in rest.left..rest.right {
            let grown = Spots::new(&widths, [52, 10, 8], 1280, x, 1.0);
            assert!(grown.left <= x && x < grown.right);
            if let Some(i) = rest.items.iter().position(|[left, w]| x as f32 >= *left && (x as f32) < left + w) {
                assert_eq!(grown.at(x, 8), Some(i), "at {x}");
            }
        }
        let on = rest.items[3][0] as i32 + 26;
        let sizes: Vec<f32> = Spots::new(&widths, [52, 10, 8], 1280, on, 1.0).items.iter().map(|i| (i[1] * 10.0).round() / 10.0).collect();
        assert_eq!(sizes, [52.0, 54.1, 61.4, 72.8, 61.4, 54.1, 1.0, 52.0]);
        assert!(rest.items.iter().flatten().all(|v| v.fract() == 0.0), "at rest everything is on whole pixels, or it would be soft");
    }

    #[test]
    fn icons_make_room_without_going_too_far() {
        let goal = Spots::new(&[52; 4], [52, 10, 8], 1280, 0, 0.0);
        let mut seen = goal.clone();
        seen.items.swap(1, 2);
        (seen.left, seen.right) = (seen.left + 30, seen.right - 30); // one app less until now
        let late = goal.late(&seen);
        let at = |part| {
            let mut spots = goal.clone();
            spots.shift(&late, part);
            spots
        };
        assert_eq!((at(1.0), at(0.0)), (seen, goal.clone()), "it starts where it was seen, and ends in its place");
        assert_eq!((at(0.5).items[1][0], at(0.5).left), ((goal.items[1][0] + goal.items[2][0]) / 2.0, goal.left + 15), "and half way it is in the middle");
    }

    #[test]
    fn an_app_that_opens_or_closes_moves_the_others_and_nothing_jumps() {
        // On the upright screen all icons get smaller with the ninth app. The mouse rests away from the icons, and then on one of them.
        for (s, n, on) in far(1.0).into_iter().zip([10, 8]).flat_map(|(s, n)| [(s, n, false), (s, n, true)]) {
            let (at, signs, mut busy, mut now) = (format!("{n} apps on screen {}, on an icon {on}", s.id), signs(), false, 1000);
            let mut apps = many(n);
            let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
            let icon = dock.spots_grown(0.0).items[4][0] as i32 + 20;
            let mouse = Some(if on { [icon, s.area[3] - 1] } else { [s.area[0] + 5, s.area[3] - 1] });
            let mut turn = |dock: &mut Dock, apps: &mut Apps, ms| {
                now += ms;
                assert!(dock.step(now, mouse, &[], apps, &signs, true, &mut busy));
            };
            (0..2).for_each(|_| turn(&mut dock, &mut apps, RESTS));
            for _ in 0..2 {
                std::thread::sleep(SLIDE); // it comes, and then the icons grow
                turn(&mut dock, &mut apps, 10);
            }
            for open in [n + 1, n] {
                let old = dock.seen.spots.clone();
                drop(many(open)); // so many are open now
                assert!(dock.refresh(&mut apps, &signs));
                let new = dock.seen.spots.clone();
                assert!(new.items.len() != old.items.len() && dock.way.runs(), "{at}: it has to see the change");
                // Start, one of the first apps and the bin at the end were there before.
                for (a, b) in [(0, 0), (4, 4), (old.items.len() - 1, new.items.len() - 1)] {
                    let (a, b) = (old.items[a], new.items[b]);
                    assert!((a[0] - b[0]).abs() < 6.0 && (a[1] - b[1]).abs() < 3.0, "{at}: {a:?} jumps to {b:?}");
                }
                assert!((old.left - new.left).abs() < 6 && (old.right - new.right).abs() < 6, "{at}: the dock itself jumps");
                assert!(open == n || new.items[open][1] < 10.0, "{at}: the new icon starts small: {:?}", new.items[open]);
                std::thread::sleep(SETTLE);
                turn(&mut dock, &mut apps, 10);
                std::thread::sleep(SETTLE); // new windows for icons of another size start it once more
                turn(&mut dock, &mut apps, 10);
                assert!(dock.seen.spots == dock.spots_grown(on as u8 as f32) && !dock.way.runs(), "{at}: and then everything is in its place");
            }
        }
    }

    #[test]
    fn the_menu_offers_only_what_is_possible() {
        let tile = Arc::new(Tile::blank(16, true));
        let words = |pinned, open: &str, windows| {
            let app = Item { open: open.into(), pinned, windows, ..Item::own(Kind::App, "Mail", &tile) };
            app.menu().into_iter().map(|r| r.0).collect::<Vec<_>>().join("|")
        };
        assert_eq!(words(true, "a", vec![]), "Open|Unpin from dock");
        assert_eq!(words(false, "a", vec![1]), "New window|Pin to dock||Close window");
        assert_eq!(words(true, "a", vec![1, 2, 3]), "New window|Unpin from dock||Close \u{201c}Mail\u{201d}|Close all 3 windows");
        assert_eq!(words(false, "", vec![1]), "Close window", "a protected program");
        assert_eq!(words(true, "", vec![]), "Unpin from dock", "its program is gone, and there has to be a way to get rid of it");
    }

    #[test]
    fn many_apps_get_smaller_icons_and_only_then_a_list() {
        let fits = |apps, wide, scale| fits(apps, wide - 24, 0.84, scale, 52);
        assert_eq!([78, 52, 39, 32].map(gap), [18, 12, 9, 7], "the gaps shrink with the icons");
        assert_eq!(fits(20, 2560, 1.0), (52, 20));
        assert_eq!(fits(13, 1080, 1.0), (52, 13));
        assert_eq!(fits(14, 1080, 1.0), (50, 14));
        assert_eq!(fits(20, 1080, 1.0), (36, 20));
        assert_eq!(fits(30, 1080, 1.0), (32, 22), "Start, 22 apps, the list and the bin");
        assert_eq!(fits(0, 1080, 1.5), (78, 0));
    }

    /// Draws what a person sees, into files and not on the screen: cargo test -p drift-taskbar pictures -- --ignored
    /// What is behind the glass is blurred here with simple means. Windows does it better.
    #[test]
    #[ignore]
    fn pictures() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        std::env::set_var("DRIFT_DATA", &folder); // or the list of the pinned apps would go into the real profile
        let mut apps = Apps::new().expect("the shell answers");
        let start = Instant::now();
        for _ in 0..1000 {
            let _ = (stage::mouse().and_then(touched), taskbar::first());
        }
        println!("one look while it is hidden: {:?}", start.elapsed() / 1000);
        let (kind, clear) = (kind(), theme("EnableTransparency"));
        for (n, s) in screens().into_iter().enumerate() {
            let first = Instant::now();
            let (parts, signs) = (Parts::default(), Signs::default());
            drop(Dock::new(s, parts, &signs, &mut apps, 0));
            let again = Instant::now();
            let mut dock = Dock::new(s, parts, &signs, &mut apps, 0).expect("a dock");
            println!("dock {n}: {:?}, again {:?}", again - first, again.elapsed());
            let hover = 3; // Start is the first one
            dock.items[hover - 1].wants = true;
            dock.mouse = dock.seen.spots.items[hover][0] as i32 + dock.base.size / 2;
            assert!(dock.begin());
            // The edge and the shadow come in three pieces, and look as if they were drawn in one.
            let (p, above) = (seen_from(&dock, &Seen { spots: dock.spots_grown(0.0), ..Seen::default() }), s.px(ABOVE + 4.0));
            let inside = [s.px(SIDE), s.px(ABOVE), p.w - 2 * s.px(SIDE), dock.base.size + s.px(PAD) + s.px(FEET)];
            let ground = dock.base.layer.ground(dock.base.colours.plain);
            let whole = frame(p.w, p.h, inside, ROUND * s.scale, s.scale, |_, _| ground, dock.base.colours.edge);
            assert!(p.px[..(p.w * above) as usize] == whole.px[..(p.w * above) as usize]);
            for ground in ["dark", "bright", "white"] {
                for (name, grow) in [("rest", 0.0), ("lit", 0.0), ("grown", 1.0)] {
                    dock.grow.go(grow, Duration::ZERO);
                    let seen = Seen { spots: dock.spots(), hover: (name != "rest").then_some(hover), down: None, lit: name == "lit" };
                    let p = seen_from(&dock, &seen);
                    let glass = [s.px(SIDE), s.px(ABOVE), seen.spots.right - seen.spots.left, p.h - s.px(ABOVE) - s.px(LIFT)];
                    let glass = if clear { glass } else { [0; 4] };
                    save(&folder.join(format!("{kind}{name}-{ground}-{n}.bmp")), &behind(&p, ground, glass, ROUND * s.scale, dock.base.colours.tint));
                }
            }
            let titles = ["Inbox (3) - Mail", "Quarterly numbers and the plan for next year, final version", "New tab"];
            dock.items[hover].more = titles.iter().map(|t| Item::own(Kind::App, t, &dock.base.more)).collect();
            dock.items[hover].kind = Kind::More;
            let app = Item { open: "a".into(), windows: vec![1, 2, 3], ..Item::own(Kind::App, "Inbox (3) - Mail", &dock.base.more) };
            for (light, what) in ["list", "menu", "small"].into_iter().flat_map(|what| [(false, what), (true, what)]) {
                let (at, rows) = match what {
                    "list" => (Some(hover), dock.items[hover].list()),
                    "menu" => (Some(hover), app.menu()),
                    _ => (None, small_rows(tray::ask(s.px(SMALL), light).recv().expect("the small icons"))),
                };
                let mut list = List::new(&dock, at, rows).expect("a list");
                if !clear && light != list.light {
                    continue;
                }
                (list.light, list.hover) = (light, Some(1));
                let glass = [s.px(30.0), s.px(30.0), list.area[2], list.area[3]];
                let tint = if light { 0xd9ff_ffff } else { 0xcc1e_1f26 };
                let glass = if clear { glass } else { [0; 4] };
                let name = format!("{kind}{what}-{}-{n}.bmp", if light { "light" } else { "dark" });
                save(&folder.join(name), &behind(&list.draw().expect("a picture"), "bright", glass, 14.0 * s.scale, tint));
            }
        }
    }

    /// The chip and its panel as a person sees them, on both screens, on three grounds: with all numbers, too hot, warm, and without HWiNFO.
    /// PICS=folder, and SystemUsesLightTheme=1 for the light ones.
    #[test]
    #[ignore]
    fn pictures_of_the_temperatures() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let cases = [
            ("cool", warm(true)),
            ("hot", Signs { heat: Some(heat::tests::invented([[Some(100), Some(100)], [Some(78), Some(97)], [Some(71), Some(100)], [Some(80), Some(99)], [Some(86), None]]).into()), ..signs() }),
            ("windows", warm(false)),
            ("missing", Signs { heat: Some(heat::tests::invented([[None, Some(14)], [Some(47), None], [None; 2], [Some(44), Some(61)], [None; 2]]).into()), ..signs() }),
            ("long", Signs { heat: Some(Heat { free: vec![('C', 1023), ('D', 11_000)], ..heat::tests::invented([[Some(104), Some(100)], [Some(100), Some(100)], [Some(100), Some(100)], [Some(100), Some(100)], [Some(100), None]]) }.into()), ..signs() }),
        ];
        for ((name, signs), ground) in cases.iter().flat_map(|case| ["dark", "bright", "white"].map(|ground| (case, ground))) {
            for (s, wide) in [1.0, 1.5].into_iter().flat_map(|scale| far(scale).into_iter().zip(if scale == 1.0 { ["wide", "upright"] } else { ["wide-150", "upright-150"] })) {
                SCRIPT.with_borrow_mut(|script| script.screens = Some(vec![s]));
                let mut dock = Dock::new(s, Parts::default(), signs, &mut many(9), 0).expect("a dock");
                for (open, more) in [(false, "small"), (true, "open")] {
                    dock.show_heat(signs.heat.clone(), open);
                    if ground == "bright" {
                        let l = dock.list.as_mut().expect("the panel");
                        let (screen, low) = (l.screen, l.area[3] - 10);
                        l.widget.as_mut().expect("a widget").mouse(&screen, Some([20, low]), false, Instant::now()); // on the row at the lower end
                    }
                    let seen = Seen { spots: dock.spots(), ..Seen::default() };
                    let all = strip(&dock, &seen, dock.list.as_ref(), ground, s.px(560.0));
                    let mut part = Picture::new(s.px(1080.0).min(all.w), all.h);
                    part.put(&all, part.w - all.w, 0); // the right end
                    save(&folder.join(format!("{}heat-{name}-{ground}-{wide}-{more}.bmp", kind())), &part);
                    // Some of them also with the pin in, at the end of its movement.
                    if *name == "cool" && ground != "bright" {
                        let l = dock.list.as_mut().expect("the panel");
                        let pin = [l.area[2] - s.px(22.0), l.area[3] - s.px(22.0)];
                        let (screen, widget) = (l.screen, l.widget.as_mut().expect("a widget"));
                        for down in [true, false] {
                            widget.button(&screen, down, Some(pin), stage::now()).expect("the pin");
                        }
                        assert_eq!(widget.state()["pinned"], true);
                        widget.tick(stage::now(), false).expect("still there");
                        l.read_pin();
                        let mut part = Picture::new(part.w, part.h);
                        let all = strip(&dock, &seen, dock.list.as_ref(), ground, s.px(560.0));
                        part.put(&all, part.w - all.w, 0);
                        save(&folder.join(format!("{}heat-{name}-{ground}-{wide}-{more}-pinned.bmp", kind())), &part);
                    }
                }
            }
        }
    }

    /// The dock's own menu, above the status piece and above both ends.
    #[test]
    #[ignore]
    fn pictures_of_the_widget_menu() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let signs = warm(true);
        for scale in [1.0, 1.5, 2.0] {
            for ((s, wide), ground) in far(scale).into_iter().zip(["wide", "upright"]).flat_map(|s| ["dark", "white"].map(|ground| (s, ground))) {
                let mut dock = Dock::new(s, Parts::default(), &signs, &mut many(9), 0).expect("a dock");
                for name in ["status", "start", "end"] {
                    let item = match name { "start" => Some(0), "end" => Some(dock.items.len() - 1), _ => None };
                    dock.list = List::new(&dock, item, Dock::own_rows());
                    let l = dock.list.as_mut().expect("the menu");
                    assert!(l.area[0] >= s.area[0] && l.area[0] + l.area[2] <= s.area[2], "{:?} at {scale}", l.area);
                    l.hover = (name == "status").then_some(0);
                    let seen = Seen { spots: dock.spots(), ..Seen::default() };
                    let all = strip(&dock, &seen, dock.list.as_ref(), ground, 560);
                    let mut part = Picture::new(1080.min(all.w), all.h);
                    part.put(&all, if name == "start" { 0 } else { part.w - all.w }, 0); // the end where it is
                    save(&folder.join(format!("{}menu-{name}-{ground}-{wide}-{scale}.bmp", kind())), &part);
                }
            }
        }
    }

    /// The same at other display settings, with the mouse on every icon in turn: no name is cut off, everything stays on the screen, and
    /// the status piece never lies on the dock.
    #[test]
    #[ignore]
    fn pictures_at_every_scale() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let mut apps = Apps::new().expect("the shell answers");
        let signs = Signs { clock: "26/12/2026  12:04 PM".into(), battery: Some((80, false)), ..Signs::default() };
        for (n, s) in screens().into_iter().enumerate() {
            for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
                let (s, at) = (Screen { scale, ..s }, format!("screen {n} at {scale}"));
                let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
                let (status, [left, top, right]) = (dock.status.as_ref().expect("a status piece"), dock.widest());
                let beside = status.left() >= right;
                assert!(beside || status.top() + s.px(44.0) < top, "{at}: the status piece lies on the dock");
                println!("{at}: icons of {} px, the dock from {left} to {right}, the status piece {}", dock.base.size, if beside { "beside it" } else { "above it" });
                dock.grow.go(1.0, Duration::ZERO);
                for i in (0..dock.items.len()).filter(|i| dock.items[*i].kind != Kind::Line).collect::<Vec<_>>() {
                    dock.mouse = dock.spots_grown(0.0).items[i][0] as i32 + dock.base.size / 2;
                    let seen = Seen { spots: dock.spots(), hover: Some(i), ..Seen::default() };
                    let p = seen_from(&dock, &seen);
                    assert!(seen.spots.left >= s.area[0] && seen.spots.right <= s.area[2], "{at}: the dock leaves the screen, mouse on {i}");
                    assert!(p.px[..p.w as usize].iter().all(|c| c >> 24 < 8), "{at}: the name above {i} is cut off");
                    let app = Item { open: "a".into(), windows: vec![1, 2, 3], ..dock.items[i].clone() };
                    let [x, y, w, h] = List::new(&dock, Some(i), app.menu()).expect("a menu").area;
                    assert!(x >= s.area[0] && x + w <= s.area[2] && y >= s.area[1] && y + h < top, "{at}: the menu of {i} is at {x},{y}");
                    if i == 2 {
                        let glass = [s.px(SIDE), s.px(ABOVE), seen.spots.right - seen.spots.left, p.h - s.px(ABOVE) - s.px(LIFT)];
                        let file = folder.join(format!("scale-{}-{n}.bmp", (scale * 100.0) as i32));
                        save(&file, &behind(&p, "bright", glass, ROUND * s.scale, 0x38ff_ffff));
                    }
                }
            }
        }
    }

    /// A dock comes and goes many times a day. Nothing of it may stay behind: no windows, nothing to draw with, no handles.
    /// cargo test -p drift-taskbar leaves_nothing -- --ignored --nocapture
    #[test]
    #[ignore]
    fn a_dock_that_went_leaves_nothing_behind() {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS};
        let held = || unsafe {
            let (me, mut handles) = (GetCurrentProcess(), 0);
            GetProcessHandleCount(me, &mut handles);
            [GetGuiResources(me, GR_GDIOBJECTS), GetGuiResources(me, GR_USEROBJECTS), handles]
        };
        let mut apps = Apps::new().expect("the shell answers");
        let mut come_and_go = |times| {
            for _ in 0..times {
                for s in screens() {
                    let dock = Dock::new(s, Parts::default(), &Signs::default(), &mut apps, 0).expect("a dock");
                    let app = Item { open: "a".into(), windows: vec![1, 2], ..dock.items[1].clone() };
                    List::new(&dock, Some(1), app.menu()).expect("a menu");
                }
                unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() };
                hear();
            }
            held()
        };
        let (first, later) = (come_and_go(10), come_and_go(30));
        println!("things to draw with, windows, handles: {first:?} after 10 times, {later:?} after 40");
        // One left behind each time would be 30 more, or 60 with two screens.
        assert!(first.iter().zip(&later).all(|(a, b)| *b < a + 15), "{first:?} -> {later:?}");
    }

    /// Behind the dock nothing else may move, no film and no window.
    fn ground(s: Screen) -> HWND {
        let ([left, _, right, bottom], high, none) = (s.area, s.px(260.0), null_mut());
        let how = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, WS_POPUP | WS_VISIBLE | 5); // 5: grey
        unsafe { CreateWindowExW(how.0, wide("Static").as_ptr(), null(), how.1, left, bottom - high, right - left, high, none, none, none, null()) }
    }

    /// What the screen shows in the row through the middle of the icons, every time Windows makes a new picture of it: when that was, for how many
    /// pictures it stands, and the row.
    fn rows(s: Screen, time: Duration) -> Vec<(i64, u32, Vec<u32>)> {
        use windows::Win32::Graphics::{Direct3D::D3D_DRIVER_TYPE_UNKNOWN, Direct3D11::*, Dxgi::{Common::*, *}, Gdi::HMONITOR};
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let (card, plug) = drift_engine::plug_of(HMONITOR(s.id as _)).unwrap().expect("a screen on a card");
            let (mut device, mut context, mut into) = (None, None, None);
            D3D11CreateDevice(&card, D3D_DRIVER_TYPE_UNKNOWN, Default::default(), Default::default(), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            let copy = plug.cast::<IDXGIOutput1>().unwrap().DuplicateOutput(&device).unwrap();
            // A turned screen lies on its side in the copy, and the row is a column there.
            let (w, up) = ((s.area[2] - s.area[0]) as u32, s.px(50.0) as u32);
            let y = (s.area[3] - s.area[1]) as u32 - up;
            let [left, top, right, bottom] = match copy.GetDesc().Rotation {
                DXGI_MODE_ROTATION_ROTATE90 => [y, 0, y + 1, w],
                DXGI_MODE_ROTATION_ROTATE180 => [0, up - 1, w, up],
                DXGI_MODE_ROTATION_ROTATE270 => [up - 1, 0, up, w],
                _ => [0, y, w, y + 1],
            };
            let one = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
            let kind = D3D11_TEXTURE2D_DESC { Width: right - left, Height: bottom - top, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: one, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            device.CreateTexture2D(&kind, None, Some(&mut into)).unwrap();
            let (into, begin, mut all) = (into.unwrap(), Instant::now(), vec![]);
            while begin.elapsed() < time {
                let (mut info, mut what) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
                if copy.AcquireNextFrame(50, &mut info, &mut what).is_err() {
                    continue; // nothing new for 50 ms
                }
                if info.LastPresentTime != 0 {
                    let part = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
                    context.CopySubresourceRegion(&into, 0, 0, 0, 0, &what.unwrap().cast::<ID3D11Texture2D>().unwrap(), 0, Some(&part));
                    let mut there = D3D11_MAPPED_SUBRESOURCE::default();
                    context.Map(&into, 0, D3D11_MAP_READ, 0, Some(&mut there)).unwrap();
                    let at = |y: u32| std::slice::from_raw_parts((there.pData as *const u8).add((y * there.RowPitch) as usize) as *const u32, kind.Width as usize);
                    all.push((info.LastPresentTime, info.AccumulatedFrames.max(1), (0..kind.Height).flat_map(at).copied().collect()));
                    context.Unmap(&into, 0);
                }
                copy.ReleaseFrame().unwrap();
            }
            all
        }
    }

    /// When an app opens or closes while the dock is there, everything is drawn anew. Nobody may see an empty dock then, not for one picture.
    /// cargo test -p drift-taskbar without_a_gap -- --ignored --nocapture
    #[test]
    #[ignore]
    fn new_pictures_come_without_a_gap() {
        unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let mut apps = Apps::new().expect("the shell answers");
        for (n, s) in screens().into_iter().enumerate() {
            let ground = ground(s);
            let mut dock = Dock::new(s, Parts::default(), &Signs::default(), &mut apps, 0).expect("a dock");
            dock.base.layer.place([s.area[0], s.area[3] - dock.base.frame.h], [s.area[0], dock.top()]);
            let rest = |time| (0..time / 20).for_each(|_| { hear(); std::thread::sleep(Duration::from_millis(20)) });
            rest(400);
            let eye = std::thread::spawn(move || rows(s, Duration::from_millis(3000)));
            rest(400);
            (0..30).for_each(|_| { assert!(dock.begin()); rest(60) });
            let seen = eye.join().unwrap();
            let other = seen.iter().filter(|r| r.2 != seen[0].2).count();
            println!("screen {n}: drawn 30 times, {} pictures of the screen, {other} of them looked different", seen.len());
            let some = seen[0].2.iter().filter(|c| **c != seen[0].2[0]).count();
            drop(dock);
            unsafe { DestroyWindow(ground) };
            assert!(some > 200 && seen.len() > 20 && other == 0, "the dock had {some} px, and {other} pictures were without it");
        }
    }

    /// With one more app all icons can get smaller, and then the dock gets new windows. Nobody may see a moment without any dock.
    /// cargo test -p drift-taskbar smaller_icons_come -- --ignored --nocapture
    #[test]
    #[ignore]
    fn smaller_icons_come_without_a_gap() {
        unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        for (n, s) in screens().into_iter().enumerate() {
            let (ground, signs, edge) = (ground(s), signs(), Some([(s.area[0] + s.area[2]) / 2, s.area[3] - 1]));
            let (mut apps, mut busy, mut now) = (many(8), false, 1000);
            let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
            let mut turn = |dock: &mut Dock, apps: &mut Apps| {
                now += LOOKS;
                assert!(dock.step(now, edge, &[], apps, &signs, false, &mut busy), "a window in full screen is in the way");
                (0..5).for_each(|_| { hear(); std::thread::sleep(Duration::from_millis(20)) });
            };
            (0..5).for_each(|_| turn(&mut dock, &mut apps));
            let eye = std::thread::spawn(move || rows(s, Duration::from_millis(3000)));
            std::thread::sleep(Duration::from_millis(300));
            let mut sizes = vec![];
            for apps_now in [45, 8].into_iter().cycle().take(12) {
                drop(many(apps_now)); // so many are open now
                turn(&mut dock, &mut apps);
                sizes.push(dock.base.size);
            }
            let seen = eye.join().unwrap();
            let without = seen.iter().filter(|r| r.2.iter().filter(|c| **c != r.2[0]).count() < 200).count();
            println!("screen {n}: icons of {sizes:?} px, {} pictures of the screen, {without} of them without a dock", seen.len());
            drop(dock);
            unsafe { DestroyWindow(ground) };
            assert!(seen.len() > 8 && sizes[0] != sizes[1] && without == 0);
        }
    }

    /// Counts what the person sees: the real mouse goes to and fro over the dock that is running now, and a copy of the screen tells which of its
    /// pictures had something new. It ends when somebody else moves the mouse.
    /// cargo test -p drift-taskbar every_picture -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_running_dock_moves_with_every_picture_of_the_screen() {
        const TIME: Duration = Duration::from_secs(4);
        /// Seconds between two pictures with something new. While the mouse moves, Windows sometimes gives two pictures at once and says so.
        /// Then each of them gets one half of the time.
        fn gaps(s: Screen) -> Vec<f64> {
            let mut rows = rows(s, TIME);
            rows.dedup_by(|new, old| new.2 == old.2);
            let mut second = 0;
            unsafe { windows::Win32::System::Performance::QueryPerformanceFrequency(&mut second).unwrap() };
            let seconds = |from: i64, to: i64| (to - from) as f64 / second as f64;
            let gaps = rows.windows(2).flat_map(|t| std::iter::repeat_n((t[0].0, seconds(t[0].0, t[1].0) / t[1].1 as f64), t[1].1 as usize));
            let gaps: Vec<(i64, f64)> = gaps.collect();
            // When it stood, in ms: a rhythm would tell which part of the dock does it.
            println!("    longer than 25 ms: {:.0?}", gaps.iter().filter(|g| g.1 > 0.025).map(|g| seconds(rows[0].0, g.0) * 1000.0).collect::<Vec<_>>());
            gaps.into_iter().map(|g| g.1).collect()
        }
        unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let (home, mut bad) = (stage::mouse().expect("a mouse"), vec![]);
        for (n, s) in screens().into_iter().enumerate() {
            let [left, _, right, bottom] = s.area;
            let (middle, ground) = ((left + right) / 2, ground(s));
            unsafe { SetCursorPos(middle, bottom - 1) };
            std::thread::sleep(Duration::from_millis(800));
            let beats = std::thread::spawn(move || {
                let (mut beat, begin, mut last, mut still) = (Beat::default(), Instant::now(), None, 0);
                let all = (0..).take_while(|_| {
                    let fine = beat.wait(windows::Win32::Graphics::Gdi::HMONITOR(s.id as _)) && begin.elapsed() < TIME;
                    let now = stage::mouse();
                    still += (fine && now == last) as usize;
                    last = now;
                    fine
                });
                (all.count(), still)
            });
            let (seen, begin, mut at, mut calls) = (std::thread::spawn(move || gaps(s)), Instant::now(), [middle, bottom - 1], vec![]);
            while begin.elapsed() < TIME {
                // Windows can be some ms late with it.
                assert!(stage::mouse().is_some_and(|c| (c[0] - at[0]).abs() < 60 && (c[1] - at[1]).abs() < 60), "somebody else moves the mouse");
                // 500 pixels a second, to and fro.
                let way = (begin.elapsed().as_secs_f32() * 500.0) % 920.0;
                at = [middle - 230 + way.min(920.0 - way) as i32, bottom - s.px(40.0)];
                let call = Instant::now();
                unsafe { SetCursorPos(at[0], at[1]) };
                calls.push(call.elapsed().as_secs_f32() * 1000.0);
                std::thread::sleep(Duration::from_millis(2));
            }
            unsafe { SetCursorPos(home[0], home[1]) };
            let ((beats, still), mut seen) = (beats.join().unwrap(), seen.join().unwrap());
            calls.sort_by(f32::total_cmp);
            println!("    the mouse stood still in {still} of {beats} pictures; {} moves, one call takes {:.2} ms, at 95 % {:.2}, at 99 % {:.2}, at most {:.1}", calls.len(), calls[calls.len() / 2], calls[calls.len() * 95 / 100], calls[calls.len() * 99 / 100], calls[calls.len() - 1]);
            seen.sort_by(f64::total_cmp);
            let one = TIME.as_secs_f64() / beats.max(1) as f64;
            let late = seen.iter().filter(|g| **g > 1.5 * one).count();
            println!("screen {n}: {} of {beats} pictures were new; {late} times it stood for more than one, the longest was {:.0} ms", seen.len() + 1, seen.last().unwrap_or(&0.0) * 1000.0);
            // Not the number of new ones: the copy of the screen needs some pictures until it runs.
            if late * 20 > beats {
                bad.push(n);
            }
            std::thread::sleep(Duration::from_millis(900)); // it goes away
            unsafe { DestroyWindow(ground) };
        }
        assert!(bad.is_empty(), "the dock stutters on {bad:?}");
    }

    /// The lower end of a screen with everything on it.
    fn strip(dock: &Dock, seen: &Seen, list: Option<&List>, ground: &str, high: i32) -> Picture {
        let (s, status) = (&dock.screen, dock.status.as_ref().expect("a status piece"));
        let ([left, _, right, bottom], tint) = (s.area, dock.base.colours.tint);
        let (up, nothing) = (bottom - high, Picture::new(right - left, high));
        let place = |[x, y, w, h]: [i32; 4]| [x - left, y - up, w, h];
        let mut glasses = vec![
            (place([seen.spots.left, dock.top(), seen.spots.right - seen.spots.left, dock.base.size + s.px(PAD) + s.px(FEET)]), ROUND * s.scale, tint),
            (place([status.left(), status.top(), right - s.px(status::AWAY) - status.left(), s.px(44.0)]), 16.0 * s.scale, tint),
        ];
        glasses.extend(list.map(|l| (place(l.area), 14.0 * s.scale, if l.light { 0xd9ff_ffff } else { 0xcc1e_1f26 })));
        let mut all = behind(&nothing, ground, [0; 4], 0.0, 0);
        for (area, round, tint) in glasses {
            all.cut(&behind(&nothing, ground, area, round, tint), area, area.map(|v| v as f32));
        }
        all.put(&status.draw(), status::from(s) - left, status.top() - s.px(status::OVER) - up);
        all.put(&seen_from(dock, seen), seen.spots.left - s.px(SIDE) - left, high - dock.base.frame.h);
        if let Some(l) = list {
            all.put(&l.draw().expect("a picture"), l.area[0] - s.px(30.0) - left, l.area[1] - s.px(30.0) - up);
        }
        all
    }

    /// Numbers, names and screens that break a dock, one picture for each.
    fn worst_cases(scale: f32, high: i32, side: usize) {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let ground = std::env::var("GROUND").unwrap_or("bright".into());
        let long = "Visual Studio Code - Insiders (System Installer, 64-bit edition)";
        let names = [long, "J", "Benachrichtigungseinstellungen", "\u{5fae}\u{4fe1}\u{5f00}\u{53d1}\u{8005}\u{5de5}\u{5177}", "\u{646}\u{648}\u{631} \u{627}\u{644}\u{647}\u{62f}\u{649}", "", "\u{1f98a} Fox"];
        let titles = ["bartholomew.fitzgerald@northwind-industries-holdings.example.com - Mail", "", "Q3 Board Deck - FINAL (revised) v12 [approved by legal].pdf - Adobe Acrobat Reader", "x"];
        let (s, wide) = (far(scale)[side], ["wide", "upright"][side]);
        for n in [0, 1, 9, 14, 30] {
            let mut apps = many(n);
            let mut dock = Dock::new(s, Parts::default(), &signs(), &mut apps, 0).expect("a dock");
            dock.items.iter_mut().filter(|i| i.kind == Kind::App).zip(names).for_each(|(i, name)| (i.name, i.wants) = (name.into(), name == "J"));
            assert!(dock.begin());
            let last = dock.items.iter().rposition(|i| i.kind != Kind::Bin && i.kind != Kind::Line).unwrap_or(0);
            for (what, at) in [("first", 1.min(last)), ("last", last)] {
                let [x, w] = dock.spots_grown(0.0).items[at];
                dock.mouse = (x + w / 2.0) as i32;
                dock.grow.go(1.0, Duration::ZERO);
                let seen = Seen { spots: dock.spots(), hover: Some(at), ..Seen::default() };
                save(&folder.join(format!("{wide}-{scale}-{n:02}-{what}.bmp")), &strip(&dock, &seen, None, &ground, high));
            }
            dock.grow.go(0.0, Duration::ZERO);
            let seen = Seen { spots: dock.spots(), hover: Some(last), ..Seen::default() };
            dock.seen = seen.clone();
            let rows = |n: usize| titles.iter().cycle().take(n).map(|t| (t.to_string(), Row::Window(1))).collect::<Vec<_>>();
            if n == 9 {
                for (what, item, rows) in [("windows3", Some(last), rows(3)), ("windows40", Some(1), rows(40)), ("small", None, small_rows(titles.iter().map(|t| Small::invented(t, s.px(SMALL))).collect()))] {
                    let list = List::new(&dock, item, rows).expect("a list");
                    save(&folder.join(format!("{wide}-{scale}-{what}.bmp")), &strip(&dock, &seen, Some(&list), &ground, high));
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn worst_cases_wide() {
        worst_cases(1.0, 330, 0);
    }

    #[test]
    #[ignore]
    fn worst_cases_upright() {
        worst_cases(1.0, 330, 1);
    }

    #[test]
    #[ignore]
    fn worst_cases_wide_large() {
        worst_cases(1.5, 500, 0);
    }

    #[test]
    #[ignore]
    fn worst_cases_upright_large() {
        worst_cases(1.5, 500, 1);
    }

    /// A film of the movement, drawn afterwards from what the dock showed at each picture: cargo test -p drift-taskbar film -- --ignored
    /// The mouse goes over the icons, turns round at the edge, an app opens, and one closes.
    #[test]
    #[ignore]
    fn preview_film() {
        let file = std::env::var("FILM").expect("FILM is the mp4 file");
        let (s, signs, mut busy) = (Screen { area: [22560, 20616, 23640, 21616], ..far(1.0)[1] }, signs(), false);
        SCRIPT.with_borrow_mut(|script| script.screens = Some(vec![s]));
        let mut apps = many(8);
        let mut dock = Dock::new(s, Parts::default(), &signs, &mut apps, 0).expect("a dock");
        let ([left, _, right, bottom], begin, mut shots) = (s.area, Instant::now(), vec![]);
        let (row, away) = (bottom - s.px(LIFT + FEET) - dock.base.size / 2, bottom - 300);
        // Seconds, and where the mouse is then. Between two of them it goes straight.
        let edge = bottom - 1;
        let way = [
            (0.0, 300, away), (0.2, 300, edge), (0.7, 300, edge), (0.9, 300, row), (2.0, 640, row), (3.1, 200, row), // over the icons and back
            (3.3, 200, row - 70), (3.36, 200, row), (3.5, 200, row - 70), (3.56, 200, row), (3.7, 200, row - 70), (3.76, 200, row), // turns round
            (4.2, 400, row), (7.4, 400, row), // an app opens, and closes
            (7.5, 400, away), (7.96, 400, away), (8.0, 400, edge), (8.6, 400, edge), (8.7, 400, away), (9.6, 400, away), // leaves, and comes back while the dock goes
        ];
        let mut open = 8;
        for picture in 0..(9.6 * 60.0) as u64 {
            let time = Duration::from_micros(picture * 16_667);
            std::thread::sleep(time.saturating_sub(begin.elapsed()));
            let t = time.as_secs_f32();
            let next = way.iter().position(|w| w.0 > t).unwrap_or(way.len() - 1);
            let (a, b) = (way[next - 1], way[next]);
            let part = (t - a.0) / (b.0 - a.0);
            let mouse = [left + a.1 + ((b.1 - a.1) as f32 * part) as i32, a.2 + ((b.2 - a.2) as f32 * part) as i32];
            let now_open = if (4.8..6.2).contains(&t) { 9 } else { 8 };
            if now_open != open {
                open = now_open;
                drop(many(open));
            }
            let there = dock.step(1000 + time.as_millis() as u64, Some(mouse), &[], &mut apps, &signs, true, &mut busy);
            let (sheet, cuts, status) = (Arc::new(dock.sheet().0.all), dock.cuts(&dock.seen), dock.status.as_ref().map(|p| (p.draw(), p.top())));
            shots.push((there, mouse, dock.low.unwrap_or(bottom), dock.seen.spots.clone(), sheet, cuts, status, dock.base.frame.h, dock.top()));
        }
        let (wide, high, tint) = (right - left, 260, dock.base.colours.tint);
        let empty = Picture::new(wide, high);
        let (clear, blur) = (behind(&empty, "bright", [0; 4], 0.0, 0), behind(&empty, "bright", [0, 0, wide, high], 0.0, 0));
        let how = format!("-v error -y -f rawvideo -pix_fmt bgra -s {wide}x{high} -r 60 -i - -c:v libx264 -crf 18 -pix_fmt yuv420p -movflags +faststart");
        let mut ffmpeg = std::process::Command::new("ffmpeg").args(how.split(' ')).arg(&file).stdin(std::process::Stdio::piped()).spawn().expect("ffmpeg");
        let mut out = ffmpeg.stdin.take().unwrap();
        for (there, mouse, low, spots, sheet, cuts, status, frame, top) in shots {
            let (up, mut all) = (bottom - high, clear.clone());
            if there {
                let mut glasses = vec![([spots.left - left, top + low - up, spots.right - spots.left, dock.base.size + s.px(PAD) + s.px(FEET)], ROUND)];
                if let Some((_, y)) = &status {
                    let x = dock.status.as_ref().map_or(0, Status::left);
                    glasses.push(([x - left, y + low - up, right - s.px(status::AWAY) - x, s.px(44.0)], 16.0));
                }
                for (area, round) in glasses.into_iter().filter(|(a, _)| a[1] < high) {
                    let mut glass = Picture::new(wide, high);
                    glass.round_box(area, round, |_| 0xffff_ffff);
                    all.px.iter_mut().zip(&blur.px).zip(&glass.px).filter(|(_, g)| **g >> 24 > 127).for_each(|((to, from), _)| *to = *from);
                    all.round_box(area, round, |_| tint);
                }
                if let Some((p, y)) = &status {
                    all.put(p, status::from(&s) - left, y - s.px(status::OVER) + low - up);
                }
                let mut p = Picture::new(wide, frame);
                cuts.iter().for_each(|c| p.cut(&sheet, c.from, c.to));
                all.put(&p, 0, high - frame + low);
            }
            all.round_box([mouse[0] - left - 5, mouse[1] - up - 5, 10, 10], 5.0, |_| 0xffff_ffff);
            std::io::Write::write_all(&mut out, &all.px.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        }
        drop(out);
        assert!(ffmpeg.wait().unwrap().success());
    }

    /// The dock and its shadow, put together here instead of by Windows.
    fn seen_from(dock: &Dock, seen: &Seen) -> Picture {
        let (s, sheet) = (&dock.screen, dock.sheet().0.all);
        let (from, wide) = (seen.spots.left - s.px(SIDE) - s.area[0], seen.spots.right - seen.spots.left + 2 * s.px(SIDE));
        let mut p = Picture::new(wide, dock.base.frame.h);
        for Cut { from: place, to: [x, y, w, h], .. } in dock.cuts(seen) {
            p.cut(&sheet, place, [x - from as f32, y, w, h]);
        }
        p
    }

    /// The picture over a ground, with a simple blur and the tint where the glass is.
    pub(super) fn behind(p: &Picture, ground: &str, glass: [i32; 4], round: f32, tint: u32) -> Picture {
        let colour = |x: i32, y: i32| match ground {
            "white" => if y / 9 % 2 == 0 && x / 60 % 3 != 0 { 0xff30_3440 } else { 0xffff_ffff },
            "dark" => 0xff10_1218 + (x / 14 % 5) as u32 * 0x0001_0102,
            _ => {
                let (a, b) = ((x as f32 / 90.0 + y as f32 / 140.0).sin() * 0.5 + 0.5, (x as f32 / 150.0 - y as f32 / 60.0).cos() * 0.5 + 0.5);
                0xff00_0000 | ((40.0 + 190.0 * a) as u32) << 16 | ((70.0 + 90.0 * b) as u32) << 8 | (110.0 + 110.0 * (1.0 - a * 0.6)) as u32
            }
        };
        let mut all = Picture::new(p.w, p.h);
        for (i, c) in all.px.iter_mut().enumerate() {
            *c = colour(i as i32 % p.w, i as i32 / p.w);
        }
        let mut cut = Picture::new(p.w, p.h);
        cut.round_box(glass, round, |_| 0xffff_ffff);
        for (i, to) in all.px.iter_mut().enumerate().filter(|(i, _)| cut.px[*i] >> 24 > 127) {
            let (x, y, mut sum) = (i as i32 % p.w, i as i32 / p.w, [0u32; 3]);
            for (dx, dy) in (-3..=3).flat_map(|a| (-3..=3).map(move |b| (a * 9, b * 9))) {
                let c = colour((x + dx).max(0), (y + dy).max(0));
                (0..3).for_each(|n| sum[n] += c >> (8 * n) & 255);
            }
            *to = (0..3).fold(0xff00_0000, |c, n| c | (sum[n] / 49) << (8 * n));
        }
        all.round_box(glass, round, |_| tint);
        all.put(p, 0, 0);
        all
    }

    /// How the pictures begin that are drawn for these settings of Windows.
    pub(super) fn kind() -> &'static str {
        match (theme("EnableTransparency"), theme("SystemUsesLightTheme")) {
            (true, false) => "",
            (true, true) => "light-",
            (false, true) => "plain-light-",
            (false, false) => "plain-dark-",
        }
    }

    pub(crate) fn save(file: &std::path::Path, p: &Picture) {
        let size = (p.w * p.h * 4) as u32;
        let mut out = b"BM".to_vec();
        for v in [54 + size, 0, 54, 40, p.w as u32, -p.h as u32, 1 | 32 << 16, 0, size, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        p.px.iter().for_each(|c| out.extend((c | 0xff00_0000).to_le_bytes()));
        std::fs::write(file, out).unwrap();
    }
}
