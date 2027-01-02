//! Flights on the real screen, with invented windows of another program, over a plain ground of our own. Is there ever a hole, a second window
//! or something left behind? PICS=folder DRIFT_DATA=folder: cargo test -p drift-taskbar real_flights -- --ignored
use super::{
    super::{
        pinned::tests::{script, Rig},
        previews::real::{alone, plain, shoot, time, EDGE, TITLES},
    },
    tests::{click, flight, pictures},
    *,
};
use crate::apps::invented;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    sync::Arc,
};
use windows_sys::Win32::UI::HiDpi::*;

fn aware() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

fn rest(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        hear();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// This program again, for only one of the tests below. It ends with what we hold.
struct Other(Child, Vec<isize>);

impl Other {
    fn new(test: &str, windows: &[isize], lines: usize) -> Other {
        let list: Vec<String> = windows.iter().map(isize::to_string).collect();
        let mut c = Command::new(std::env::current_exe().unwrap());
        let mut c = c.args([test, "--ignored", "--nocapture", "--test-threads=1"]).env("WINDOWS", list.join(" ")).stdout(Stdio::piped()).spawn().unwrap();
        let told = BufReader::new(c.stdout.take().unwrap()).lines().map_while(Result::ok);
        let told = told.filter_map(|l| l.split_once("window=").and_then(|(_, n)| n.parse().ok())).take(lines).collect();
        Other(c, told)
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

fn framed(title: &str, place: [i32; 4]) -> isize {
    let w = plain(title, place);
    unsafe {
        SetWindowLongPtrW(w, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE) as isize);
        SetWindowLongPtrW(w, GWL_EXSTYLE, WS_EX_TOPMOST as isize);
        SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED);
    }
    w as isize
}

#[test]
#[ignore = "only for real_flights"]
fn other_program() {
    aware();
    for (title, place) in [(TITLES[4], [700, 300, 900, 640]), (EDGE, [500, 240, 1200, 760])] {
        println!("window={}", framed(title, place));
    }
    rest(260_000); // longer than all parts of one screen together
}

/// A dock that is killed in the middle of its flight.
#[test]
#[ignore = "only for real_flights"]
fn dock_to_kill() {
    aware();
    let told: Vec<isize> = std::env::var("WINDOWS").unwrap().split(' ').map(|n| n.parse().unwrap()).collect();
    let w = told[0];
    let (mut rig, at) = dock(&[w], 1.0, [told[1] as i32, told[2] as i32, 1, 1]);
    press(&mut rig, w, at[0], !minimised(w));
    // Less than two pictures at a time and the clock of the dock would stand still.
    let halfway = (0..40).any(|_| {
        time(&mut rig, "", 40, at[0]);
        flight(|f| f.at == At::Flies && (0.2..0.8).contains(&f.way.look()[0])) == Some(true)
    });
    assert!(halfway, "it does not fly");
    println!("window=1");
    rest(20_000);
}

fn minimised(w: isize) -> bool {
    unsafe { IsIconic(w as HWND) != 0 }
}

/// A dock on the screen of this place, with an app for each window, and the places of their icons.
fn dock(windows: &[isize], scale: f32, place: [i32; 4]) -> (Rig, Vec<[i32; 2]>) {
    let (id, area, _) = monitor(place).unwrap();
    let mut rig = Rig::new(scale, true);
    rig.s = [Screen { id, area, scale }; 2];
    script(|s| s.screens = Some(vec![rig.s[0]]));
    let names = [("Browser", r"System32\charmap.exe"), ("Notes", r"System32\notepad.exe")];
    rig.glass.apps = invented::with_icons(&names);
    invented::open(&windows.iter().zip(names).map(|(w, n)| (n.0, *w, id)).collect::<Vec<_>>());
    let edge = [(area[0] + area[2]) / 2, area[3] - 1];
    rig.run(600, edge);
    rest(500); // the icons come from another thread
    rig.run(600, edge);
    let dock = &rig.glass.docks[0];
    let at = names.iter().map(|n| {
        let [x, wide] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == n.0).unwrap()];
        [(x + wide / 2.0) as i32, dock.top() + (40.0 * scale) as i32]
    }).collect();
    (rig, at)
}

fn press(rig: &mut Rig, w: isize, at: [i32; 2], front: bool) {
    click(rig, w as HWND, at, front);
}

