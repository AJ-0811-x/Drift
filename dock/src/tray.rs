//! The small icons that Windows keeps near the clock, for the list behind the arrow of the status piece.
//! Windows writes every one it ever had into the registry, and tells for each whether it is there now. What it says and how to press it
//! only its button in Windows' own panel knows. That panel comes fully transparent for this and goes again: nobody sees it, and reading
//! takes the keyboard from nobody. The ones that the person keeps on the taskbar itself come first, only with the names of their apps: what
//! they say could not be read without showing the taskbar.
use crate::{apps, draw::Tile, taskbar};
use drift_common::{changes::wide, test_dir};
use std::{
    mem::{size_of, zeroed},
    ptr::null,
    sync::{
        mpsc::{channel, Receiver},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result, GUID},
    Win32::{
        Foundation::HWND as Window,
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT},
        },
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SYSTEMTIME, S_OK},
    System::SystemInformation::GetLocalTime,
    UI::{
        Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER},
        WindowsAndMessaging::*,
    },
};

/// Windows 10 does not have this. There the arrow only leads to the Windows taskbar.
const KEY: &str = r"Control Panel\NotifyIconSettings";
const ORDER: &str = "UIOrderList";
/// 0 here: the person switched off the arrow of the Windows taskbar.
const ARROW: (&str, &str) = (r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\TrayNotify", "SystemTrayChevronVisibility");
/// How their buttons are known, in the panel and on the taskbar.
pub const ICON: (UIA_PROPERTY_ID, &str) = (UIA_AutomationIdPropertyId, "NotifyItemIcon");

/// An icon is known by a window of its program and a number, or by an id of its own.
type Id = (isize, u32, Option<GUID>);

/// One row of the list.
#[derive(Clone)]
pub struct Small {
    /// Its button is on the taskbar and not in the panel.
    on_bar: bool,
    /// The place of its button there, how many there were in the panel, and what it said.
    button: (usize, usize, String),
    id: Option<Id>,
    pub text: String,
    pub icon: Arc<Tile>,
}

#[cfg(test)]
impl Small {
    pub fn invented(text: &str, size: i32) -> Small {
        Small { on_bar: false, button: (0, 0, text.into()), id: None, text: text.into(), icon: Arc::new(Tile::blank(size, false)) }
    }
}

/// What Windows has written down about a small icon that is there now, and the app it belongs to.
struct Known {
    on_bar: bool,
    id: Id,
    /// What it said when it came for the first time. Later it can say something else.
    tip: String,
    name: String,
    icon: Arc<Tile>,
}

/// Reads all of them on threads of its own. The list stays empty when Windows does not tell.
pub fn ask(size: i32, light: bool) -> Receiver<Vec<Small>> {
    let (tell, answer) = channel();
    // For tests of the whole program: a Windows that tells nothing about them, as Windows 10.
    if test_dir().is_some_and(|d| d.join("no-small-icons.txt").exists()) {
        let _ = tell.send(vec![]);
        return answer;
    }
    let arrow = apps::value(ARROW.0, ARROW.1).first() != Some(&0);
    if panel().is_none() && arrow {
        // The taskbar only has its arrow when there is something behind it. Without this look another button would be pressed.
        if apps::shell(move || known(size, light)).is_some_and(|all| all.iter().any(|k| !k.on_bar)) {
            taskbar::make_panel(); // here, because the engine hides the taskbar all the time
        }
    }
    thread::spawn(move || {
        let said = thread::spawn(|| with_buttons(|_, all| Ok(all.iter().map(|b| b.0.clone()).collect::<Vec<_>>())));
        let (mut known, said) = (apps::shell(move || known(size, light)).unwrap_or_default(), said.join().ok().flatten());
        known.retain(|k| k.on_bar || said.as_ref().is_some_and(|s| arrow || !s.is_empty())); // without the panel nobody can press the others
        let _ = tell.send(rows(said.unwrap_or_default(), known, || Tile::blank(size, light)));
    });
    answer
}

/// First those on the taskbar, then the panel. Both have the same order, so the first button is the first one of the known. When one came or
/// went in between, only what is sure gets its picture, or it could be the one of another app. A busy taskbar says nothing at all, then the
/// names of the apps have to do.
fn rows(mut said: Vec<String>, known: Vec<Known>, blank: impl Fn() -> Tile) -> Vec<Small> {
    let (on_bar, known): (Vec<Known>, Vec<Known>) = known.into_iter().partition(|k| k.on_bar);
    if said.is_empty() {
        said = vec![String::new(); known.len()];
    }
    let first = |(n, k): (usize, Known)| Small { on_bar: true, button: (n, 0, String::new()), id: Some(k.id), text: k.name, icon: k.icon };
    let (all, same) = (said.len(), said.len() == known.len());
    let row = |(n, said): (usize, String)| {
        let sure = |k: &&Known| !said.is_empty() && (k.tip == said || !k.name.is_empty() && said.contains(&k.name));
        let its = if same { known.get(n) } else { known.iter().find(sure) };
        let (mut text, icon) = (line(&said), its.map_or_else(|| Arc::new(blank()), |k| k.icon.clone()));
        if text.is_empty() {
            text = its.map_or("App without a name", |k| &k.name).into();
        }
        Small { on_bar: false, button: (n, all, said), id: its.map(|k| k.id), text, icon }
    };
    on_bar.into_iter().enumerate().map(first).chain(said.into_iter().enumerate().map(row)).collect()
}

/// In one line, and without the point at the end that some of them have.
fn line(said: &str) -> String {
    let lines: Vec<&str> = said.split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.join(", ").trim_end_matches('.').into()
}

/// Presses it, with the right button for its menu. The menu opens at the mouse, as if the icon were there.
pub fn press(small: Small, right: bool) {
    if small.on_bar {
        return taskbar::press_small(small.button.0, right);
    }
    thread::spawn(move || {
        with_buttons(|panel, all| unsafe {
            let Some(one) = which(&all.iter().map(|b| &*b.0).collect::<Vec<_>>(), &small.button) else { return Ok(()) };
            let one = &all[one].1;
            let (mut r, mut at): (RECT, POINT) = (zeroed(), zeroed());
            (GetWindowRect(panel, &mut r), GetCursorPos(&mut at));
            if let Some(icon) = small.id.and_then(place) {
                taskbar::place(panel, [r.left + at.x - (icon.left + icon.right) / 2, r.top + at.y - (icon.top + icon.bottom) / 2]);
            }
            let done = if right { one.cast::<IUIAutomationElement3>()?.ShowContextMenu() } else { one.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke() };
            taskbar::place(panel, [r.left, r.top]);
            done
        })
    });
}

/// The place of a button among those that are there now, None when it is gone.
fn which(now: &[&str], (n, of, said): &(usize, usize, String)) -> Option<usize> {
    let same = |i: &usize| !said.is_empty() && now.get(*i) == Some(&said.as_str());
    // What it says can have changed since then, for example how far a download is. Then its place has to do.
    Some(*n).filter(same).or_else(|| (0..now.len()).find(same)).or(Some(*n).filter(|_| now.len() == *of))
}

/// The list in Windows' own order, only those that are there now.
fn known(size: i32, light: bool) -> Vec<Known> {
    let windows = apps::programs();
    let one = |id: &[u8]| {
        let key = format!(r"{KEY}\{}", u64::from_le_bytes(id.try_into().ok()?));
        let text = |name| {
            let letters: Vec<u16> = apps::value(&key, name).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&letters).trim_end_matches('\0').to_string()
        };
        let (exe, guid) = (whole(&text("ExecutablePath")), text("IconGuid"));
        let its: &[isize] = windows.get(&exe.to_lowercase()).map_or(&[], |w| w);
        let id = if guid.is_empty() {
            let number = u32::from_le_bytes(apps::value(&key, "UID").get(..4)?.try_into().ok()?);
            its.iter().map(|w| (*w, number, None)).find(|id| place(*id).is_some())?
        } else {
            Some((0, 0, GUID::try_from(guid.trim_matches(['{', '}'])).ok())).filter(|id| place(*id).is_some())?
        };
        let (name, icon) = match guid.get(1..9) {
            Some("7820AE78") => ("Safely Remove Hardware".into(), Arc::new(Tile::signed(size, "\u{e88e}", light))),
            Some("6DA68F06") => ("Bluetooth".into(), Arc::new(Tile::signed(size, "\u{e702}", light))),
            _ => apps::program(&exe, its.first().map_or(0, |w| *w), size, light),
        };
        Some(Known { on_bar: apps::value(&key, "IsPromoted").first() == Some(&1), id, tip: text("InitialTooltip"), name, icon })
    };
    apps::value(KEY, ORDER).chunks_exact(8).filter_map(one).collect()
}

