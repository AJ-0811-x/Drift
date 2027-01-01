//! The person's own buttons in the quick tools: an app, a website, a file, a shortcut or a script.
//! Only what was made in the settings on this computer runs. The list is sealed by Windows for this account: one that somebody else wrote, changed or
//! broke does not open, and then there are no buttons. Nothing goes through a command line that we put together.
use crate::{draw::Picture, now::News, window::Tell};
use drift_common::{keys::No, put};
use serde::{Deserialize, Serialize};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Mutex,
    time::Duration,
};
use windows::{
    core::{w, Error, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, LocalFree, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE, HLOCAL},
        Security::{Cryptography::*, GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::{
            Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
            Console::{GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            SystemInformation::GetSystemDirectoryW,
            Threading::{GetCurrentProcess, OpenProcessToken, CREATE_NEW_CONSOLE, CREATE_NO_WINDOW},
        },
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

/// More do not fit into one row.
pub const MOST: usize = 6;
/// The longest name, in characters.
pub const NAME: usize = 24;
/// The width of a kept icon: enough for the quick tools at 200 %.
pub const ICON: i32 = 48;
const FILE: &str = "island-buttons.dat";
const SEAL: &[u8] = b"Drift island buttons 1";

const GONE: &str = "Not found. Was it moved or deleted?";
const NO_APP: &str = "Not installed any more";
const NO_SITE: &str = "Type a web address like example.com";
const NO_KEYS: &str = "Type a shortcut like Ctrl+Shift+M";
const HELD: &str = "Let go of all keys, then try again";
const ABOVE: &str = "The app in front runs as administrator";
const LOCKED: &str = "Windows lets no app press these keys";
const RUNS: &str = "This file can run. Choose Script for it";
const NO_SCRIPT: &str = "Choose a .ps1, .cmd, .bat or .exe file";
const BATCH: &str = "Move this file to a drive, and to a path without %";
const UNSEEN: &str = "The path or the arguments have characters that nobody can see";
const ADMIN: &str = "Needs administrator rights";
const AS_ADMIN: &str = "Not while Drift runs as administrator";
const NO_START: &str = "Did not start";
const FAILED: &str = "Ended with an error";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum What {
    /// The id that Windows has for an installed app.
    App(String),
    Site(String),
    /// A file or a folder.
    Path(String),
    /// As the person reads them: Ctrl+Shift+M.
    Keys(String),
    Script { file: String, with: String, hidden: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Own {
    pub name: String,
    pub what: What,
    /// One of SIGNS. None: the icon of the app or the file.
    pub sign: Option<char>,
    /// The number of its kept icon.
    pub icon: Option<u64>,
}

/// The signs to choose from, and what a screen reader calls them.
pub const SIGNS: [(char, &str); 12] = [
    ('\u{e774}', "Globe"), ('\u{e8b7}', "Folder"), ('\u{e8a5}', "Page"), ('\u{e765}', "Keyboard"), ('\u{e943}', "Code"), ('\u{e768}', "Play"),
    ('\u{e734}', "Star"), ('\u{eb51}', "Heart"), ('\u{e80f}', "House"), ('\u{e715}', "Letter"), ('\u{e945}', "Lightning"), ('\u{e722}', "Camera"),
];

impl What {
    /// The sign of a button without an icon.
    pub fn sign(&self) -> char {
        match self {
            What::App(_) => '\u{e71d}',
            What::Site(_) => '\u{e774}',
            What::Path(p) if Path::new(p).extension().is_some() => '\u{e8a5}',
            What::Path(_) => '\u{e8b7}',
            What::Keys(_) => '\u{e765}',
            What::Script { .. } => '\u{e943}',
        }
    }

    /// The person has to allow it first: it starts something, or opens a file of a kind that can.
    pub fn asks(&self) -> bool {
        match self {
            What::Script { .. } => true,
            What::Path(p) => !Path::new(p).is_dir() && !ending(p).is_empty() && !HARMLESS.contains(&ending(p).as_str()),
            _ => false,
        }
    }

    /// The same, written as it is kept, or why it cannot be a button. Asked again before every run.
    pub fn checked(&self) -> Result<What, &'static str> {
        Ok(match self {
            What::App(id) if id.is_empty() || id.chars().any(char::is_control) => return Err(NO_APP),
            What::App(id) => What::App(id.clone()),
            What::Site(text) => What::Site(site(text).ok_or(NO_SITE)?),
            What::Path(file) => {
                let file = file.trim();
                if !whole(file) {
                    return Err(GONE);
                }
                if can_run(file) && !Path::new(file).is_dir() {
                    return Err(RUNS);
                }
                if self.asks() && file.chars().any(unseen) {
                    return Err(UNSEEN);
                }
                What::Path(file.into())
            }
            What::Keys(text) => {
                let (names, keys) = keys(text).ok_or(NO_KEYS)?;
                if keys == [VK_LWIN, VK_L] || names.starts_with("Ctrl+Alt+") && keys.ends_with(&[VK_DELETE]) {
                    return Err(LOCKED);
                }
                What::Keys(names)
            }
            What::Script { file, with, hidden } => {
                let file = file.trim();
                if !["ps1", "cmd", "bat", "exe"].contains(&ending(file).as_str()) {
                    return Err(NO_SCRIPT);
                }
                if !whole(file) {
                    return Err(GONE);
                }
                // cmd.exe puts a value in the place of %NAME%, also in the path: another file would run. And from a network address it starts in the folder of Windows.
                if ["cmd", "bat"].contains(&ending(file).as_str()) && (file.contains('%') || file.starts_with(['\\', '/'])) {
                    return Err(BATCH);
                }
                if [file, with].iter().any(|t| t.chars().any(unseen)) {
                    return Err(UNSEEN);
                }
                What::Script { file: file.into(), with: with.trim().into(), hidden: *hidden }
            }
        })
    }
}

/// Kinds that open without a question: pictures, sound, films, documents without macros and archives. Of every other kind nobody knows
/// what its app does with it.
const HARMLESS: [&str; 33] = [
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "heic", "tif", "tiff", "mp3", "wav", "flac", "m4a", "ogg", "mp4", "mkv", "mov", "avi", "webm",
    "pdf", "txt", "md", "csv", "rtf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "zip", "7z", "rar",
];

/// Nobody can see it, and some turn the order of the letters around: a question would show something else than what starts.
fn unseen(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}')
}

/// A full path, and nothing that Windows reads in another way: no device, no second stream of a file, no dot or space that it drops at the end.
fn whole(file: &str) -> bool {
    let drive = file.as_bytes().get(1) == Some(&b':');
    Path::new(file).is_absolute()
        && !file.starts_with(r"\\?") && !file.starts_with(r"\\.")
        && !file.ends_with(['.', ' '])
        && !file.chars().skip(if drive { 2 } else { 0 }).any(|c| c.is_control() || "\"<>|?*:".contains(c))
}

/// Also of a file that is named only ".exe": Windows starts it, and Path::extension finds nothing.
fn ending(file: &str) -> String {
    let name = Path::new(file).file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    name.rsplit_once('.').map(|(_, ending)| ending.into()).unwrap_or_default()
}

/// Opening such a file starts what is in it. Windows has a list, and it misses some.
fn can_run(file: &str) -> bool {
    const MORE: [&str; 22] = ["exe", "cmd", "bat", "com", "ps1", "psm1", "ps1xml", "py", "pyw", "jar", "lnk", "url", "msc", "scr", "reg", "vbs", "wsf", "hta", "ahk", "application", "appref-ms", "msix"];
    let ending = ending(file);
    !ending.is_empty() && (MORE.contains(&ending.as_str()) || unsafe { AssocIsDangerous(&HSTRING::from(format!(".{ending}"))) }.as_bool())
}

/// Only http and https, and nothing that hides where it leads.
fn site(text: &str) -> Option<String> {
    let text = text.trim();
    let small = text.to_lowercase();
    let (kind, rest) = match ["https://", "http://"].iter().find(|k| small.starts_with(**k)) {
        Some(kind) => (*kind, &text[kind.len()..]),
        None => ("https://", text),
    };
    let host = rest.split(['/', '?', '#']).next()?;
    let (name, port) = host.split_once(':').unwrap_or((host, "443"));
    let fine = name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.') && (name.contains('.') || name == "localhost") && !name.starts_with('.') && !name.contains("..");
    let odd = rest.chars().any(|c| c.is_whitespace() || c.is_control() || "\"<>\\^`{|}".contains(c));
    (fine && !odd && port.parse::<u16>().is_ok() && text.len() < 2000).then(|| format!("{kind}{rest}"))
}

const MODS: [(&str, VIRTUAL_KEY); 4] = [("Ctrl", VK_CONTROL), ("Alt", VK_MENU), ("Shift", VK_SHIFT), ("Win", VK_LWIN)];
const KEYS: [(&str, VIRTUAL_KEY); 21] = [
    ("Enter", VK_RETURN), ("Tab", VK_TAB), ("Space", VK_SPACE), ("Esc", VK_ESCAPE), ("Delete", VK_DELETE), ("Insert", VK_INSERT), ("Backspace", VK_BACK),
    ("Home", VK_HOME), ("End", VK_END), ("PageUp", VK_PRIOR), ("PageDown", VK_NEXT), ("Left", VK_LEFT), ("Right", VK_RIGHT), ("Up", VK_UP), ("Down", VK_DOWN),
    ("PrintScreen", VK_SNAPSHOT), ("Pause", VK_PAUSE), ("Plus", VK_OEM_PLUS), ("Minus", VK_OEM_MINUS), ("Comma", VK_OEM_COMMA), ("Dot", VK_OEM_PERIOD),
];

/// "ctrl + shift+m" is Ctrl+Shift+M and its three keys. A letter alone is no shortcut: that would be typing.
fn keys(text: &str) -> Option<(String, Vec<VIRTUAL_KEY>)> {
    let parts: Vec<String> = text.split('+').map(|p| p.trim().to_lowercase()).collect();
    let (last, mods) = parts.split_last()?;
    let held = |m: &str| MODS.iter().position(|(name, _)| name.to_lowercase() == match m { "control" | "strg" => "ctrl", "windows" => "win", m => m });
    let mut held = mods.iter().map(|m| held(m)).collect::<Option<Vec<_>>>()?;
    let many = held.len();
    held.sort();
    held.dedup();
    let named = KEYS.iter().find(|(name, _)| name.to_lowercase() == match last.as_str() { "escape" => "esc", "del" => "delete", "return" => "enter", k => k });
    let (name, key) = match (named, last.as_bytes()) {
        (Some((name, key)), _) => (name.to_string(), *key),
        (_, [c]) if c.is_ascii_alphanumeric() && held.iter().any(|m| MODS[*m].1 != VK_SHIFT) => (last.to_uppercase(), VIRTUAL_KEY(c.to_ascii_uppercase() as u16)),
        (_, [b'f', ..]) => {
            let n = last[1..].parse::<u16>().ok().filter(|n| (1..=24).contains(n))?;
            (format!("F{n}"), VIRTUAL_KEY(VK_F1.0 + n - 1))
        }
        _ => return None,
    };
    let names = held.iter().map(|m| MODS[*m].0.to_string()).chain([name]).collect::<Vec<_>>().join("+");
    (many == held.len()).then(|| (names, held.iter().map(|m| MODS[*m].1).chain([key]).collect()))
}

/// Presses them in the app that is in front.
fn press_keys(keys: &[VIRTUAL_KEY]) -> Result<(), &'static str> {
    assert!(!cfg!(test), "no test may press real keys");
    drift_common::keys::press(&keys.iter().map(|k| k.0).collect::<Vec<_>>()).map_err(|no| match no {
        No::Held => HELD,
        No::Above => ABOVE,
        No::Away | No::Lost => NO_START,
    })
}

/// Lets Windows open what the checks above let through. Its own windows for errors stay away: we say it ourselves.
fn open(what: &str) -> Result<(), &'static str> {
    let what = HSTRING::from(what);
    let mut ask = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI, lpVerb: w!("open"), lpFile: PCWSTR(what.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
    match unsafe { ShellExecuteExW(&mut ask) } {
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(()), // the person said no to a question of Windows
        Err(e) if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].map(|e| e.to_hresult()).contains(&e.code()) => Err(GONE),
        Err(_) => Err(NO_START),
        Ok(()) => Ok(()),
    }
}

/// Windows has an app with this id.
fn installed(id: &str) -> bool {
    unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(format!(r"shell:AppsFolder\{id}")), None) }.is_ok()
}

