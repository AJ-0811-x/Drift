//! Acceptance tests for "pin and movement of the temperature panel". They only look at what any solution has: windows (name, place, pixels,
//! WS_EX_TRANSPARENT), messages, the stage's script and Glass::step. Time is real time: the script has no clock here.
//! Run: cargo test --release -p drift-taskbar acceptance -- --ignored --test-threads 1 (without the one called real_screen). The panel is read with PrintWindow in the light theme without transparency, so it is opaque and bright.
use super::stage::{Script, SCRIPT};
use super::*;
use crate::heat::{Heat, HOUR};
use std::thread::sleep;
use windows_sys::Win32::{
    Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER},
    Storage::Xps::PrintWindow,
    System::Threading::{GetCurrentProcess, GetCurrentThreadId, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS},
};

pub(super) const PIN: &str = "Pin: keep this open";
pub(super) const UNPIN: &str = "Unpin";
const WORDS: &str = "Temperatures and use.";

// ---- windows ----

/// All windows of this thread.
pub(super) fn windows() -> Vec<HWND> {
    unsafe extern "system" fn add(w: HWND, list: LPARAM) -> i32 {
        (*(list as *mut Vec<HWND>)).push(w);
        1
    }
    let mut all: Vec<HWND> = vec![];
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(add), &mut all as *mut Vec<HWND> as LPARAM) };
    all
}

pub(super) fn title(w: HWND) -> String {
    let mut name = [0u16; 2048];
    let n = unsafe { GetWindowTextW(w, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

pub(super) fn visible(w: HWND) -> bool {
    unsafe { IsWindowVisible(w) != 0 }
}

pub(super) fn style(w: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 }
}

/// Left, top, right, bottom.
pub(super) fn rect(w: HWND) -> [i32; 4] {
    let mut r: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(w, &mut r) };
    [r.left, r.top, r.right, r.bottom]
}

/// Every temperature panel that can be seen.
pub(super) fn panels() -> Vec<HWND> {
    let is = |name: String| name.starts_with(WORDS) || [PIN, UNPIN, "Show more", "Show less"].contains(&name.as_str());
    windows().into_iter().filter(|w| visible(*w) && is(title(*w))).collect()
}

/// The picture of a window, over black: how wide, and the pixels.
pub(super) fn shot(w: HWND) -> (usize, Vec<u32>) {
    let [l, t, r, b] = rect(w);
    let (wide, high) = ((r - l).max(1), (b - t).max(1));
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..zeroed() };
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, null_mut(), 0);
        let old = SelectObject(dc, bitmap);
        PrintWindow(w, dc, 2); // PW_RENDERFULLCONTENT: without it a layered window gives nothing
        let px = std::slice::from_raw_parts(bits as *const u32, (wide * high) as usize).iter().map(|p| p & 0xff_ffff).collect();
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        (wide as usize, px)
    }
}

fn bright(p: u32) -> u32 {
    ((p >> 16 & 255) + (p >> 8 & 255) + (p & 255)) / 3
}

/// The panel itself on the screen (left, top, right, bottom), without its shadow. None while there is nothing to see.
pub(super) fn body(w: HWND) -> Option<[i32; 4]> {
    let ((wide, px), [left, top, ..]) = (shot(w), rect(w));
    let most = px.iter().map(|p| bright(*p)).max().unwrap_or(0);
    let lit = px.iter().enumerate().filter(|p| most >= 40 && bright(*p.1) >= most / 2).map(|p| [(p.0 % wide) as i32, (p.0 / wide) as i32]);
    let all = lit.fold(None, |all: Option<[i32; 4]>, [x, y]| {
        let [a, b, c, d] = all.unwrap_or([x, y, x, y]);
        Some([a.min(x), b.min(y), c.max(x), d.max(y)])
    });
    all.map(|[a, b, c, d]| [left + a, top + b, left + c + 1, top + d + 1])
}

