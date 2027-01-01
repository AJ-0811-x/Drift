//! The background program from its start to its end: only one of them at a time, the icon near the clock with its menu, and the window.
use crate::{
    app::{self, lock, App, Walls, World},
    commands::{self, Names},
    invented::Invented,
    pipe::{self, Pipe},
    sources::COMMONS,
    talk::Res,
};
use drift_common::{dark_menus, data_dir, test_dir};
use drift_engine::Engine;
use std::{
    env,
    process::{Child, Command, Stdio},
    sync::{
        mpsc::{channel, RecvTimeoutError::Timeout},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
        System::{
            Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
            LibraryLoader::GetModuleHandleW,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Threading::{CreateEventW, GetCurrentProcess, TerminateProcess, WaitForMultipleObjects, INFINITE},
        },
        UI::{
            Controls::{LoadIconMetric, LIM_SMALL},
            Shell::{
                ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW,
                NOTIFYICON_VERSION_4,
            },
            WindowsAndMessaging::*,
        },
    },
};

// What the hidden window understands.
const ICON: u32 = WM_APP + 1; // the mouse or a key on the icon
const OPEN: u32 = WM_APP + 2; // from a second start
const QUIT: u32 = WM_APP + 3;

/// A window that says nothing for so long has a fault. Until then more clicks start no second one.
const SLOW: Duration = Duration::from_secs(15);

struct Tray {
    app: Arc<App>,
    names: Names,
    /// Explorer says this when it starts again, and then it has forgotten all icons.
    explorer_started: u32,
    window: Mutex<Option<(Child, Instant)>>,
}

static TRAY: OnceLock<Tray> = OnceLock::new();

/// `hidden`: started with Windows, so nobody waits for a window or a message.
pub fn run(hidden: bool) -> i32 {
    let failed = |text: &str| {
        if !hidden {
            message(text);
        }
        1
    };
    let Some(dir) = data_dir() else { return failed("Windows did not say where Drift's folder is. Restart the computer, then try again.") };
    let names = Names::of(&dir);
    let pipe = match alone(&names, hidden) {
        Ok(Some(pipe)) => pipe,
        Ok(None) => return 0,
        Err(text) => return failed(&text),
    };
    let event = |name: &str, stays: bool| unsafe { CreateEventW(None, stays, false, &HSTRING::from(name)) };
    let (Ok(quit), Ok(open)) = (event(&names.quit, true), event(&names.open, false)) else { return failed("Windows did not let Drift start. Restart the computer, then try again.") };
    let ask_to_quit = {
        let quit = names.quit.clone();
        Box::new(move || {
            commands::signal(&quit);
        })
    };
    // For tests beside other work: nothing of it is on the real screen.
    let unseen = test_dir().is_some() && env::var_os("DRIFT_NO_SCREEN").is_some();
    let world = if unseen { Invented::new().world(COMMONS, ask_to_quit) } else { real(ask_to_quit) };
    let app = match App::new(dir.clone(), world, commands::changes(&dir), names.keys.clone()) {
        Ok(app) => app,
        Err(text) => return failed(&text),
    };
    let (watching, serving, name) = (app.clone(), app.clone(), names.pipe.clone());
    let watch = thread::spawn(move || watching.watch());
    thread::spawn(move || pipe::serve(pipe, name, serving));
    unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        let explorer_started = RegisterWindowMessageW(w!("TaskbarCreated"));
        let tray = TRAY.get_or_init(|| Tray { app, names, explorer_started, window: Default::default() });
        let kind = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: w!("Drift background"), ..Default::default() };
        RegisterClassW(&kind);
        // Never visible. Not a message-only window: those do not hear when Explorer starts again or the computer shuts down.
        if let Ok(w) = CreateWindowExW(WS_EX_TOOLWINDOW, kind.lpszClassName, w!("Drift"), WS_POPUP, 0, 0, 0, 0, None, None, Some(me.into()), None) {
            if !unseen {
                show_icon(w);
            }
            let (w, events) = (w.0 as isize, [quit.0 as isize, open.0 as isize]);
            thread::spawn(move || {
                let (w, events) = (HWND(w as _), events.map(|e| windows::Win32::Foundation::HANDLE(e as _)));
                while WaitForMultipleObjects(&events, false, INFINITE) != WAIT_OBJECT_0 {
                    let _ = PostMessageW(Some(w), OPEN, WPARAM(0), LPARAM(0));
                }
                let _ = PostMessageW(Some(w), QUIT, WPARAM(0), LPARAM(0));
            });
            if !hidden {
                tray.open();
            }
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(HWND(w as _)));
        }
        commands::signal(&tray.names.quit); // so a Drift that is opened now waits for the end of this one
        // Whatever hangs from here on, like the driver of the graphics card: the program ends.
        let (done, wait) = channel::<()>();
        thread::spawn(move || if wait.recv_timeout(Duration::from_secs(30)) == Err(Timeout) { let _ = TerminateProcess(GetCurrentProcess(), 4); });
        let result = tray.app.end(watch);
        drop(done);
        tray.close();
        if let Err(text) = result {
            message(&text);
        }
    }
    0
}

