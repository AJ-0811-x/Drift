//! Cuts the Windows taskbar into one rounded bar or into a dock.
//! Explorer still draws and runs it: this only changes which part of it can be seen.
//! Under a maximised window a plain strip goes behind it, or the wallpaper would show in the gaps.
use drift_common::edges;
use std::{
    collections::HashMap,
    ptr::{null, null_mut},
    sync::Mutex,
    time::{Duration, Instant},
};
use windows::core::Interface;
use windows::Win32::{
    System::{
        Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
        Variant::VARIANT,
    },
    UI::Accessibility::*,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, GetMonitorInfoW, GetWindowRgnBox, MonitorFromWindow,
        SetWindowRgn, UpdateWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, NULLREGION, RGN_OR, SIMPLEREGION,
    },
    System::{
        SystemInformation::OSVERSIONINFOW,
        Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST},
    },
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

type Piece = [i32; 4]; // left, top, right, bottom inside the taskbar
type Outline = (i32, [i32; 4]); // the kind of shape, and its edges

/// The taskbars that are cut now, whether each one was hidden at that moment, and the outline it got.
static CUT: Mutex<Option<HashMap<isize, (Vec<Piece>, bool, Outline)>>> = Mutex::new(None);

/// The build of Windows. 22000 is the first Windows 11.
pub fn build() -> u32 {
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(about: *mut OSVERSIONINFOW) -> i32;
    }
    unsafe {
        let mut about = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..std::mem::zeroed() };
        RtlGetVersion(&mut about);
        about.dwBuildNumber
    }
}

/// In Windows 10 Start, the apps and the clock do not say that they are buttons, and a dock would cut them away. So there it stays one piece.
fn cuts(look: &str, build: u32) -> &str {
    if look == "dock" && build < 22_000 { "rounded" } else { look }
}

/// Buttons that are close together share one piece.
fn pieces(look: &str, width: i32, height: i32, scale: f32, buttons: &[[i32; 2]]) -> Vec<Piece> {
    let px = |n: f32| (n * scale).round() as i32;
    if look == "standard" || width < height {
        return vec![];
    }
    let (top, bottom, edge) = (px(2.0), height - px(2.0), px(6.0));
    let mut groups: Vec<[i32; 2]> = vec![];
    if look == "dock" {
        let mut sorted: Vec<_> = buttons.iter().filter(|b| b[1] > b[0] && b[1] - b[0] < width / 2).copied().collect();
        sorted.sort();
        for [left, right] in sorted {
            match groups.last_mut() {
                Some(g) if left - g[1] <= px(40.0) => g[1] = g[1].max(right),
                _ => groups.push([left, right]),
            }
        }
    }
    if groups.is_empty() {
        return vec![[edge, top, width - edge, bottom]];
    }
    groups.iter().map(|g| [(g[0] - px(8.0)).max(edge), top, (g[1] + px(8.0)).min(width - edge), bottom]).collect()
}

/// True when windows that reach the taskbar leave no gap above it: one maximised, or some side by side.
fn filled(mut windows: Vec<[i32; 2]>, left: i32, right: i32, gap: i32) -> bool {
    windows.sort();
    let end = windows.iter().fold(left, |end, w| if w[0] <= end + gap { end.max(w[1]) } else { end });
    end + gap >= right
}

fn bars() -> Vec<HWND> {
    let mut found = vec![];
    for class in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
        let class: Vec<u16> = class.encode_utf16().chain([0]).collect();
        let mut bar = null_mut();
        loop {
            bar = unsafe { FindWindowExW(null_mut(), bar, class.as_ptr(), null()) };
            if bar.is_null() {
                break;
            }
            found.push(bar);
        }
    }
    found
}

/// Another answer when a screen comes, goes or moves: where the desktop starts, how large it is, and how many screens there are.
pub fn screens() -> [i32; 5] {
    [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_CMONITORS].map(|what| unsafe { GetSystemMetrics(what) })
}

/// Every taskbar there is now, the main one first. Explorer makes new ones when it is restarted. Looking for them is dear.
pub fn all() -> Vec<isize> {
    bars().into_iter().map(|b| b as isize).collect()
}

/// The main taskbar, 0 while there is none.
pub fn first() -> isize {
    bars().first().map_or(0, |b| *b as isize)
}

/// Windows says so when a taskbar has not looked at its messages for 5 s.
pub fn explorer_hangs() -> bool {
    bars().into_iter().any(|bar| unsafe { IsHungAppWindow(bar) } != 0)
}

/// The taskbar of one screen, or the main one when this screen has none.
fn of(screen: isize) -> isize {
    let here = bars().into_iter().find(|b| unsafe { MonitorFromWindow(*b, MONITOR_DEFAULTTONEAREST) } as isize == screen);
    here.map_or_else(first, |b| b as isize)
}