pub(super) fn near(a: [i32; 4], b: [i32; 4], by: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

// ---- what the dock is told ----

pub(super) fn set(change: impl FnOnce(&mut Script)) {
    SCRIPT.with_borrow_mut(change)
}

/// A computer with all of its numbers, or one without HWiNFO; `used` is the use of the processor.
pub(super) fn signs(all: bool, used: i32) -> Signs {
    let now = if all {
        [[Some(62), Some(used)], [Some(47), Some(1)], [Some(42), Some(88)], [Some(44), Some(61)], [Some(51), None]]
    } else {
        [[None, Some(used)], [None; 2], [None; 2], [None, Some(61)], [None; 2]]
    };
    let spots = if all { [Some(50), Some(53), Some(55)] } else { [None; 3] };
    let heat = Heat { now, hour: vec![now; HOUR], spots, free: vec![('C', 212), ('D', 1094)] };
    Signs { sound: Some((40, false)), clock: "27/12/2026  11:04 PM".into(), day: "Sunday".into(), heat: Some(heat.into()), ..Signs::default() }
}

#[derive(Clone, Copy)]
pub(super) struct Pin {
    /// The middle of its click area, from the lower right corner of the panel, which stays where it is when the panel grows.
    pub mid: [i32; 2],
    /// The click area: left, top, width, height from that corner.
    pub area: [i32; 4],
}

/// One moment of the panel.
pub(super) struct Moment {
    pub t: u128,
    pub body: Option<[i32; 4]>,
    pub count: usize,
    pub through: bool,
}

/// A Glass on two invented screens far away from the real ones: the first lies, the second stands upright.
pub(super) struct Rig {
    pub glass: Glass,
    pub screens: [Screen; 2],
}

impl Rig {
    pub fn new(scale: f32, moves: bool) -> Rig {
        static HELD: OnceLock<bool> = OnceLock::new();
        HELD.get_or_init(|| unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }.is_ok());
        std::env::set_var("EnableTransparency", "0");
        std::env::set_var("SystemUsesLightTheme", "1");
        let screens = [([20000, 20000, 22560, 21440], 1), ([22560, 19696, 23640, 21616], 2)].map(|(area, id)| Screen { id, area, scale });
        set(|s| {
            *s = Script {
                mouse: Some([20500, 20100]),
                keys: Some(vec![]),
                front: Some(1),
                screens: Some(screens.to_vec()),
                full: Some(vec![]),
                animations: Some(moves),
                signs: Some(signs(true, 14)),
                ..Script::default()
            }
        });
        let names = ["One", "Two", "Three", "Four", "Five"];
        crate::apps::invented::open(&names.iter().enumerate().map(|(n, name)| (*name, 100 + n as isize, 1)).collect::<Vec<_>>());
        let mut glass = Glass::new().expect("a Glass on the invented screens");
        glass.apps = crate::apps::invented::apps(&names);
        glass.free = free::Free::new(None); // no widgets, or they would take the temperatures out of the bar
        glass.chip(true);
        Rig { glass, screens }
    }

    pub fn step(&mut self) -> bool {
        let busy = self.glass.step();
        hear();
        busy
    }

    pub fn run(&mut self, ms: u64) {
        let start = Instant::now();
        loop {
            self.step();
            if start.elapsed() >= Duration::from_millis(ms) {
                return;
            }
            sleep(Duration::from_millis(10));
        }
    }

    pub fn mouse(&mut self, at: [i32; 2]) {
        set(|s| s.mouse = Some(at));
    }

    pub fn far(&self) -> [i32; 2] {
        [self.screens[0].area[0] + 500, self.screens[0].area[1] + 100]
    }

    pub fn away(&mut self) {
        let far = self.far();
        self.mouse(far);
        self.run(60);
    }

    /// The messages only; the next step hears them.
    pub fn send(&mut self, w: HWND, at: [i32; 2]) {
        self.mouse(at);
        unsafe { (SendMessageW(w, WM_LBUTTONDOWN, 1, 0), SendMessageW(w, WM_LBUTTONUP, 0, 0)) };
    }

    pub fn click(&mut self, at: [i32; 2]) {
        let w = self.panel();
        self.send(w, at);
        self.run(60);
    }

    pub fn keys(&mut self, down: &[u16]) {
        set(|s| s.keys = Some(down.to_vec()));
        self.run(60);
        set(|s| s.keys = Some(vec![]));
    }

    pub fn click_elsewhere(&mut self) {
        self.away();
        self.keys(&[VK_LBUTTON]);
        self.run(400);
    }

    /// Brings the dock of screen `n` and gives its chip: the window and the place.
    pub fn chip(&mut self, n: usize) -> (HWND, [i32; 2]) {
        let s = self.screens[n];
        self.mouse([s.area[0] + 500, s.area[3] - 1]);
        self.run(500);
        let dock = self.glass.docks.iter().find(|d| d.screen.id == s.id).expect("a dock when the mouse rests at the edge");
        let status = dock.status.as_ref().expect("a status piece");
        let ([x, w], top) = status.spot(Part::Heat).expect("the chip");
        let (window, at) = (status.window() as HWND, [x + w / 2, top + s.px(20.0)]);
        self.mouse(at);
        self.run(60);
        (window, at)
    }

    pub fn chip_click(&mut self, n: usize) {
        let (w, at) = self.chip(n);
        self.send(w, at);
        self.run(100);
    }

    /// Opens the panel on screen `n` and leaves the mouse away from it.
    pub fn open(&mut self, n: usize) {
        self.chip_click(n);
        self.run(500);
        assert_eq!(panels().len(), 1, "after a click on the chip: one panel expected");
    }

    pub fn panel(&self) -> HWND {
        let all = panels();
        assert_eq!(all.len(), 1, "one temperature panel expected, seen {:?}", all.iter().map(|w| title(*w)).collect::<Vec<_>>());
        all[0]
    }

    pub fn body(&self) -> [i32; 4] {
        body(self.panel()).expect("the panel has a picture")
    }

    /// The name of the panel with the mouse there.
    pub fn hover(&mut self, at: [i32; 2]) -> String {
        self.away();
        self.mouse(at);
        self.run(40);
        title(self.panel())
    }

    /// Looks for the place in the lower right corner where the window says `name`.
    pub fn find_pin(&mut self, name: &str) -> Pin {
        self.away();
        let [left, _, right, bottom] = self.body();
        let s = self.screens.iter().find(|s| left >= s.area[0] && left < s.area[2]).copied().expect("on a screen");
        let mut seen = vec![];
        let mut says = |rig: &mut Rig, at: [i32; 2]| {
            rig.mouse(at);
            rig.step();
            let now = panels().first().map_or_else(String::new, |w| title(*w));
            if !seen.contains(&now) {
                seen.push(now.clone());
            }
            now == name
        };
        for y in (bottom - s.px(48.0)..bottom - 3).step_by(5) {
            for x in (right - s.px(56.0)..right - 3).step_by(5) {
                if !says(self, [x, y]) {
                    continue;
                }
                let mut end = |rig: &mut Rig, step: [i32; 2]| {
                    let mut at = [x, y];
                    for _ in 0..100 {
                        let next = [at[0] + step[0], at[1] + step[1]];
                        if !says(rig, next) {
                            break;
                        }
                        at = next;
                    }
                    at
                };
                // Twice, so that a round area is measured through its middle.
                let (l, r) = (end(self, [-1, 0])[0], end(self, [1, 0])[0]);
                let mx = (l + r) / 2;
                let up = (0..100).take_while(|d| says(self, [mx, y - d])).last().unwrap_or(0);
                let down = (0..100).take_while(|d| says(self, [mx, y + d])).last().unwrap_or(0);
                let (t, b) = (y - up, y + down);
                let my = (t + b) / 2;
                let l = mx - (0..100).take_while(|d| says(self, [mx - d, my])).last().unwrap_or(0);
                let r = mx + (0..100).take_while(|d| says(self, [mx + d, my])).last().unwrap_or(0);
                self.away();
                return Pin { mid: [(l + r) / 2 - right, my - bottom], area: [l - right, t - bottom, r - l + 1, b - t + 1] };
            }
        }
        panic!("point 1.1/1.2: a place in the lower right of the panel whose name is `{name}` expected; the names seen there were {seen:?}");
    }

    pub fn at(&self, pin: Pin) -> [i32; 2] {
        let [.., right, bottom] = self.body();
        [right + pin.mid[0], bottom + pin.mid[1]]
    }

    /// Pins the open panel.
    pub fn pin(&mut self) -> Pin {
        let pin = self.find_pin(PIN);
        let at = self.at(pin);
        self.click(at);
        self.run(300);
        let at = self.at(pin);
        assert_eq!(self.hover(at), UNPIN, "point 1.2: after a click on the pin it is named Unpin");
        self.away();
        pin
    }

    pub fn unpin(&mut self, pin: Pin) {
        let at = self.at(pin);
        assert_eq!(self.hover(at), UNPIN, "the panel is pinned");
        self.click(at);
        self.run(300);
    }

    pub fn pinned(&mut self, pin: Pin) -> bool {
        let at = self.at(pin);
        let name = self.hover(at);
        self.away();
        name == UNPIN
    }

    /// The row "Show more" / "Show less".
    pub fn more(&self) -> [i32; 2] {
        let [.., right, bottom] = self.body();
        [right - 60, bottom - 22]
    }

    /// The mouse goes away until the dock is off the screen.
    pub fn leave_dock(&mut self) {
        self.away();
        self.run(1500);
        let there: Vec<_> = windows()
            .into_iter()
            .filter(|w| visible(*w) && title(*w).starts_with("Drift status") && self.screens.iter().any(|s| rect(*w)[1] < s.area[3] && rect(*w)[0] >= s.area[0] && rect(*w)[0] < s.area[2]))
            .collect();
        assert!(there.is_empty(), "point 1.3: the dock slides away, a pinned panel does not hold it; its status piece is still on the screen");
    }

    /// Looks at the panel with every step for so long.
    pub fn watch(&mut self, ms: u128) -> Vec<Moment> {
        let (start, mut all) = (Instant::now(), vec![]);
        while start.elapsed().as_millis() < ms {
            self.step();
            let (t, now) = (start.elapsed().as_millis(), panels());
            all.push(Moment { t, body: now.first().and_then(|w| body(*w)), count: now.len(), through: now.first().is_some_and(|w| style(*w) & WS_EX_TRANSPARENT != 0) });
            sleep(Duration::from_millis(8));
        }
        all
    }
}

