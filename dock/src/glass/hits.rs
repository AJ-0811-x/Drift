//! What a click really hits: Windows is asked, no message is sent by hand. Every click of `Rig` asks it too.
use super::{
    pinned::tests::{script, Rig},
    *,
};
use crate::apps::invented;
use windows_sys::Win32::UI::WindowsAndMessaging::WindowFromPoint;

fn hit(at: [i32; 2]) -> HWND {
    unsafe { WindowFromPoint(POINT { x: at[0], y: at[1] }) }
}

/// Windows gives a click at this place to this window. The windows of a test that runs beside this one stand at the same
/// places, so what belongs to another thread says nothing: with `--test-threads=1` nothing is left out.
fn gives(w: HWND, at: [i32; 2]) -> bool {
    let (there, of) = (hit(at), |w: HWND| unsafe { GetWindowThreadProcessId(w, null_mut()) });
    there == w || !there.is_null() && of(there) != of(w)
}

#[track_caller]
pub(super) fn lands(w: HWND, at: [i32; 2]) {
    let there = hit(at);
    let who = |w: HWND| {
        let mut r: RECT = unsafe { zeroed() };
        unsafe { GetWindowRect(w, &mut r) };
        (apps::title(w as isize), [r.left, r.top, r.right, r.bottom], unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) })
    };
    assert!(gives(w, at), "a click at {at:?} goes to {:?} and not to {:?}", who(there), who(w));
}

#[test]
fn windows_gives_a_click_on_a_picture_its_cross_and_its_name_to_the_panel() {
    panels();
}

#[test]
#[ignore = "switches the glass off for every test that runs beside it"]
fn and_without_glass_too() {
    std::env::set_var("EnableTransparency", "0");
    panels();
}

/// The pictures of 2 and 5 windows and the name of an app with one, over a window as large as the screen.
fn panels() {
    let mut wrong = vec![];
    for many in [1, 2, 5] {
        let mut rig = Rig::new(1.0, true);
        let front = window(0, [20000, 20000, 2560, 1440], "Invented front");
        let all: Vec<HWND> = (0..many).map(|n| window(0, [20100 + 40 * n, 20100, 300, 200], "Invented window")).collect();
        [front].iter().chain(&all).for_each(|w| _ = unsafe { ShowWindow(*w, SW_SHOWNOACTIVATE) });
        script(|s| s.front = Some(front as isize));
        invented::open(&all.iter().map(|w| ("App", *w as isize, 1)).collect::<Vec<_>>());
        let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
        rig.run(1000, edge);
        let dock = &rig.glass.docks[0];
        let [x, wide] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == "App").expect("the app")];
        let (icon, base, dock_top) = ([(x + wide / 2.0) as i32, dock.top() + 40], dock.base.layer.over, dock.top());
        rig.run(1000, icon);
        let mut said = vec![("icon", gives(base, icon))];
        if many == 1 {
            said.push(("no panel", rig.glass.docks[0].cards.is_empty()));
            said.push(("the window behind, above the name", hit([icon[0], dock_top - 100]) == front));
            println!("{many}: {said:?}");
            wrong.extend(said.into_iter().filter(|s| !s.1).map(|s| (many, s.0)));
            all.iter().chain([&front]).for_each(|w| _ = unsafe { DestroyWindow(*w) });
            continue;
        }
        let (over, places) = rig.glass.docks[0].cards.first().expect("the panel").places(0);
        for (name, at) in places {
            rig.run(200, at);
            said.push((name, gives(over, at)));
        }
        // The mouse is elsewhere: then the window around the panel takes nothing.
        let away = rig.away(0);
        rig.run(50, away);
        said.push(("nothing when away", hit(places[0].1) != over));
        println!("{many}: {said:?}");
        wrong.extend(said.into_iter().filter(|s| !s.1).map(|s| (many, s.0)));
        all.iter().chain([&front]).for_each(|w| _ = unsafe { DestroyWindow(*w) });
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
