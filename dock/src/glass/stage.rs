//! What the dock learns from outside: the mouse, the keys, the windows, the screens, the signs and the time. In a test a script can say all of it.
use super::{full, Screen};
use crate::{
    apps,
    signs::{Reader, Signs},
};
use std::{borrow::Cow, time::Instant};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture},
        Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN},
        WindowsAndMessaging::{
            GetClipCursor, GetCursorInfo, GetCursorPos, GetForegroundWindow, GetMessagePos, GetSystemMetrics, GetWindowLongW, SystemParametersInfoW,
            CURSORINFO, CURSOR_SHOWING, GWL_STYLE, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETCLIENTAREAANIMATION, WS_CAPTION,
        },
    },
};

/// What Windows calls the state of the computer, whether the pointer is seen, where the mouse may go, and the whole desktop.
type Play = (i32, bool, [i32; 4], [i32; 4]);

/// Nobody plays: the pointer is there and free.
#[cfg(test)]
pub const FILM: Play = (5, true, [0, 0, 2560, 1440], [0, 0, 2560, 1440]);

/// Each None is the real one.
#[cfg(test)]
#[derive(Default)]
pub struct Script {
    pub now: Option<Instant>,
    /// Also the place of a click.
    pub mouse: Option<[i32; 2]>,
    /// The keys that are down, also VK_LBUTTON.
    pub keys: Option<Vec<u16>>,
    pub front: Option<isize>,
    pub captured: Option<isize>,
    pub screens: Option<Vec<Screen>>,
    /// The screens with a full-screen app.
    pub full: Option<Vec<[i32; 4]>>,
    /// The screens under the cover of a screenshot tool.
    pub cover: Option<Vec<[i32; 4]>>,
    pub game: Option<Play>,
    /// What fills those screens.
    pub filling: Option<full::Filling>,
    /// The window in front has a title bar.
    pub titled: Option<bool>,
    /// The programs that Windows takes for games.
    pub games: Option<Vec<String>>,
    pub animations: Option<bool>,
    pub signs: Option<Signs>,
}

#[cfg(test)]
thread_local! {
    pub static SCRIPT: std::cell::RefCell<Script> = std::cell::RefCell::default();
}

#[cfg(test)]
fn scripted<T>(read: impl FnOnce(&Script) -> Option<T>) -> Option<T> {
    SCRIPT.with_borrow(read)
}

pub fn mouse() -> Option<[i32; 2]> {
    #[cfg(test)]
    if let Some(at) = scripted(|s| s.mouse) {
        return Some(at);
    }
    let mut p = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut p) } != 0).then_some([p.x, p.y])
}

/// Where the mouse was when the message that is handled now was sent.
pub fn clicked_at() -> [i32; 2] {
    #[cfg(test)]
    if let Some(at) = scripted(|s| s.mouse) {
        return at;
    }
    let at = unsafe { GetMessagePos() };
    [at as i16 as i32, (at >> 16) as i16 as i32]
}

/// Down now, or pressed since the last time somebody asked.
pub fn key(vk: u16) -> bool {
    #[cfg(test)]
    if let Some(down) = scripted(|s| s.keys.as_ref().map(|keys| keys.contains(&vk))) {
        return down;
    }
    unsafe { GetAsyncKeyState(vk as i32) != 0 }
}

pub fn front() -> HWND {
    #[cfg(test)]
    if let Some(w) = scripted(|s| s.front) {
        return w as HWND;
    }
    unsafe { GetForegroundWindow() }
}

/// Did another window come to the front? While the keyboard goes from one window to the next, Windows has none for a moment: that says nothing.
pub fn another_in_front(before: &mut HWND) -> bool {
    let front = front();
    if before.is_null() {
        *before = front;
    }
    !front.is_null() && front != *before
}

pub fn captured() -> HWND {
    #[cfg(test)]
    if let Some(w) = scripted(|s| s.captured) {
        return w as HWND;
    }
    unsafe { GetCapture() }
}

/// The screens of the script. None outside tests.
pub fn screens() -> Option<Vec<Screen>> {
    #[cfg(test)]
    if let Some(all) = scripted(|s| s.screens.clone()) {
        return Some(all);
    }
    None
}

pub fn full_screen(area: [i32; 4]) -> bool {
    #[cfg(test)]
    if let Some(full) = scripted(|s| s.full.as_ref().map(|full| full.contains(&area))) {
        return full;
    }
    apps::full_screen(area)
}

pub fn covered(area: [i32; 4]) -> bool {
    #[cfg(test)]
    if let Some(covered) = scripted(|s| s.cover.as_ref().map(|cover| cover.contains(&area))) {
        return covered;
    }
    apps::covered(area)
}

/// What fills this screen.
pub fn filling(area: [i32; 4]) -> Option<full::Filling> {
    #[cfg(test)]
    if let Some(filling) = scripted(|s| s.filling.clone()) {
        return Some(filling);
    }
    let w = apps::filling(area)?;
    let (class, exe) = apps::class_and_file(w);
    Some(full::Filling { window: w as isize, class, exe })
}

pub fn titled(w: isize) -> bool {
    #[cfg(test)]
    if let Some(titled) = scripted(|s| s.titled) {
        return titled;
    }
    unsafe { GetWindowLongW(w as HWND, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION }
}

pub fn games() -> Vec<String> {
    #[cfg(test)]
    if let Some(games) = scripted(|s| s.games.clone()) {
        return games;
    }
    full::games()
}

/// Does somebody play in the full-screen app? Then the edge of the screen belongs to it.
pub fn game() -> bool {
    let (state, pointer, clip, desktop) = play();
    let locked = clip[0] > desktop[0] || clip[1] > desktop[1] || clip[2] < desktop[2] || clip[3] < desktop[3];
    state == QUNS_RUNNING_D3D_FULL_SCREEN || !pointer || locked
}

fn play() -> Play {
    #[cfg(test)]
    if let Some(play) = scripted(|s| s.game) {
        return play;
    }
    let (mut state, mut clip) = (0, RECT::default());
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    unsafe {
        SHQueryUserNotificationState(&mut state);
        GetCursorInfo(&mut info);
        GetClipCursor(&mut clip);
        let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|what| GetSystemMetrics(what));
        // Some apps hide the pointer with an empty picture, and Windows still says that it shows.
        let pointer = info.flags & CURSOR_SHOWING != 0 && !info.hCursor.is_null();
        (state, pointer, [clip.left, clip.top, clip.right, clip.bottom], [x, y, x + w, y + h])
    }
}

pub fn animations() -> bool {
    #[cfg(test)]
    if let Some(on) = scripted(|s| s.animations) {
        return on;
    }
    let mut on = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as _, 0) };
    on != 0
}

pub fn signs(r: &mut Reader) -> Cow<'_, Signs> {
    #[cfg(test)]
    if let Some(signs) = scripted(|s| s.signs.clone()) {
        return Cow::Owned(signs);
    }
    Cow::Borrowed(r.now())
}

pub fn now() -> Instant {
    #[cfg(test)]
    if let Some(now) = scripted(|s| s.now) {
        return now;
    }
    Instant::now()
}
