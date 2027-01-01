//! What the dock learns from outside: the mouse, the keys, the windows, the screens, the signs and the time. In a test a script can say all of it.
use super::Screen;
use crate::{
    apps,
    signs::{Reader, Signs},
};
use std::{borrow::Cow, time::Instant};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture},
        WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, GetMessagePos, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION},
    },
};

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