/// For Glass: takes these Windows taskbars off the screen. Explorer shows one again by itself now and then, so call this often. The
/// empty shape is for that moment, so nothing of it can be seen then either. A busy Explorer gives a hidden one its normal shape back.
pub fn away(bars: &[isize]) {
    for bar in bars.iter().map(|b| *b as HWND) {
        if outline(bar).0 != NULLREGION && listens(bar) {
            empty(bar);
        }
        if unsafe { IsWindowVisible(bar) } != 0 {
            unsafe { ShowWindowAsync(bar, SW_HIDE) };
        }
    }
}

/// Does Explorer look at its messages now? It has to take part in a change of the shape, and the dock would stand still until then.
fn listens(bar: HWND) -> bool {
    unsafe { SendMessageTimeoutW(bar, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 10, null_mut()) != 0 }
}

fn empty(bar: HWND) {
    unsafe {
        let nothing = CreateRectRgn(0, 0, 0, 0);
        if SetWindowRgn(bar, nothing, 0) == 0 {
            DeleteObject(nothing);
        }
    }
}

/// Opens Start on this screen, or closes it. The message works also while a program that runs as administrator is in front, for example
/// Task Manager. The Windows key would not: Windows takes no keys from other programs then.
pub fn open_start(screen: isize) {
    open(screen, (UIA_AutomationIdPropertyId, "StartButton"), |bar| unsafe {
        PostMessageW(bar as HWND, WM_SYSCOMMAND, SC_TASKLIST as usize, 0);
    });
}

/// Opens the notifications and the calendar on this screen, or closes them.
pub fn open_calendar(screen: isize) {
    open(screen, (UIA_ClassNamePropertyId, "SystemTray.OmniButtonLeft"), |_| {
        crate::apps::windows_key('N');
    });
}

