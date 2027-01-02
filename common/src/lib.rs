//! What Drift and Drift Taskbar share.
#[cfg(windows)]
pub mod changes;
#[cfg(windows)]
pub mod keys;

use std::{
    io::Write,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub type Res<T> = Result<T, String>;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A separate profile for tests, so they never touch the real library or account.
pub fn test_dir() -> Option<PathBuf> {
    std::env::var_os("DRIFT_DATA").map(PathBuf::from)
}

/// Lets the menu be dark when the apps of this computer are dark. Windows has no public way for this. Without it the menu is white.
#[cfg(windows)]
pub unsafe fn dark_menus() {
    // Declared here, so that this package needs no more of the Windows packages.
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
        fn GetProcAddress(module: isize, name: usize) -> Option<unsafe extern "system" fn()>;
    }
    let name: Vec<u16> = "uxtheme.dll\0".encode_utf16().collect();
    let themes = LoadLibraryExW(name.as_ptr(), 0, 0x800); // only from System32
    if themes == 0 {
        return;
    }
    if let (Some(prefer), Some(flush)) = (GetProcAddress(themes, 135), GetProcAddress(themes, 136)) {
        let prefer: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(prefer);
        prefer(1); // as the system wants it
        flush();
    }
}

/// The same folder as Tauri's app_local_data_dir, for programs that run without Tauri.
#[cfg(windows)]
pub fn data_dir() -> Option<PathBuf> {
    test_dir().or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("app.drift.wallpaper")))
}

/// Another program can hold a file for a moment, for example to look for viruses. Without waiting it would count as empty.
pub fn wait_for(file: &Path) {
    let held = || std::fs::read(file).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
    for _ in 0..20 {
        if !held() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// First into a second file, and down to the disk, or a power cut can leave half a file or one full of zeros.
pub fn put(file: &Path, text: &[u8]) -> std::io::Result<()> {
    let tmp = file.with_extension("tmp");
    let mut to = std::fs::File::create(&tmp)?;
    to.write_all(text).and_then(|_| to.sync_all())?;
    drop(to);
    std::fs::rename(tmp, file)
}

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
    UI::WindowsAndMessaging::{GetWindowLongW, GetWindowRect, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT},
};

/// The edges a person sees. None for minimised windows, other desktops, and overlays like NVIDIA's,
/// which cover the whole screen without showing anything.
#[cfg(windows)]
pub fn edges(w: HWND) -> Option<RECT> {
    let skip = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    unsafe {
        if IsIconic(w) != 0 || GetWindowLongW(w, GWL_EXSTYLE) as u32 & skip != 0 {
            return None;
        }
        let mut cloaked = 0u32;
        let mut r: RECT = std::mem::zeroed();
        let fine = DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as _, 4) == 0
            && DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut RECT as _, std::mem::size_of::<RECT>() as u32) == 0;
        (fine && cloaked == 0).then_some(r)
    }
}

/// What a screenshot tool lays over a screen while an area is marked: on top, no place on the taskbar, covers the whole screen,
/// and unlike a lasting overlay it takes the mouse. `edges` skips it, because it is a tool window.
pub fn is_cover(ex: u32, window: [i32; 4], screen: [i32; 4]) -> bool {
    const TRANSPARENT: u32 = 0x20;
    const TOOL: u32 = 0x80;
    const TOPMOST: u32 = 0x8;
    const LAYERED: u32 = 0x8_0000;
    let covers = window[0] <= screen[0] && window[1] <= screen[1] && window[2] >= screen[2] && window[3] >= screen[3];
    covers && ex & (TOPMOST | TOOL | TRANSPARENT | LAYERED) == TOPMOST | TOOL
}

/// Is this window such a cover of this screen, and really seen?
#[cfg(windows)]
pub fn covers(w: HWND, screen: [i32; 4]) -> bool {
    unsafe {
        let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
        let (mut cloaked, mut r): (u32, RECT) = (0, std::mem::zeroed());
        IsWindowVisible(w) != 0
            && GetWindowRect(w, &mut r) != 0
            && is_cover(ex, [r.left, r.top, r.right, r.bottom], screen)
            && { DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as _, 4); cloaked == 0 }
    }
}

#[cfg(windows)]
pub use bar::*;