/// Only one Drift can have the pipe. None: another one runs, and it shows its window now.
fn alone(names: &Names, hidden: bool) -> Res<Option<Pipe>> {
    let end = Instant::now() + Duration::from_secs(40);
    while Instant::now() < end {
        if let Some(pipe) = pipe::take_name(&names.pipe) {
            // One from before 1.0.0 has no pipe. It ends first, or two would write into the same library.
            return if commands::quit_old(names) { Ok(Some(pipe)) } else { Err("An older Drift is still running. End it in Task Manager, then open Drift again.".into()) };
        }
        // One that is just ending, as after an update, makes room for this one.
        if commands::ending(names) == Some(false) {
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            if hidden || commands::signal(&names.open) {
                return Ok(None);
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("Drift is still closing. Try again in a moment.".into())
}

fn real(quit: Box<dyn Fn() + Send + Sync>) -> World {
    World {
        screens: Box::new(drift_engine::screens),
        covered: Box::new(drift_engine::covered),
        battery: Box::new(|| {
            let mut now = SYSTEM_POWER_STATUS::default();
            unsafe { GetSystemPowerStatus(&mut now) }.is_ok() && now.ACLineStatus == 0
        }),
        start: Box::new(|tell| {
            let engine = Engine::start(tell)?;
            Ok(Box::new(move |walls| engine.set(walls)) as Walls)
        }),
        still: Box::new(drift_engine::still),
        ridgeline: Box::new(drift_engine::ridgeline),
        lock: lock::Hand::real(),
        open: Box::new(open_outside),
        quit,
        commons: COMMONS.into(),
    }
}

/// A page in the browser, or a file in the program that belongs to it.
fn open_outside(what: &str) -> Res<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let done = ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL);
        if done.0 as usize > 32 { Ok(()) } else { Err("Windows could not open this. Check that a browser is installed.".into()) }
    }
}

pub fn message(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Drift"), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND) };
}

impl Tray {
    /// Many quick clicks still give one window.
    fn open(&self) {
        let mut window = self.window.lock().unwrap();
        if let Some((child, since)) = &mut *window {
            if child.try_wait().is_ok_and(|end| end.is_none()) {
                let _ = unsafe { AllowSetForegroundWindow(child.id()) };
                if self.app.show_window(child.id()) || since.elapsed() < SLOW {
                    let old = child.id();
                    thread::spawn(move || open_if_closed(old));
                    return;
                }
                let _ = child.kill();
            }
        }
        let quiet = Stdio::null;
        let new = env::current_exe().and_then(|exe| Command::new(exe).arg("--window").stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn());
        match new {
            Ok(child) => {
                let _ = unsafe { AllowSetForegroundWindow(child.id()) };
                *window = Some((child, Instant::now()));
            }
            Err(e) => app::log(&self.app.dir, &format!("The window did not start: {e}")),
        }
    }

    /// The window has been told already. An installer can only replace the program when this process is gone too.
    fn close(&self) {
        let Some((mut child, _)) = self.window.lock().unwrap().take() else { return };
        let end = Instant::now() + Duration::from_secs(3);
        while child.try_wait().is_ok_and(|code| code.is_none()) {
            if Instant::now() > end {
                let _ = child.kill();
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    unsafe fn menu(&self, w: HWND, x: i32, y: i32) {
        let Ok(m) = CreatePopupMenu() else { return };
        dark_menus();
        let texts = [
            "Open Drift",
            if self.app.paused() { "Resume" } else { "Pause" },
            "Next wallpaper",
            if self.app.widgets_hidden() { "Show widgets" } else { "Hide widgets" },
            "",
            "Quit Drift",
        ];
        for (n, text) in texts.iter().enumerate() {
            let _ = AppendMenuW(m, if text.is_empty() { MF_SEPARATOR } else { MF_STRING }, n + 1, &HSTRING::from(*text));
        }
        let _ = SetMenuDefaultItem(m, 1, 0);
        let _ = SetForegroundWindow(w); // or the menu stays when the person clicks somewhere else
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, w, None);
        let _ = DestroyMenu(m);
        match id.0 {
            1 => self.open(),
            2 => drop(self.app.pause(!self.app.paused())),
            3 => self.app.next(),
            4 => self.app.hide_widgets(!self.app.widgets_hidden()),
            6 => {
                commands::signal(&self.names.quit);
            }
            _ => {}
        }
    }
}

/// The window was asked to come to the front, but maybe it was closing at that very moment. Then the click was for a new one.
fn open_if_closed(old: u32) {
    thread::sleep(Duration::from_millis(400));
    let Some(tray) = TRAY.get() else { return };
    let closed = tray.window.lock().unwrap().as_mut().is_some_and(|(child, _)| child.id() == old && child.try_wait().is_ok_and(|end| end.is_some()));
    if closed && commands::ending(&tray.names) == Some(false) {
        tray.open();
    }
}

unsafe extern "system" fn on_message(w: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let Some(tray) = TRAY.get() else { return DefWindowProcW(w, message, a, b) };
    match message {
        ICON => match b.0 as u32 & 0xFFFF {
            WM_CONTEXTMENU => tray.menu(w, a.0 as i16 as i32, (a.0 >> 16) as i16 as i32),
            event if event == NIN_SELECT || event == NIN_SELECT + 1 => tray.open(), // the mouse, or Enter
            _ => {}
        },
        OPEN => tray.open(),
        QUIT | WM_CLOSE => PostQuitMessage(0),
        WM_ENDSESSION if a.0 != 0 => tray.app.no_crash(),
        WM_TIMER => show_icon(w),
        m if m == tray.explorer_started => show_icon(w),
        _ => return DefWindowProcW(w, message, a, b),
    }
    LRESULT(0)
}

unsafe fn icon(w: HWND) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: w, uID: 1, uCallbackMessage: ICON, ..Default::default() };
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    d.szTip[..5].copy_from_slice(&"Drift".encode_utf16().collect::<Vec<_>>());
    d
}

