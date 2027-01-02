use super::{super::pinned::tests::{script, Rig}, *};
use crate::apps::invented;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::FindWindowExW};

const PLACE: [i32; 4] = [20100, 20100, 300, 200];

/// A dock with one app whose only window is a real one of our own, and the place of its icon.
fn open(moves: bool) -> (Rig, HWND, [i32; 2]) {
    let w = window(0, PLACE, "Invented window");
    unsafe { ShowWindow(w, SW_SHOWNOACTIVATE) };
    let mut rig = Rig::new(1.0, moves);
    invented::open(&[("App", w as isize, 1)]);
    let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
    rig.run(1000, edge);
    let dock = &rig.glass.docks[0];
    let [x, wide] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == "App").expect("the app")];
    let at = [(x + wide / 2.0) as i32, dock.top() + 40];
    rig.run(300, at);
    (rig, w, at)
}

pub(super) fn click(rig: &mut Rig, w: HWND, at: [i32; 2], front: bool) {
    // A window that has not asked Windows for news for 5 seconds counts as hung and gets no flight. On a busy computer the steps before take longer.
    hear();
    script(|s| s.front = Some(if front { w as isize } else { 1 }));
    let over = rig.glass.docks[0].base.layer.over;
    rig.click(over, at);
}

/// One look, and Windows gets time for what it was asked.
fn look(rig: &mut Rig, at: [i32; 2]) {
    rig.step(10, at);
    hear();
    std::thread::sleep(Duration::from_millis(3));
}

pub(super) fn flight<T>(read: impl FnOnce(&Flight) -> T) -> Option<T> {
    FLIGHTS.with_borrow(|all| all.last().map(read))
}

fn until(rig: &mut Rig, at: [i32; 2], what: impl Fn() -> bool) {
    for _ in 0..200 {
        if what() {
            return;
        }
        look(rig, at);
    }
    panic!("it never came: {:?}", flight(|f| (f.at, f.comes, f.way.look())));
}

/// Is there a picture of this test? The others run beside it and have their own.
pub(super) fn pictures() -> bool {
    let (class, name, mut w) = (wide("DriftDock"), wide("Drift flight"), null_mut());
    loop {
        w = unsafe { FindWindowExW(null_mut(), w, class.as_ptr(), name.as_ptr()) };
        if w.is_null() || owner(w as isize)[1] == unsafe { GetCurrentThreadId() } {
            return !w.is_null();
        }
    }
}

fn minimised(w: HWND) -> bool {
    unsafe { IsIconic(w) != 0 }
}

#[test]
fn a_window_goes_into_its_icon_and_comes_back_to_its_place() {
    let (mut rig, w, at) = open(true);
    click(&mut rig, w, at, true);
    assert_eq!(flight(|f| (f.full, f.comes)), Some((PLACE, false)));
    assert!(!minimised(w), "first the picture covers it");
    until(&mut rig, at, || flight(|f| f.way.look()[0] < 0.5) == Some(true));
    assert!(minimised(w));
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!pictures());
    click(&mut rig, w, at, false);
    assert_eq!(flight(|f| (f.full, f.comes, f.at)), Some((PLACE, true, At::Flies)));
    until(&mut rig, at, || flight(|f| f.at == At::Lands) == Some(true));
    assert!(flight(|f| f.still.is_some()).unwrap(), "a still lies below while the window comes");
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!pictures() && !minimised(w));
    assert_eq!(seen(w as isize), Some(PLACE));
    unsafe { DestroyWindow(w) };
}

#[test]
fn a_second_click_turns_it_round_where_it_is() {
    let (mut rig, w, at) = open(true);
    click(&mut rig, w, at, true);
    until(&mut rig, at, || flight(|f| f.way.look()[0] < 0.6) == Some(true));
    let before = flight(|f| f.way.look()).unwrap();
    click(&mut rig, w, at, false);
    let after = flight(|f| (f.way.look(), f.comes)).unwrap();
    assert!(after.1 && (after.0[0] - before[0]).abs() < 0.02 && (after.0[1] - before[1]).abs() < 0.5, "{before:?} {after:?}");
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!minimised(w));
    // Twice at once, before it is even away: it stays.
    click(&mut rig, w, at, true);
    click(&mut rig, w, at, true);
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!minimised(w) && !pictures());
    unsafe { DestroyWindow(w) };
}