/// The colours at three places of the window.
fn colours(place: [i32; 4]) -> [u32; 3] {
    let [x, y, w, _] = place;
    unsafe {
        let screen = GetDC(null_mut());
        let (dc, bitmap) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, w, 1));
        let old = SelectObject(dc, bitmap);
        BitBlt(dc, 0, 0, w, 1, screen, x, y + 48, SRCCOPY | CAPTUREBLT);
        let c = [60, w / 2, w - 60].map(|x| GetPixel(dc, x, 0));
        SelectObject(dc, old);
        (DeleteObject(bitmap), DeleteDC(dc), ReleaseDC(null_mut(), screen));
        c
    }
}

/// Looks at the window as often as it can: w when it is there, g for the ground, o for something else. Each with its time.
struct Eye(Arc<AtomicBool>, JoinHandle<Vec<(char, f32)>>, Instant);

impl Eye {
    fn new(place: [i32; 4], there: [u32; 3], ground: [u32; 3]) -> Eye {
        let on = Arc::new(AtomicBool::new(true));
        let (look, start) = (on.clone(), Instant::now());
        Eye(on, std::thread::spawn(move || {
            aware();
            let mut all = vec![];
            while look.load(Ordering::Relaxed) {
                let near = |a: [u32; 3], b: [u32; 3]| a.iter().zip(b).all(|(a, b)| [0, 8, 16].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) < 14));
                let c = colours(place);
                let kind = if near(c, there) { 'w' } else if near(c, ground) { 'g' } else { 'o' };
                if all.last().is_none_or(|(last, _)| *last != kind) {
                    all.push((kind, start.elapsed().as_secs_f32() * 1000.0));
                }
            }
            all
        }), start)
    }

    fn end(self) -> Vec<(char, f32)> {
        self.0.store(false, Ordering::Relaxed);
        self.1.join().unwrap()
    }
}

fn told(all: &[(char, f32)]) -> String {
    all.iter().map(|(c, t)| format!("{c}{t:.0} ")).collect()
}

/// How long after the order a window that Windows itself puts away is still seen, the middle of three: hardly when its own movement
/// is off for it.
fn own_way(w: isize, place: [i32; 4], there: [u32; 3], ground: [u32; 3]) -> f32 {
    let mut times = [0; 3].map(|_| {
        let eye = Eye::new(place, there, ground);
        rest(60);
        let order = eye.2.elapsed().as_secs_f32() * 1000.0;
        apps::minimise(w);
        rest(700);
        let all = eye.end();
        unsafe { ShowWindowAsync(w as HWND, SW_RESTORE) };
        rest(600);
        println!("      the order at {order:.0}: {}", told(&all));
        all.last().filter(|s| s.0 == 'g').map_or(-1.0, |s| s.1 - order)
    });
    times.sort_by(f32::total_cmp);
    times[1]
}

/// The places from left to right where the strip of the window is seen: more than one is a window too much.
fn strips(name: &str, [l, t, r, b]: [i32; 4]) -> Vec<i32> {
    let p = shoot(name, [l, t, r, b]);
    let (w, h) = (r - l, b - t);
    let mut all: Vec<i32> = vec![];
    for x in 0..w {
        let many = (0..h / 4).filter(|y| {
            let c = p.px[(y * 4 * w + x) as usize];
            let [r, g, b] = [c >> 16 & 255, c >> 8 & 255, c & 255];
            r > 160 && b > 160 && g < 110 && r.abs_diff(b) < 50
        }).count();
        if many > 4 && all.last().is_none_or(|last| x - last > 1) {
            all.push(x);
        } else if many > 4 {
            *all.last_mut().unwrap() = x;
        }
    }
    all
}

/// Clicks, and looks until the flight is over.
fn fly(rig: &mut Rig, w: isize, at: [i32; 2], back: bool) -> bool {
    press(rig, w, at, !back);
    let flew = flight(|_| ()).is_some();
    time(rig, "", 800, at);
    assert!(flight(|_| ()).is_none(), "it still flies");
    flew
}

