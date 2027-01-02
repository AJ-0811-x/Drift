//! The panel on the real screen, with invented windows only. A plain window of our own covers everything else first, so nothing of the person's
//! is ever in a picture. PICS=folder: cargo test -p drift-taskbar real_windows -- --ignored
use super::{super::pinned::tests::Rig, *};
use crate::apps::invented;
use windows_sys::Win32::Graphics::{Dwm::DwmFlush, Gdi::*};

pub(in crate::glass) const TITLES: [&str; 20] = [
    "Your repositories - Codeyard - Browser",
    "Inbox (3) - jo@example.com - Mail - Browser",
    "Trip to the mountains: trains, huts and what to pack for five days - Notes - Browser",
    "Budget 2027 - Sheets - Browser",
    "New tab - Browser",
    "Bread with walnuts - Recipes - Browser",
    "Weather in Oslo - Browser",
    "Please confirm the new sign-in - Codeyard - Browser",
    "Betriebsunfähigkeitsversicherungsbescheinigung - Browser",
    "Seats - Night train - Browser",
    "地図 - Browser",
    "Chess: your move - Browser",
    "Lamp, oak, 40 cm - Shop - Browser",
    "How tides work - Encyclopedia - Browser",
    "Team calendar - Browser",
    "Guitar chords - Browser",
    "A - Browser",
    "Garden plan - Draw - Browser",
    "Radio - Browser",
    "Timetable - School - Browser",
];

/// A window with a real frame. A strip in one colour at its left side shows where a picture of it starts.
pub(in crate::glass) const EDGE: &str = "Drift test of the edge";
const STRIP: i32 = 24;

/// Draws an invented page, or for a window without a title the plain ground behind all.
unsafe extern "system" fn page(w: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if message != WM_PAINT {
        return DefWindowProcW(w, message, a, b);
    }
    let mut p: PAINTSTRUCT = zeroed();
    let (dc, mut r) = (BeginPaint(w, &mut p), zeroed::<RECT>());
    GetClientRect(w, &mut r);
    let fill = |[x, y, wide, high]: [i32; 4], [r, g, b]: [i32; 3]| {
        let brush = CreateSolidBrush((r | g << 8 | b << 16) as u32);
        FillRect(dc, &RECT { left: x, top: y, right: x + wide, bottom: y + high }, brush);
        DeleteObject(brush);
    };
    let title = apps::title(w as isize);
    if title.is_empty() {
        (0..64).for_each(|n| fill([0, r.bottom * n / 64, r.right, r.bottom / 64 + 1], [70 + n * 2, 110 - n / 2, 150 - n]));
    } else {
        let n = TITLES.iter().position(|t| *t == title).unwrap_or(0) as i32;
        let colour = [[54, 110, 200], [200, 84, 60], [60, 140, 90], [150, 90, 180], [210, 150, 40]][n as usize % 5];
        fill([0, 0, r.right, r.bottom], [250, 250, 252]);
        fill([0, 0, r.right, 64], colour);
        fill([40, 24, 200, 16], [255, 255, 255]);
        fill([40, 110, r.right * 2 / 5, 30], [40, 44, 52]);
        for line in 0..(r.bottom - 200).max(0) / 34 {
            fill([40, 170 + line * 34, r.right * (52 - (line * 7 + n * 5) % 23) / 100, 12], [176, 180, 190]);
        }
        fill([r.right * 3 / 5, 110, r.right / 3, (r.bottom - 190).max(40)], colour.map(|c| c + (255 - c) / 2));
        if title == EDGE {
            fill([0, 0, STRIP, r.bottom], [255, 0, 255]);
        }
    }
    EndPaint(w, &p);
    0
}

pub(in crate::glass) fn plain(title: &str, [x, y, w, h]: [i32; 4]) -> HWND {
    unsafe {
        let class = wide("DriftInventedPage");
        let kind = WNDCLASSW { lpfnWndProc: Some(page), hInstance: GetModuleHandleW(null()), hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..zeroed() };
        RegisterClassW(&kind);
        let style = if title.is_empty() { WS_POPUP } else { WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU };
        // Not in the taskbar and not in the switcher: the person's own dock must not show them.
        let w = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, class.as_ptr(), wide(title).as_ptr(), style, x, y, w, h, null_mut(), null_mut(), kind.hInstance, null());
        ShowWindow(w, SW_SHOWNOACTIVATE);
        UpdateWindow(w);
        w
    }
}