/// As a program reads them: words in "" stay one.
fn words(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return vec![];
    }
    unsafe {
        let mut many = 0;
        // The first word has rules of its own, so there is one in front that is not ours.
        let all = CommandLineToArgvW(&HSTRING::from(format!("x {text}")), &mut many);
        if all.is_null() {
            return vec![];
        }
        let words = (1..many as usize).map(|n| (*all.add(n)).to_string().unwrap_or_default()).collect();
        LocalFree(Some(HLOCAL(all as _)));
        words
    }
}

fn windows_powershell() -> PathBuf {
    let mut dir = [0; 260];
    let long = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
    Path::new(&String::from_utf16_lossy(&dir[..long.min(260)])).join(r"WindowsPowerShell\v1.0\powershell.exe")
}

/// The program, and every word it gets. This is also what the question in the settings shows.
pub fn started(file: &str, with: &str) -> (PathBuf, Vec<String>) {
    let mut all = words(with);
    if ending(file) != "ps1" {
        return (file.into(), all);
    }
    // RemoteSigned: a script from the internet does not run as long as Windows marks it as such.
    all.splice(0..0, ["-NoProfile", "-ExecutionPolicy", "RemoteSigned", "-File", file].map(String::from));
    (windows_powershell(), all)
}

/// This program has the rights of an administrator, and would give them to what it starts.
fn as_admin() -> bool {
    unsafe {
        let (mut token, mut high, mut long) = (HANDLE::default(), TOKEN_ELEVATION::default(), 0);
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let asked = GetTokenInformation(token, TokenElevation, Some(&mut high as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut long);
        let _ = CloseHandle(token);
        asked.is_err() || high.TokenIsElevated != 0
    }
}

fn script(file: &str, with: &str, hidden: bool) -> Result<Child, &'static str> {
    let (program, all) = started(file, with);
    // Of a .cmd file Rust makes the call of cmd.exe, and says no to words that could become a command of their own there.
    let mut command = Command::new(program);
    command.args(all).creation_flags(if hidden { CREATE_NO_WINDOW } else { CREATE_NEW_CONSOLE }.0);
    command.current_dir(Path::new(file).parent().ok_or(GONE)?);
    // The dock starts the island with its words going nowhere. A script would get that too, and its window would stay empty.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    let child = unsafe {
        let own = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| (which, GetStdHandle(which).unwrap_or_default()));
        own.iter().for_each(|(which, _)| _ = SetStdHandle(*which, HANDLE::default()));
        let child = command.spawn();
        own.iter().for_each(|(which, was)| _ = SetStdHandle(*which, *was));
        child
    };
    child.map_err(|e| if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED.0 as i32) { ADMIN } else { NO_START })
}

