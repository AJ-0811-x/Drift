//! A window grows out of its icon on the dock to its place, and back into the icon when it is minimized from there. What moves is a live
//! picture of Windows; the real window is only asked to come or go while the picture covers its place. Windows itself throws the live
//! picture away when a minimized window comes back, until the program draws again. So before that a still of the picture is laid below it.
//! Whatever does not fit comes and goes as it always did: films and games, programs that run as administrator or do not answer, windows that
//! want to be in no picture, and all of them while animations are off.
use super::{
    previews::{hides, owner, start, Thumb},
    *,
};
use std::{cell::RefCell, path::PathBuf, thread::JoinHandle};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    Graphics::{Dwm::*, Gdi::*},
    System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION},
};

const COMES: Duration = crate::look::WINDOW_OUT;
const GOES: Duration = crate::look::WINDOW_IN;
/// The part of the way in which the picture gets solid.
const SOLID: f32 = 0.2;
/// A program that needs longer to go away or to come gets no more waiting. The first one is also enough for a still.
const SLOW: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(1000)];
/// A window that stands still so long is at its place, also when that is another one. So long it may take to get the keyboard.
const RESTS: Duration = Duration::from_millis(150);

thread_local! {
    /// The window, and whether it comes.
    static ASKS: RefCell<Vec<(isize, bool)>> = const { RefCell::new(vec![]) };
    static FLIGHTS: RefCell<Vec<Flight>> = const { RefCell::new(vec![]) };
    /// Where windows were that were minimized from here. Windows does not tell it for one that filled half of a screen.
    static PLACES: RefCell<Vec<(isize, [u32; 2], [i32; 4])>> = const { RefCell::new(vec![]) };
}

pub(super) fn bring(w: isize) {
    ASKS.with_borrow_mut(|a| a.push((w, true)));
}

pub(super) fn minimise(w: isize) {
    ASKS.with_borrow_mut(|a| a.push((w, false)));
}

/// Does a click send this window away? One on its way counts as where it goes.
pub(super) fn in_sight(w: isize) -> bool {
    FLIGHTS.with_borrow(|all| all.iter().find(|f| f.w == w).map(|f| f.comes)).unwrap_or_else(|| apps::in_sight(w))
}

/// The screen on which something moves.
pub(super) fn moving() -> Option<isize> {
    FLIGHTS.with_borrow(|all| all.last().map(|f| f.screen))
}

/// Our own pictures of windows can cover a whole screen, and are no film.
pub(crate) fn is_ours(w: HWND) -> bool {
    FLIGHTS.with_borrow(|all| all.iter().any(|f| f.air == w || f.still.as_ref().is_some_and(|s| s.window == w)))
}

/// The dock ends, or is made anew: the pictures go at once, and every window goes where it was sent.
pub(super) fn clear() {
    let flew: Vec<(isize, bool)> = FLIGHTS.take().iter().map(|f| (f.w, f.comes)).collect();
    for (w, comes) in flew.into_iter().chain(ASKS.take()) {
        if comes { apps::bring(w) } else { apps::minimise(w) }
    }
}

