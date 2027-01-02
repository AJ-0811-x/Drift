//! The window of window.rs as a program of its own: `drift-taskbar --window`. Closing it gives back everything it needed, and the dock stays small. It
//! reads what is true from the files of the dock, and tells the dock with messages what the person wants. Only the dock changes Windows.
use crate::{
    app::{self, send},
    glass::size,
    open_process,
    settings::{save_shows, saved_shows, words},
    taskbar,
    window::{self, widgets::Row, Msg, Now, Tell, Window},
};
use drift_common::{
    changes::{listed, wide, Changes},
    data_dir, saved_desk, saved_problem, saved_trial, saved_wish, taskbar_window, test_dir, Request, Res, Wish, LOOKS,
};
use drift_island::Source;
use drift_kit::{run, Options};
use std::{
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Graphics::Gdi::*,
    Storage::Xps::PrintWindow,
    System::{
        DataExchange::COPYDATASTRUCT,
        Threading::{CreateMutexW, WaitForMultipleObjects, PROCESS_SYNCHRONIZE},
    },
    UI::WindowsAndMessaging::*,
};

/// The icon in this program, see build.rs.
const ICON: u16 = 32512;
const ENTRY: &str = "Windows did not let Drift Taskbar change its startup entry";
/// The menu of the dock rang.
const BELL: u32 = WAIT_OBJECT_0 + 1;

fn title() -> &'static str {
    if test_dir().is_some() { "Drift Taskbar test" } else { "Drift Taskbar" }
}

fn window() -> HWND {
    unsafe { FindWindowW(wide("DriftWindow").as_ptr(), wide(title()).as_ptr()) }
}

struct There {
    dir: PathBuf,
    changes: Changes,
    /// The programs for the messages, and when they were read. That takes too long for every second.
    senders: Mutex<Option<(Instant, Vec<Source>)>>,
}

impl There {
    /// Without `programs` it is quick: for the thread of the window.
    fn look(&self, programs: bool) -> Now {
        let (trial, buttons) = (saved_trial(&self.dir), drift_island::own::saved(&self.dir));
        let until = trial.as_ref().map(|t| app::clock(t.until));
        let wish = trial.map_or_else(|| saved_wish(&self.dir), |t| t.wish);
        let shows = saved_shows(&self.dir);
        let asks = shows.on && shows.messages;
        Now {
            squeezed: wish.look == "glass" && size::squeezed(wish.parts.icon),
            sizes: (taskbar::build() >= 26_300).then(|| self.changes.size_is_ours()),
            screens: unsafe { GetSystemMetrics(SM_CMONITORS) } > 1,
            until,
            wish,
            startup: self.changes.startup_on(),
            changed: listed(&self.dir.join("taskbar-changes.json")),
            senders: (asks && programs).then(|| self.senders()),
            reach: if asks { drift_island::reach() } else { Default::default() },
            exposed: shows.hidden && (shows.on && drift_island::exposed() || send(app::WIDGETS, app::EXPOSED, 0, 1_000) == Some(1)),
            shows,
            calendars: drift_island::calendars(),
            lost: buttons.as_ref().err().copied(),
            buttons: buttons.unwrap_or_default(),
            widgets: self.widgets(),
            dir: Some(self.dir.clone()),
        }
    }

    fn widgets(&self) -> Vec<Row> {
        let screens = unsafe { GetSystemMetrics(SM_CMONITORS) } > 1;
        saved_desk(&self.dir).map(|desk| desk.widgets.iter().filter_map(|w| Row::read(w, screens)).collect()).unwrap_or_default()
    }