/// What is on the screen there, once Windows has drawn it.
pub(in crate::glass) fn shoot(name: &str, [x, y, right, bottom]: [i32; 4]) -> Picture {
    hear();
    unsafe {
        (0..3).for_each(|_| _ = DwmFlush());
        let (w, h) = (right - x, bottom - y);
        let mut p = Picture::new(w, h);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..zeroed() };
        let (screen, dc) = (GetDC(null_mut()), CreateCompatibleDC(null_mut()));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap);
        assert!(BitBlt(dc, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT) != 0);
        SelectObject(dc, old);
        GetDIBits(dc, bitmap, 0, h as u32, p.px.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS);
        (DeleteObject(bitmap), DeleteDC(dc), ReleaseDC(null_mut(), screen));
        if !name.is_empty() {
            super::super::tests::save(&std::path::PathBuf::from(std::env::var("PICS").unwrap()).join(format!("{name}.bmp")), &p);
        }
        p
    }
}

/// Stops at the first sign of a person, and everything of ours is gone with the process.
pub(in crate::glass) fn alone(start: u32) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut last = LASTINPUTINFO { cbSize: 8, dwTime: 0 };
    unsafe { GetLastInputInfo(&mut last) };
    if last.dwTime > start {
        println!("STOPPED: somebody is at the laptop");
        std::process::exit(7);
    }
}

/// Runs the dock in real time, as its own loop does, and tells how even the pictures came and what the processor did for it.
pub(in crate::glass) fn time(rig: &mut Rig, what: &str, ms: u64, mouse: [i32; 2]) {
    time_way(rig, what, ms, |_| mouse);
}

