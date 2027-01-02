//! The island as a program of its own: `drift-taskbar --island`. It talks to many parts of Windows and reads calendars that strangers write into, so a
//! mistake in it must never take the dock away. The dock starts it, and starts it again when it falls. It ends with the dock.
use crate::{
    news, open_process,
    settings::{save_shows, saved_shows},
};
use drift_common::{changes::wide, data_dir, saved_wish, test_dir, Wish};
use drift_island::{Island, Told};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::{mpsc::Receiver, Arc},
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
/// The widgets want to know what is new, with 1 also what plays. The answer is a line on the standard output, which only the dock has.
const NEWS: u32 = WM_APP + 3;

/// Somebody pressed play or pause on a widget.
const PRESS: u32 = WM_APP + 4;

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

/// False: it does not run.
pub fn news(songs: bool) -> bool {
    post(NEWS, songs as usize)
}

/// Back, play or pause, next, and for the timer pause or go on.
pub fn press(which: usize) {
    post(PRESS, which);
}

pub fn close() {
    post(WM_CLOSE, 0);
}

/// Whether the time stands on the screen without the island: in the dock, or in the taskbar of Windows.
fn time_shows(wish: &Wish) -> bool {
    wish.look != "glass" || wish.parts.clock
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
    island.clock(time_shows(&saved_wish(&dir)));
    let own = dir.clone();
    island.picks(Arc::new(move |off| match off {
        Some(off) => {
            let mut shows = saved_shows(&own);
            off(&mut shows);
            if save_shows(&own, &shows).is_ok() {
                look_again();
            }
        }
        None => {
            if let Ok(window) = std::env::current_exe().and_then(|exe| Command::new(exe).arg("--window").spawn()) {
                unsafe { AllowSetForegroundWindow(window.id()) };
            }
        }
    }));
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
        let (mut m, mut off, mut told): (MSG, bool, Option<Told>) = (std::mem::zeroed(), false, None);
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            match m.message {
                LOOK => {
                    let shows = saved_shows(&dir);
                    if !shows.on {
                        off = true;
                        break;
                    }
                    island.set(shows);
                    island.clock(time_shows(&saved_wish(&dir)));
                }
                TIMER => island.timer(m.wParam as u32),
                PRESS => island.press(m.wParam),
                NEWS => {
                    // No answer at all when it hangs. An empty line: the same as before.
                    if let Some(new) = island.told(m.wParam == 1).map(Some) {
                        let line = if new == told { Ok(String::new()) } else { serde_json::to_string(&new) };
                        // Nobody hears it when the dock is gone. Then this ends anyway.
                        _ = line.map(|line| writeln!(std::io::stdout(), "{line}"));
                        told = new;
                    }
                }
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
    let child = std::env::current_exe().and_then(|exe| Command::new(exe).args(["--island", &std::process::id().to_string()]).stdin(quiet()).stdout(Stdio::piped()).stderr(quiet()).spawn());
    child.is_ok_and(|mut child| {
        // A timer that somebody started while there was no island.
        while seconds > 0 && start.elapsed() < Duration::from_secs(5) && !timer(seconds) {
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(out) = child.stdout.take() {
            // Ends with the island.
            thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|line| news::heard(&line)));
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
    fn the_island_says_the_time_only_where_nothing_else_does() {
        let mut wish = Wish::default().with("dock");
        wish.parts.clock = false;
        assert!(time_shows(&wish), "the taskbar of Windows has its own clock");
        let mut wish = wish.with("glass");
        assert!(!time_shows(&wish));
        wish.parts.clock = true;
        assert!(time_shows(&wish));
    }

    #[test]
    fn also_the_last_fall_gives_the_microphone_back() {
        let (send, wake) = std::sync::mpsc::channel();
        drop(send);
        let (mut runs, mut tidied) = (0, 0);
        keep_one(Path::new("not there"), wake, |_| { runs += 1; false }, || tidied += 1);
        assert_eq!((runs, tidied), (3, 3));
    }
}
