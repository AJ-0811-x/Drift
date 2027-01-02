//! What stands on the dock: the apps that are pinned to it, the open windows, and their names and icons.
//! The pins of Windows are copied at the first start, and never changed.
use crate::{
    draw::{Picture, Tile, GROWN},
    glass::screen_of,
};
use drift_common::{
    changes::{read, wide},
    data_dir, edges, save_pins, saved_pins, Pin,
};
use std::{
    collections::{BTreeMap, HashMap},
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, GUID, HRESULT, HSTRING, PWSTR},
    Win32::{
        Foundation::{PROPERTYKEY, SIZE},
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{
            Common::ITEMIDLIST,
            IShellItem2, IShellItemImageFactory,
            PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
            SHCreateItemFromIDList, SHCreateItemFromParsingName, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT},
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        Gdi::DeleteObject,
    },
    Storage::Packaging::Appx::GetApplicationUserModelId,
    System::Threading::{GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
    UI::{
        Input::KeyboardAndMouse::{IsWindowEnabled, VK_LWIN},
        Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW},
        WindowsAndMessaging::*,
    },
};

const PINS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband";
const BIN: &str = "shell:RecycleBinFolder";
/// The id of File Explorer.
const FOLDERS: &str = "Microsoft.Windows.Explorer";
/// So large an icon is kept: enough for the one under the mouse at 200 %. A sharper screen asks once more.
const LARGEST: i32 = 160;
/// Explorer writes here which of its two icons the bin has now.
const BIN_NOW: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\DefaultIcon";
const APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };
const LINK_TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25), pid: 2 };
const DESCRIPTION: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x0CEF7D53_FA64_11D1_A203_0000F81FEDEE), pid: 3 };

/// How an app is known: by the id Windows has for it, or by its program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    id: String,
    exe: String,
}

impl Who {
    /// Some shortcuts have no id, and some windows have none. Web apps of a browser share its program, but not its id.
    pub fn same(&self, other: &Who) -> bool {
        if self.id.is_empty() || other.id.is_empty() {
            !self.exe.is_empty() && self.exe.eq_ignore_ascii_case(&other.exe)
        } else {
            self.id.eq_ignore_ascii_case(&other.id)
        }
    }
}

pub struct App {
    /// Its own number. An answer from the shell finds it by this, wherever it stands by then.
    n: usize,
    pub who: Who,
    pub name: String,
    /// What Windows opens for it: a file, shell:AppsFolder with its id, or a command line.
    pub open: String,
    /// See Pin.
    icon: String,
    pub pinned: bool,
    /// Every window with its screen.
    windows: Vec<(isize, isize)>,
    /// So large an icon the shell was asked for, 0 when it has to be asked again.
    asked: i32,
    /// Its icon as the shell gave it. With many apps the size on the dock changes all the time, and the shell needs up to 0.5 s for one icon.
    picture: Option<Picture>,
    tiles: HashMap<i32, Arc<Tile>>,
}

impl App {
    fn new(who: Who, name: String, open: String, pinned: bool) -> App {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        App { n: NEXT.fetch_add(1, Relaxed), who, name, open, icon: String::new(), pinned, windows: vec![], asked: 0, picture: None, tiles: HashMap::new() }
    }

    /// Its windows on one screen, or on all of them.
    pub fn on(&self, screen: Option<isize>) -> Vec<isize> {
        self.windows.iter().filter(|w| screen.is_none_or(|s| w.1 == s)).map(|w| w.0).collect()
    }

    /// Its name and what opens it. Until the shell tells them its program has to do.
    pub fn known_as(&self) -> (String, String) {
        let or = |own: &String, other| if own.is_empty() { other } else { own.clone() };
        let mut open = or(&self.open, self.who.exe.clone());
        if self.who.id == FOLDERS {
            open = std::env::var("SystemRoot").unwrap_or_default() + r"\explorer.exe"; // its pin and its id only bring the window that is there already
        }
        (or(&self.name, file_name(&self.who.exe)), open)
    }

    pub fn tile(&self, size: i32) -> Arc<Tile> {
        self.tiles.get(&size).cloned().unwrap_or_else(|| Arc::new(Tile::blank(size, false)))
    }
}

/// What the shell tells about an app: its name, what to open, where its icon is if it has one of its own, and the icon.
type Known = (String, String, String, Option<Picture>);
/// The number of the app, and what the shell told.
type Answer = (usize, Known);

pub struct Apps {
    list: Vec<App>,
    pub bin: App,
    bin_was: Vec<u8>,
    /// Where the list of the pinned apps is kept.
    dir: PathBuf,
    /// The tiles are made for a light taskbar.
    light: bool,
    answers: (Sender<Answer>, Receiver<Answer>),
}

impl Apps {
    /// None when the shell does not answer at the first start, before there is a list of our own.
    pub fn new() -> Option<Apps> {
        let bin = App::new(Who::default(), String::new(), BIN.into(), true);
        let mut apps = Apps { list: vec![], bin, bin_was: vec![], dir: data_dir()?, light: false, answers: channel() };
        if let Some(pins) = own_pins(&apps.dir) {
            let app = |p: Pin| App { icon: p.icon, ..App::new(Who { id: p.id, exe: p.exe }, p.name, p.open, true) };
            apps.list = pins.into_iter().map(app).collect();
            return Some(apps);
        }
        // The first start: the pins of Windows, as far as it lets us read them. From then on the list is our own.
        let pins = value(PINS, "Favorites");
        apps.list = shell(move || id_lists(&pins).iter().filter_map(|list| pin(list)).collect::<Vec<App>>())?;
        // Not over a list that another program still holds. And not an empty one: that is the choice to have no pins, and here Windows may just have told
        // us nothing.
        let held = std::fs::read(apps.dir.join("dock.json")).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
        if !apps.list.is_empty() && !held {
            apps.keep();
        }
        Some(apps)
    }

    /// Looks at the files of the pins, the open windows and the bin again.
    pub fn look(&mut self) {
        for app in self.list.iter_mut().filter(|a| is_gone(&a.open)) {
            app.open.clear(); // load() asks again, so the icon and a click both use what is left: its id, or its program
            app.asked = 0;
        }
        give(&mut self.list, windows());
        let bin = value(BIN_NOW, "");
        if bin != self.bin_was {
            self.bin_was = bin;
            self.bin.asked = 0;
        }
    }