    /// The dock takes this widget away, or all. It does so a moment after its answer, so the file tells when it is done.
    fn remove(&self, n: Option<u64>) -> Res<()> {
        let (since, there) = (Instant::now(), || self.widgets().iter().any(|w| n.is_none_or(|n| w.n == n)));
        let heard = send(app::WIDGETS, app::REMOVE, n.unwrap_or(0) as isize, 10_000) == Some(1);
        while heard && there() && since.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(50));
        }
        if there() { Err("The dock did not remove it. Try again".into()) } else { Ok(()) }
    }

    fn senders(&self) -> Vec<Source> {
        let mut kept = self.senders.lock().unwrap_or_else(|e| e.into_inner());
        if kept.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(20)) {
            *kept = Some((Instant::now(), drift_island::sources()));
        }
        kept.as_ref().map(|(_, all)| all.clone()).unwrap_or_default()
    }

    /// What the person chose in the menu near the clock, when it needs a question or did not work.
    fn asks(&self, now: &Now) -> Option<Msg> {
        match send(app::ASKS, 0, 0, 1_000)? as i32 {
            app::HIDE => Some(Msg::Want(Wish { autohide: true, ..now.wish.clone() })),
            app::STARTUP => Some(Msg::Startup(true)),
            app::PROBLEM => Some(Msg::Say(self.why())),
            app::ENTRY => Some(Msg::Say(ENTRY.into())),
            look => LOOKS.get((look - app::LOOK) as usize).map(|look| Msg::Want(now.wish.clone().with(look))),
        }
    }

    /// Why the dock said no to a choice.
    fn why(&self) -> String {
        saved_problem(&self.dir).unwrap_or("Your choice could not be saved. Try again".into())
    }

    fn tell(&self, tell: Tell) -> Res<()> {
        let done = |fine: Option<usize>, problem: &str| if fine == Some(1) { Ok(()) } else { Err(problem.into()) };
        match tell {
            Tell::Look(wish, minutes) => {
                let text = serde_json::json!(Request { wish, minutes }).to_string();
                let data = COPYDATASTRUCT { dwData: 0, cbData: text.len() as u32, lpData: text.as_ptr() as _ };
                match send(WM_COPYDATA, 0, &data as *const _ as isize, 30_000) {
                    Some(1) => Ok(()),
                    Some(_) => Err(self.why()),
                    None => Err("The taskbar does not answer. Try again".into()),
                }
            }
            Tell::Startup(on) => done(send(app::STARTS, on as usize, 0, 10_000), ENTRY),
            Tell::Shows(shows) => {
                save_shows(&self.dir, &shows)?;
                done(send(app::ISLAND, 0, 0, 10_000), "The island does not answer. Try again")
            }
            Tell::Timer(seconds) => done(send(app::TIMER_ON, seconds as usize, 0, 10_000), "The timer did not start. Try again"),
            Tell::AddCalendar { name, link } => {
                drift_island::add_calendar(&name, &link)?;
                done(send(app::ISLAND, 0, 0, 10_000), "The island does not answer. Try again")
            }
            Tell::RemoveCalendar(name) => {
                drift_island::remove_calendar(&name)?;
                done(send(app::ISLAND, 0, 0, 10_000), "The island does not answer. Try again")
            }
            Tell::Buttons(..) => {
                window::buttons::tell(&self.dir, &tell)?;
                done(send(app::ISLAND, 0, 0, 10_000), "The island does not answer. Try again")
            }
            Tell::AddWidgets => done(send(app::WIDGETS, app::ADD, 0, 10_000), "The dock does not answer. Try again"),
            Tell::RemoveWidget(n) => self.remove(Some(n)),
            Tell::RemoveWidgets => self.remove(None),
            Tell::Try(_) => window::buttons::tell(&self.dir, &tell),
            Tell::Steps => {
                app::recovery();
                Ok(())
            }
            Tell::Windows(page) => {
                app::windows_page(page);
                Ok(())
            }
            Tell::Quit => done(send(app::QUIT, 0, 0, 10_000).map(|_| 1), "Drift Taskbar does not answer. Try again"),
        }
    }
}

