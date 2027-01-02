//! Which app uses the microphone or the camera, and whether that is a call. Windows notes it in the registry and tells when it changes.
//! No sound and no picture is ever read here.
use super::apps::{self, Program};
use crate::now::{Back, Call, Uses};
use std::os::windows::ffi::OsStrExt;
use windows::{
    core::{Result, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, E_ACCESSDENIED, HANDLE, HWND, LPARAM, TRUE},
        Security::TOKEN_QUERY,
        System::{
            Registry::*,
            SystemInformation::GetTickCount64,
            Threading::{CreateEventW, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOPMOST},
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

/// What browsers write behind the name of a page.
const NAMES: [&str; 10] = ["google chrome", "microsoft edge", "mozilla firefox", "chrome", "edge", "firefox", "brave", "opera", "vivaldi", "icewolf"];

const MEET: [&str; 2] = ["Meet - ", "Meet \u{2013} "];

/// Meet writes "Meet - abc-defg-hij", sometimes with a sign or a number before it.
fn meet_page(title: &str) -> bool {
    let plain = title.trim_start_matches(|c: char| !c.is_alphabetic());
    MEET.iter().any(|m| plain.starts_with(m))
}

/// The code of the room, or the name of the meeting, from the title of its page. What the browser writes behind it is not the same in a window and a tab.
/// shortcut: of a name only the part before the first dash, so two meetings "Team - a" and "Team - b" within 10 minutes are one; cut better when somebody has that.
pub fn room(title: &str) -> Option<String> {
    let plain = title.trim_start_matches(|c: char| !c.is_alphabetic());
    let text = MEET.iter().find_map(|m| plain.strip_prefix(m))?;
    let text = [" - ", " \u{2013} ", " \u{2014} "].iter().fold(text, |t, dash| t.split(dash).next().unwrap_or(t));
    let text = text.rsplit_once(" and ").filter(|(_, more)| more.contains(" more page")).map_or(text, |(name, _)| name).trim();
    let says = text.to_lowercase().replace('\u{200b}', ""); // Edge has one in its name
    // "Meet - Google Chrome" has no room, "Edge cases" is one. The whole text counts.
    let browser = NAMES.iter().chain(&RECORDS).any(|name| says == *name);
    (!text.is_empty() && !browser).then(|| text.to_owned())
}

/// The service whose page is open in a browser.
fn call_page(title: &str) -> Option<&'static str> {
    if meet_page(title) {
        return Some("Google Meet");
    }
    PAGES.iter().find(|(word, _)| title.contains(word)).map(|(_, name)| *name)
}

/// A browser says this in the name of a tab that uses one of them now. It says only one thing: a tab that shares the screen no longer says that it records.
/// "Tab content shared" is not here: that is the tab being shown, not the one with the call.
/// shortcut: English only. In another language, and in Firefox, only a room of Meet is found behind other tabs; add the words when somebody needs them.
const RECORDS: [&str; 3] = ["microphone recording", "camera recording", "desktop content shared"];

/// The service whose call a tab behind others can hold, and whether the browser says that this very tab uses the microphone or the camera, or shares the screen.
pub fn tab_call(name: &str) -> Option<(&'static str, bool)> {
    let says = name.to_lowercase();
    call_page(name).filter(|app| tab_of(app, name)).map(|app| (app, RECORDS.iter().any(|r| says.contains(r))))
}

/// A tab with a call that was found behind others: the browser, its window and the service.
pub struct Tab {
    pub by: String,
    pub window: isize,
    pub app: &'static str,
    pub room: Option<String>,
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

/// The call, when one of these apps is in one. A browser is when the title of a page says so, or a tab behind others that was looked for.
/// From then on the person can look at other pages: the call goes on until the browser lets go of the microphone and the camera.
fn call_of<'a>(apps: impl IntoIterator<Item = &'a Entry>, windows: impl Fn(&Entry) -> Vec<(isize, String)>, old: Option<&Call>, tab: Option<&Tab>) -> Option<Call> {
    apps.into_iter().find_map(|e| {
        let (windows, known) = (windows(e), old.filter(|c| c.by == e.key));
        // Beside a call in Meet a page of Teams can be open, and that is not the call.
        let page = |(w, title): &(isize, String)| Some((*w, call_page(title).filter(|app| known.is_none_or(|c| c.app == *app))?.to_owned(), room(title)));
        let (front, tab) = (windows.iter().find_map(page), tab.filter(|t| t.by == e.key));
        let blind = known.map_or(front.is_none(), |c| c.blind);
        let ((window, app, room), blind) = match call_app(&e.key) {
            Some(app) => ((windows.first().map_or(0, |(w, _)| *w), app.to_owned(), None), false),
            None => (front.or_else(|| known.map(|c| (c.window, c.app.clone(), None))).or_else(|| tab.map(|t| (t.window, t.app.into(), t.room.clone())))?, blind),
        };
        Some(Call { app, by: e.key.clone(), since: e.start, used: true, blind, window, room, ..Call::default() })
    })
}

/// The windows of a program with their titles, the front one first.
fn windows_of(app: &Entry) -> Vec<(isize, String)> {
    windows(&|p| app.is(p))
}

/// All windows of this browser, also minimized ones and those on another screen.
pub fn windows_by(by: &str) -> Vec<isize> {
    windows_of(&Entry { key: by.into(), start: 0 }).into_iter().map(|(w, _)| w).collect()
}

/// The program of this window has more rights than we have. Then Windows lets us read its title, but not its tabs.
pub fn above_us(window: isize) -> bool {
    let (mut process, mut token) = (0, HANDLE::default());
    unsafe {
        GetWindowThreadProcessId(HWND(window as _), Some(&mut process));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else { return false };
        let asked = OpenProcessToken(p, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(p);
        if asked.is_ok() {
            let _ = CloseHandle(token);
        }
        asked.is_err_and(|e| e.code() == E_ACCESSDENIED)
    }
}

/// The name of the program behind a line of the registry.
pub fn name_by(by: &str) -> Option<String> {
    let app = Entry { key: by.into(), start: 0 };
    apps::name_of(&Program::find(|p| app.is(p))?)
}

/// The call is a page in a browser, and no app of its own.
pub fn in_browser(call: &Call) -> bool {
    call_app(&call.by).is_none()
}

fn browses(p: &Program) -> bool {
    BROWSERS.iter().any(|b| p.plays(b))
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

/// The window the person works in, its title, and whether it is T3 Code. None for our own ones and for what belongs to Windows: the desktop, the taskbar, the start menu.
pub fn in_front() -> Option<(isize, String, bool)> {
    unsafe {
        let (w, mut title, mut class, mut process) = (GetForegroundWindow(), [0u16; 300], [0u16; 64], 0);
        let n = GetWindowTextW(w, &mut title) as usize;
        let c = GetClassNameW(w, &mut class) as usize;
        GetWindowThreadProcessId(w, Some(&mut process));
        if n == 0 || process == std::process::id() {
            return None;
        }
        let file = Program::of(process).map(|p| p.file.to_lowercase()).unwrap_or_default();
        let windows = file.contains(r"\windows\systemapps\") || file.ends_with(r"\explorer.exe") && String::from_utf16_lossy(&class[..c]) != "CabinetWClass";
        (!windows).then(|| (w.0 as isize, String::from_utf16_lossy(&title[..n]), file.rsplit('\\').next().is_some_and(|f| f.starts_with("t3 code"))))
    }
}

/// The process and the thread of a window. Zeros when it is gone.
pub fn owner(window: isize) -> [u32; 2] {
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(HWND(window as _), Some(&mut process)) };
    [process, thread]
}

/// Whether the window is still there and still the same one.
pub fn still(back: &Back) -> bool {
    back.owner != [0; 2] && owner(back.window) == back.owner
}

/// The browser window that shows a page of Meet, and its room. Only windows with such a title are looked at closer.
pub fn meet() -> Option<(isize, Option<String>)> {
    unsafe extern "system" fn next(w: HWND, found: LPARAM) -> BOOL {
        let (mut title, mut process) = ([0u16; 300], 0);
        let n = GetWindowTextW(w, &mut title) as usize;
        let title = String::from_utf16_lossy(&title[..n]);
        if n > 0 && meet_page(&title) && IsWindowVisible(w).as_bool() {
            GetWindowThreadProcessId(w, Some(&mut process));
            if Program::of(process).is_some_and(|p| browses(&p)) {
                *(found.0 as *mut Option<(isize, Option<String>)>) = Some((w.0 as isize, room(&title)));
                return false.into();
            }
        }
        TRUE
    }
    let mut found = None;
    let _ = unsafe { EnumWindows(Some(next), LPARAM(&raw mut found as isize)) };
    found
}

/// The windows in which a call can show its buttons: all of its app, or of a browser only the one with the page of the call in front.
pub fn places(by: &str, app: &str) -> Vec<isize> {
    if by.is_empty() {
        return meet().into_iter().map(|(w, _)| w).collect();
    }
    let own = call_app(by).is_some();
    let all = windows_of(&Entry { key: by.into(), start: 0 });
    all.into_iter().filter(|(_, title)| own || call_page(title) == Some(app)).map(|(w, _)| w).collect()
}

/// The windows of the browser a call runs in, and whether its page is the one in front there. None for an app with windows of its own.
pub fn browser(by: &str, app: &str) -> Option<Vec<(isize, bool)>> {
    if call_app(by).is_some() {
        return None;
    }
    let browser = Entry { key: by.into(), start: 0 };
    let all = windows(&|p| if by.is_empty() { browses(p) } else { browser.is(p) });
    Some(all.into_iter().map(|(w, title)| (w, tab_of(app, &title))).collect())
}

/// Whether this is the name of the tab with the call. The browser writes the title of the page first, and then what else it has to say.
pub fn tab_of(app: &str, name: &str) -> bool {
    if app == "Google Meet" { meet_page(name) } else { call_page(name) == Some(app) }
}

/// What the name of such a tab holds in any case.
pub fn tab_words(app: &str) -> Vec<&'static str> {
    if app == "Google Meet" { MEET.to_vec() } else { PAGES.iter().filter(|(_, name)| *name == app).map(|(word, _)| *word).collect() }
}

/// The same for all services.
pub fn all_tab_words() -> Vec<&'static str> {
    MEET.into_iter().chain(PAGES.map(|(word, _)| word)).collect()
}

/// The small windows of the browser that float over all others: Meet opens one when the person goes to another tab.
pub fn floating(by: &str) -> Vec<isize> {
    unsafe extern "system" fn next(w: HWND, all: LPARAM) -> BOOL {
        if IsWindowVisible(w).as_bool() && GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
            (*(all.0 as *mut Vec<HWND>)).push(w);
        }
        TRUE
    }
    let (mut all, browser) = (vec![], Entry { key: by.into(), start: 0 });
    let _ = unsafe { EnumWindows(Some(next), LPARAM(&raw mut all as isize)) };
    let of = |w: &HWND| {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(*w, Some(&mut process)) };
        Program::of(process).is_some_and(|p| if by.is_empty() { browses(&p) } else { browser.is(&p) })
    };
    all.into_iter().filter(of).map(|w| w.0 as isize).collect()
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
    /// Without `calls` no title of a window is read. Last the browsers that use one of them: a tab behind others can hold a call.
    pub fn read(&self, calls: bool, old: Option<&Call>, tab: Option<&Tab>) -> (Uses, Option<Call>, Vec<String>) {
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
        // An app for calls shows its camera in its settings too. A browser with a page of a call is in one also with the camera alone.
        let films = || camera.iter().filter(|(_, p)| browses(p));
        let call = calls.then(|| call_of(microphone.iter().chain(films()).map(|(e, _)| e), windows_of, old, tab)).flatten();
        // The camera of a browser may run for longer than the microphone. That of an app may be from its settings.
        let first = |c: &Call| films().filter(|(e, _)| e.key == c.by).map(|(e, _)| e.start.min(c.since)).min();
        let call = call.map(|c| Call { speaks: microphone.iter().any(|(e, _)| e.key == c.by), since: first(&c).unwrap_or(c.since), ..c });
        let mut browsers: Vec<_> = microphone.iter().filter(|(_, p)| browses(p)).chain(films()).map(|(e, _)| e.key.clone()).collect();
        browsers.sort();
        browsers.dedup();
        let name = |all: Vec<(Entry, Program)>| all.first().and_then(|(_, p)| apps::name_of(p));
        (Uses { microphone: name(microphone), camera: name(camera) }, call, browsers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_back_leads_only_to_the_same_window() {
        use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
        let window = unsafe { CreateWindowExW(Default::default(), w!("STATIC"), w!("Letter"), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        let number = window.0 as isize;
        let back = |owner| Back { window: number, owner, ..Back::default() };
        let [process, thread] = owner(number);
        assert_eq!(process, std::process::id());
        assert!(still(&back([process, thread])));
        assert!(!still(&back([process + 4, thread])), "another program has the number now");
        assert!(!still(&back([process, thread + 4])), "another thread has the number now");
        unsafe { DestroyWindow(window) }.unwrap();
        assert!(!still(&back([process, thread])), "closed");
        assert!(!still(&back(owner(number))), "closed before it was noted");
    }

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

    #[test]
    fn the_tab_of_the_call_is_known_by_the_start_of_its_name() {
        assert!(tab_of("Google Meet", "Meet \u{2013} abc-defg-hij - Camera and microphone recording"));
        assert!(!tab_of("Google Meet", "Google Meet"), "the start page after the call");
        assert!(!tab_of("Google Meet", "How we meet - a blog"));
        assert!(tab_of("Teams", "Design review | Microsoft Teams") && !tab_of("Teams", "Meet - abc-defg-hij"));
        assert!(!tab_words("Google Meet").is_empty() && tab_words("Teams") == ["Microsoft Teams"]);
    }

    #[test]
    fn a_room_is_the_same_in_a_window_and_in_a_tab() {
        for title in ["Meet - abc-defg-hij - Google Chrome", "\u{1f534} Meet \u{2013} abc-defg-hij - Microphone recording", "Meet - abc-defg-hij and 3 more pages - Personal - Microsoft\u{200b} Edge", "Meet - abc-defg-hij \u{2014} Mozilla Firefox"] {
            assert_eq!(room(title).as_deref(), Some("abc-defg-hij"), "{title}");
        }
        assert_eq!(room("Meet \u{2013} Design and more - Google Chrome").as_deref(), Some("Design and more"));
        for name in ["Operations sync", "Knowledge sharing", "Edge cases", "Chrome review", "Brave new plan"] {
            assert_eq!(room(&format!("Meet - {name} - Google Chrome")).as_deref(), Some(name));
        }
        for none in ["Meet - Google Chrome", "Meet - Microsoft\u{200b} Edge", "Meet - Camera recording", "Meet - ", "Google Meet - Google Chrome", "Chat | Microsoft Teams"] {
            assert_eq!(room(none), None, "{none}");
        }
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
            call_of(apps.iter().copied(), windows, old, None).map(|c| (c.app.clone(), c.since, c.window, c))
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
    fn a_call_begins_from_a_tab_behind_others() {
        let [chrome, recorder] = [("C:#chrome.exe", 5), ("C:#recorder.exe", 9)].map(|(key, start)| Entry { key: key.into(), start });
        let (app, sure) = tab_call("Meet - abc-defg-hij - Desktop content shared").expect("the screen is shared from a tab behind");
        assert!(sure);
        let found = Tab { by: chrome.key.clone(), window: 7, app, room: Some("abc-defg-hij".into()) };
        let call = |apps: &[&Entry], title: &str, old: Option<&Call>| call_of(apps.iter().copied(), |_: &Entry| vec![(3, title.to_owned())], old, Some(&found));
        let behind = call(&[&recorder, &chrome], "Repository - Google Chrome", None).expect("another page is in front");
        assert_eq!((behind.app.as_str(), behind.since, behind.window, behind.blind), ("Google Meet", 5, 7, true));
        assert_eq!(behind.room, found.room);
        let front = call(&[&chrome], "Meet - abc-defg-hij - Google Chrome", None).unwrap();
        assert_eq!((front.window, front.blind), (3, false), "its page is in front");
        let on = call(&[&chrome], "Repository - Google Chrome", Some(&Call { over: 9, ..behind })).unwrap();
        assert!(on.blind, "it took another microphone, and still nobody saw its button");
        assert!(call(&[&recorder], "Repository", None).is_none(), "the browser let go in the meantime");
    }

    #[test]
    fn a_tab_says_whether_it_can_hold_a_call() {
        assert_eq!(tab_call("Meet - abc-defg-hij - Microphone recording"), Some(("Google Meet", true)));
        assert_eq!(tab_call("Meet \u{2013} Design review - Camera and microphone recording"), Some(("Google Meet", true)));
        assert_eq!(tab_call("Design review | Microsoft Teams - Camera recording"), Some(("Teams", true)));
        assert_eq!(tab_call("Design review | Microsoft Teams - Desktop content shared"), Some(("Teams", true)));
        assert_eq!(tab_call("Meet - abc-defg-hij - Tab content shared"), Some(("Google Meet", false)), "it is shown to others, the call is in another tab");
        assert_eq!(tab_call("Chat | Microsoft Teams"), Some(("Teams", false)));
        assert_eq!(tab_call("Recording of a review | Microsoft Teams"), Some(("Teams", false)), "a film of a call");
        for none in ["Google Meet - Camera recording", "How we meet - a blog", "Online voice recorder - Microphone recording"] {
            assert_eq!(tab_call(none), None, "{none}");
        }
        assert!(["Meet - a", "Chat | Microsoft Teams", "Zoom"].iter().all(|name| all_tab_words().iter().any(|w| name.contains(w))));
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
        let first = p.read(true, None, None);
        add(&mine, &ago(3000), "0");
        let (heard, second) = (told(0), p.read(true, None, None));
        run(&["delete", r"HKCU\Software\Drift Island test", "/f"]);
        assert!(first.0 == Uses::default() && first.1.is_none(), "zoom.exe stands there, but it does not run");
        assert!(heard, "Windows told about the change");
        assert!(second.0.microphone.is_some() && second.0.camera.is_none() && second.1.is_none(), "this test, and it is no call");
    }
}