/// Whether the app or the file is there. A drive in the network can need seconds for its answer.
pub fn there(what: &What) -> Result<(), &'static str> {
    let _com = Com::new();
    match what.checked()? {
        What::App(id) if !installed(&id) => Err(NO_APP),
        What::Path(file) if !Path::new(&file).exists() => Err(GONE),
        What::Script { file, .. } if !Path::new(&file).is_file() => Err(GONE),
        _ => Ok(()),
    }
}

/// Does what a button says. It can take seconds, so never on the thread of a window.
pub fn run(what: &What) -> Result<Option<Child>, &'static str> {
    let _com = Com::new();
    there(what)?;
    if !matches!(what, What::Keys(_)) && as_admin() {
        return Err(AS_ADMIN);
    }
    match what.checked()? {
        What::App(id) => open(&format!(r"shell:AppsFolder\{id}")),
        What::Site(link) => open(&link),
        // With the line at its end, or Windows takes C:\Work.exe for C:\Work.
        What::Path(file) if Path::new(&file).is_dir() => open(&format!(r"{}\", file.trim_end_matches('\\'))),
        What::Path(file) => open(&file),
        What::Keys(text) => press_keys(&keys(&text).ok_or(NO_KEYS)?.1),
        What::Script { file, with, hidden } => return script(&file, &with, hidden).map(Some),
    }
    .map(|_| None)
}

/// The shell needs COM on the thread that asks.
struct Com(bool);
impl Com {
    fn new() -> Com {
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Somebody pressed it in the island. What nobody would see otherwise is told there: a problem, and that a hidden script runs.
pub fn press(own: Own, tell: Tell) {
    std::thread::spawn(move || {
        let say = |said, bad| {
            let name = own.name.clone();
            tell.tell(move |core| core.news(News::Own(name, said, bad)));
        };
        let hidden = matches!(own.what, What::Script { hidden: true, .. });
        let program = matches!(&own.what, What::Script { file, .. } if ending(file) == "exe");
        match run(&own.what) {
            Err(problem) => say(problem, true),
            Ok(Some(mut child)) if hidden || !program => match ended(&mut child, Duration::from_millis(if hidden { 400 } else { u64::MAX })) {
                Some(true) => say(FAILED, true),
                Some(false) if !hidden => {}
                Some(false) => say("Done", false),
                None => {
                    say("Started", false);
                    if child.wait().is_ok_and(|how| !how.success()) {
                        say(FAILED, true);
                    }
                }
            },
            Ok(_) => {}
        }
    });
}

/// Waits so long for its end. Some(true): it ended with an error.
fn ended(child: &mut Child, most: Duration) -> Option<bool> {
    let since = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(how)) => return Some(!how.success()),
            Ok(None) if since.elapsed() < most => std::thread::sleep(Duration::from_millis(50)),
            _ => return None,
        }
    }
}

