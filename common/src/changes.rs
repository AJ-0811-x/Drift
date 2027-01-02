//! Every change Drift makes to Windows goes through here. The original is on disk before the
//! change is made, so quitting, uninstalling and "Remove everything" can always put it back.
use crate::{now, Res};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{Mutex, MutexGuard},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND},
    System::Registry::*,
    UI::{
        Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA},
        WindowsAndMessaging::{FindWindowW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Taskbar,
    AutoHide,
    /// The Windows taskbar is hidden, and a dock of our own takes its place.
    Glass,
    /// The small taskbar of Windows.
    Size,
    Startup,
}

pub const ALL: [What; 5] = [What::Taskbar, What::AutoHide, What::Glass, What::Size, What::Startup];
/// Stands for Windows' auto-hide setting, which is asked for and set through Explorer, not in the registry.
const APPBAR: &str = "appbar";
/// Where Windows keeps "Show flashing on taskbar apps". While that is on, an app that wants attention brings a hidden taskbar
/// back, and it stays there. Like auto-hide itself this is the real setting in a test profile too.
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

/// Windows' own "Taskbar size", since build 26300. Not documented by Microsoft; tried on 2 January 2027: 1 is small, and the taskbar follows at once.
const SIZE: &str = "TaskbarSize";
const SMALL: u32 = 1;

/// Where Explorer writes down for its own next start whether the taskbar hides: the lowest bit of the ninth byte.
const STUCK: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StuckRects3";

impl What {
    /// Only lasts while Drift runs.
    pub fn temporary(self) -> bool {
        self != What::Startup
    }
}

type Data = Option<(u32, Vec<u8>)>; // type and bytes, or None when the value does not exist

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Original {
    key: String,
    name: String,
    was: Data,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    what: What,
    at: u64,
    /// Empty for the taskbar: its normal state is having no shape at all.
    before: Vec<Original>,
}

struct Journal {
    list: Vec<Entry>,
    closed: bool,
}

pub struct Changes {
    file: PathBuf,
    root: String,
    /// What this program changes. Each program has its own list, or they would overwrite each other's.
    mine: &'static [What],
    /// Drift or Drift Taskbar. Also the name of the startup entry.
    name: &'static str,
    /// Shows the taskbar again, in its normal shape.
    clear: fn() -> bool,
    journal: Mutex<Journal>,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn appbar(message: u32, state: u32) -> Res<u32> {
    unsafe {
        // Without Explorer the answer would be 0, which looks like "off".
        if FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null()).is_null() {
            return Err("The Windows taskbar is not there right now.".into());
        }
        let mut data: APPBARDATA = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
        data.lParam = state as _;
        Ok(SHAppBarMessage(message, &mut data) as u32)
    }
}

/// Whether Windows hides the taskbar right now. Yes, when nobody can say: then there is nothing to repair.
pub fn hides() -> bool {
    appbar(ABM_GETSTATE, 0).map_or(true, |now| now & ABS_AUTOHIDE != 0)
}

/// A value from the settings of this Windows account. None when it does not exist.
pub fn read(key: &str, name: &str) -> Res<Data> {
    if key == APPBAR {
        return Ok(Some((REG_DWORD, appbar(ABM_GETSTATE, 0)?.to_le_bytes().to_vec())));
    }
    let (key, name) = (wide(key), wide(name));
    let (mut kind, mut size, mut data) = (0u32, 0u32, vec![]);
    // First the size, then the value.
    for turn in 0..2 {
        let into = if turn == 0 { null_mut() } else { data.as_mut_ptr() as *mut _ };
        let flags = RRF_RT_ANY | RRF_NOEXPAND;
        match unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), flags, &mut kind, into, &mut size) } {
            0 => data.resize(size as usize, 0u8),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Ok(None),
            e => return Err(format!("Windows did not let this app read a setting ({e}).")),
        }
    }
    Ok(Some((kind, data)))
}