/// Drift Taskbar is an app of its own. It keeps what was chosen in taskbar.json. Drift reads that file, and
/// asks for something else with WM_COPYDATA: a Wish as JSON. The answer is 1 when it is done.
#[cfg(windows)]
mod bar {
    use crate::{changes::wide, put, test_dir, Res};
    use serde::{de::DeserializeOwned, Deserialize, Serialize};
    use serde_json::{json, Value};
    use std::{fs, io::ErrorKind, path::Path};
    use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::FindWindowW};

    pub const LOOKS: [&str; 4] = ["standard", "rounded", "dock", "glass"];
    /// How long a trial lasts, unless the command line asks for another time.
    pub const TRY_MINUTES: u32 = 10;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Wish {
        pub look: String,
        /// Means nothing for Glass, which always hides.
        pub autohide: bool,
        /// Windows' own small taskbar. Means nothing for Glass either.
        #[serde(default)]
        pub small: bool,
        /// Glass moves also when animations are off in Windows.
        #[serde(default)]
        pub motion: bool,
        #[serde(default)]
        pub parts: Parts,
    }

    impl Default for Wish {
        fn default() -> Wish {
            Wish { look: LOOKS[0].into(), autohide: false, small: false, motion: false, parts: Parts::default() }
        }
    }

    /// What Glass shows. All of it at the start.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Parts {
        pub start: bool,
        pub bin: bool,
        /// The temperature of the processor, or how busy it is.
        pub heat: bool,
        /// Lists the hidden icons.
        pub arrow: bool,
        /// Connection, sound and battery.
        pub signs: bool,
        /// Date and time.
        pub clock: bool,
        /// Every open app on every screen. Without it an app is only where it has a window.
        pub everywhere: bool,
        /// How big the icons are when there is room, for a screen at 100 %.
        #[serde(deserialize_with = "icon")]
        pub icon: u32,
    }

    /// The size of the icons as it always was, and what one can choose.
    pub const ICON: u32 = 52;
    pub const ICONS: std::ops::RangeInclusive<u32> = 32..=72;

    /// Anything strange is the usual size. It never costs the person the rest of what they chose.
    fn icon<'a, D: serde::Deserializer<'a>>(from: D) -> Result<u32, D::Error> {
        let size = Value::deserialize(from)?.as_f64().map(|v| v.round() as u32);
        Ok(size.filter(|v| ICONS.contains(v)).unwrap_or(ICON))
    }

    impl Default for Parts {
        fn default() -> Parts {
            Parts { start: true, bin: true, heat: true, arrow: true, signs: true, clock: true, everywhere: true, icon: ICON }
        }
    }

    impl Wish {
        /// The same with another look. Glass always hides, so the check mark for hiding does not wait behind it.
        pub fn with(self, look: &str) -> Wish {
            Wish { look: look.into(), autohide: self.autohide && look != "glass", ..self }
        }

        /// The normal Windows taskbar.
        pub fn plain(&self) -> bool {
            self.look == LOOKS[0] && !self.autohide
        }

        pub fn valid(&self) -> bool {
            LOOKS.contains(&self.look.as_str())
        }
    }

    /// A look on trial, and when the one from before comes back.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Trial {
        #[serde(flatten)]
        pub wish: Wish,
        pub until: u64,
    }

    /// What Drift and the command line send to Drift Taskbar.
    #[derive(Debug, Serialize, Deserialize)]
    pub struct Request {
        #[serde(flatten)]
        pub wish: Wish,
        /// Try it for so many minutes. 0 keeps it for good. Without it nothing changes about a trial that is on.
        pub minutes: Option<f64>,
    }

    fn read(dir: &Path, name: &str) -> Option<Value> {
        serde_json::from_slice(&fs::read(dir.join(name)).ok()?).ok()
    }

    /// What nobody could read is not thrown away: a damaged file is put aside, and one that another program holds stays as it is.
    pub fn save_json<T: DeserializeOwned>(dir: &Path, name: &str, text: String) -> Res<()> {
        let file = dir.join(name);
        let free = match fs::read(&file) {
            Ok(old) if serde_json::from_slice::<T>(&old).is_err() => fs::rename(&file, file.with_extension("damaged.json")),
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        free.and_then(|_| put(&file, text.as_bytes())).map_err(|e| format!("Drift Taskbar could not save your choice: {e}"))
    }

    /// What was chosen last. Before 0.2.3 Drift kept that in its library.
    pub fn saved_wish(dir: &Path) -> Wish {
        let old = || read(dir, "library.json").map(|l| json!({"look": l["taskbar"], "autohide": l["autohide"] == true}));
        let wish = read(dir, "taskbar.json").or_else(old).and_then(|v| serde_json::from_value::<Wish>(v).ok());
        wish.filter(Wish::valid).unwrap_or_default()
    }

    /// Only Drift Taskbar writes this file. A trial is noted next to what was chosen before, so it never outlives the program.
    /// The problem is for Drift, when it asked for something that did not work.
    pub fn save_wish(dir: &Path, wish: &Wish, trial: Option<&Trial>, problem: Option<&str>) -> Res<()> {
        let text = json!({"look": wish.look, "autohide": wish.autohide, "motion": wish.motion, "parts": wish.parts, "trying": trial, "problem": problem}).to_string();
        save_json::<Wish>(dir, "taskbar.json", text)
    }

    /// An app that stays on the dock, also when it is closed: its name, what to open, and how its windows are known, by id or by program.
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct Pin {
        pub name: String,
        pub open: String,
        pub id: String,
        pub exe: String,
        /// Where its icon is when it has one of its own: a file, a comma and a number.
        #[serde(default)]
        pub icon: String,
    }

    /// The apps that are pinned to the dock, in their order. None before the first start of the dock, and when the file is damaged.
    /// An empty list is a real choice: the person unpinned everything.
    pub fn saved_pins(dir: &Path) -> Option<Vec<Pin>> {
        serde_json::from_value(read(dir, "dock.json")?).ok()
    }

    pub fn save_pins(dir: &Path, pins: &[Pin]) -> Res<()> {
        save_json::<Vec<Pin>>(dir, "dock.json", json!(pins).to_string())
    }

    /// The free widgets. Each one as it stands in the file: another version may know kinds that this one does not, and they must not get lost.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Desk {
        pub version: u32,
        pub widgets: Vec<Value>,
        #[serde(flatten)]
        pub rest: serde_json::Map<String, Value>,
    }

    /// Empty before the first widget, and when the file is damaged. An error when another program holds it: then ask again, or the next save loses all of them.
    pub fn saved_desk(dir: &Path) -> std::io::Result<Desk> {
        let text = match fs::read(dir.join("widgets.json")) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            text => text.unwrap_or_default(),
        };
        Ok(serde_json::from_slice(&text).unwrap_or(Desk { version: 1, widgets: Vec::new(), rest: Default::default() }))
    }

    pub fn save_desk(dir: &Path, desk: &Desk) -> Res<()> {
        save_json::<Desk>(dir, "widgets.json", json!(desk).to_string())
    }

    pub fn saved_trial(dir: &Path) -> Option<Trial> {
        serde_json::from_value(read(dir, "taskbar.json")?["trying"].take()).ok()
    }

    pub fn saved_problem(dir: &Path) -> Option<String> {
        read(dir, "taskbar.json")?["problem"].as_str().map(String::from)
    }

    pub fn taskbar_class() -> Vec<u16> {
        wide(if test_dir().is_some() { "Drift Taskbar test" } else { "Drift Taskbar" })
    }

    /// The hidden window of the Drift Taskbar that runs. Null when there is none.
    pub fn taskbar_window() -> HWND {
        unsafe { FindWindowW(taskbar_class().as_ptr(), std::ptr::null()) }
    }

    #[test]
    fn the_pins_survive_a_save_and_a_damaged_file_counts_as_none() {
        let dir = std::env::temp_dir().join(format!("drift-pins-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(saved_pins(&dir), None, "the first start");
        let chrome = Pin { name: "Google Chrome".into(), open: r"C:\Chrome.lnk".into(), id: "Chrome".into(), exe: r"C:\chrome.exe".into(), icon: r"C:\Profile 3\Google Profile.ico,0".into() };
        let pins = vec![chrome, Pin { open: r"shell:AppsFolder\Mail!App".into(), ..Pin::default() }];
        save_pins(&dir, &pins).unwrap();
        assert_eq!(saved_pins(&dir), Some(pins), "in their order");
        save_pins(&dir, &[]).unwrap();
        assert_eq!(saved_pins(&dir), Some(vec![]), "everything unpinned is a choice, not a first start");
        fs::write(dir.join("dock.json"), r#"[{"name":"Mail","open":"a","id":"","exe":"b"}]"#).unwrap();
        assert_eq!(saved_pins(&dir).map(|p| p[0].name.clone()), Some("Mail".into()), "a list from before pins had icons");
        fs::write(dir.join("dock.json"), r#"[{"name":"Chro"#).unwrap();
        assert_eq!(saved_pins(&dir), None, "damaged");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nobody_ever_sees_half_a_file() {
        let dir = std::env::temp_dir().join(format!("drift-half-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (file, texts, over) = (dir.join("a.json"), ["a", "b"].map(|t| t.repeat(50_000)), std::sync::atomic::AtomicBool::new(false));
        put(&file, texts[0].as_bytes()).unwrap();
        let half = || fs::read_to_string(&file).ok().filter(|t| !texts.contains(t)).map(|t| t.len());
        let (seen, done) = std::thread::scope(|s| {
            let reader = s.spawn(|| {
                let mut seen = None;
                while seen.is_none() && !over.load(std::sync::atomic::Ordering::SeqCst) {
                    seen = half();
                }
                seen
            });
            let done = (0..200).try_for_each(|n| put(&file, texts[n % 2].as_bytes()));
            over.store(true, std::sync::atomic::Ordering::SeqCst);
            (reader.join().unwrap(), done)
        });
        fs::remove_dir_all(&dir).unwrap();
        assert!(seen.is_none() && done.is_ok(), "somebody saw {seen:?} of 50000 letters, {done:?}");
    }

    #[test]
    fn choices_that_nobody_could_read_are_not_lost() {
        let dir = std::env::temp_dir().join(format!("drift-unread-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (file, start) = (dir.join("taskbar.json"), || save_wish(&dir, &saved_wish(&dir), None, None)); // as at every start
        for damaged in ["\0\0\0\0", "", r#"{"look":7}"#] {
            fs::write(&file, damaged).unwrap();
            start().unwrap();
            assert_eq!(fs::read_to_string(dir.join("taskbar.damaged.json")).ok().as_deref(), Some(damaged), "it is put aside");
            assert!(saved_wish(&dir).plain());
        }
        let mine = Wish { look: "glass".into(), motion: true, ..Wish::default() };
        save_wish(&dir, &mine, None, None).unwrap();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 4).open(&file).unwrap(); // nobody can read it, but replace it
        assert!(saved_wish(&dir).plain() && start().is_err());
        drop(held);
        assert_eq!(saved_wish(&dir), mine, "the usual choices were not written over it");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_look_moves_from_the_library_to_its_own_file() {
        let dir = std::env::temp_dir().join(format!("drift-move-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(saved_wish(&dir).plain(), "a new computer");
        fs::write(dir.join("library.json"), r#"{"items":[],"taskbar":"dock"}"#).unwrap();
        assert_eq!(saved_wish(&dir), Wish { look: "dock".into(), ..Wish::default() }, "from 0.1.x, without auto-hide");
        fs::write(dir.join("library.json"), r#"{"taskbar":"rounded","autohide":true}"#).unwrap();
        let old = saved_wish(&dir);
        assert_eq!(old, Wish { look: "rounded".into(), autohide: true, ..Wish::default() }, "from 0.2.2");
        let dock = Wish { look: "dock".into(), ..old.clone() };
        save_wish(&dir, &dock, None, Some("no")).unwrap();
        assert_eq!((saved_wish(&dir).look.as_str(), saved_problem(&dir).as_deref()), ("dock", Some("no")), "its own file wins");
        let trial = Trial { wish: old, until: 5 };
        save_wish(&dir, &dock, Some(&trial), None).unwrap();
        assert_eq!((saved_wish(&dir), saved_trial(&dir)), (dock, Some(trial)), "a trial does not replace what was chosen");
        let glass = Wish { look: "glass".into(), motion: true, parts: Parts { clock: false, ..Parts::default() }, ..Wish::default() };
        save_wish(&dir, &glass, None, None).unwrap();
        assert_eq!(saved_wish(&dir), glass);
        assert!(!Wish { look: "dock".into(), autohide: true, ..Wish::default() }.with("glass").autohide, "Glass hides in its own way");
        assert!(!glass.plain() && Wish { motion: true, ..Wish::default() }.plain(), "how Glass moves changes nothing about a normal taskbar");
        fs::write(dir.join("taskbar.json"), r#"{"look":"neon","autohide":true}"#).unwrap();
        assert!(saved_wish(&dir).plain(), "an unknown look");
        for (icon, size) in [("", 52), (r#","icon":64"#, 64), (r#","icon":63.7"#, 64), (r#","icon":31"#, 52), (r#","icon":73"#, 52), (r#","icon":-40"#, 52), (r#","icon":1e99"#, 52), (r#","icon":"big""#, 52), (r#","icon":null"#, 52), (r#","icon":[60]"#, 52)] {
            fs::write(dir.join("taskbar.json"), format!(r#"{{"look":"glass","autohide":false,"parts":{{"clock":false{icon}}}}}"#)).unwrap();
            assert_eq!(saved_wish(&dir).parts, Parts { clock: false, icon: size, ..Parts::default() }, "the file says {icon}, and the clock stays off");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