/// Windows writes the start of a path as the id of a folder: {F38BF404-1D43-42F2-9305-67DE0B28FC23}\explorer.exe
fn whole(path: &str) -> String {
    let start = path.strip_prefix('{').and_then(|p| p.split_once('}')).and_then(|(id, rest)| Some((GUID::try_from(id).ok()?, rest)));
    start.map_or_else(|| path.into(), |(id, rest)| apps::text(unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) }) + rest)
}

/// Where it is on the screen. Windows only knows the place of those that are there.
fn place((window, number, id): Id) -> Option<RECT> {
    unsafe {
        let mut r: RECT = zeroed();
        let id = windows_sys::core::GUID::from_u128(id.map_or(0, |id| id.to_u128()));
        let what = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: window as HWND, uID: number, guidItem: id };
        (Shell_NotifyIconGetRect(&what, &mut r) == S_OK).then_some(r)
    }
}

/// Windows' panel with the small icons.
pub fn panel() -> Option<HWND> {
    let w = unsafe { FindWindowW(wide("TopLevelWindowForOverflowXamlIsland").as_ptr(), null()) };
    (!w.is_null()).then_some(w)
}

/// Whoever shows that panel holds this. Two at a time would hide it from each other, for example after a double click on the arrow.
static ONE: Mutex<()> = Mutex::new(());

