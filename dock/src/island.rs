//! The island as a program of its own: `drift-taskbar --island`. It talks to many parts of Windows and reads calendars that strangers write into, so a
//! mistake in it must never take the dock away. The dock starts it, and starts it again when it falls. It ends with the dock.
use crate::{open_process, settings::saved_shows};
use drift_common::{changes::wide, data_dir, test_dir};
use drift_island::Island;
use std::{
    path::Path,
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::mpsc::Receiver,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Threading::{WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE},
    UI::WindowsAndMessaging::*,
};

/// Its choices have changed.
const LOOK: u32 = WM_APP + 1;
/// With the seconds. 0 ends the timer.
const TIMER: u32 = WM_APP + 2;
/// With the degrees of the processor.
const HEAT: u32 = WM_APP + 3;

fn class() -> Vec<u16> {
    wide(if test_dir().is_some() { "Drift Island test" } else { "Drift Island" })
}

fn window() -> HWND {
    unsafe { FindWindowW(class().as_ptr(), null()) }
}

fn post(message: u32, a: usize) -> bool {
    let w = window();
    !w.is_null() && unsafe { PostMessageW(w, message, a, 0) } != 0
}

/// False: it does not run.
pub fn look_again() -> bool {
    post(LOOK, 0)
}

pub fn timer(seconds: usize) -> bool {
    post(TIMER, seconds)
}

pub fn heat(degrees: usize) {
    post(HEAT, degrees);
}

pub fn close() {
    post(WM_CLOSE, 0);
}

/// `dock` is the process it belongs to.
pub fn run(dock: u32) -> bool {
    let Some(dir) = data_dir() else { return false };
    drift_island::tidy();
    let shows = saved_shows(&dir);
    if !shows.on {
        return true;
    }
    let Ok(island) = Island::start(shows, test_dir().is_some()) else { return false };
    if test_dir().is_none() {
        island.version(env!("CARGO_PKG_VERSION"));
    }
    unsafe {
        let class = class();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null()) as isize;
        let process = open_process(PROCESS_SYNCHRONIZE, dock);
        if w == 0 || process == 0 {
            return false;
        }
        thread::spawn(move || {
            WaitForSingleObject(process as _, INFINITE);
            PostMessageW(w as _, WM_CLOSE, 0, 0);
        });
        let (mut m, mut off): (MSG, bool) = (std::mem::zeroed(), false);
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            match m.message {
                LOOK => {
                    let shows = saved_shows(&dir);
                    if !shows.on {
                        off = true;
                        break;
                    }
                    island.set(shows);
                }
                TIMER => island.timer(m.wParam as u32),
                HEAT => island.heat(m.wParam as u8),
                WM_CLOSE => break,
                _ => {
                    DispatchMessageW(&m);
                }
            }
        }
        DestroyWindow(w as _);
        // Turned on again in this moment: that wish came to the window that is gone now. "Not fine" makes the dock start a new one.
        !(off && saved_shows(&dir).on)
    } // the island goes here, and undoes a mute
}

/// For the dock, on a thread of its own: the island is there as long as the person wants it. `wake`: somebody changed something, or wants a timer.
pub fn keep(dir: &Path, wake: Receiver<usize>) {
    keep_one(dir, wake, one_island, drift_island::tidy);
}

/// Runs one island until it ends, and starts the timer in it. False when it fell.
fn one_island(seconds: usize) -> bool {
    let start = Instant::now();
    let quiet = Stdio::null;
    let child = std::env::current_exe().and_then(|exe| Command::new(exe).args(["--island", &std::process::id().to_string()]).stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn());
    child.is_ok_and(|mut child| {
        // A timer that somebody started while there was no island.
        while seconds > 0 && start.elapsed() < Duration::from_secs(5) && !timer(seconds) {
            thread::sleep(Duration::from_millis(50));
        }
        child.wait().is_ok_and(|how| how.success())
    })
}

fn keep_one(dir: &Path, wake: Receiver<usize>, mut run: impl FnMut(usize) -> bool, mut tidy: impl FnMut()) {
    let (mut falls, mut seconds) = (0, 0);
    loop {
        if saved_shows(dir).on && falls < 3 {
            let start = Instant::now();
            let fine = run(std::mem::take(&mut seconds));
            if !fine {
                tidy(); // after the last try nobody else gives a muted microphone back
                falls = if start.elapsed() > Duration::from_secs(600) { 1 } else { falls + 1 };
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        // It is off, or it fell too often. Until somebody changes something.
        let Ok(more) = wake.recv() else { return };
        (falls, seconds) = (0, more);
    }
}

#[cfg(test)]
mod fall_tests {
    use super::*;

    #[test]
    fn also_the_last_fall_gives_the_microphone_back() {
        let (send, wake) = std::sync::mpsc::channel();
        drop(send);
        let (mut runs, mut tidied) = (0, 0);
        keep_one(Path::new("not there"), wake, |_| { runs += 1; false }, || tidied += 1);
        assert_eq!((runs, tidied), (3, 3));
    }
}
