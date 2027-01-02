//! Drift Taskbar: the looks and auto-hide of the Windows taskbar, or a dock of its own instead of it (glass.rs). An app of its own, for Windows only.
//! A second process of this program, the watchdog, puts the taskbar back when this one dies or hangs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod apps;
mod desk;
mod draw;
mod glass;
mod heat;
mod island;
mod link;
mod look;
mod news;
mod settings;
mod signs;
mod taskbar;
mod tray;
mod window;
mod widgets;

use drift_common::{
    changes::{wide, Changes, What, ALL},
    data_dir, test_dir,
};
use std::{
    io::{Read, Write},
    path::Path,
    process::{ChildStdin, Command, Stdio},
    ptr::null,
    sync::mpsc::{channel, Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0},
    System::{
        Console::{AttachConsole, ATTACH_PARENT_PROCESS},
        Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS},
        LibraryLoader::{
            GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        },
        Threading::{CreateMutexW, GetCurrentProcess, OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_TERMINATE},
    },
    UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
};

/// So long the program may say nothing. While Explorer hangs too it only waits for that, and gets four times as long.
const HUNG: Duration = Duration::from_secs(30);

const HELP: &str = concat!(
    "Drift Taskbar ",
    env!("CARGO_PKG_VERSION"),
    "

drift-taskbar            Opens the window.
drift-taskbar --hidden   Starts without the window, as with the computer.
drift-taskbar --quit     Ends Drift Taskbar. The Windows taskbar is normal again.
drift-taskbar --undo     Puts everything back that Drift Taskbar changed in Windows:
                         ends it, shows the normal taskbar, gives your own setting
                         for hiding and size back, removes the startup entry, and
                         sets the look to Standard. Your other choices stay.

--quit and --undo end with 0 when the taskbar is normal, and with 1 when it is not.
Then see Recovery steps.txt in the folder of the program.
"
);

/// If a change belongs to another look than the one that was chosen.
fn goes_back(what: What, wish: &drift_common::Wish, cut: bool) -> bool {
    let glass = wish.look == "glass";
    match what {
        What::Taskbar => !cut,
        What::AutoHide => glass || !wish.autohide,
        What::Glass => !glass,
        What::Size => glass || !wish.small,
        What::Startup => false,
    }
}

/// One at a time: two would overwrite each other's list. Windows frees this however the program ends.
fn alone(milliseconds: u32) -> bool {
    let name = wide(if test_dir().is_some() { r"Local\Drift test taskbar" } else { r"Local\Drift taskbar" });
    unsafe { matches!(WaitForSingleObject(CreateMutexW(null(), 0, name.as_ptr()), milliseconds), WAIT_OBJECT_0 | WAIT_ABANDONED) }
}

fn open() -> Option<Changes> {
    Some(Changes::open(data_dir()?.join("taskbar-changes.json"), test_dir().is_some(), &ALL, "Drift Taskbar", taskbar::clear))
}

fn undo(which: impl Fn(What) -> bool) -> bool {
    let normal = taskbar::clear(); // even if the list is lost
    glass::grow::tidy();
    open().is_some_and(|c| c.undo(which).is_ok()) && normal
}

/// Waits until the taskbar program ends. True when it is still there but silent for too long. That is three waits in a row, because the one
/// that was on while the computer slept is over at once afterwards, before the program had time to say anything.
fn hangs(beats: &Receiver<()>, limit: Duration, explorer_hangs: impl Fn() -> bool) -> bool {
    let mut silent = 0;
    loop {
        match beats.recv_timeout(limit / 3) {
            Ok(()) => silent = 0,
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => silent += 1,
        }
        if silent >= 12 || silent >= 3 && !explorer_hangs() {
            return true;
        }
    }
}

/// 0: it is gone already.
unsafe fn open_process(rights: u32, id: u32) -> isize {
    OpenProcess(rights, 0, id) as isize
}