/// Opens the panel of Wi-Fi, sound and battery on this screen, or closes it. Windows opens it on the main screen only, and the taskbars of
/// the others have no button for it. So it moves over as soon as it is in front. Its first picture comes 0.07 s later, so nobody sees that.
/// It stays above `top`, where the status piece begins: a second click has to reach the signs and not a slider in the panel.
/// shortcut: the panel is known by the name of its kind of window. When Windows changes that, it stays on the main screen.
pub fn open_signs(screen: isize, top: i32) {
    let panel = || unsafe {
        let (front, mut class) = (GetForegroundWindow(), [0u16; 32]);
        let n = GetClassNameW(front, class.as_mut_ptr(), 32).max(0) as usize;
        (String::from_utf16_lossy(&class[..n]) == "ControlCenterWindow").then_some(front)
    };
    let closes = panel().is_some();
    if !crate::apps::windows_key('A') || closes || screen == unsafe { MonitorFromWindow(first() as HWND, MONITOR_DEFAULTTONEAREST) } as isize {
        return;
    }
    std::thread::spawn(move || {
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) }; // for some ms of work, also when the computer is busy
        // The first time after a start of Windows it takes longer.
        let (mut end, mut gap) = (Instant::now() + Duration::from_secs(3), None);
        while Instant::now() < end {
            if let Some(panel) = panel() {
                let mut r: RECT = unsafe { std::mem::zeroed() };
                unsafe { GetWindowRect(panel, &mut r) };
                let own = area(unsafe { MonitorFromWindow(panel, MONITOR_DEFAULTTONEAREST) });
                let first = gap.is_none();
                let gap = *gap.get_or_insert([own.right - r.right, own.bottom - r.bottom]);
                let at = corner([r.right - r.left, r.bottom - r.top], gap, top, area(screen as HMONITOR));
                if at != [r.left, r.top] {
                    place(panel, at);
                }
                if first {
                    end = Instant::now() + Duration::from_millis(500); // its size can change with the scale of the other screen
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
}

/// Moves a window of another program at once, also while that program is busy. Without the first message it does not ask that program
/// before. Asking took 0.6 s once, and the panel could be seen on the wrong screen for that long.
pub fn place(window: HWND, [x, y]: [i32; 2]) {
    unsafe { SetWindowPos(window, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING) };
}

/// The place for a window of this size, so far away from the right and the lower edge of a screen. Never lower than `top`, and never
/// further left than the screen.
fn corner([w, h]: [i32; 2], gap: [i32; 2], top: i32, screen: RECT) -> [i32; 2] {
    [(screen.right - gap[0] - w).max(screen.left), (screen.bottom - gap[1]).min(top) - h]
}

/// Where a screen is.
fn area(screen: HMONITOR) -> RECT {
    unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(screen, &mut m);
        m.rcMonitor
    }
}

/// Makes a taskbar fully transparent for a moment. Its shape cannot do that: Explorer gives it the normal one again while it slides up.
/// False when another program uses this already, then that stays as it is.
pub fn vanish(bar: HWND) -> bool {
    unsafe {
        let style = GetWindowLongPtrW(bar, GWL_EXSTYLE);
        let free = style & WS_EX_LAYERED as isize == 0;
        if free {
            SetWindowLongPtrW(bar, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
            SetLayeredWindowAttributes(bar, 0, 0, LWA_ALPHA);
        }
        free
    }
}

/// Did `vanish` do this? Nobody else makes a taskbar fully transparent.
pub fn is_clear(bar: HWND) -> bool {
    let (style, mut alpha) = (unsafe { GetWindowLongPtrW(bar, GWL_EXSTYLE) }, 0);
    let known = unsafe { GetLayeredWindowAttributes(bar, null_mut(), &mut alpha, null_mut()) } != 0;
    style & WS_EX_LAYERED as isize != 0 && (!known || alpha == 0)
}

/// Undoes `vanish`, also when the program ended in the middle of it.
pub fn reappear(bar: HWND) {
    if is_clear(bar) {
        unsafe {
            SetLayeredWindowAttributes(bar, 0, 255, LWA_ALPHA);
            SetWindowLongPtrW(bar, GWL_EXSTYLE, GetWindowLongPtrW(bar, GWL_EXSTYLE) & !(WS_EX_LAYERED as isize));
        }
    }
}

/// The button that was pressed last on another screen, and the window that came to the front then.
static OPENED: Mutex<(&str, isize)> = Mutex::new(("", 0));

/// `way` always opens it on the main screen. On another one this button of the taskbar there has to be pressed. What this button opened
/// closes when anything else comes to the front, and a press would open it again. So then `way` closes it.
fn open(screen: isize, button: Button, way: fn(isize)) {
    let (bar, before) = (of(screen), front());
    let other = bar != first() && *OPENED.lock().unwrap() != (button.1, before);
    if !other || !press(bar, button, 0, false, || ![0, bar].contains(&front())) {
        std::thread::spawn(move || way(bar)); // on a thread of its own, because Explorer can be busy
    }
    if other {
        let now = front();
        *OPENED.lock().unwrap() = (button.1, if now == before { 0 } else { now });
    }
}

fn front() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// How a button of the taskbar is known: a property and its value.
type Button = (UIA_PROPERTY_ID, &'static str);

/// Presses a small icon that the person keeps on the taskbar itself and not in the panel.
pub fn press_small(n: usize, right: bool) {
    let bar = first();
    press(bar, crate::tray::ICON, n, right, || ![0, bar].contains(&front()));
}

/// Explorer makes its panel with the small icons only when that opens for the first time. So this presses the arrow of the taskbar once. The
/// panel gets fully transparent before anybody can see it, and closes when the window from before has the keyboard again.
pub fn make_panel() {
    let (before, panel) = (front(), crate::tray::panel);
    let shows = || panel().is_some_and(|p| unsafe { IsWindowVisible(p) } != 0);
    // Its arrow is the first one of these. The apps that are kept on the taskbar have another name.
    press(first(), (UIA_AutomationIdPropertyId, "SystemTrayIcon"), 0, false, || {
        panel().map(vanish);
        shows()
    });
    unsafe { SetForegroundWindow(before as HWND) };
    let end = Instant::now() + Duration::from_millis(500);
    while shows() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    panel().into_iter().for_each(crate::tray::away);
}

/// Presses the nth of these buttons, or opens its menu. A taskbar that has slid away has no buttons, and in front it slides up. So it comes
/// to the front, fully transparent, until `done`: about 0.1 s. False when there is no such button.
fn press(bar: isize, button: Button, n: usize, right: bool, done: impl Fn() -> bool) -> bool {
    if !vanish(bar as HWND) {
        return false;
    }
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(find_and_press(bar, button, n, right).is_ok())); // Explorer can be busy
    // Here and not on that thread, so nothing of this can come after the undo.
    let (end, mut pressed) = (Instant::now() + Duration::from_secs(1), None);
    while Instant::now() < end && !(done() && pressed.is_some()) && pressed != Some(false) {
        std::thread::sleep(Duration::from_millis(1));
        pressed = pressed.or(told.try_recv().ok());
    }
    empty(bar as HWND);
    unsafe { ShowWindow(bar as HWND, SW_HIDE) };
    reappear(bar as HWND);
    pressed != Some(false)
}

/// Explorer needs a moment until the taskbar has its buttons again.
fn find_and_press(bar: isize, (what, name): Button, n: usize, right: bool) -> windows::core::Result<()> {
    let press = || unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let what = ui.CreatePropertyCondition(what, &VARIANT::from(name))?;
        let root = ui.ElementFromHandle(windows::Win32::Foundation::HWND(bar as _))?;
        ShowWindow(bar as HWND, SW_SHOWNA);
        SetForegroundWindow(bar as HWND);
        let find = || match n {
            0 => root.FindFirst(TreeScope_Descendants, &what), // much faster than all of them
            _ => root.FindAll(TreeScope_Descendants, &what)?.GetElement(n as i32),
        };
        let mut button = find();
        for _ in 0..20 {
            if button.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
            button = find();
        }
        let button = button?;
        if right {
            return button.cast::<IUIAutomationElement3>()?.ShowContextMenu();
        }
        match button.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            Ok(way) => way.Invoke(),
            Err(_) => button.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.Toggle(),
        }
    };
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let done = press();
    unsafe { CoUninitialize() };
    done
}

/// For the last row in the list of the small icons: the main taskbar comes back in its normal shape. It gets the keyboard, so it slides up as
/// it does for Windows key + T.
pub fn visit() {
    std::thread::spawn(|| unsafe {
        let bar = first() as HWND;
        set_shape(bar, &[], false);
        ShowWindow(bar, SW_SHOWNA);
        SetForegroundWindow(bar);
    });
}

/// Is the person still at the Windows taskbar? In front is the taskbar, a panel of Windows, or the menu of a small icon.
pub fn visited() -> bool {
    unsafe {
        let mut about: GUITHREADINFO = std::mem::zeroed();
        about.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(0, &mut about) != 0 && about.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE) != 0 {
            return true;
        }
        let front = GetForegroundWindow();
        let (mut its, mut explorer, mut class) = (0, 0, [0u16; 64]);
        GetWindowThreadProcessId(front, &mut its);
        GetWindowThreadProcessId(first() as HWND, &mut explorer);
        let n = GetClassNameW(front, class.as_mut_ptr(), 64).max(0) as usize;
        front.is_null() || belongs(&String::from_utf16_lossy(&class[..n]), its == explorer)
    }
}

