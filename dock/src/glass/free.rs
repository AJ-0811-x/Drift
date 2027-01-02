//! The free widgets on the screen: a small window for each one, and what the mouse does with them. They lie behind all windows, and above
//! the desktop while that is what one sees: after Win+D Windows would hide them otherwise.
use super::{
    cross::{Cross, Of},
    pinned::{aim, press, turn, wheel, Near, Stand},
    *,
};
use crate::desk::{
    self,
    edit::Edit,
    library::{Library, There, IN_BAR},
    live::Press,
    menu::Menu,
    place::{layout, At, Ground, Rect},
    teller,
    toast::{Toast, Way},
    sign::Sign,
    size::Size,
    Card, Home, Pin, Shown, Store, Undo,
};
use crate::{look, news::{self, News}};
use serde_json::Value;
use std::{borrow::Cow, cell::Cell, ffi::c_void, path::PathBuf, sync::{LazyLock, Mutex}};
use windows_sys::{
    core::GUID,
    Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgn, SetRectRgn, NULLREGION, RGN_DIFF, RGN_ERROR},
    Win32::UI::Input::KeyboardAndMouse::VK_MENU,
    Win32::System::Power::{PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING},
};

const GLIDES: Duration = Duration::from_millis(250);
/// So long a new place under the mouse has to hold before the others make room for it.
const AGREES: Duration = Duration::from_millis(120);
/// So long the first numbers may take, and so long it waits after a file that could not be read.
const WARMS: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_secs(5);
/// So long the new widget is pointed out.
const SHOWS: Duration = Duration::from_secs(2);
/// The button that closed a menu may go up this much later. Then it does not open the same menu again.
const CLICK: Duration = Duration::from_millis(700);
/// A press becomes a drag after so many points.
const PULLS: f32 = 4.0;
/// So many points inside its edge a press pulls it larger or smaller, and so many from both edges pull the corner.
const RIM: f32 = 8.0;
const CORNER: f32 = 20.0;
const STILL: u32 = SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE;
const NOT_SAVED: &str = "Couldn't save this. Try again";
const ISLAND_OFF: &str = "The island is off. Turn it on in the settings";
/// So often a widget with something that runs looks at the clock. More than once in a second, so that no second is left out.
const BEAT: Duration = Duration::from_millis(250);
const NOT_READY: &str = "This screen isn't ready yet. Try again in a moment";