fn objects() -> [u32; 3] {
    unsafe { [GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS), windows().len() as u32] }
}

// ---- section 1 ----

#[test]
#[ignore = "acceptance"]
fn p1_1_the_pin_is_in_the_lower_right_corner_and_at_least_24_px() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let Pin { area: [x, y, w, h], .. } = r.find_pin(PIN);
    assert!(w >= 24 && h >= 24, "point 1.1: a click area of at least 24 x 24 px expected, seen {w} x {h}");
    assert!(x + w <= 0 && x + w >= -24 && y + h <= 0 && y + h >= -20, "point 1.1: in the lower right corner expected, seen at {x},{y} from it");
}

#[test]
#[ignore = "acceptance"]
fn p1_2_the_window_is_named_after_what_is_under_the_mouse() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.find_pin(PIN);
    assert!(title(r.panel()).starts_with(WORDS), "point 1.2: away from the buttons the words of the numbers, seen `{}`", title(r.panel()));
    let more = r.more();
    assert_eq!(r.hover(more), "Show more", "point 1.2");
    r.click(more);
    let more = r.more();
    assert_eq!(r.hover(more), "Show less", "point 1.2");
    let at = r.at(pin);
    assert_eq!(r.hover(at), PIN, "point 1.2: the pin in the big panel");
    r.click(at);
    let at = r.at(pin);
    assert_eq!(r.hover(at), UNPIN, "point 1.2");
    r.away();
    assert!(title(r.panel()).starts_with(WORDS), "point 1.2: pinned and away, seen `{}`", title(r.panel()));
}