#[test]
#[ignore = "real screen"]
fn real_flights() {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    aware();
    let start = unsafe { GetTickCount() };
    let mut bad: Vec<String> = vec![];
    let mut check = |good: bool, what: String| {
        println!("{} {what}", if good { "ok   " } else { "WRONG" });
        if !good {
            bad.push(what);
        }
    };
    println!("Windows moves windows itself: {}", windows_move());
    unsafe extern "system" fn count(w: HWND, n: LPARAM) -> i32 {
        let n = n as *mut [u32; 2];
        if IsWindowVisible(w) != 0 {
            (*n)[strange(w as isize) as usize] += 1;
        }
        1
    }
    let mut n = [0u32; 2];
    unsafe { EnumWindows(Some(count), &mut n as *mut [u32; 2] as LPARAM) };
    println!("windows that may fly: {}, of administrators or protected: {}", n[0], n[1]);
    let screens: Vec<Screen> = screens();
    let only: usize = std::env::var("SCREEN").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    for (n, screen) in screens.iter().enumerate().filter(|s| s.0 == only) {
        let [l, t, r, b] = screen.area;
        let scale = if n == 0 { 1.0 } else { 1.25 };
        let ground = plain("", [l, t, r - l, b - t]);
        let other = Other::new("other_program", &[], 2);
        let [second, w] = other.1[..] else { panic!("no windows") };
        rest(300);
        let size = [(r - l - 200).min(1200), 760];
        unsafe { SetWindowPos(w as HWND, HWND_TOPMOST, l + 100, t + 240, size[0], size[1], SWP_NOACTIVATE) };
        unsafe { ShowWindow(second as HWND, SW_SHOWMINNOACTIVE) };
        rest(500);
        let full = seen(w).unwrap();
        let there = colours(full);
        apps::minimise(w);
        let mut empty = there;
        for _ in 0..20 {
            rest(300); // the first time Windows may be slow
            empty = colours(full);
            if empty != there {
                break;
            }
        }
        rest(600);
        unsafe { ShowWindowAsync(w as HWND, SW_RESTORE) };
        rest(600);
        check(there != empty && colours(full) == there, format!("screen {n}: {full:?}, scale {scale}, colours {there:x?} and {empty:x?}"));
        let before = own_way(w, full, there, empty);
        calm(w, true);
        let none = own_way(w, full, there, empty);
        calm(w, false);
        check(none > 0.0 && before > none + 60.0, format!("Windows' own way: {before:.0} ms, with the switch {none:.0} ms"));
        alone(start);
        let (mut rig, at) = dock(&[w, second], scale, full);
        let end = std::env::var("PART").is_ok_and(|p| p == "end"); // only the killed dock and the window that closes
        for round in 0..if end { 1 } else { 6 } {
            for back in [false, true] {
                alone(start);
                let eye = Eye::new(full, there, empty);
                rest(40);
                let flew = fly(&mut rig, w, at[0], back);
                rest(150);
                let all = eye.end();
                // Once it is gone it does not come again, and once it is there it does not go again.
                let first = all.iter().position(|s| (s.0 == 'w') == back).unwrap_or(0);
                let whole = all[first..].iter().all(|s| (s.0 == 'w') == back) && minimised(w) != back;
                check(flew && whole, format!("round {round}, back {back}: {}", told(&all)));
            }
        }
        check(seen(w) == Some(full) && !pictures(), "at its place, no picture left".into());
        let after = own_way(w, full, there, empty);
        check(after > none + 60.0 && !notes().unwrap().exists(), format!("Windows' own way after the flights: {after:.0} ms"));
        // A picture of the screen takes longer than one of the flight, so only some are seen of each. The last round is the proof that
        // this test sees a second window: there the switch is never set.
        for (round, control) in [false, false, false, true].into_iter().enumerate().filter(|_| !end) {
            alone(start);
            let mut most = 0;
            for back in [false, true] {
                NEVER_CALM.store(control, Ordering::Relaxed);
                press(&mut rig, w, at[0], !back);
                let mut k = 0;
                while flight(|_| ()).is_some() && k < 60 {
                    time(&mut rig, "", 16, at[0]);
                    let all = strips(&if round % 3 == 0 && k % 4 == 1 { format!("{n}-{round}-{back}-{k:02}") } else { String::new() }, screen.area);
                    most = most.max(all.len());
                    k += 1;
                }
                NEVER_CALM.store(false, Ordering::Relaxed);
                rest(300);
            }
            if control {
                check(most > 1, format!("without the switch: {most} at once"));
            } else {
                check(most == 1, format!("round {round}: {most} at once"));
            }
        }
        // It closes on its way.
        time(&mut rig, "times", 300, at[0]);
        press(&mut rig, w, at[0], true);
        time(&mut rig, "the way into the icon", 700, at[0]);
        press(&mut rig, second, at[1], false);
        time(&mut rig, "", 60, at[1]);
        press(&mut rig, w, at[0], false);
        println!("at once: {}", FLIGHTS.with_borrow(Vec::len));
        time(&mut rig, "two windows out of their icons", 1500, at[0]);
        check(!minimised(w) && !minimised(second) && !pictures(), "two icons, one right after the other".into());
        if n == 0 {
            unsafe { ShowWindowAsync(w as HWND, SW_MAXIMIZE) };
            rest(600);
            for back in [false, true] {
                let flew = fly(&mut rig, w, at[0], back);
                check(flew && minimised(w) != back, format!("one that fills the screen, back {back}"));
            }
            shoot("filled", screen.area);
            unsafe { ShowWindowAsync(w as HWND, SW_RESTORE) };
            rest(500);
        }
        drop(rig);
        for back in [false, true] {
            alone(start);
            if back != minimised(w) {
                unsafe { ShowWindowAsync(w as HWND, if back { SW_MINIMIZE } else { SW_RESTORE }) };
                rest(600);
            }
            let killed = Other::new("dock_to_kill", &[w, l as isize, t as isize], 1);
            let written = notes().unwrap().exists();
            drop(killed);
            rest(300);
            let nothing = strips(&format!("killed-{n}-{back}"), screen.area).is_empty();
            unsafe { ShowWindowAsync(w as HWND, SW_RESTORE) };
            rest(600);
            let still_off = own_way(w, full, there, empty);
            tidy();
            let on = own_way(w, full, there, empty);
            check(nothing && written == windows_move() && on > none + 60.0 && !notes().unwrap().exists(), format!("killed, back {back}: nothing left {nothing}, written down {written}, own way {still_off:.0} ms, tidied up {on:.0} ms"));
        }
        let (mut rig, at) = dock(&[w, second], scale, full);
        press(&mut rig, w, at[0], true);
        time(&mut rig, "", 180, at[0]);
        let flew = flight(|_| ()).is_some();
        drop(other);
        time(&mut rig, "", 60, at[0]);
        check(flew && !pictures() && strips(&format!("closed-{n}"), screen.area).is_empty(), "closed on its way".into());
        drop(rig);
        unsafe { DestroyWindow(ground) };
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The same flights while every core of the processor is busy: a flight may be left out then, the window never comes late or not at all.
#[test]
#[ignore = "real screen"]
fn real_flights_while_the_processor_is_busy() {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    aware();
    let start = unsafe { GetTickCount() };
    let [l, t, r, b] = screens()[0].area;
    let ground = plain("", [l, t, r - l, b - t]);
    let other = Other::new("other_program", &[], 2);
    let [second, w] = other.1[..] else { panic!("no windows") };
    rest(300);
    unsafe { SetWindowPos(w as HWND, HWND_TOPMOST, l + 100, t + 240, (r - l - 200).min(1200), 760, SWP_NOACTIVATE) };
    unsafe { ShowWindow(second as HWND, SW_SHOWMINNOACTIVE) };
    rest(600);
    let full = seen(w).unwrap();
    let there = colours(full);
    apps::minimise(w);
    rest(900);
    let empty = colours(full);
    unsafe { ShowWindowAsync(w as HWND, SW_RESTORE) };
    rest(600);
    assert!(there != empty && colours(full) == there, "{there:x?} and {empty:x?}");
    let (mut rig, at) = dock(&[w, second], 1.0, full);
    let cores = std::thread::available_parallelism().unwrap().get();
    let mut worst = [0.0f32; 2];
    for (n, load) in [0, cores, 2 * cores].into_iter().enumerate() {
        let on = Arc::new(AtomicBool::new(true));
        let busy: Vec<_> = (0..load).map(|_| {
            let on = on.clone();
            std::thread::spawn(move || while on.load(Ordering::Relaxed) { std::hint::spin_loop() })
        }).collect();
        rest(300);
        let (mut flew, mut times, mut bad) = (0, [vec![], vec![]], vec![]);
        for round in 0..if load == 0 { 3 } else { 8 } {
            for back in [false, true] {
                alone(start);
                let eye = Eye::new(full, there, empty);
                rest(40);
                let click = eye.2.elapsed().as_secs_f32() * 1000.0;
                press(&mut rig, w, at[0], !back);
                flew += usize::from(flight(|_| ()).is_some());
                let begin = Instant::now();
                while begin.elapsed() < Duration::from_secs(4) && (begin.elapsed() < Duration::from_millis(600) || flight(|_| ()).is_some()) {
                    time(&mut rig, "", 50, at[0]);
                }
                rest(200);
                let all = eye.end();
                let came = all.last().filter(|s| (s.0 == 'w') == back).map(|s| s.1 - click);
                if came.is_none() || minimised(w) == back || flight(|_| ()).is_some() || back && seen(w) != Some(full) {
                    bad.push(format!("round {round}, back {back}: {}", told(&all)));
                }
                times[back as usize].push(came.unwrap_or(f32::MAX));
            }
        }
        on.store(false, Ordering::Relaxed);
        busy.into_iter().for_each(|t| t.join().unwrap());
        times.iter_mut().for_each(|t| t.sort_by(f32::total_cmp));
        println!("{load} busy threads on {cores} cores: {flew} flew, gone after {:.0?} ms, there after {:.0?} ms, wrong: {bad:?}", times[0], times[1]);
        assert!(bad.is_empty(), "{bad:#?}");
        if n > 0 {
            worst = [0, 1].map(|i| worst[i].max(*times[i].last().unwrap()));
        }
    }
    assert!(!pictures(), "a picture is left");
    drop(rig);
    drop(other);
    unsafe { DestroyWindow(ground) };
    assert!(worst.iter().all(|t| *t < 1000.0), "later than a second: {worst:?}");
}

/// From the click to the keyboard in the window, and whether a key on the way goes into the window before. Only with a program around it
/// that has that window, clicks on it before every round (so that we may give the keyboard away, as a dock that was clicked on) and
/// presses Esc when it reads "esc".
#[test]
#[ignore = "real screen, only with keys.exe"]
fn real_keyboard() {
    aware();
    let only: usize = std::env::var("SCREEN").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let [l, t, ..] = screens()[only].area;
    let other = Other::new("other_program", &[], 2);
    let w = other.1[1];
    unsafe {
        ShowWindow(other.1[0] as HWND, SW_HIDE);
        SetWindowPos(w as HWND, HWND_TOPMOST, l + 100, t + 240, 800, 700, SWP_NOACTIVATE);
        ShowWindowAsync(w as HWND, SW_SHOWMINNOACTIVE);
    }
    rest(900);
    let (mut rig, at) = dock(&[w], if only == 0 { 1.0 } else { 1.25 }, [l + 100, t + 240, 800, 700]);
    let thread = owner(w)[1];
    let has_keyboard = || unsafe {
        let mut i: GUITHREADINFO = zeroed();
        i.cbSize = size_of::<GUITHREADINFO>() as u32;
        GetForegroundWindow() as isize == w && GetGUIThreadInfo(thread, &mut i) != 0 && i.hwndFocus as isize == w && !minimised(w)
    };
    println!("window={w}");
    let mut all = vec![];
    for round in 0..14 {
        let early = round >= 10; // a key on the way
        println!("round {round}");
        std::io::stdin().read_line(&mut String::new()).unwrap();
        press(&mut rig, w, at[0], false);
        script(|s| (s.front, s.keys) = (None, None));
        let (start, mut last, mut esc) = (Instant::now(), Instant::now(), None);
        let mut times = [None::<u128>; 5]; // in front, the still, asked to come, the keyboard, all over
        while start.elapsed().as_millis() < 1500 && times.iter().any(Option::is_none) {
            let passed = last.elapsed().as_millis() as u64;
            last += Duration::from_millis(passed);
            rig.step(passed, at[0]);
            hear();
            let ms = start.elapsed().as_millis();
            if early && esc.is_none() && ms > 60 {
                esc = Some(ms);
                println!("esc");
            }
            let at = flight(|f| f.at);
            let now = [
                unsafe { GetForegroundWindow() } as isize == w,
                !matches!(at, Some(At::Flies)),
                !matches!(at, Some(At::Flies | At::Copies)),
                has_keyboard(),
                at.is_none(),
            ];
            times.iter_mut().zip(now).filter(|(t, now)| t.is_none() && *now).for_each(|(t, _)| *t = Some(ms));
            unsafe { DwmFlush() };
        }
        let t = times.map(|t| t.map_or(-1, |t| t as i32));
        println!("click to: in front {}, still {}, asked {}, keyboard {}, over {}{}", t[0], t[1], t[2], t[3], t[4], esc.map_or(String::new(), |e| format!("; key at {e}")));
        if !early {
            all.push(t[3]);
        }
        apps::minimise(w);
        rest(700);
    }
    all.sort();
    println!("keyboard: middle {}, longest {}", all[5], all[9]);
    assert!(all[0] > 0, "{all:?}");
}