/// Does a window of this class belong to the taskbar? `explorer` is true for the windows of the program that runs the taskbar.
fn belongs(class: &str, explorer: bool) -> bool {
    let others = ["CabinetWClass", "Progman", "WorkerW"]; // folders and the desktop
    explorer && !others.contains(&class) || class.starts_with("Windows.UI.Core") || class.starts_with("ControlCenter")
}

/// Windows' auto-hide leaves only a thin edge of the bar on the screen.
fn hidden(bar: HWND) -> bool {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(bar, &mut r);
        let screen = area(MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST));
        slid_away([r.top, r.bottom], [screen.top, screen.bottom])
    }
}

fn slid_away(bar: [i32; 2], screen: [i32; 2]) -> bool {
    bar[1].min(screen[1]) - bar[0].max(screen[0]) < (bar[1] - bar[0]) / 2
}

/// Windows gives a bar a plain shape of its full size when auto-hide is switched off. That hides nothing.
fn is_cut(kind: i32, shape: [i32; 4], width: i32, height: i32) -> bool {
    kind != 0 && !(kind == SIMPLEREGION && shape == [0, 0, width, height])
}

fn outline(bar: HWND) -> Outline {
    unsafe {
        let mut s: RECT = std::mem::zeroed();
        let kind = GetWindowRgnBox(bar, &mut s);
        (kind, [s.left, s.top, s.right, s.bottom])
    }
}

fn shaped(bar: HWND) -> bool {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(bar, &mut r) };
    let (kind, shape) = outline(bar);
    is_cut(kind, shape, r.right - r.left, r.bottom - r.top)
}

fn scale(bar: HWND) -> f32 {
    unsafe { GetDpiForWindow(bar) }.max(96) as f32 / 96.0
}

fn cut(bar: HWND, pieces: &[Piece], hidden: bool) -> Outline {
    set_shape(bar, pieces, hidden);
    outline(bar)
}

fn set_shape(bar: HWND, pieces: &[Piece], hidden: bool) {
    let scale = scale(bar);
    unsafe {
        if pieces.is_empty() {
            SetWindowRgn(bar, null_mut(), 1);
            return;
        }
        let round = (24.0 * scale) as i32;
        let all = CreateRectRgn(0, 0, 0, 0);
        for [l, t, r, b] in pieces {
            let one = CreateRoundRectRgn(*l, *t, r + 1, b + 1, round, round);
            CombineRgn(all, all, one, RGN_OR);
            DeleteObject(one);
        }
        if hidden {
            // The mouse has to touch the edge that is left, or the bar never comes back.
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(bar, &mut r);
            let (width, height, thin) = (r.right - r.left, r.bottom - r.top, (2.0 * scale).round() as i32);
            for y in [0, height - thin] {
                let edge = CreateRectRgn(0, y, width, y + thin); // the lower one is for a bar at the top
                CombineRgn(all, all, edge, RGN_OR);
                DeleteObject(edge);
            }
        }
        // Windows owns the region once it is set.
        if SetWindowRgn(bar, all, 1) == 0 {
            DeleteObject(all);
        }
    }
}