/// The buttons in that panel, with what they say. It is there and fully transparent meanwhile.
fn with_buttons<T>(work: impl FnOnce(HWND, &[(String, IUIAutomationElement)]) -> Result<T>) -> Option<T> {
    let _one = ONE.lock().unwrap();
    let panel = panel()?;
    let mut ours = false;
    let run = || unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let (root, what) = (ui.ElementFromHandle(Window(panel as _))?, ui.CreatePropertyCondition(ICON.0, &VARIANT::from(ICON.1))?);
        // One right after the other: a dock that ends takes the transparency away again, and then this would show it to everybody.
        ours = IsWindowVisible(panel) == 0 && taskbar::vanish(panel);
        if ours {
            ShowWindow(panel, SW_SHOWNA);
        }
        let (end, mut all) = (Instant::now() + Duration::from_millis(500), vec![]);
        while all.is_empty() && Instant::now() < end {
            let found = root.FindAll(TreeScope_Descendants, &what)?;
            for n in 0..found.Length()? {
                let one = found.GetElement(n)?;
                all.push((one.CurrentName()?.to_string(), one));
            }
            if all.is_empty() {
                thread::sleep(Duration::from_millis(5));
            }
        }
        work(panel, &all)
    };
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let done = run();
    unsafe { CoUninitialize() };
    if ours {
        // Also when it is not transparent any more. Windows does not know that it is open, so hardly anything else would close it.
        let lost = !taskbar::is_clear(panel);
        unsafe { ShowWindow(panel, SW_HIDE) };
        taskbar::reappear(panel);
        if lost {
            note(panel, "lost its transparency while the dock read it");
        }
    }
    done.ok()
}

/// Hides the panel again. Also for the undo, when the program ended in the middle. It waits for whoever here shows the panel, or a program that ends now would
/// take the transparency away first, and then the panel would come and stay.
pub fn away(panel: HWND) {
    let (mut one, end) = (ONE.try_lock(), Instant::now() + Duration::from_secs(1)); // longer only when Explorer hangs
    while one.is_err() && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
        one = ONE.try_lock();
    }
    if taskbar::is_clear(panel) {
        unsafe { ShowWindow(panel, SW_HIDE) };
        taskbar::reappear(panel);
    }
}

/// Looks after Windows' panel while the taskbar is away. With the mouse nobody can have opened it then. So when it can be seen for a second and nobody is at the
/// taskbar, its panels or a menu, it was left there: Windows itself needs 0.3 s to close it. The same when it is transparent and nobody here reads it: a dock
/// was ended in the middle, and the next one that opens it would see nothing.
#[derive(Default)]
pub struct Forgotten {
    looked: Option<Instant>,
    since: Option<Instant>,
    noted: bool,
    /// The thread that hides it. While Explorer hangs it waits, and no other one starts.
    hides: Option<thread::JoinHandle<()>>,
}