    /// What stands on the dock of one screen: every pinned app, and the others that have a window there. Without a screen all of them.
    pub fn on(&self, screen: Option<isize>) -> Vec<&App> {
        self.list.iter().filter(|a| a.pinned || !a.on(screen).is_empty()).collect()
    }

    /// A new pin becomes the last of the pinned apps. Without its pin an app stands behind them, and goes with its last window.
    /// Compares with == because same() would find another app of the same program for a shortcut without an id.
    /// shortcut: two of those for one program cannot be told apart here and in put(), compare what they open when somebody has that.
    pub fn pin(&mut self, who: &Who, on: bool) {
        let Some(at) = self.list.iter().position(|a| a.who == *who && a.pinned != on) else { return };
        let mut app = self.list.remove(at);
        app.pinned = on;
        let behind = self.list.iter().filter(|a| a.pinned).count();
        self.list.insert(behind, app);
        self.keep();
    }

    /// Moves a pinned app to this place among the pinned ones, or to their end when there are fewer. True when something moved.
    /// It does not write, because it is called all the time while the person drags. keep() does that once at the end.
    pub fn put(&mut self, who: &Who, place: usize) -> bool {
        let Some(at) = self.list.iter().position(|a| a.who == *who && a.pinned) else { return false };
        let place = place.min(self.list.iter().filter(|a| a.pinned).count() - 1);
        if at == place {
            return false;
        }
        let app = self.list.remove(at);
        self.list.insert(place, app);
        true
    }

    /// Writes the list. When the disk refuses, the dock goes on with what it has, and the next change writes all of it again.
    pub fn keep(&self) {
        let _ = std::fs::create_dir_all(&self.dir);
        let pin = |a: &App| Pin { name: a.name.clone(), open: a.open.clone(), id: a.who.id.clone(), exe: a.who.exe.clone(), icon: a.icon.clone() };
        let _ = save_pins(&self.dir, &self.list.iter().filter(|a| a.pinned).map(pin).collect::<Vec<_>>());
    }

    /// Gets what is missing: icons in this size, and names of apps that are new. An icon that does not come in time is the plain sign until
    /// it comes: right after the start of Windows the shell can be slow, and one new app must not keep the dock away.
    pub fn load(&mut self, size: i32, light: bool) {
        if light != self.light {
            self.light = light;
            self.list.iter_mut().chain([&mut self.bin]).for_each(|a| a.tiles.clear());
        }
        self.hear();
        let most = LARGEST.max((size as f32 * GROWN).round() as i32);
        let new = self.list.iter_mut().chain([&mut self.bin]).filter(|a| a.asked < most || a.picture.is_none() && !a.tiles.contains_key(&size));
        let ask = new.map(|a| {
            a.asked = most;
            (a.n, a.who.clone(), a.open.clone(), a.icon.clone(), a.windows.first().map_or(0, |w| w.0))
        });
        let asks: Vec<(usize, Who, String, String, isize)> = ask.collect();
        if !asks.is_empty() {
            let (tell, time) = (self.answers.0.clone(), Duration::from_millis(100 + 100 * asks.len() as u64));
            shell_for(time.min(PATIENCE), move || {
                for (n, who, open, icon, window) in asks {
                    let _ = tell.send((n, known(&who, &open, &icon, window, most)));
                }
            });
            self.hear();
        }
        for app in self.list.iter_mut().chain([&mut self.bin]).filter(|a| !a.tiles.contains_key(&size)) {
            if app.tiles.len() >= 3 {
                app.tiles.clear(); // every size takes 32 KB, and what is on a dock is held there
            }
            app.tiles.insert(size, Arc::new(tile(app.picture.as_ref(), size, light)));
        }
    }

    /// Takes what the shell has told since the last time.
    fn hear(&mut self) {
        while let Ok((n, (name, open, icon, picture))) = self.answers.1.try_recv() {
            let Some(app) = self.list.iter_mut().chain([&mut self.bin]).find(|a| a.n == n) else { continue };
            if app.name.is_empty() {
                // A protected program says nothing about itself, then the title of its window has to do.
                app.name = if name.is_empty() { app.windows.first().map_or(String::new(), |w| title(w.0)) } else { name };
            }
            if app.open.is_empty() {
                (app.open, app.icon) = (open, icon);
            }
            if picture.is_some() {
                (app.picture, app.tiles) = (picture, HashMap::new()); // or the one it has stays
            }
        }
    }
}

/// The list of the pinned apps, None at the first start. A damaged one is kept under another name, so that nobody loses it without a trace.
fn own_pins(dir: &Path) -> Option<Vec<Pin>> {
    let file = dir.join("dock.json");
    drift_common::wait_for(&file);
    let pins = saved_pins(dir);
    if pins.is_none() && file.exists() {
        let _ = std::fs::copy(&file, dir.join("dock.damaged.json"));
    }
    pins
}

/// Gives every open window to its app. New apps come at the end, so nothing changes its place, and an app without a pin goes with
/// its last window.
fn give(apps: &mut Vec<App>, open: Vec<(Who, isize, isize)>) {
    apps.iter_mut().for_each(|a| a.windows.clear());
    for (who, window, screen) in open {
        let at = apps.iter().position(|a| a.who.same(&who)).unwrap_or(apps.len());
        if at == apps.len() {
            apps.push(App::new(who, String::new(), String::new(), false));
        }
        apps[at].windows.push((window, screen));
    }
    apps.retain_mut(|a| {
        a.windows.sort(); // Windows lists the front one first, and that changes all the time
        a.pinned || !a.windows.is_empty()
    });
}

/// Windows keeps a file for every pin of its own, and deletes it when the person takes the pin away there.
/// shortcut: this asks the disk on the dock's own thread, give it another one when somebody has AppData on a network drive.
fn is_gone(open: &str) -> bool {
    open.contains(r"\User Pinned\") && matches!(Path::new(open).try_exists(), Ok(false))
}

/// A value from the registry, empty when there is none.
pub fn value(key: &str, name: &str) -> Vec<u8> {
    read(key, name).ok().flatten().map_or(vec![], |(_, data)| data)
}

/// The pins of the Windows taskbar in their order: 00, a size, an id list of that size, and so on. ff is the end.
fn id_lists(mut data: &[u8]) -> Vec<Vec<u8>> {
    let mut all = vec![];
    while let [0, a, b, c, d, more @ ..] = data {
        let size = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        if size == 0 || size > more.len() {
            break;
        }
        all.push([&more[..size], &[0, 0]].concat()); // an id list ends with two zeros
        data = &more[size..];
    }
    all
}

/// So long anybody waits for the shell.
const PATIENCE: Duration = Duration::from_secs(3);

/// Asks the Windows shell something on a thread of its own: icons and names come from other people's code, and that can hang.
pub fn shell<T: Send + 'static>(ask: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    shell_for(PATIENCE, ask)
}