/// For "Try it" in the settings: an error that comes at once is told there.
pub fn try_out(what: &What) -> Result<(), &'static str> {
    let bad = run(what)?.and_then(|mut child| ended(&mut child, Duration::from_secs(1)));
    if bad == Some(true) { Err(FAILED) } else { Ok(()) }
}

/// Windows closes or opens it with a key that only this account has.
fn seal(bytes: &[u8], close: bool) -> Option<Vec<u8>> {
    let blob = |b: &[u8]| CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as _ };
    let (from, with, mut to) = (blob(bytes), blob(SEAL), CRYPT_INTEGER_BLOB::default());
    unsafe {
        if close {
            CryptProtectData(&from, PCWSTR::null(), Some(&with), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        } else {
            CryptUnprotectData(&from, None, Some(&with), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        }
        let bytes = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(bytes)
    }
}

/// Why the list of the buttons is not there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lost {
    /// Another program holds the file. In a moment it can be read.
    Busy,
    /// It is not one that our settings wrote here.
    Foreign,
}

/// The buttons of the person.
pub fn saved(dir: &Path) -> Result<Vec<Own>, Lost> {
    let file = dir.join(FILE);
    drift_common::wait_for(&file);
    match std::fs::read(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(_) => Err(Lost::Busy),
        Ok(bytes) => {
            let mut all: Vec<Own> = seal(&bytes, false).and_then(|b| serde_json::from_slice(&b).ok()).ok_or(Lost::Foreign)?;
            all.truncate(MOST);
            Ok(all)
        }
    }
}