/// Starts the watchdog. It is not a child of this program: Task Manager ends a program together with its children, and then nobody would be
/// left to put the taskbar back. So another one starts it and ends right away.
/// The installer puts a copy of this program with another name beside it: who ends everything called drift-taskbar.exe leaves the watchdog there.
fn guard() -> std::io::Result<ChildStdin> {
    let start = |exe: &Path| {
        let quiet = Stdio::null;
        Command::new(exe).args(["--guard", &std::process::id().to_string()]).stdin(Stdio::piped()).stdout(quiet()).stderr(quiet()).spawn()
    };
    let own = std::env::current_exe()?;
    let mut between = start(&own.with_file_name("drift-taskbar-guard.exe")).or_else(|_| start(&own))?;
    let pipe = between.stdin.take();
    let started = between.wait()?.success();
    pipe.filter(|_| started).ok_or_else(|| std::io::ErrorKind::Other.into())
}

fn watchdog(id: u32) -> bool {
    let program = unsafe { OpenProcess(PROCESS_TERMINATE, 0, id) };
    let (tell, beats) = channel();
    thread::spawn(move || while std::io::stdin().read(&mut [0]).is_ok_and(|n| n > 0) && tell.send(()).is_ok() {});
    if hangs(&beats, HUNG, taskbar::explorer_hangs) {
        unsafe { TerminateProcess(program, 1) };
    }
    // When another one has started already, that one has the list and puts everything back.
    !alone(2_000) || (0..600).any(|turn| {
        thread::sleep(Duration::from_secs((turn > 0) as u64)); // Explorer can be away, also for some minutes, and nobody else comes after this
        let normal = undo(What::temporary);
        drift_island::tidy(); // Task Manager ends the island together with the dock, and a microphone that it turned off would stay off
        normal
    })
}

/// Makes the changes and keeps them, and answers every wish. Ends when no more can come, or when the
/// watchdog is gone. True when everything is back to normal.
fn engine(changes: &Changes, asks: Receiver<settings::Ask>) -> bool {
    let Ok(mut guard) = guard() else { return false };
    let Ok((mut wish, answer)) = asks.recv() else { return true };
    let mut answer = Some(answer);
    let mut finder = taskbar::Finder::new();
    let mut dock: Option<glass::Glass> = None;
    let mut hides = None;
    let (mut screens, mut watch) = (taskbar::screens(), 0);
    loop {
        if guard.write_all(b".").is_err() {
            drop(dock);
            let _ = changes.close(); // no taskbar changes without a watchdog
            return false;
        }
        changes.keep();
        let glass = wish.look == "glass";
        let cut = !glass && wish.look != "standard";
        if !glass {
            dock = None;
        }
        let mut ready = Ok(());
        if glass && dock.is_none() {
            dock = glass::Glass::new(); // takes half a second, and until it is drawn everything stays as it was
            if dock.is_none() {
                ready = Err("The dock could not start, so nothing changed. Restart the computer, then choose Glass again.".into());
            }
        }
        // What belongs to another look goes back first. So the original that is saved next is always the person's own setting.
        ready = ready.and_then(|_| {
            changes.undo(|w| goes_back(w, &wish, cut))
        });
        if cut {
            ready = ready.and_then(|_| changes.make(What::Taskbar, || Ok(())));
        }
        // Only once, so a change in Windows' own settings stays.
        if wish.small && !glass && !changes.has(What::Size) {
            ready = ready.and_then(|_| changes.set_small());
        }
        let look = if cut && ready.is_ok() { wish.look.as_str() } else { "standard" };
        // Only once per wish, so a change in Windows' own settings stays. And when Explorer made a new taskbar: that one only knows what the old one wrote
        // down in time.
        let bars = if glass || wish.autohide { taskbar::all() } else { vec![] };
        let now = (glass, wish.autohide, bars.first().copied());
        // After a screen came or went, Explorer needs some time for its taskbars, and it can forget that it hides them. 50 turns are 10 seconds.
        let there = taskbar::screens();
        watch = if there == screens { watch - (watch > 0) as i32 } else { 50 };
        screens = there;
        if watch > 0 {
            finder.wake();
            if !bars.is_empty() && !drift_common::changes::hides() {
                hides = None;
            }
        }
        let hiding = match () {
            _ if ready.is_err() || hides == Some(now) => Ok(()),
            _ if glass => changes.set_glass(),
            _ => changes.set_autohide(wish.autohide),
        };
        // After a failure nothing counts as done, so the way back to the look before does all of it again.
        hides = (ready.is_ok() && hiding.is_ok()).then_some(now);
        if glass && hiding.is_err() {
            dock = None; // the taskbar is still there
        }
        if let Some(answer) = answer.take() {
            let _ = answer.send(ready.and(hiding).err());
        }
        if glass {
            finder.rest();
        } else {
            finder.apply(look, wish.autohide);
        }
        if let Some(dock) = &mut dock {
            dock.wish(wish.motion, wish.parts);
            dock.work(changes, &bars, Duration::from_millis(200));
        }
        // The same 200 ms, in small steps while the bar can slide. A normal taskbar needs no looking after.
        let (steps, pause) = match () {
            _ if dock.is_some() => (1, 0),
            _ if glass || wish.plain() => (1, 5_000),
            _ if wish.autohide => (5, 40),
            _ => (1, 200),
        };
        for _ in 0..steps {
            match asks.recv_timeout(Duration::from_millis(pause)) {
                Ok((new, to)) => {
                    (wish, answer) = (new, Some(to));
                    break;
                }
                Err(RecvTimeoutError::Timeout) => finder.slide(),
                Err(RecvTimeoutError::Disconnected) => {
                    drop(dock);
                    return changes.close().is_ok();
                }
            }
        }
    }
}

