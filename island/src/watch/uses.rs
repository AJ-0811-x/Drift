//! Which app uses the microphone or the camera, and whether that is a call. Windows notes it in the registry and tells when it changes.
//! No sound and no picture is ever read here.
use super::apps::{self, Program};
use crate::now::{Call, Uses};
use std::os::windows::ffi::OsStrExt;
use windows::{
    core::{Result, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HWND, LPARAM, TRUE},
        System::{
            Registry::*,
            SystemInformation::GetTickCount64,
            Threading::CreateEventW,
        },
        UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible},
    },
};

const REAL: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
/// Tests write invented apps into this one.
const TEST: &str = r"Software\Drift Island test\ConsentStore";

/// Programs for calls, and what a person calls them. The name is the file without .exe, or a part of the name of a package.
const CALLS: [(&str, &str); 13] = [
    ("ms-teams", "Teams"),
    ("msteams", "Teams"),
    ("teams", "Teams"),
    ("zoom", "Zoom"),
    ("slack", "Slack"),
    ("discord", "Discord"),
    ("whatsapp", "WhatsApp"),
    ("webex", "Webex"),
    ("ciscocollabhost", "Webex"),
    ("atmgr", "Webex"),
    ("skype", "Skype"),
    ("telegram", "Telegram"),
    ("signal", "Signal"),
];
/// How the page of a call names itself in the title of a browser.
const PAGES: [(&str, &str); 8] = [
    ("Google Meet", "Google Meet"),
    ("Microsoft Teams", "Teams"),
    ("Zoom", "Zoom"),
    ("Webex", "Webex"),
    ("Discord", "Discord"),
    ("Slack", "Slack"),
    ("WhatsApp", "WhatsApp"),
    ("Jitsi Meet", "Jitsi Meet"),
];

/// The call app behind a program or a package.
fn call_app(key: &str) -> Option<&'static str> {
    let key = key.to_lowercase();
    match key.rsplit_once('#') {
        Some((_, file)) => CALLS.iter().find(|(name, _)| file.strip_suffix(".exe") == Some(name)),
        None => CALLS.iter().find(|(name, _)| key.split('_').next().is_some_and(|package| package.contains(name))),
    }
    .map(|(_, name)| *name)
}

const BROWSERS: [&str; 7] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "icewolf"];

/// Meet writes "Meet - abc-defg-hij", sometimes with a sign or a number before it.
fn meet_page(title: &str) -> bool {
    let plain = title.trim_start_matches(|c: char| !c.is_alphabetic());
    ["Meet - ", "Meet \u{2013} "].iter().any(|m| plain.starts_with(m))
}

/// The service whose page is open in a browser.
fn call_page(title: &str) -> Option<&'static str> {
    if meet_page(title) {
        return Some("Google Meet");
    }
    PAGES.iter().find(|(word, _)| title.contains(word)).map(|(_, name)| *name)
}

/// One line of the registry: an app, and when it began (ms since 1970).
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    key: String,
    start: u64,
}

impl Entry {
    /// The program itself, or None for a package.
    fn file(&self) -> Option<String> {
        self.key.contains('#').then(|| self.key.replace('#', r"\"))
    }

    fn is(&self, p: &Program) -> bool {
        match self.file() {
            Some(file) => file.eq_ignore_ascii_case(&p.file),
            None => p.family.eq_ignore_ascii_case(&self.key),
        }
    }
}

/// One of the two lists, and the promise of Windows to tell about it.
struct List {
    key: HKEY,
    event: HANDLE,
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text).encode_wide().chain([0]).collect()
}

impl List {
    fn new(root: &str, name: &str) -> Result<List> {
        unsafe {
            let (path, mut key) = (wide(&format!(r"{root}\{name}")), HKEY::default());
            RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, KEY_READ, &mut key).ok()?;
            let list = List { key, event: CreateEventW(None, false, false, None)? };
            list.listen();
            Ok(list)
        }
    }

