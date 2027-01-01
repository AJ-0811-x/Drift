//! Where the island stands, and what is below it.
use crate::{face::SMALL, show::Below};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, TRUE},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, HMONITOR, MONITORINFO, MONITOR_DEFAULTTOPRIMARY},
        UI::{
            Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
};

/// The main screen: left, top, right and bottom, also without the taskbar, and its scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub screen: HMONITOR,
    pub area: [i32; 4],
    work: [i32; 4],
    pub scale: f32,
}

impl Place {
    pub fn now() -> Place {
        unsafe {
            let screen = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut x, mut y) = (96, 96);
            let _ = GetMonitorInfoW(screen, &mut i);
            let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let (a, w) = (i.rcMonitor, i.rcWork);
            Place { screen, area: [a.left, a.top, a.right, a.bottom], work: [w.left, w.top, w.right, w.bottom], scale: x as f32 / 96.0 }
        }
    }

    /// How large the screen is at 100 %.
    pub fn size(&self) -> [f32; 2] {
        [self.area[2] - self.area[0], self.area[3] - self.area[1]].map(|v| v as f32 / self.scale)
    }

    /// What the island would cover. The windows are asked from the front to the back until one is below it.
    pub fn below(&self) -> Below {
        struct Look<'a>(&'a Place, Below);
        unsafe extern "system" fn next(w: HWND, look: LPARAM) -> BOOL {
            let look = &mut *(look.0 as *mut Look);
            if drift_common::covers(w.0 as _, look.0.area) {
                look.1 = Below::Full; // nothing of the island comes over a screenshot that is being marked
                return BOOL(0);
            }
            let Some(r) = drift_common::edges(w.0 as _).filter(|_| IsWindowVisible(w).as_bool()) else { return TRUE };
            let mut name = [0; 32];
            let n = GetClassNameW(w, &mut name) as usize;
            let kind = String::from_utf16_lossy(&name[..n]);
            if ["Progman", "WorkerW"].contains(&kind.as_str()) {
                return BOOL(0); // the desktop, and nothing is behind it
            }
            let titled = GetWindowLongW(w, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            let mut whole = RECT::default();
            let _ = GetWindowRect(w, &mut whole);
            // An app from the Store keeps its title when it fills the screen. Then only the frame is gone that a maximised window has outside of it.
            let store = kind == "ApplicationFrameWindow" && [whole.left, whole.top, whole.right, whole.bottom] == look.0.area;
            look.1 = look.0.covered([r.left, r.top, r.right, r.bottom], titled && IsZoomed(w).as_bool() && !store);
            BOOL((look.1 == Below::Free) as i32)
        }
        let mut look = Look(self, Below::Free);
        unsafe {
            let _ = EnumWindows(Some(next), LPARAM(&raw mut look as isize)); // it fails when it was stopped
        }
        look.1
    }

    /// One window: does it fill the screen, or does it have something where the pill would be?
    fn covered(&self, w: [i32; 4], maximised: bool) -> Below {
        let all = |a: [i32; 4]| w[0] <= a[0] && w[1] <= a[1] && w[2] >= a[2] && w[3] >= a[3];
        let (middle, half, high) = ((self.area[0] + self.area[2]) / 2, (48.0 * self.scale) as i32, ((SMALL + 8.0) * self.scale) as i32);
        match () {
            // A maximised window leaves the taskbar free. Without a taskbar it is as large as a game.
            _ if all(self.area) && (!maximised || self.work != self.area) => Below::Full,
            _ if w[1] < self.area[1] + high && w[3] > self.area[1] && w[0] < middle + half && w[2] > middle - half => Below::Bar,
            _ => Below::Free,
        }
    }
}

/// Windows tells this thread about one kind of event, of one process and thread or of all (0), until it is dropped.
pub struct Hook(HWINEVENTHOOK);

impl Hook {
    pub fn new([from, to]: [u32; 2], [process, thread]: [u32; 2], heard: WINEVENTPROC) -> Hook {
        Hook(unsafe { SetWinEventHook(from, to, None, heard, process, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

/// The process and the thread of a window.
pub fn owner(window: HWND) -> [u32; 2] {
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    [process, thread]
}

/// Another window comes to the front, or the one in front moves. Only while something shows.
pub struct Hooks {
    _all: [Hook; 3],
    front: Option<Hook>,
}

impl Hooks {
    pub fn new(heard: WINEVENTPROC) -> Hooks {
        let all = [[EVENT_SYSTEM_FOREGROUND; 2], [EVENT_SYSTEM_MOVESIZEEND; 2], [EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND]];
        let mut hooks = Hooks { _all: all.map(|what| Hook::new(what, [0, 0], heard)), front: None };
        hooks.follow(heard);
        hooks
    }

    /// The window in front can be maximised without any other message, and a browser gets another title with every tab. The two messages are neighbours.
    pub fn follow(&mut self, heard: WINEVENTPROC) {
        let front = owner(unsafe { GetForegroundWindow() });
        self.front = (front[1] != 0).then(|| Hook::new([EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE], front, heard));
    }
}

pub use windows::Win32::UI::Accessibility::WINEVENTPROC;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_hides_it_and_a_title_bar_makes_it_tiny() {
        let mut p = Place { area: [0, 0, 2560, 1440], work: [0, 0, 2560, 1392], scale: 1.0, ..Place::default() };
        assert_eq!(p.covered([0, 0, 2560, 1440], false), Below::Full, "a game");
        assert_eq!(p.covered([0, 0, 2560, 1440], true), Below::Full, "an app from the Store keeps its title also when it fills the screen");
        assert_eq!(p.covered([0, 0, 2560, 1392], true), Below::Bar, "a maximised window");
        assert_eq!(p.covered([0, 0, 1280, 1392], true), Below::Bar, "one half of the screen");
        assert_eq!(p.covered([0, 0, 1000, 1392], true), Below::Free, "a third of it does not reach the middle");
        assert_eq!(p.covered([300, 44, 2200, 1300], true), Below::Free, "a window below it");
        assert_eq!(p.covered([300, 30, 2200, 1300], true), Below::Bar, "its title bar touches the pill");
        assert_eq!(p.covered([2560, -304, 3640, 1616], false), Below::Free, "a game on the other screen");
        p.work = [0, 48, 2560, 1440];
        assert_eq!(p.covered([0, 48, 2560, 1440], true), Below::Free, "a taskbar at the top: the island lies on it, and a maximised window starts below");
        p.work = p.area;
        assert_eq!((p.covered(p.area, true), p.covered(p.area, false)), (Below::Bar, Below::Full), "without a taskbar both are as large as the screen");
    }
}