/// After a crash Windows holds a program for some seconds and sends a report about it. Until that is over the watchdog cannot put the
/// taskbar back, and nothing may leave this PC. So it ends at once, and what happened stays in a file beside the settings.
fn end_at_once_after_a_crash() {
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
    std::panic::set_hook(Box::new(|why| end(&why.to_string())));
}

unsafe extern "system" fn crashed(about: *const EXCEPTION_POINTERS) -> i32 {
    let (what, mut module, mut name) = (&*(*about).ExceptionRecord, std::ptr::null_mut(), [0u16; 260]);
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let n = match GetModuleHandleExW(how, what.ExceptionAddress as _, &mut module) {
        0 => 0, // it jumped to nowhere
        _ => GetModuleFileNameW(module, name.as_mut_ptr(), 260) as usize,
    };
    let place = what.ExceptionAddress as usize - module as usize; // the same after a restart of Windows, the address is not
    end(&format!("{:#x} at {} + {place:#x}", what.ExceptionCode, String::from_utf16_lossy(&name[..n])))
}

fn end(why: &str) -> ! {
    if let Some(dir) = data_dir() {
        let _ = std::fs::write(dir.join("taskbar-crash.txt"), format!("Drift Taskbar {}: {why}\r\n", env!("CARGO_PKG_VERSION")));
    }
    unsafe { TerminateProcess(GetCurrentProcess(), 1) };
    std::process::abort()
}

