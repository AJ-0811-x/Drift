//! Files that Explorer copies, moves or deletes. Its own window says in its title how far it is, and Windows tells when that changes.
use crate::{
    now::Copying,
    place::{owner, Hook},
    window::{hear, Heard, Tell},
};
use drift_common::now;
use windows::{
    core::{w, Result, BSTR},
    Win32::{
        Foundation::HWND,
        System::{
            Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            Variant::VARIANT,
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
};

/// The window with the progress. While it asks something, its title has no percent.
struct Work {
    window: HWND,
    _hooks: [Hook; 2],
    /// The first percent that was seen, and when.
    from: Option<(u64, u8)>,
    what: String,
}

pub struct Copies {
    /// shortcut: only the Explorer that also has the taskbar. Add 0 for all programs when somebody misses the others.
    _shown: Hook,
    work: Option<Work>,
    tell: Tell,
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        hear(Heard::Copying(window.0 as isize));
    }
}

/// The first window of this kind that can be seen.
fn find() -> Option<HWND> {
    let mut last = None;
    loop {
        last = Some(unsafe { FindWindowExW(None, last, w!("OperationStatusWindow"), None) }.ok()?);
        if last.is_some_and(|w| unsafe { IsWindowVisible(w) }.as_bool()) {
            return last;
        }
    }
}

impl Copies {
    /// `all` listens to every program, for tests.
    pub fn new(tell: Tell, all: bool) -> Copies {
        let explorer = if all { 0 } else { owner(unsafe { GetShellWindow() })[0] };
        Copies { _shown: Hook::new([EVENT_OBJECT_SHOW; 2], [explorer, 0], Some(on_event)), work: None, tell }
    }

    /// Something happened to a window of Explorer. True when it may be about files.
    pub fn about(&self, window: isize) -> bool {
        let mut name = [0; 32];
        let n = unsafe { GetClassNameW(HWND(window as _), &mut name) } as usize;
        self.work.as_ref().is_some_and(|w| w.window.0 as isize == window) || String::from_utf16_lossy(&name[..n]) == "OperationStatusWindow"
    }

    pub fn look(&mut self) -> Option<Copying> {
        let seen = |w: &Work| unsafe { IsWindowVisible(w.window) }.as_bool();
        if !self.work.as_ref().is_some_and(seen) {
            self.work = find().map(|window| {
                let hook = |what| Hook::new(what, owner(window), Some(on_event));
                Work { window, _hooks: [hook([EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE]), hook([EVENT_OBJECT_NAMECHANGE; 2])], from: None, what: String::new() }
            });
        }
        let work = self.work.as_mut()?;
        let mut title = [0; 128];
        let n = unsafe { GetWindowTextW(work.window, &mut title) } as usize;
        let percent = percent(&String::from_utf16_lossy(&title[..n]))?;
        let window = work.window.0 as isize;
        let (since, first) = *work.from.get_or_insert_with(|| {
            ask(window, self.tell.clone());
            (now(), percent)
        });
        Some(Copying { percent, what: work.what.clone(), left: left(now() - since, first, percent), window })
    }

    /// The answer of Explorer to ask().
    fn said(&mut self, window: isize, what: String) {
        if let Some(work) = self.work.as_mut().filter(|w| w.window.0 as isize == window) {
            work.what = what;
        }
    }
}

/// "13% complete", "13 % abgeschlossen" or "%13 tamamland\u{131}": the number beside the sign.
fn percent(title: &str) -> Option<u8> {
    let (before, after) = title.split_once('%')?;
    let digit = |c: char| c.is_ascii_digit();
    let before = before.trim_end();
    let number = match &before[before.trim_end_matches(digit).len()..] {
        "" => after.trim_start().split(|c| !digit(c)).next()?,
        number => number,
    };
    number.parse().ok().filter(|p| *p <= 100)
}

/// How long it still takes, if it goes on as until now. Empty as long as nobody can know.
fn left(ms: u64, first: u8, percent: u8) -> String {
    let done = percent.saturating_sub(first) as u64;
    if done < 2 || ms < 2000 {
        return String::new();
    }
    match (ms * (100 - percent as u64) / done + 30_000) / 60_000 {
        0 => "Less than a minute left".into(),
        1 => "About 1 minute left".into(),
        m @ 2..=90 => format!("About {m} minutes left"),
        m => format!("About {} hours left", (m + 30) / 60),
    }
}

/// Asks the window what it does, on a thread of its own, because it can take a moment.
fn ask(window: isize, tell: Tell) {
    std::thread::spawn(move || {
        let what = unsafe { words(HWND(window as _)) }.unwrap_or_default();
        tell.tell(move |core| {
            if let Some(copies) = &mut core.watch.copying {
                copies.said(window, what);
                core.now.copying = copies.look();
            }
        });
    });
}

/// "Copying 12 items". In a language where that is no part of the sentence, all of it.
unsafe fn words(window: HWND) -> Result<String> {
    let all: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let top = all.ElementFromHandle(window)?;
    let named = |id: &str| -> Result<BSTR> { top.FindFirst(TreeScope_Descendants, &all.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))?)?.CurrentName() };
    let start = named("eltStartText")?.to_string();
    if let Some(what) = start.strip_suffix(" from ") {
        return Ok(what.into());
    }
    let whole = named("eltTile1")?.to_string();
    Ok(whole.rsplit_once(" - ").map_or(whole.as_str(), |(what, _)| what).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_of_the_window_says_how_far_it_is_in_every_language() {
        assert_eq!(percent("13% complete"), Some(13));
        assert_eq!(percent("7\u{a0}% abgeschlossen"), Some(7));
        assert_eq!(percent("%45 tamamland\u{131}"), Some(45));
        assert_eq!(percent("2 running actions - 100% complete"), Some(100));
        assert_eq!((percent("Progress"), percent("Replace or Skip Files"), percent("999% complete"), percent("%")), (None, None, None, None));
    }

    #[test]
    fn the_time_that_is_left_is_only_told_when_it_can_be_known() {
        assert_eq!((left(1900, 3, 30), left(60_000, 3, 4)), (String::new(), String::new()));
        assert_eq!(left(10_000, 0, 50), "Less than a minute left");
        assert_eq!(left(60_000, 0, 50), "About 1 minute left");
        assert_eq!(left(60_000, 3, 13), "About 9 minutes left");
        assert_eq!(left(600_000, 0, 4), "About 4 hours left");
        assert_eq!(left(600_000, 40, 100), "Less than a minute left");
    }
}