/// A plain dark window for behind a cut taskbar. It dies with this program, also when that is stopped by force.
/// It has its own thread: asking Explorer for its buttons can take seconds, and Windows covers a
/// window that does not answer with a frozen copy.
fn strip() -> HWND {
    let (tell, made) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let name: Vec<u16> = "DriftStrip".encode_utf16().chain([0]).collect();
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(0x0016_1311), // blue, green, red
            lpszClassName: name.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&class) == 0 {
            DeleteObject(class.hbrBackground); // it is there since the last time, with its own
        }
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let w = CreateWindowExW(ex, name.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null());
        let _ = tell.send(w as isize);
        let mut m: MSG = std::mem::zeroed();
        while IsWindow(w) != 0 && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    });
    made.recv().unwrap_or(0) as HWND
}

fn mix(mark: u64, n: isize) -> u64 {
    (mark ^ n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23)
}

unsafe extern "system" fn add_window(w: HWND, seen: LPARAM) -> i32 {
    if IsWindowVisible(w) != 0 {
        let (mark, windows) = &mut *(seen as *mut (u64, Vec<RECT>));
        *mark = mark.wrapping_add(mix(1, w as isize)); // the order does not matter
        windows.extend(edges(w));
    }
    1
}

/// Another number whenever a window opens or closes, or a part of a taskbar moves, and
/// for every taskbar whether windows fill the space above it.
/// Asking Explorer for its buttons is slow, this is not.
fn mark(bars: &[HWND]) -> (u64, Vec<bool>) {
    let mut seen: (u64, Vec<RECT>) = (0, vec![]);
    unsafe { EnumWindows(Some(add_window), &mut seen as *mut (u64, Vec<RECT>) as LPARAM) };
    let (mut mark, windows) = seen;
    let mut full = vec![];
    for &bar in bars {
        let mut b: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(bar, &mut b) };
        let above = windows.iter().filter(|w| w.top < b.top && w.bottom >= b.top - 2 && w.left < b.right && w.right > b.left);
        full.push(filled(above.map(|w| [w.left, w.right]).collect(), b.left, b.right, 4));
        mark = mix(mark, full[full.len() - 1] as isize);
        for class in ["", "ReBarWindow32", "TrayNotifyWnd", "WorkerW"] {
            let name: Vec<u16> = class.encode_utf16().chain([0]).collect();
            let part = if class.is_empty() { bar } else { unsafe { FindWindowExW(bar, null_mut(), name.as_ptr(), null()) } };
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetWindowRect(part, &mut r) };
            // Only the size and the side: a taskbar that hides by itself moves up and down.
            mark = mix(mix(mark, r.left as isize), r.right as isize);
        }
    }
    (mark, full)
}

/// Finds the taskbar's buttons. Belongs to one thread.
pub struct Finder {
    ui: Option<(IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition)>,
    /// The strip behind each taskbar.
    strips: HashMap<isize, HWND>,
    look: String,
    mark: u64,
    /// How often to look again soon, because buttons slide into place.
    soon: u32,
    quiet: u32,
}

