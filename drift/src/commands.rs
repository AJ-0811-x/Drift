//! Drift without a window: for the installer, the uninstaller, recovery and tests. Only text and an exit code. Also how one start of the
//! program talks to the other one that runs already.
use crate::{
    app,
    pipe,
    talk::{Ask, Res, Tell},
};
use drift_common::{
    changes::{self, Changes, What},
    data_dir, test_dir,
};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Owned, HSTRING},
    Win32::{
        Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0},
        System::{
            Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            Threading::{OpenEventW, OpenProcess, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, PROCESS_SYNCHRONIZE, SYNCHRONIZATION_SYNCHRONIZE},
        },
    },
};

const HELP: &str = "Drift without a window. 0 is done, 1 is a problem, 2 is a wrong command.
  drift-wallpaper.exe status      how things are now, as JSON
  drift-wallpaper.exe dry-run     every change that Drift can make to Windows, as JSON. Changes nothing
  drift-wallpaper.exe undo        Drift no longer starts with Windows. It goes on until you quit it
  drift-wallpaper.exe rollback    undoes everything in Windows and closes Drift. Library, videos and keys stay
  drift-wallpaper.exe quit        closes Drift";

/// What only one Drift can have in Windows. Every test profile has its own.
pub struct Names {
    /// An event that exists as long as Drift runs. Setting it asks Drift to quit. Drift 0.4.0 has the same one.
    pub quit: String,
    /// Setting this one opens the window.
    pub open: String,
    pub pipe: String,
    /// In Windows' password store.
    pub keys: String,
}

impl Names {
    pub fn of(dir: &Path) -> Names {
        let pipe = pipe::name(dir);
        let test = if test_dir().is_some() { format!(" test {}", pipe.rsplit('-').next().unwrap_or_default()) } else { String::new() };
        Names { quit: format!(r"Local\Drift{test} runs"), open: format!(r"Local\Drift{test} opens"), keys: format!("Drift{test}"), pipe }
    }
}

/// Everything Drift changes in Windows goes through this, so that it can be undone.
pub fn changes(dir: &Path) -> Changes {
    Changes::open(dir.join("changes.json"), test_dir().is_some(), &[What::Startup], "Drift", || true)
}

/// False: there is no such event, so no Drift runs.
pub fn signal(event: &str) -> bool {
    unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(event)).is_ok_and(|e| SetEvent(*Owned::new(e)).is_ok()) }
}

/// None: no Drift runs. True: it has been asked to quit.
pub fn ending(names: &Names) -> Option<bool> {
    let event = unsafe { Owned::new(OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(&names.quit)).ok()?) };
    Some(gone(*event, 0))
}

fn gone(what: HANDLE, milliseconds: u32) -> bool {
    unsafe { WaitForSingleObject(what, milliseconds) == WAIT_OBJECT_0 }
}

/// Asks the Drift that runs to quit and waits until it is gone, and nothing uses its program any more. False: it is still there after 40 seconds.
pub fn quit(names: &Names) -> bool {
    let process = pipe::server(&names.pipe).and_then(|id| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, id).ok().map(|p| Owned::new(p)) });
    let Some(process) = process else { return quit_old(names) };
    let end = Instant::now() + Duration::from_secs(40);
    while Instant::now() < end {
        signal(&names.quit); // again and again: it can be one that has just started and does not listen yet
        if gone(*process, 250) {
            return true;
        }
    }
    false
}

/// The same for a Drift from before 1.0.0, which has no pipe and so nobody knows its process.
pub fn quit_old(names: &Names) -> bool {
    for turn in 0..120 {
        if !signal(&names.quit) {
            thread::sleep(Duration::from_millis(if turn > 0 { 1500 } else { 0 })); // its web windows close a little later
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

fn status(dir: &Path, names: &Names) -> Value {
    let mut now = json!({"version": env!("CARGO_PKG_VERSION"), "runs": ending(names).is_some(), "changed": changes::listed(&dir.join("changes.json")), "folder": dir, "pipe": names.pipe});
    if let Some(Tell::State { view }) = pipe::ask(&names.pipe, Ask::View) {
        (now["running"], now["paused"]) = (json!(view.version), json!(view.paused));
        now["screens"] = view.screens.iter().map(|s| json!({"name": s.name, "shows": s.shows, "playing": s.playing})).collect();
        now["wallpapers"] = json!(view.cards.len());
    }
    now
}

pub fn run(args: &[&str]) -> i32 {
    let Some(dir) = data_dir() else { return 1 };
    let names = Names::of(&dir);
    match args {
        ["--count-keys"] => return app::saved_keys(&names.keys).len() as i32,
        ["--forget-keys"] => return app::forget_keys(&names.keys, &dir).is_err() as i32,
        ["--delete-library"] => return app::wipe(&dir, dock_there()).is_err() as i32,
        _ => unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS); // a program with windows has no text output of its own
            for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                // Or whoever reads the text also waits for the programs that start from here.
                let _ = GetStdHandle(stream).and_then(|h| SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)));
            }
        },
    }
    let fine = |ok: bool| if ok { Ok(()) } else { Err("Drift is still running. End it in Task Manager, then try again.".to_string()) };
    let done: Res<()> = match args {
        ["status"] => Ok(()),
        ["dry-run"] => match changes(&dir).plan(&[What::Startup]) {
            Ok(all) => {
                say(&json!({"changes": all}));
                return 0;
            }
            Err(e) => Err(e),
        },
        // The one that runs keeps the list of changes, so it does it itself.
        ["undo"] => match pipe::ask(&names.pipe, Ask::Autostart { on: false }) {
            Some(Tell::Answer { ok: false, text, .. }) => Err(text),
            Some(_) => Ok(()),
            None => changes(&dir).undo(|_| true),
        },
        ["quit" | "--quit"] => fine(quit(&names)),
        ["rollback" | "--undo"] => {
            let quit = fine(quit(&names));
            // Only when nobody else writes into the library.
            let lock = if quit.is_ok() { app::lock::leave(&dir, &app::lock::Hand::real()) } else { Ok(()) };
            changes(&dir).undo(|_| true).and(quit).and(lock)
        }
        _ => {
            let _ = writeln!(std::io::stderr(), "{HELP}");
            return 2;
        }
    };
    match done {
        Ok(()) => say(&status(&dir, &names)),
        Err(problem) => {
            let _ = writeln!(std::io::stderr(), "{problem}");
            return 1;
        }
    }
    0
}

fn say(text: &Value) {
    let _ = writeln!(std::io::stdout(), "{text:#}");
}

/// Drift Taskbar is an app of its own with a folder of its own, but it still keeps its choices in Drift's data folder.
pub fn dock_there() -> bool {
    std::env::var_os("LOCALAPPDATA").is_none_or(|local| Path::new(&local).join(r"Drift Taskbar\drift-taskbar.exe").exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_has_its_own_names() {
        let (one, two) = (Names::of(Path::new(r"C:\one")), Names::of(Path::new(r"C:\two")));
        assert!(one.pipe != two.pipe && one.pipe == Names::of(Path::new(r"c:\ONE")).pipe);
        if test_dir().is_none() {
            assert_eq!((one.quit.as_str(), one.keys.as_str()), (r"Local\Drift runs", "Drift"), "as in 0.4.0");
        }
    }

    #[test]
    fn nobody_runs_so_quitting_is_done_at_once() {
        let names = Names::of(Path::new(r"C:\nobody runs here"));
        let names = Names { quit: format!("{} unit test", names.quit), ..names };
        assert!(ending(&names).is_none() && !signal(&names.quit) && quit(&names));
    }
}