    /// Windows tells only once.
    fn listen(&self) {
        let what = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC;
        let _ = unsafe { RegNotifyChangeKeyValue(self.key, true, what, Some(self.event), true) };
    }

    /// Everything that is in use now.
    fn read(&self) -> Vec<Entry> {
        let mut all = vec![];
        for name in children(self.key) {
            if name == "NonPackaged" {
                let mut sub = HKEY::default();
                if unsafe { RegOpenKeyExW(self.key, PCWSTR(wide(&name).as_ptr()), None, KEY_READ, &mut sub) } == ERROR_SUCCESS {
                    all.extend(children(sub).into_iter().filter_map(|key| entry(sub, key)));
                    let _ = unsafe { RegCloseKey(sub) };
                }
            } else {
                all.extend(entry(self.key, name));
            }
        }
        all
    }
}

impl Drop for List {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

fn children(key: HKEY) -> Vec<String> {
    let name = |i: u32| {
        let (mut text, mut n) = ([0u16; 512], 512);
        let done = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(text.as_mut_ptr())), &mut n, None, None, None, None) };
        (done == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&text[..n as usize]))
    };
    (0..).map_while(name).collect()
}

/// This app, if it uses the thing right now: then Windows has written no end.
fn entry(key: HKEY, name: String) -> Option<Entry> {
    let read = |value: &str| {
        let (mut time, mut size) = (0u64, 8);
        let done = unsafe { RegGetValueW(key, PCWSTR(wide(&name).as_ptr()), PCWSTR(wide(value).as_ptr()), RRF_RT_REG_QWORD, None, Some(&raw mut time as _), Some(&mut size)) };
        (done == ERROR_SUCCESS).then_some(time)
    };
    let (start, end) = (read("LastUsedTimeStart")?, read("LastUsedTimeStop")?);
    (start > 0 && end == 0).then(|| Entry { start: (start / 10_000).saturating_sub(11_644_473_600_000), key: name })
}

/// The call, when one of these apps is in one. A browser is when the title of a page says so. From then on the person can look at
/// other pages: the call goes on until the browser lets go of the microphone.
fn call_of<'a>(apps: impl IntoIterator<Item = &'a Entry>, windows: impl Fn(&Entry) -> Vec<(isize, String)>, old: Option<&Call>) -> Option<Call> {
    apps.into_iter().find_map(|e| {
        let (windows, known) = (windows(e), old.filter(|c| c.by == e.key));
        // Beside a call in Meet a page of Teams can be open, and that is not the call.
        let page = |(w, title): &(isize, String)| Some((*w, call_page(title).filter(|app| known.is_none_or(|c| c.app == *app))?.to_owned()));
        let (window, app) = match call_app(&e.key) {
            Some(app) => (windows.first().map_or(0, |(w, _)| *w), app.to_owned()),
            None => windows.iter().find_map(page).or_else(|| known.map(|c| (c.window, c.app.clone())))?,
        };
        Some(Call { app, by: e.key.clone(), since: e.start, window, ..Call::default() })
    })
}

/// The windows of a program with their titles, the front one first.
fn windows_of(app: &Entry) -> Vec<(isize, String)> {
    windows(&|p| app.is(p))
}

pub fn windows(right: &dyn Fn(&Program) -> bool) -> Vec<(isize, String)> {
    struct Look<'a>(&'a dyn Fn(&Program) -> bool, Vec<(isize, String)>);
    unsafe extern "system" fn next(w: HWND, look: LPARAM) -> BOOL {
        let look = &mut *(look.0 as *mut Look);
        let mut title = [0u16; 300];
        let n = GetWindowTextW(w, &mut title) as usize;
        if n > 0 && IsWindowVisible(w).as_bool() {
            let mut process = 0;
            GetWindowThreadProcessId(w, Some(&mut process));
            if Program::of(process).is_some_and(|p| (look.0)(&p)) {
                look.1.push((w.0 as isize, String::from_utf16_lossy(&title[..n])));
            }
        }
        TRUE
    }
    let mut look = Look(right, vec![]);
    let _ = unsafe { EnumWindows(Some(next), LPARAM(&raw mut look as isize)) };
    look.1
}

