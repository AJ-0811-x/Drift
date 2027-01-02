//! The app itself: an icon near the clock with its menu, and the answers to its window, to Drift and to a second start.
//! All of it runs on the main thread. `engine` changes the taskbar on another one. What was chosen is in settings.rs, the window is a program of
//! its own (link.rs), and so is the island (island.rs).
use crate::{
    alone, engine, glass, heat, island, open,
    settings::{missing, saved_shows, writable, Settings},
};
use drift_common::{
    changes::wide,
    data_dir, now, taskbar_class, taskbar_window, test_dir, Res, Wish, LOOKS,
};
use std::{
    mem::{size_of, zeroed},
    process::Command,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::SeqCst},
        mpsc::{channel, Sender},
        Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, SYSTEMTIME, WPARAM},
    System::{
        DataExchange::COPYDATASTRUCT,
        LibraryLoader::GetModuleHandleW,
        SystemInformation::GetLocalTime,
        Threading::{CreateEventW, OpenProcess, SetEvent, TerminateProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE},
    },
    UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
};

const NAME: &str = "Drift Taskbar";

// What the hidden window understands, besides WM_COPYDATA from Drift.
const OPEN: u32 = WM_APP + 1; // from a second start, with one of the three numbers below
const SHOW: u32 = WM_APP + 2;
const ICON: u32 = WM_APP + 3; // the mouse or a key on the icon near the clock
pub const QUIT: u32 = WM_APP + 4;
const GONE: u32 = WM_APP + 5; // Drift has ended
const IDLE: u32 = WM_APP + 6; // is it still needed?
const PICK: u32 = WM_APP + 7; // for the tests: as if this number from below was chosen in the menu, and whether it is on
const VERSION: u32 = WM_APP + 8; // which one runs? For a program from before 1.0.0 Windows answers 0
const CHANGED: u32 = WM_APP + 9; // look again at what is true
// From its own window, which has asked the person already.
pub const STARTS: u32 = WM_APP + 10; // with the computer: 1 or 0
pub const ISLAND: u32 = WM_APP + 11; // look again at what the island may show
pub const TIMER_ON: u32 = WM_APP + 12; // with the seconds
pub const ASKS: u32 = WM_APP + 13; // what does the menu want? One of the numbers below, and 0 for nothing
pub const SIZE: u32 = WM_APP + 14; // how big are the icons? See size.rs
pub const WIDGETS: u32 = WM_APP + 15; // one of the three below
pub const ADD: usize = 1; // opens the library
pub const REMOVE: usize = 2; // with the number of the widget, or 0 for all
pub const EXPOSED: usize = 3; // did Windows refuse to hide one with names?

const WITH_WINDOW: usize = 1;
const STAY: usize = 2;
const RUNS: usize = 3;

// Menu items. The window hears some of them too, see `ask`.
pub const LOOK: i32 = 100; // and the three after it
pub const HIDE: i32 = 110;
pub const STARTUP: i32 = 111;
const WINDOW: i32 = 112;
const END: i32 = 113;
pub const PROBLEM: i32 = 114; // these two are not in the menu: a choice did not work
pub const ENTRY: i32 = 115; // nor the startup entry
const KEEP: i32 = 116;
const HEAT: i32 = 117;
const MOTION: i32 = 118;
const MINUTES: i32 = 200; // a timer of so many minutes more than this

const TRIAL: usize = 1; // the timer for the end of a trial

struct App {
    settings: Settings,
    /// The command line started it for a trial, so it ends with the trial.
    guest: AtomicBool,
    /// Drift started it, so it ends with Drift. Not any more once the person opens it.
    tied: AtomicBool,
    window: AtomicIsize,
    /// Wakes the thread that looks after the island, with the seconds of a timer or 0.
    island: Mutex<Sender<usize>>,
    /// What the window should ask or tell, until it takes it. See `ask`.
    asks: AtomicUsize,
}

static APP: OnceLock<App> = OnceLock::new();

fn app() -> &'static App {
    APP.get().expect("set before the window exists")
}

/// What was chosen, for every window that shows or changes it.
pub fn settings() -> &'static Settings {
    &app().settings
}

/// Talks to the Drift Taskbar that runs. None when there is none, or when it does not listen.
pub fn send(message: u32, a: usize, b: isize, milliseconds: u32) -> Option<usize> {
    let (w, mut id, mut answer) = (taskbar_window(), 0, 0);
    unsafe {
        GetWindowThreadProcessId(w, &mut id);
        AllowSetForegroundWindow(id); // so its window can come to the front
        (SendMessageTimeoutW(w, message, a, b, SMTO_ABORTIFHUNG, milliseconds, &mut answer) != 0).then_some(answer)
    }
}