#[test]
#[ignore = "acceptance"]
fn p1_3_a_pinned_panel_stays_through_front_click_esc_and_the_dock() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.pin();
    let was = r.body();
    let stays = |r: &mut Rig, after: &str| {
        r.run(500);
        assert_eq!(panels().len(), 1, "point 1.3: the pinned panel stays after {after}, seen {} panels", panels().len());
        assert!(near(r.body(), was, 2), "point 1.3: at the same place after {after}: {was:?} then {:?}", r.body());
    };
    set(|s| s.front = Some(2));
    stays(&mut r, "another window came to the front");
    r.click_elsewhere();
    stays(&mut r, "a click elsewhere");
    r.keys(&[VK_ESCAPE]);
    stays(&mut r, "Esc");
    r.leave_dock();
    stays(&mut r, "the dock slid away");
    r.glass.parts.bin = false;
    r.chip(0);
    r.away();
    stays(&mut r, "the dock was built again");
    assert!(r.pinned(pin), "point 1.3: still pinned after all that");
}

#[test]
#[ignore = "acceptance"]
fn p1_4_unpin_gives_a_normal_panel_with_the_dock_and_none_without() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.pin();
    r.chip(0); // it slid away while the pin was tried: the mouse on the chip brings it back
    r.unpin(pin);
    assert_eq!(panels().len(), 1, "point 1.4: Unpin while the dock is there leaves an open panel");
    let at = r.at(pin);
    assert_eq!(r.hover(at), PIN, "point 1.4: it is a normal panel again");
    r.click_elsewhere();
    assert!(panels().is_empty(), "point 1.4: and a click elsewhere closes it");
    r.open(0);
    r.pin();
    r.leave_dock();
    let at = r.at(pin);
    assert_eq!(r.hover(at), UNPIN, "point 1.4: pinned, the dock is away");
    r.click(at);
    r.run(600);
    assert!(panels().is_empty(), "point 1.4: Unpin while the dock is away: the panel goes");
}