impl Finder {
    pub fn new() -> Finder {
        *CUT.lock().unwrap() = Some(HashMap::new());
        clear(); // one that was stopped by force can have left its shape behind
        let start = || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            ui.SetTransactionTimeout(5_000)?; // not 20 s for each taskbar, or the watchdog takes a busy Explorer for a program that hangs
            let ui: IUIAutomation = ui.cast()?;
            let ask = ui.CreateCacheRequest()?;
            ask.AddProperty(UIA_ClassNamePropertyId)?;
            ask.AddProperty(UIA_BoundingRectanglePropertyId)?;
            let every = ui.CreateTrueCondition()?;
            windows::core::Result::Ok((ui, ask, every))
        };
        Finder { ui: start().ok(), strips: HashMap::new(), look: String::new(), mark: 0, soon: 0, quiet: 0 }
    }

    /// Left and right of every button, in screen pixels.
    fn buttons(&self, bar: HWND) -> Vec<[i32; 2]> {
        let Some((ui, ask, every)) = &self.ui else { return vec![] };
        let find = || unsafe {
            let root = ui.ElementFromHandle(windows::Win32::Foundation::HWND(bar as _))?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, every, ask)?;
            let mut found = vec![];
            for n in 0..all.Length()? {
                let one = all.GetElement(n)?;
                if one.CachedClassName()?.to_string().contains("Button") {
                    let r = one.CachedBoundingRectangle()?;
                    found.push([r.left, r.right]);
                }
            }
            windows::core::Result::Ok(found)
        };
        find().unwrap_or_default()
    }

    /// Fills the gaps of a taskbar, or stops filling them. The strip is above the wallpaper
    /// and below every app, so full-screen games and videos cover it.
    fn fill(&mut self, bar: HWND, area: Option<RECT>) {
        let key = bar as isize;
        unsafe {
            if let Some(r) = area {
                let w = *self.strips.entry(key).or_insert_with(strip);
                SetWindowPos(w, HWND_BOTTOM, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                UpdateWindow(w);
            } else if let Some(w) = self.strips.get(&key) {
                ShowWindow(*w, SW_HIDE);
            }
        }
    }

    /// Follows a bar that hides or comes back. Quick, so call it often while auto-hide is on.
    /// Windows replaces the shape several times while a bar slides, and can be the last one.
    pub fn slide(&self) {
        let mut lock = CUT.lock().unwrap();
        for (bar, (pieces, was, ours)) in lock.iter_mut().flatten() {
            let bar = *bar as HWND;
            let now = hidden(bar);
            if now != *was || outline(bar) != *ours {
                (*was, *ours) = (now, cut(bar, pieces, now));
            }
        }
    }

    /// For Glass, which needs no strips and no buttons.
    pub fn rest(&mut self) {
        for (_, w) in self.strips.drain() {
            unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
        }
        self.look.clear(); // the next look starts from the beginning
    }

    /// Looks closely at the next turn, also when nothing seems to be new: a taskbar that was just made has no buttons yet.
    pub fn wake(&mut self) {
        self.soon = self.soon.max(1);
    }

    /// Call this a few times a second. A bar that hides lies over the windows, so nothing goes behind it.
    pub fn apply(&mut self, look: &str, autohide: bool) {
        let look = cuts(look, build());
        let bars = bars();
        self.strips.retain(|bar, w| {
            let stays = bars.contains(&(*bar as HWND));
            if !stays {
                unsafe { PostMessageW(*w, WM_CLOSE, 0, 0) }; // the screen is gone
            }
            stays
        });
        let (mark, full) = mark(&bars);
        let mark = mix(mark, autohide as isize);
        if mark != self.mark || look != self.look {
            self.mark = mark;
            self.look = look.into();
            self.soon = 8;
        }
        self.quiet += 1;
        if self.soon == 0 && self.quiet < 50 {
            return;
        }
        self.soon = self.soon.saturating_sub(1);
        self.quiet = 0;
        for (bar, full) in bars.into_iter().zip(full) {
            let key = bar as isize;
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetWindowRect(bar, &mut r) };
            let buttons: Vec<_> = if look == "dock" {
                self.buttons(bar).iter().map(|b| [b[0] - r.left, b[1] - r.left]).collect()
            } else {
                vec![]
            };
            let new = pieces(look, r.right - r.left, r.bottom - r.top, scale(bar), &buttons);
            self.fill(bar, (full && !autohide && !new.is_empty()).then_some(r));
            let mut lock = CUT.lock().unwrap();
            let Some(done) = lock.as_mut() else { return };
            let old = done.get(&key);
            if new.is_empty() && old.is_none() {
                continue;
            }
            // Explorer was busy: keep the dock instead of jumping to a full bar.
            if look == "dock" && buttons.is_empty() && old.is_some() {
                continue;
            }
            if old.map(|o| &o.0) == Some(&new) && shaped(bar) {
                continue;
            }
            let away = hidden(bar);
            let ours = cut(bar, &new, away);
            if new.is_empty() {
                done.remove(&key);
            } else {
                done.insert(key, (new, away, ours));
            }
        }
    }
}

/// Shows every taskbar again, in its normal shape. False if one of them did not change back.
pub fn clear() -> bool {
    let mut lock = CUT.lock().unwrap();
    if let Some(done) = lock.as_mut() {
        done.clear();
    }
    bars().into_iter().for_each(reappear);
    crate::tray::panel().into_iter().for_each(crate::tray::away);
    let fine = bars().into_iter().filter(|bar| shaped(*bar)).fold(true, |fine, bar| {
        cut(bar, &[], false);
        fine && !shaped(bar)
    });
    show(bars) && fine
}