#[test]
fn a_window_that_closes_on_its_way_leaves_no_picture() {
    for landing in [false, true] {
        let (mut rig, w, at) = open(true);
        unsafe { ShowWindow(w, SW_SHOWMINNOACTIVE) };
        click(&mut rig, w, at, false);
        until(&mut rig, at, || flight(|f| if landing { f.at == At::Lands } else { f.way.look()[0] > 0.3 }) == Some(true));
        unsafe { DestroyWindow(w) };
        look(&mut rig, at);
        assert!(flight(|_| ()).is_none() && !pictures(), "landing {landing}");
    }
}

#[test]
fn without_movement_windows_come_and_go_as_always() {
    let (mut rig, w, at) = open(false);
    click(&mut rig, w, at, true);
    assert!(flight(|_| ()).is_none());
    until(&mut rig, at, || minimised(w));
    click(&mut rig, w, at, false);
    assert!(flight(|_| ()).is_none());
    until(&mut rig, at, || !minimised(w));
    // And a dock that ends takes its pictures along.
    script(|s| s.animations = Some(true));
    click(&mut rig, w, at, true);
    assert!(pictures());
    drop(rig);
    assert!(!pictures());
    wait_for(|| minimised(w), "and the window still goes");
    unsafe { DestroyWindow(w) };
}

fn wait_for(what: impl Fn() -> bool, why: &str) {
    assert!((0..200).any(|_| {
        hear();
        std::thread::sleep(Duration::from_millis(3));
        what()
    }), "{why}");
}

#[test]
fn a_window_comes_also_when_its_still_never_gets_ready_or_the_dock_ends() {
    let (mut rig, w, at) = open(true);
    unsafe { ShowWindow(w, SW_SHOWMINNOACTIVE) };
    click(&mut rig, w, at, false);
    until(&mut rig, at, || flight(|f| f.at == At::Copies) == Some(true));
    FLIGHTS.with_borrow_mut(|all| {
        let forever = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(3600)));
        all[0].still = Some(Still { window: window(0, PLACE, "Drift flight"), made: Some(forever) });
    });
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!minimised(w) && !pictures());
    // The dock ends on the way, or before it even looked at the click.
    for asked in [false, true] {
        unsafe { ShowWindow(w, SW_SHOWMINNOACTIVE) };
        if asked {
            bring(w as isize);
        } else {
            click(&mut rig, w, at, false);
            assert!(flight(|_| ()).is_some());
        }
        clear();
        wait_for(|| !minimised(w), "it comes all the same");
    }
    unsafe { DestroyWindow(w) };
}

#[test]
fn a_key_on_the_way_brings_the_window_at_once() {
    let (mut rig, w, at) = open(true);
    unsafe { ShowWindow(w, SW_SHOWMINNOACTIVE) };
    let keys = |down: &[u16]| script(|s| s.keys = Some(down.to_vec()));
    click(&mut rig, w, at, false);
    keys(&[0x0D]); // the key that opened it is still down
    flight(|f| f.before).unwrap();
    FLIGHTS.with_borrow_mut(|all| all[0].before = None);
    look(&mut rig, at);
    look(&mut rig, at);
    keys(&[0x11]);
    look(&mut rig, at); // Ctrl alone writes nothing
    assert_eq!(flight(|f| f.at), Some(At::Flies));
    keys(&[0x11, 0x54]);
    look(&mut rig, at);
    assert_eq!(flight(|f| (f.at, f.way.look()[0])), Some((At::Lands, 1.0)));
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!minimised(w) && !pictures());
    unsafe { DestroyWindow(w) };
}

