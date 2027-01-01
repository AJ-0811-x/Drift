//! Windows behind the desktop icons, and what the screens are.
use super::{picture::Picture, Res, Screen};
use std::mem::size_of;
use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Power::*, SystemServices::GUID_SESSION_DISPLAY_STATUS, Threading::GetCurrentThreadId},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
};

#[cfg(test)]
thread_local! {
    /// An Explorer and screens that a test has invented.
    pub static INVENTED: std::cell::RefCell<Option<(Option<Desk>, Vec<Screen>)>> = const { std::cell::RefCell::new(None) };
}

fn child(parent: Option<HWND>, after: Option<HWND>, class: PCWSTR) -> Option<HWND> {
    unsafe { FindWindowExW(parent, after, class, None) }.ok().filter(|w| !w.is_invalid())
}

/// The place for our windows: inside `parent`, directly behind `icons`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Desk {
    pub parent: HWND,
    pub icons: HWND,
}

/// Before Windows 11 24H2 the icons sit in one top-level WorkerW and the wallpaper belongs in the next one.
unsafe extern "system" fn find_old_host(top: HWND, out: LPARAM) -> BOOL {
    if child(Some(top), None, w!("SHELLDLL_DefView")).is_some() {
        *(out.0 as *mut Option<HWND>) = child(None, Some(top), w!("WorkerW"));
    }
    true.into()
}

impl Desk {
    /// None while Explorer is still starting.
    pub fn find() -> Option<Desk> {
        #[cfg(test)]
        if let Some((desk, _)) = INVENTED.with_borrow(Clone::clone) {
            return desk;
        }
        let progman = child(None, None, w!("Progman"))?;
        unsafe {
            // Asks Explorer to make room between the wallpaper and the icons.
            SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
            if let Some(icons) = child(Some(progman), None, w!("SHELLDLL_DefView")) {
                return Some(Desk { parent: progman, icons });
            }
            let mut host: Option<HWND> = None;
            let _ = EnumWindows(Some(find_old_host), LPARAM(&mut host as *mut _ as isize));
            host.map(|parent| Desk { parent, icons: HWND_TOP })
        }
    }

    /// False when Explorer has ended or has built its desktop anew.
    pub fn stands(&self) -> bool {
        unsafe { IsWindow(Some(self.parent)).as_bool() && (self.icons == HWND_TOP || GetParent(self.icons).is_ok_and(|p| p == self.parent)) }
    }

    /// Whether this window of ours is directly behind the icons.
    pub fn in_front(&self, window: HWND) -> bool {
        let above = unsafe { GetWindow(window, GW_HWNDPREV) }.unwrap_or_default();
        above == if self.icons == HWND_TOP { HWND::default() } else { self.icons }
    }

    /// Above our other windows, below the icons.
    pub fn raise(&self, window: HWND) {
        unsafe {
            let _ = SetWindowPos(window, Some(self.icons), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
    }

    /// From the place on the desktop to the place in the window of Explorer, which starts at the screen furthest to the left and to the top.
    fn inside(&self, at: [i32; 4]) -> POINT {
        let mut p = [POINT { x: at[0], y: at[1] }];
        unsafe { MapWindowPoints(None, Some(self.parent), &mut p) };
        p[0]
    }

    /// Explorer moves its window some time after a screen has come or gone, and takes ours with it. So this is done at every look.
    pub fn put(&self, window: HWND, at: [i32; 4]) {
        if seen_at(window) == at {
            return;
        }
        let p = self.inside(at);
        unsafe {
            let _ = SetWindowPos(window, None, p.x, p.y, at[2], at[3], SWP_NOACTIVATE | SWP_NOZORDER);
        }
    }

    /// Hidden at first. `own_picture`: it is drawn by the graphics card or by `Glass`, so Windows keeps no second picture for it.
    pub fn window(&self, at: [i32; 4], own_picture: bool) -> Res<HWND> {
        let [_, _, w, h] = at;
        let p = self.inside(at);
        let mut ex = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOPARENTNOTIFY;
        if own_picture {
            ex |= WS_EX_NOREDIRECTIONBITMAP;
        }
        unsafe {
            let here = GetModuleHandleW(None).map_err(|e| e.message())?;
            let window = CreateWindowExW(ex, class(), w!("Drift wallpaper"), WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS, p.x, p.y, w, h, Some(self.parent), None, Some(here.into()), None);
            let window = window.map_err(|e| format!("No window behind the icons: {}", e.message()))?;
            self.raise(window);
            Ok(window)
        }
    }
}

/// Where the window really is on the desktop.
pub fn seen_at(window: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut r) };
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

/// Posted to the thread of the windows when something outside has changed: screens, Explorer, or the computer woke up.
pub const LOOK_AGAIN: u32 = WM_APP + 1;
pub const WOKE_UP: u32 = WM_APP + 2;
/// Only to end its waiting: something is in the line.
pub const SAID: u32 = WM_APP + 3;
/// Windows has switched the screens off, or on again.
pub const DARK: u32 = WM_APP + 4;
pub const LIGHT: u32 = WM_APP + 5;

pub fn post(thread: u32, message: u32) {
    unsafe {
        let _ = PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn quiet(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => return LRESULT(1), // or it would be white for a moment
        // Explorer takes our windows with it when it ends.
        WM_NCDESTROY | WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED | WM_DWMCOMPOSITIONCHANGED => post(GetCurrentThreadId(), LOOK_AGAIN),
        WM_POWERBROADCAST if w.0 as u32 == PBT_APMRESUMEAUTOMATIC => post(GetCurrentThreadId(), WOKE_UP),
        // Only one setting is asked for. 0: off, 1: on, 2: only darker.
        WM_POWERBROADCAST if w.0 as u32 == PBT_POWERSETTINGCHANGE => post(GetCurrentThreadId(), if (*(l.0 as *const POWERBROADCAST_SETTING)).Data[0] == 0 { DARK } else { LIGHT }),
        _ => {}
    }
    DefWindowProcW(window, message, w, l)
}

/// The kind of window every wallpaper is.
fn class() -> PCWSTR {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    let name = w!("Drift wallpaper");
    ONCE.call_once(|| unsafe {
        let here = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(quiet), hInstance: here.into(), lpszClassName: name, ..Default::default() });
    });
    name
}