/// The browser window that shows a page of Meet with a room. Only windows with such a title are looked at closer.
pub fn meet() -> Option<isize> {
    unsafe extern "system" fn next(w: HWND, found: LPARAM) -> BOOL {
        let (mut title, mut process) = ([0u16; 64], 0);
        let n = GetWindowTextW(w, &mut title) as usize;
        if n > 0 && meet_page(&String::from_utf16_lossy(&title[..n])) && IsWindowVisible(w).as_bool() {
            GetWindowThreadProcessId(w, Some(&mut process));
            if Program::of(process).is_some_and(|p| BROWSERS.iter().any(|b| p.plays(b))) {
                *(found.0 as *mut Option<isize>) = Some(w.0 as isize);
                return false.into();
            }
        }
        TRUE
    }
    let mut found = None;
    let _ = unsafe { EnumWindows(Some(next), LPARAM(&raw mut found as isize)) };
    found
}

pub struct Privacy {
    microphone: List,
    camera: List,
}

impl Privacy {
    pub fn new(test: bool) -> Result<Privacy> {
        let root = if test { TEST } else { REAL };
        Ok(Privacy { microphone: List::new(root, "microphone")?, camera: List::new(root, "webcam")? })
    }

    /// The loop of the island waits for these too.
    pub fn events(&self) -> [HANDLE; 2] {
        [self.microphone.event, self.camera.event]
    }