pub fn save(dir: &Path, all: &[Own]) -> Result<(), String> {
    const PROBLEM: &str = "Your buttons could not be saved. Try again";
    let all: Vec<Own> = all.iter().take(MOST).cloned().collect();
    // A folder called example.com looks like a program while its drive is away. That is no reason to lose the whole list, and run() looks again.
    let good = |b: &Own| !b.name.trim().is_empty() && match b.what.checked() { Ok(what) => what == b.what, Err(why) => why == RUNS };
    if !all.iter().all(good) {
        return Err(PROBLEM.into());
    }
    match saved(dir) {
        Err(Lost::Busy) => return Err(PROBLEM.into()),
        Err(Lost::Foreign) => _ = std::fs::rename(dir.join(FILE), dir.join("island-buttons-damaged.dat")), // not ours to throw away
        Ok(_) => {}
    }
    let _ = std::fs::create_dir_all(dir);
    let bytes = serde_json::to_vec(&all).ok().and_then(|b| seal(&b, true)).ok_or(PROBLEM)?;
    put(&dir.join(FILE), &bytes).map_err(|_| PROBLEM)?;
    clear_icons(dir, &all);
    Ok(())
}

/// Icons of buttons that are gone. A new one may belong to a button that is just being made.
fn clear_icons(dir: &Path, all: &[Own]) {
    let used: Vec<PathBuf> = all.iter().filter_map(|b| Some(icon_file(dir, b.icon?))).collect();
    for file in std::fs::read_dir(dir.join("island-icons")).into_iter().flatten().flatten() {
        let old = file.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > Duration::from_secs(3600)));
        if old && !used.contains(&file.path()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

pub fn icon_file(dir: &Path, icon: u64) -> PathBuf {
    dir.join("island-icons").join(format!("{icon:016x}.bmp"))
}

/// What stands before the pixels: a BMP that knows how clear each pixel is.
fn head() -> Vec<u8> {
    let bytes = (ICON * ICON * 4) as u32;
    let mut h = b"BM".to_vec();
    let numbers = [138 + bytes, 0, 138, 124, ICON as u32, -ICON as u32, 1 | 32 << 16, 3, bytes, 0, 0, 0, 0, 0xff_0000, 0xff00, 0xff, 0xff00_0000, 0x7352_4742];
    h.extend(numbers.iter().flat_map(|n: &u32| n.to_le_bytes()));
    h.resize(138, 0);
    h
}

/// Keeps an icon of ICON x ICON pixels, whose colours are multiplied with how clear they are, and gives its number.
pub fn keep_icon(dir: &Path, px: &[u32]) -> Option<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    if px.len() != (ICON * ICON) as usize {
        return None;
    }
    let mut number = DefaultHasher::new();
    px.hash(&mut number);
    let file = icon_file(dir, number.finish());
    let plain = |c: u32| {
        let a = c >> 24;
        [0, 8, 16].iter().fold(a << 24, |to, s| to | ((c >> s & 255) * 255).checked_div(a).unwrap_or(0).min(255) << s)
    };
    std::fs::create_dir_all(file.parent()?).ok()?;
    put(&file, &head().into_iter().chain(px.iter().flat_map(|c| plain(*c).to_le_bytes())).collect::<Vec<u8>>()).ok()?;
    Some(number.finish())
}

/// Only a file exactly as we write it.
fn icon(dir: &Path, number: u64) -> Option<Picture> {
    let (bytes, head) = (std::fs::read(icon_file(dir, number)).ok()?, head());
    let px = bytes.strip_prefix(&head[..]).filter(|px| px.len() == (ICON * ICON * 4) as usize)?;
    let multiplied = |c: u32| [0, 8, 16].iter().fold(c & 0xff00_0000, |to, s| to | ((c >> s & 255) * (c >> 24) + 127) / 255 << s);
    Some(Picture { w: ICON, h: ICON, px: px.chunks_exact(4).map(|p| multiplied(u32::from_le_bytes(p.try_into().unwrap()))).collect() })
}