/// A window that is never seen. It hears what Windows tells all programs.
pub fn ear() -> Res<HWND> {
    unsafe {
        let here = GetModuleHandleW(None).map_err(|e| e.message())?;
        let ear = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class(), w!("Drift wallpaper"), WS_POPUP, 0, 0, 0, 0, None, None, Some(here.into()), None).map_err(|e| e.message())?;
        // Ends together with the window.
        let _ = RegisterPowerSettingNotification(HANDLE(ear.0), &GUID_SESSION_DISPLAY_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE);
        Ok(ear)
    }
}

/// 0 is invisible, 255 hides what is below.
pub fn fade(window: HWND, alpha: u8) {
    unsafe {
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA);
    }
}

/// Gives the window a picture, which Windows keeps from now on: nobody has to draw it again. The window is there after it, but invisible.
/// (UpdateLayeredWindow looks like the right call for this. Windows accepts it and shows nothing: not inside of the desktop of Explorer.)
pub fn paint(window: HWND, p: &Picture) -> Res<()> {
    let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: p.w as i32, biHeight: -(p.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
    fade(window, 0);
    // A hidden window takes no picture.
    appear(window);
    unsafe {
        let dc = GetDC(Some(window));
        let lines = SetDIBitsToDevice(dc, 0, 0, p.w, p.h, 0, 0, 0, p.h, p.px.as_ptr() as _, &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS);
        let _ = GdiFlush();
        ReleaseDC(Some(window), dc);
        if lines as u32 == p.h { Ok(()) } else { Err("The picture could not be shown.".into()) }
    }
}

pub fn appear(window: HWND) {
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNA);
    }
}

/// How much larger than usual everything is on this screen.
pub fn scale([x, y, w, h]: [i32; 4]) -> f32 {
    let (mut dpi, mut same) = (96, 96);
    unsafe {
        let screen = MonitorFromPoint(POINT { x: x + w / 2, y: y + h / 2 }, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    }
    dpi as f32 / 96.0
}

/// Shows the normal wallpaper of Windows again.
pub fn restore() {
    if let Some(progman) = child(None, None, w!("Progman")) {
        unsafe {
            let _ = InvalidateRect(Some(progman), None, true);
        }
    }
}

/// Real pixels on every screen, whatever the program that uses the engine says about itself.
pub fn in_real_pixels<T>(work: impl FnOnce() -> T) -> T {
    unsafe {
        let before = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let done = work();
        SetThreadDpiAwarenessContext(before);
        done
    }
}

/// The monitor's own hardware path. Names like DISPLAY5 can change after a restart.
fn key_of(name: &[u16; 32]) -> String {
    let text = |t: &[u16]| String::from_utf16_lossy(&t[..t.iter().position(|c| *c == 0).unwrap_or(t.len())]);
    let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    // 1 = EDD_GET_DEVICE_INTERFACE_NAME
    if unsafe { EnumDisplayDevicesW(PCWSTR(name.as_ptr()), 0, &mut d, 1) }.as_bool() && d.DeviceID[0] != 0 {
        return text(&d.DeviceID);
    }
    text(name)
}

unsafe extern "system" fn add_screen(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
        let r = info.monitorInfo.rcMonitor;
        (*(all.0 as *mut Vec<Screen>)).push(Screen { key: key_of(&info.szDevice), at: [r.left, r.top, r.right - r.left, r.bottom - r.top] });
    }
    true.into()
}

