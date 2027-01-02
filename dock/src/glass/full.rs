//! Over which full-screen window the dock may come: only where it is surely a normal app. A game needs the edge of the screen for itself.
use super::stage;
use drift_common::changes::{read, wide};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ},
    UI::WindowsAndMessaging::IsWindow,
};

/// The windows of browsers, and of the many apps that are made like one.
const PAGES: [&str; 2] = ["Chrome_WidgetWin_1", "MozillaWindowClass"];
/// Nobody can see from outside what is in these: another computer with its own taskbar, or any app from the Store, also a game.
const UNKNOWN: [&str; 2] = ["TscShellContainerClass", "ApplicationFrameWindow"];
/// Windows keeps the programs here that it takes for games.
const GAMES: &str = r"System\GameConfigStore\Children";
/// So long a window was in front with a title bar. A game can have one for a moment while it starts.
const SURE: Duration = Duration::from_secs(3);

/// The window that fills a screen: its handle, its class and its program.
#[derive(Clone)]
pub struct Filling {
    pub window: isize,
    pub class: String,
    pub exe: String,
}

thread_local! {
    /// The windows that were in front with a title bar, how long, and when last.
    static TITLED: RefCell<Vec<(isize, Duration, Instant)>> = const { RefCell::new(vec![]) };
}

/// For every step of the dock: a window that is in front with a title bar now is a normal one, also when it goes to full screen later.
pub fn remember() {
    let (w, now) = (stage::front() as isize, stage::now());
    if !stage::titled(w) {
        return;
    }
    TITLED.with_borrow_mut(|all| match all.iter_mut().find(|t| t.0 == w) {
        Some((_, long, last)) => {
            *long += now.saturating_duration_since(*last).min(Duration::from_millis(100)); // not the time in which it was not in front
            *last = now;
        }
        None => {
            all.retain(|t| unsafe { IsWindow(t.0 as HWND) } != 0);
            all.push((w, Duration::ZERO, now));
        }
    });
}

/// May the dock come over what fills this screen? In doubt it may not.
pub fn may(area: [i32; 4]) -> bool {
    if stage::game() {
        return false;
    }
    let Some(Filling { window, class, exe }) = stage::filling(area) else { return false };
    let was_normal = || TITLED.with_borrow(|all| all.iter().any(|t| t.0 == window && t.1 >= SURE));
    let normal = PAGES.contains(&&*class) || !UNKNOWN.contains(&&*class) && was_normal();
    normal && !exe.is_empty() && !stage::games().iter().any(|game| game.to_lowercase() == exe.to_lowercase())
}

/// The files of the programs that Windows takes for games. Only read, and never written anywhere.
pub fn games() -> Vec<String> {
    listed(GAMES)
}

fn listed(key: &str) -> Vec<String> {
    let (mut all, mut open): (_, HKEY) = (vec![], null_mut());
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(key).as_ptr(), 0, KEY_READ, &mut open) } != 0 {
        return all;
    }
    for n in 0.. {
        let (mut name, mut size) = ([0u16; 256], 256);
        if unsafe { RegEnumKeyExW(open, n, name.as_mut_ptr(), &mut size, null(), null_mut(), null_mut(), null_mut()) } != 0 {
            break;
        }
        let child = format!(r"{key}\{}", String::from_utf16_lossy(&name[..size as usize]));
        if let Ok(Some((_, data))) = read(&child, "MatchedExeFullPath") {
            let text: Vec<u16> = data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            all.push(String::from_utf16_lossy(&text).trim_end_matches('\0').into());
        }
    }
    unsafe { RegCloseKey(open) };
    all
}

/// Forgets every window, for a test that begins.
#[cfg(test)]
pub fn forget() {
    TITLED.take();
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW, REG_SZ};

    #[test]
    fn the_list_of_games_is_read_also_where_a_game_has_no_file() {
        let root = r"Software\Drift test\games";
        let put = |child: &str, name: &str, text: &str| {
            let (key, name, text) = (wide(&format!(r"{root}\{child}")), wide(name), wide(text));
            assert_eq!(unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, text.as_ptr() as _, text.len() as u32 * 2) }, 0);
        };
        put("a", "MatchedExeFullPath", r"C:\Games\One\one.exe");
        put("b", "TitleId", "7");
        put("c", "MatchedExeFullPath", r"C:\Games\Two\two.exe");
        let found = listed(root);
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(root).as_ptr()) };
        assert_eq!(found, [r"C:\Games\One\one.exe", r"C:\Games\Two\two.exe"]);
        assert!(listed(root).is_empty(), "a computer without the list");
    }
}
