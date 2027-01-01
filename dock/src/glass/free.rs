//! The free widgets on the screen: a small window for each one, and what the mouse does with them. They lie behind all windows, and above
//! the desktop while that is what one sees: after Win+D Windows would hide them otherwise.
use super::{
    pinned::{aim, press, turn, Near, Stand},
    *,
};
use crate::desk::{
    self,
    editor::Editor,
    gallery::Gallery,
    place::{layout, At, Ground, Rect},
    teller,
    tile::{Size, Tile},
    toast::Toast,
    Home, Shown, Store,
};
use serde_json::Value;
use std::{cell::Cell, ffi::c_void, path::PathBuf};
use windows_sys::{
    core::GUID,
    Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgn, SetRectRgn, NULLREGION, RGN_DIFF, RGN_ERROR},
    Win32::System::Power::{PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING},
};

const GLIDES: Duration = Duration::from_millis(250);
/// So long a new place under the mouse has to hold before the others make room for it.
const AGREES: Duration = Duration::from_millis(120);
/// So long the first numbers may take, and so long it waits after a file that could not be read.
const WARMS: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_secs(5);
/// A press becomes a drag after so many points.
const PULLS: f32 = 4.0;
const STILL: u32 = SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE;
const NOT_SAVED: &str = "Couldn't save this. Try again";
const NOT_READY: &str = "This screen isn't ready yet. Try again in a moment";