pub fn screens() -> Vec<Screen> {
    #[cfg(test)]
    if let Some((_, screens)) = INVENTED.with_borrow(Clone::clone) {
        return screens;
    }
    let mut all: Vec<Screen> = vec![];
    in_real_pixels(|| unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add_screen), LPARAM(&mut all as *mut _ as isize));
    });
    let mut list: Vec<Screen> = vec![];
    for mut s in all {
        while list.iter().any(|o| o.key == s.key) {
            s.key.push('+'); // two of the same model
        }
        list.push(s);
    }
    list.sort_by_key(|s| (s.at[0], s.at[1]));
    list
}

/// The edges a person sees. None for minimised windows, other desktops, and overlays like NVIDIA's, which cover the whole screen
/// without showing anything. The same rules as drift_common::edges.
fn edges(w: HWND) -> Option<RECT> {
    let skip = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    unsafe {
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || GetWindowLongW(w, GWL_EXSTYLE) as u32 & skip.0 != 0 {
            return None;
        }
        let (mut cloaked, mut r) = (0u32, RECT::default());
        DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4).ok()?;
        DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        (cloaked == 0).then_some(r)
    }
}

unsafe extern "system" fn add_edges(w: HWND, all: LPARAM) -> BOOL {
    (*(all.0 as *mut Vec<RECT>)).extend(edges(w));
    true.into()
}

fn covers(windows: &[RECT], [x, y, width, height]: [i32; 4]) -> bool {
    windows.iter().any(|r| r.left <= x && r.top <= y && r.right >= x + width && r.bottom >= y + height)
}

pub fn covered(screens: &[Screen]) -> Vec<bool> {
    let mut windows: Vec<RECT> = vec![];
    let state = in_real_pixels(|| unsafe {
        let _ = EnumWindows(Some(add_edges), LPARAM(&mut windows as *mut _ as isize));
        SHQueryUserNotificationState().unwrap_or(QUNS_ACCEPTS_NOTIFICATIONS)
    });
    let found: Vec<bool> = screens.iter().map(|s| covers(&windows, s.at)).collect();
    // The locked screen covers all of them. For a presentation, or a game without such a window, Windows does not say which.
    let all = state == QUNS_NOT_PRESENT || ((QUNS_BUSY.0..=QUNS_PRESENTATION_MODE.0).contains(&state.0) && !found.contains(&true));
    found.into_iter().map(|one| one || all).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_window_over_the_whole_screen_covers_it() {
        // Measured on the two real screens.
        let (wide, tall) = ([0, 0, 2560, 1440], [2560, -304, 1080, 1920]);
        let at = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert!(covers(&[at(300, 200, 900, 700), at(0, 0, 2560, 1440)], wide));
        assert!(!covers(&[at(0, 0, 2560, 1392)], wide), "maximised, with the taskbar below");
        assert!(!covers(&[at(0, 0, 2560, 1440)], tall) && covers(&[at(2560, -304, 3640, 1616)], tall), "each screen by itself");
        assert!(covers(&[at(0, -304, 3640, 1616)], wide), "one window over all screens");
    }

    #[test]
    fn windows_tells_whether_the_screens_are_switched_on() {
        let ear = ear().unwrap();
        // It says how it is now at once, and later each change in the same way.
        let (mut m, begin) = (MSG::default(), std::time::Instant::now());
        let mut heard = None;
        while heard.is_none() && begin.elapsed().as_secs() < 3 {
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                heard = heard.or((m.hwnd.is_invalid() && [DARK, LIGHT].contains(&m.message)).then_some(m.message));
                unsafe { DispatchMessageW(&m) };
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = unsafe { DestroyWindow(ear) };
        assert!(heard.is_some());
    }

    #[test]
    fn screens_go_from_left_to_right_and_every_key_is_its_own() {
        let all = screens();
        assert!(!all.is_empty(), "a computer without a screen");
        for pair in all.windows(2) {
            assert!((pair[0].at[0], pair[0].at[1]) <= (pair[1].at[0], pair[1].at[1]));
            assert_ne!(pair[0].key, pair[1].key);
        }
        // What the library of today's Drift has as the name of a screen.
        assert!(all.iter().all(|s| s.key.starts_with(r"\\?\DISPLAY#") && s.key.contains("#{e6f07b5f-")), "{all:?}");
    }
}