fn write(key: &str, name: &str, value: &Data) -> Res<()> {
    if key == APPBAR {
        // Not known when the list was damaged. Then the setting stays as it is, instead of guessing.
        let Some(state) = value.as_ref().and_then(|(_, d)| Some(u32::from_le_bytes(d.as_slice().try_into().ok()?))) else { return Ok(()) };
        appbar(ABM_SETSTATE, state)?;
        // Explorer needs a moment.
        let done = (0..50).any(|turn| {
            std::thread::sleep(std::time::Duration::from_millis((turn > 0) as u64 * 20));
            appbar(ABM_GETSTATE, 0).is_ok_and(|now| now & ABS_AUTOHIDE == state & ABS_AUTOHIDE)
        });
        // Explorer writes it down only some time later. If it crashed or the power went off before that, the next one would hide a taskbar that never hid.
        // Only "off": after a power cut "on" would hide it too, and maybe nobody would be there to put it back.
        if let (0, Ok(Some((REG_BINARY, saved)))) = (state & ABS_AUTOHIDE, read(STUCK, "Settings")) {
            let _ = never_hides(saved).map(|new| write(STUCK, "Settings", &Some((REG_BINARY, new))));
        }
        return if done { Ok(()) } else { Err("Windows did not change the auto-hide setting.".into()) };
    }
    let (path, name) = (wide(key), wide(name));
    let code = unsafe {
        match value {
            Some((kind, data)) => {
                RegSetKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr(), *kind, data.as_ptr() as *const _, data.len() as u32)
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr()),
        }
    };
    match code {
        0 => {
            if key == ADVANCED {
                // Tells the taskbar to look at its settings again, or it would only do that when Explorer starts.
                let (bar, text) = (wide("Shell_TrayWnd"), wide("TraySettings"));
                unsafe { SendMessageTimeoutW(FindWindowW(bar.as_ptr(), std::ptr::null()), WM_SETTINGCHANGE, 0, text.as_ptr() as _, SMTO_ABORTIFHUNG, 5_000, null_mut()) };
            }
            Ok(())
        }
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND if value.is_none() => Ok(()),
        e => Err(format!("Windows did not let this app change a setting ({e}).")),
    }
}

/// None when it says so already, or when it is not the value that is known: its own length, then -2.
fn never_hides(mut saved: Vec<u8>) -> Option<Vec<u8>> {
    let known = saved.len() > 12 && saved[..8] == [saved.len() as u8, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff];
    (known && saved[8] & 1 == 1).then(|| {
        saved[8] &= !1;
        saved
    })
}

fn text_of(data: &[u8]) -> String {
    String::from_utf16_lossy(&data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>())
}