thread_local! {
    /// The windows that stay behind all others, whoever lifts them.
    static LOW: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
    /// What the panels said in this step.
    static SAID: RefCell<Vec<(&'static str, Value)>> = const { RefCell::new(vec![]) };
    /// The windows of the widgets, each with the scale of its screen.
    static SCALES: RefCell<Vec<(isize, f32)>> = const { RefCell::new(vec![]) };
    static ASKS: Cell<bool> = const { Cell::new(false) };
}

/// What the settings want, from another thread: see `want`.
static WANTS: Mutex<Vec<Option<u64>>> = Mutex::new(vec![]);

/// The settings ask for the library, or that this widget goes, or all of them (0).
pub(super) fn want(gone: Option<u64>) {
    WANTS.lock().unwrap_or_else(|e| e.into_inner()).push(gone);
}

/// How often somebody saved what the island shows. The switch that hides names from others is one of these choices.
static SAVED: AtomicU32 = AtomicU32::new(0);

pub(super) fn saved() {
    SAVED.fetch_add(1, SeqCst);
}

/// Windows refused to hide a widget with names, so it shows none.
static BARE: AtomicBool = AtomicBool::new(false);

pub(super) fn bare() -> bool {
    BARE.load(SeqCst)
}

fn wanted() {
    for gone in std::mem::take(&mut *WANTS.lock().unwrap_or_else(|e| e.into_inner())) {
        match gone {
            Some(n) => told("gone", n.into()),
            None => ask(),
        }
    }
}

/// Somebody wants to add a widget.
pub(super) fn ask() {
    ASKS.set(true);
}

pub(super) fn told(name: &'static str, data: Value) {
    SAID.with_borrow_mut(|all| all.push((name, data)));
}

/// Windows is about to move this window. One that lies behind the others stays there.
pub(super) fn hold(w: HWND, place: LPARAM) {
    if LOW.with_borrow(|all| all.contains(&(w as isize))) {
        let place = unsafe { &mut *(place as *mut WINDOWPOS) };
        if place.flags & SWP_NOZORDER == 0 {
            place.hwndInsertAfter = HWND_BOTTOM;
        }
    }
}

/// Which edges a press here pulls: left or right, and upper or lower. The corner at the top right belongs to the cross.
fn rim([x, y]: [f32; 2], [w, h]: [f32; 2]) -> [i32; 2] {
    let side = |at: f32, long: f32, deep: f32| (at >= long - deep) as i32 - (at < deep) as i32;
    let near = [side(x, w, RIM), side(y, h, RIM)];
    // The edge goes round there, so the middle of a corner lies further inside. A corner is small, so it is a bit deeper than an edge.
    let round = x.min(w - x) + y.min(h - y) < 1.6 * CORNER;
    match [side(x, w, CORNER), side(y, h, CORNER)] {
        _ if near == [0, 0] && !round => near,
        [1, -1] => [0, 0],
        both if !both.contains(&0) => both,
        _ => near,
    }
}

/// The arrows over the edge of a widget.
pub(super) fn cursor(w: HWND) -> bool {
    let Some(scale) = SCALES.with_borrow(|all| all.iter().find(|s| s.0 == w as isize).map(|s| s.1)) else { return false };
    let (mut r, at) = (RECT { left: 0, top: 0, right: 0, bottom: 0 }, stage::mouse());
    let Some([x, y]) = at.filter(|_| unsafe { GetWindowRect(w, &mut r) } != 0) else { return false };
    let points = |v: i32| v as f32 / scale;
    let shape = match rim([points(x - r.left), points(y - r.top)], [points(r.right - r.left), points(r.bottom - r.top)]) {
        [0, 0] => return false,
        [0, _] => IDC_SIZENS,
        [_, 0] => IDC_SIZEWE,
        [a, b] if a == b => IDC_SIZENWSE,
        _ => IDC_SIZENESW,
    };
    unsafe { SetCursor(LoadCursorW(null_mut(), shape)) };
    true
}

fn scaled(w: HWND, scale: Option<f32>) {
    SCALES.with_borrow_mut(|all| {
        all.retain(|s| s.0 != w as isize);
        all.extend(scale.map(|s| (w as isize, s)));
    });
}

fn mark(w: HWND, low: bool) {
    LOW.with_borrow_mut(|all| {
        all.retain(|l| *l != w as isize);
        if low {
            all.push(w as isize);
        }
    });
}

/// Beside this widget, where there is room: right, left, below, above.
pub(super) fn beside(s: &Screen, [x, y, w, h]: [i32; 4], [wide, high]: [i32; 2]) -> [i32; 4] {
    let (gap, edge) = (s.px(12.0), s.px(8.0));
    let [left, top, right, bottom] = [s.area[0] + edge, s.area[1] + edge, s.area[2] - edge, s.area[3] - s.px(desk::foot())];
    let clamp = |v: i32, low: i32, most: i32| v.min(most).max(low);
    let (level, middle) = (clamp(y, top, bottom - high), clamp(x + (w - wide) / 2, left, right - wide));
    let [nx, ny] = if x + w + gap + wide <= right {
        [x + w + gap, level]
    } else if x - gap - wide >= left {
        [x - gap - wide, level]
    } else if y + h + gap + high <= bottom {
        [middle, y + h + gap]
    } else {
        [middle, clamp(y - gap - high, top, bottom - high)]
    };
    [nx, ny, wide, high]
}

/// A menu with its corner at the mouse, on the side where there is room.
pub(super) fn under(s: &Screen, [x, y]: [i32; 2], [w, h]: [i32; 2]) -> [i32; 4] {
    let (edge, [left, top, right, bottom]) = (s.px(8.0), s.area);
    let side = |at: i32, long: i32, least: i32, most: i32| (if at + long <= most { at } else { at - long }).min(most - long).max(least);
    [side(x, w, left + edge, right - edge), side(y, h, top + edge, bottom - edge), w, h]
}

fn heat() -> Option<Arc<Heat>> {
    #[cfg(test)]
    if let Some(signs) = stage::SCRIPT.with_borrow(|s| s.signs.clone()) {
        return signs.heat;
    }
    heat::last()
}

fn news() -> Option<Arc<News>> {
    #[cfg(test)]
    if let Some(signs) = stage::SCRIPT.with_borrow(|s| s.signs.clone()) {
        return signs.news;
    }
    news::last()
}

/// Whether others see this window while the screen is shared. Windows before version 2004 shows a black area instead. False when Windows refuses to hide it.
pub(super) fn hide(w: HWND, yes: bool) -> bool {
    #[cfg(test)]
    if tests::REFUSES.get() {
        return !yes;
    }
    unsafe { SetWindowDisplayAffinity(w, if yes { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) != 0 || !yes }
}

fn desktop_shows(front: HWND) -> Option<bool> {
    #[cfg(test)]
    if let Some(says) = tests::SHOWS.get() {
        return says;
    }
    crate::apps::desktop_shows(front)
}

/// The screens are off, as Windows said last.
static OFF: AtomicBool = AtomicBool::new(false);

/// Asks Windows once to say when the screens go off and on. It also says it at once. Until then they count as on.
fn hear_screens() {
    static ASKED: OnceLock<()> = OnceLock::new();
    unsafe extern "system" fn say(_: *const c_void, kind: u32, setting: *const c_void) -> u32 {
        if kind == PBT_POWERSETTINGCHANGE && !setting.is_null() {
            OFF.store((*(setting as *const POWERBROADCAST_SETTING)).Data[0] == 0, SeqCst);
        }
        0
    }
    ASKED.get_or_init(|| {
        let what = GUID::from_u128(0x2b84c20e_ad23_4ddf_93db_05ffbd7efca5); // GUID_SESSION_DISPLAY_STATUS
        let (to, mut handle) = (DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(say), Context: null_mut() }, null_mut());
        unsafe { PowerSettingRegisterNotification(&what, DEVICE_NOTIFY_CALLBACK, &to as *const _ as _, &mut handle) };
    });
}

fn screens_off() -> bool {
    #[cfg(test)]
    if let Some(off) = tests::DARK.get() {
        return off;
    }
    OFF.load(SeqCst)
}

/// Is all of this window below others? Only windows of apps count, and none that may let something through.
pub(super) fn buried(window: HWND, [x, y, w, h]: Rect) -> bool {
    const THROUGH: u32 = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW;
    unsafe {
        let (left, over) = (CreateRectRgn(x, y, x + w, y + h), CreateRectRgn(0, 0, 0, 0));
        let gone = crate::apps::top_windows().into_iter().take_while(|o| *o != window).any(|o| {
            // Other tests run beside this one, with windows of their own.
            #[cfg(test)]
            if GetWindowThreadProcessId(o, null_mut()) != windows_sys::Win32::System::Threading::GetCurrentThreadId() {
                return false;
            }
            if IsWindowVisible(o) == 0 || GetWindowLongPtrW(o, GWL_EXSTYLE) as u32 & THROUGH != 0 || GetWindowRgn(o, over) != RGN_ERROR {
                return false;
            }
            let Some(r) = drift_common::edges(o) else { return false };
            SetRectRgn(over, r.left, r.top, r.right, r.bottom);
            CombineRgn(left, left, over, RGN_DIFF) == NULLREGION
        });
        (DeleteObject(left), DeleteObject(over));
        gone
    }
}

#[cfg(not(test))]
fn show_desktop() {
    crate::apps::windows_key('D');
}

/// No test may press real keys.
#[cfg(test)]
fn show_desktop() {
    tests::DESKTOPS.set(tests::DESKTOPS.get() + 1);
}

/// Before anybody has read something.
static EMPTY: LazyLock<(Heat, News)> = LazyLock::new(Default::default);

type Key = (String, Option<Vec<Option<i32>>>, bool);

/// The window of one widget.
struct Pane {
    n: u64,
    card: Card,
    top: bool,
    window: HWND,
    screen: Screen,
    /// Its place when nobody drags.
    rest: Rect,
    at: [Move; 2],
    fade: Move,
    /// What is in the picture. None draws it again.
    key: Option<Key>,
    /// Only while it still fades in.
    picture: Option<Picture>,
    shown: Option<([i32; 2], u8)>,
    /// Above the windows or behind them. None when that has to be said again.
    high: Option<bool>,
    hidden: bool,
    /// It has new numbers that are not drawn, because nobody sees it.
    late: bool,
    /// Windows does not hide it while the screen is shared, so it shows no names.
    bare: bool,
    /// It showed names and shall not any more. Others see it again only when it is drawn without them.
    clears: bool,
}

impl Drop for Pane {
    fn drop(&mut self) {
        mark(self.window, false);
        scaled(self.window, None);
        unsafe { DestroyWindow(self.window) };
    }
}

impl Pane {
    /// `hides`: others shall not see names.
    fn new(n: u64, card: Card, top: bool, screen: Screen, rest: Rect, [moves, hides]: [bool; 2], now: Instant) -> Option<Pane> {
        let window = window(WS_EX_LAYERED, rest, "Drift widget");
        let bare = !hide(window, hides && card.private());
        let mut fade = Move::new_at(0.0, now);
        aim(&mut fade, 1.0, SLIDE, moves, now);
        let at = [rest[0], rest[1]].map(|v| Move::new_at(v as f32, now));
        (!window.is_null()).then(|| Pane { n, card, top, window, screen, rest, at, fade, key: None, picture: None, shown: None, high: None, hidden: false, late: false, bare, clears: false })
    }

    fn size(&self) -> [i32; 2] {
        self.card.size().points().map(|v| self.screen.px(v))
    }

    fn corner(&self, now: Instant) -> [i32; 2] {
        [0, 1].map(|i| self.at[i].look_at(now)[0].round() as i32)
    }

    fn go(&mut self, to: [i32; 2], moves: bool, now: Instant) {
        for (at, to) in self.at.iter_mut().zip(to) {
            aim(at, to as f32, GLIDES, moves, now);
        }
    }

    fn runs(&self, now: Instant) -> bool {
        self.fade.runs_at(now) || self.at.iter().any(|m| m.runs_at(now))
    }

    /// Whether somebody may see it. One that was not there yet counts, or it would never come.
    fn seen(&self) -> bool {
        !self.hidden && !self.shown.is_some_and(|([x, y], _)| screens_off() || buried(self.window, [x, y, self.size()[0], self.size()[1]]))
    }

    /// Draws it when its numbers changed, and puts it where it belongs. False when Windows does not take it.
    fn show(&mut self, heat: Option<&Heat>, news: Option<&News>, fresh: bool, light: bool, quiet: bool, now: Instant) -> bool {
        if self.hidden {
            self.key = None;
            return true;
        }
        // The first numbers are on their way.
        if if matches!(self.card, Card::Heat(_)) { heat.is_none() } else { news.is_none() } {
            return true;
        }
        let (heat, news) = (heat.unwrap_or(&EMPTY.0), news.unwrap_or(&EMPTY.1));
        let plain = self.bare.then(|| self.card.without_names(news)).flatten();
        let news = plain.as_ref().unwrap_or(news);
        let mut draw = false;
        if fresh || self.key.is_none() && !self.late {
            let (words, chart) = self.card.key(heat, news, quiet);
            let key = (words, chart, quiet);
            let other = self.key.as_ref() != Some(&key);
            self.late = other && !self.seen();
            if other && !self.late {
                // It is only a picture, so the window has its words as its name.
                unsafe { SetWindowTextW(self.window, wide(&key.0).as_ptr()) };
                scaled(self.window, Some(self.screen.scale));
                self.picture = Some(self.card.draw(heat, news, light, self.screen.scale, quiet));
                (self.key, draw) = (Some(key), true);
                #[cfg(test)]
                tests::DRAWN.set(tests::DRAWN.get() + 1);
            }
        }
        let new = (self.corner(now), (self.fade.look_at(now)[0].clamp(0.0, 1.0) * 255.0).round() as u8);
        let ([x, y], first) = (new.0, self.shown.is_none());
        match &self.picture {
            Some(p) if draw || self.shown != Some(new) => {
                if !p.show_faded(self.window, x, y, [x, x + p.w], new.1) {
                    return false;
                }
            }
            None if self.shown != Some(new) => unsafe {
                SetWindowPos(self.window, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            },
            _ => {}
        }
        if draw && std::mem::take(&mut self.clears) {
            hide(self.window, false);
        }
        self.shown = Some(new);
        if !self.fade.runs_at(now) {
            self.picture = None;
        }
        if first {
            unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
        }
        true
    }

    /// Above the windows, but below the dock, its panels and everything else that stays on top. Or behind everything.
    fn stand(&mut self, high: bool) {
        if self.high == Some(high) || self.shown.is_none() {
            return;
        }
        self.high = Some(high);
        mark(self.window, false);
        let put = |after: HWND| unsafe { SetWindowPos(self.window, after, 0, 0, 0, 0, STILL) };
        if high {
            put(HWND_TOPMOST);
            let topmost = |w: &HWND| unsafe { GetWindowLongPtrW(*w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 && IsWindowVisible(*w) != 0 };
            if let Some(last) = crate::apps::top_windows().into_iter().filter(|w| *w != self.window && topmost(w)).last() {
                put(last);
            }
        } else {
            put(HWND_NOTOPMOST);
            mark(self.window, true);
            put(HWND_BOTTOM);
        }
    }

    fn hide(&mut self, yes: bool) {
        if self.hidden != yes && self.shown.is_some() {
            self.hidden = yes;
            unsafe { ShowWindow(self.window, if yes { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        }
    }
}

/// Where the dragged widget goes when it is let go, and which others make room.
#[derive(Clone, PartialEq)]
struct Goal {
    screen: Screen,
    rect: Rect,
    others: Vec<(u64, Rect)>,
}

/// The button is down on a widget, or on a picture of the library (n = 0).
struct Grab {
    n: u64,
    /// The one that has the mouse.
    window: HWND,
    from: [i32; 2],
    /// Where in the widget the mouse holds it, from 0 to 1.
    part: [f32; 2],
    /// The edges that go with the mouse, and the size before. Without an edge the whole widget goes.
    edges: [i32; 2],
    size: Size,
    drags: bool,
    /// Its editor was open: this click only closes it.
    closes: bool,
    last: Option<[i32; 2]>,
    goal: Option<Goal>,
    since: Instant,
    slot: Option<Slot>,
}

/// The empty outline at the goal.
pub(super) struct Slot(pub HWND);

impl Slot {
    fn picture(s: &Screen, [w, h]: [i32; 2]) -> Picture {
        let (mut p, round, thin) = (Picture::new(w, h), s.px(look::BIG) as f32, s.px(look::STROKE));
        p.round_box([0, 0, w, h], round, |_| 0x5900_0000);
        p.round_box([thin, thin, w - 2 * thin, h - 2 * thin], round - thin as f32, |_| 0x59ff_ffff);
        p
    }

    fn new(s: &Screen, at: Rect) -> Option<Slot> {
        Slot::with(&Slot::picture(s, [at[2], at[3]]), [at[0], at[1]])
    }

    fn with(p: &Picture, [x, y]: [i32; 2]) -> Option<Slot> {
        Slot::shown(window(WS_EX_LAYERED | WS_EX_TRANSPARENT, [x, y, p.w, p.h], ""), p, [x, y])
    }

    /// One that can be clicked, so it has a name.
    pub(super) fn named(p: &Picture, [x, y]: [i32; 2], name: &str) -> Option<Slot> {
        Slot::shown(window(WS_EX_LAYERED, [x, y, p.w, p.h], name), p, [x, y])
    }

    fn shown(window: HWND, p: &Picture, [x, y]: [i32; 2]) -> Option<Slot> {
        let slot = (!window.is_null()).then_some(Slot(window))?; // from here on its end is looked after
        p.show(window, x, y, [x, x + p.w]);
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        Some(slot)
    }

    /// "Your new widget is here": a white plate that looks out around the widget in front of it, and the words below it, or above it at the lower edge.
    fn here(s: &Screen, [x, y, w, h]: Rect, round: f32) -> Option<Slot> {
        let (words, rim) = (Words::strong("Your new widget is here", look::TEXT[0] * s.scale, s.px(300.0), false), s.px(3.0));
        let (wide, high, gap) = (words.w + s.px(24.0), s.px(look::ROW), s.px(8.0));
        let left = (x + (w - wide) / 2).min(s.area[2] - gap - wide).max(s.area[0] + gap);
        let top = if y + h + gap + high <= s.area[3] - s.px(desk::foot()) { y + h + gap } else { y - gap - high };
        let (from, to) = ([left.min(x - rim), top.min(y - rim)], [(left + wide).max(x + w + rim), (top + high).max(y + h + rim)]);
        let mut p = Picture::new(to[0] - from[0], to[1] - from[1]);
        p.round_box([x - rim - from[0], y - rim - from[1], w + 2 * rim, h + 2 * rim], round * s.scale + rim as f32, |_| 0xffff_ffff);
        p.round_box([left - from[0], top - from[1], wide, high], s.px(look::NAME) as f32, |_| 0xf01c_1d22);
        words.draw(&mut p, left - from[0] + s.px(12.0), top - from[1] + (high - words.h) / 2, 0xffff_ffff);
        Slot::with(&p, from)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

pub(super) struct Free {
    /// None without a folder for it: then nothing here does anything.
    store: Option<Store>,
    dir: Option<PathBuf>,
    /// The person wants names on no picture of the screen, and the count in `SAVED` when that was read.
    hides: bool,
    saved: Option<u32>,
    all: Vec<Shown>,
    /// The numbers in the bar.
    pins: Vec<Pin>,
    /// What they say now.
    bar: Vec<crate::signs::Pin>,
    /// The temperatures were in the bar before they became a widget.
    pub(super) before: bool,
    /// The number whose menu was closed by a click, and when. That may be the click on the number itself.
    shut: Option<(u64, Instant)>,
    /// The widget whose timer was started last, and when.
    started: Option<(u64, Instant)>,
    read: bool,
    again: Option<Instant>,
    /// Those that have a name by now.
    screens: Vec<(String, Screen)>,
    /// All of them, as they were at the last look.
    seen: Vec<Screen>,
    /// The strip for the dock, as it was then.
    foot: f32,
    panes: Vec<Pane>,
    heat: Option<Arc<Heat>>,
    news: Option<Arc<News>>,
    /// The same as the reader gave it, without the clock.
    told: Option<Arc<News>>,
    beat: Option<Instant>,
    /// Only as long as a widget wants them.
    reader: Option<news::Reader>,
    /// Since when there are no numbers.
    cold: Option<Instant>,
    light: bool,
    moves: bool,
    /// The desktop is what one sees.
    lifted: bool,
    looked: Option<Instant>,
    front: isize,
    grab: Option<Grab>,
    /// The library, or the editor or the menu of the widget `edits`.
    panel: Option<List>,
    edits: Option<u64>,
    toast: Option<List>,
    undo: Option<Undo>,
    /// What there is, for the library.
    there: There,
    /// The one that the library just added, until when it is shown, and what shows it.
    new: Option<(u64, Instant, Option<Slot>)>,
    /// The library put something on the desktop.
    adds: bool,
    /// "Done" was clicked on this screen: as soon as the widgets lie behind the windows again, it says where they are.
    asks: Option<Screen>,
    /// On the widget under the mouse.
    cross: Option<Cross>,
}

impl Free {
    pub(super) fn new(dir: Option<PathBuf>) -> Free {
        Free {
            store: dir.as_deref().map(Store::new),
            dir,
            hides: true,
            saved: None,
            all: vec![],
            pins: vec![],
            bar: vec![],
            before: false,
            shut: None,
            started: None,
            read: false,
            again: None,
            screens: vec![],
            seen: vec![],
            foot: 0.0,
            panes: vec![],
            heat: None,
            news: None,
            told: None,
            beat: None,
            reader: None,
            cold: None,
            light: false,
            moves: false,
            lifted: false,
            looked: None,
            front: 0,
            grab: None,
            panel: None,
            edits: None,
            toast: None,
            undo: None,
            there: There::default(),
            new: None,
            adds: false,
            asks: None,
            cross: None,
        }
    }

    pub(super) fn wants_heat(&self) -> bool {
        self.panel.is_some() || self.cards().any(|card| matches!(card, Card::Heat(_)))
    }

    fn cards(&self) -> impl Iterator<Item = &Card> {
        self.all.iter().map(|w| &w.card).chain(self.pins.iter().map(|p| &p.card))
    }

    /// The numbers in the bar. None when nothing can be kept here: then the bar is as it was without widgets.
    pub(super) fn bar(&self) -> Option<&[crate::signs::Pin]> {
        self.store.as_ref().map(|_| &self.bar[..])
    }

    /// What the bars show now: what the computer says, and the numbers that the person put there.
    pub(super) fn signs<'a>(&self, reader: &'a mut Reader) -> Cow<'a, Signs> {
        let mut signs = stage::signs(reader);
        if !self.bar.is_empty() {
            signs.to_mut().pins.clone_from(&self.bar);
        }
        signs
    }

    /// The bar of this screen stays while the menu of one of its numbers is open.
    pub(super) fn holds(&self) -> Option<isize> {
        let of = self.edits.is_some_and(|n| self.pins.iter().any(|p| p.n == n));
        self.panel.as_ref().filter(|l| of && !l.leaving()).map(|l| l.screen.id)
    }

    /// Works out what the numbers in the bar say. They always stand in the same order.
    fn count(&mut self) {
        let heat = self.heat.as_deref().unwrap_or(&EMPTY.0);
        let news = self.news.as_deref().unwrap_or(&EMPTY.1);
        self.bar = self.pins.iter().map(|p| p.card.bar(p.n, heat, news)).collect();
        self.bar.sort_by_key(|p| [Sign::Temperatures, Sign::Limit, Sign::Agents, Sign::Today, Sign::Timer, Sign::Music].iter().position(|s| *s == p.sign));
    }

    /// Starts and ends reading what the widgets of words show. In a test the script says it.
    fn read_news(&mut self) {
        let cards = self.cards().chain(self.panes.iter().map(|p| &p.card));
        let wants = cards.map(Card::wants).fold([false; 4], |a, b| [0, 1, 2, 3].map(|n| a[n] | b[n]));
        if !cfg!(test) && wants != self.reader.as_ref().map_or([false; 4], |r| r.wants) {
            self.reader = (wants != [false; 4]).then(|| news::Reader::new(wants));
        }
    }

    /// Whether somebody may see one of the widgets of words, on the desktop or in the bar. A program in full screen covers the bar.
    fn reads(&self) -> bool {
        let bar = || !screens_off() && self.screens.iter().any(|(_, s)| !stage::full_screen(s.area));
        self.pins.iter().any(|p| p.card.wants() != [false; 4]) && bar() || self.panes.iter().any(|p| p.card.wants() != [false; 4] && p.seen())
    }

    /// Where each widget stands right now.
    #[cfg(test)]
    pub(super) fn places(&self) -> Vec<[i32; 4]> {
        self.panes.iter().map(|p| p.rest).collect()
    }

    /// The screen where something moves.
    pub(super) fn moving(&self) -> Option<isize> {
        let now = stage::now();
        let pane = self.panes.iter().find(|p| self.grab.as_ref().is_some_and(|g| g.drags && g.n == p.n) || p.runs(now));
        pane.map(|p| p.screen.id).or(self.panel.as_ref().or(self.toast.as_ref()).map(|l| l.screen.id))
    }

    pub(super) fn step(&mut self, mouse: Option<[i32; 2]>, clicks: &[Click], moves: bool, busy: &mut bool) {
        // Not in tests: it belongs to all threads, and so to all of them.
        if cfg!(not(test)) {
            wanted();
        }
        let (now, asked) = (stage::now(), ASKS.take());
        if self.store.is_none() {
            return;
        }
        self.switched();
        if !self.read && self.again.is_none_or(|t| now >= t) {
            self.load(now);
        }
        self.read_news();
        if self.cards().next().is_none() && self.panes.is_empty() && self.panel.is_none() && self.toast.is_none() && !asked && SAID.with_borrow(|all| all.is_empty()) {
            return;
        }
        self.moves = moves;
        let mut fresh = self.warm(now);
        let beat = self.beats(now);
        if fresh || beat {
            self.count();
        }
        fresh |= self.look(now);
        if asked {
            self.open_library(mouse);
        }
        // Letting go of a picture is the end of the drag, and no click in the library.
        let pulls = self.grab.as_ref().is_some_and(|g| g.n == 0);
        for &(message, window, at) in clicks {
            if let Some(n) = self.cross.as_ref().and_then(|c| c.hit(message, window, at)) {
                self.leave(Some(n), "removed", now, Store::remove);
            }
            self.click(message, window as HWND, at, now);
        }
        self.drag(mouse, now);
        self.panels(mouse, if pulls { &[] } else { clicks }, now, busy);
        self.show(fresh, beat, now, busy);
        if cfg!(not(test)) {
            BARE.store(self.panes.iter().any(|p| p.bare), SeqCst);
        }
        self.mark(mouse, now);
        self.point(now);
        self.ask();
    }

    /// Somebody may have used the switch for pictures of the screen. The widgets stay as they are, only Windows hears about it.
    fn switched(&mut self) {
        let saved = Some(SAVED.load(SeqCst));
        if std::mem::replace(&mut self.saved, saved) == saved {
            return;
        }
        let hides = self.dir.as_ref().is_none_or(|dir| crate::settings::saved_shows(dir).hidden);
        if std::mem::replace(&mut self.hides, hides) == hides {
            return;
        }
        for p in self.panes.iter_mut().filter(|p| p.card.private()) {
            p.clears = false;
            let bare = !hide(p.window, hides);
            if std::mem::replace(&mut p.bare, bare) != bare {
                p.key = None;
            }
        }
        // These come again as they have to be.
        self.cross = None;
        if self.edits.is_some() {
            self.close_panel();
        }
    }

    fn load(&mut self, now: Instant) {
        let Some(store) = &mut self.store else { return };
        match store.shown().and_then(|all| Ok((all, store.pins()?))) {
            Ok((all, pins)) => (self.all, self.pins, self.read, self.looked) = (all, pins, true, None),
            Err(_) => self.again = Some(now + AGAIN),
        }
        self.count();
    }

    /// Takes new numbers. True when there are some.
    fn warm(&mut self, now: Instant) -> bool {
        let told = news().filter(|new| !self.told.as_ref().is_some_and(|old| Arc::ptr_eq(old, new)));
        let other = told.is_some();
        if let Some(new) = told {
            let tick = if new.tick == 0 { drift_common::now() } else { new.tick };
            (self.news, self.told) = (Some(Arc::new(News { tick, ..(*new).clone() })), Some(new));
        }
        let new = match heat() {
            Some(new) => {
                self.cold = None;
                new
            }
            // Old numbers are no numbers.
            None if now.saturating_duration_since(*self.cold.get_or_insert(now)) >= WARMS && !self.heat.as_ref().is_some_and(|h| **h == Heat::default()) => Arc::default(),
            None => return other,
        };
        let other = other || !self.heat.as_ref().is_some_and(|old| Arc::ptr_eq(old, &new));
        self.heat = Some(new);
        other
    }

    /// Sets the clock for a song or a timer that runs. True when it was time for it.
    fn beats(&mut self, now: Instant) -> bool {
        let runs = self.news.as_ref().is_some_and(|news| self.cards().any(|card| card.runs(news)));
        if !runs || self.beat.is_some_and(|t| now.saturating_duration_since(t) < BEAT) {
            return false;
        }
        self.beat = Some(now);
        self.news.as_mut().into_iter().for_each(|news| Arc::make_mut(news).tick = drift_common::now());
        true
    }

    /// Looks now and then at the screens, at light and dark and at what lies in front. True when everything has to be drawn again.
    fn look(&mut self, now: Instant) -> bool {
        let front = stage::front();
        if front as isize == self.front && self.looked.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(LOOKS)) {
            return false;
        }
        (self.front, self.looked) = (front as isize, Some(now));
        let screens = screens();
        let other = self.seen != screens || self.foot != desk::foot();
        // One without a name may have it at the next look.
        let keyed = (other || self.screens.len() < screens.len())
            .then(|| if invented().is_some() { screens.iter().map(|s| (format!("screen {}", s.id), *s)).collect() } else { desk::keyed(&screens, &drift_engine::screens()) })
            .filter(|keyed| other || *keyed != self.screens);
        if let Some(keyed) = keyed {
            self.drop_grab(now);
            (self.screens, self.seen, self.foot) = (keyed, screens, desk::foot());
            self.arrange(now);
        } else if self.panes.is_empty() {
            self.arrange(now);
        }
        hear_screens();
        if let Some(shows) = desktop_shows(front) {
            self.lifted = shows;
        }
        for p in &mut self.panes {
            p.hide(p.top && stage::full_screen(p.screen.area));
        }
        let reads = self.reads();
        if let Some(r) = &mut self.reader {
            r.seen(reads);
        }
        let light = theme("SystemUsesLightTheme");
        if std::mem::replace(&mut self.light, light) != light {
            self.panes.iter_mut().for_each(|p| p.key = None);
            return true;
        }
        self.panes.iter().any(|p| p.late)
    }

    /// Brings every widget to its place. What has none on the screens of now waits without a window.
    fn arrange(&mut self, now: Instant) {
        let homes: Vec<_> = self.all.iter().map(|w| (w.home.clone(), w.card.size().points())).collect();
        let places = layout(&homes, &self.screens);
        let mut old: Vec<Pane> = self.panes.drain(..).collect();
        let hides = self.hides;
        for (w, at) in self.all.iter().zip(places) {
            let At::On(i, rest) = at else { continue };
            let screen = self.screens[i].1;
            let pane = match old.iter().position(|p| p.n == w.n) {
                Some(i) => {
                    let mut p = old.swap_remove(i);
                    if p.card != w.card {
                        p.clears = !(hides && w.card.private());
                        p.bare = !p.clears && !hide(p.window, true);
                    }
                    if p.card != w.card || p.screen.scale != screen.scale {
                        p.key = None;
                    }
                    if p.top != w.top {
                        p.high = None;
                    }
                    (p.card, p.top, p.screen, p.rest) = (w.card.clone(), w.top, screen, rest);
                    p.go([rest[0], rest[1]], self.moves, now);
                    Some(p)
                }
                None => Pane::new(w.n, w.card.clone(), w.top, screen, rest, [self.moves, hides], now),
            };
            self.panes.extend(pane);
        }
    }

    /// After a change: what the file says now.
    fn renew(&mut self, now: Instant) {
        if let Some(Ok((all, pins))) = self.store.as_mut().map(|store| Ok::<_, String>((store.shown()?, store.pins()?))) {
            (self.all, self.pins) = (all, pins);
        }
        self.count();
        self.tell();
        self.arrange(now);
    }

    /// Tells the library what there is.
    fn tell(&self) {
        let desk = self.all.iter().map(|w| (w.card.kind()[0], w.card.size().key()));
        *self.there.borrow_mut() = desk.chain(self.pins.iter().map(|p| (p.card.kind()[0], IN_BAR.into()))).collect();
    }

    /// Shows for a moment where the new widget is, also when the library covers its place.
    fn point(&mut self, now: Instant) {
        let Some((n, end, slot)) = &mut self.new else { return };
        let Some(p) = self.panes.iter_mut().find(|p| p.n == *n) else { return self.new = None };
        if now >= *end || self.adds && (self.edits.is_some() || !self.panel.as_ref().is_some_and(|l| !l.leaving())) {
            p.high = None;
            self.new = None;
        } else if slot.is_none() && p.shown.is_some() {
            *slot = Slot::here(&p.screen, p.rest, desk::tile::round(p.card.size()));
            unsafe { SetWindowPos(p.window, HWND_TOPMOST, 0, 0, 0, 0, STILL) };
        }
    }

    /// Says where the new widgets are, when nobody can see them after "Done".
    fn ask(&mut self) {
        let Some(s) = self.asks.filter(|_| self.panel.is_none()) else { return };
        let mut behind = self.panes.iter().filter(|p| !p.top && !p.hidden);
        if !self.lifted && behind.clone().any(|p| p.high != Some(false)) {
            return; // they are on their way
        }
        self.asks = None;
        if !self.lifted && behind.any(|p| buried(p.window, p.rest)) {
            self.undo = None;
            self.say_with(s, "Your widgets lie behind your windows", Some(Way::Desktop));
        }
    }

    fn show(&mut self, fresh: bool, beat: bool, now: Instant, busy: &mut bool) {
        let (heat, news) = (self.heat.clone(), self.news.clone());
        // On its way out of the library it is still the picture from there.
        let sample = self.panes.iter().any(|p| p.n == 0).then(|| News::sample(news::long()));
        let placed: Vec<Shown> = self.all.iter().filter(|w| self.panes.iter().any(|p| p.n == w.n)).cloned().collect();
        // The library brings them to the front, or a new one would land unseen behind a window.
        let (teller, up) = (heat.as_ref().and_then(|heat| teller(&placed, heat)), self.lifted || self.panel.is_some() && self.edits.is_none());
        let drags = self.grab.as_ref().filter(|g| g.drags).map(|g| g.n);
        self.panes.retain_mut(|p| {
            let fresh = fresh || beat && !p.late && news.as_ref().is_some_and(|news| p.card.runs(news));
            let fine = p.show(heat.as_deref(), if p.n == 0 { sample.as_ref() } else { news.as_deref() }, fresh, self.light, teller != Some(p.n), now);
            if drags != Some(p.n) {
                p.stand(up || p.top);
            }
            *busy |= p.runs(now);
            fine
        });
        *busy |= drags.is_some();
    }

    /// The cross on the widget under the mouse. None while one is dragged.
    fn mark(&mut self, mouse: Option<[i32; 2]>, now: Instant) {
        let old = self.cross.take();
        let Some(m) = mouse.filter(|_| self.grab.as_ref().is_none_or(|g| !g.drags)) else { return };
        let all = self.panes.iter().filter(|p| p.n != 0 && p.shown.is_some() && !p.hidden && !p.runs(now)).map(|p| {
            let ([x, y], [w, h]) = (p.corner(now), p.size());
            Of { n: p.n, window: p.window, at: [x, y, w, h], screen: p.screen, high: p.high == Some(true), private: self.hides && p.card.private(), name: p.card.kind()[1] }
        });
        self.cross = Cross::step(old, all, m, now);
    }

    fn pane(&self, n: u64) -> Option<&Pane> {
        self.panes.iter().find(|p| p.n == n)
    }

    /// The places at rest of the others on this screen.
    fn others(&self, s: &Screen, n: u64) -> (Vec<u64>, Vec<Rect>) {
        self.panes.iter().filter(|p| p.n != n && p.n != 0 && p.screen.id == s.id).map(|p| (p.n, p.rest)).unzip()
    }

    fn home(&self, s: &Screen, at: Rect) -> Option<Home> {
        let i = self.screens.iter().position(|k| k.1.id == s.id)?;
        Some(Home::of(&self.screens[i].0, &format!("Screen {}", i + 1), s, at))
    }

    fn click(&mut self, message: u32, window: HWND, at: [i32; 2], now: Instant) {
        if message == WM_LBUTTONUP && self.grab.as_ref().is_some_and(|g| g.window == window) {
            return self.let_go(now);
        }
        let Some(p) = self.panes.iter().find(|p| p.window == window && p.n != 0) else { return };
        match message {
            WM_LBUTTONDOWN => {
                let ([x, y], [w, h]) = (p.corner(now), p.size());
                let part = [(at[0] - x) as f32 / w as f32, (at[1] - y) as f32 / h as f32];
                let edges = rim([at[0] - x, at[1] - y].map(|v| v as f32 / p.screen.scale), p.card.size().points());
                self.grab = Some(Grab { n: p.n, window, from: at, part, edges, size: p.card.size(), drags: false, closes: self.edits == Some(p.n) && self.panel.as_ref().is_some_and(|l| !l.leaving()), last: None, goal: None, since: now, slot: None });
                stage::key(VK_ESCAPE); // what was pressed before does not end it
            }
            WM_RBUTTONUP => self.open_menu(p.n, at),
            _ => {}
        }
    }

    fn drag(&mut self, mouse: Option<[i32; 2]>, now: Instant) {
        let Some(mut g) = self.grab.take() else { return };
        if stage::captured() != g.window || stage::key(VK_ESCAPE) {
            self.grab = Some(g);
            return self.drop_grab(now);
        }
        let Some(m) = mouse else {
            self.grab = Some(g);
            return;
        };
        let Some(i) = self.panes.iter().position(|p| p.n == g.n) else { return };
        if !g.drags {
            let far = [0, 1].map(|i| (m[i] - g.from[i]) as f32);
            if far[0].hypot(far[1]) < PULLS * self.panes[i].screen.scale {
                self.grab = Some(g);
                return;
            }
            g.drags = true;
            self.close_panel();
        }
        if g.edges != [0, 0] {
            self.stretch(&mut g, i, m, now);
            self.grab = Some(g);
            return;
        }
        if g.last != Some(m) {
            g.last = Some(m);
            let p = &mut self.panes[i];
            if let Some(s) = screen(screen_at(m)).filter(|s| *s != p.screen) {
                // On a screen with another scale it gets the size that it will have there.
                (p.screen, p.key) = (s, None);
            }
            let (size, s) = (p.size(), p.screen);
            let corner = [0, 1].map(|i| m[i] - (size[i] as f32 * g.part[i]).round() as i32);
            p.at = corner.map(|v| Move::new_at(v as f32, now));
            let (names, rects) = self.others(&s, g.n);
            let (ground, at) = (Ground::of(&s), [corner[0], corner[1], size[0], size[1]]);
            // Back on the library means: rather not.
            let back = g.n == 0 && self.panel.as_ref().is_some_and(|l| l.contains(m));
            let goal = ground.put(ground.snap(at, &rects), &rects).filter(|_| !back && self.screens.iter().any(|k| k.1.id == s.id));
            let goal = goal.map(|(rect, steps)| Goal { screen: s, rect, others: steps.into_iter().map(|(i, r)| (names[i], r)).collect() });
            if goal != g.goal {
                if g.goal.as_ref().map(|o| o.rect) != goal.as_ref().map(|o| o.rect) {
                    g.slot = goal.as_ref().and_then(|o| Slot::new(&s, o.rect));
                    unsafe { SetWindowPos(self.panes[i].window, HWND_TOPMOST, 0, 0, 0, 0, STILL) };
                }
                (g.goal, g.since) = (goal, now);
            }
            let p = &mut self.panes[i];
            if p.high != Some(true) {
                mark(p.window, false);
                unsafe { SetWindowPos(p.window, HWND_TOPMOST, 0, 0, 0, 0, STILL) };
                p.high = Some(true);
            }
        }
        if now.saturating_duration_since(g.since) >= AGREES {
            let steps: &[(u64, Rect)] = g.goal.as_ref().map_or(&[], |o| &o.others);
            for p in self.panes.iter_mut().filter(|p| p.n != g.n) {
                let to = steps.iter().find(|(n, _)| *n == p.n).map_or(p.rest, |s| s.1);
                p.go([to[0], to[1]], self.moves, now);
            }
        }
        self.grab = Some(g);
    }

    /// An edge of it goes with the mouse. What is in it follows at once.
    fn stretch(&mut self, g: &mut Grab, i: usize, m: [i32; 2], now: Instant) {
        let (s, rest) = (self.panes[i].screen, self.panes[i].rest);
        let by = [m[0] - g.from[0], m[1] - g.from[1]];
        let most = self.panes[i].card.most();
        let (rect, size) = Ground::of(&s).pull(rest, g.size, g.edges, by, most, &self.others(&s, g.n).1, stage::key(VK_MENU));
        let p = &mut self.panes[i];
        p.at = [rect[0], rect[1]].map(|v| Move::new_at(v as f32, now));
        if p.card.size() != size {
            p.card.resize(size);
            p.key = None;
        }
        if p.high != Some(true) {
            mark(p.window, false);
            unsafe { SetWindowPos(p.window, HWND_TOPMOST, 0, 0, 0, 0, STILL) };
            p.high = Some(true);
        }
        g.goal = Some(Goal { screen: s, rect, others: vec![] });
    }

    /// The button of a widget that was clicked.
    fn button(&self, g: &Grab, now: Instant) -> Option<(Screen, Press)> {
        let (p, news) = (self.pane(g.n)?, self.news.as_ref()?);
        let at = p.corner(now);
        let press = p.card.press([0, 1].map(|i| (g.from[i] - at[i]) as f32 / p.screen.scale), news)?;
        Some((p.screen, press))
    }

    fn press(&mut self, s: Screen, press: Press) {
        if !press.go() {
            self.say(s, ISLAND_OFF, false);
        }
        self.reader.iter().for_each(|r| r.soon());
    }

    /// The button came up: a click opens the editor, a drag ends where the outline is.
    fn let_go(&mut self, now: Instant) {
        let Some(g) = self.grab.take() else { return };
        if !g.drags {
            if g.closes {
                self.close_panel();
            } else if let Some((s, press)) = self.button(&g, now) {
                // Where "start" was there is "pause" a moment later, and a double click must not hit that, too.
                let twice = self.started.take().is_some_and(|(n, since)| n == g.n && now.saturating_duration_since(since) < CLICK);
                if !twice {
                    self.started = matches!(press, Press::Start(_)).then_some((g.n, now));
                    self.press(s, press);
                }
            } else {
                self.open_editor(g.n);
            }
            return;
        }
        let Some(goal) = g.goal.clone() else {
            let back = g.n == 0 && g.last.is_some_and(|m| self.panel.as_ref().is_some_and(|l| l.contains(m)));
            let s = self.pane(g.n).map(|p| p.screen);
            self.grab = Some(g);
            self.drop_grab(now);
            if let Some(s) = s.filter(|_| !back) {
                let ready = self.screens.iter().any(|k| k.1.id == s.id);
                self.say(s, if ready { "No room here" } else { NOT_READY }, false);
            }
            return;
        };
        let home = |r| self.home(&goal.screen, r);
        let (Some(mine), Some((card, top))) = (home(goal.rect), self.pane(g.n).map(|p| (p.card.clone(), p.top))) else { return self.arrange(now) };
        let mut homes: Vec<_> = goal.others.iter().filter_map(|(n, r)| Some((*n, home(*r)?))).collect();
        let Some(store) = &mut self.store else { return };
        let done = if g.n == 0 {
            store.add(&card, &mine, &homes).map(|n| {
                // The window under the mouse is the new widget from now on.
                self.panes.iter_mut().filter(|p| p.n == 0).for_each(|p| (p.n, p.key) = (n, None));
            })
        } else {
            homes.push((g.n, mine));
            if g.edges == [0, 0] { store.moved(&homes) } else { store.set(g.n, &card, top, &homes) }
        };
        if g.n == 0 {
            self.close_panel();
        }
        self.panes.iter_mut().filter(|p| p.n != 0).for_each(|p| p.high = None);
        self.renew(now);
        if done.is_err() {
            self.say(goal.screen, NOT_SAVED, false);
        }
    }

    /// Ends a drag without a change.
    fn drop_grab(&mut self, now: Instant) {
        let Some(g) = self.grab.take().filter(|g| g.drags) else { return };
        if g.n == 0 {
            let kind = self.pane(0).map_or("", |p| p.card.kind()[0]);
            self.panes.retain(|p| p.n != 0);
            // The picture that was pressed is free again, and the button that was down all the time closes nothing.
            stage::key(VK_LBUTTON);
            let library = self.library(kind);
            if let Some(list) = &mut self.panel {
                list.widget = Some(library);
            }
        }
        self.panes.iter_mut().for_each(|p| p.high = None);
        self.arrange(now);
    }

    fn open(&mut self, screen: Screen, near: Near, widget: Instance, private: bool) {
        // What was pressed until now does not close it again at once.
        let _ = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON].map(stage::key);
        self.panel = List::panel_at(Stand::free(screen, near), self.moves, widget, private);
    }

    fn library(&mut self, kind: &str) -> Instance {
        let warm = self.pins.iter().any(|p| matches!(p.card, Card::Heat(_)));
        let hint = self.before && !warm && !self.store.as_mut().is_none_or(Store::is_told);
        Instance::new(Library::new(self.heat.clone().unwrap_or_default(), self.there.clone(), kind, hint))
    }

    fn open_library(&mut self, mouse: Option<[i32; 2]>) {
        let Some(s) = mouse.and_then(|m| screen(screen_at(m))).or(self.screens.first().map(|s| s.1)) else { return };
        (self.edits, self.adds, self.asks) = (None, false, None);
        self.tell();
        let library = self.library("");
        self.open(s, Near::Centre, library, false);
    }

    fn open_editor(&mut self, n: u64) {
        let Some((s, rest, card, top, bare)) = self.pane(n).map(|p| (p.screen, p.rest, p.card.clone(), p.top, p.bare)) else { return };
        self.edits = Some(n);
        let private = self.hides && card.private();
        let (heat, news) = (self.heat.clone().unwrap_or_default(), self.news.clone().unwrap_or_default());
        let widget = |bare| Instance::new(Edit::new(card.clone(), top, heat.clone(), &news, bare));
        let private = private && !bare;
        self.open(s, Near::Beside(rest), widget(bare), private); // it lists the projects
        if private && self.panel.is_none() {
            self.open(s, Near::Beside(rest), widget(true), false); // not when Windows does not hide it
        }
    }

    fn open_menu(&mut self, n: u64, at: [i32; 2]) {
        let Some((s, kind, bar)) = self.pane(n).map(|p| (p.screen, p.card.kind(), p.card.for_bar())) else { return };
        self.edits = Some(n);
        let bar = bar && !self.pins.iter().any(|p| p.card.kind() == kind);
        self.open(s, Near::At(at), Instance::new(Menu::new(bar)), false);
    }

    /// A click on the button for music in the bar. Without music there is only its menu.
    fn play(&mut self, data: &Value, now: Instant) {
        let plays = self.news.as_ref().and_then(|news| news.music.as_ref()).is_some_and(|song| song.can[1]);
        let at = data.get(1).and_then(|at| serde_json::from_value(at.clone()).ok());
        match at.and_then(|at| screen(screen_at(at))).filter(|_| plays) {
            Some(s) => self.press(s, Press::Play),
            None => self.open_bar(data, now),
        }
    }

    /// The menu of a number in the bar. A second click on it only closes the menu.
    fn open_bar(&mut self, data: &Value, now: Instant) {
        let Some((n, at)) = serde_json::from_value::<(u64, [i32; 2])>(data.clone()).ok().filter(|d| self.pins.iter().any(|p| p.n == d.0)) else { return };
        if self.shut.take().is_some_and(|(old, since)| old == n && now.saturating_duration_since(since) < CLICK) {
            return;
        }
        let Some(s) = screen(screen_at(at)) else { return };
        self.edits = Some(n);
        self.open(s, Near::Above(at), Instance::new(Menu::bar()), false);
    }

    /// Out of the bar: to where it was before, or as a small widget to the first free place.
    fn to_desk(&mut self, now: Instant) {
        let (Some(n), Some(s)) = (self.edits, self.panel.as_ref().map(|l| l.screen)) else { return };
        let Some((mut card, home)) = self.pins.iter().find(|p| p.n == n).map(|p| (p.card.clone(), p.home.clone())) else { return };
        let old = home.as_ref().and_then(|home| {
            let s = self.screens.iter().find(|k| k.0 == home.screen)?.1;
            Some((s, Ground::of(&s).free_spot(home.on(&s, card.size().points()), &self.others(&s, 0).1)?))
        });
        let place = old.or_else(|| {
            card.resize(Size::SMALL);
            let [w, h] = card.size().points().map(|v| s.px(v));
            Some((s, Ground::of(&s).free_spot(desk::inside(&s, [s.area[0], s.area[1], w, h]), &self.others(&s, 0).1)?))
        });
        let Some((on, spot)) = place else { return self.say(s, "No room on this screen. Remove a widget first", false) };
        let Some(home) = self.home(&on, spot) else { return self.say(s, NOT_READY, false) };
        let Some(Ok(undo)) = self.store.as_mut().map(|store| store.to_desk(n, &card, &home)) else { return self.say(s, NOT_SAVED, false) };
        self.undo = Some(undo);
        self.close_panel();
        // It is shown for a moment, also when a window lies over its place.
        (self.edits, self.adds, self.new) = (None, false, Some((n, now + SHOWS, None)));
        self.renew(now);
        self.say(s, &format!("{} moved to the desktop", card.kind()[1]), true);
    }

    fn close_panel(&mut self) {
        self.panel = self.panel.take().and_then(|l| if l.leaving() { Some(l) } else { l.dismiss() });
    }

    fn say(&mut self, s: Screen, text: &str, undo: bool) {
        // Another line does not take away the way back.
        let undo = undo || self.undo.is_some() && self.toast.as_ref().is_some_and(|l| !l.leaving());
        self.say_with(s, text, undo.then_some(Way::Undo));
    }

    fn say_with(&mut self, s: Screen, text: &str, way: Option<Way>) {
        self.toast = List::panel_at(Stand::line(s, self.panel.as_ref()), self.moves, Instance::new(Toast::new(text, way)), false);
    }

    /// The step of the library or the editor, and of the line about what happened.
    fn panels(&mut self, mouse: Option<[i32; 2]>, clicks: &[Click], now: Instant, busy: &mut bool) {
        // A picture on its way out of the library: the mouse is not the library's any more.
        let held = self.grab.as_ref().is_some_and(|g| g.drags && g.n == 0);
        if let Some(l) = self.panel.as_mut().filter(|l| !l.leaving() && !held) {
            let [esc, left, right] = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON].map(stage::key);
            let own = stage::captured() == l.layer.over || clicks.iter().any(|c| c.1 == l.layer.over as isize);
            let outside = !own && !mouse.is_some_and(|m| l.contains(m));
            if esc || stage::another_in_front(&mut l.front) || outside && (left || right) {
                self.shut = self.edits.map(|n| (n, now));
                self.close_panel();
            }
        }
        if let (Some(l), Some(p)) = (&mut self.panel, self.edits.and_then(|n| self.panes.iter().find(|p| p.n == n))) {
            l.follow(p.rest, self.moves);
        }
        if let Some(l) = &mut self.toast {
            l.renew(Stand::line(l.screen, self.panel.as_ref()), self.moves);
        }
        let turned = WHEEL.take();
        if !held {
            wheel(&mut self.panel, turned);
        }
        for list in [&mut self.panel, &mut self.toast] {
            for c in clicks.iter().filter(|_| !held) {
                if list.as_ref().is_some_and(|l| l.layer.over as isize == c.1) {
                    press(list, c.0, c.2);
                }
            }
        }
        let signs = Signs { heat: self.heat.clone(), news: self.news.clone(), ..Signs::default() };
        if !held {
            turn(&mut self.panel, mouse, &signs, now, self.moves, busy);
        }
        turn(&mut self.toast, mouse, &signs, now, self.moves, busy);
        for (name, data) in SAID.take() {
            self.hear(name, data, mouse, now);
        }
    }

    fn hear(&mut self, name: &str, data: Value, mouse: Option<[i32; 2]>, now: Instant) {
        match name {
            "add" => self.add(&data, now),
            "drag" => self.pull(&data, mouse, now),
            "set" => self.set(&data, now),
            "edit" => self.edits.into_iter().for_each(|n| self.open_editor(n)),
            "to_bar" => self.leave(self.edits, "moved to the bar", now, Store::to_bar),
            "bar" => self.open_bar(&data, now),
            "play" => self.play(&data, now),
            "to_desk" => self.to_desk(now),
            "hint" => self.store.iter_mut().for_each(|store| drop(store.told())), // not saved: then it comes once more
            "remove" => self.leave(self.edits, "removed", now, Store::remove),
            "undo" => self.bring_back(now),
            "pin" => self.pin(&data, now),
            "gone" => match data.as_u64() {
                Some(0) => self.leave_all(now),
                n => self.leave(n, "removed", now, Store::remove),
            },
            "take" => self.leave(self.newest(&data), "removed", now, Store::remove),
            "done" => {
                self.asks = self.panel.as_ref().map(|l| l.screen).filter(|_| self.adds && !self.all.is_empty());
                self.close_panel();
            }
            "desktop" => {
                self.toast = self.toast.take().and_then(List::dismiss);
                // The keys would bring the windows back when the desktop is there already.
                if !self.lifted {
                    show_desktop();
                }
            }
            _ => {}
        }
    }

    fn fresh(&self, said: &Value) -> Option<Card> {
        Card::fresh(said, self.heat.as_deref().unwrap_or(&EMPTY.0), news::long())
    }

    /// A new widget from the library, at the first free place. One that the library does not cover goes before.
    fn add(&mut self, data: &Value, now: Instant) {
        let (Some(card), Some(s)) = (self.fresh(data), self.panel.as_ref().map(|l| l.screen)) else { return };
        let ([w, h], taken) = (card.size().points().map(|v| s.px(v)), self.others(&s, 0).1);
        let covered = self.panel.as_ref().map(|l| l.area);
        let spot = |taken: &[Rect]| Ground::of(&s).free_spot(desk::inside(&s, [s.area[0], s.area[1], w, h]), taken);
        let spot = spot(&taken.iter().copied().chain(covered).collect::<Vec<_>>()).or_else(|| spot(&taken));
        let Some(spot) = spot else { return self.say(s, "No room on this screen. Remove a widget first", false) };
        let Some(home) = self.home(&s, spot) else { return self.say(s, NOT_READY, false) };
        let Some(Ok(n)) = self.store.as_mut().map(|store| store.add(&card, &home, &[])) else { return self.say(s, NOT_SAVED, false) };
        if let Some(p) = self.new.take().and_then(|(old, ..)| self.panes.iter_mut().find(|p| p.n == old)) {
            p.high = None;
        }
        (self.new, self.adds) = (Some((n, now + SHOWS, None)), true);
        self.renew(now);
    }

    /// A new number in the bar. One of a kind is enough.
    fn pin(&mut self, data: &Value, now: Instant) {
        let (Some(card), Some(s)) = (self.fresh(data), self.panel.as_ref().map(|l| l.screen)) else { return };
        if self.pins.iter().any(|p| p.card.kind() == card.kind()) {
            return;
        }
        match self.store.as_mut().map(|store| store.pin(&card)) {
            Some(Ok(_)) => self.renew(now),
            _ => self.say(s, NOT_SAVED, false),
        }
    }

    /// The last one of this kind and size that was added, or the number in the bar.
    fn newest(&self, data: &Value) -> Option<u64> {
        if data["size"] == IN_BAR {
            return self.pins.iter().find(|p| data["kind"] == p.card.kind()[0]).map(|p| p.n);
        }
        self.all.iter().filter(|w| data["kind"] == w.card.kind()[0] && data["size"] == w.card.size().key()).map(|w| w.n).max()
    }

    /// A picture is dragged out of the library: a widget that is not saved yet follows the mouse.
    fn pull(&mut self, data: &Value, mouse: Option<[i32; 2]>, now: Instant) {
        let (Some(card), Some(m), Some(list)) = (self.fresh(data), mouse, &self.panel) else { return };
        let (s, window) = (list.screen, list.layer.over);
        let size = card.size();
        let [w, h] = size.points().map(|v| s.px(v));
        let Some(pane) = Pane::new(0, card, false, s, [m[0] - w / 2, m[1] - h / 2, w, h], [self.moves, self.hides], now) else { return };
        self.panes.push(pane);
        self.grab = Some(Grab { n: 0, window, from: m, part: [0.5, 0.5], edges: [0, 0], size, drags: true, closes: false, last: None, goal: None, since: now, slot: None });
    }

    fn set(&mut self, data: &Value, now: Instant) {
        let (Some(n), Some(card)) = (self.edits, Card::read(data)) else { return };
        let Some((s, old)) = self.pane(n).map(|p| (p.screen, p.rest)) else { return };
        let Some(home) = self.all.iter().find(|w| w.n == n).map(|w| w.home.clone()) else { return };
        let mut homes = vec![];
        if card.size().points().map(|v| s.px(v)) != [old[2], old[3]] {
            let (names, rects) = self.others(&s, n);
            let Some((rect, steps)) = Ground::of(&s).put(home.on(&s, card.size().points()), &rects) else {
                self.open_editor(n); // it shows the old size again
                return self.say(s, "No room for this size. Remove a widget first", false);
            };
            homes.extend(self.home(&s, rect).map(|h| (n, h)));
            homes.extend(steps.into_iter().filter_map(|(i, r)| Some((names[i], self.home(&s, r)?))));
        }
        let Some(store) = &mut self.store else { return };
        let done = store.set(n, &card, data["top"] == true, &homes);
        self.renew(now);
        if done.is_err() {
            self.open_editor(n);
            self.say(s, NOT_SAVED, false);
        }
    }

    /// A widget goes away from where it is. Its own panel closes, the library stays.
    fn leave(&mut self, n: Option<u64>, where_to: &str, now: Instant, how: impl FnOnce(&mut Store, u64) -> drift_common::Res<Undo>) {
        let Some(n) = n else { return };
        let Some(s) = self.pane(n).map(|p| p.screen).or(self.panel.as_ref().map(|l| l.screen)).or(self.screens.first().map(|k| k.1)) else { return };
        let desk = self.all.iter().find(|w| w.n == n).map(|w| &w.card);
        let Some(name) = desk.or(self.pins.iter().find(|p| p.n == n).map(|p| &p.card)).map(|card| card.kind()[1]) else { return };
        let Some(store) = &mut self.store else { return };
        let done = how(store, n);
        let at = self.pane(n).map(|p| p.rest);
        self.left(done, s, &format!("{name} {where_to}"), at, now);
    }

    fn leave_all(&mut self, now: Instant) {
        let first = self.screens.first().map(|k| k.1);
        let (Some(s), Some(store)) = (self.panes.first().map(|p| p.screen).or(first), &mut self.store) else { return };
        let done = store.clear();
        self.left(done, s, "All widgets removed", None, now);
    }

    /// `at`: where it was. The line and its "Undo" stand there, unless an open panel covers that.
    fn left(&mut self, done: drift_common::Res<Undo>, s: Screen, words: &str, at: Option<Rect>, now: Instant) {
        match done {
            Ok(old) => {
                self.undo = Some(old);
                if self.edits.is_some() {
                    self.close_panel();
                }
                self.renew(now);
                let covered = |at: &Rect| self.panel.as_ref().is_some_and(|l| !l.leaving() && l.screen.id == s.id && l.area[0] < at[0] + at[2] && at[0] < l.area[0] + l.area[2] && l.area[1] < at[1] + at[3] && at[1] < l.area[1] + l.area[3]);
                match at.filter(|at| !covered(at)) {
                    Some(at) => self.toast = List::panel_at(Stand::free(s, Near::On(at)), self.moves, Instance::new(Toast::new(words, Some(Way::Undo))), false),
                    None => self.say(s, words, true),
                }
            }
            Err(_) => self.say(s, NOT_SAVED, false),
        }
    }

    fn bring_back(&mut self, now: Instant) {
        let (Some(old), Some(s)) = (self.undo.take(), self.toast.as_ref().map(|l| l.screen)) else { return };
        self.toast = self.toast.take().and_then(List::dismiss);
        if self.store.as_mut().is_none_or(|store| store.undo(old.clone()).is_err()) {
            self.undo = Some(old);
            return self.say(s, NOT_SAVED, true);
        }
        self.renew(now);
        // Its place was taken in the meantime, and the screen is full.
        if self.all.iter().any(|w| self.pane(w.n).is_none() && self.screens.iter().any(|k| k.0 == w.home.screen)) {
            self.say(s, "No room for every widget. Remove one to see the rest", false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        acceptance::{style, title, visible},
        pinned::tests::{script, warm, Rig},
    };
    use super::*;
    use crate::{
        desk::{
            library::Library,
            tile::{Size, Tile},
        },
        signs::Signs,
        widgets::{Area, Widget},
    };
    use std::os::windows::fs::OpenOptionsExt;

    thread_local! {
        /// What a test says about the desktop.
        pub(super) static SHOWS: Cell<Option<Option<bool>>> = const { Cell::new(Some(Some(false))) };
        /// Whether the screens are off.
        pub(super) static DARK: Cell<Option<bool>> = const { Cell::new(Some(false)) };
        /// So often a test asked for the desktop.
        pub(super) static DESKTOPS: Cell<usize> = const { Cell::new(0) };
        pub(super) static DRAWN: Cell<usize> = const { Cell::new(0) };
        /// Windows hides nothing while the screen is shared.
        pub(super) static REFUSES: Cell<bool> = const { Cell::new(false) };
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("drift-free-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The free widgets of a folder on the two invented screens.
    struct Desk {
        rig: Rig,
        dir: PathBuf,
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            SHOWS.set(Some(Some(false)));
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Desk {
        fn new(name: &str, scale: f32, moves: bool) -> Desk {
            let mut d = Desk { rig: Rig::new(scale, moves), dir: folder(name) };
            d.restart();
            d
        }

        fn restart(&mut self) {
            self.free().panes.clear();
            self.rig.glass.free = Free::new(Some(self.dir.clone()));
            self.wait(500);
        }

        fn free(&mut self) -> &mut Free {
            &mut self.rig.glass.free
        }

        fn wait(&mut self, ms: u64) {
            let at = self.rig.away(0);
            self.rig.run(ms, at);
        }

        fn file(&self) -> Option<Vec<u8>> {
            let all: Vec<_> = std::fs::read_dir(&self.dir).unwrap().map(|f| f.unwrap().path()).collect();
            all.iter().find(|f| f.extension().is_some_and(|e| e == "json")).map(|f| std::fs::read(f).unwrap())
        }

        fn panel(&self) -> &List {
            self.rig.glass.free.panel.as_ref().filter(|l| !l.leaving()).expect("a panel")
        }

        /// The middle of this area of the open panel.
        fn spot(&self, areas: Vec<Area>, id: u32) -> [i32; 2] {
            let (l, [x, y, w, h]) = (self.panel(), areas.iter().find(|a| a.id == id).expect("the area").rect);
            [l.area[0] + x + w / 2, l.area[1] + y + h / 2 + l.low()]
        }

        fn library(&mut self) {
            ask();
            self.wait(400);
        }

        /// The picture of a size in the library: 0 is Small, 1 Medium, 2 Large.
        fn picture(&self, size: u32) -> [i32; 2] {
            self.spot(Library::default().areas(&self.panel().screen), size + 2)
        }

        /// A click on it, and the wait until it can be clicked again.
        fn pick(&mut self, size: u32) {
            let at = self.picture(size);
            self.click_panel(at);
            self.wait(2000);
        }

        /// A click on the area of the open panel whose name begins so.
        fn click_named(&mut self, name: &str) {
            let at = named(self, name);
            self.click_panel(at);
        }

        /// A click on the button of the line.
        fn click_line(&mut self) {
            let l = self.free().toast.as_ref().unwrap();
            let (w, at) = (l.layer.over, [l.area[0] + l.area[2] - 40, l.area[1] + l.area[3] / 2]);
            self.rig.click(w, at);
            self.wait(500);
        }

        fn click_panel(&mut self, at: [i32; 2]) {
            let w = self.panel().layer.over;
            self.rig.click(w, at);
            self.wait(400);
        }

        /// Adds widgets by a click in the library, and closes it.
        fn add(&mut self, sizes: &[u32]) {
            self.library();
            for size in sizes {
                self.pick(*size);
            }
            self.close();
        }

        fn close(&mut self) {
            script(|s| s.keys = Some(vec![VK_ESCAPE]));
            self.wait(10);
            script(|s| s.keys = Some(vec![]));
            self.wait(400);
            assert!(self.free().panel.is_none(), "Escape closes the panel");
        }

        fn rests(&self) -> Vec<(u64, Rect)> {
            self.rig.glass.free.panes.iter().map(|p| (p.n, p.rest)).collect()
        }

        fn window(&self, n: u64) -> HWND {
            self.rig.glass.free.pane(n).expect("the widget").window
        }

        fn middle(&self, n: u64) -> [i32; 2] {
            let [x, y, w, h] = self.rig.glass.free.pane(n).expect("the widget").rest;
            [x + w / 2, y + h / 2]
        }

        fn down(&mut self, w: HWND, at: [i32; 2]) {
            self.rig.point(w, at);
            script(|s| (s.mouse, s.captured) = (Some(at), Some(w as isize)));
            unsafe { SendMessageW(w, WM_LBUTTONDOWN, 0, 0) };
            self.rig.step(10, at);
        }

        fn up(&mut self, w: HWND, at: [i32; 2]) {
            script(|s| (s.mouse, s.captured) = (Some(at), Some(0)));
            // As Windows does it: the message comes first, then the mouse is free.
            unsafe { SendMessageW(w, WM_LBUTTONUP, 0, 0) };
            self.rig.step(10, at);
        }

        fn editor(&mut self, n: u64) {
            let (w, at) = (self.window(n), self.middle(n));
            self.rig.click(w, at);
            self.wait(400);
        }

        /// "Remove" in its menu.
        fn drop_it(&mut self, n: u64) {
            let (w, at) = (self.window(n), self.middle(n));
            self.rig.right_click(w, at);
            self.wait(400);
            self.click_named("Remove");
        }

        fn cross(&self) -> Option<(HWND, Rect)> {
            self.rig.glass.free.cross.as_ref()?.window()
        }

        fn toast(&self) -> Option<String> {
            self.rig.glass.free.toast.as_ref().filter(|l| !l.leaving()).map(|l| l.widget.as_ref().unwrap().words())
        }
    }

    fn apart(all: &[(u64, Rect)]) -> bool {
        let hit = |a: &Rect, b: &Rect| a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
        all.iter().enumerate().all(|(i, a)| all[i + 1..].iter().all(|b| !hit(&a.1, &b.1)))
    }

    #[test]
    fn a_cross_on_the_widget_takes_it_away_and_undo_brings_it_back() {
        for scale in [1.0, 1.5] {
            let mut d = Desk::new("cross", scale, false);
            d.add(&[0, 0]);
            let (all, file) = (d.rests(), d.file());
            let ((n, [x, y, w, h]), other) = (all[0], all[1].0);
            let far = |d: &mut Desk| {
                let area = d.rig.s[0].area;
                d.rig.run(100, [(area[0] + area[2]) / 2, (area[1] + area[3]) / 2]);
            };
            far(&mut d);
            assert!(d.cross().is_none(), "none while the mouse is elsewhere");
            let middle = d.middle(n);
            d.rig.run(100, middle);
            assert!(d.cross().is_none(), "none for a mouse that only passes");
            d.rig.run(100, middle);
            let (cross, [cx, cy, cw, ch]) = d.cross().expect("the cross");
            assert!(cx < x + w && cx + cw > x + w && cy < y && cy + ch > y, "over the corner at the top right");
            // Its outer part lies beside the widget, and the mouse may rest there.
            let edge = [cx + cw - 2, cy + ch / 2];
            d.rig.run(500, edge);
            assert!(edge[0] >= x + w && y + h > edge[1] && d.cross().is_some_and(|c| c.0 == cross), "the same one");
            far(&mut d);
            assert!(d.cross().is_none() && unsafe { IsWindow(cross) } == 0, "it goes with the mouse");
            // The other one gets its own, and a press that ends beside it does nothing.
            let middle = d.middle(other);
            d.rig.run(300, middle);
            let (cross, [cx, cy, cw, ch]) = d.cross().expect("the other cross");
            d.rig.late(cross, [cx - 1, cy]);
            assert_eq!(d.rests(), all);
            d.rig.run(300, middle);
            let cross = d.cross().expect("it comes again").0;
            d.rig.click(cross, [cx + cw / 2, cy + ch / 2]);
            d.rig.run(500, [cx + cw / 2, cy + ch / 2]);
            assert_eq!((d.rests(), d.cross(), d.free().panel.is_none()), (all[..1].to_vec(), None, true), "gone, and no panel opens");
            assert!(d.toast().is_some_and(|t| t.contains("Temperatures removed")), "{:?}", d.toast());
            d.click_line();
            assert!(d.rests() == all && d.file() == file, "everything as it was");
        }
    }

    #[test]
    fn the_settings_remove_one_or_all_and_undo_brings_them_back() {
        let mut d = Desk::new("settings", 1.0, false);
        d.add(&[0, 1, 2]);
        let (all, file) = (d.rests(), d.file());
        told("gone", all[1].0.into());
        d.wait(500);
        assert!(d.rests().len() == 2 && d.toast().is_some_and(|t| t.contains("Temperatures removed")), "{:?}", d.toast());
        d.click_line();
        assert!(d.file() == file);
        told("gone", 0.into());
        d.wait(500);
        assert!(d.rests().is_empty() && d.toast().is_some_and(|t| t.contains("All widgets removed")), "{:?}", d.toast());
        d.click_line();
        let mut back = d.rests();
        back.sort();
        assert!(d.file() == file && back == all, "all of them, where they were");
        // One that is gone already changes nothing.
        told("gone", 99.into());
        d.wait(100);
        assert!(d.file() == file);
        d.drop_it(all[0].0);
        d.wait(7000);
        told("gone", all[1].0.into());
        told("gone", all[2].0.into());
        d.wait(7000);
        told("gone", 0.into());
        d.wait(100);
        assert!(d.rests().is_empty());
    }

    #[test]
    fn a_dragged_or_covered_widget_has_no_cross() {
        let mut d = Desk::new("cross-none", 1.0, false);
        d.add(&[0]);
        let (n, at) = (d.rests()[0].0, d.middle(d.rests()[0].0));
        d.rig.run(300, at);
        assert!(d.cross().is_some());
        let w = d.window(n);
        d.down(w, at);
        d.rig.run(100, [at[0] + 60, at[1] + 60]);
        assert!(d.cross().is_none(), "not while it is dragged");
        d.up(w, [at[0] + 60, at[1] + 60]);
        d.wait(600);
        let [x, y, w, h] = d.rests()[0].1;
        let over = window(0, [x - 50, y - 50, w + 100, h + 100], "over");
        unsafe { ShowWindow(over, SW_SHOWNOACTIVATE) };
        // As an app's window: the marks of our own ones do not count as something that covers.
        unsafe { SetWindowLongPtrW(over, GWL_EXSTYLE, WS_EX_TOPMOST as isize) };
        d.rig.run(500, [x + w / 2, y + h / 2]);
        let covered = d.cross().is_none();
        unsafe { DestroyWindow(over) };
        assert!(covered, "no cross over a window of somebody else");
    }

    #[test]
    fn a_right_click_opens_a_short_menu() {
        let mut d = Desk::new("menu", 1.0, false);
        d.add(&[1, 1]);
        let menu = |d: &mut Desk, n: u64| {
            let (w, at) = (d.window(n), d.middle(n));
            d.rig.right_click(w, at);
            d.wait(50);
            assert_eq!([d.panel().area[0], d.panel().area[1]], at, "where the mouse is");
            d.panel().widget.as_ref().unwrap().words()
        };
        let rests = d.rests();
        assert_eq!(menu(&mut d, 1), "Edit, Move to the bar, Remove");
        let at = named(&d, "Move to the bar");
        d.click_panel(at);
        assert_eq!((d.rests(), d.toast().as_deref()), (rests[1..].to_vec(), Some("Temperatures moved to the bar")));
        assert_eq!(menu(&mut d, 2), "Edit, Remove", "a kind is in the bar only once");
        let at = named(&d, "Edit");
        d.click_panel(at);
        assert!(d.panel().widget.as_ref().unwrap().words() != "Edit, Remove" && d.free().edits == Some(2), "the editor");
        d.close();
        d.restart();
        assert_eq!((d.rests(), d.free().pins.len()), (rests[1..].to_vec(), 1), "the same after a restart");
    }

    #[test]
    fn a_menu_stays_on_its_screen() {
        let s = Screen { id: 1, area: [0, 0, 1920, 1080], scale: 1.0 };
        assert_eq!(under(&s, [100, 100], [184, 102]), [100, 100, 184, 102]);
        assert_eq!(under(&s, [1900, 1070], [184, 102]), [1716, 968, 184, 102], "to the left of the mouse, and above it");
        assert_eq!(under(&s, [2, 2], [184, 102]), [8, 8, 184, 102]);
    }

    #[test]
    fn who_never_added_one_has_nothing() {
        let mut d = Desk::new("nothing", 1.0, true);
        d.wait(3000);
        assert!(!d.free().wants_heat() && d.free().moving().is_none() && d.free().panes.is_empty());
        assert_eq!(d.file(), None, "no file");
    }

    #[test]
    fn a_click_adds_one_and_it_is_there_after_a_restart() {
        let mut d = Desk::new("add", 1.5, true);
        d.add(&[0, 1, 2]);
        let all = d.rests();
        assert!(all.len() == 3 && apart(&all), "{all:?}");
        for p in &d.rig.glass.free.panes {
            assert!(visible(p.window) && style(p.window) & WS_EX_NOACTIVATE != 0 && style(p.window) & WS_EX_TOPMOST == 0, "{}", p.n);
            assert!(title(p.window).contains("62"), "{}", title(p.window));
            assert_eq!(p.shown, Some(([p.rest[0], p.rest[1]], 255)));
        }
        let file = d.file();
        d.restart();
        assert_eq!((d.rests(), d.file()), (all, file), "the same after a restart");
    }

    /// An area of the open panel, by the begin of its name.
    fn named(d: &Desk, name: &str) -> [i32; 2] {
        let l = d.panel();
        let all = l.widget.as_ref().unwrap().areas(&l.screen);
        let id = all.iter().find(|a| a.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {:?}", all.iter().map(|a| &a.name).collect::<Vec<_>>())).id;
        d.spot(all, id)
    }

    /// The library, with the pictures of this kind, and one of these added.
    fn add_kind(d: &mut Desk, kind: &str, id: u32) {
        script(|s| s.signs = Some(Signs { news: Some(Arc::new(News::sample(true))), ..warm(false) }));
        d.library();
        let at = named(d, kind);
        d.click_panel(at);
        let at = d.spot(Library::default().areas(&d.panel().screen), id);
        d.click_panel(at);
        d.wait(2000);
        d.close();
    }

    #[test]
    fn the_buttons_of_music_and_the_timer_work_and_their_clock_goes_on() {
        let mut d = Desk::new("buttons", 1.0, false);
        let pressed = || crate::desk::live::PRESSED.take();
        add_kind(&mut d, "Music", 2);
        add_kind(&mut d, "Timer", 2);
        let at = |d: &mut Desk, n: u64, [x, y]: [i32; 2]| {
            let [left, top, ..] = d.free().pane(n).unwrap().rest;
            let w = d.window(n);
            d.rig.click(w, [left + x, top + y]);
            d.wait(50);
        };
        // The invented day is long over, and its timer too.
        let timer = Some(drift_island::Running { end: drift_common::now() + 252_000, paused: None, whole: 300_000 });
        script(|s| s.signs = Some(Signs { news: Some(Arc::new(News { timer, ..News::sample(true) })), ..warm(false) }));
        d.wait(50);
        pressed();
        at(&mut d, 1, [72, 40]);
        at(&mut d, 1, [120, 40]);
        at(&mut d, 2, [40, 124]);
        at(&mut d, 2, [116, 124]);
        assert_eq!(pressed(), [Press::Play, Press::Next, Press::Pause, Press::End]);
        assert!(d.free().panel.is_none(), "a button opens nothing");
        let drawn = DRAWN.get();
        for _ in 0..6 {
            std::thread::sleep(BEAT); // its clock is the real one
            d.wait(250);
        }
        assert!((1..=6).contains(&(DRAWN.get() - drawn)), "once in a second: {}", DRAWN.get() - drawn);
        at(&mut d, 2, [40, 60]);
        assert!(d.free().panel.is_some() && pressed().is_empty(), "beside the buttons it is a widget like all others");
        d.close();
        // Its time is over, so the left button is "Again". A double click starts it once, a later click is a click.
        script(|s| s.signs = Some(Signs { news: Some(Arc::new(News::sample(true))), ..warm(false) }));
        d.wait(1000);
        pressed();
        at(&mut d, 2, [40, 124]);
        at(&mut d, 2, [40, 124]);
        assert_eq!(pressed(), [Press::Start(300)]);
        d.wait(1000);
        at(&mut d, 2, [40, 124]);
        assert_eq!(pressed().len(), 1);
        d.close();
        // In the bar: one button for music, and never a battery.
        add_kind(&mut d, "Music", 0);
        add_kind(&mut d, "Timer", 0);
        let signs: Vec<_> = d.free().bar.iter().map(|p| (p.sign, p.value)).collect();
        assert_eq!(signs, [(Sign::Timer, 0), (Sign::Music, 1)]);
        let n = d.free().bar[1].n;
        told("play", serde_json::json!([n, [20600, 21420]]));
        d.wait(50);
        assert_eq!(pressed(), [Press::Play]);
        assert!(d.free().panel.is_none());
        script(|s| s.signs = Some(Signs { news: Some(Arc::new(News { music: None, ..News::sample(true) })), ..warm(false) }));
        d.wait(50);
        told("play", serde_json::json!([n, [20600, 21420]]));
        d.wait(50);
        assert!(pressed().is_empty() && d.free().panel.is_some(), "nothing plays, so there is its menu");
    }

    #[test]
    fn the_library_adds_to_the_bar_and_takes_away() {
        let mut d = Desk::new("library", 1.0, false);
        d.library();
        d.click_named("Add Temperatures to the bar");
        d.wait(2000);
        assert_eq!((d.free().pins.len(), d.free().panes.len()), (1, 0));
        d.click_named("Temperatures, in the bar already");
        assert_eq!(d.free().pins.len(), 1, "a kind is in the bar only once");
        d.pick(0);
        d.pick(0);
        let all = d.rests();
        assert!(all.len() == 2 && apart(&all), "{all:?}");
        d.click_named("Remove Temperatures, small");
        assert_eq!((d.rests(), d.toast().as_deref()), (all[..1].to_vec(), Some("Temperatures removed")), "the newest one");
        d.click_line();
        assert_eq!(d.rests(), all, "brought back");
        d.click_named("Remove Temperatures from the bar");
        assert!(d.free().pins.is_empty() && d.toast().is_some());
        d.click_line();
        assert_eq!(d.free().pins.len(), 1);
        d.close();
        d.restart();
        assert_eq!((d.rests(), d.free().pins.len()), (all, 1), "the same after a restart");
    }

    #[test]
    fn a_new_widget_is_pointed_out() {
        let mut d = Desk::new("point", 1.0, false);
        d.library();
        let at = d.picture(0);
        d.click_panel(at);
        let (w, rest) = (d.window(1), d.rests()[0].1);
        let slot = d.free().new.as_ref().and_then(|new| new.2.as_ref()).expect("the ring").0;
        assert!(visible(slot) && style(slot) & WS_EX_TRANSPARENT != 0 && style(w) & WS_EX_TOPMOST != 0);
        let all = crate::apps::top_windows();
        let place = |w: HWND| all.iter().position(|o| *o == w);
        assert!(place(w) < place(slot), "the widget lies on its ring");
        let l = d.panel().area;
        assert!(rest[0] + rest[2] <= l[0] || rest[0] >= l[0] + l[2] || rest[1] + rest[3] <= l[1] || rest[1] >= l[1] + l[3], "beside the library: {rest:?} {l:?}");
        d.wait(2000);
        assert!(d.free().new.is_none());
        let at = d.picture(0);
        d.click_panel(at);
        assert!(d.free().new.is_some());
        d.close();
        assert!(d.free().new.is_none(), "it goes with the library");
    }

    #[test]
    fn done_says_where_they_are_only_when_nobody_sees_them() {
        let mut d = Desk::new("done", 1.0, false);
        let all = d.rig.s[0].area;
        for covered in [false, true] {
            d.library();
            d.pick(0);
            let cover = covered.then(|| app([all[0] - 20, all[1] - 20, all[2] - all[0] + 40, all[3] - all[1] + 40], true));
            d.click_named("Done");
            d.wait(600);
            assert_eq!(d.toast().as_deref(), covered.then_some("Your widgets lie behind your windows"));
            if let Some(cover) = cover {
                d.click_line();
                assert_eq!((DESKTOPS.get(), d.toast()), (1, None));
                d.library();
                d.click_named("Done");
                d.wait(600);
                assert_eq!(d.toast(), None, "nothing was added");
                unsafe { DestroyWindow(cover) };
            }
        }
    }

    #[test]
    fn others_do_not_see_names_while_the_screen_is_shared() {
        let hidden = |w: HWND| {
            let mut how = 0;
            assert!(unsafe { GetWindowDisplayAffinity(w, &mut how) } != 0);
            how == WDA_EXCLUDEFROMCAPTURE
        };
        let mut d = Desk::new("shared", 1.0, false);
        for (n, kind) in ["Temperatures", "Your agents", "Claude limit", "Today"].into_iter().enumerate() {
            add_kind(&mut d, kind, n as u32 % 3 + 2);
        }
        let all = |d: &Desk| [1, 2, 3, 4].map(|n| hidden(d.window(n)));
        assert_eq!(all(&d), [false, true, false, true]);
        assert!(title(d.window(4)).contains("Garden meeting"), "{}", title(d.window(4)));

        // The panel lists names too.
        let open = |d: &mut Desk, n: u64| {
            let (w, at) = (d.window(n), d.middle(n));
            d.rig.click(w, at);
            d.wait(400);
            let l = &d.panel().layer;
            l.glass.iter().map(|g| g.window).chain([l.over]).map(hidden).collect::<Vec<_>>()
        };
        for (n, private) in [(1, false), (2, true), (3, false)] {
            let seen = open(&mut d, n);
            assert!(!seen.is_empty() && seen.iter().all(|h| *h == private), "{n}: {seen:?}");
            // It grows, and that takes new glass.
            let l = d.rig.glass.free.panel.as_mut().expect("a panel");
            let before = l.layer.glass.as_mut().map(|g| (g.size = [1, 1], g.window).1);
            l.frame = Picture::new(0, 0);
            assert!(l.refit(stage::now(), true));
            let now = l.layer.glass.as_ref().map(|g| g.window);
            assert!(now.is_none() || now != before, "{n}: new glass");
            assert!(now.is_none_or(|w| hidden(w) == private), "{n}: the new glass");
            d.close();
        }
        open(&mut d, 4);
        d.click_named("Shows");
        let at = named(&d, "Names of meetings");
        d.click_panel(at);
        assert_eq!(all(&d), [false, true, false, false], "without names there is nothing to hide");
        assert!(!title(d.window(4)).contains("Garden"));
        let at = named(&d, "Names of meetings");
        d.click_panel(at);
        DARK.set(Some(true));
        d.click_panel(at);
        assert!(title(d.window(4)).contains("Garden") && hidden(d.window(4)), "the names are still in the picture that nobody sees");
        DARK.set(None);
        d.wait(400);
        assert!(!title(d.window(4)).contains("Garden") && !hidden(d.window(4)));
        d.click_panel(at);
        d.close();
        d.restart();
        assert_eq!(all(&d), [false, true, false, true], "the same after a restart");

        // Windows refuses only now, for the panel.
        REFUSES.set(true);
        assert!(!open(&mut d, 2).contains(&true));
        assert!(!title(d.panel().layer.over).contains("Bakery") && title(d.window(2)).contains("Bakery"));
        REFUSES.set(false);
        d.close();

        // As if Windows had refused.
        d.free().panes.iter_mut().for_each(|p| (p.bare, p.key) = (true, None));
        d.wait(50);
        let [heat, agents, limit, today] = [1, 2, 3, 4].map(|n| title(d.window(n)));
        assert!(heat.contains("62") && limit.contains("54% left"), "{heat} {limit}");
        assert!(agents.contains("Project 1") && !agents.contains("Bakery") && today.contains("Meeting") && !today.contains("Garden"), "{agents} {today}");
        open(&mut d, 2);
        assert!(!title(d.panel().layer.over).contains("Bakery"), "{}", title(d.panel().layer.over));
    }

    /// The switch in Settings > Island. What it says counts at once, for widgets that stand there too, and nothing is drawn for it.
    #[test]
    fn with_the_switch_off_names_are_on_pictures_of_the_screen() {
        let hidden = |w: HWND| super::super::previews::hides(w as isize);
        let mut d = Desk::new("switch", 1.0, false);
        for (n, kind) in ["Your agents", "Claude limit", "Today"].into_iter().enumerate() {
            add_kind(&mut d, kind, [3, 4, 2][n]); // sizes that show names
        }
        let all = |d: &Desk| [1, 2, 3].map(|n| hidden(d.window(n)));
        let turn = |d: &mut Desk, on: bool| {
            crate::settings::save_shows(&d.dir, &drift_island::Settings { hidden: on, ..Default::default() }).unwrap();
            saved();
            let (drawn, windows) = (DRAWN.get(), [1, 2, 3].map(|n| d.window(n)));
            d.wait(50);
            assert!(windows == [1, 2, 3].map(|n| d.window(n)) && windows.iter().all(|w| unsafe { IsWindowVisible(*w) } != 0), "the same windows");
            DRAWN.get() - drawn
        };
        let panel = |d: &mut Desk| {
            let (w, at) = (d.window(1), d.middle(1));
            d.rig.click(w, at);
            d.wait(400);
            d.click_named("Shows");
            d.wait(400);
            named(d, "Bakery"); // it lists the names
            let l = &d.panel().layer;
            l.glass.iter().map(|g| g.window).chain([l.over]).map(hidden).collect::<Vec<_>>()
        };
        assert_eq!(all(&d), [true, false, true], "on at first");
        assert!(panel(&mut d).iter().all(|h| *h));
        assert_eq!(turn(&mut d, false), 0, "no flash");
        assert_eq!(all(&d), [false; 3]);
        d.wait(400);
        assert!(d.free().panel.is_none(), "the panel that was open does not stay hidden");
        assert!(panel(&mut d).iter().all(|h| !*h));
        d.close();
        d.restart();
        assert_eq!(all(&d), [false; 3], "the same after a restart");
        assert_eq!(turn(&mut d, true), 0);
        assert_eq!(all(&d), [true, false, true], "and on again");

        // Windows refuses: no names. Who switches it off sees them again.
        turn(&mut d, false);
        REFUSES.set(true);
        turn(&mut d, true);
        d.wait(50);
        assert!(!title(d.window(1)).contains("Bakery") && !title(d.window(3)).contains("Garden"));
        turn(&mut d, false);
        d.wait(50);
        REFUSES.set(false);
        assert!(title(d.window(1)).contains("Bakery") && title(d.window(3)).contains("Garden"));
    }

    #[test]
    fn nothing_is_drawn_while_no_number_changes() {
        let mut d = Desk::new("still", 1.0, true);
        d.add(&[1]);
        d.wait(1000);
        let at = d.rig.away(0);
        assert!(!d.rig.step(10, at), "at rest");
        // A mark that the next drawing would take away.
        let mark = |d: &mut Desk| d.free().panes[0].picture = None;
        mark(&mut d);
        script(|s| s.signs = Some(warm(false)));
        d.wait(50);
        assert!(d.free().panes[0].key.is_some() && d.free().panes[0].picture.is_none());
        let before = d.free().panes[0].key.clone();
        script(|s| s.signs = Some(warm(true)));
        d.wait(50);
        assert!(d.free().panes[0].key != before, "other numbers");
        assert!(!title(d.window(1)).contains("62"));
    }

    /// A window as an app has it. Without a title bar it is one in full screen.
    fn app(area: Rect, bar: bool) -> HWND {
        let w = window(0, area, "an app");
        unsafe {
            SetWindowLongPtrW(w, GWL_EXSTYLE, WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(w, GWL_STYLE, (WS_POPUP | if bar { WS_CAPTION } else { 0 }) as isize);
            SetWindowPos(w, HWND_NOTOPMOST, 0, 0, 0, 0, STILL | SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        w
    }

    #[test]
    fn nothing_is_drawn_while_nobody_sees_it() {
        let mut d = Desk::new("unseen", 1.0, false);
        d.add(&[1, 0]);
        d.wait(1000);
        let [x, y, w, h] = d.rests()[0].1;
        let more = |d: &mut Desk, hot: bool| {
            let before = DRAWN.get();
            script(|s| s.signs = Some(warm(hot)));
            d.wait(1000);
            DRAWN.get() - before
        };
        assert_eq!(more(&mut d, true), 2, "both are seen");
        // Two windows that cover the first one only together. Windows with a title bar look smaller than they are.
        let halves = [app([x - 20, y - 20, w / 2 + 40, h + 40], true), app([x + w / 2 - 20, y - 20, w / 2 + 40, h + 40], true)];
        assert_eq!(more(&mut d, false), 1, "only the one that is seen");
        assert!(!title(d.window(1)).contains("62"));
        unsafe { DestroyWindow(halves[1]) };
        d.wait(400);
        assert!(title(d.window(1)).contains("62"), "drawn as soon as a part of it is seen");
        assert_eq!(more(&mut d, true), 2);
        unsafe { DestroyWindow(halves[0]) };
        DARK.set(Some(true));
        assert_eq!(more(&mut d, false), 0, "the screens are off");
        DARK.set(Some(false));
        d.wait(400);
        assert!(title(d.window(1)).contains("62") && title(d.window(2)).contains("62"), "and on again");
    }

    #[test]
    fn nobody_is_asked_for_a_number_in_the_bar_that_nobody_sees() {
        let mut d = Desk::new("unseen-bar", 1.0, false);
        d.library();
        d.click_named("Your agents");
        d.click_named("Add Your agents to the bar");
        d.close();
        assert!(d.free().reads());
        DARK.set(Some(true));
        assert!(!d.free().reads(), "the screens are off");
        DARK.set(Some(false));
        let all: Vec<_> = d.rig.s.iter().map(|s| s.area).collect();
        script(|s| s.full = Some(all[..1].to_vec()));
        assert!(d.free().reads(), "the other screen still has its bar");
        script(|s| s.full = Some(all));
        assert!(!d.free().reads(), "a program in full screen on every screen");
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateDesktopW(name: *const u16, device: *const u16, mode: *const c_void, flags: u32, access: u32, security: *const c_void) -> HWND;
        fn SetThreadDesktop(desktop: HWND) -> i32;
        fn CloseDesktop(desktop: HWND) -> i32;
        fn SetShellWindow(w: HWND) -> i32;
    }

    /// On a desktop that nobody sees, with a shell of its own: that of Windows is not touched.
    #[test]
    fn a_new_shell_and_a_full_screen_program() {
        let run = || {
            let name = wide(&format!("drift-test-{}", std::process::id()));
            let desktop = unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, 0x1000_0000, null()) };
            assert!(!desktop.is_null() && unsafe { SetThreadDesktop(desktop) } != 0, "a desktop for the test");
            {
                let mut d = Desk::new("shell", 1.0, false);
                script(|s| (s.full, s.cover) = (None, None));
                d.add(&[1, 0]);
                let (at, all) = (d.rests(), [d.window(1), d.window(2)]);
                d.free().panes[1].top = true;
                SHOWS.set(None);
                let [l, t, r, b] = d.rig.s[0].area;
                let whole = [l, t, r - l, b - t];
                let shell = || unsafe {
                    let class = wide("Progman");
                    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), lpszClassName: class.as_ptr(), ..zeroed() });
                    let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP | WS_VISIBLE, l, t, r - l, b - t, null_mut(), null_mut(), null_mut(), null());
                    assert!(SetShellWindow(w) != 0, "it is the shell");
                    w
                };
                let front = |d: &mut Desk, w: HWND| {
                    script(|s| s.front = Some(w as isize));
                    d.wait(1000);
                };
                let place = |w: HWND| crate::apps::top_windows().iter().position(|o| *o == w).expect("in the order");
                let mut old = shell();
                for round in 0..2 {
                    front(&mut d, old);
                    assert!(all.iter().all(|w| style(*w) & WS_EX_TOPMOST != 0 && visible(*w) && place(*w) < place(old)), "{round}: above the desktop");
                    let program = app(whole, false);
                    front(&mut d, program);
                    assert!(style(all[0]) & WS_EX_TOPMOST == 0 && place(all[0]) > place(program) && place(all[0]) < place(old), "{round}: behind the program, before the wallpaper");
                    assert!(!visible(all[1]), "{round}: one that is always on top goes away");
                    unsafe { DestroyWindow(program) };
                    // The shell ends, and a new one comes.
                    unsafe { DestroyWindow(old) };
                    front(&mut d, null_mut());
                    assert!(visible(all[0]) && visible(all[1]), "{round}: they live without a shell");
                    old = shell();
                    let other = app([l + 900, t + 900, 200, 200], true);
                    front(&mut d, other);
                    assert!(place(all[0]) < place(old), "{round}: not below the new wallpaper");
                    unsafe { DestroyWindow(other) };
                }
                assert_eq!(d.rests(), at);
                unsafe { DestroyWindow(old) };
            }
            unsafe { CloseDesktop(desktop) };
        };
        std::thread::spawn(run).join().unwrap();
    }

    /// COST=folder, HOW=none, seen, covered or off, SECONDS. Eight widgets far outside the screens with the real temperatures, in steps as the dock
    /// takes them. cost.ps1 reads from outside what it uses.
    #[test]
    #[ignore]
    fn what_eight_cost() {
        let (dir, how) = (PathBuf::from(std::env::var("COST").unwrap()), std::env::var("HOW").unwrap());
        let seconds = std::env::var("SECONDS").unwrap().parse().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        // Each way has its own place: they run side by side, and the cover of one must not hide the others.
        let y = 20000 + 2000 * ["none", "seen", "covered", "off"].iter().position(|h| *h == how).unwrap() as i32;
        let s = Screen { id: 1, area: [20000, y, 22560, y + 1440], scale: 1.0 };
        (SHOWS.set(None), DARK.set((how == "off").then_some(true)));
        script(|script| script.screens = Some(vec![s]));
        let (_reader, mut store) = (heat::Reader::new(), Store::new(&dir));
        std::thread::sleep(Duration::from_secs(2));
        for n in 0..if how == "none" { 0 } else { 8 } {
            let card = Card::Heat(Tile::fresh([Size::LARGE, Size::MEDIUM, Size::SMALL, Size::MEDIUM][n % 4], &heat::last().unwrap()));
            let [w, h] = card.size().points().map(|v| v as i32);
            let at = [20020 + n as i32 % 4 * 380, y + 20 + n as i32 / 4 * 380, w, h];
            store.add(&card, &Home::of("screen 1", "", &s, at), &[]).unwrap();
        }
        let (mut free, cover) = (Free::new(Some(dir.clone())), (how == "covered").then(|| app([20000, y, 2560, 1440], true)));
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(seconds) {
            hear();
            free.step(Some([20000, y]), &[], true, &mut false);
            unsafe { MsgWaitForMultipleObjects(0, null(), 0, 40, QS_ALLINPUT) };
        }
        std::fs::write(dir.join("drawn.txt"), format!("{} widgets, drawn {} times", free.panes.len(), DRAWN.get())).unwrap();
        cover.map(|w| unsafe { DestroyWindow(w) });
    }

    #[test]
    fn dragged_onto_another_one_that_one_makes_room() {
        let mut d = Desk::new("drag", 1.0, true);
        d.add(&[1, 1]);
        let (before, w, from, to) = (d.rests(), d.window(2), d.middle(2), d.middle(1));
        d.down(w, from);
        d.rig.run(200, [from[0] + 2, from[1]]);
        assert!(!d.free().grab.as_ref().unwrap().drags, "a hand that trembles");
        d.rig.run(600, to);
        assert!(d.free().grab.as_ref().unwrap().slot.is_some(), "the outline");
        assert!(style(w) & WS_EX_TOPMOST != 0);
        let other = d.free().pane(1).unwrap().shown.unwrap().0;
        assert_ne!(other, [before[0].1[0], before[0].1[1]], "it stepped aside");
        d.up(w, to);
        d.wait(500);
        let after = d.rests();
        assert!(after != before && apart(&after) && after[1].1[..2] == before[0].1[..2], "{before:?} {after:?}");
        assert!(d.free().grab.is_none() && d.free().panel.is_none(), "a drag opens no editor");
        assert_eq!(style(w) & WS_EX_TOPMOST, 0, "behind the windows again");
        d.restart();
        assert_eq!(d.rests(), after);
    }

    #[test]
    fn a_drag_that_ends_otherwise_changes_nothing() {
        let mut d = Desk::new("escape", 1.0, false);
        d.add(&[1, 1]);
        let (before, file, w, from, to) = (d.rests(), d.file(), d.window(2), d.middle(2), d.middle(1));
        for lost in [false, true] {
            d.down(w, from);
            d.rig.run(300, to);
            script(|s| if lost { s.captured = Some(0) } else { s.keys = Some(vec![VK_ESCAPE]) });
            d.rig.step(10, to);
            script(|s| (s.keys, s.captured) = (Some(vec![]), Some(0)));
            d.wait(300);
            assert!(d.free().grab.is_none());
            assert_eq!((d.rests(), d.file()), (before.clone(), file.clone()), "lost: {lost}");
            d.up(w, to);
            assert!(d.free().panel.is_none(), "the button that comes up later opens nothing");
            assert!(d.free().panes.iter().all(|p| p.shown.unwrap().0 == [p.rest[0], p.rest[1]]));
        }
    }

    #[test]
    fn an_edge_pulls_it_larger_and_escape_gives_the_old_size_back() {
        let mut d = Desk::new("stretch", 1.0, false);
        d.add(&[0]);
        let (before, file, w) = (d.rests(), d.file(), d.window(1));
        let [x, y, wide, high] = before[0].1;
        let (from, to) = ([x + wide - 3, y + high / 2], [x + wide + 97, y + high / 2 + 30]);
        d.down(w, from);
        d.rig.run(100, to);
        assert_eq!(d.free().pane(1).unwrap().card.size(), Size(256, 156), "it follows at once");
        script(|s| s.keys = Some(vec![VK_ESCAPE]));
        d.rig.step(10, to);
        script(|s| (s.keys, s.captured) = (Some(vec![]), Some(0)));
        d.wait(300);
        assert_eq!((d.free().pane(1).unwrap().card.size(), d.rests(), d.file()), (Size::SMALL, before.clone(), file));
        d.up(w, to);
        d.down(w, from);
        d.rig.run(100, to);
        d.up(w, to);
        d.wait(300);
        assert!(d.free().panel.is_none() && d.free().grab.is_none());
        assert_eq!(d.rests(), [(1, [x, y, 256, 156])]);
        d.restart();
        assert_eq!(d.rests(), [(1, [x, y, 256, 156])], "the same after a restart");
    }

    #[test]
    fn the_rim_pulls_and_the_corner_of_the_cross_does_not() {
        let at = |x, y| rim([x, y], [168.0, 72.0]);
        assert_eq!([at(80.0, 36.0), at(2.0, 36.0), at(166.0, 36.0), at(80.0, 1.0), at(80.0, 70.0)], [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]]);
        assert_eq!([at(3.0, 15.0), at(155.0, 70.0), at(4.0, 69.0), at(154.0, 58.0)], [[-1, -1], [1, 1], [-1, 1], [1, 1]], "near a corner both go");
        assert_eq!(at(150.0, 54.0), [0, 0], "further inside it is dragged");
        assert_eq!([at(166.0, 10.0), at(155.0, 2.0)], [[0, 0]; 2]);
    }

    #[test]
    fn dragged_to_the_other_screen_it_stays_there() {
        let mut d = Desk::new("across", 1.0, true);
        d.add(&[2]);
        let (w, from, s) = (d.window(1), d.middle(1), d.rig.s[1]);
        let to = [s.area[0] + 400, s.area[1] + 900];
        d.down(w, from);
        d.rig.run(300, to);
        d.up(w, to);
        d.wait(500);
        let p = &d.free().panes[0];
        assert!(p.screen.id == s.id && p.rest[0] >= s.area[0], "{:?}", p.rest);
        d.restart();
        assert_eq!(d.free().panes[0].screen.id, s.id);
    }

    #[test]
    fn out_of_the_library_it_is_added_where_it_is_let_go() {
        let mut d = Desk::new("pull", 1.0, true);
        d.library();
        let (w, from) = (d.panel().layer.over, d.picture(1));
        let to = [d.rig.s[0].area[0] + 300, d.rig.s[0].area[1] + 300];
        // Out and back onto the library: nothing.
        d.down(w, from);
        d.rig.run(200, to);
        assert!(d.free().grab.is_some() && d.free().panes.len() == 1, "it follows the mouse");
        d.rig.run(200, from);
        d.up(w, from);
        d.wait(300);
        assert!(d.free().panes.is_empty() && d.toast().is_none() && d.file().is_none());
        d.panel();
        d.down(w, from);
        d.rig.run(300, to);
        d.up(w, to);
        d.wait(500);
        let all = d.rests();
        assert!(all.len() == 1 && all[0].0 != 0 && d.free().panel.is_none(), "{all:?}");
        let [x, y, wide, high] = all[0].1;
        assert!((x + wide / 2 - to[0]).abs() < 40 && (y + high / 2 - to[1]).abs() < 40, "{all:?}");
        d.restart();
        assert_eq!(d.rests(), all);
    }

    #[test]
    fn a_full_screen_says_so() {
        let mut d = Desk::new("full", 1.0, false);
        // A small screen, so that it is full soon.
        let s = Screen { id: 1, area: [20000, 20000, 21280, 20720], scale: 1.0 };
        script(|script| script.screens = Some(vec![s]));
        d.library();
        for _ in 0..8 {
            d.pick(2);
        }
        let all = d.rests();
        assert!((1..8).contains(&all.len()) && apart(&all), "{all:?}");
        assert_eq!(d.toast().as_deref(), Some("No room on this screen. Remove a widget first"));
        let (library, line) = (d.panel().area, d.free().toast.as_ref().unwrap().area);
        assert!(line[1] >= s.area[1] && line[1] + line[3] <= library[1], "the line covers no button: {line:?} {library:?}");
        d.wait(7000);
        assert_eq!(d.toast(), None, "the line goes by itself");
        // Dragged out onto the full screen, and back onto the library.
        let (w, from) = (d.panel().layer.over, d.picture(2));
        let (beside, back) = ([s.area[0] + 20, s.area[1] + 300], [from[0] + 30, from[1]]);
        for (to, says) in [(back, None), (beside, Some("No room here"))] {
            d.down(w, from);
            d.rig.run(300, beside);
            d.rig.run(300, to);
            d.up(w, to);
            d.rig.run(100, to);
            assert_eq!((d.toast().as_deref(), d.rests().len()), (says, all.len()));
        }
        // Removed, its place taken by another one, and brought back: nothing disappears without a word.
        if d.free().panel.is_some() {
            d.close();
        }
        d.drop_it(1);
        d.library();
        d.pick(2);
        d.pick(2);
        assert_eq!(d.toast().as_deref(), Some("No room on this screen. Remove a widget first"));
        let l = d.free().toast.as_ref().unwrap();
        let (w, at) = (l.layer.over, [l.area[0] + l.area[2] - 40, l.area[1] + l.area[3] / 2]);
        d.rig.click(w, at);
        d.wait(300);
        assert_eq!(d.toast().as_deref(), Some("No room for every widget. Remove one to see the rest"));
        assert_eq!((d.rests().len(), d.free().all.len()), (all.len(), all.len() + 1), "it is kept");
    }

    #[test]
    fn without_its_screen_it_waits_and_comes_back() {
        let mut d = Desk::new("screens", 1.0, true);
        d.add(&[1]);
        let (w, from, s) = (d.window(1), d.middle(1), d.rig.s);
        let to = [s[1].area[0] + 400, s[1].area[1] + 900];
        d.down(w, from);
        d.rig.run(300, to);
        d.up(w, to);
        d.wait(1000);
        let (there, file) = (d.rests(), d.file());
        script(|script| script.screens = Some(vec![s[0]]));
        d.wait(1500);
        assert!(d.free().panes.iter().all(|p| p.screen.id == 1), "never on a screen that is gone");
        assert_eq!(d.file(), file, "its home stays");
        script(|script| script.screens = Some(s.to_vec()));
        d.wait(1500);
        assert_eq!(d.rests(), there);
        // The same screen at 150 %: bigger, and drawn again.
        let bigger = Screen { scale: 1.5, ..s[1] };
        script(|script| script.screens = Some(vec![s[0], bigger]));
        d.wait(1500);
        let r = d.rests()[0].1;
        assert_eq!([r[2], r[3]], [there[0].1[2], there[0].1[3]].map(|v| v * 3 / 2));
        assert_eq!(d.file(), file);
    }

    #[test]
    fn it_lies_behind_the_windows_and_above_the_desktop() {
        let mut d = Desk::new("lift", 1.0, true);
        d.add(&[0]);
        let w = d.window(1);
        let top = |w| style(w) & WS_EX_TOPMOST != 0;
        let other = window(0, [20100, 20100, 50, 50], "another app");
        unsafe { (ShowWindow(other, SW_SHOWNOACTIVATE), SetWindowPos(w, HWND_TOP, 0, 0, 0, 0, STILL)) };
        let order = crate::apps::top_windows();
        let place = |w: HWND| order.iter().position(|o| *o == w).expect("in the order");
        assert!(place(w) > place(other), "whoever lifts it, it stays behind");
        unsafe { DestroyWindow(other) };
        for (says, high) in [(Some(true), true), (None, true), (Some(false), false), (None, false)] {
            SHOWS.set(Some(says));
            d.wait(1500);
            assert_eq!(top(w), high, "{says:?}");
        }
    }

    #[test]
    fn the_editor_changes_it_removes_it_and_brings_it_back() {
        let mut d = Desk::new("edit", 1.0, true);
        d.add(&[0, 0]);
        d.editor(1);
        let (l, rest) = (d.panel().area, d.rests()[0].1);
        assert!(l[0] >= rest[0] + rest[2] || l[1] >= rest[1] + rest[3] || l[0] + l[2] <= rest[0], "beside it: {l:?} {rest:?}");
        d.click_named("Size");
        let (long, now) = (d.panel().area, d.panel().area[1]);
        assert!(long[3] > l[3] && now <= l[1], "the list opens downwards: {l:?} {long:?}");
        d.click_named("Large");
        let big = d.rests();
        assert!(big[0].1[2] > rest[2] && apart(&big), "large: {big:?}");
        // In front of windows, but not over a full-screen app.
        d.click_named("Always on top");
        let w = d.window(1);
        assert!(style(w) & WS_EX_TOPMOST != 0);
        script(|s| s.full = Some(vec![s.screens.as_ref().unwrap()[0].area]));
        d.wait(1500);
        assert!(!visible(w) && visible(d.window(2)));
        script(|s| s.full = Some(vec![]));
        d.wait(1500);
        assert!(visible(w));
        if d.free().panel.is_some() {
            d.close();
        }
        let (before, file) = (d.rests(), d.file());
        d.drop_it(1);
        assert_eq!(d.rests().iter().map(|r| r.0).collect::<Vec<_>>(), [2]);
        assert_eq!(d.toast().as_deref(), Some("Temperatures removed"));
        let (w, at) = {
            let l = d.free().toast.as_ref().unwrap();
            (l.layer.over, [l.area[0] + l.area[2] - 40, l.area[1] + l.area[3] / 2])
        };
        d.rig.click(w, at);
        d.wait(500);
        assert_eq!((d.rests(), d.file()), (before, file), "as it was");
        assert_eq!(d.toast(), None);
    }

    #[test]
    fn a_second_click_closes_the_editor() {
        let mut d = Desk::new("twice", 1.0, true);
        d.add(&[0]);
        d.editor(1);
        d.panel();
        let (w, at) = (d.window(1), d.middle(1));
        d.rig.click(w, at);
        d.wait(400);
        assert!(d.free().panel.is_none());
    }

    #[test]
    fn a_held_file_is_read_later_and_numbers_that_stop_are_not_shown_on() {
        let mut d = Desk::new("held", 1.0, true);
        d.add(&[1]);
        let all = d.rests();
        let file = std::fs::read_dir(&d.dir).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|e| e == "json")).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        d.restart();
        assert!(d.free().panes.is_empty());
        drop(held);
        d.wait(6000);
        assert_eq!(d.rests(), all);
        script(|s| s.signs = Some(Signs::default()));
        d.wait(5000);
        assert!(!title(d.window(1)).contains("62"), "{}", title(d.window(1)));
    }

    #[test]
    fn without_the_chip_the_dock_stays_without_it() {
        let mut d = Desk::new("chip", 1.0, true);
        d.add(&[0]);
        let edge = [d.rig.s[0].area[0] + 500, d.rig.s[0].area[3] - 1];
        d.rig.run(1000, edge);
        let dock = &d.rig.glass.docks[0];
        assert!(dock.status.as_ref().is_none_or(|s| s.spot(Part::Heat).is_none()));
    }

    /// The window of the status piece of the first screen and the middle of this number, when it is there.
    fn number(d: &mut Desk, part: Part) -> Option<(HWND, [i32; 2])> {
        let edge = [d.rig.s[0].area[0] + 500, d.rig.s[0].area[3] - 1];
        d.rig.run(1000, edge);
        let status = d.rig.glass.docks[0].status.as_ref()?;
        let ([x, w], top) = status.spot(part)?;
        Some((status.window() as HWND, [x + w / 2, top + 20]))
    }

    #[test]
    fn a_number_in_the_bar_has_a_menu_and_goes_to_the_desktop_and_back() {
        let mut d = Desk::new("number", 1.0, true);
        add_kind(&mut d, "Claude limit", 3);
        let was = d.rests();
        let limit = Part::Pin(Sign::Limit);
        assert!(number(&mut d, limit).is_none());
        let to_bar = |d: &mut Desk| {
            d.rig.right_click(d.window(1), d.middle(1));
            d.wait(50);
            d.click_named("Move to the bar");
            d.wait(500);
        };
        to_bar(&mut d);
        let words = |d: &Desk| d.panel().widget.as_ref().unwrap().words();
        for right in [true, false] {
            let (w, at) = number(&mut d, limit).expect("the number");
            if right { d.rig.right_click(w, at) } else { d.rig.click(w, at) }
            d.wait(50);
            assert_eq!(words(&d), "Move to the desktop, Remove");
            assert!(!d.panel().contains(at) && d.panel().area[1] + d.panel().area[3] < at[1], "a second click meets none of its rows");
            d.rig.run(3000, at);
            assert!(d.rig.glass.docks[0].status.is_some(), "the bar stays while the menu is open");
            // The second click: its button goes down, which closes the menu, and then up.
            script(|s| s.keys = Some(vec![VK_LBUTTON]));
            d.rig.run(20, at);
            script(|s| s.keys = Some(vec![]));
            d.rig.click(w, at);
            d.rig.run(300, at);
            assert!(d.free().panel.is_none(), "the second click only closes it");
        }
        let open = |d: &mut Desk| {
            d.wait(1000);
            let (w, at) = number(d, limit).expect("the number");
            d.rig.right_click(w, at);
            d.wait(50);
        };
        open(&mut d);
        d.click_named("Move to the desktop");
        d.wait(500);
        assert_eq!((d.rests(), d.toast().as_deref()), (was.clone(), Some("Claude limit moved to the desktop")), "its old place and size");
        d.click_line();
        assert!(d.rests().is_empty() && number(&mut d, limit).is_some(), "undone");
        open(&mut d);
        d.click_named("Remove");
        assert!(d.free().pins.is_empty() && d.toast().as_deref() == Some("Claude limit removed"));
        d.click_line();
        assert!(number(&mut d, limit).is_some(), "brought back");
        // One that was never on the desktop is small there.
        d.library();
        d.click_named("Temperatures");
        d.click_named("Add Temperatures to the bar");
        d.close();
        let (w, at) = number(&mut d, Part::Heat).expect("the temperatures are in the bar");
        assert!(number(&mut d, limit).unwrap().1[0] > at[0], "always in the same order");
        d.rig.right_click(w, at);
        d.wait(50);
        d.click_named("Move to the desktop");
        d.wait(500);
        let pane = &d.free().panes[0];
        assert_eq!((pane.card.kind()[1], pane.card.size()), ("Temperatures", Size::SMALL));
        assert!(number(&mut d, Part::Heat).is_none() && number(&mut d, limit).is_some());
    }

    #[test]
    fn who_had_the_temperatures_in_the_bar_is_told_once() {
        let mut d = Desk::new("told", 1.0, true);
        let says = |d: &mut Desk| {
            d.library();
            let l = d.panel();
            l.widget.as_ref().unwrap().areas(&l.screen).iter().any(|a| a.name == "Close this line")
        };
        assert!(!says(&mut d), "a new computer");
        d.close();
        d.rig.glass.wish(true, Parts::default());
        assert!(number(&mut d, Part::Heat).is_none(), "they left the bar");
        assert!(says(&mut d));
        d.close();
        assert!(says(&mut d), "until it is closed");
        d.click_named("Close this line");
        d.close();
        assert!(!says(&mut d));
        d.close();
        d.restart();
        d.rig.glass.wish(true, Parts::default());
        assert!(!says(&mut d), "and never again");
    }

    #[test]
    fn an_empty_place_of_the_dock_opens_the_library_without_any_number() {
        let mut d = Desk::new("empty", 1.0, true);
        script(|s| s.signs = Some(Signs::default()));
        let edge = [d.rig.s[0].area[0] + 500, d.rig.s[0].area[3] - 1];
        d.rig.run(1000, edge);
        let dock = &d.rig.glass.docks[0];
        let (w, at) = (dock.base.layer.over, [dock.seen.spots.left as i32 + 3, dock.top() + 6]);
        d.rig.right_click(w, at);
        d.rig.run(300, at);
        let (w, at) = {
            let l = d.rig.glass.docks[0].list.as_ref().expect("the menu");
            (l.layer.over, [l.area[0] + 20, l.area[1] + l.low() + 24])
        };
        d.rig.click(w, at);
        d.rig.run(600, at);
        assert!(d.panel().widget.as_ref().unwrap().words().starts_with("Add widgets"));
    }

    #[test]
    fn a_dialog_in_front_hides_the_desktop_and_the_start_menu_says_nothing() {
        let w = window(0, [20100, 20100, 50, 50], "a dialog");
        unsafe { ShowWindow(w, SW_SHOWNOACTIVATE) };
        assert_eq!(crate::apps::desktop_shows(w), None, "on top of everything, like the Start menu");
        unsafe { SetWindowPos(w, HWND_NOTOPMOST, 0, 0, 0, 0, STILL) };
        assert_eq!(crate::apps::desktop_shows(w), Some(false));
        unsafe { ShowWindow(w, SW_HIDE) };
        assert_eq!(crate::apps::desktop_shows(w), None);
        unsafe { DestroyWindow(w) };
    }

    /// REAL=folder. Real windows with invented numbers on the real screens, until stop.txt is there or 60 s are over. Each change is a line in log.txt.
    #[test]
    #[ignore]
    fn real_screen() {
        use std::io::Write;
        let dir = PathBuf::from(std::env::var("REAL").expect("REAL is the folder"));
        unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        (SHOWS.set(None), script(|s| s.signs = Some(warm(false))));
        let (mut store, heat) = (Store::new(&dir), warm(false).heat.unwrap());
        for (key, s) in desk::keyed(&screens(), &drift_engine::screens()) {
            let at = [s.area[0] + s.px(60.0), s.area[1] + (s.area[3] - s.area[1]) / 3];
            let card = Card::Heat(Tile::fresh(Size::MEDIUM, &heat));
            let [w, h] = card.size().points().map(|v| s.px(v));
            store.add(&card, &Home::of(&key, "", &s, [at[0], at[1], w, h]), &[]).unwrap();
            // Where the Run dialog opens.
            store.add(&card, &Home::of(&key, "", &s, [s.area[0] + s.px(20.0), s.area[3] - s.px(100.0) - h, w, h]), &[]).unwrap();
        }
        let (mut free, mut log, mut last) = (Free::new(Some(dir.clone())), std::fs::File::create(dir.join("log.txt")).unwrap(), String::new());
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(110) && !dir.join("stop.txt").exists() {
            unsafe {
                let mut m = std::mem::zeroed();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
            if std::fs::remove_file(dir.join("library.txt")).is_ok() {
                free.open_library(stage::mouse());
            }
            free.step(stage::mouse(), &super::super::CLICKS.take(), true, &mut false);
            let panes: String = free.panes.iter().map(|p| format!("w {} {} {} {} {} | ", p.window as isize, p.rest[0], p.rest[1], p.rest[2], p.rest[3])).collect();
            // The middle of the smallest picture in the library.
            let small = free.panel.as_ref().filter(|l| !l.leaving() && free.edits.is_none()).and_then(|l| {
                let [x, y, w, h] = Library::default().areas(&l.screen).iter().find(|a| a.id == 2)?.rect;
                Some([l.area[0] + x + w / 2, l.area[1] + y + h / 2 + l.low()])
            });
            let mut more = String::new();
            for l in [&free.panel, &free.toast].into_iter().flatten().filter(|l| !l.leaving()) {
                for a in l.widget.as_ref().unwrap().areas(&l.screen) {
                    more += &format!("a {} {} {} | ", l.area[0] + a.rect[0] + a.rect[2] / 2, l.area[1] + a.rect[1] + a.rect[3] / 2 + l.low(), a.name);
                }
            }
            if let Some((_, [x, y, w, h])) = free.cross.as_ref().and_then(|c| c.window()) {
                more += &format!("a {} {} cross | ", x + w / 2, y + h / 2);
            }
            let line = format!("{panes}{more}bar {} | lifted {} editor {} | library {}", free.pins.len(), free.lifted, free.panel.as_ref().is_some_and(|l| !l.leaving()), small.map_or("none".into(), |[x, y]| format!("{x} {y}")));
            if line != last {
                writeln!(log, "{line}").unwrap();
                last = line;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// PICS=folder. A screen with widgets: one is dragged, one is being changed, the library, and the line after removing.
    #[test]
    #[ignore]
    fn pictures_of_a_screen() {
        let out = PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        for scale in [1.0, 1.5] {
            let mut d = Desk::new("pictures", scale, false);
            d.add(&[2, 1, 0]);
            let s = d.rig.s[0];
            let shoot = |d: &mut Desk, name: &str| {
                let (w, h) = (s.area[2] - s.area[0], s.area[3] - s.area[1]);
                let mut sheet = Picture::new(w, h);
                sheet.px.iter_mut().enumerate().for_each(|(n, c)| *c = 0xff00_0000 | (40 + n as i32 % w * 120 / w) as u32 * 0x1_0000 | (130 - n as i32 / w * 70 / h) as u32 * 0x101);
                let f = &d.rig.glass.free;
                if let Some(goal) = f.grab.as_ref().and_then(|g| g.goal.as_ref()) {
                    sheet.put(&Slot::picture(&s, [goal.rect[2], goal.rect[3]]), goal.rect[0] - s.area[0], goal.rect[1] - s.area[1]);
                }
                for p in &f.panes {
                    let ([x, y], _) = p.shown.unwrap();
                    sheet.put(&p.card.draw(f.heat.as_ref().unwrap(), f.news.as_ref().unwrap_or(&Arc::default()), f.light, scale, false), x - s.area[0], y - s.area[1]);
                }
                for l in [&f.panel, &f.toast].into_iter().flatten() {
                    let p = l.panel.as_ref().unwrap();
                    let (round, [x, y, w, h]) = (l.widget.as_ref().unwrap().round() * scale, l.area);
                    sheet.round_box([x - s.area[0], y - s.area[1], w, h], round, |_| super::super::colours().plain);
                    let edge = [(p.picture.w - w) / 2, (p.picture.h - h) / 2];
                    sheet.put(&p.picture, x - s.area[0] - edge[0], y - s.area[1] - edge[1]);
                }
                super::super::tests::save(&out.join(format!("screen-{name}-{}-{}.bmp", if f.light { "light" } else { "dark" }, (scale * 100.0) as i32)), &sheet);
            };
            shoot(&mut d, "widgets");
            d.library();
            shoot(&mut d, "library");
            d.close();
            let (w, from, to) = (d.window(3), d.middle(3), d.middle(1));
            d.down(w, from);
            d.rig.run(600, [to[0] - 30, to[1] - 60]);
            shoot(&mut d, "drag");
            d.up(w, to);
            d.wait(300);
            d.rig.right_click(d.window(2), d.middle(2));
            d.wait(400);
            shoot(&mut d, "menu");
            d.close();
            d.editor(2);
            d.click_named("Shows");
            shoot(&mut d, "editor");
            d.close();
            d.drop_it(2);
            shoot(&mut d, "removed");
            d.library();
            shoot(&mut d, "line");
            d.close();
            for (n, kind) in ["Your agents", "Claude limit", "Today"].into_iter().enumerate() {
                script(|s| s.signs = Some(Signs { news: Some(Arc::new(News::sample(true))), ..warm(false) }));
                d.library();
                let at = named(&d, kind);
                d.click_panel(at);
                shoot(&mut d, &format!("library-{kind}"));
                let at = d.picture([2, 0, 1][n]);
                d.click_panel(at);
                d.close();
                let new = d.rests().last().unwrap().0;
                let (w, at) = (d.window(new), d.middle(new));
                d.rig.click(w, at);
                d.wait(400);
                shoot(&mut d, &format!("choices-{kind}"));
                d.close();
            }
        }
    }
}