impl Forgotten {
    pub fn look(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
            return;
        }
        self.looked = Some(Instant::now());
        let Some(panel) = panel() else { return };
        let clear = taskbar::is_clear(panel);
        let seen = unsafe { IsWindowVisible(panel) } != 0;
        let left = if clear { ONE.try_lock().is_ok() } else { seen && !taskbar::visited() };
        if !left {
            (self.since, self.noted) = (None, false);
        } else if self.since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(1) && self.hides.as_ref().is_none_or(|t| t.is_finished()) {
            self.since = None;
            let (panel, first) = (panel as isize, !std::mem::replace(&mut self.noted, true));
            // On a thread of its own, because Explorer can be busy, and the line goes down to the disk.
            self.hides = Some(thread::spawn(move || {
                let panel = panel as HWND;
                if clear {
                    away(panel);
                } else {
                    unsafe { ShowWindow(panel, SW_HIDE) };
                }
                if first {
                    note(panel, if clear { "was left there transparent" } else { "stood there alone" });
                }
            }));
        }
    }
}

/// Writes down what the dock found and hid, when and where, for the search after the reason. The last 20 times, and only on this computer.
fn note(panel: HWND, what: &str) {
    let Some(file) = drift_common::data_dir().map(|d| d.join("taskbar-notes.txt")) else { return };
    let (mut t, mut r, mut class): (SYSTEMTIME, RECT, _) = unsafe { (zeroed(), zeroed(), [0u16; 64]) };
    let n = unsafe {
        (GetLocalTime(&mut t), GetWindowRect(panel, &mut r));
        GetClassNameW(GetForegroundWindow(), class.as_mut_ptr(), 64).max(0) as usize
    };
    let when = format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let new = format!("{when} Windows' list of hidden icons {what}, at {},{} to {},{}, in front {}", r.left, r.top, r.right, r.bottom, String::from_utf16_lossy(&class[..n]));
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let mut all: Vec<&str> = old.lines().rev().take(19).collect();
    all.reverse();
    all.push(&new);
    let _ = drift_common::put(&file, (all.join("\n") + "\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_a_name_and_never_the_picture_of_another_app() {
        // The size of the picture tells whose it is.
        let one = |size, name: &str, tip: &str, on_bar| Known { on_bar, id: (size as isize, 0, None), tip: tip.into(), name: name.into(), icon: Arc::new(Tile::blank(size, false)) };
        let known = || vec![one(11, "LM Studio", "", false), one(12, "Slack", "old", true), one(13, "Cloudflare", "me", false), one(14, "Phone", "Phone Link", false)];
        let read = |said: &[&str]| -> Vec<(String, i32)> {
            rows(said.iter().map(|s| s.to_string()).collect(), known(), || Tile::blank(1, false)).into_iter().map(|s| (s.text, s.icon.rest.w)).collect()
        };
        let row = |text: &str, size| (text.to_string(), size);
        let all = read(&["", " Cloudflare One Client\r\n\r\nDisconnected.", "Phone Link"]);
        assert_eq!(all, [row("Slack", 12), row("LM Studio", 11), row("Cloudflare One Client, Disconnected", 13), row("Phone Link", 14)]);
        let new = read(&["", "Just started", "Cloudflare One Client", "Phone Link"]); // one came in between
        assert_eq!(new, [row("Slack", 12), row("App without a name", 1), row("Just started", 1), row("Cloudflare One Client", 13), row("Phone Link", 14)]);
        assert_eq!(read(&[]), [row("Slack", 12), row("LM Studio", 11), row("Cloudflare", 13), row("Phone", 14)], "the taskbar is too busy to tell");
    }

    #[test]
    fn a_click_never_goes_to_another_app() {
        let button = |n, said: &str| (n, 4, said.to_string());
        assert_eq!(which(&["Slack", "", "Mail", ""], &button(3, "")), Some(3), "nothing changed");
        assert_eq!(which(&["Slack", "", "Mail (1)", ""], &button(2, "Mail")), Some(2), "it says something else now");
        assert_eq!(which(&["", "Mail", ""], &button(2, "Mail")), Some(1), "one before it has ended");
        assert_eq!(which(&["", "Mail", ""], &button(0, "Slack")), None, "it has ended itself");
        assert_eq!(which(&["", "Mail", ""], &button(3, "")), None, "one that says nothing can only be known by its place");
        assert_eq!(which(&["Slack", "Mail", ""], &button(1, "")), None, "or the click would go to the other one that says nothing");
    }

    #[test]
    fn a_path_can_start_with_the_id_of_a_folder() {
        let windows = std::env::var("windir").unwrap().to_lowercase();
        assert_eq!(whole(r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\explorer.exe").to_lowercase(), windows + r"\explorer.exe");
        assert_eq!((whole(r"C:\a{b}\c.exe"), whole("{no id}")), (r"C:\a{b}\c.exe".to_string(), "{no id}".to_string()));
    }

    /// Seen once: Windows' panel stood on the screen without any taskbar, with its icons half slid away. That is how it looks when we
    /// show it and the transparency gets lost, for example because a dock ends at that moment.
    /// DRIFT_DATA=<a folder for tests> cargo test -p drift-taskbar the_panel_goes_again -- --ignored
    #[test]
    #[ignore]
    fn the_panel_goes_again_also_when_somebody_took_its_transparency() {
        let notes = std::env::var_os("DRIFT_DATA").map(|d| std::path::Path::new(&d).join("taskbar-notes.txt")).expect("DRIFT_DATA, it writes a line");
        let _ = std::fs::remove_file(&notes);
        let panel = panel().expect("Windows' panel, open it once");
        let seen = || unsafe { IsWindowVisible(panel) } != 0;
        assert!(!seen(), "somebody uses it");
        let there = with_buttons(|panel, all| {
            taskbar::reappear(panel); // what the other dock does
            Ok((unsafe { IsWindowVisible(panel) } != 0, all.len()))
        });
        let stays = seen();
        unsafe { ShowWindow(panel, SW_HIDE) }; // whatever comes out
        assert!(there.is_some_and(|(shown, n)| shown && n > 0), "it was there, with its icons: {there:?}");
        assert!(!stays, "it stayed on the screen");
        let said = std::fs::read_to_string(&notes).unwrap_or_default();
        assert!(said.lines().count() == 1 && said.contains("lost its transparency"), "one line about it: {said:?}");
        assert_eq!(unsafe { GetWindowLongPtrW(panel, GWL_EXSTYLE) } & WS_EX_LAYERED as isize, 0, "and it looks as before");
    }

    /// cargo test -p drift-taskbar small_icons_of_this -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_small_icons_of_this_computer() {
        let twice = [(); 2].map(|_| ask(22, false)).map(|a| a.recv().unwrap().len()); // a double click on the arrow
        assert!(twice[0] > 0 && twice[0] == twice[1], "{twice:?}");
        for _ in 0..3 {
            let t = Instant::now();
            let n = apps::shell(|| known(22, false)).unwrap().len();
            let written = t.elapsed();
            let said = with_buttons(|_, all| Ok(all.len()));
            println!("{n} written down, read in {written:?}, {said:?} buttons in {:?}", t.elapsed() - written);
            let t = Instant::now();
            let front = unsafe { GetForegroundWindow() };
            let all = ask(22, false).recv().unwrap();
            println!("{} icons after {:?}, the front stays {}", all.len(), t.elapsed(), front == unsafe { GetForegroundWindow() });
            for s in &all {
                println!("   {:?} -> {}", s.button, s.text);
            }
        }
        if let Ok(name) = std::env::var("PRESS") {
            let all = ask(22, false).recv().unwrap();
            let t = Instant::now();
            press(all.into_iter().find(|s| s.text == name).expect("this icon"), std::env::var("MENU").is_ok());
            let mut was = null::<()>() as HWND;
            while t.elapsed() < Duration::from_secs(1) {
                unsafe {
                    let (now, popup) = (GetForegroundWindow(), FindWindowW(wide("#32768").as_ptr(), null()));
                    if !popup.is_null() && IsWindowVisible(popup) != 0 {
                        let (mut r, mut at): (RECT, POINT) = (zeroed(), zeroed());
                        (GetWindowRect(popup, &mut r), GetCursorPos(&mut at));
                        println!("   {:?}: a menu at {} {} {} {}, the mouse at {} {}", t.elapsed(), r.left, r.top, r.right, r.bottom, at.x, at.y);
                        PostMessageW(now, WM_CANCELMODE, 0, 0);
                        break;
                    }
                    if now != was {
                        let mut class = [0u16; 64];
                        let n = GetClassNameW(now, class.as_mut_ptr(), 64).max(0) as usize;
                        println!("   {:?}: in front {}", t.elapsed(), String::from_utf16_lossy(&class[..n]));
                        was = now;
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