#[test]
#[ignore = "acceptance: Rig switches the see-through effects off for the whole program"]
fn no_dock_while_an_area_is_marked_for_a_screenshot() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    r.pin();
    r.leave_dock();
    let [first, second] = r.screens;
    set(|s| s.cover = Some(vec![first.area, second.area]));
    for s in [first, second] {
        r.mouse([s.area[0] + 500, s.area[3] - 1]);
        r.run(900);
        assert!(r.glass.docks.is_empty(), "no dock comes under the cover");
    }
    assert_eq!(panels().len(), 1, "a pinned panel stays, so that it can be in the screenshot");
    set(|s| s.cover = Some(vec![]));
    r.run(900);
    assert!(!r.glass.docks.is_empty(), "and it comes again afterwards");
    set(|s| s.cover = Some(vec![second.area]));
    r.run(900);
    assert!(r.glass.docks.is_empty(), "a dock that is there goes");
    assert_eq!(panels().len(), 1);
}

/// On the real screens, beside an installed dock: says at every change which screens are under a cover and which have a dock of
/// this program. Move the mouse and open the Snipping Tool meanwhile. It clicks nothing.
#[test]
#[ignore = "real screen"]
fn real_screen_beside_an_installed_dock() {
    let mut glass = Glass::new().expect("docks on the real screens");
    let (start, mut last) = (Instant::now(), String::new());
    while start.elapsed() < Duration::from_secs(55) {
        glass.step();
        hear();
        let docks: Vec<_> = glass.docks.iter().map(|d| d.screen.area[0]).collect();
        let covered: Vec<_> = screens().iter().map(|s| (s.area[0], stage::covered(s.area))).collect();
        let now = format!("docks on {docks:?}, covered {covered:?}");
        if now != last {
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
            println!("{time} {now}");
            last = now;
        }
        sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "acceptance"]
fn p1_4_it_goes_with_chip_full_screen_screen_and_temperatures_off() {
    for what in ["a click on the chip", "a full-screen app", "another scale of its screen", "its screen gone", "the temperatures switched off"] {
        let mut r = Rig::new(1.0, false);
        r.open(0);
        r.pin();
        r.leave_dock();
        assert_eq!(panels().len(), 1, "point 1.3: pinned before {what}");
        let [first, second] = r.screens;
        match what {
            "a click on the chip" => r.chip_click(0),
            "a full-screen app" => set(|s| s.full = Some(vec![first.area])),
            "another scale of its screen" => set(|s| s.screens = Some(vec![Screen { scale: 1.5, ..first }, second])),
            "its screen gone" => set(|s| s.screens = Some(vec![second])),
            _ => {
                r.glass.chip(false);
                set(|s| s.signs = Some(Signs { heat: None, ..signs(true, 14) }));
            }
        }
        r.run(1500);
        assert!(panels().is_empty(), "point 1.4: the pinned panel goes with {what}, seen {} panels", panels().len());
    }
}

#[test]
#[ignore = "acceptance"]
fn p1_5_at_most_one_panel_and_the_menu_leaves_a_pinned_one() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.pin();
    let was = r.body();
    for dock_there in [true, false] {
        if !dock_there {
            r.leave_dock();
        }
        super::show_heat();
        r.run(600);
        assert_eq!(panels().len(), 1, "point 1.5: one panel after the menu entry (dock there: {dock_there}), seen {}", panels().len());
        assert!(near(r.body(), was, 2), "point 1.5: the pinned one is left as it is: {was:?} then {:?}", r.body());
        assert!(r.pinned(pin), "point 1.5: still pinned");
    }
}