fn shell_for<T: Send + 'static>(time: Duration, ask: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tell, answer) = channel();
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = tell.send(ask());
        CoUninitialize();
    });
    answer.recv_timeout(time).ok()
}

/// The plain sign for an app without an icon.
fn tile(icon: Option<&Picture>, size: i32, light: bool) -> Tile {
    icon.map_or_else(|| Tile::blank(size, light), |i| Tile::new(i, size, light))
}

pub fn text(from: windows::core::Result<PWSTR>) -> String {
    let Ok(p) = from else { return String::new() };
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn pin(list: &[u8]) -> Option<App> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromIDList(list.as_ptr() as *const ITEMIDLIST).ok()?;
        let place = text(item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING));
        let who = Who { id: text(item.GetString(&APP_ID)), exe: text(item.GetString(&LINK_TARGET)) };
        // An app from the Store has no file, only its id.
        let open = if place.contains('\\') { place } else { format!(r"shell:AppsFolder\{place}") };
        Some(App::new(who, text(item.GetDisplayName(SIGDN_NORMALDISPLAY)), open, true))
    }
}

/// What a window says about its app, by the number that Windows gave to this property.
fn says(w: HWND, what: u32) -> String {
    let key = PROPERTYKEY { pid: what, ..APP_ID };
    let told = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(windows::Win32::Foundation::HWND(w as _)).and_then(|s| s.GetValue(&key)) };
    told.map_or(String::new(), |v| v.to_string())
}

/// The icon at a place as Windows writes it: a file, a comma, and a number in this file.
fn icon_at(place: &str) -> Option<Picture> {
    let (file, number) = place.rsplit_once(',')?;
    let (mut path, number) = (wide(file), number.trim().parse().ok()?);
    path.resize(path.len().max(260), 0); // Windows may read so much
    unsafe {
        let (mut icon, mut parts): (HICON, ICONINFO) = (null_mut(), zeroed());
        if PrivateExtractIconsW(path.as_ptr(), number, 256, 256, &mut icon, null_mut(), 1, 0) != 1 || icon.is_null() {
            return None;
        }
        let mut picture = None;
        if GetIconInfo(icon, &mut parts) != 0 {
            picture = Picture::from_bitmap(parts.hbmColor);
            DeleteObject(parts.hbmColor);
            DeleteObject(parts.hbmMask);
        }
        DestroyIcon(icon);
        picture
    }
}

/// The shell says this instead of an icon while another thread is getting the same one. In Windows its name is E_PENDING.
const NOT_YET: HRESULT = HRESULT(0x8000000A_u32 as i32);

pub fn known(who: &Who, open: &str, icon: &str, window: isize, most: i32) -> Known {
    #[cfg(test)]
    if who.id == "slow" {
        thread::sleep(Duration::from_millis(1500));
    }
    if let Some(p) = icon_at(icon) {
        return (file_name(&who.exe), open.into(), icon.into(), Some(p.at_most(most)));
    }
    let by_id = if who.id.is_empty() { String::new() } else { format!(r"shell:AppsFolder\{}", who.id) };
    let first = if open.is_empty() { by_id } else { open.to_string() };
    for way in [first, who.exe.clone()].into_iter().filter(|w| !w.is_empty()) {
        unsafe {
            let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(way.as_str()), None) else { continue };
            let described = if way == who.exe { text(item.GetString(&DESCRIPTION)) } else { text(item.GetDisplayName(SIGDN_NORMALDISPLAY)) };
            let name = if described.trim().is_empty() { file_name(&way) } else { described };
            let image = |size| {
                let (factory, end) = (item.cast::<IShellItemImageFactory>().ok()?, Instant::now() + PATIENCE);
                let mut b = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY);
                while Instant::now() < end && b.as_ref().is_err_and(|e| e.code() == NOT_YET) {
                    thread::sleep(Duration::from_millis(20));
                    b = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY);
                }
                let b = b.ok()?;
                let p = Picture::from_bitmap(b.0);
                DeleteObject(b.0);
                p
            };
            let icon = image(256).and_then(|p| if p.framed() { image(48) } else { Some(p) });
            let kept = |icon: Option<Picture>| icon.map(|p| p.at_most(most));
            // Windows knows no app with this id, so only its program is left. But every profile of Chrome is the same program, and its window
            // tells the rest. The Windows taskbar shows that too. A name with @ is only the address of a name.
            if open.is_empty() && way == who.exe {
                let [command, place, own] = [2, 3, 4].map(|what| says(window as HWND, what));
                if !command.is_empty() && !own.is_empty() && !own.starts_with('@') {
                    let icon = icon_at(&place).or(icon);
                    return (own, command, place, kept(icon));
                }
            }
            return (name, way, String::new(), kept(icon));
        }
    }
    (file_name(&who.exe), who.exe.clone(), String::new(), None)
}

/// The name and the icon of a program. One of its windows tells more than its file, 0 when it has none. Both are kept, because the shell
/// needs up to 30 ms for each program, and 0.1 s on a busy computer.
pub fn program(exe: &str, window: isize, size: i32, light: bool) -> (String, Arc<Tile>) {
    static KEPT: Mutex<BTreeMap<(String, i32, bool), (String, Arc<Tile>)>> = Mutex::new(BTreeMap::new());
    let key = (exe.to_string(), size, light);
    if let Some(one) = KEPT.lock().unwrap().get(&key) {
        return one.clone();
    }
    let who = if window == 0 { Who { exe: exe.into(), ..Who::default() } } else { who(window as HWND) };
    let (name, _, _, picture) = known(&who, "", "", window, LARGEST);
    let one = (name, Arc::new(tile(picture.as_ref(), size, light)));
    if picture.is_some() {
        KEPT.lock().unwrap().insert(key, one.clone()); // without its icon it is asked again the next time
    }
    one
}