thread_local! {
    /// The windows that stay behind all others, whoever lifts them.
    static LOW: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
    /// What the panels said in this step.
    static SAID: RefCell<Vec<(&'static str, Value)>> = const { RefCell::new(vec![]) };
    static ASKS: Cell<bool> = const { Cell::new(false) };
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

fn heat() -> Option<Arc<Heat>> {
    #[cfg(test)]
    if let Some(signs) = stage::SCRIPT.with_borrow(|s| s.signs.clone()) {
        return signs.heat;
    }
    heat::last()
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
fn buried(window: HWND, [x, y, w, h]: Rect) -> bool {
    const THROUGH: u32 = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW;
    unsafe {
        let (left, over) = (CreateRectRgn(x, y, x + w, y + h), CreateRectRgn(0, 0, 0, 0));
        let gone = crate::apps::top_windows().into_iter().take_while(|o| *o != window).any(|o| {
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

type Key = (String, Option<Vec<Option<i32>>>, bool);

/// The window of one widget.
struct Pane {
    n: u64,
    card: Tile,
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
}

impl Drop for Pane {
    fn drop(&mut self) {
        mark(self.window, false);
        unsafe { DestroyWindow(self.window) };
    }
}

impl Pane {
    fn new(n: u64, card: Tile, top: bool, screen: Screen, rest: Rect, moves: bool, now: Instant) -> Option<Pane> {
        let window = window(WS_EX_LAYERED, rest, "Drift widget");
        let mut fade = Move::new_at(0.0, now);
        aim(&mut fade, 1.0, SLIDE, moves, now);
        let at = [rest[0], rest[1]].map(|v| Move::new_at(v as f32, now));
        (!window.is_null()).then(|| Pane { n, card, top, window, screen, rest, at, fade, key: None, picture: None, shown: None, high: None, hidden: false, late: false })
    }

    fn size(&self) -> [i32; 2] {
        self.card.size.points().map(|v| self.screen.px(v))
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

    /// Draws it when its numbers changed, and puts it where it belongs. False when Windows does not take it.
    fn show(&mut self, heat: &Heat, fresh: bool, light: bool, quiet: bool, now: Instant) -> bool {
        if self.hidden {
            self.key = None;
            return true;
        }
        let mut draw = false;
        if fresh || self.key.is_none() && !self.late {
            let (words, chart) = self.card.key(heat, quiet);
            let key = (words, chart, quiet);
            let other = self.key.as_ref() != Some(&key);
            self.late = other && self.shown.is_some_and(|([x, y], _)| screens_off() || buried(self.window, [x, y, self.size()[0], self.size()[1]]));
            if other && !self.late {
                // It is only a picture, so the window has its words as its name.
                unsafe { SetWindowTextW(self.window, wide(&key.0).as_ptr()) };
                self.picture = Some(self.card.draw(heat, light, self.screen.scale, quiet));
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

/// The button is down on a widget, or on a picture of the gallery (n = 0).
struct Grab {
    n: u64,
    /// The one that has the mouse.
    window: HWND,
    from: [i32; 2],
    /// Where in the widget the mouse holds it, from 0 to 1.
    part: [f32; 2],
    drags: bool,
    /// Its editor was open: this click only closes it.
    closes: bool,
    last: Option<[i32; 2]>,
    goal: Option<Goal>,
    since: Instant,
    slot: Option<Slot>,
}

/// The empty outline at the goal.
struct Slot(HWND);

impl Slot {
    fn picture(s: &Screen, [w, h]: [i32; 2]) -> Picture {
        let (mut p, round, thin) = (Picture::new(w, h), s.px(24.0) as f32, s.px(1.5));
        p.round_box([0, 0, w, h], round, |_| 0x5900_0000);
        p.round_box([thin, thin, w - 2 * thin, h - 2 * thin], round - thin as f32, |_| 0x59ff_ffff);
        p
    }

    fn new(s: &Screen, at: Rect) -> Option<Slot> {
        let window = window(WS_EX_LAYERED | WS_EX_TRANSPARENT, at, "");
        let slot = (!window.is_null()).then_some(Slot(window))?; // from here on its end is looked after
        Slot::picture(s, [at[2], at[3]]).show(window, at[0], at[1], [at[0], at[0] + at[2]]);
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        Some(slot)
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
    all: Vec<Shown>,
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
    /// Since when there are no numbers.
    cold: Option<Instant>,
    light: bool,
    moves: bool,
    /// The desktop is what one sees.
    lifted: bool,
    looked: Option<Instant>,
    front: isize,
    grab: Option<Grab>,
    /// The gallery, or the editor of the widget `edits`.
    panel: Option<List>,
    edits: Option<u64>,
    toast: Option<List>,
    undo: Option<(usize, Value)>,
}

impl Free {
    pub(super) fn new(dir: Option<PathBuf>) -> Free {
        Free {
            store: dir.map(|d| Store::new(&d)),
            all: vec![],
            read: false,
            again: None,
            screens: vec![],
            seen: vec![],
            foot: 0.0,
            panes: vec![],
            heat: None,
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
        }
    }

    pub(super) fn wants_heat(&self) -> bool {
        !self.all.is_empty() || self.panel.is_some()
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
        let (now, asked) = (stage::now(), ASKS.take());
        if self.store.is_none() {
            return;
        }
        if !self.read && self.again.is_none_or(|t| now >= t) {
            self.load(now);
        }
        if self.all.is_empty() && self.panes.is_empty() && self.panel.is_none() && self.toast.is_none() && !asked {
            return;
        }
        self.moves = moves;
        let mut fresh = self.warm(now);
        fresh |= self.look(now);
        if asked {
            self.open_gallery(mouse);
        }
        // Letting go of a picture is the end of the drag, and no click in the gallery.
        let pulls = self.grab.as_ref().is_some_and(|g| g.n == 0);
        for &(message, window, at) in clicks {
            self.click(message, window as HWND, at, now);
        }
        self.drag(mouse, now);
        self.panels(mouse, if pulls { &[] } else { clicks }, now, busy);
        self.show(fresh, now, busy);
    }

    fn load(&mut self, now: Instant) {
        let Some(store) = &mut self.store else { return };
        match store.shown() {
            Ok(all) => (self.all, self.read, self.looked) = (all, true, None),
            Err(_) => self.again = Some(now + AGAIN),
        }
    }

    /// Takes new numbers. True when there are some.
    fn warm(&mut self, now: Instant) -> bool {
        let new = match heat() {
            Some(new) => {
                self.cold = None;
                new
            }
            // Old numbers are no numbers.
            None if now.saturating_duration_since(*self.cold.get_or_insert(now)) >= WARMS && !self.heat.as_ref().is_some_and(|h| **h == Heat::default()) => Arc::default(),
            None => return false,
        };
        let other = !self.heat.as_ref().is_some_and(|old| Arc::ptr_eq(old, &new));
        self.heat = Some(new);
        other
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
        let light = theme("SystemUsesLightTheme");
        if std::mem::replace(&mut self.light, light) != light {
            self.panes.iter_mut().for_each(|p| p.key = None);
            return true;
        }
        self.panes.iter().any(|p| p.late)
    }

    /// Brings every widget to its place. What has none on the screens of now waits without a window.
    fn arrange(&mut self, now: Instant) {
        let homes: Vec<_> = self.all.iter().map(|w| (w.home.clone(), w.tile.size.points())).collect();
        let places = layout(&homes, &self.screens);
        let mut old: Vec<Pane> = self.panes.drain(..).collect();
        for (w, at) in self.all.iter().zip(places) {
            let At::On(i, rest) = at else { continue };
            let screen = self.screens[i].1;
            let pane = match old.iter().position(|p| p.n == w.n) {
                Some(i) => {
                    let mut p = old.swap_remove(i);
                    if p.card != w.tile || p.screen.scale != screen.scale {
                        p.key = None;
                    }
                    if p.top != w.top {
                        p.high = None;
                    }
                    (p.card, p.top, p.screen, p.rest) = (w.tile.clone(), w.top, screen, rest);
                    p.go([rest[0], rest[1]], self.moves, now);
                    Some(p)
                }
                None => Pane::new(w.n, w.tile.clone(), w.top, screen, rest, self.moves, now),
            };
            self.panes.extend(pane);
        }
    }

    /// After a change: what the file says now.
    fn renew(&mut self, now: Instant) {
        if let Some(Ok(all)) = self.store.as_mut().map(Store::shown) {
            self.all = all;
        }
        self.arrange(now);
    }

    fn show(&mut self, fresh: bool, now: Instant, busy: &mut bool) {
        let Some(heat) = self.heat.clone() else { return };
        let placed: Vec<Shown> = self.all.iter().filter(|w| self.panes.iter().any(|p| p.n == w.n)).cloned().collect();
        // The gallery brings them to the front, or a new one would land unseen behind a window.
        let (teller, up) = (teller(&placed, &heat), self.lifted || self.panel.is_some() && self.edits.is_none());
        let drags = self.grab.as_ref().filter(|g| g.drags).map(|g| g.n);
        self.panes.retain_mut(|p| {
            let fine = p.show(&heat, fresh, self.light, teller != Some(p.n), now);
            if drags != Some(p.n) {
                p.stand(up || p.top);
            }
            *busy |= p.runs(now);
            fine
        });
        *busy |= drags.is_some();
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
                self.grab = Some(Grab { n: p.n, window, from: at, part, drags: false, closes: self.edits == Some(p.n) && self.panel.as_ref().is_some_and(|l| !l.leaving()), last: None, goal: None, since: now, slot: None });
                stage::key(VK_ESCAPE); // what was pressed before does not end it
            }
            WM_RBUTTONUP => self.open_editor(p.n),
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
            // Back on the gallery means: rather not.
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

    /// The button came up: a click opens the editor, a drag ends where the outline is.
    fn let_go(&mut self, now: Instant) {
        let Some(g) = self.grab.take() else { return };
        if !g.drags {
            if g.closes {
                self.close_panel();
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
        let (Some(mine), Some(card)) = (home(goal.rect), self.pane(g.n).map(|p| p.card.clone())) else { return self.arrange(now) };
        let mut homes: Vec<_> = goal.others.iter().filter_map(|(n, r)| Some((*n, home(*r)?))).collect();
        let Some(store) = &mut self.store else { return };
        let done = if g.n == 0 {
            store.add(&card, &mine, &homes).map(|n| {
                // The window under the mouse is the new widget from now on.
                self.panes.iter_mut().filter(|p| p.n == 0).for_each(|p| p.n = n);
            })
        } else {
            homes.push((g.n, mine));
            store.moved(&homes)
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
            self.panes.retain(|p| p.n != 0);
            // The picture that was pressed is free again, and the button that was down all the time closes nothing.
            stage::key(VK_LBUTTON);
            if let Some(list) = &mut self.panel {
                list.widget = Some(Instance::new(Gallery::new(self.heat.clone().unwrap_or_default())));
            }
        }
        self.panes.iter_mut().for_each(|p| p.high = None);
        self.arrange(now);
    }

    fn open(&mut self, screen: Screen, near: Near, widget: Instance) {
        // What was pressed until now does not close it again at once.
        let _ = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON].map(stage::key);
        self.panel = List::panel_at(Stand::free(screen, near), self.moves, widget);
    }

    fn open_gallery(&mut self, mouse: Option<[i32; 2]>) {
        let Some(s) = mouse.and_then(|m| screen(screen_at(m))).or(self.screens.first().map(|s| s.1)) else { return };
        self.edits = None;
        self.open(s, Near::Middle, Instance::new(Gallery::new(self.heat.clone().unwrap_or_default())));
    }

    fn open_editor(&mut self, n: u64) {
        let Some((s, rest, editor)) = self.pane(n).map(|p| (p.screen, p.rest, Editor::new(p.card.clone(), p.top, self.heat.clone().unwrap_or_default()))) else { return };
        self.edits = Some(n);
        self.open(s, Near::Beside(rest), Instance::new(editor));
    }

    fn close_panel(&mut self) {
        self.panel = self.panel.take().and_then(|l| if l.leaving() { Some(l) } else { l.dismiss() });
    }

    fn say(&mut self, s: Screen, text: &str, undo: bool) {
        // Another line does not take away the way back.
        let undo = undo || self.undo.is_some() && self.toast.as_ref().is_some_and(|l| !l.leaving());
        self.toast = List::panel_at(Stand::line(s, self.panel.as_ref()), self.moves, Instance::new(Toast::new(text, undo)));
    }

    /// The step of the gallery or the editor, and of the line about what happened.
    fn panels(&mut self, mouse: Option<[i32; 2]>, clicks: &[Click], now: Instant, busy: &mut bool) {
        // A picture on its way out of the gallery: the mouse is not the gallery's any more.
        let held = self.grab.as_ref().is_some_and(|g| g.drags && g.n == 0);
        if let Some(l) = self.panel.as_mut().filter(|l| !l.leaving() && !held) {
            let [esc, left, right] = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON].map(stage::key);
            let own = stage::captured() == l.layer.over || clicks.iter().any(|c| c.1 == l.layer.over as isize);
            let outside = !own && !mouse.is_some_and(|m| l.contains(m));
            if esc || l.front != stage::front() || outside && (left || right) {
                self.close_panel();
            }
        }
        if let (Some(l), Some(p)) = (&mut self.panel, self.edits.and_then(|n| self.panes.iter().find(|p| p.n == n))) {
            l.renew(Stand::free(l.screen, Near::Beside(p.rest)), self.moves);
        }
        if let Some(l) = &mut self.toast {
            l.renew(Stand::line(l.screen, self.panel.as_ref()), self.moves);
        }
        for list in [&mut self.panel, &mut self.toast] {
            for c in clicks.iter().filter(|_| !held) {
                if list.as_ref().is_some_and(|l| l.layer.over as isize == c.1) {
                    press(list, c.0, c.2);
                }
            }
        }
        let signs = Signs { heat: self.heat.clone(), ..Signs::default() };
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
            "remove" => self.remove(now),
            "undo" => self.bring_back(now),
            _ => {}
        }
    }

    /// A new widget from the gallery, at the first free place.
    fn add(&mut self, data: &Value, now: Instant) {
        let (Some(size), Some(s)) = (Size::read(&data["size"]), self.panel.as_ref().map(|l| l.screen)) else { return };
        let card = Tile::fresh(size, &self.heat.clone().unwrap_or_default());
        let ([w, h], taken) = (size.points().map(|v| s.px(v)), self.others(&s, 0).1);
        let spot = Ground::of(&s).free_spot(desk::inside(&s, [s.area[0], s.area[1], w, h]), &taken);
        let Some(spot) = spot else { return self.say(s, "No room on this screen. Remove a widget first", false) };
        let Some(home) = self.home(&s, spot) else { return self.say(s, NOT_READY, false) };
        let done = self.store.as_mut().is_some_and(|store| store.add(&card, &home, &[]).is_ok());
        if !done {
            return self.say(s, NOT_SAVED, false);
        }
        self.renew(now);
    }

    /// A picture is dragged out of the gallery: a widget that is not saved yet follows the mouse.
    fn pull(&mut self, data: &Value, mouse: Option<[i32; 2]>, now: Instant) {
        let (Some(size), Some(m), Some(list)) = (Size::read(&data["size"]), mouse, &self.panel) else { return };
        let (s, window) = (list.screen, list.layer.over);
        let [w, h] = size.points().map(|v| s.px(v));
        let card = Tile::fresh(size, &self.heat.clone().unwrap_or_default());
        let Some(pane) = Pane::new(0, card, false, s, [m[0] - w / 2, m[1] - h / 2, w, h], self.moves, now) else { return };
        self.panes.push(pane);
        self.grab = Some(Grab { n: 0, window, from: m, part: [0.5, 0.5], drags: true, closes: false, last: None, goal: None, since: now, slot: None });
    }

    fn set(&mut self, data: &Value, now: Instant) {
        let (Some(n), Some(card)) = (self.edits, Tile::read(data)) else { return };
        let Some((s, old)) = self.pane(n).map(|p| (p.screen, p.rest)) else { return };
        let Some(home) = self.all.iter().find(|w| w.n == n).map(|w| w.home.clone()) else { return };
        let mut homes = vec![];
        if card.size.points().map(|v| s.px(v)) != [old[2], old[3]] {
            let (names, rects) = self.others(&s, n);
            let Some((rect, steps)) = Ground::of(&s).put(home.on(&s, card.size.points()), &rects) else {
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

    fn remove(&mut self, now: Instant) {
        let (Some(n), Some(s)) = (self.edits, self.panel.as_ref().map(|l| l.screen)) else { return };
        let Some(store) = &mut self.store else { return };
        match store.remove(n) {
            Ok(old) => {
                self.undo = Some(old);
                self.close_panel();
                self.renew(now);
                self.say(s, "Widget removed", true);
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
        desk::{editor, gallery},
        widgets::{Area, Widget},
    };
    use std::os::windows::fs::OpenOptionsExt;

    thread_local! {
        /// What a test says about the desktop.
        pub(super) static SHOWS: Cell<Option<Option<bool>>> = const { Cell::new(Some(Some(false))) };
        /// Whether the screens are off.
        pub(super) static DARK: Cell<Option<bool>> = const { Cell::new(Some(false)) };
        pub(super) static DRAWN: Cell<usize> = const { Cell::new(0) };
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

        fn gallery(&mut self) {
            ask();
            self.wait(400);
        }

        fn picture(&self, size: u32) -> [i32; 2] {
            self.spot(gallery::Gallery::default().areas(&self.panel().screen), size)
        }

        fn click_panel(&mut self, at: [i32; 2]) {
            let w = self.panel().layer.over;
            self.rig.click(w, at);
            self.wait(400);
        }

        /// Adds widgets by a click in the gallery, and closes it.
        fn add(&mut self, sizes: &[u32]) {
            self.gallery();
            for size in sizes {
                let at = self.picture(*size);
                self.click_panel(at);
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

        fn editor(&mut self, n: u64) -> Vec<Area> {
            let (w, at) = (self.window(n), self.middle(n));
            self.rig.click(w, at);
            self.wait(400);
            let p = self.rig.glass.free.pane(n).unwrap();
            editor::Editor::new(p.card.clone(), p.top, warm(false).heat.unwrap()).areas(&p.screen)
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
            let card = Tile::fresh([Size::Large, Size::Medium, Size::Small, Size::Medium][n % 4], &heat::last().unwrap());
            let [w, h] = card.size.points().map(|v| v as i32);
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
    fn out_of_the_gallery_it_is_added_where_it_is_let_go() {
        let mut d = Desk::new("pull", 1.0, true);
        d.gallery();
        let (w, from) = (d.panel().layer.over, d.picture(1));
        let to = [d.rig.s[0].area[0] + 300, d.rig.s[0].area[1] + 300];
        // Out and back onto the gallery: nothing.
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
        d.gallery();
        for _ in 0..20 {
            let at = d.picture(2);
            d.click_panel(at);
        }
        let all = d.rests();
        assert!((1..20).contains(&all.len()) && apart(&all), "{all:?}");
        assert_eq!(d.toast().as_deref(), Some("No room on this screen. Remove a widget first"));
        let (gallery, line) = (d.panel().area, d.free().toast.as_ref().unwrap().area);
        assert!(line[1] >= s.area[1] && line[1] + line[3] <= gallery[1], "the line covers no button: {line:?} {gallery:?}");
        d.wait(7000);
        assert_eq!(d.toast(), None, "the line goes by itself");
        // Dragged out onto the full screen, and back onto the gallery.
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
        let areas = d.editor(1);
        let at = d.spot(areas, 6);
        d.click_panel(at);
        d.gallery();
        for _ in 0..2 {
            let at = d.picture(2);
            d.click_panel(at);
        }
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
        let areas = d.editor(1);
        let (l, rest) = (d.panel().area, d.rests()[0].1);
        assert!(l[0] >= rest[0] + rest[2] || l[1] >= rest[1] + rest[3] || l[0] + l[2] <= rest[0], "beside it: {l:?} {rest:?}");
        let at = d.spot(areas, 2);
        d.click_panel(at);
        let big = d.rests();
        assert!(big[0].1[2] > rest[2] && apart(&big), "large: {big:?}");
        // In front of windows, but not over a full-screen app.
        let p = d.free().pane(1).unwrap();
        let areas = editor::Editor::new(p.card.clone(), p.top, warm(false).heat.unwrap()).areas(&p.screen);
        let at = d.spot(areas, 4);
        d.click_panel(at);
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
        let areas = d.editor(1);
        let at = d.spot(areas, 6);
        d.click_panel(at);
        assert_eq!(d.rests().iter().map(|r| r.0).collect::<Vec<_>>(), [2]);
        assert_eq!(d.toast().as_deref(), Some("Widget removed"));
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
        d.rig.glass.parts.heat = false;
        d.add(&[0]);
        let edge = [d.rig.s[0].area[0] + 500, d.rig.s[0].area[3] - 1];
        d.rig.run(1000, edge);
        let dock = &d.rig.glass.docks[0];
        assert!(dock.status.as_ref().is_none_or(|s| s.spot(Part::Heat).is_none()));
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
            let card = Tile::fresh(Size::Medium, &heat);
            let [w, h] = card.size.points().map(|v| s.px(v));
            store.add(&card, &Home::of(&key, "", &s, [at[0], at[1], w, h]), &[]).unwrap();
            // Where the Run dialog opens.
            store.add(&card, &Home::of(&key, "", &s, [s.area[0] + s.px(20.0), s.area[3] - s.px(100.0) - h, w, h]), &[]).unwrap();
        }
        let (mut free, mut log, mut last) = (Free::new(Some(dir.clone())), std::fs::File::create(dir.join("log.txt")).unwrap(), String::new());
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60) && !dir.join("stop.txt").exists() {
            unsafe {
                let mut m = std::mem::zeroed();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
            if std::fs::remove_file(dir.join("gallery.txt")).is_ok() {
                free.open_gallery(stage::mouse());
            }
            free.step(stage::mouse(), &super::super::CLICKS.take(), true, &mut false);
            let panes: String = free.panes.iter().map(|p| format!("w {} {} {} {} {} | ", p.window as isize, p.rest[0], p.rest[1], p.rest[2], p.rest[3])).collect();
            // The middle of the smallest picture in the gallery.
            let small = free.panel.as_ref().filter(|l| !l.leaving() && free.edits.is_none()).and_then(|l| {
                let [x, y, w, h] = gallery::Gallery::default().areas(&l.screen).iter().find(|a| a.id == 0)?.rect;
                Some([l.area[0] + x + w / 2, l.area[1] + y + h / 2 + l.low()])
            });
            let line = format!("{panes}lifted {} editor {} | gallery {}", free.lifted, free.panel.as_ref().is_some_and(|l| !l.leaving()), small.map_or("none".into(), |[x, y]| format!("{x} {y}")));
            if line != last {
                writeln!(log, "{line}").unwrap();
                last = line;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// PICS=folder. A screen with widgets: one is dragged, one is being changed, the gallery, and the line after removing.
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
                    sheet.put(&p.card.draw(f.heat.as_ref().unwrap(), f.light, scale, false), x - s.area[0], y - s.area[1]);
                }
                for l in [&f.panel, &f.toast].into_iter().flatten() {
                    let p = l.panel.as_ref().unwrap();
                    let (round, [x, y, w, h]) = (s.px(18.0) as f32, l.area);
                    sheet.round_box([x - s.area[0], y - s.area[1], w, h], round, |_| if f.light { 0xffe9_eaee } else { 0xff25_2629 });
                    let edge = [(p.picture.w - w) / 2, (p.picture.h - h) / 2];
                    sheet.put(&p.picture, x - s.area[0] - edge[0], y - s.area[1] - edge[1]);
                }
                super::super::tests::save(&out.join(format!("screen-{name}-{}.bmp", (scale * 100.0) as i32)), &sheet);
            };
            shoot(&mut d, "widgets");
            d.gallery();
            shoot(&mut d, "gallery");
            d.close();
            let (w, from, to) = (d.window(3), d.middle(3), d.middle(1));
            d.down(w, from);
            d.rig.run(600, [to[0] - 30, to[1] - 60]);
            shoot(&mut d, "drag");
            d.up(w, to);
            d.wait(300);
            let areas = d.editor(2);
            shoot(&mut d, "editor");
            let at = d.spot(areas, 6);
            d.click_panel(at);
            shoot(&mut d, "removed");
            d.gallery();
            shoot(&mut d, "line");
        }
    }
}