#[test]
#[ignore = "acceptance"]
fn p1_6_in_a_pinned_panel_everything_still_works() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.pin();
    r.leave_dock();
    let small = r.body();
    let more = r.more();
    assert_eq!(r.hover(more), "Show more", "point 1.6: hover");
    r.click(more);
    r.run(500);
    let big = r.body();
    assert!(big[2] - big[0] > small[2] - small[0] && big[3] - big[1] > small[3] - small[1], "point 1.6: Show more: {small:?} then {big:?}");
    assert!((big[2] - small[2]).abs() <= 2, "point 1.6: the right side stays: {small:?} then {big:?}");
    let more = r.more();
    assert_eq!(r.hover(more), "Show less", "point 1.6");
    r.click(more);
    r.run(500);
    assert!(near(r.body(), small, 2), "point 1.6: Show less: {small:?} then {:?}", r.body());
    r.away();
    let new = signs(true, 93);
    let says = new.heat.as_ref().unwrap().words();
    set(|s| s.signs = Some(new));
    r.run(600);
    assert!(title(r.panel()).contains(&says), "point 1.6: new numbers with the dock away, seen `{}`", title(r.panel()));
    // A menu of the dock opens as before, above the pinned panel.
    r.chip(0);
    r.away();
    assert!(r.pinned(pin), "still pinned");
    let before: Vec<HWND> = windows().into_iter().filter(|w| visible(*w) && title(*w) == "Drift dock").collect();
    let s = r.screens[0];
    r.mouse([s.area[0] + 500, s.area[3] - 1]);
    r.run(400);
    let dock = &r.glass.docks[0];
    let ([x, w], y, over) = (dock.seen.spots.items[1].map(|v| v as i32), dock.top() + s.px(30.0), dock.base.layer.over);
    r.mouse([x + w / 2, y]);
    r.run(100);
    unsafe { (SendMessageW(over, WM_RBUTTONDOWN, 2, 0), SendMessageW(over, WM_RBUTTONUP, 0, 0)) };
    r.run(300);
    let menu = windows().into_iter().find(|w| visible(*w) && title(*w) == "Drift dock" && !before.contains(w) && *w != over);
    let menu = menu.expect("point 1.6: a right click on an app still opens its menu");
    let panel = r.panel();
    let above = std::iter::successors(Some(panel), |w| Some(unsafe { GetWindow(*w, GW_HWNDPREV) }).filter(|w| !w.is_null())).any(|w| w == menu);
    assert!(above, "point 1.6: the menu is above the pinned panel");
}

#[test]
#[ignore = "acceptance"]
fn p1_7_a_click_on_the_header_or_a_gauge_does_nothing() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.find_pin(PIN);
    for pinned in [false, true] {
        if pinned {
            r.pin();
        }
        let was @ [left, top, right, bottom] = r.body();
        for at in [[left + 120, top + 20], [(left + right) / 2 + 30, (top + bottom) / 2]] {
            r.click(at);
            r.run(300);
            assert!(near(r.body(), was, 1), "point 1.7: nothing happens at {at:?}: {was:?} then {:?}", r.body());
        }
        assert_eq!(r.pinned(pin), pinned, "point 1.7: the pin is as it was");
    }
}

#[test]
#[ignore = "acceptance"]
fn p1_8_never_the_keyboard_and_the_pin_is_not_remembered() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.pin();
    assert!(style(r.panel()) & WS_EX_NOACTIVATE != 0, "point 1.8: the pinned panel never takes the keyboard (WS_EX_NOACTIVATE)");
    let area = r.screens[0].area;
    set(|s| s.full = Some(vec![area]));
    r.run(1500);
    assert!(panels().is_empty(), "point 1.4: gone with the full-screen app");
    set(|s| s.full = Some(vec![]));
    r.run(800);
    assert!(panels().is_empty(), "point 1.8: it does not come back after a full-screen app");
    r.open(0);
    assert!(!r.pinned(pin), "point 1.8: the next one is not pinned");
    r.pin();
    drop(r);
    let mut r = Rig::new(1.0, false);
    r.run(500);
    assert!(panels().is_empty(), "point 1.8: no panel after a restart");
    r.open(0);
    assert!(!r.pinned(pin), "point 1.8: and it is not pinned");
}

// ---- section 2 ----