fn file_name(path: &str) -> String {
    Path::new(path).file_stem().map_or(String::new(), |s| s.to_string_lossy().into())
}

/// Whether the desktop is what one sees: it is in front, and no window of an app lies above it. After a mere click on the wallpaper the
/// windows are still there. None when what is in front says nothing about it, like the Start menu.
pub fn desktop_shows(front: HWND) -> Option<bool> {
    let style = |w: HWND| unsafe { GetWindowLongW(w, GWL_EXSTYLE) as u32 };
    let there = |w: HWND| unsafe {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as _, 4);
        IsWindowVisible(w) != 0 && IsIconic(w) == 0 && cloaked == 0
    };
    let app = |w: HWND| unsafe {
        let own = style(w) & WS_EX_APPWINDOW != 0 || (style(w) & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 && GetWindow(w, GW_OWNER).is_null());
        there(w) && own
    };
    if front.is_null() {
        return None;
    }
    let mut class = [0u16; 16];
    let n = unsafe { GetClassNameW(front, class.as_mut_ptr(), 16) }.max(0) as usize;
    if !matches!(String::from_utf16_lossy(&class[..n]).as_str(), "Progman" | "WorkerW") {
        // A dialog like Run is no app, but nothing may lie over it. What belongs to Windows, like the Start menu, stays on top.
        return (app(front) || there(front) && style(front) & WS_EX_TOPMOST == 0).then_some(false);
    }
    // One that stays on top of everything does not hide the desktop.
    Some(!top_windows().into_iter().take_while(|w| *w != front).any(|w| style(w) & WS_EX_TOPMOST == 0 && app(w)))
}

pub fn top_windows() -> Vec<HWND> {
    unsafe extern "system" fn add(w: HWND, list: LPARAM) -> i32 {
        (*(list as *mut Vec<HWND>)).push(w);
        1
    }
    let mut all: Vec<HWND> = vec![];
    unsafe { EnumWindows(Some(add), &mut all as *mut Vec<HWND> as LPARAM) };
    all
}

/// Windows lays a copy over a window that does not answer, and the copy belongs to another program. The real one is still there.
fn is_copy(w: HWND) -> bool {
    let mut class = [0u16; 8];
    let n = unsafe { GetClassNameW(w, class.as_mut_ptr(), 8) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n]) == "Ghost"
}

/// Every window that has a place on the taskbar, by the same rule as Windows, with its app and its screen.
fn windows() -> Vec<(Who, isize, isize)> {
    #[cfg(test)]
    if let Some(all) = invented::OPEN.with_borrow(Clone::clone) {
        return all;
    }
    let deleted = wide("ITaskList_Deleted"); // an app took its button away
    let has_place = |w: &HWND| unsafe {
        let mut cloaked = 0u32; // on another desktop, or an app from the Store that sleeps
        DwmGetWindowAttribute(*w, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as _, 4);
        let ex = GetWindowLongW(*w, GWL_EXSTYLE) as u32;
        let own = ex & WS_EX_APPWINDOW != 0 || (ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 && GetWindow(*w, GW_OWNER).is_null());
        IsWindowVisible(*w) != 0 && cloaked == 0 && own && GetPropW(*w, deleted.as_ptr()).is_null() && !is_copy(*w)
    };
    top_windows().into_iter().filter(has_place).map(|w| (who(w), w as isize, screen_of(w as isize))).collect()
}

/// The file of a program that runs. Empty when it does not tell.
fn file_of(p: HANDLE) -> String {
    let (mut path, mut n) = ([0u16; 1024], 1024);
    let told = unsafe { QueryFullProcessImageNameW(p, 0, path.as_mut_ptr(), &mut n) } != 0;
    if told { String::from_utf16_lossy(&path[..n as usize]) } else { String::new() }
}

/// All windows of every program, also the hidden ones and those that only hear messages. The key is its file in small letters.
pub fn programs() -> HashMap<String, Vec<isize>> {
    let (mut all, mut hears) = (top_windows(), null_mut());
    loop {
        hears = unsafe { FindWindowExW(HWND_MESSAGE, hears, null(), null()) };
        if hears.is_null() {
            break;
        }
        all.push(hears);
    }
    let (mut files, mut found) = (HashMap::new(), HashMap::<String, Vec<isize>>::new());
    for w in all {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(w, &mut process) };
        let file = files.entry(process).or_insert_with(|| unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
            let file = if p.is_null() { String::new() } else { file_of(p) };
            CloseHandle(p);
            file.to_lowercase()
        });
        found.entry(file.clone()).or_default().push(w as isize);
    }
    found
}

fn who(w: HWND) -> Who {
    let mut id = says(w, APP_ID.pid);
    let mut exe = String::new();
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(w, &mut process);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if !p.is_null() {
            exe = file_of(p);
            let (mut own, mut n) = ([0u16; 256], 256);
            if id.is_empty() && GetApplicationUserModelId(p, &mut n, own.as_mut_ptr()) == 0 {
                id = String::from_utf16_lossy(&own[..n as usize - 1]);
            }
            CloseHandle(p);
        }
    }
    if id.is_empty() && file_name(&exe).eq_ignore_ascii_case("explorer") {
        id = FOLDERS.into(); // its pin has this id and no program
    }
    if id.is_empty() && exe.is_empty() {
        id = format!("window {}", w as usize); // a protected program, and without any name it would be a new app at every look
    }
    Who { id, exe }
}

/// What covers a whole screen and has no title bar. A maximised window has one, also when it does not draw it.
pub fn is_full(style: u32, window: [i32; 4], screen: [i32; 4]) -> bool {
    let covers = window[0] <= screen[0] && window[1] <= screen[1] && window[2] >= screen[2] && window[3] >= screen[3];
    covers && style & WS_CAPTION != WS_CAPTION
}

/// A layer that lies over a game, like the one of Discord. Others that let the mouse or the keyboard through are left out by `edges` already.
fn is_overlay(ex: u32) -> bool {
    ex & WS_EX_TOPMOST != 0 && ex & (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) != 0
}

/// The first of these windows that fills the screen, with its style, its extended style and its edges.
/// Small things without a title bar above it do not count, a normal window does.
fn first_full<T>(windows: impl Iterator<Item = (T, u32, u32, [i32; 4])>, screen: [i32; 4]) -> Option<T> {
    for (w, style, _ex, at) in windows {
        if at[0] >= screen[2] || at[2] <= screen[0] || at[1] >= screen[3] || at[3] <= screen[1] {
            continue;
        }
        if is_full(style, at, screen) {
            return Some(w);
        }
        if style & WS_CAPTION == WS_CAPTION {
            return None;
        }
    }
    None
}