/// The same with a mouse that moves: `way` tells where it is after so many ms.
fn time_way(rig: &mut Rig, what: &str, ms: u64, way: impl Fn(u64) -> [i32; 2]) {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
    let work = || unsafe {
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [a, b, kernel, user] = &mut t;
        GetProcessTimes(GetCurrentProcess(), a, b, kernel, user);
        [*kernel, *user].iter().map(|t| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64).sum::<u64>() / 10_000
    };
    let (before, begin, mut last, mut gaps) = (work(), Instant::now(), Instant::now(), vec![]);
    while begin.elapsed() < Duration::from_millis(ms) {
        let passed = last.elapsed().as_millis() as u64;
        last += Duration::from_millis(passed);
        let (now, busy) = (Instant::now(), rig.step(passed, way(begin.elapsed().as_millis() as u64)));
        hear();
        if busy {
            unsafe { DwmFlush() };
            gaps.push(now.elapsed().as_secs_f32() * 1000.0);
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    if what.is_empty() {
        return;
    }
    println!("{what}: {ms} ms, {} moving pictures, worst gap {:.1} ms, over 25 ms: {}, processor {} ms", gaps.len(), gaps.iter().fold(0.0, |a: f32, b| a.max(*b)), gaps.iter().filter(|g| **g > 25.0).count(), work() - before);
}

#[test]
#[ignore = "real screen"]
fn real_windows() {
    use windows_sys::Win32::{System::SystemInformation::GetTickCount, UI::HiDpi::*};
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let start = unsafe { GetTickCount() };
    let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|n| unsafe { GetSystemMetrics(n) });
    let ground = plain("", [0, 0, w, h]);
    let monitor = screen_of(ground as isize);
    // Name, light, see-through, scale, windows, the card under the mouse, animations.
    for (name, light, clear, scale, many, over, moves) in [
        ("dark-1", false, true, 1.0, 1, None, true),
        ("light-1", true, true, 1.0, 1, None, true),
        ("light-2", true, true, 1.0, 2, Some(1), true),
        ("dark-3", false, true, 1.0, 3, None, true),
        ("light-3", true, true, 1.0, 3, None, true),
        ("dark-5", false, true, 1.0, 5, Some(1), true),
        ("light-5", true, true, 1.0, 5, Some(1), true),
        ("dark-5-150", false, true, 1.5, 5, Some(1), true),
        ("light-5-150", true, true, 1.5, 5, Some(1), true),
        ("light-5-solid", true, false, 1.0, 5, None, false),
        ("dark-20", false, true, 1.0, 20, Some(7), true),
        ("light-20", true, true, 1.0, 20, None, true),
        ("light-20-150", true, true, 1.5, 20, None, true),
    ] {
        alone(start);
        std::env::set_var("SystemUsesLightTheme", if light { "1" } else { "0" });
        std::env::set_var("EnableTransparency", if clear { "1" } else { "0" });
        let windows: Vec<HWND> = (0..many).map(|n| {
            let size = [[1000, 700], [900, 720], [520, 760], [1200, 675], [760, 560]][n as usize % 5];
            plain(TITLES[n as usize], [60 + n * 37 % (w - 1300), 30 + n * 23 % (h - 860), size[0], size[1]])
        }).collect();
        let mut rig = Rig::new(scale, moves);
        rig.s = [Screen { id: monitor, area: [0, 0, w, h], scale }; 2];
        crate::glass::pinned::tests::script(|s| s.screens = Some(vec![rig.s[0]]));
        rig.glass.apps = invented::with_icons(&[("Files", "explorer.exe"), ("Browser", r"System32\charmap.exe"), ("Notes", r"System32\notepad.exe"), ("Far away", r"System32\mstsc.exe"), ("Sound", r"System32\SndVol.exe")]);
        // The newest window lies in front, so the first title is the one used last.
        windows.iter().rev().for_each(|w| unsafe { _ = SetWindowPos(*w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) });
        if many == 5 {
            unsafe { ShowWindow(windows[2], SW_SHOWMINNOACTIVE) };
        }
        invented::open(&windows.iter().map(|w| ("Browser", *w as isize, monitor)).chain([("Notes", 7, monitor)]).collect::<Vec<_>>());
        rig.run(600, [500, h - 1]);
        std::thread::sleep(Duration::from_millis(700)); // the icons come from another thread
        rig.run(600, [500, h - 1]);
        let dock = &rig.glass.docks[0];
        let i = dock.items.iter().position(|i| i.name == "Browser").expect("the app");
        let [x, wide] = dock.seen.spots.items[i];
        let at = [(x + wide / 2.0) as i32, dock.top() + 40];
        // The name alone, then the pictures grow out of it.
        rig.run(170, at);
        if many == 5 {
            shoot(&format!("{name}-name"), [0, h - 420, w, h]);
        }
        if name == "dark-5" || name == "light-5-150" {
            for n in 0..12 {
                rig.run(30, at);
                shoot(&format!("{name}-grow-{n:02}"), [0, h - 420, w, h]);
            }
        }
        if name == "dark-20" {
            time(&mut rig, "20 pictures open", 600, at);
        }
        rig.run(700, at);
        alone(start);
        if let Some(n) = over {
            let c = &rig.glass.docks[0].cards[0];
            let [x, y, w, h] = c.on_screen(c.cards[n].at);
            let card = [(x + w / 2.0) as i32, (y + h / 2.0) as i32];
            rig.run(1500, card);
            // These windows are always in front, to hide the person's own. So the one shown in its place goes there too.
            let c = &rig.glass.docks[0].cards[0];
            println!("{name}: windows shown in their place {}", c.peeks.len());
            c.peeks.iter().for_each(|p| unsafe { _ = SetWindowPos(p.window, c.layer.over, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) });
        }
        shoot(name, [0, 0, w, h]);
        if name == "dark-20" {
            time(&mut rig, "at rest with 20 pictures", 5000, at); // away from it the dock itself goes
            alone(start);
        }
        let open = rig.glass.docks[0].cards_open();
        rig.run(1500, [20, 20]);
        println!("{name}: open {open}, after the mouse left: panels {}, all our windows there {}", rig.glass.docks.iter().map(|d| d.cards.len()).sum::<usize>(), windows.iter().all(|w| unsafe { IsWindow(*w) } != 0));
        drop(rig);
        windows.iter().for_each(|w| unsafe { _ = DestroyWindow(*w) });
    }
    unsafe { DestroyWindow(ground) };
}

/// The mouse slides over three apps with so many windows each, slowly and fast. The times say which second of the hour it was.
#[test]
#[ignore = "real screen"]
fn real_slide() {
    use windows_sys::Win32::{System::SystemInformation::GetTickCount, UI::HiDpi::*};
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let start = unsafe { GetTickCount() };
    let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|n| unsafe { GetSystemMetrics(n) });
    let ground = plain("", [0, 0, w, h]);
    let monitor = screen_of(ground as isize);
    let second = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() % 3600;
    std::env::set_var("SystemUsesLightTheme", "0");
    std::env::set_var("EnableTransparency", "1");
    let apps = ["Files", "Browser", "Notes"];
    for many in [1usize, 4, 5, 20] {
        alone(start);
        let windows: Vec<HWND> = (0..many * 3).map(|n| plain(TITLES[n % many], [60 + n as i32 * 37 % (w - 1000), 30 + n as i32 * 23 % (h - 860), 760, 560])).collect();
        let mut rig = Rig::new(1.25, true);
        rig.s = [Screen { id: monitor, area: [0, 0, w, h], scale: 1.25 }; 2];
        crate::glass::pinned::tests::script(|s| s.screens = Some(vec![rig.s[0]]));
        rig.glass.apps = invented::with_icons(&[("Files", "explorer.exe"), ("Browser", r"System32\charmap.exe"), ("Notes", r"System32\notepad.exe")]);
        invented::open(&windows.iter().enumerate().map(|(n, w)| (apps[n / many], *w as isize, monitor)).collect::<Vec<_>>());
        rig.run(600, [500, h - 1]);
        std::thread::sleep(Duration::from_millis(700)); // the icons come from another thread
        rig.run(600, [500, h - 1]);
        let dock = &rig.glass.docks[0];
        let middle = |name| {
            let i = dock.items.iter().position(|i| i.name == name).expect("the app");
            dock.seen.spots.items[i]
        };
        let ([a, wide], [b, _]) = (middle("Files"), middle("Notes"));
        let ([a, b], y) = ([a, b].map(|x| x + wide / 2.0), dock.top() + 40);
        // There and back in so many ms.
        let way = |period: f32| move |t: u64| [(a + (b - a) * (1.0 - (t as f32 / period * 2.0 % 2.0 - 1.0).abs())) as i32, y];
        println!("{many} windows: second {}", second());
        time(&mut rig, &format!("{many} windows, the first app"), 1000, [a as i32, y]);
        assert!(rig.glass.docks[0].cards_open(), "the pictures are there");
        time_way(&mut rig, &format!("{many} windows, slow slide"), 9600, way(3200.0));
        alone(start);
        time_way(&mut rig, &format!("{many} windows, fast slide"), 4000, way(800.0));
        alone(start);
        time(&mut rig, &format!("{many} windows, at rest"), 4000, [b as i32, y]);
        println!("{many} windows: end {}", second());
        shoot(&format!("slide-{many}"), [0, 0, w, h]);
        rig.run(1500, [20, 20]);
        drop(rig);
        windows.iter().for_each(|w| unsafe { _ = DestroyWindow(*w) });
    }
    unsafe { DestroyWindow(ground) };
}