/// Shows these taskbars. The last hide of Glass can still wait at a busy Explorer, also longer than this looks. So the first show waits
/// behind it and has the last word. False if one of them stays away.
fn show(bars: impl Fn() -> Vec<HWND>) -> bool {
    for bar in bars() {
        unsafe { ShowWindowAsync(bar, SW_SHOWNA) };
    }
    let hidden = || bars().into_iter().filter(|bar| unsafe { IsWindowVisible(*bar) } == 0).collect::<Vec<_>>();
    for _ in 0..3 {
        let bars = hidden();
        if bars.is_empty() {
            return true;
        }
        for bar in bars {
            unsafe { ShowWindow(bar, SW_SHOWNA) };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    hidden().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taskbar_that_vanished_comes_back_and_the_look_of_another_program_stays() {
        let window = || unsafe {
            let (class, no) = (drift_common::changes::wide("STATIC"), null_mut());
            CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 9, 9, no, no, no, null())
        };
        let style = |w| unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) };
        let (w, before) = (window(), style(window()));
        assert!(vanish(w) && style(w) != before);
        assert!(!vanish(w), "a second time there is nothing to do");
        reappear(w);
        assert_eq!(style(w), before);
        unsafe { SetWindowLongPtrW(w, GWL_EXSTYLE, before | WS_EX_LAYERED as isize) };
        reappear(w);
        assert_eq!(style(w), before, "the program ended in the middle of vanish");
        unsafe { SetWindowLongPtrW(w, GWL_EXSTYLE, before | WS_EX_LAYERED as isize) };
        unsafe { SetLayeredWindowAttributes(w, 0, 200, LWA_ALPHA) };
        assert!(!vanish(w), "another program made it half transparent");
        reappear(w);
        assert!(style(w) != before, "and that stays");
    }

    #[test]
    fn a_hide_that_comes_late_does_not_win() {
        let ((tell, hears), (stop, end)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let busy = std::thread::spawn(move || unsafe {
            let (class, no) = (drift_common::changes::wide("STATIC"), null_mut());
            let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, no, no, no, null());
            ShowWindow(w, SW_SHOWNA); // without taking the keyboard from the person at this computer
            tell.send(w as isize).unwrap();
            std::thread::sleep(Duration::from_millis(300)); // as Explorer when there is much to do
            let mut m: MSG = std::mem::zeroed();
            while end.recv_timeout(Duration::from_millis(5)).is_err() {
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
        });
        let w = hears.recv().unwrap();
        unsafe { ShowWindowAsync(w as HWND, SW_HIDE) };
        assert!(show(|| vec![w as HWND]), "the hide still waits, so everything looks fine");
        std::thread::sleep(Duration::from_millis(500));
        assert!(unsafe { IsWindowVisible(w as HWND) } != 0);
        stop.send(()).unwrap();
        busy.join().unwrap();
    }

    #[test]
    fn a_panel_of_a_busy_program_moves_at_once() {
        let (tell, hears) = std::sync::mpsc::channel();
        let busy = std::thread::spawn(move || unsafe {
            let (class, no) = (drift_common::changes::wide("STATIC"), null_mut());
            let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 9, 9, no, no, no, null());
            tell.send(w as isize).unwrap();
            std::thread::sleep(Duration::from_millis(600)); // as Windows' panel while it draws itself for the first time
            let mut m: MSG = std::mem::zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
        });
        let w = hears.recv().unwrap();
        let moves = std::thread::spawn(move || place(w as HWND, [40, 50]));
        std::thread::sleep(Duration::from_millis(200));
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(w as HWND, &mut r) };
        assert_eq!([r.left, r.top], [40, 50], "its program does nothing for 0.6 s");
        moves.join().unwrap();
        busy.join().unwrap();
    }

    #[test]
    fn in_windows_10_the_look_dock_leaves_nothing_out() {
        let tray = [[2266, 2546]]; // all that says that it is a button there
        assert_eq!(pieces(cuts("dock", 19_045), 2560, 48, 1.0, &tray), [[6, 2, 2554, 46]]);
        assert_eq!((cuts("dock", 22_000), cuts("standard", 19_045)), ("dock", "standard"));
        assert!(build() >= 17_763, "{}", build());
    }

    #[test]
    fn a_busy_explorer_does_not_hold_the_dock_up() {
        let ((tell, hears), (stop, end)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let busy = std::thread::spawn(move || unsafe {
            let (class, no) = (drift_common::changes::wide("STATIC"), null_mut());
            let w = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 9, 9, no, no, no, null());
            tell.send(w as isize).unwrap();
            std::thread::sleep(Duration::from_millis(600)); // as Explorer when it gave its hidden taskbar the normal shape back
            let mut m: MSG = std::mem::zeroed();
            while end.recv_timeout(Duration::from_millis(1)).is_err() {
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
        });
        let (w, since) = (hears.recv().unwrap(), Instant::now());
        away(&[w]);
        let waited = since.elapsed();
        while outline(w as HWND).0 != NULLREGION && since.elapsed() < Duration::from_secs(5) {
            away(&[w]);
        }
        assert_eq!(outline(w as HWND).0, NULLREGION, "it gets its empty shape as soon as Explorer listens again");
        stop.send(()).unwrap();
        busy.join().unwrap();
        assert!(waited < Duration::from_millis(200), "the dock stood still for {waited:?}");
    }

    #[test]
    fn a_panel_keeps_its_place_in_the_corner_on_another_screen() {
        // Measured: on the main screen of 2560 x 1440 it is at 2176,0 to 2560,1392. The other one is upright.
        let upright = RECT { left: 2560, top: -304, right: 3640, bottom: 1616 };
        assert_eq!(corner([384, 1392], [0, 48], i32::MAX, upright), [3256, 176]);
        assert_eq!(corner([384, 1392], [0, 48], 1474, upright), [3256, 82], "above the status piece");
        assert_eq!(corner([384, 1392], [2176, 48], i32::MAX, upright), [2560, 176], "a Windows that puts it on the left");
    }

    #[test]
    fn the_windows_taskbar_goes_again_when_the_person_is_somewhere_else() {
        assert!(belongs("Shell_TrayWnd", true) && belongs("TopLevelWindowForOverflowXamlIsland", true), "the bar and its small icons");
        assert!(belongs("Windows.UI.Core.CoreWindow", false), "Start or a panel, which are programs of their own");
        assert!(!belongs("CabinetWClass", true) && !belongs("Progman", true) && !belongs("WorkerW", true), "a folder or the desktop");
        assert!(!belongs("Chrome_WidgetWin_1", false));
    }

    #[test]
    fn a_hidden_bar_is_known_by_what_is_left_on_the_screen() {
        // Measured on the two real screens.
        assert!(slid_away([1438, 1486], [0, 1440]) && slid_away([1614, 1662], [-304, 1616]));
        assert!(!slid_away([1392, 1440], [0, 1440]) && !slid_away([1568, 1616], [-304, 1616]));
        assert!(slid_away([-46, 2], [0, 1440]) && !slid_away([0, 48], [0, 1440]), "a bar at the top");
    }

    #[test]
    fn a_full_size_shape_from_windows_is_not_a_cut() {
        // Measured after switching auto-hide off without Drift. 2 is a plain rectangle, 3 has more parts.
        assert!(!is_cut(2, [0, 0, 2560, 48], 2560, 48) && !is_cut(0, [0; 4], 2560, 48));
        assert!(is_cut(3, [918, 2, 2554, 46], 2560, 48));
        assert!(is_cut(3, [0, 0, 2560, 48], 2560, 48), "a hidden dock with the lines for the mouse");
        assert!(is_cut(2, [300, 2, 900, 46], 2560, 48));
    }

    #[test]
    fn the_gaps_are_filled_only_when_windows_fill_the_space_above_the_bar() {
        assert!(filled(vec![[0, 2560]], 0, 2560, 4), "maximised");
        assert!(filled(vec![[1280, 2560], [0, 1279]], 0, 2560, 4), "two side by side");
        assert!(filled(vec![[2560, 3640]], 2560, 3640, 4), "on the second screen");
        assert!(filled(vec![[0, 2560], [300, 900]], 0, 2560, 4), "a small one on top");
        assert!(!filled(vec![], 0, 2560, 4), "empty desktop");
        assert!(!filled(vec![[0, 1280]], 0, 2560, 4), "half");
        assert!(!filled(vec![[0, 1000], [1400, 2560]], 0, 2560, 4), "a gap between two");
        assert!(!filled(vec![[300, 2560]], 0, 2560, 4), "a gap on the left");
    }

    #[test]
    fn a_dock_has_one_piece_for_apps_and_one_for_the_clock() {
        // Measured on a real 2560 pixel wide taskbar.
        let buttons = [[882, 927], [929, 1149], [1151, 1195], [1195, 1679], [2274, 2306], [2306, 2350], [2354, 2544], [2548, 2560]];
        assert_eq!(pieces("dock", 2560, 48, 1.0, &buttons), [[874, 2, 1687, 46], [2266, 2, 2554, 46]]);
    }

    #[test]
    fn every_look_keeps_the_taskbar_usable() {
        assert!(pieces("standard", 2560, 48, 1.0, &[]).is_empty());
        assert_eq!(pieces("rounded", 2560, 48, 1.0, &[]), [[6, 2, 2554, 46]]);
        assert_eq!(pieces("dock", 2560, 48, 1.0, &[]), [[6, 2, 2554, 46]], "no buttons found");
        assert!(pieces("dock", 48, 1440, 1.0, &[]).is_empty(), "a bar on the side stays normal");
        // Apps so close to the clock that both share one piece.
        assert_eq!(pieces("dock", 1000, 72, 1.5, &[[100, 700], [750, 990]]).len(), 1);
    }
}