/// Opens the window and stays until it is closed. When there is one already, that one comes to the front.
pub fn open() -> bool {
    let name = wide(if test_dir().is_some() { r"Local\Drift test taskbar window" } else { r"Local\Drift taskbar window" });
    unsafe {
        CreateMutexW(null(), 0, name.as_ptr()); // Windows frees it however the program ends
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let since = Instant::now();
            while window().is_null() && since.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(50)); // two quick clicks: the first one is just opening it
            }
            ShowWindow(window(), if IsIconic(window()) != 0 { SW_RESTORE } else { SW_SHOW });
            return SetForegroundWindow(window()) != 0;
        }
    }
    let (Some(dir), Some(changes)) = (data_dir(), crate::open()) else { return false };
    let words = words(&changes);
    let options = Options {
        title: title().into(), size: (880.0, 660.0), min: (560.0, 480.0), icon: ICON, remember: Some(dir.join("taskbar-window.json")), taskbar: true, film: None, fetch: None,
    };
    let there = Arc::new(There { dir, changes, senders: Mutex::default() });
    let desktop = std::env::temp_dir().join(format!("drift-taskbar-desktop{}.bmp", if test_dir().is_some() { "-test" } else { "" }));
    let photo_ = desktop.clone();
    let result = run(options, |win| {
        let now = there.look(false);
        let (paper, out, eyes, mut last) = (win.sender(), win.sender(), there.clone(), now.clone());
        thread::spawn(move || {
            if photo(&photo_).is_some() {
                paper.send(Msg::Desktop(photo_.display().to_string()));
            }
        });
        thread::spawn(move || {
            let dock = unsafe {
                let mut id = 0;
                GetWindowThreadProcessId(taskbar_window(), &mut id);
                open_process(PROCESS_SYNCHRONIZE, id)
            };
            let both = [dock as HANDLE, app::bell()];
            let many = 1 + !both[1].is_null() as u32;
            // Once a second: somebody can use the menu of the icon meanwhile, or a trial ends.
            while dock != 0 && matches!(unsafe { WaitForMultipleObjects(many, both.as_ptr(), 0, 1_000) }, WAIT_TIMEOUT | BELL) {
                let now = eyes.look(true);
                if now != last {
                    last = now.clone();
                    out.send(Msg::Now(Box::new(now)));
                }
                eyes.asks(&last).into_iter().for_each(|msg| out.send(msg));
            }
            out.send(Msg::Gone);
        });
        let hands = there.clone();
        Window::new(Arc::new(move |tell| { let result = hands.tell(tell); (result, hands.look(true)) }), words, now)
    });
    let _ = std::fs::remove_file(desktop);
    result.is_ok()
}

/// A small photo of the person's own main screen without any app on it: the looks are drawn on that. It stays on this computer and goes with the window.
fn photo(file: &Path) -> Option<()> {
    unsafe {
        let shell = FindWindowW(wide("Progman").as_ptr(), null());
        let mut all: RECT = std::mem::zeroed();
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        if shell.is_null() || GetWindowRect(shell, &mut all) == 0 || w <= 0 || h <= 0 {
            return None;
        }
        let (wide_, high) = (480, 480 * h / w);
        let (screen, large, small) = (GetDC(null_mut()), CreateCompatibleDC(null_mut()), CreateCompatibleDC(null_mut()));
        let paper = CreateCompatibleBitmap(screen, all.right - all.left, all.bottom - all.top);
        let mut about: BITMAPINFO = std::mem::zeroed();
        about.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: wide_, biHeight: high, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut dots = null_mut();
        let result = CreateDIBSection(null_mut(), &about, DIB_RGB_COLORS, &mut dots, null_mut(), 0);
        let mut done = false;
        if !paper.is_null() && !result.is_null() {
            let old = (SelectObject(large, paper), SelectObject(small, result));
            SetStretchBltMode(small, HALFTONE);
            done = PrintWindow(shell, large, PW_RENDERFULLCONTENT) != 0 && StretchBlt(small, 0, 0, wide_, high, large, -all.left, -all.top, w, h, SRCCOPY) != 0;
            GdiFlush();
            (SelectObject(large, old.0), SelectObject(small, old.1));
        }
        let mut bytes = vec![];
        if done {
            let size = (wide_ * high * 4) as usize;
            let pixels = std::slice::from_raw_parts(dots as *const u8, size);
            done = pixels.chunks_exact(4).any(|p| p[..3] != [0, 0, 0]); // all black: Windows gave nothing
            bytes.extend(*b"BM");
            bytes.extend([54 + size as u32, 0, 54, 40, wide_ as u32, high as u32, 1 | 32 << 16, 0, size as u32, 0, 0, 0, 0].iter().flat_map(|n| n.to_le_bytes()));
            bytes.extend(pixels);
        }
        (DeleteObject(paper), DeleteObject(result), DeleteDC(large), DeleteDC(small), ReleaseDC(null_mut(), screen));
        done.then(|| std::fs::write(file, bytes).ok())?
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_photo_of_the_desktop_is_a_picture_that_programs_can_read() {
        let file = std::env::temp_dir().join(format!("drift-photo-{}.bmp", std::process::id()));
        if super::photo(&file).is_none() {
            return; // no desktop here, or a black one
        }
        let bytes = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((&bytes[..2], number(2) as usize, number(10), number(18), &bytes[26..30]), (&b"BM"[..], bytes.len(), 54, 480, &[1, 0, 32, 0][..]));
    }
}