    /// Who uses what, and the call when one of them is in one. `old` is the call that was there until now.
    /// Without `calls` no title of a window is read.
    pub fn read(&self, calls: bool, old: Option<&Call>) -> (Uses, Option<Call>) {
        self.microphone.listen(); // first, so nothing is missed between the two
        self.camera.listen();
        let start = drift_common::now().saturating_sub(unsafe { GetTickCount64() });
        // After a crash an app can stand there for ever. So it has to run, and it cannot be older than Windows.
        let real = |e: Entry| (e.start + 60_000 > start).then(|| Program::find(|p| e.is(p)).map(|p| (e, p))).flatten();
        let find = |list: &List| {
            let mut all: Vec<_> = list.read().into_iter().filter_map(real).collect();
            all.sort_by_key(|(e, _)| std::cmp::Reverse((old.is_some_and(|c| c.by == e.key), call_app(&e.key).is_some(), e.start)));
            all
        };
        let (microphone, camera) = (find(&self.microphone), find(&self.camera));
        let call = calls.then(|| call_of(microphone.iter().map(|(e, _)| e), windows_of, old)).flatten();
        let name = |all: Vec<(Entry, Program)>| all.first().and_then(|(_, p)| apps::name_of(p));
        (Uses { microphone: name(microphone), camera: name(camera) }, call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_for_calls_are_known_by_their_program_or_package() {
        assert_eq!(call_app(r"C:#Users#x#AppData#Roaming#Zoom#bin#Zoom.exe"), Some("Zoom"));
        assert_eq!(call_app(r"C:#Tools#ZoomIt.exe"), None, "a magnifier");
        assert_eq!(call_app("MSTeams_8wekyb3d8bbwe"), Some("Teams"));
        assert_eq!(call_app("5319275A.WhatsAppDesktop_cv1g1gvanyjgm"), Some("WhatsApp"));
        assert_eq!(call_app("Microsoft.WindowsCamera_8wekyb3d8bbwe"), None);
        assert_eq!(call_app(r"C:#Program Files#Google#Chrome#Application#chrome.exe"), None, "a browser needs a look at its title");
    }

    #[test]
    fn a_call_in_a_browser_is_known_by_the_title_of_its_page() {
        assert_eq!(call_page("Meet - abc-defg-hij - Google Chrome"), Some("Google Meet"));
        assert_eq!(call_page("\u{1f534} Meet \u{2013} Design review - Google Chrome"), Some("Google Meet"));
        assert_eq!(call_page("Design review | Microsoft Teams - Microsoft Edge"), Some("Teams"));
        assert_eq!(call_page("How to meet deadlines - Google Chrome"), None);
        assert_eq!(call_page("Online voice recorder - Google Chrome"), None);
        assert!(meet_page("Meet \u{2013} abc-defg-hij - Google Chrome") && !meet_page("Google Meet - Google Chrome"), "the start page is no room");
    }

    /// Looks at the real windows, says only yes or no.
    #[test]
    #[ignore]
    fn a_real_page_of_meet() {
        let start = std::time::Instant::now();
        println!("meet in front of a browser: {}, {:?}", meet().is_some(), start.elapsed());
    }

    #[test]
    fn a_call_in_a_browser_goes_on_while_the_person_looks_at_another_page() {
        let [chrome, recorder] = [("C:#chrome.exe", 5), ("C:#recorder.exe", 9)].map(|(key, start)| Entry { key: key.into(), start });
        let call = |apps: &[&Entry], title: &str, old: Option<&Call>| {
            let windows = |e: &Entry| if e.key == chrome.key { vec![(7, title.to_owned())] } else { vec![] };
            call_of(apps.iter().copied(), windows, old).map(|c| (c.app.clone(), c.since, c.window, c))
        };
        let (app, since, window, meet) = call(&[&recorder, &chrome], "Meet - abc-defg-hij - Google Chrome", None).expect("a recorder that runs too does not hide it");
        assert_eq!((app.as_str(), since, window), ("Google Meet", 5, 7));
        let (app, _, window, _) = call(&[&recorder, &chrome], "News - Google Chrome", Some(&meet)).expect("the browser still uses the microphone");
        assert_eq!((app.as_str(), window), ("Google Meet", 7));
        assert_eq!(call(&[&chrome], "Chat | Microsoft Teams", Some(&meet)).unwrap().0, "Google Meet", "another service is open beside it");
        assert!(call(&[&chrome], "News - Google Chrome", None).is_none(), "a browser that only records is in no call");
        assert!(call(&[&recorder], "Meet - abc-defg-hij - Google Chrome", Some(&meet)).is_none(), "the browser let go of the microphone");
    }

    #[test]
    fn an_app_in_use_is_one_without_an_end() {
        let run = |args: &[&str]| assert!(std::process::Command::new("reg").args(args).output().unwrap().status.success());
        let root = format!(r"HKCU\{TEST}");
        let me = std::env::current_exe().unwrap().to_string_lossy().replace('\\', "#");
        let ago = |ms: u64| ((drift_common::now() - ms + 11_644_473_600_000) * 10_000).to_string();
        let add = |key: &str, start: &str, stop: &str| {
            run(&["add", key, "/f", "/v", "LastUsedTimeStart", "/t", "REG_QWORD", "/d", start]);
            run(&["add", key, "/f", "/v", "LastUsedTimeStop", "/t", "REG_QWORD", "/d", stop]);
        };
        let (mine, gone) = (format!(r"{root}\microphone\NonPackaged\{me}"), format!(r"{root}\microphone\NonPackaged\C:#Gone#zoom.exe"));
        add(&mine, &ago(5000), &ago(1000));
        add(&gone, &ago(5000), "0");
        add(&format!(r"{root}\webcam\NonPackaged\{me}"), &ago(5000), &ago(1000));
        let p = Privacy::new(true).unwrap();
        let told = |i: usize| unsafe { windows::Win32::System::Threading::WaitForSingleObject(p.events()[i], 1000).0 == 0 };
        let first = p.read(true, None);
        add(&mine, &ago(3000), "0");
        let (heard, second) = (told(0), p.read(true, None));
        run(&["delete", r"HKCU\Software\Drift Island test", "/f"]);
        assert!(first.0 == Uses::default() && first.1.is_none(), "zoom.exe stands there, but it does not run");
        assert!(heard, "Windows told about the change");
        assert!(second.0.microphone.is_some() && second.0.camera.is_none() && second.1.is_none(), "this test, and it is no call");
    }
}