/// Not our own pictures of a window on its way: they can cover a whole screen, and are no film.
fn seen(w: HWND) -> Option<(HWND, u32, u32, [i32; 4])> {
    if unsafe { IsWindowVisible(w) } == 0 || crate::glass::grow::is_ours(w) {
        return None;
    }
    let RECT { left, top, right, bottom } = edges(w)?;
    unsafe { Some((w, GetWindowLongW(w, GWL_STYLE) as u32, GetWindowLongW(w, GWL_EXSTYLE) as u32, [left, top, right, bottom])) }
}

/// Is a game or a video in full screen here?
pub fn full_screen(screen: [i32; 4]) -> bool {
    first_full(top_windows().into_iter().filter_map(seen), screen).is_some()
}

/// The app that is in full screen here: first the window that has the keyboard, then the others from the top, and never an overlay.
pub fn filling(screen: [i32; 4]) -> Option<HWND> {
    let front = unsafe { GetForegroundWindow() };
    first_full(std::iter::once(front).chain(top_windows()).filter_map(seen).filter(|w| !is_overlay(w.2)), screen)
}

/// The class of a window and the file of its program. The file is empty when Windows does not tell it.
pub fn class_and_file(w: HWND) -> (String, String) {
    let (mut class, mut process) = ([0u16; 64], 0);
    unsafe {
        let n = GetClassNameW(w, class.as_mut_ptr(), 64).max(0) as usize;
        GetWindowThreadProcessId(w, &mut process);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        let file = if p.is_null() { String::new() } else { file_of(p) };
        if !p.is_null() {
            CloseHandle(p);
        }
        (String::from_utf16_lossy(&class[..n]), file)
    }
}

/// Is the cover of a screenshot tool here?
pub fn covered(screen: [i32; 4]) -> bool {
    top_windows().into_iter().any(|w| drift_common::covers(w, screen))
}

pub fn title(w: isize) -> String {
    let mut text = [0u16; 256];
    let n = unsafe { GetWindowTextW(w as HWND, text.as_mut_ptr(), 256) };
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

/// Also when one of its own dialogs is in front. Never when it is minimized: Explorer keeps the keyboard even then.
pub fn in_front(w: isize) -> bool {
    unsafe { GetAncestor(crate::glass::stage::front(), GA_ROOTOWNER) as isize == w && IsIconic(w as HWND) == 0 }
}

/// The edges of two windows can lie over each other by this much and nobody would say that one covers the other.
const FRAME: i32 = 8;

/// Does a click send this window away? Yes when it has the keyboard, and also when nobody else's window lies over it: to bring it would change
/// nothing that the person can see. That is so after a click on the desktop, the island or a widget, or while they work on another screen.
pub fn in_sight(w: isize) -> bool {
    let (h, me) = (w as HWND, unsafe { GetCurrentProcessId() });
    if in_front(w) {
        return true;
    }
    if unsafe { IsWindowVisible(h) == 0 || IsIconic(h) != 0 } {
        return false;
    }
    let style = |w: HWND| unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32;
    let (normal, high) = (windows(), style(h) & WS_EX_TOPMOST != 0);
    let (mut others, mut own) = (vec![], vec![]);
    for (i, x) in top_windows().into_iter().enumerate() {
        let (root, mut process) = (unsafe { GetAncestor(x, GA_ROOTOWNER) }, 0);
        unsafe { GetWindowThreadProcessId(x, &mut process) };
        if let Some((.., ex, at)) = seen(x) {
            if root == h {
                own.push((i, at)); // itself and its dialogs are one thing
            } else if process != me && !is_overlay(ex) && (high || ex & WS_EX_TOPMOST == 0) && normal.iter().any(|n| n.1 == root as isize) {
                others.push((i, at)); // what stays on top of everything would still lie there when this window comes
            }
        }
        if x == h {
            break;
        }
    }
    !own.is_empty() && !covered_by(&own, &others)
}

/// Lies one of `others` above one of `own`, and over a part of it? Each with its place from the top.
fn covered_by(own: &[(usize, [i32; 4])], others: &[(usize, [i32; 4])]) -> bool {
    let over = |a: &[i32; 4], b: &[i32; 4]| a[2].min(b[2]) - a[0].max(b[0]) > FRAME && a[3].min(b[3]) - a[1].max(b[1]) > FRAME;
    own.iter().any(|(i, a)| others.iter().any(|(n, b)| n < i && over(a, b)))
}

pub fn minimise(w: isize) {
    if unsafe { ShowWindowAsync(w as HWND, SW_MINIMIZE) } == 0 {
        // Windows does not let us do that to a program that runs as administrator, but it takes what its own button sends.
        unsafe { PostMessageW(w as HWND, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0) };
    }
}

/// Does this window wait for an answer? Then its question comes to the front and flashes. Windows' own button does not minimize such a window
/// either, and some programs throw the question away when somebody else does.
pub fn asks(w: isize) -> bool {
    let w = w as HWND;
    unsafe {
        if IsWindowVisible(w) == 0 || IsIconic(w) != 0 || IsWindowEnabled(w) != 0 {
            return false;
        }
        let above = |x: HWND| Some(GetWindow(x, GW_OWNER)).filter(|o| !o.is_null());
        let is_question = |x: &HWND| IsWindowVisible(*x) != 0 && IsWindowEnabled(*x) != 0 && std::iter::successors(above(*x), |x| above(*x)).any(|o| o == w);
        let Some(question) = top_windows().into_iter().find(is_question) else { return false };
        SetForegroundWindow(question);
        let cb = size_of::<FLASHWINFO>() as u32;
        FlashWindowEx(&FLASHWINFO { cbSize: cb, hwnd: question, dwFlags: FLASHW_CAPTION, uCount: 3, dwTimeout: 80 });
    }
    true
}

/// As the X of the window does it, so an app can still ask to save.
pub fn close(w: isize) {
    unsafe { PostMessageW(w as HWND, WM_SYSCOMMAND, SC_CLOSE as usize, 0) };
}

/// The one of these windows that is furthest in front, so the one that was used last.
pub fn last_used(windows: &[isize]) -> Option<isize> {
    top_windows().into_iter().map(|w| w as isize).find(|w| windows.contains(w))
}

/// All of these windows are minimized: the one that went last. Windows puts a window that goes behind all others.
pub fn went_last(windows: &[isize]) -> Option<isize> {
    let all_gone = windows.iter().all(|w| unsafe { IsIconic(*w as HWND) } != 0);
    top_windows().into_iter().rev().map(|w| w as isize).find(|w| all_gone && windows.contains(w))
}

pub fn bring(w: isize) {
    unsafe {
        let w = w as HWND;
        if IsIconic(w) != 0 && ShowWindowAsync(w, SW_RESTORE) == 0 {
            SwitchToThisWindow(w, 1); // Windows lets nobody else restore a program that runs as administrator
        }
        SetForegroundWindow(GetLastActivePopup(w)); // a dialog that is open there, or the window itself
    }
}

/// A command line in two: the program, and what it is told. Everything else stays as it is.
fn split(what: &str) -> (&str, &str) {
    if let Some(quoted) = what.strip_prefix('"') {
        return quoted.split_once('"').unwrap_or((quoted, ""));
    }
    what.to_ascii_lowercase().find(".exe ").map_or((what, ""), |at| what.split_at(at + 4))
}

/// Opens a file, an app or a folder, or runs a command line. On a thread of its own, because an app can take its time to start.
pub fn open(what: &str) {
    if what.is_empty() {
        return; // Windows would open some folder
    }
    let (file, told) = split(what);
    let (file, told) = (wide(file), wide(told));
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut how: SHELLEXECUTEINFOW = zeroed();
        how.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        how.fMask = SEE_MASK_NOASYNC; // this thread ends right after
        how.lpFile = file.as_ptr();
        how.lpParameters = told.as_ptr();
        how.nShow = SW_SHOWNORMAL;
        ShellExecuteExW(&mut how);
        CoUninitialize();
    });
}