#[test]
fn a_click_back_waits_for_a_slow_program_and_old_places_are_forgotten() {
    let (mut rig, w, at) = open(true);
    click(&mut rig, w, at, true);
    until(&mut rig, at, || flight(|f| f.at == At::Leaves) == Some(true));
    // As if the program did nothing yet: it is still there after the time for a window that goes.
    unsafe { ShowWindow(w, SW_SHOWNOACTIVATE) };
    FLIGHTS.with_borrow_mut(|all| (all[0].comes, all[0].since) = (true, stage::now() - SLOW[0]));
    look(&mut rig, at);
    assert_eq!(flight(|f| f.comes), Some(true), "it still waits");
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(!minimised(w) && !pictures());
    PLACES.with_borrow_mut(|all| all.push((w as isize, owner(w as isize), PLACE)));
    look(&mut rig, at);
    assert!(PLACES.with_borrow(Vec::is_empty), "it is back, and can go somewhere else");
    unsafe { DestroyWindow(w) };
}

#[test]
fn what_hides_or_fills_the_screen_gets_no_flight() {
    let (rig, w, _) = open(true);
    let docks = &rig.glass.docks;
    hear(); // or it counts as hung, see `click`
    let flies = |w: HWND| Flight::new(w as isize, false, docks, stage::now()).is_some();
    assert!(flies(w));
    unsafe { SetWindowDisplayAffinity(w, WDA_EXCLUDEFROMCAPTURE) };
    assert!(!flies(w), "it wants to be in no picture");
    unsafe { SetWindowDisplayAffinity(w, WDA_NONE) };
    let (_, [left, top, right, bottom], _) = monitor(PLACE).unwrap();
    unsafe { SetWindowPos(w, null_mut(), left, top, right - left, bottom - top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW) };
    assert!(!flies(w), "hidden");
    assert!(apps::is_full(WS_POPUP, [left, top, right, bottom], monitor(PLACE).unwrap().1));
    assert!(strange(0), "a program that lets nobody in");
    assert!(!pictures());
    unsafe { DestroyWindow(w) };
}

#[test]
fn the_picture_keeps_the_form_of_the_window() {
    let (icon, full) = ([1000.0, 1300.0, 52.0, 52.0], [100, 50, 1200, 800]);
    assert_eq!(between(icon, full, 1.0), full);
    assert_eq!(between(icon, full, 0.0), [1000, 1309, 52, 35]);
    let [_, _, w, h] = between(icon, full, 0.5);
    assert!((w as f32 / h as f32 - 1.5).abs() < 0.01);
}

#[test]
fn a_place_is_known_also_for_a_window_out_of_half_a_screen() {
    let w = window(0, PLACE, "Invented window") as isize;
    unsafe { ShowWindow(w as HWND, SW_SHOWMINNOACTIVE) };
    assert_eq!(place(w, [300, 200]), Some(PLACE));
    assert_eq!(place(w, [1280, 1400]), None, "nobody knows");
    PLACES.with_borrow_mut(|all| all.push((w, owner(w), [0, 0, 1280, 1400])));
    assert_eq!(place(w, [1280, 1400]), Some([0, 0, 1280, 1400]));
    PLACES.take();
    unsafe { DestroyWindow(w as HWND) };
}

#[test]
fn the_way_is_the_curve_of_the_look() {
    let now = Instant::now();
    let mut way = Move::new_at(0.0, now);
    way.go_at(1.0, COMES, now);
    let [a, b, c, d] = crate::look::WINDOW_CURVE;
    for n in 1..20 {
        let t = n as f32 / 20.0;
        let bezier = |p: f32, q: f32| 3.0 * p * t * (1.0 - t).powi(2) + 3.0 * q * t * t * (1.0 - t) + t.powi(3);
        let at = way.look_at(now + COMES.mul_f32(bezier(a, c)))[0];
        assert!((at - bezier(b, d)).abs() < 0.06, "{at} and {}", bezier(b, d));
    }
}