/// Windows minimized out of their own place, out of the whole screen and out of a half of it: the picture must start exactly at the window's left edge.
/// The picture is shown in its real size, because one pixel in the small one is ten in the window. SNAP=the script that presses Windows and Left.
#[test]
#[ignore = "real screen"]
fn real_minimised() {
    use windows_sys::Win32::{System::SystemInformation::GetTickCount, UI::HiDpi::*};
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut start = unsafe { GetTickCount() };
    let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|n| unsafe { GetSystemMetrics(n) });
    let ground = plain("", [0, 0, w, h]);
    let rest = || (0..60).for_each(|_| { hear(); std::thread::sleep(Duration::from_millis(10)) });
    let mut wrong = vec![];
    for how in ["normal", "whole", "half"] {
        alone(start);
        let of = plain(EDGE, [300, 200, 1000, 700]);
        unsafe {
            SetWindowLongPtrW(of, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE) as isize);
            SetWindowLongPtrW(of, GWL_EXSTYLE, WS_EX_TOPMOST as isize);
            SetWindowPos(of, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        rest();
        match how {
            "whole" => unsafe { _ = ShowWindow(of, SW_MAXIMIZE) },
            "half" => {
                let script = std::env::var("SNAP").expect("SNAP");
                let mut keys = std::process::Command::new("powershell").args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File", &script, "-Window", &(of as isize).to_string()]).spawn().unwrap();
                let end = loop {
                    hear();
                    if let Some(end) = keys.try_wait().unwrap() {
                        break end;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                };
                assert!(end.success(), "the keys were not sent");
                start = unsafe { GetTickCount() };
            }
            _ => {}
        }
        rest();
        let mut r: RECT = unsafe { zeroed() };
        unsafe { GetWindowRect(of, &mut r) };
        shoot(&format!("edge-{how}-window"), [0, 0, w, h]);
        unsafe { ShowWindow(of, SW_SHOWMINNOACTIVE) };
        rest();
        let mut thumb = Thumb::new(ground, of as isize).expect("a picture");
        let [wide, high] = thumb.size;
        thumb.show([0, 0, wide, high], 1.0);
        rest();
        let p = shoot(&format!("edge-{how}"), [0, 0, w, h]);
        let strip = |x: i32| p.px[(high / 2 * w + x) as usize] & 0xFF_FFFF == 0xFF00FF;
        let first = (0..200).find(|x| strip(*x)).unwrap_or(-1);
        let many = (0..200).filter(|x| strip(*x)).count() as i32;
        println!("{how}: window {},{} {}x{}, picture {wide}x{high} from {:?}, the strip begins at {first} and is {many} of {STRIP} wide", r.left, r.top, r.right - r.left, r.bottom - r.top, thumb.start);
        // Windows draws a line of one pixel around a window that does not fill the screen.
        if !(0..=1).contains(&first) || STRIP - many > 0 {
            wrong.push(how);
        }
        drop(thumb);
        unsafe { DestroyWindow(of) };
    }
    unsafe { DestroyWindow(ground) };
    assert!(wrong.is_empty(), "the picture does not start at the edge: {wrong:?}");
}