unsafe fn show_icon(w: HWND) {
    static PICTURE: OnceLock<isize> = OnceLock::new(); // Windows makes a new one every time, and nobody would free it
    let picture = *PICTURE.get_or_init(|| GetModuleHandleW(None).and_then(|me| LoadIconMetric(Some(me.into()), PCWSTR(1 as _), LIM_SMALL)).map_or(0, |i| i.0 as isize));
    let d = NOTIFYICONDATAW { hIcon: HICON(picture as _), ..icon(w) };
    let _ = KillTimer(Some(w), 1);
    // It can be there already: Windows says "TaskbarCreated" also when only the scale of the main screen changes.
    if Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() || Shell_NotifyIconW(NIM_ADD, &d).as_bool() {
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
    } else {
        SetTimer(Some(w), 1, 5_000, None); // Explorer is not there yet, or too busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::core::BOOL;

    /// Runs as a program of its own for the next test, in a folder of its own and without the screen.
    #[test]
    #[ignore]
    fn a_whole_drift() {
        if test_dir().is_some() && env::var_os("DRIFT_NO_SCREEN").is_some() {
            run(true);
        }
    }

    #[test]
    fn the_end_of_windows_is_no_crash() {
        struct Ends(Child);
        impl Drop for Ends {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let dir = env::temp_dir().join(format!("drift-end-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("videos")).unwrap();
        fs::write(dir.join("videos").join("a.mp4"), b"\0\0\0\x20ftypisom and more").unwrap();
        fs::write(dir.join("library.json"), r#"{"items":[{"id":"a","ext":"mp4","url":"https://upload.wikimedia.org/a.mp4"}],"history":[],"current":"a"}"#).unwrap();
        let mut drift = Command::new(env::current_exe().unwrap());
        drift.args(["tray::tests::a_whole_drift", "--exact", "--ignored"]).env("DRIFT_DATA", &dir).env("DRIFT_NO_SCREEN", "1").stdout(Stdio::null());
        let drift = Ends(drift.spawn().unwrap());
        let (new, end) = (dir.join("starting.json"), Instant::now() + Duration::from_secs(20));
        while !new.exists() {
            assert!(Instant::now() < end, "the wallpaper did not start");
            thread::sleep(Duration::from_millis(50));
        }
        // The note is written a moment before the window is there that hears of the end.
        unsafe extern "system" fn other(w: HWND, id: LPARAM) -> BOOL {
            let (mut of, mut class) = (0, [0; 32]);
            GetWindowThreadProcessId(w, Some(&mut of));
            let n = GetClassNameW(w, &mut class) as usize;
            (of != id.0 as u32 || String::from_utf16_lossy(&class[..n]) != "Drift background").into()
        }
        while unsafe { EnumWindows(Some(other), LPARAM(drift.0.id() as isize)) }.is_ok() {
            assert!(Instant::now() < end, "no window hears that Windows ends");
            thread::sleep(Duration::from_millis(20));
        }
        // Windows tells every hidden window that it ends, and then ends the program.
        unsafe extern "system" fn tell(w: HWND, id: LPARAM) -> BOOL {
            let mut of = 0;
            GetWindowThreadProcessId(w, Some(&mut of));
            if of == id.0 as u32 {
                SendMessageTimeoutW(w, WM_ENDSESSION, WPARAM(1), LPARAM(0), SMTO_NORMAL, 5_000, None);
            }
            true.into()
        }
        unsafe { EnumWindows(Some(tell), LPARAM(drift.0.id() as isize)).unwrap() };
        drop(drift);
        assert!(!new.exists(), "twice, and Drift would leave this wallpaper out");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_program_has_its_own_icon() {
        // Without one Windows shows an empty place near the clock, and no error.
        let found = unsafe { GetModuleHandleW(None).and_then(|me| LoadIconMetric(Some(me.into()), PCWSTR(1 as _), LIM_SMALL)) };
        assert!(found.is_ok_and(|i| !i.is_invalid()));
    }
}