/// One look at everything that flies, and a start for what was clicked.
pub(super) fn step(docks: &[Dock], moves: bool, busy: &mut bool) {
    let now = stage::now();
    // Once a window is back, somebody else can put it into another half of the screen and away from there.
    PLACES.with_borrow_mut(|all| all.retain(|p| owner(p.0) == p.1 && unsafe { IsIconic(p.0 as HWND) } != 0));
    for (w, comes) in ASKS.take() {
        let turned = FLIGHTS.with_borrow_mut(|all| all.iter_mut().find(|f| f.w == w).map(|f| f.comes = comes).is_some());
        if turned {
            continue;
        }
        match moves.then(|| Flight::new(w, comes, docks, now)).flatten() {
            Some(f) => FLIGHTS.with_borrow_mut(|all| all.push(f)),
            None if comes => apps::bring(w),
            None => apps::minimise(w),
        }
    }
    FLIGHTS.with_borrow_mut(|all| {
        all.retain_mut(|f| {
            let flies = f.step(now);
            // However it ended: who clicked a window gets it.
            if !flies && f.comes && owner(f.w) == f.of && unsafe { IsWindowVisible(f.w as HWND) != 0 && IsIconic(f.w as HWND) != 0 } {
                apps::bring(f.w);
            }
            flies
        });
        *busy |= !all.is_empty();
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// The picture lies over the window that is to go, for so many looks.
    Cover(u8),
    /// The window was asked to go.
    Leaves,
    Flies,
    /// At its place, and a still is made.
    Copies,
    /// The window was asked to come.
    Lands,
    /// It is there. First the live picture goes, then the still.
    Uncovers(u8),
}

struct Flight {
    w: isize,
    of: [u32; 2],
    comes: bool,
    air: HWND,
    thumb: Option<Thumb>,
    still: Option<Still>,
    /// Left, top, width and height: of the window, and of its icon.
    full: [i32; 4],
    icon: [f32; 4],
    /// The corner of `air` on the screen.
    from: [i32; 2],
    way: Move,
    at: At,
    since: Instant,
    /// Where the window was at the last look, and since when.
    last: ([i32; 4], Instant),
    screen: isize,
    /// The window that had the keyboard when this one got it, and whether a key was down at the last look.
    before: Option<HWND>,
    typed: bool,
    _calm: Option<Calm>,
}

impl Flight {
    fn new(w: isize, comes: bool, docks: &[Dock], now: Instant) -> Option<Flight> {
        let h = w as HWND;
        let (gone, there) = unsafe { (IsIconic(h) != 0, IsWindowVisible(h) != 0) };
        if gone != comes || !there || strange(w) || hides(w) || unsafe { IsHungAppWindow(h) } != 0 {
            return None;
        }
        let (icon, above) = docks.iter().rev().find_map(|d| d.place_of(w))?;
        // Its size is only known to the live picture, and that needs a window first.
        let air = Air(window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT, [0, 0, 1, 1], "Drift flight"));
        let thumb = Thumb::new(air.0, w)?;
        let full = if comes { place(w, thumb.size)? } else { seen(w)? };
        let (on, area, _) = monitor(full)?;
        let style = unsafe { GetWindowLongW(h, GWL_STYLE) } as u32;
        if [full[2], full[3]] != thumb.size || apps::is_full(style, [full[0], full[1], full[0] + full[2], full[1] + full[3]], area) {
            return None;
        }
        let of = owner(w);
        let calm = if windows_move() { Some(Calm::new(w, of)?) } else { None };
        let (left, top) = (full[0].min(icon[0] as i32), full[1].min(icon[1] as i32));
        let right = (full[0] + full[2]).max((icon[0] + icon[2]).ceil() as i32);
        let low = (full[1] + full[3]).max((icon[1] + icon[3]).ceil() as i32);
        let way = Move::new_at(if comes { 0.0 } else { 1.0 }, now);
        let at = if comes { At::Flies } else { At::Cover(0) };
        let mut f = Flight { w, of, comes, air: air.0, thumb: Some(thumb), still: None, full, icon, from: [left, top], way, at, since: now, last: (full, now), screen: on, before: None, typed: false, _calm: calm };
        std::mem::forget(air); // from here on it belongs to the flight
        f.show();
        // In front of every window, but below the dock.
        unsafe { SetWindowPos(f.air, above, left, top, right - left, low - top, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        Some(f)
    }

    /// True when the picture is at the place of the window.
    fn show(&mut self) -> bool {
        // The last half percent of its way would take longer than all it is worth: the window is waited for.
        let p = (self.way.look_at(stage::now())[0] * 1.005).min(1.0);
        let [x, y, w, h] = between(self.icon, self.full, p);
        if let Some(thumb) = &mut self.thumb {
            thumb.show([x - self.from[0], y - self.from[1], w, h], (p / SOLID).min(1.0));
        }
        p >= 1.0
    }

    fn bring(&mut self, now: Instant) {
        apps::bring(self.w);
        self.last.1 = now;
        self.go(At::Lands, now);
    }

    fn go(&mut self, at: At, now: Instant) {
        (self.at, self.since) = (at, now);
    }

    /// A window that comes has the keyboard from the click on, so that no letter goes into the one before. When it turns round, that one gets
    /// the keyboard back. True when a key goes down on the way: then nobody wants to see it grow.
    fn keyboard(&mut self) -> bool {
        let h = self.w as HWND;
        if !self.comes {
            let there = |w: &HWND| stage::front() == h && unsafe { IsWindowVisible(*w) != 0 && IsIconic(*w) == 0 };
            if let Some(before) = self.before.take().filter(there) {
                unsafe { SetForegroundWindow(before) };
            }
            return false;
        }
        if self.before.is_none() {
            self.before = Some(stage::front());
            if unsafe { GetLastActivePopup(h) } == h {
                unsafe { SetForegroundWindow(h) };
            }
            typing(); // what was pressed before the click does not count
            self.typed = typing();
        }
        let down = typing();
        !std::mem::replace(&mut self.typed, down) && down
    }

    /// False when it is over.
    fn step(&mut self, now: Instant) -> bool {
        let h = self.w as HWND;
        // Closed in the middle, or hidden: then no picture of it stays.
        if owner(self.w) != self.of || unsafe { IsWindowVisible(h) } == 0 {
            return false;
        }
        let gone = unsafe { IsIconic(h) } != 0;
        let waited = now.saturating_duration_since(self.since);
        if gone && matches!(self.at, At::Flies | At::Copies) && self.keyboard() {
            (self.way, self.still) = (Move::new_at(1.0, now), None);
            self.show();
            self.bring(now);
            return true;
        }
        match self.at {
            At::Cover(_) if self.comes => return false,
            At::Cover(n) if n < 2 => self.at = At::Cover(n + 1),
            At::Cover(_) => {
                apps::minimise(self.w);
                self.go(At::Leaves, now);
            }
            At::Leaves if gone && seen(self.w) != Some(self.full) => {
                PLACES.with_borrow_mut(|all| all.push((self.w, self.of, self.full)));
                self.go(At::Flies, now);
            }
            At::Leaves if waited < SLOW[self.comes as usize] => {}
            At::Leaves => {
                if self.comes {
                    apps::bring(self.w); // clicked again meanwhile
                }
                return false;
            }
            At::Flies => {
                if !gone {
                    return false; // somebody else brought it
                }
                let (to, time) = if self.comes { (1.0, COMES) } else { (0.0, GOES) };
                self.way.go_at(to, time, now);
                if self.show() && self.comes {
                    self.still = Some(Still::new(self.full, self.air));
                    self.go(At::Copies, now);
                } else if !self.way.runs_at(now) {
                    return false;
                }
            }
            At::Copies => {
                let ready = self.still.as_ref().is_some_and(Still::ready);
                if !ready && waited < SLOW[0] {
                    return true;
                }
                if !ready || !self.comes {
                    self.still = None; // rather a short flash than a window that does not come
                }
                if self.comes { self.bring(now) } else { self.go(At::Flies, now) }
            }
            At::Lands => {
                let place = seen(self.w).unwrap_or_default();
                if place != self.last.0 {
                    self.last = (place, now);
                }
                let stands = !gone && (place == self.full || now.saturating_duration_since(self.last.1) >= RESTS);
                if stands && (waited >= RESTS || apps::in_front(self.w)) || waited >= SLOW[1] {
                    self.go(At::Uncovers(0), now);
                }
            }
            At::Uncovers(n) => {
                self.at = At::Uncovers(n + 1);
                if n == 2 {
                    self.thumb = None;
                }
                if n == 3 {
                    if !self.comes {
                        minimise(self.w); // clicked again meanwhile
                    }
                    return false;
                }
            }
        }
        true
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.thumb = None;
        unsafe { DestroyWindow(self.air) };
    }
}

/// So that a window without a flight does not stay.
struct Air(HWND);

impl Drop for Air {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

/// A copy of what is on the screen here, only in memory and only for the moment in which the real window comes.
struct Still {
    window: HWND,
    made: Option<JoinHandle<()>>,
}

impl Still {
    /// It reads the picture that is above it, so it is made on a thread of its own, and the icons go on moving.
    fn new([x, y, w, h]: [i32; 4], above: HWND) -> Still {
        let window = window(WS_EX_LAYERED | WS_EX_TRANSPARENT, [x, y, w, h], "Drift flight");
        unsafe {
            SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA);
            for (what, value) in [(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32), (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE)] {
                DwmSetWindowAttribute(window, what as u32, &value as *const u32 as _, 4);
            }
            SetWindowPos(window, above, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        let to = window as isize;
        let made = std::thread::spawn(move || unsafe {
            DwmFlush(); // the picture at its full size has to be on the screen
            let (own, all) = (GetDC(to as HWND), GetDC(null_mut()));
            BitBlt(own, 0, 0, w, h, all, x, y, SRCCOPY | CAPTUREBLT);
            ReleaseDC(null_mut(), all);
            ReleaseDC(to as HWND, own);
            GdiFlush(); // from here on it is shown not later than the window
        });
        Still { window, made: Some(made) }
    }

    fn ready(&self) -> bool {
        self.made.as_ref().is_none_or(|m| m.is_finished())
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        // One that is not ready goes on alone and finds no window: waiting for it here would hold the whole dock.
        unsafe { DestroyWindow(self.window) };
    }
}

/// Does Windows itself move windows that come and go? Then it has to let this one be, or both would move.
fn windows_move() -> bool {
    let mut how = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 1 };
    unsafe { SystemParametersInfoW(SPI_GETANIMATION, how.cbSize, &mut how as *mut ANIMATIONINFO as _, 0) };
    how.iMinAnimate != 0
}

/// Windows leaves this window alone when it comes and goes, as long as this lives. Windows would remember that also after our end, so the
/// window is written down before, and whoever starts or tidies up next puts it back.
struct Calm(isize);

thread_local! {
    static CALMED: RefCell<Vec<(isize, [u32; 2])>> = const { RefCell::new(vec![]) };
}

impl Calm {
    fn new(w: isize, of: [u32; 2]) -> Option<Calm> {
        CALMED.with_borrow_mut(|all| all.push((w, of)));
        if note() && calm(w, true) {
            return Some(Calm(w));
        }
        drop(Calm(w));
        None
    }
}

impl Drop for Calm {
    fn drop(&mut self) {
        calm(self.0, false);
        CALMED.with_borrow_mut(|all| all.retain(|c| c.0 != self.0));
        note();
    }
}

/// For the proof on the real screen that a second window is seen there without the switch.
#[cfg(test)]
pub(super) static NEVER_CALM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn calm(w: isize, on: bool) -> bool {
    #[cfg(test)]
    let on = on && !NEVER_CALM.load(std::sync::atomic::Ordering::Relaxed);
    let on = on as i32;
    unsafe { DwmSetWindowAttribute(w as HWND, DWMWA_TRANSITIONS_FORCEDISABLED as u32, &on as *const i32 as _, 4) == 0 }
}

fn notes() -> Option<PathBuf> {
    // A test without a folder of its own stays out of the real one.
    let dir = if cfg!(test) { drift_common::test_dir().unwrap_or_else(std::env::temp_dir) } else { drift_common::data_dir()? };
    Some(dir.join("taskbar-flights.txt"))
}

fn note() -> bool {
    let Some(file) = notes() else { return false };
    let text: String = CALMED.with_borrow(|all| all.iter().map(|(w, [process, thread])| format!("{w} {process} {thread}\n")).collect());
    if text.is_empty() { std::fs::remove_file(file) } else { std::fs::write(file, text) }.is_ok()
}

/// After a dock that ended in the middle of a flight.
pub(crate) fn tidy() {
    let Some(text) = notes().and_then(|file| std::fs::read_to_string(file).ok()) else { return };
    for line in text.lines() {
        let numbers: Vec<i64> = line.split(' ').map_while(|n| n.parse().ok()).collect();
        let [w, process, thread] = numbers[..] else { continue };
        if owner(w as isize).map(i64::from) == [process, thread] {
            calm(w as isize, false);
        }
    }
    _ = notes().map(std::fs::remove_file);
}

/// A program that runs as administrator, or that is protected: Windows lets nobody else look after its windows.
fn strange(w: isize) -> bool {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_INFORMATION, 0, owner(w)[0]);
        p.is_null() || CloseHandle(p) == 0
    }
}

/// Left, top, width and height of what is seen of a window.
fn seen(w: isize) -> Option<[i32; 4]> {
    let mut r: RECT = unsafe { zeroed() };
    let found = unsafe { DwmGetWindowAttribute(w as HWND, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut RECT as _, size_of::<RECT>() as u32) } == 0;
    found.then_some([r.left, r.top, r.right - r.left, r.bottom - r.top])
}

/// Is any key down that writes or does something? Which one is not looked at. Keys like Ctrl alone, and those for the sound, do not count.
fn typing() -> bool {
    let silent = |k: &u16| matches!(k, 16..=18 | 20 | 91 | 92 | 144 | 145 | 160..=183);
    (8..=254).filter(|k| !silent(k)).fold(false, |down, k| down | stage::key(k))
}

/// The screen with the most of this place: all of it, and the part for windows.
fn monitor([x, y, w, h]: [i32; 4]) -> Option<(isize, [i32; 4], [i32; 4])> {
    let (r, mut i): (RECT, MONITORINFO) = (RECT { left: x, top: y, right: x + w, bottom: y + h }, unsafe { zeroed() });
    i.cbSize = size_of::<MONITORINFO>() as u32;
    let list = |r: RECT| [r.left, r.top, r.right, r.bottom];
    unsafe {
        let m = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(m, &mut i) != 0).then(|| (m as isize, list(i.rcMonitor), list(i.rcWork)))
    }
}

/// Where a minimized window with this picture will stand. None when nobody knows: then it comes without a flight.
fn place(w: isize, size: [i32; 2]) -> Option<[i32; 4]> {
    let mut p: WINDOWPLACEMENT = unsafe { zeroed() };
    p.length = size_of::<WINDOWPLACEMENT>() as u32;
    if unsafe { GetWindowPlacement(w as HWND, &mut p) } == 0 {
        return None;
    }
    let r = p.rcNormalPosition;
    let (x, y, wide, high) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
    let (_, area, work) = monitor([x, y, wide, high])?;
    if p.flags & WPF_RESTORETOMAXIMIZED != 0 {
        let fits = size == [work[2] - work[0], work[3] - work[1]];
        return if fits { Some([work[0], work[1], size[0], size[1]]) } else { remembered(w, size) };
    }
    let [left, top] = start(w, size);
    if size == [wide - 2 * left, high - top - left] {
        // Windows counts from the part of the screen for windows, except for small tool windows.
        let tool = unsafe { GetWindowLongW(w as HWND, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW != 0;
        let [dx, dy] = if tool { [0, 0] } else { [work[0] - area[0], work[1] - area[1]] };
        return Some([x + dx + left, y + dy + top, size[0], size[1]]);
    }
    remembered(w, size)
}

fn remembered(w: isize, size: [i32; 2]) -> Option<[i32; 4]> {
    PLACES.with_borrow(|all| all.iter().find(|p| (p.0, p.1) == (w, owner(w))).map(|p| p.2)).filter(|p| [p[2], p[3]] == size)
}

/// The place of the picture on its way: 0 is the icon, 1 the window. It always has the form of the window.
fn between([ix, iy, iw, ih]: [f32; 4], full: [i32; 4], p: f32) -> [i32; 4] {
    if p >= 1.0 {
        return full;
    }
    let [x, y, w, h] = full.map(|n| n as f32);
    let wide = iw + (w - iw) * p;
    let high = wide * h / w;
    let (cx, cy) = (ix + iw / 2.0, iy + ih / 2.0);
    let (cx, cy) = (cx + (x + w / 2.0 - cx) * p, cy + (y + h / 2.0 - cy) * p);
    [cx - wide / 2.0, cy - high / 2.0, wide, high].map(|n| n.round() as i32)
}

impl Dock {
    /// The place of the icon of this window on the screen, and the lowest window of the dock.
    fn place_of(&self, w: isize) -> Option<([f32; 4], HWND)> {
        let has = |i: &Item| i.windows.contains(&w) || i.more.iter().any(|m| m.windows.contains(&w));
        let [x, wide] = *self.seen.spots.items.get(self.items.iter().position(has)?)?;
        let low = (self.top() + self.base.size) as f32;
        let layer = &self.base.layer;
        Some(([x, low - wide, wide, wide], layer.glass.as_ref().map_or(layer.over, |g| g.window)))
    }
}

#[cfg(test)]
mod real;
#[cfg(test)]
mod tests;