#[test]
#[ignore = "acceptance"]
fn p2_1_opening_rises_8_px_in_about_200_ms() {
    let mut r = Rig::new(1.0, true);
    let (chip, at) = r.chip(0);
    r.send(chip, at);
    let all = r.watch(700);
    let last = all.last().and_then(|m| m.body).expect("point 2.1: the panel is open after 700 ms");
    let tops: Vec<(u128, i32)> = all.iter().filter_map(|m| Some((m.t, m.body?[1] - last[1]))).collect();
    assert!(tops.iter().any(|(t, d)| *t >= 25 && (1..=10).contains(d)), "point 2.1: on the way up 1 to 10 px below its place expected; (ms, px below): {tops:?}");
    assert!(tops.first().is_some_and(|(_, d)| (3..=10).contains(d)), "point 2.1: it starts about 8 px below; (ms, px below): {tops:?}");
    assert!(tops.iter().all(|(t, d)| *d >= -1 && (*t < 340 || d.abs() <= 1)), "point 2.1: no bounce, at its place after 340 ms at the latest; (ms, px below): {tops:?}");
}

#[test]
#[ignore = "acceptance"]
fn p2_1_closing_takes_about_150_ms_and_lets_the_mouse_through_and_esc_is_at_once() {
    let mut r = Rig::new(1.0, true);
    r.open(0);
    let was = r.body();
    r.away();
    set(|s| s.keys = Some(vec![VK_LBUTTON]));
    r.step();
    set(|s| s.keys = Some(vec![]));
    let all = r.watch(600);
    let seen: Vec<(u128, usize, bool, Option<i32>)> = all.iter().map(|m| (m.t, m.count, m.through, m.body.map(|b| b[1] - was[1]))).collect();
    assert!(all.iter().any(|m| m.t >= 50 && m.count == 1), "point 2.1: still to be seen 50 ms after the click; (ms, panels, through, px below): {seen:?}");
    assert!(all.iter().filter(|m| m.count > 0).all(|m| m.through), "point 2.1: while it closes it lets the mouse through; {seen:?}");
    assert!(all.iter().filter_map(|m| m.body).any(|b| b[1] - was[1] >= 2), "point 2.1: it goes down while it closes; {seen:?}");
    assert!(all.iter().filter(|m| m.t >= 320).all(|m| m.count == 0), "point 2.1: gone after 320 ms; {seen:?}");
    r.open(0);
    set(|s| s.keys = Some(vec![VK_ESCAPE]));
    r.step();
    assert!(panels().is_empty(), "point 2.1: Esc closes at once");
}

#[test]
#[ignore = "acceptance"]
fn p2_2_show_more_glides_and_the_lower_right_corner_stays() {
    let mut r = Rig::new(1.0, true);
    r.open(0);
    let small = r.body();
    let (w, at) = (r.panel(), r.more());
    r.send(w, at);
    let all = r.watch(700);
    let big = all.last().and_then(|m| m.body).expect("the panel");
    let wide = |b: [i32; 4]| b[2] - b[0];
    let seen: Vec<(u128, i32)> = all.iter().filter_map(|m| Some((m.t, wide(m.body?)))).collect();
    assert!(wide(big) > wide(small) + 50, "point 2.2: Show more makes it wider: {small:?} then {big:?}");
    assert!(seen.iter().any(|(t, w)| *t >= 30 && *w > wide(small) + 5 && *w < wide(big) - 5), "point 2.2: widths between {} and {} on the way; (ms, width): {seen:?}", wide(small), wide(big));
    assert!(seen.iter().all(|(t, w)| *t < 450 || (w - wide(big)).abs() <= 1), "point 2.2: done after 450 ms; {seen:?}");
    let corners: Vec<[i32; 2]> = all.iter().filter_map(|m| m.body.map(|b| [b[2] - small[2], b[3] - small[3]])).collect();
    assert!(corners.iter().all(|c| c[0].abs() <= 2 && c[1].abs() <= 2), "point 2.2: the lower right corner stays; moved by {corners:?}");
}

#[test]
#[ignore = "acceptance"]
fn p2_3_rings_glide_to_new_numbers() {
    let mut r = Rig::new(1.0, true);
    r.open(0);
    r.away();
    r.run(400);
    let old = shot(r.panel()).1;
    let new = signs(true, 95);
    let says = new.heat.as_ref().unwrap().words();
    set(|s| s.signs = Some(new));
    r.run(90);
    assert!(title(r.panel()).contains(&says), "point 2.3: the numbers change at once");
    let between = shot(r.panel()).1;
    r.run(700);
    let end = shot(r.panel()).1;
    assert!(old != end, "new numbers change the picture");
    assert!(between != end && between != old, "point 2.3: after about 90 ms the rings are on their way; seen: {}", if between == end { "the end picture at once" } else { "the old picture" });
}