/// Text and numbers instead of bytes, for the dry run.
fn readable(value: &Data) -> serde_json::Value {
    match value {
        None => json!(null),
        Some((REG_SZ | REG_EXPAND_SZ, data)) => json!(text_of(data).trim_end_matches('\0')),
        Some((REG_DWORD, data)) if data.len() == 4 => json!(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
        Some((_, data)) => json!(data),
    }
}

/// What the list of a program says is changed right now.
pub fn listed(file: &Path) -> Vec<What> {
    let list: Option<Vec<Entry>> = fs::read(file).ok().and_then(|t| serde_json::from_slice(&t).ok());
    list.unwrap_or_default().iter().map(|e| e.what).collect()
}

impl Changes {
    /// Tests use their own part of the registry, never the real startup list.
    pub fn open(file: PathBuf, test: bool, mine: &'static [What], name: &'static str, clear: fn() -> bool) -> Changes {
        Changes::at(file, if test { r"Software\Drift test" } else { r"Software\Microsoft\Windows\CurrentVersion" }, mine, name, clear)
    }

    fn at(file: PathBuf, root: &str, mine: &'static [What], name: &'static str, clear: fn() -> bool) -> Changes {
        let all = Changes { file, root: root.into(), mine, name, clear, journal: Mutex::new(Journal { list: vec![], closed: false }) };
        let clean = |what| Entry { what, at: now(), before: all.places(what).map(|(key, name)| Original { key, name, was: None }).collect() };
        crate::wait_for(&all.file);
        let from = |file: &Path| fs::read(file).ok().and_then(|t| serde_json::from_slice::<Vec<Entry>>(&t).ok());
        let mut list = from(&all.file).or_else(|| from(&all.second())).unwrap_or_else(|| match all.file.try_exists() {
            Ok(false) => vec![],
            // A list that is damaged or cannot be read: undoing something that was never done is harmless, forgetting it is not.
            // Only not for the size of the taskbar: a small one can be the person's own.
            _ => all.mine.iter().copied().filter(|w| *w != What::Size).map(clean).collect(),
        });
        // Turned on by a Drift from before this list existed.
        if mine.contains(&What::Startup) && !list.iter().any(|e| e.what == What::Startup) && all.run_value().is_ok_and(|v| all.ours(&v)) {
            list.push(clean(What::Startup));
            let _ = all.save(&list);
        }
        all.lock().list = list;
        all
    }

    /// The names of its program, today's first. NVIDIA's driver takes a drift.exe for a game and writes "Press Alt+Z" on the desktop.
    fn exes(&self) -> &'static [&'static str] {
        if self.name == "Drift" { &["drift-wallpaper.exe", "drift.exe"] } else { &["drift-taskbar.exe"] }
    }

    fn ours(&self, value: &Data) -> bool {
        value.as_ref().is_some_and(|(_, data)| {
            let line = text_of(data).to_lowercase();
            self.exes().iter().any(|exe| line.contains(exe))
        })
    }

    /// An entry that the app itself wrote is not an original.
    fn original(&self, key: &str, name: &str) -> Res<Data> {
        read(key, name).map(|v| if self.ours(&v) { None } else { v })
    }

    fn lock(&self) -> MutexGuard<'_, Journal> {
        self.journal.lock().unwrap()
    }

    /// The same list once more, for when the first one is damaged. Without it nobody knows whether the person's own taskbar hides.
    fn second(&self) -> PathBuf {
        self.file.with_extension("bak")
    }

    fn save(&self, list: &[Entry]) -> Res<()> {
        let text = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
        let put = |file: &Path| {
            let tmp = file.with_extension("tmp");
            let mut to = fs::File::create(&tmp)?;
            to.write_all(&text).and_then(|_| to.sync_all())?; // or a power cut can leave a file full of zeros
            drop(to);
            fs::rename(&tmp, file)
        };
        let _ = put(&self.second());
        put(&self.file).map_err(|e| format!("{} could not save how to undo this, so it changed nothing: {e}", self.name))
    }

    /// The values a change touches: auto-hide with the flashing, and the startup entry with the switch that Task Manager keeps for it.
    fn places(&self, what: What) -> impl Iterator<Item = (String, String)> {
        let keys = match what {
            What::Taskbar => vec![],
            What::AutoHide => {
                let advanced = if cfg!(test) { format!(r"{}\Advanced", self.root) } else { ADVANCED.into() };
                vec![(APPBAR.into(), self.name), (advanced, "TaskbarFlashing")]
            }
            What::Glass => vec![(APPBAR.into(), self.name)], // not the flashing: a hidden taskbar does not come up for it
            What::Size => vec![(if cfg!(test) { format!(r"{}\Advanced", self.root) } else { ADVANCED.into() }, SIZE)],
            What::Startup => {
                vec![(format!(r"{}\Run", self.root), self.name), (format!(r"{}\Explorer\StartupApproved\Run", self.root), self.name)]
            }
        };
        keys.into_iter().map(|(key, name)| (key, name.to_string()))
    }

    fn run_value(&self) -> Res<Data> {
        read(&format!(r"{}\Run", self.root), self.name)
    }

    /// Saves the original, then makes the change. Without a saved original nothing is changed.
    pub fn make(&self, what: What, act: impl FnOnce() -> Res<()>) -> Res<()> {
        let mut journal = self.lock();
        if journal.closed {
            return Err(format!("{} is closing.", self.name));
        }
        // Left behind by an older version that changed less. That goes back first, so that every original is saved.
        if journal.list.iter().any(|e| e.what == what && e.before.len() < self.places(what).count()) {
            self.put_back(&mut journal, |w| w == what)?;
        }
        let new = !journal.list.iter().any(|e| e.what == what);
        if new {
            let mut before = vec![];
            for (key, name) in self.places(what) {
                before.push(Original { was: self.original(&key, &name)?, key, name });
            }
            journal.list.push(Entry { what, at: now(), before });
            if let Err(e) = self.save(&journal.list) {
                journal.list.pop();
                return Err(e);
            }
        }
        let result = act();
        if new && result.is_err() {
            let _ = self.put_back(&mut journal, |w| w == what);
        }
        result
    }

    fn put_back(&self, journal: &mut Journal, which: impl Fn(What) -> bool) -> Res<()> {
        let (count, mut problem) = (journal.list.len(), Ok(()));
        let mut keep = vec![];
        for entry in journal.list.drain(..).rev() {
            let done = if !which(entry.what) {
                keep.push(entry);
                continue;
            } else if matches!(entry.what, What::Taskbar | What::Glass) && !(self.clear)() {
                Err("The taskbar did not go back to normal. Restart Windows Explorer in Task Manager.".into())
            } else {
                entry.before.iter().try_for_each(|o| write(&o.key, &o.name, &o.was))
            };
            // What could not be undone stays on the list, for the next try.
            if done.is_err() {
                problem = done;
                keep.push(entry);
            }
        }
        keep.reverse();
        journal.list = keep;
        if journal.list.len() != count {
            self.save(&journal.list)?;
        }
        problem
    }

    pub fn undo(&self, which: impl Fn(What) -> bool) -> Res<()> {
        self.put_back(&mut self.lock(), which)
    }

    /// Writes the list again when somebody deleted it while a change is on: whoever tidies up after an end by force has nothing else.
    pub fn keep(&self) {
        let journal = self.lock();
        if !journal.list.is_empty() && !self.file.exists() {
            let _ = self.file.parent().map(fs::create_dir_all);
            let _ = self.save(&journal.list);
        }
    }

    /// For quitting: undoes the temporary changes and allows no new ones.
    pub fn close(&self) -> Res<()> {
        let mut journal = self.lock();
        journal.closed = true;
        self.put_back(&mut journal, What::temporary)
    }

    pub fn on(&self) -> Vec<What> {
        self.lock().list.iter().map(|e| e.what).collect()
    }

    pub fn has(&self, what: What) -> bool {
        self.on().contains(&what)
    }

    /// The new value of each of the places. None takes the value away.
    fn becomes(&self, what: What) -> Res<Vec<Data>> {
        Ok(match what {
            What::Taskbar => vec![], // the shape of a window is stored nowhere
            What::AutoHide => [ABS_AUTOHIDE, 0].map(|n| Some((REG_DWORD, n.to_le_bytes().to_vec()))).into(), // hides, no flashing
            What::Glass => vec![Some((REG_DWORD, ABS_AUTOHIDE.to_le_bytes().to_vec()))], // so that windows can use the whole height
            What::Size => vec![Some((REG_DWORD, SMALL.to_le_bytes().to_vec()))],
            What::Startup => {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(self.exes()[0]);
                let line = wide(&format!("\"{}\" --hidden", exe.display()));
                vec![Some((REG_SZ, line.iter().flat_map(|c| c.to_le_bytes()).collect())), None] // no switch means on
            }
        })
    }

    fn set(&self, what: What, on: bool) -> Res<()> {
        if !on {
            return self.undo(|w| w == what);
        }
        let (places, new): (Vec<_>, _) = (self.places(what).collect(), self.becomes(what)?);
        self.make(what, || places.iter().zip(&new).try_for_each(|((key, name), value)| write(key, name, value)))
    }

    pub fn set_startup(&self, on: bool) -> Res<()> {
        self.set(What::Startup, on)
    }

    pub fn set_autohide(&self, on: bool) -> Res<()> {
        self.set(What::AutoHide, on)
    }

    pub fn set_glass(&self) -> Res<()> {
        self.set(What::Glass, true)
    }

    pub fn set_small(&self) -> Res<()> {
        self.set(What::Size, true)
    }

    /// False when the person chose the small taskbar in Windows itself. That stays theirs.
    pub fn size_is_ours(&self) -> bool {
        // From the file: the settings are another process than the dock, which changes it.
        listed(&self.file).contains(&What::Size) || self.places(What::Size).all(|(key, name)| read(&key, &name).is_ok_and(|v| v.is_none_or(|(_, d)| d != SMALL.to_le_bytes())))
    }

    /// Does something only while this change is on. So hiding the taskbar once more can never come after the undo.
    pub fn during(&self, what: What, act: impl FnOnce()) {
        let journal = self.lock();
        if !journal.closed && journal.list.iter().any(|e| e.what == what) {
            act();
        }
    }

    /// The dry run: what is saved and what is written when these are switched on. Only reads.
    pub fn plan(&self, which: &[What]) -> Res<Vec<serde_json::Value>> {
        let words = self.describe(&[]);
        let mut all = vec![];
        for what in which {
            let mut touches = vec![];
            for ((key, name), new) in self.places(*what).zip(self.becomes(*what)?) {
                touches.push(json!({"was": readable(&self.original(&key, &name)?), "becomes": readable(&new), "key": key, "name": name}));
            }
            let c = words.as_array().and_then(|all| all.iter().find(|c| c["id"] == json!(what))).cloned().unwrap_or_default();
            all.push(json!({"app": self.name, "id": what, "name": c["name"], "touches": touches, "warnings": c["lines"], "on": c["on"]}));
        }
        Ok(all)
    }

    /// Also false when the person turned it off in Task Manager.
    pub fn startup_on(&self) -> bool {
        let off = |v: Data| v.is_some_and(|(_, data)| data.first().is_some_and(|b| b & 1 == 1));
        self.run_value().is_ok_and(|v| self.ours(&v))
            && !self.places(What::Startup).nth(1).is_some_and(|(key, name)| read(&key, &name).is_ok_and(off))
    }

    /// What the window shows before it asks, and what is changed right now, also by the other app.
    pub fn describe(&self, others: &[What]) -> serde_json::Value {
        let n = self.name;
        ALL.map(|what| {
            let (name, ask, yes, lines) = match what {
                What::Taskbar => ("Taskbar shape", "Change how the taskbar looks?".to_string(), "Change taskbar", [
                    "Parts of the taskbar are hidden, so the rest looks like rounded pieces. Windows still runs it, and no Windows file or setting is changed.".to_string(),
                    format!("It goes back to normal when you pick Standard, quit {n} or uninstall it."),
                    "If the app is closed by force, the normal taskbar comes back by itself.".to_string(),
                ]),
                What::AutoHide => ("Auto-hide", "Hide the taskbar until you point at the edge?".to_string(), "Hide taskbar", [
                    "This turns on Windows' own setting \"Automatically hide the taskbar\". The bar shows when you move the mouse to the edge of a screen or press the Windows key.".to_string(),
                    "It also turns off \"Show flashing on taskbar apps\". Otherwise every app that wants attention brings the bar back, and it stays there.".to_string(),
                    format!("Your settings from before are saved first. They come back when you switch this off, quit {n} or uninstall it, and by themselves if the app is closed by force."),
                ]),
                What::Glass => ("Glass dock", "Use Glass instead of the Windows taskbar?".to_string(), "Use Glass", [
                    "The Windows taskbar hides on every screen. For this, Windows' own setting \"Automatically hide the taskbar\" is turned on.".to_string(),
                    "Move the mouse to the bottom edge to see the dock with your pinned apps. It works with the mouse, not with the keyboard.".to_string(),
                    format!("To go back, open Drift Taskbar from the Start menu and choose another look. Your taskbar and its settings are then as before, also when you quit or uninstall {n}, or when it is closed by force."),
                ]),
                What::Size => ("Small taskbar", "Make the taskbar small?".to_string(), "Make it small", [
                    "This uses Windows' own setting \"Taskbar size\". The taskbar and its icons get smaller.".to_string(),
                    "Your setting from before is saved first.".to_string(),
                    format!("It comes back when you choose Normal or Glass, quit {n} or uninstall it, and by itself if the app is closed by force."),
                ]),
                What::Startup => ("Startup entry", format!("Start {n} with the computer?"), "Add entry", [
                    format!("This adds one entry, named {n}, to the startup apps of your Windows account."),
                    "It needs no administrator rights and turns nothing else on or off.".to_string(),
                    format!("Switching this off removes the entry. So does uninstalling {n}."),
                ]),
            };
            let minutes = what.temporary().then_some(crate::TRY_MINUTES); // can be tried for so long
            json!({"id": what, "name": name, "ask": ask, "yes": yes, "minutes": minutes, "lines": lines, "on": self.has(what) || others.contains(&what)})
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its own file and its own registry key, removed again at the end.
    struct Place(PathBuf, String);

    impl Place {
        fn new(name: &str) -> Place {
            let place = Place(std::env::temp_dir().join(format!("drift-{name}-{}.json", std::process::id())), format!(r"Software\Drift test\{name}"));
            place.clean();
            place
        }
        fn open(&self) -> Changes {
            Changes::at(self.0.clone(), &self.1, &ALL, "Drift", || true)
        }
        fn clean(&self) {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_file(self.0.with_extension("bak"));
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.1).as_ptr()) };
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            self.clean();
        }
    }

    fn text(s: &str) -> Data {
        Some((REG_EXPAND_SZ, wide(s).iter().flat_map(|c| c.to_le_bytes()).collect()))
    }

    #[test]
    fn the_original_is_on_disk_before_the_change() {
        let place = Place::new("first");
        let all = place.open();
        let mut seen = String::new();
        all.make(What::Startup, || {
            seen = fs::read_to_string(&place.0).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(seen.contains("startup"));
        assert!(place.open().has(What::Startup), "still known after a crash");
    }

    #[test]
    fn only_the_one_bit_of_what_explorer_saves_is_changed() {
        let saved = |state: u8| [vec![48, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff, state, 0xf4], vec![7; 38]].concat();
        assert_eq!(never_hides(saved(0x7b)), Some(saved(0x7a)));
        for other in [saved(2), vec![], vec![3; 48], saved(3)[..40].to_vec()] {
            assert_eq!(never_hides(other), None);
        }
    }

    #[test]
    fn a_list_that_another_program_holds_for_a_moment_is_not_empty() {
        use std::{os::windows::fs::OpenOptionsExt, time::Duration};
        let place = Place::new("held");
        write(&format!(r"{}\Run", place.1), "Drift", &text(r"C:\Other\app.exe")).unwrap();
        place.open().set_startup(true).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&place.0).unwrap();
        let other = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            drop(held);
        });
        assert_eq!(readable(&place.open().lock().list[0].before[0].was), r"C:\Other\app.exe", "the original is still known");
        other.join().unwrap();
    }

    #[test]
    fn a_damaged_or_deleted_list_is_read_from_its_second_copy() {
        let place = Place::new("second");
        write(&format!(r"{}\Run", place.1), "Drift", &text(r"C:\Other\app.exe")).unwrap();
        place.open().set_startup(true).unwrap();
        for zeros in [true, false] {
            if zeros { fs::write(&place.0, [0; 90]) } else { fs::remove_file(&place.0) }.unwrap();
            assert_eq!(readable(&place.open().lock().list[0].before[0].was), r"C:\Other\app.exe", "the original is still known");
        }
        place.open().undo(|_| true).unwrap();
        fs::write(&place.0, "{ not a list").unwrap();
        assert!(place.open().on().is_empty(), "the second copy knows that it is undone");
    }

    #[test]
    fn a_list_that_somebody_deletes_with_its_folder_is_written_again() {
        let place = Place::new("kept");
        let dir = place.0.with_extension("folder");
        fs::create_dir_all(&dir).unwrap();
        let all = Changes::at(dir.join("changes.json"), &place.1, &ALL, "Drift", || true);
        all.keep();
        assert!(!all.file.exists(), "nothing is changed, so nothing is written");
        all.set_startup(true).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        all.keep();
        assert_eq!(listed(&all.file), [What::Startup]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn undo_puts_back_exactly_what_was_there() {
        let place = Place::new("exact");
        let all = place.open();
        let places: Vec<_> = all.places(What::Startup).collect();
        let (theirs, switch) = (text(r"%ProgramFiles%\Other\app.exe"), Some((REG_BINARY, vec![3u8, 0, 0, 0, 9])));
        write(&places[0].0, "Drift", &theirs).unwrap();
        write(&places[1].0, "Drift", &switch).unwrap();
        assert!(!all.startup_on());
        all.set_startup(true).unwrap_or_else(|e| panic!("{e}"));
        assert_ne!(read(&places[0].0, "Drift").unwrap(), theirs);
        assert_eq!(read(&places[1].0, "Drift").unwrap(), None);
        // A new process, as the uninstaller is.
        place.open().undo(|_| true).unwrap();
        assert_eq!(read(&places[0].0, "Drift").unwrap(), theirs);
        assert_eq!(read(&places[1].0, "Drift").unwrap(), switch);
        assert!(!place.open().has(What::Startup));
    }

    #[test]
    fn auto_hide_saves_and_puts_back_the_flashing_too() {
        let place = Place::new("flashing");
        // 0.4.1 was stopped by force. Its list only knows auto-hide itself, and "null" leaves that as it is now.
        fs::write(&place.0, r#"[{"what":"autohide","at":1,"before":[{"key":"appbar","name":"Drift","was":null}]}]"#).unwrap();
        let all = place.open();
        let (places, new) = (all.places(What::AutoHide).collect::<Vec<_>>(), all.becomes(What::AutoHide).unwrap());
        assert_eq!((places.len(), new.len()), (2, 2), "auto-hide and the flashing, with a new value for each");
        let ((key, name), theirs) = (&places[1], Some((REG_DWORD, vec![1u8, 0, 0, 0])));
        write(key, name, &theirs).unwrap();
        all.make(What::AutoHide, || write(key, name, &new[1])).unwrap(); // the real auto-hide is only read here
        assert_eq!(readable(&read(key, name).unwrap()), json!(0));
        place.open().undo(|_| true).unwrap();
        assert_eq!(read(key, name).unwrap(), theirs);
    }

    #[test]
    fn the_small_taskbar_goes_back_to_what_it_was_also_to_nothing_and_a_persons_own_small_one_stays_theirs() {
        let place = Place::new("size");
        let (key, name) = place.open().places(What::Size).next().unwrap();
        for was in [None, Some((REG_DWORD, vec![0u8, 0, 0, 0]))] {
            write(&key, &name, &was).unwrap();
            let all = place.open();
            assert!(all.size_is_ours());
            all.set_small().unwrap();
            assert_eq!(readable(&read(&key, &name).unwrap()), json!(1));
            assert!(all.size_is_ours() && place.open().has(What::Size), "known after a crash");
            drop(all);
            place.open().undo(What::temporary).unwrap();
            assert_eq!(read(&key, &name).unwrap(), was, "the watchdog, after the program was ended by force");
            let all = place.open();
            all.set_small().unwrap();
            all.close().unwrap();
            assert_eq!(read(&key, &name).unwrap(), was, "quit");
            place.open().set_small().unwrap();
            place.open().undo(|_| true).unwrap();
            assert_eq!(read(&key, &name).unwrap(), was, "--undo, which the uninstaller calls too");
            assert!(!place.open().has(What::Size));
        }
        write(&key, &name, &Some((REG_DWORD, vec![1, 0, 0, 0]))).unwrap();
        assert!(!place.open().size_is_ours());
    }

    /// The settings open the list once. The dock writes into it while they are open.
    #[test]
    fn open_settings_know_that_the_dock_made_the_taskbar_small() {
        let place = Place::new("size-two");
        let (key, name) = place.open().places(What::Size).next().unwrap();
        write(&key, &name, &None).unwrap();
        let (settings, dock) = (place.open(), place.open());
        for _ in 0..2 {
            dock.set_small().unwrap();
            assert!(settings.size_is_ours(), "small, by the dock");
            dock.undo(What::temporary).unwrap();
            assert!(settings.size_is_ours(), "normal");
        }
        write(&key, &name, &Some((REG_DWORD, vec![1, 0, 0, 0]))).unwrap();
        assert!(!settings.size_is_ours(), "small, by the person in Windows");
    }

    #[test]
    fn a_damaged_list_leaves_a_persons_own_small_taskbar() {
        let place = Place::new("size-damaged");
        let (key, name) = place.open().places(What::Size).next().unwrap();
        let small = Some((REG_DWORD, vec![1u8, 0, 0, 0]));
        write(&key, &name, &small).unwrap();
        fs::write(&place.0, "{ not a list").unwrap();
        place.open().undo(|_| true).unwrap();
        assert_eq!(read(&key, &name).unwrap(), small);
    }

    #[test]
    fn glass_saves_auto_hide_alone_and_hides_nothing_after_the_undo() {
        let place = Place::new("glass");
        let all = place.open();
        let places: Vec<_> = all.places(What::Glass).map(|p| p.0).collect();
        assert_eq!((places, all.becomes(What::Glass).unwrap().len()), (vec![APPBAR.to_string()], 1), "not the flashing");
        let count = std::cell::Cell::new(0);
        let hide = || count.set(count.get() + 1);
        all.during(What::Glass, hide);
        assert_eq!(count.get(), 0, "not on yet");
        all.make(What::Glass, || Ok(())).unwrap(); // the real auto-hide is only read here
        all.during(What::Glass, hide);
        assert!(count.get() == 1 && What::Glass.temporary() && place.open().has(What::Glass), "known after a crash");
        all.close().unwrap();
        all.during(What::Glass, hide);
        assert!(count.get() == 1 && all.on().is_empty(), "nothing is hidden after the undo");
    }

    #[test]
    fn the_dry_run_says_what_is_saved_and_written_and_changes_nothing() {
        let place = Place::new("plan");
        let all = place.open();
        let run = format!(r"{}\Run", place.1);
        write(&run, "Drift", &text(r"C:\Other\app.exe")).unwrap();
        let plan = all.plan(&[What::Taskbar, What::Startup]).unwrap();
        assert!(all.on().is_empty() && !place.0.exists(), "nothing done, nothing noted");
        assert_eq!(readable(&read(&run, "Drift").unwrap()), r"C:\Other\app.exe");
        assert_eq!(plan[0]["touches"], json!([]));
        all.set_startup(true).unwrap();
        for (n, o) in all.lock().list[0].before.iter().enumerate() {
            let said = &plan[1]["touches"][n];
            assert_eq!((json!(o.key), json!(o.name), readable(&o.was)), (said["key"].clone(), said["name"].clone(), said["was"].clone()), "saved");
            assert_eq!(readable(&read(&o.key, &o.name).unwrap()), said["becomes"], "written");
        }
    }

    #[test]
    fn an_entry_from_an_older_drift_is_removed_not_kept() {
        let place = Place::new("older");
        let run = format!(r"{}\Run", place.1);
        write(&run, "Drift", &text(r#""C:\Apps\Drift\drift.exe" --hidden"#)).unwrap();
        let all = place.open();
        assert!(all.startup_on() && all.has(What::Startup));
        all.set_startup(false).unwrap();
        assert_eq!(read(&run, "Drift").unwrap(), None);
    }

    #[test]
    fn a_failed_change_leaves_nothing_behind() {
        let place = Place::new("failed");
        let all = place.open();
        let run = format!(r"{}\Run", place.1);
        let result = all.make(What::Startup, || {
            write(&run, "Drift", &text("half done")).unwrap();
            Err("no".into())
        });
        assert!(result.is_err() && !all.has(What::Startup));
        assert_eq!(read(&run, "Drift").unwrap(), None);
    }

    #[test]
    fn without_a_saved_original_nothing_changes() {
        let place = Place::new("nowhere");
        let all = Changes::at(place.0.with_extension("missing").join("changes.json"), &place.1, &ALL, "Drift", || true);
        let mut acted = false;
        assert!(all.make(What::Startup, || { acted = true; Ok(()) }).is_err());
        assert!(!acted && !all.has(What::Startup));
    }

    #[test]
    fn a_damaged_list_still_undoes_everything() {
        let place = Place::new("damaged");
        fs::write(&place.0, "{ not a list").unwrap();
        let run = format!(r"{}\Run", place.1);
        write(&run, "Drift", &text(r"C:\drift.exe")).unwrap();
        let all = place.open();
        assert!(all.has(What::Taskbar) && all.has(What::Startup));
        all.undo(|w| !w.temporary()).unwrap();
        assert_eq!(read(&run, "Drift").unwrap(), None);
    }

    #[test]
    fn the_two_apps_leave_each_others_startup_entry_alone() {
        let place = Place::new("two");
        let run = format!(r"{}\Run", place.1);
        write(&run, "Drift", &text(r"C:\drift.exe")).unwrap();
        let bar = || Changes::at(place.0.with_extension("bar"), &place.1, &ALL, "Drift Taskbar", || true);
        assert!(bar().on().is_empty() && !bar().startup_on());
        write(&run, "Drift Taskbar", &text(r"C:\drift-taskbar.exe --hidden")).unwrap();
        assert!(bar().startup_on() && listed(&place.0.with_extension("bar")) == [What::Startup]);
        fs::write(place.0.with_extension("bar"), "{ not a list").unwrap();
        fs::remove_file(place.0.with_extension("bak")).unwrap();
        assert_eq!(bar().on(), ALL.into_iter().filter(|w| *w != What::Size).collect::<Vec<_>>(), "nobody knows who made the taskbar small");
        bar().undo(|_| true).unwrap();
        assert!(read(&run, "Drift").unwrap().is_some() && read(&run, "Drift Taskbar").unwrap().is_none());
        let _ = fs::remove_file(place.0.with_extension("bar"));
    }

    #[test]
    fn a_taskbar_that_does_not_change_back_stays_on_the_list() {
        let place = Place::new("stuck");
        let all = Changes::at(place.0.clone(), &place.1, &ALL, "Drift", || false);
        all.make(What::Taskbar, || Ok(())).unwrap();
        assert!(all.undo(|_| true).is_err());
        assert_eq!(place.open().on(), [What::Taskbar], "the next program tries again");
        place.open().undo(|_| true).unwrap();
        assert!(place.open().on().is_empty());
    }

    #[test]
    fn quitting_keeps_the_startup_entry_and_blocks_new_changes() {
        let place = Place::new("quit");
        let all = place.open();
        all.set_startup(true).unwrap();
        all.close().unwrap();
        assert!(all.has(What::Startup));
        assert!(all.make(What::Taskbar, || Ok(())).is_err());
    }
}