/// Ends the one that runs and waits until it is gone. One that does not listen is ended by force, and then its watchdog puts the taskbar back.
pub fn end_running() -> bool {
    let running = || unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(taskbar_window(), &mut id);
        id
    };
    let id = running();
    let heard = send(QUIT, 0, 0, 5_000).is_some();
    if alone(if heard { 40_000 } else { 5_000 }) {
        return true; // after 30 s its watchdog has ended one that hangs
    }
    if id == 0 || running() != id {
        return false; // another one has started since, and nobody asked for its end
    }
    unsafe { TerminateProcess(OpenProcess(PROCESS_TERMINATE, 0, id), 1) };
    alone(10_000)
}

/// 1.0.0 is 1_000_000.
fn version() -> usize {
    env!("CARGO_PKG_VERSION").split('.').fold(0, |n, part| n * 1000 + part.parse::<usize>().unwrap_or(0))
}

/// For the dock, which has no icon near the clock.
pub fn open_window() {
    post(SHOW);
}

fn post(message: u32) {
    unsafe { PostMessageW(app().window.load(SeqCst) as HWND, message, 0, 0) };
}

/// `drift` is the process that started this one, or 0 for the command line. `hidden` is for the start with the computer.
pub fn run(drift: Option<u32>, hidden: bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while !alone(100) {
        // An older one runs, for example the one that came with Drift. It ends the normal way, and this one takes its place.
        if send(VERSION, 0, 0, 5_000).is_some_and(|v| v < version()) && end_running() {
            break;
        }
        // It runs already. One that is just ending does not answer, and this one takes its place.
        let how = if drift.is_some() { RUNS } else if hidden { STAY } else { WITH_WINDOW };
        if send(OPEN, how, 0, 5_000) == Some(1) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
    }
    let Some(dir) = data_dir() else { return false };
    let _ = std::fs::create_dir_all(&dir);
    writable(&dir);
    crate::glass::grow::tidy();
    let Some(changes) = open() else { return false };
    let (chosen, asks) = Settings::open(dir.clone(), changes, || post(CHANGED));
    let (wake, woken) = channel();
    let ready = APP.set(App {
        settings: chosen,
        guest: AtomicBool::new(drift == Some(0)),
        tied: AtomicBool::new(drift.is_some()),
        window: Default::default(),
        island: Mutex::new(wake),
        asks: Default::default(),
    });
    unsafe {
        let (class, name) = (taskbar_class(), wide(NAME));
        let kind = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..zeroed() };
        RegisterClassW(&kind);
        // Never visible. Not a message-only window: those do not hear when Explorer restarts or the computer shuts down.
        let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), name.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), kind.hInstance, null());
        if ready.is_err() || w.is_null() {
            return false;
        }
        app().window.store(w as isize, SeqCst);
        drift_common::dark_menus(); // before the menu of the icon is ever made
        icon(NIM_ADD);
        thread::spawn(move || {
            let fine = engine(&settings().changes, asks);
            icon(NIM_DELETE);
            std::process::exit(!fine as i32);
        });
        thread::spawn(move || island::keep(&dir, woken));
        if let Some(id) = drift.filter(|id| *id != 0) {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id) as isize;
            thread::spawn(move || {
                WaitForSingleObject(process as _, INFINITE); // returns at once when Drift has ended already
                post(GONE);
            });
        } else if !hidden {
            post(SHOW);
        }
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    true
}