/// What the island draws of a button.
#[derive(Clone)]
pub struct Tile {
    pub name: String,
    pub sign: char,
    pub icon: Option<Picture>,
}

pub fn tiles(dir: &Path, all: &[Own]) -> Vec<Tile> {
    let tile = |b: &Own| {
        let icon = b.icon.filter(|_| b.sign.is_none()).and_then(|n| icon(dir, n));
        Tile { name: b.name.clone(), sign: b.sign.unwrap_or(b.what.sign()), icon }
    };
    all.iter().map(tile).collect()
}

/// For pictures and a first look: they do nothing when somebody presses them.
pub fn invented(many: usize) -> Vec<Tile> {
    let all = [("Notes", '\u{e8a5}'), ("Photos", '\u{e8b7}'), ("Example", '\u{e774}'), ("New tab", '\u{e765}'), ("Backup", '\u{e943}'), ("Camera", '\u{e722}')];
    all.iter().take(many).map(|(name, sign)| Tile { name: name.to_string(), sign: *sign, icon: None }).collect()
}

/// Every app in the Start menu: its name and its id.
pub fn apps() -> Vec<(String, String)> {
    let _com = Com::new();
    let text = |from: Result<PWSTR, Error>| unsafe {
        let p = from.ok()?;
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        text.filter(|t| !t.is_empty())
    };
    let mut all = vec![];
    unsafe {
        let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None) else { return all };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return all };
        let mut one = [None];
        while items.Next(&mut one, None).is_ok() {
            let Some(item) = one[0].take() else { break };
            all.extend(text(item.GetDisplayName(SIGDN_NORMALDISPLAY)).zip(text(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))));
        }
    }
    all.sort_by_key(|a| a.0.to_lowercase());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("drift-own-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn own(name: &str, what: What) -> Own {
        Own { name: name.into(), what, sign: None, icon: None }
    }

    #[test]
    fn only_a_web_address_is_a_website() {
        let fine = [("example.com", "https://example.com"), (" HTTP://Example.com/a?b=c#d ", "http://Example.com/a?b=c#d"), ("localhost:3000", "https://localhost:3000"), ("bücher.example", "https://bücher.example")];
        for (typed, kept) in fine {
            assert_eq!(site(typed).as_deref(), Some(kept));
            assert_eq!(site(kept).as_deref(), Some(kept), "the kept one is as good");
        }
        for bad in ["", "hello", "https://", "file:///C:/Windows/notepad.exe", r"C:\Windows\notepad.exe", r"\\server\share", "javascript:alert(1)", "mailto:a@example.com", "ms-settings:about",
            "https://user@example.com", "https://example.com:x", "example.com /x", "https://a..example", "https://example.com/\"x", "shell:startup", "//example.com", "example.com\\x"] {
            assert_eq!(site(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_shortcut_is_read_as_people_write_it() {
        let read = |text| keys(text).map(|(name, keys)| (name, keys.iter().map(|k| k.0).collect::<Vec<_>>()));
        assert_eq!(read("shift + ctrl+m"), Some(("Ctrl+Shift+M".into(), vec![0x11, 0x10, 0x4d])));
        assert_eq!(read("windows+del"), Some(("Win+Delete".into(), vec![0x5b, 0x2e])));
        assert_eq!(read("F13"), Some(("F13".into(), vec![0x7c])));
        assert_eq!(read("Alt+Left").unwrap().0, "Alt+Left");
        for bad in ["", "m", "Shift+m", "Ctrl", "Ctrl+", "Ctrl+Ctrl+M", "Ctrl+M+K", "F25", "F0", "Ctrl+ä", "hello", "fä", "+"] {
            assert_eq!(read(bad), None, "{bad}");
        }
        for locked in ["Win+L", "Ctrl+Alt+Delete", "ctrl+alt+shift+del"] {
            assert_eq!(What::Keys(locked.into()).checked(), Err(LOCKED));
        }
    }

    #[test]
    fn a_file_that_can_run_is_no_document() {
        let path = |p: &str| What::Path(p.into()).checked();
        for fine in [r"C:\Notes\plan.pdf", r"D:\Photos", r"\\server\share\list.txt", r"C:\a.b\c"] {
            assert_eq!(path(fine), Ok(What::Path(fine.into())));
        }
        for runs in ["exe", "EXE", "cmd", "ps1", "vbs", "js", "lnk", "url", "msi", "scr", "hta", "reg", "py", "jar", "com", "cpl"] {
            assert_eq!(path(&format!(r"C:\x\a.{runs}")), Err(RUNS), "{runs}");
        }
        for odd in ["", "plan.pdf", r"..\plan.pdf", r"\plan.pdf", r"C:plan.pdf", r"C:\a.exe.", r"C:\a.txt:b.exe", r"\\.\pipe\x", r"\\?\C:\a.txt", "C:\\a\"b.txt", "shell:startup", r"C:\*.txt"] {
            assert_eq!(path(odd), Err(GONE), "{odd}");
        }
        let script = |file: &str| What::Script { file: file.into(), with: String::new(), hidden: false }.checked();
        assert!(script(r"C:\x\a.CMD").is_ok() && script(r"C:\x\a.ps1").is_ok());
        assert_eq!((script(r"C:\x\a.txt"), script("a.cmd"), script(r"C:\x\a.cmd:b.exe")), (Err(NO_SCRIPT), Err(GONE), Err(GONE)));
        for moved in [r"C:\%TEMP%\a.cmd", r"C:\x\100%.bat", r"\\server\share\a.cmd"] {
            assert_eq!(script(moved), Err(BATCH), "{moved}");
        }
        assert!(script(r"C:\100%\a.ps1").is_ok() && script(r"\\server\share\a.exe").is_ok());
        assert_eq!(script("C:\\x\\a\u{202e}1sp.exe"), Err(UNSEEN));
        for c in ['\u{200b}', '\u{200f}', '\u{61c}', '\u{feff}', '\u{ad}', '\u{3164}', '\u{2028}'] {
            assert_eq!(script(&format!("C:\\x\\a{c}.cmd")), Err(UNSEEN), "{c:?}");
        }
        assert_eq!(What::Script { file: r"C:\x\a.exe".into(), with: "a\u{2066}b".into(), hidden: false }.checked(), Err(UNSEEN));
    }

    #[test]
    fn a_file_that_may_start_something_is_opened_only_after_a_question() {
        let asks = |p: &str| What::Path(p.into()).asks();
        for fine in ["plan.pdf", "PLAN.PDF", "list.txt", "photo.jpeg", "song.mp3", "film.mp4", "table.xlsx", "all.zip", "no ending"] {
            assert!(!asks(&format!(r"C:\x\{fine}")), "{fine}");
        }
        for only in [".exe", ".LNK", ".cmd"] {
            let what = What::Path(format!(r"C:\x\{only}"));
            assert!(what.checked().is_err() || what.asks(), "{only}");
        }
        let all = "pyc pyo pyz pyzw jse wsh ws sh rb pl php lua mjs ts psd1 appinstaller xll xlam docm xlsm pptm library-ms search-ms theme themepack iso img vhd vhdx svg html mht rdp contact sln csproj ipynb wsb chm one never-heard-of";
        for other in all.split(' ') {
            let what = What::Path(format!(r"C:\x\a.{other}"));
            assert!(what.checked().is_err() || what.asks(), "{other}");
        }
        assert!(What::Script { file: r"C:\x\a.cmd".into(), with: String::new(), hidden: false }.asks() && !What::Path(std::env::temp_dir().display().to_string()).asks());
    }

    #[test]
    fn a_list_that_another_program_holds_is_not_damaged() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = dir("held");
        let mine = vec![own("a", What::Keys("Ctrl+Shift+M".into())), own("b", What::Keys("Ctrl+Shift+N".into()))];
        save(&dir, &mine).unwrap();
        // It may be renamed meanwhile, but not read.
        let held = std::fs::OpenOptions::new().read(true).share_mode(4).open(dir.join(FILE)).unwrap();
        assert!(save(&dir, &mine[..1]).is_err(), "nothing is saved over it");
        assert_eq!(saved(&dir), Err(Lost::Busy));
        drop(held);
        assert!(saved(&dir).unwrap() == mine && !dir.join("island-buttons-damaged.dat").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_list_that_the_settings_did_not_write_has_no_buttons() {
        let dir = dir("foreign");
        assert_eq!(saved(&dir), Ok(vec![]), "the first start");
        let mine = vec![own("Notes", What::Path(r"C:\Notes".into()))];
        save(&dir, &mine).unwrap();
        assert_eq!(saved(&dir), Ok(mine.clone()));
        let file = dir.join(FILE);
        let sealed = std::fs::read(&file).unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"Notes"), "nobody reads it");
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        let plain = serde_json::to_vec(&mine).unwrap();
        for bad in [changed, sealed[..sealed.len() / 2].to_vec(), vec![], plain, seal(b"{\"no\":1}", true).unwrap()] {
            std::fs::write(&file, bad).unwrap();
            assert_eq!(saved(&dir), Err(Lost::Foreign));
        }
        save(&dir, &mine).unwrap();
        assert!(saved(&dir) == Ok(mine) && dir.join("island-buttons-damaged.dat").exists(), "what was there is put aside");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn six_buttons_and_only_good_ones_are_kept() {
        let dir = dir("six");
        let all: Vec<Own> = (0..9).map(|n| own(&format!("{n}"), What::Site("https://example.com".into()))).collect();
        save(&dir, &all).unwrap();
        assert_eq!(saved(&dir).unwrap(), all[..MOST]);
        std::fs::write(dir.join(FILE), seal(&serde_json::to_vec(&all).unwrap(), true).unwrap()).unwrap();
        assert_eq!(saved(&dir).unwrap().len(), MOST, "also when a longer list was sealed");
        let away = [own("Site", What::Path(r"C:\drift-nothing-here\example.com".into()))];
        assert!(save(&dir, &away).is_ok() && run(&away[0].what).err() == Some(RUNS), "kept while its drive is away, and not opened");
        save(&dir, &all).unwrap();
        for bad in [own("x", What::Site("file:///c:/a.exe".into())), own("x", What::Site("example.com".into())), own(" ", What::Site("https://example.com".into()))] {
            assert!(save(&dir, &[bad]).is_err());
        }
        assert_eq!(saved(&dir).unwrap().len(), MOST, "and the old ones are still there");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_target_that_is_gone_says_so() {
        let gone = |what: What| run(&what).err();
        assert_eq!(gone(What::Path(r"C:\drift-nothing-here\plan.pdf".into())), Some(GONE));
        assert_eq!(gone(What::Path(r"C:\drift-nothing-here".into())), Some(GONE));
        assert_eq!(gone(What::Script { file: r"C:\drift-nothing-here\a.cmd".into(), with: String::new(), hidden: true }), Some(GONE));
        assert_eq!(gone(What::App("Nobody.Nothing_0000000000000!App".into())), Some(NO_APP));
        assert_eq!(gone(What::Site("file:///C:/Windows/notepad.exe".into())), Some(NO_SITE), "looked at again before it runs");
    }

    /// Every word of a script has to come as it was written, also one that means something in a command line.
    #[test]
    fn a_script_gets_its_words_and_nothing_else_runs() {
        let dir = dir("words of & a (script)");
        let (out, trap) = (dir.join("out.txt"), dir.join("trap.txt"));
        let with = format!("one \"two & three\" %PATH% $HOME; ^caret `tick \"&echo x>{}\"", trap.display());
        let want = ["one", "two & three", "%PATH%", "$HOME;", "^caret", "`tick"];
        assert_eq!(words(&with)[..6], want);
        let go = |file: &str, text: &str| {
            let file = dir.join(file);
            std::fs::write(&file, text).unwrap();
            let _ = std::fs::remove_file(&out);
            let mut child = run(&What::Script { file: file.display().to_string(), with: with.clone(), hidden: true }).unwrap().unwrap();
            assert!(child.wait().unwrap().success(), "{}", file.display());
            std::fs::read_to_string(&out).unwrap()
        };
        let told = go("a b.ps1", "\"$([Console]::IsOutputRedirected) $pwd\", ($args[0..5] -join '|') | Set-Content -Encoding ascii out.txt");
        let (first, rest) = told.trim().split_once("\r\n").unwrap();
        assert_eq!(rest, want.join("|"));
        assert_eq!(first, format!("False {}", dir.display()), "its words go into its own window, and it starts in its folder");
        let told = go("a b.cmd", "@(echo [%1] [%2] [%4]) > out.txt\r\n");
        assert!(told.starts_with("[one] [\"two & three\"]") || told.starts_with("[\"one\"] [\"two & three\"]"), "{told}");
        assert!(!trap.exists(), "nothing else ran");
        // An error is seen.
        std::fs::write(dir.join("bad.cmd"), "@exit 3\r\n").unwrap();
        assert_eq!(try_out(&What::Script { file: dir.join("bad.cmd").display().to_string(), with: String::new(), hidden: true }), Err(FAILED));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_icon_comes_back_as_it_was() {
        let dir = dir("icon");
        let px: Vec<u32> = (0..ICON * ICON).map(|n| match n % 3 { 0 => 0, 1 => 0xff12_3456, _ => 0x8040_2010 }).collect();
        let number = keep_icon(&dir, &px).unwrap();
        let back = icon(&dir, number).unwrap();
        let near = |a: u32, b: u32| (0..4).all(|n| (a >> (n * 8) & 255).abs_diff(b >> (n * 8) & 255) <= 1);
        assert!(px.iter().zip(&back.px).all(|(a, b)| near(*a, *b)));
        std::fs::write(icon_file(&dir, number), b"BM something else").unwrap();
        assert!(icon(&dir, number).is_none() && keep_icon(&dir, &px[1..]).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn windows_tells_which_apps_there_are() {
        let all = apps();
        assert!(all.len() > 3 && installed(&all[0].1), "{}", all.len());
    }
}