#[test]
#[ignore = "acceptance"]
fn p2_4_pin_and_show_more_answer_within_100_ms() {
    let mut r = Rig::new(1.0, true);
    r.open(0);
    let pin = r.find_pin(PIN);
    let at = r.at(pin);
    r.mouse(at);
    r.run(400);
    let (w, before) = (r.panel(), shot(r.panel()).1);
    r.send(w, at);
    r.run(85);
    assert_eq!(title(r.panel()), UNPIN, "point 2.4: the pin answers within 100 ms");
    assert!(shot(r.panel()).1 != before, "point 2.4: and it is seen");
    let more = r.more();
    r.mouse(more);
    r.run(300);
    let (w, was) = (r.panel(), r.body());
    r.send(w, more);
    r.run(85);
    let now = r.body();
    assert!(now[2] - now[0] > was[2] - was[0], "point 2.4: Show more answers within 100 ms: {was:?} then {now:?}");
}

/// Guards the old behaviour.
#[test]
#[ignore = "acceptance"]
fn p2_6_without_animations_every_end_state_is_there_at_once() {
    let mut r = Rig::new(1.0, false);
    let (chip, at) = r.chip(0);
    r.send(chip, at);
    r.step();
    let (first, place) = (shot(r.panel()).1, rect(r.panel()));
    r.run(400);
    assert!(rect(r.panel()) == place && shot(r.panel()).1 == first, "point 2.6: open at once");
    let (w, more, small) = (r.panel(), r.more(), r.body());
    r.send(w, more);
    r.step();
    let big = r.body();
    r.run(400);
    assert!(big[2] - big[0] > small[2] - small[0] && r.body() == big, "point 2.6: Show more at once: {small:?}, {big:?}, later {:?}", r.body());
    r.away();
    set(|s| s.signs = Some(signs(true, 95)));
    r.step();
    let new = shot(r.panel()).1;
    r.run(400);
    assert!(shot(r.panel()).1 == new, "point 2.6: new numbers at once");
    set(|s| s.keys = Some(vec![VK_LBUTTON]));
    r.step();
    assert!(panels().is_empty(), "point 2.6: closed at once");
}

/// Guards the old behaviour.
#[test]
#[ignore = "acceptance"]
fn p2_7_at_rest_no_next_frame_is_asked_for_and_the_picture_stays() {
    let mut r = Rig::new(1.0, true);
    r.open(0);
    let rests = |r: &mut Rig, what: &str| {
        r.run(1000);
        let picture = shot(r.panel()).1;
        for _ in 0..20 {
            assert!(!r.step(), "point 2.7: {what}, at rest step() asks for no next frame");
            sleep(Duration::from_millis(15));
        }
        assert!(shot(r.panel()).1 == picture, "point 2.7: {what}, at rest the picture stays");
    };
    r.away();
    rests(&mut r, "open");
    r.pin();
    r.leave_dock();
    rests(&mut r, "pinned, the dock away");
}

// ---- section 4 ----

#[test]
#[ignore = "acceptance"]
fn p4_no_leak_over_100_rounds_of_open_pin_unpin_close() {
    let mut r = Rig::new(1.0, false);
    r.open(0);
    let pin = r.find_pin(PIN);
    r.click_elsewhere();
    let (chip, at) = r.chip(0);
    let mut early = None;
    for n in 0..100 {
        r.send(chip, at);
        r.run(30);
        let here = r.at(pin);
        r.send(r.panel(), here);
        r.run(30);
        let here = r.at(pin);
        r.send(r.panel(), here);
        r.run(30);
        r.send(chip, at);
        r.run(30);
        assert!(panels().is_empty(), "point 4: round {n}: closed by the chip, seen {} panels", panels().len());
        if n == 9 {
            r.run(400);
            early = Some(objects());
        }
    }
    r.run(400);
    let (early, late) = (early.unwrap(), objects());
    assert!(early.iter().zip(late).all(|(a, b)| b < a + 15), "point 4: GDI, user objects, windows: {early:?} after 10 rounds, {late:?} after 100");
    r.chip_click(0);
    r.run(100);
    r.away();
    r.pin();
}