unsafe extern "system" fn on_message(w: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    static EXPLORER_STARTED: OnceLock<u32> = OnceLock::new();
    let explorer_started = *EXPLORER_STARTED.get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
    let Some(app) = APP.get() else { return DefWindowProcW(w, message, a, b) };
    match message {
        // From Drift, which has asked the person already.
        WM_COPYDATA => {
            let data = &*(b as *const COPYDATASTRUCT);
            if data.lpData.is_null() {
                return 0;
            }
            let fine = app.settings.request(std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize));
            return fine as LRESULT;
        }
        OPEN => {
            if !app.settings.works() {
                return 0;
            }
            if a != RUNS {
                app.tied.store(false, SeqCst);
                app.guest.store(false, SeqCst);
            }
            if a == WITH_WINDOW {
                post(SHOW); // a window inside this answer would keep the other program waiting
            }
            return 1;
        }
        VERSION => return version() as LRESULT,
        CHANGED => {
            look_again_at(app.settings.trial());
            island::look_again(); // the dock may have lost or got its clock
            post(IDLE);
        }
        SHOW => show(),
        STARTS => return app.settings.set_startup(a != 0).is_ok() as LRESULT,
        ISLAND => {
            glass::saved();
            if !island::look_again() {
                let _ = app.island.lock().unwrap().send(0);
            }
            return 1;
        }
        TIMER_ON => return timer(a) as LRESULT,
        ASKS => return app.asks.swap(0, SeqCst) as LRESULT,
        SIZE => return glass::size::last(),
        WIDGETS if a == EXPOSED => return glass::exposed() as LRESULT,
        WIDGETS if app.settings.current().look == "glass" && matches!(a, ADD | REMOVE) => {
            glass::widgets((a == REMOVE).then_some(b as u64));
            return 1;
        }
        PICK => pick(a as i32, b != 0),
        ICON => match b as u32 & 0xFFFF {
            WM_CONTEXTMENU => menu(w, a as i16 as i32, (a >> 16) as i16 as i32),
            event if event == NIN_SELECT || event == NIN_SELECT + 1 => show(), // the mouse, or Enter
            _ => {}
        },
        GONE if app.tied.load(SeqCst) => quit(),
        IDLE if app.tied.load(SeqCst) && app.settings.trial().is_none() && app.settings.current().plain() => quit(),
        WM_TIMER if a == TRIAL => {
            if !app.settings.time_up() {
                look_again_at(app.settings.trial());
            } else if app.guest.load(SeqCst) {
                quit();
            }
        }
        QUIT | WM_CLOSE => quit(),
        // The auto-hide setting would outlive a shutdown.
        WM_ENDSESSION if a != 0 => drop(app.settings.changes.close()),
        m if m == explorer_started => icon(NIM_ADD),
        _ => return DefWindowProcW(w, message, a, b),
    }
    0
}

fn quit() {
    icon(NIM_DELETE);
    island::close();
    settings().close();
}

fn look_again_at(time: Option<u64>) {
    let w = app().window.load(SeqCst) as HWND;
    match time {
        Some(at) => (unsafe { SetTimer(w, TRIAL, at.saturating_sub(now()).clamp(20, 0x7FFF_FFFF) as u32, None) }) as i32,
        None => unsafe { KillTimer(w, TRIAL) },
    };
}

/// False: the island is off.
pub fn timer(seconds: usize) -> bool {
    let wanted = drift_common::data_dir().is_some_and(|dir| saved_shows(&dir).on);
    if wanted && !island::timer(seconds) {
        let _ = app().island.lock().unwrap().send(seconds);
    }
    wanted
}

/// The time on the clock then.
pub fn clock(at: u64) -> String {
    let mut t: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let minutes = t.wHour as u64 * 60 + t.wMinute as u64 + (t.wSecond as u64 * 1000 + at.saturating_sub(now())) / 60_000;
    (t.wHour, t.wMinute) = ((minutes / 60 % 24) as u16, (minutes % 60) as u16);
    crate::signs::time(&t)
}

/// What the person chose in the menu.
fn pick(id: i32, on: bool) {
    let now = settings().current();
    match id {
        WINDOW => show(),
        END => quit(),
        _ if id > MINUTES => drop(timer((id - MINUTES) as usize * 60)),
        HIDE => choose(Wish { autohide: on, ..now }),
        HEAT => glass::show_heat(),
        MOTION => choose(Wish { motion: on, ..now }),
        STARTUP if settings().startup() => tell(settings().set_startup(false), ENTRY),
        STARTUP => ask(STARTUP),
        KEEP => {
            app().guest.store(false, SeqCst);
            tell(settings().keep(), PROBLEM);
        }
        _ => {
            if let Some(look) = LOOKS.get((id - LOOK) as usize) {
                choose(now.with(look));
            }
        }
    }
}

/// A change to Windows that is not there yet needs a yes, and only the window asks for that.
fn choose(new: Wish) {
    if missing(&settings().changes.on(), &new).is_empty() {
        return tell(settings().set(new, None), PROBLEM);
    }
    ask(if new.autohide == settings().current().autohide { look_button(&new) } else { HIDE });
}

fn tell(result: Res<()>, problem: i32) {
    if result.is_err() {
        ask(problem);
    }
}

/// Opens the window with this question or problem in it.
fn ask(id: i32) {
    app().asks.store(id as usize, SeqCst);
    unsafe { SetEvent(bell()) };
    show();
}

/// Rings when the menu has something for the window. The dock keeps it, so a window that is only opening hears it too.
pub fn bell() -> HANDLE {
    static BELL: OnceLock<isize> = OnceLock::new();
    let name = wide(if test_dir().is_some() { r"Local\Drift test taskbar bell" } else { r"Local\Drift taskbar bell" });
    *BELL.get_or_init(|| unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) } as isize) as HANDLE
}