fn wait() {
    for _ in 0..20 {
        hear();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Two minimized windows of one app, another window in front, and the mouse rests on the icon until their pictures are there.
fn two_gone(moves: bool) -> (Rig, [HWND; 2], HWND, [i32; 2]) {
    some(moves, [true; 2])
}

/// One window of the app for each of these. `gone`: it is minimized.
fn some<const N: usize>(moves: bool, gone: [bool; N]) -> (Rig, [HWND; N], HWND, [i32; 2]) {
    let all = std::array::from_fn(|n| window(0, [20100 + 400 * n as i32, 20100, 300, 200], "Invented window"));
    let front = window(0, [20000, 20000, 2560, 1440], "Invented front");
    for (w, gone) in all.into_iter().zip(gone) {
        unsafe { ShowWindow(w, SW_SHOWNOACTIVATE) };
        wait(); // it is drawn once
        if gone {
            apps::minimise(w as isize);
            wait();
        }
    }
    unsafe { ShowWindow(front, SW_SHOWNOACTIVATE) };
    let mut rig = Rig::new(1.0, moves);
    script(|s| (s.front, s.captured) = (Some(front as isize), None));
    invented::open(&all.map(|w| ("App", w as isize, 1)));
    let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
    rig.run(1000, edge);
    let dock = &rig.glass.docks[0];
    let [x, wide] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == "App").expect("the app")];
    let at = [(x + wide / 2.0) as i32, dock.top() + 40];
    rig.run(1000, at);
    assert!(rig.glass.docks.iter().any(|d| d.cards_open()));
    (rig, all, front, at)
}

/// A press of 80 ms with looks in between, as a hand does it.
fn press(rig: &mut Rig, over: HWND, at: [i32; 2]) {
    rig.run(200, at);
    rig.point(over, at);
    hear();
    unsafe { SendMessageW(over, WM_LBUTTONDOWN, 1, 0) };
    script(|s| s.keys = Some(vec![VK_LBUTTON]));
    (0..8).for_each(|_| look(rig, at));
    unsafe { SendMessageW(over, WM_LBUTTONUP, 0, 0) };
    script(|s| s.keys = Some(vec![]));
    look(rig, at);
}

