//! Drift: moving and still wallpapers. This is the background program: the icon near the clock, the wallpapers, the library, search and sync.
//! With `--window` it is only the window, a process of its own. So the wallpaper goes on, whatever happens to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod commands;
mod feeds;
mod google;
mod invented;
mod load;
mod names;
mod notes;
mod old;
mod pipe;
mod search;
mod sources;
mod stats;
mod store;
mod talk;
mod tray;
#[cfg(test)]
mod tries;
mod window;

use std::{env, fs, path::PathBuf, time::Duration};
use windows::Win32::{
    Foundation::HMODULE,
    System::{
        LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT},
        Threading::{GetCurrentProcess, TerminateProcess},
    },
};
use windows_sys::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};

/// Beside the twin that is only for tests. In it stands the name of the twin's own folder for its data, so that it never sees the real library.
const TWIN: &str = "test profile.txt";

fn main() {
    let twin = env::current_exe().ok().and_then(|exe| fs::read_to_string(exe.with_file_name(TWIN)).ok());
    if let (Some(name), Some(local)) = (twin, env::var_os("LOCALAPPDATA")) {
        env::set_var("DRIFT_DATA", PathBuf::from(local).join(name.trim()));
    }
    end_at_once_after_a_crash();
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    std::process::exit(match args[..] {
        [] => tray::run(false),
        ["--hidden"] => tray::run(true),
        ["--window"] => only_the_window(),
        _ => commands::run(&args),
    });
}

/// The background program starts this one, so it is there already.
fn only_the_window() -> i32 {
    let line = drift_common::data_dir().ok_or("Windows did not say where Drift's folder is.".into());
    match line.and_then(|dir| pipe::connect(&pipe::name(&dir), Duration::from_secs(5))) {
        Ok(line) => window::open(line),
        Err(text) => {
            tray::message(&text);
            1
        }
    }
}

/// After a crash Windows holds a program for some seconds and sends a report about it, and the dead wallpaper would stay on the screen so long.
/// So it ends at once, and what happened stays in Drift's own log on this computer.
fn end_at_once_after_a_crash() {
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
    std::panic::set_hook(Box::new(|why| end(&why.to_string())));
}

unsafe extern "system" fn crashed(about: *const EXCEPTION_POINTERS) -> i32 {
    let (what, mut module, mut name) = (&*(*about).ExceptionRecord, HMODULE::default(), [0; 260]);
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let n = match GetModuleHandleExW(how, windows::core::PCWSTR(what.ExceptionAddress.cast()), &mut module) {
        Ok(()) => GetModuleFileNameW(Some(module), &mut name) as usize,
        Err(_) => 0, // it jumped to nowhere
    };
    let place = what.ExceptionAddress as usize - module.0 as usize; // the same after a restart of Windows, the address is not
    let file = String::from_utf16_lossy(&name[..n]);
    let file = file.rsplit('\\').next().unwrap_or_default(); // its folder has the name of the person in it
    end(&format!("{:#x} at {file} + {place:#x}", what.ExceptionCode))
}

fn end(why: &str) -> ! {
    if let Some(dir) = drift_common::data_dir() {
        let who = if env::args().any(|a| a == "--window") { "The window" } else { "Drift" };
        app::log(&dir, &format!("{who} {} ended by a fault: {why}", env!("CARGO_PKG_VERSION")));
    }
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 3) };
    std::process::abort()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_ends_at_once_and_says_where() {
        if let Some(how) = env::var_os("DRIFT_CRASH") {
            end_at_once_after_a_crash();
            if how == "panic" {
                panic!("on purpose");
            }
            unsafe { std::ptr::read_volatile(2 as *const u16) }; // nothing is there
        }
        for (how, says) in [("panic", "on purpose"), ("address", "0xc0000005 at ")] {
            let dir = env::temp_dir().join(format!("drift-fault-{how}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            let since = std::time::Instant::now();
            let mut again = std::process::Command::new(env::current_exe().unwrap());
            again.args(["--exact", "tests::a_crash_ends_at_once_and_says_where"]).env("DRIFT_CRASH", how).env("DRIFT_DATA", &dir);
            let (code, time) = (again.output().unwrap().status.code(), since.elapsed());
            let note = fs::read_to_string(dir.join("drift.log")).unwrap_or_default();
            fs::remove_dir_all(&dir).unwrap();
            assert!(code == Some(3) && time < Duration::from_secs(3) && note.contains(says) && !note.contains(":\\"), "{how}: code {code:?} after {time:?}: {note}");
        }
    }
}