fn main() {
    end_at_once_after_a_crash();
    // The taskbar is measured in real pixels.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let flag = std::env::args().nth(1).unwrap_or_default();
    let id = std::env::args().nth(2).and_then(|id| id.parse().ok());
    let fine = match (flag.as_str(), id) {
        ("--watchdog", Some(id)) => watchdog(id),
        ("--guard", Some(id)) => {
            std::env::current_exe().and_then(|exe| Command::new(exe).args(["--watchdog", &id.to_string()]).spawn()).is_ok()
        }
        // Puts back what one that was stopped by force left behind. One that runs looks after that itself.
        ("--tidy", _) => !alone(10_000) || {
            drift_island::tidy();
            undo(What::temporary)
        },
        // The last part is for one that was ended by force together with its watchdog.
        ("--quit", _) => app::end_running() && {
            glass::grow::tidy();
            open().is_some_and(|c| c.undo(What::temporary).is_ok())
        },
        // For uninstalling: also the startup entry, and a later start stays normal.
        ("--undo", _) => {
            let gone = app::end_running();
            drift_island::tidy(); // a microphone that the island turned off
            if let Some(dir) = data_dir() {
                settings::writable(&dir);
                settings::stay_normal(&dir);
            }
            undo(|_| true) && gone
        }
        // For uninstalling, when the person wants the choices gone too: the links of the calendars are not in a file.
        ("--forget", _) => drift_island::calendars().iter().all(|name| drift_island::remove_calendar(name).is_ok()),
        ("--help" | "-h" | "/?", _) => {
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }; // this program has no window for text of its own
            println!("{HELP}");
            true
        }
        ("--window", _) => link::open(),
        ("--island", Some(id)) => island::run(id),
        ("--with", Some(id)) => app::run(Some(id), true),
        _ => app::run(None, flag == "--hidden"),
    };
    std::process::exit(!fine as i32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_knows_ended_from_hung() {
        let limit = Duration::from_millis(300);
        let (tell, beats) = channel();
        thread::spawn(move || {
            for _ in 0..8 {
                tell.send(()).unwrap(); // together longer than the limit
                thread::sleep(Duration::from_millis(60));
            }
        });
        assert!(!hangs(&beats, limit, || false), "ended");
        let (_still_open, beats) = channel();
        assert!(hangs(&beats, limit, || false), "silent");
    }

    #[test]
    fn the_size_of_the_taskbar_goes_back_with_glass_and_with_normal_and_stays_in_the_other_looks() {
        for look in ["standard", "rounded", "dock", "glass"] {
            for small in [true, false] {
                let wish = drift_common::Wish { small, ..drift_common::Wish::default().with(look) };
                assert_eq!(goes_back(What::Size, &wish, false), look == "glass" || !small, "{look}, small {small}");
            }
        }
    }

    #[test]
    fn the_watchdog_waits_longer_while_explorer_hangs_too() {
        let (limit, since) = (Duration::from_millis(90), std::time::Instant::now());
        let (_still_open, beats) = channel();
        assert!(hangs(&beats, limit, || true), "but not for ever, because Explorer could be waiting for this program");
        assert!(since.elapsed() >= limit * 4 - Duration::from_millis(5));
        let (_still_open, beats) = channel();
        let since = std::time::Instant::now();
        assert!(hangs(&beats, limit, || since.elapsed() < limit * 2), "Explorer works again, and this program still says nothing");
        assert!(since.elapsed() < limit * 4);
    }

    #[test]
    fn a_crash_ends_at_once_and_says_where() {
        if let Some(how) = std::env::var_os("DRIFT_CRASH") {
            end_at_once_after_a_crash();
            if how == "panic" {
                panic!("on purpose");
            }
            unsafe { std::ptr::read_volatile(2 as *const u16) }; // nothing is there
        }
        for (how, says) in [("panic", "on purpose"), ("address", "0xc0000005 at ")] {
            let dir = std::env::temp_dir().join(format!("drift-crash-{how}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let since = std::time::Instant::now();
            let mut again = Command::new(std::env::current_exe().unwrap());
            again.args(["--exact", "tests::a_crash_ends_at_once_and_says_where"]).env("DRIFT_CRASH", how).env("DRIFT_DATA", &dir);
            let (code, time) = (again.output().unwrap().status.code(), since.elapsed());
            let note = std::fs::read_to_string(dir.join("taskbar-crash.txt")).unwrap_or_default();
            std::fs::remove_dir_all(&dir).unwrap();
            println!("{how}: code {code:?} after {time:?}: {note}");
            assert!(code == Some(1) && time < Duration::from_secs(2) && note.contains(says), "{how}: code {code:?} after {time:?}: {note}");
        }
    }
}