#[test]
fn a_click_on_a_picture_or_the_icon_always_brings_a_minimized_window() {
    let mut wrong = vec![];
    for moves in [true, false] {
        for on in ["first", "second", "icon"] {
            let (mut rig, all, front, at) = two_gone(moves);
            let dock = &rig.glass.docks[0];
            let panel = &dock.cards[0];
            let (over, goal) = match on {
                "icon" => (dock.base.layer.over, at),
                _ => panel.middle_of(all[(on == "second") as usize] as isize),
            };
            press(&mut rig, over, goal);
            let flies = flight(|_| ()).is_some();
            (0..250).for_each(|_| look(&mut rig, goal));
            let (came, goal_came) = (all.map(|w| !minimised(w)), if on == "first" { [true, false] } else { [false, true] });
            let open = |rig: &Rig| rig.glass.docks.iter().any(|d| d.cards_open());
            println!("moves {moves}, {on}: flew {flies}, came {came:?}, panel {}", open(&rig));
            if (came, flies, open(&rig)) != (goal_came, moves, false) {
                wrong.push((moves, on));
            } else if on == "icon" {
                // One is open now, so the next click asks which one.
                press(&mut rig, over, goal);
                assert!(open(&rig) && all.map(|w| !minimised(w)) == came);
            }
            all.iter().chain([&front]).for_each(|w| _ = unsafe { DestroyWindow(*w) });
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_window_that_did_not_come_at_first_is_brought_at_the_end_of_its_flight() {
    static REFUSED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    unsafe extern "system" fn busy(w: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
        if message == WM_QUERYOPEN && REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            return 0;
        }
        DefWindowProcW(w, message, a, b)
    }
    let (mut rig, w, at) = open(true);
    click(&mut rig, w, at, true);
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(minimised(w));
    unsafe { SetWindowLongPtrW(w, GWLP_WNDPROC, busy as *const () as isize) };
    click(&mut rig, w, at, true); // as Explorer: Windows still says that it is in front
    assert!(flight(|_| ()).is_some());
    until(&mut rig, at, || flight(|_| ()).is_none());
    wait();
    println!("asked {} times", REFUSED.load(std::sync::atomic::Ordering::Relaxed));
    assert!(!minimised(w), "a click always opens the window");
    unsafe { DestroyWindow(w) };
}

#[test]
fn a_window_that_waits_for_an_answer_stays_with_its_question() {
    let (mut rig, w, at) = open(true);
    let question = window(0, [20150, 20150, 100, 80], "Invented question");
    unsafe {
        SetWindowLongPtrW(question, GWLP_HWNDPARENT, w as isize);
        ShowWindow(question, SW_SHOWNOACTIVATE);
        EnableWindow(w, 0);
    }
    for front in [true, false] {
        click(&mut rig, w, at, front);
        wait();
        assert!(flight(|_| ()).is_none() && !minimised(w) && unsafe { IsWindowVisible(question) } != 0);
    }
    unsafe { DestroyWindow(question) }; // some programs keep their main window switched off all the time
    click(&mut rig, w, at, true);
    until(&mut rig, at, || flight(|_| ()).is_none());
    assert!(minimised(w));
    unsafe { DestroyWindow(w) };
}

/// One cross after the other, as a hand does it: three windows, then two, then one.
#[test]
fn the_cross_closes_only_its_window_and_one_that_is_left_shows_its_name() {
    for (gone, last, moves) in [(true, false, true), (true, true, true), (false, false, true), (false, true, true), (true, true, false), (false, false, false)] {
        let what = format!("minimized {gone}, the last picture {last}, moves {moves}");
        let (mut rig, all, front, icon) = some(moves, [gone; 3]);
        // Without a panel the dock hides, and then there is none.
        let shown = |rig: &Rig| rig.glass.docks.iter().flat_map(|d| &d.cards).map(|c| c.windows()).collect::<Vec<_>>();
        let lives = || all.into_iter().filter(|w| unsafe { IsWindow(*w) } != 0).collect::<Vec<_>>();
        for left in [2, 1] {
            let panel = &rig.glass.docks[0].cards[0];
            let n = if last { panel.windows().len() - 1 } else { 0 };
            let (of, before, (over, [(_, picture), ..])) = (panel.windows()[n], lives(), panel.places(n));
            (0..60).for_each(|_| look(&mut rig, picture)); // now the cross is there
            let (_, [_, (_, cross), ..]) = rig.glass.docks[0].cards[0].places(n);
            press(&mut rig, over, cross); // it asks Windows first whom a click there hits
            let still = |rig: &Rig| {
                assert!(flight(|_| ()).is_none() && lives().iter().all(|w| minimised(*w) == gone), "{what}: nothing opens");
                assert!(shown(rig).iter().all(|c| c.len() != 1), "{what}: never one picture");
            };
            for _ in 0..250 {
                look(&mut rig, cross);
                invented::open(&lives().iter().map(|w| ("App", *w as isize, 1)).collect::<Vec<_>>());
                still(&rig);
            }
            assert_eq!(lives(), before.into_iter().filter(|w| *w as isize != of).collect::<Vec<_>>(), "{what}: only its own window");
            assert_eq!(lives().len(), left, "{what}");
            let cards = shown(&rig).concat();
            assert_eq!(cards.len(), if left == 1 { 0 } else { left }, "{what}: the panel shows {cards:?}");
            assert!(!cards.contains(&of), "{what}");
            println!("{what}: {left} left, panel with {} pictures", cards.len());
        }
        let edge = [icon[0], rig.s[0].area[3] - 1];
        (0..50).for_each(|_| look(&mut rig, edge));
        (0..100).for_each(|_| look(&mut rig, icon));
        let dock = &rig.glass.docks[0];
        assert!(dock.cards.is_empty() && dock.seen.hover.and_then(|i| dock.name_of(i)).is_some(), "{what}: one left has only its name");
        all.iter().chain([&front]).for_each(|w| _ = unsafe { DestroyWindow(*w) });
    }
    // All of them closed elsewhere while their pictures are open.
    let (mut rig, all, front, icon) = two_gone(true);
    all.iter().for_each(|w| _ = unsafe { DestroyWindow(*w) });
    invented::open(&[]);
    (0..100).for_each(|_| look(&mut rig, icon));
    assert!(rig.glass.docks.iter().all(|d| d.cards.is_empty()), "none left, no panel");
    unsafe { DestroyWindow(front) };
}