/// Opens the window, or brings it to the front.
fn show() {
    app().tied.store(false, SeqCst); // who opens it wants to keep it
    app().guest.store(false, SeqCst);
    let window = std::env::current_exe().and_then(|exe| Command::new(exe).arg("--window").spawn());
    if let Ok(window) = window {
        unsafe { AllowSetForegroundWindow(window.id()) };
    }
}

fn look_button(wish: &Wish) -> i32 {
    LOOK + LOOKS.iter().position(|l| *l == wish.look).unwrap_or(0) as i32
}

unsafe fn menu(w: HWND, x: i32, y: i32) {
    let (m, wish) = (CreatePopupMenu(), settings().current());
    let add = |id: i32, text: &str, on: bool| AppendMenuW(m, MF_STRING | if on { MF_CHECKED } else { 0 }, id as usize, wide(text).as_ptr());
    let line = || AppendMenuW(m, MF_SEPARATOR, 0, null());
    add(WINDOW, "Drift Taskbar settings", false);
    SetMenuDefaultItem(m, WINDOW as u32, 0);
    if settings().trial().is_some() {
        add(KEEP, "Keep this look", false);
    }
    // The way to the panel for the keyboard. The number stands here too, because a screen reader says a menu by itself.
    let heat = heat::last().filter(|_| wish.look == "glass");
    if let Some((heat, (number, sign, _))) = heat.and_then(|h| h.chip().map(|chip| (h, chip))) {
        let what = if heat.told() { "temperatures" } else { "how busy it is" }; // also when only the processor's is missing
        add(HEAT, &format!("Show {what} (processor {number}{})", if sign == '%' { "%" } else { " °C" }), false);
    }
    line();
    for (id, name) in (LOOK..).zip(["Standard", "Rounded", "Split", "Glass"]) {
        add(id, name, id == look_button(&wish));
    }
    line();
    if wish.look != "glass" {
        add(HIDE, "Hide until you point at the edge", wish.autohide);
    } else if wish.motion {
        add(MOTION, "Always animate", true); // only for who has it on from before
    }
    add(STARTUP, "Start with Windows", settings().startup());
    line();
    if drift_common::data_dir().is_some_and(|dir| saved_shows(&dir).on) {
        let times = CreatePopupMenu();
        for minutes in [5, 10, 15, 25, 45, 60] {
            AppendMenuW(times, MF_STRING, (MINUTES + minutes) as usize, wide(&format!("{minutes} minutes")).as_ptr());
        }
        AppendMenuW(m, MF_POPUP, times as usize, wide("Start a timer").as_ptr()); // goes with the menu
        line();
    }
    add(END, "Quit Drift Taskbar", false);
    SetForegroundWindow(w); // or the menu stays when the person clicks somewhere else
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, w, null());
    DestroyMenu(m);
    pick(id, if id == MOTION { !wish.motion } else { !wish.autohide });
}

/// Loaded once for each size: Windows makes a new one every time, and nobody would free it.
fn picture(size: _LI_METRIC) -> HICON {
    static FOUND: [OnceLock<isize>; 2] = [OnceLock::new(), OnceLock::new()];
    *FOUND[size as usize].get_or_init(|| {
        let mut found = null_mut();
        unsafe { LoadIconMetric(GetModuleHandleW(null()), IDI_APPLICATION, size, &mut found) };
        found as isize
    }) as HICON
}

fn icon(message: NOTIFY_ICON_MESSAGE) {
    unsafe {
        let mut d: NOTIFYICONDATAW = zeroed();
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = app().window.load(SeqCst) as HWND;
        d.uID = 1;
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = ICON;
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        for (to, from) in d.szTip.iter_mut().zip(wide(NAME)) {
            *to = from;
        }
        if message == NIM_ADD {
            d.hIcon = picture(LIM_SMALL);
        }
        Shell_NotifyIconW(message, &d);
        if message == NIM_ADD {
            Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
    }
}

/// Opens a page of the Windows settings, for example "ms-settings:notifications".
pub fn windows_page(page: &'static str) {
    unsafe { ShellExecuteW(null_mut(), null(), wide(page).as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

/// Written new each time, so it is there wherever this program lies, and it fits to this version.
pub fn recovery() {
    let file = std::env::temp_dir().join("Drift Taskbar, recovery steps.txt");
    let _ = std::fs::write(&file, include_str!("../installer/recovery.txt"));
    unsafe { ShellExecuteW(null_mut(), null(), wide(&file.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_program_is_known_by_its_number() {
        assert!(version() >= 1_000_000, "and those from before 1.0.0 answer 0");
    }

    #[test]
    fn the_program_has_its_own_icon() {
        // Without one Windows shows an empty place near the clock, and no error.
        assert!(!picture(LIM_SMALL).is_null() && !picture(LIM_LARGE).is_null());
    }
}