pub fn open_bin() {
    open(BIN);
}

/// Presses the Windows key together with another one: A opens the quick settings, N the notifications and the calendar. False when it did not.
/// shortcut: while a program that runs as administrator is in front, Windows takes no keys from others and nothing opens. To change that, open
/// them without keys.
pub fn windows_key(with: char) -> bool {
    assert!(!cfg!(test), "no test may press real keys");
    drift_common::keys::press(&[VK_LWIN, with as u16]).is_ok()
}

/// For the tests of the dock: apps and windows that are not there. While OPEN has something, nobody asks Windows.
#[cfg(test)]
pub mod invented {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        pub static OPEN: RefCell<Option<Vec<(Who, isize, isize)>>> = const { RefCell::new(None) };
    }

    /// Opens a window of this app for each entry: its name, the number of the window, and the screen.
    pub fn open(windows: &[(&str, isize, isize)]) {
        OPEN.set(Some(windows.iter().map(|(name, w, screen)| (who(name), *w, *screen)).collect()));
    }

    pub fn who(name: &str) -> Who {
        Who { id: String::new(), exe: format!("{name}.exe") }
    }

    /// The same, each with the icon of a program of Windows.
    pub fn with_icons(pins: &[(&str, &str)]) -> Apps {
        let mut all = apps(&pins.iter().map(|p| p.0).collect::<Vec<_>>());
        let root = std::env::var("SystemRoot").unwrap_or_default();
        all.list.iter_mut().zip(pins).for_each(|(app, (_, file))| app.icon = format!(r"{root}\{file},0"));
        all
    }

    /// Nothing is pinned but these.
    pub fn apps(pins: &[&str]) -> Apps {
        let list = pins.iter().map(|name| App::new(who(name), name.to_string(), format!("{name}.exe"), true)).collect();
        let bin = App::new(Who::default(), "Recycle Bin".into(), "no bin".into(), true);
        Apps { list, bin, bin_was: vec![], dir: std::env::temp_dir().join("drift-invented"), light: false, answers: channel() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(id: &str, exe: &str) -> Who {
        Who { id: id.into(), exe: exe.into() }
    }

    #[test]
    fn what_covers_a_window() {
        let (own, dialog) = ((3, [0, 0, 800, 600]), (1, [300, 200, 1000, 400]));
        assert!(!covered_by(&[own], &[]));
        assert!(covered_by(&[own], &[(2, [700, 500, 1500, 1100])]), "a part of it");
        assert!(!covered_by(&[own], &[(2, [792, 0, 1500, 600]), (1, [0, 592, 800, 1200])]), "only the frames");
        assert!(!covered_by(&[own], &[(4, [0, 0, 800, 600])]), "lies below");
        assert!(covered_by(&[dialog, own], &[(0, [900, 200, 1500, 400])]), "its dialog counts");
        assert!(!covered_by(&[dialog, own], &[(2, [900, 200, 1500, 400])]), "that lies between them, and not over the window");
    }

    #[test]
    fn a_window_finds_its_app() {
        // Measured: Chrome has an id in both, another app in neither, File Explorer only in its pin (see fn who).
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        assert!(who("Chrome", chrome).same(&who("chrome", chrome)));
        assert!(who("", r"C:\Paint\Paint.exe").same(&who("", r"c:\paint\paint.exe")));
        assert!(who("Slack", r"C:\slack.exe").same(&who("", r"C:\slack.exe")), "only the shortcut has an id");
        assert!(!who("Chrome", chrome).same(&who("Chrome._crx_mail", chrome)), "a web app of the browser is an app of its own");
        assert!(!who("", "").same(&who("", "")), "two unknown ones are not the same");
    }

    #[test]
    fn a_profile_of_a_browser_has_its_own_command_line_and_icon() {
        // Measured: this is what Chrome says about a window of its second profile.
        let chrome = r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --profile-directory="Profile 3""#;
        assert_eq!(split(chrome), (r"C:\Program Files\Google\Chrome\Application\chrome.exe", r#" --profile-directory="Profile 3""#));
        assert_eq!(split(r"C:\Mail\mail.exe --new"), (r"C:\Mail\mail.exe", " --new"), "without quotes");
        for one in [r"C:\A B\Chrome.lnk", r"shell:AppsFolder\Mail!App", r"C:\Paint\Paint.exe", BIN] {
            assert_eq!(split(one), (one, ""), "not a command line");
        }
        let explorer = format!(r"{}\explorer.exe,0", std::env::var("SystemRoot").unwrap());
        assert!(icon_at(&explorer).is_some_and(|p| p.w == 256 && p.light() > 0.0));
        assert!(["", "explorer.exe", r"C:\nothing.ico,0", r"C:\nothing.ico,x"].iter().all(|p| icon_at(p).is_none()));
    }

    #[test]
    fn a_dock_has_the_pins_and_the_windows_of_its_own_screen_or_of_all() {
        let (main, second) = (1, 2);
        let app = |exe, pinned| App::new(who("", exe), "".into(), "".into(), pinned);
        let mut apps = Apps { list: vec![app("pin", true)], bin: app("", true), bin_was: vec![], dir: PathBuf::new(), light: false, answers: channel() };
        let mut names = |open| {
            give(&mut apps.list, open);
            [Some(main), Some(second), None].map(|s| apps.on(s).iter().map(|a| format!("{}{}", a.who.exe, a.on(s).len())).collect::<Vec<_>>().join(" "))
        };
        assert_eq!(names(vec![(who("", "b"), 11, main), (who("", "a"), 12, second), (who("", "b"), 10, main)]), ["pin0 b2", "pin0 a1", "pin0 b2 a1"]);
        let moved = names(vec![(who("", "a"), 12, main), (who("", "b"), 10, main), (who("", "b"), 11, second), (who("", "PIN"), 5, second)]);
        assert_eq!(moved, ["pin0 b1 a1", "pin1 b1", "pin1 b2 a1"], "moved, and nobody changed places");
        assert_eq!(names(vec![]), ["pin0"; 3], "closed");
    }

    #[test]
    fn an_answer_that_comes_late_still_brings_name_and_icon() {
        let app = |exe| App::new(who("", exe), "".into(), "".into(), true);
        let mut apps = Apps { list: vec![app("a"), app(r"C:\b.exe")], bin: app(""), bin_was: vec![], dir: PathBuf::new(), light: false, answers: channel() };
        let blank = Arc::new(Tile::blank(32, false));
        apps.list[1].tiles.insert(32, blank.clone()); // it was drawn without its icon
        let (n, tell) = (apps.list[1].n, apps.answers.0.clone());
        let answer = |n| (n, ("Mail".to_string(), "mail.lnk".to_string(), String::new(), Some(Tile::start(32, false).rest)));
        apps.list.swap(0, 1);
        tell.send(answer(usize::MAX)).unwrap();
        apps.hear();
        assert!(apps.list[0].tile(32) == blank && apps.list[0].name.is_empty(), "for an app that is gone by now");
        assert_eq!(apps.list[0].known_as(), (file_name(r"C:\b.exe"), r"C:\b.exe".to_string()));
        tell.send(answer(n)).unwrap();
        apps.hear();
        assert!(apps.list[0].picture.is_some() && apps.list[0].tiles.is_empty() && apps.list[1].picture.is_none(), "the right one");
        assert_eq!(apps.list[0].known_as(), ("Mail".to_string(), "mail.lnk".to_string()));
        apps.list[0].who.id = FOLDERS.into();
        assert!(apps.list[0].known_as().1.ends_with(r"\explorer.exe"), "only the program opens another window");
    }

    #[test]
    fn another_size_or_theme_needs_no_new_answer_from_the_shell() {
        let list = vec![App::new(who("", &(std::env::var("SystemRoot").unwrap() + r"\explorer.exe")), "".into(), "".into(), true)];
        let mut apps = Apps { list, bin: App::new(Who::default(), "".into(), BIN.into(), true), bin_was: vec![], dir: PathBuf::new(), light: false, answers: channel() };
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while *apps.list[0].tile(52) == Tile::blank(52, false) {
            assert!(std::time::Instant::now() < end, "the shell tells its icon");
            apps.load(52, false);
        }
        (apps.list[0].who.exe, apps.list[0].open) = ("gone.exe".into(), "gone.exe".into()); // from now on it has nothing to tell
        for (size, light) in [(50, false), (47, false), (47, true), (52, false)] {
            apps.load(size, light);
            assert!(*apps.list[0].tile(size) != Tile::blank(size, light), "icons of {size} px, light {light}: one more app on a narrow screen makes all of them smaller");
        }
    }

    #[test]
    fn a_screen_at_300_percent_gets_icons_that_are_large_enough() {
        let mut apps = invented::apps(&[]);
        apps.list = vec![App::new(who("", &(std::env::var("SystemRoot").unwrap() + r"\explorer.exe")), "".into(), "".into(), true)];
        for size in [52, 156] {
            let (needs, end) = ((size as f32 * GROWN) as i32, std::time::Instant::now() + Duration::from_secs(5));
            while apps.list[0].picture.as_ref().map_or(0, |p| p.w) < needs {
                assert!(std::time::Instant::now() < end, "under the mouse an icon of {size} px needs {needs} px, and {:?} are kept", apps.list[0].picture.as_ref().map(|p| p.w));
                apps.load(size, false);
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn all_who_ask_for_the_same_icon_at_once_get_it() {
        for program in ["regedit.exe", "notepad.exe", r"System32\mmc.exe", r"System32\cmd.exe"] {
            let (who, go) = (who("", &format!(r"{}\{program}", std::env::var("SystemRoot").unwrap())), Arc::new(std::sync::Barrier::new(4)));
            let all: Vec<_> = (0..4).map(|_| (who.clone(), go.clone())).map(|(who, go)| thread::spawn(move || {
                go.wait();
                shell(move || known(&who, "", "", 0, LARGEST)).is_some_and(|k| k.3.is_some())
            })).collect();
            let got: Vec<bool> = all.into_iter().map(|t| t.join().unwrap()).collect();
            assert_eq!(got, [true; 4], "{program}: the others got the plain sign, and that stayed");
        }
    }

    #[test]
    fn a_slow_shell_does_not_hold_the_dock_up() {
        let app = |id| App::new(who(id, "nothing.exe"), "".into(), "".into(), false);
        let mut apps = Apps { list: vec![app("fast")], bin: app("fast"), bin_was: vec![], dir: PathBuf::new(), light: false, answers: channel() };
        apps.load(52, false);
        apps.list.push(app("slow"));
        let since = std::time::Instant::now();
        apps.load(52, false);
        assert!(since.elapsed() < Duration::from_millis(400), "the dock waited {:?} for the icon of one app", since.elapsed());
    }

    #[test]
    fn the_person_pins_unpins_and_sorts() {
        let dir = std::env::temp_dir().join(format!("drift-dock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = |exe| App::new(who("", exe), "".into(), "".into(), true);
        let mut apps = Apps { list: vec![app("a"), app("b"), app("c")], bin: app(""), bin_was: vec![], dir, light: false, answers: channel() };
        let names = |apps: &Apps| {
            apps.list.iter().map(|a| format!("{}{}", a.who.exe, if a.pinned { "!" } else { "" })).collect::<Vec<_>>().join(" ")
        };
        let saved = |apps: &Apps| saved_pins(&apps.dir).unwrap().into_iter().map(|p| p.exe).collect::<Vec<_>>().join(" ");
        give(&mut apps.list, vec![(who("", "x"), 1, 1), (who("", "y"), 2, 1), (who("", "a"), 3, 1)]);
        apps.pin(&who("", "y"), true);
        assert_eq!(names(&apps), "a! b! c! y! x", "the last of the pinned ones");
        apps.pin(&who("", "a"), false);
        assert_eq!((names(&apps).as_str(), saved(&apps).as_str()), ("b! c! y! a x", "b c y"), "right behind them, and written at once");
        give(&mut apps.list, vec![(who("", "x"), 1, 1)]);
        assert_eq!(names(&apps), "b! c! y! x", "without a pin it goes with its last window");
        assert!(apps.put(&who("", "y"), 0) && !apps.put(&who("", "y"), 0), "the second time it is there already");
        assert!(apps.put(&who("", "b"), 9) && !apps.put(&who("", "x"), 0), "what is not pinned never moves");
        assert_eq!(names(&apps), "y! c! b! x", "and nothing gets behind the pinned ones");
        apps.keep();
        assert_eq!(saved(&apps), "y c b");
        std::fs::remove_dir_all(&apps.dir).unwrap();
    }

    #[test]
    fn a_damaged_list_of_pins_is_kept_beside_the_new_one() {
        let dir = std::env::temp_dir().join(format!("drift-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(own_pins(&dir).is_none() && !dir.join("dock.damaged.json").exists(), "the first start");
        std::fs::write(dir.join("dock.json"), r#"[{"name":"Chro"#).unwrap();
        assert!(own_pins(&dir).is_none());
        assert_eq!(std::fs::read_to_string(dir.join("dock.damaged.json")).unwrap(), r#"[{"name":"Chro"#);
        // Another program holds the file for a moment, for example to look for viruses.
        save_pins(&dir, &[Pin { exe: "a".into(), ..Pin::default() }]).unwrap();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(dir.join("dock.json")).unwrap();
        assert!(saved_pins(&dir).is_none(), "nobody can read it now");
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert_eq!(own_pins(&dir).map(|p| p.len()), Some(1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_pin_notices_when_windows_deletes_its_file() {
        let dir = std::env::temp_dir().join(format!("drift-gone-{}", std::process::id()));
        let folder = dir.join(r"User Pinned\TaskBar");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("App.lnk");
        std::fs::write(&file, "").unwrap();
        let open = file.to_string_lossy();
        assert!(!is_gone(&open));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(is_gone(&open));
        assert!(!is_gone(r"C:\gone\App.exe") && !is_gone(r"shell:AppsFolder\Gone"), "nothing is left for these, so nobody asks at every look");
    }

    #[test]
    fn under_an_overlay_the_game_counts() {
        let (screen, all, game) = ([0, 0, 1920, 1080], [0, 0, 1920, 1080], ("game", 0, 0, [0, 0, 1920, 1080]));
        let app = |windows: &[(&'static str, u32, u32, [i32; 4])]| first_full(windows.iter().copied().filter(|w| !is_overlay(w.2)), screen);
        for with in [WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_EX_NOACTIVATE] {
            assert_eq!(app(&[("overlay", 0, WS_EX_TOPMOST | with, all), game]), Some("game"), "{with:#x}");
        }
        assert_eq!(app(&[game, ("always on top", 0, WS_EX_TOPMOST, all)]), Some("game"), "who has the keyboard is asked first");
        assert_eq!(app(&[("web page", 0, WS_EX_LAYERED, all), game]), Some("web page"), "layered alone is no overlay");
        assert_eq!(app(&[("overlay", 0, WS_EX_TOPMOST | WS_EX_LAYERED, all), ("window", WS_CAPTION, 0, [10, 10, 900, 700])]), None);
    }

    #[test]
    fn full_screen_is_not_the_same_as_maximised() {
        let (main, second) = ([0, 0, 2560, 1440], [2560, -304, 3640, 1616]);
        // Measured: a video in Chrome, a code editor maximised with the Windows taskbar hidden, a chat app as a normal window.
        assert!(is_full(0x170b_0000, main, main));
        assert!(!is_full(0x15c7_0000, second, second));
        assert!(!is_full(0x14cf_0000, [2560, -304, 3624, 624], second));
        assert!(!is_full(0x170b_0000, main, second), "only on its own screen");
        assert!(is_full(0x9400_0000, [-1, -1, 2561, 1441], main), "a game, a little bigger than the screen");
    }

    #[test]
    fn the_cover_of_the_snipping_tool_is_known() {
        let (main, second) = ([0, 0, 2560, 1440], [2560, -304, 3640, 1616]);
        // Measured while an area was marked: one window on each screen, and a hidden one over both.
        use drift_common::is_cover;
        assert!(is_cover(0x0020_0188, main, main) && is_cover(0x0020_0188, second, second));
        assert!(!is_cover(0x0020_0188, second, main), "only on its own screen");
        assert!(!is_cover(0x0020_0100, main, main), "an editor maximised");
        assert!(!is_cover(0x0808_0080, [0, 0, 2559, 1440], main), "the overlay of NVIDIA, which is always there");
        assert!(!is_cover(0x0808_00a8, main, main), "one that lets the mouse through");
    }

    #[test]
    fn the_pins_come_out_in_their_order() {
        assert_eq!(id_lists(&[0, 2, 0, 0, 0, 7, 8, 0, 1, 0, 0, 0, 9, 0xff]), [vec![7, 8, 0, 0], vec![9, 0, 0]]);
        assert!(id_lists(&[]).is_empty() && id_lists(&[0xff]).is_empty());
        assert!(id_lists(&[0, 200, 0, 0, 0, 1]).is_empty(), "cut off");
    }
}
