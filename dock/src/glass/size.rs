//! How big the person wants the icons of the dock. With many apps the dock makes them smaller, so this is the most they get.
use crate::{app, glass::Dock};
use drift_common::{ICON, ICONS};
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};

/// So long the dock stays after the last change. A hand that pauses on the slider does not send it away.
const STAYS: u64 = 1500;

/// Where a size is on the slider. 0 is the smallest and 1 the largest, and today's size is in the middle.
pub fn place(icon: u32) -> f32 {
    (icon - ICONS.start()) as f32 / (ICONS.end() - ICONS.start()) as f32
}

/// The size at a place on the slider. It goes in steps of 2, so an arrow key is one step, and it holds on a little to today's size.
pub fn at(place: f32) -> u32 {
    let icon = *ICONS.start() as f32 + place * (ICONS.end() - ICONS.start()) as f32;
    if (icon - ICON as f32).abs() < 1.9 { ICON } else { (icon / 2.0).round() as u32 * 2 }
}

/// What the docks were last asked for, and what the one with the least room made of it. The window asks for it with a message, so it is one number.
static LAST: AtomicIsize = AtomicIsize::new(0);

/// The docks that are there now. Without one, what was true last stays.
pub(super) fn tell(docks: &[Dock]) {
    let real = |d: &Dock| (d.base.size as f32 / d.screen.scale).round() as isize;
    if let Some(d) = docks.iter().min_by_key(|d| real(d)) {
        LAST.store((d.parts.icon as isize) << 16 | real(d), SeqCst);
    }
}

pub fn last() -> isize {
    LAST.load(SeqCst)
}

/// Is there a dock that had to make the icons smaller than this?
pub fn squeezed(icon: u32) -> bool {
    app::send(app::SIZE, 0, 0, 1_000).is_some_and(|last| smaller(last as isize, icon))
}

/// The dock may still be at the size from before, so what it had room for counts for the new one too. Or the line would blink while the slider moves.
fn smaller(last: isize, icon: u32) -> bool {
    let (asked, real) = (last >> 16, last & 0xffff);
    real < asked && real < icon as isize
}

/// While the person looks for a size, the dock is there without the mouse at the edge.
#[derive(Default)]
pub(super) struct Trying {
    icon: Option<u32>,
    until: u64,
}

impl Trying {
    /// The first size it hears is only the one that was saved.
    pub(super) fn runs(&mut self, icon: u32, now: u64) -> bool {
        if self.icon.replace(icon).is_some_and(|was| was != icon) {
            self.until = now + STAYS;
        }
        now < self.until
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desk,
        draw::{frame, Picture, Tile, CORNER, GROWN},
        glass::{fits, gap, label, tests::{behind, save}, Colours, Screen, Spots, ABOVE, DARK, FEET, LIFT, LIGHT, PAD, ROUND},
    };

    #[test]
    fn the_slider_holds_on_to_todays_size_and_an_arrow_is_one_step() {
        assert_eq!((place(ICON), at(0.5)), (0.5, ICON));
        assert_eq!([at(0.0), at(1.0)], [*ICONS.start(), *ICONS.end()]);
        assert_eq!([0.46, 0.48, 0.52, 0.54].map(at), [ICON; 4], "a little beside it is still today's size");
        for icon in ICONS.step_by(2) {
            assert_eq!(at(place(icon)), icon);
            assert_eq!(at((place(icon) + 0.05).min(1.0)), (icon + 2).min(*ICONS.end()));
            assert_eq!(at((place(icon) - 0.05).max(0.0)), (icon - 2).max(*ICONS.start()));
        }
    }

    #[test]
    fn it_says_that_icons_are_smaller_only_when_they_are() {
        let last = |icon: isize, real: isize| icon << 16 | real;
        assert!(smaller(last(72, 60), 72));
        assert!(!smaller(last(72, 72), 72) && !smaller(0, 52), "room enough, and no dock yet");
        assert!(smaller(last(72, 45), 70) && smaller(last(52, 40), 72), "the dock has not looked again yet, and it has no more room");
        assert!(!smaller(last(72, 45), 44), "this size has room");
    }

    #[test]
    fn the_dock_comes_while_the_person_looks_for_a_size() {
        let mut trying = Trying::default();
        assert!(!trying.runs(52, 0) && !trying.runs(52, 10), "nothing changed");
        assert!(trying.runs(54, 20) && trying.runs(54, 19 + STAYS) && !trying.runs(54, 20 + STAYS));
        assert!(trying.runs(56, 5000) && trying.runs(54, 6000) && trying.runs(54, 7000), "every change counts again");
    }

    #[test]
    fn the_chosen_size_is_the_most_that_icons_get() {
        for scale in [1.0, 1.5, 2.0] {
            let px = |v: u32| (v as f32 * scale).round() as i32;
            for icon in ICONS {
                let room = |wide: u32| fits(8, px(wide), 0.84, scale, icon);
                assert_eq!(room(4000), (px(icon), 8), "{icon} at {scale}");
                assert!(room(600).0 <= px(icon) && room(600).0 >= px(32));
            }
            let many = ICONS.map(|icon| fits(60, px(1900), 0.84, scale, icon)).collect::<Vec<_>>();
            assert!(many.iter().all(|m| *m == many[0]), "with very many apps the slider changes nothing");
        }
    }

    /// The name stands above the grown icon, and both are inside the window of the dock. The widgets on the desk begin above the glass.
    #[test]
    fn everything_has_room_at_the_largest_size() {
        for scale in [1.0, 1.5, 2.0] {
            for icon in ICONS {
                let px = |v: f32| (v * scale).round();
                let size = px(icon as f32);
                let bottom = (px(ABOVE) + px(PAD) + size - size * GROWN).min(px(ABOVE)).round() - px(crate::look::SPACES[1]);
                assert!(bottom >= px(crate::look::ROW), "{icon} at {scale}: {bottom}");
                desk::room_for(icon);
                assert!(desk::foot() >= LIFT + FEET + PAD + icon as f32 + 2.0, "{icon}");
            }
        }
        desk::room_for(40);
        assert_eq!(desk::foot(), 88.0, "a smaller dock moves no widget");
        desk::room_for(ICON);
    }

    /// The dock as its pieces lie on each other, without a window.
    fn dock(apps: usize, icon: u32, wide: i32, hover: Option<usize>, colours: &Colours, light: bool) -> Picture {
        let s = Screen { id: 1, area: [0, 0, wide, 1000], scale: 1.0 };
        let (size, most) = fits(apps, wide - 24, 0.84, 1.0, icon);
        let (round, above, pad) = (ROUND, ABOVE as i32, PAD as i32);
        let mut widths = vec![size; most + 1 + (most < apps) as usize];
        widths.extend([1, size]);
        let line = widths.len() - 2;
        let rest = Spots::new(&widths, [size, pad, gap(size)], wide / 2, -9999, 0.0);
        let mouse = hover.map(|h| (rest.items[h][0] + size as f32 / 2.0) as i32);
        let spots = mouse.map_or(rest, |m| Spots::new(&widths, [size, pad, gap(size)], wide / 2, m, 1.0));
        let (high, foot) = (pad + size + FEET as i32, above + pad + size);
        let glass = [spots.left, above, spots.right - spots.left, high];
        let mut p = Picture::new(wide, above + high + LIFT as i32);
        p.put(&frame(p.w, p.h, glass, round, 1.0, |_, _| 0, colours.edge), 0, 0);
        let signs = ["\u{e8b7}", "\u{e774}", "\u{e715}", "\u{e787}", "\u{e8d6}", "\u{e722}", "\u{e8ef}", "\u{e756}", "\u{e713}"];
        for (i, [x, w]) in spots.items.iter().copied().enumerate() {
            if i == line {
                let h = size * 10 / 13;
                p.round_box([x.round() as i32, foot - (size + h) / 2, 1, h], 0.0, |_| colours.line[0]);
                continue;
            }
            let tile = match i {
                0 => Tile::start(size, light),
                _ if i == line + 1 => Tile::signed(size, "\u{e74d}", light),
                _ if i > most => Tile::more(size, light),
                _ => colour(size, signs[i % signs.len()], i),
            };
            let picture = if w as i32 == size { &tile.rest } else { &tile.big };
            p.cut(picture, [0, 0, picture.w, picture.h], [x, foot as f32 - w, w, w]);
            if i % 3 == 1 && i < line {
                p.round_box([(x + w / 2.0) as i32 - 2, foot + 5, 4, 4], 2.0, |_| colours.dot);
            }
        }
        if let Some(h) = hover {
            let (name, [x, w]) = (label(&s, "Music", 240.0, colours.label), spots.items[h]);
            p.put(&name, (x + w / 2.0) as i32 - name.w / 2, (foot - w as i32).min(above) - 8 - name.h);
        }
        behind(&p, if light { "white" } else { "sky" }, glass, round, colours.tint)
    }

    /// A made-up app.
    fn colour(size: i32, sign: &str, n: usize) -> Tile {
        let ground = [0xff2f_6fde, 0xffe0_6a3b, 0xff2f_9e63, 0xff8a_56c8, 0xffd1_455f, 0xff1f_8fa3][n % 6];
        let paint = |tile: Picture| {
            let s = tile.w;
            let mut p = Picture::new(s, s);
            p.round_box([0, 0, s, s], s as f32 * CORNER, |_| ground);
            let words = crate::draw::Words::sign(sign, s as f32 * 0.5, s);
            words.draw(&mut p, (s - words.w) / 2, (s - words.h) / 2, 0xffff_ffff);
            p
        };
        let Tile { rest, big } = Tile::blank(size, false);
        Tile { rest: paint(rest), big: paint(big) }
    }

    /// The smallest, today's and the largest size with few and with very many apps, into the folder PICS.
    #[test]
    #[ignore = "draws pictures"]
    fn pictures() {
        let out = std::path::PathBuf::from(std::env::var("PICS").unwrap());
        for (theme, colours, light) in [("dark", &DARK, false), ("light", &LIGHT, true)] {
            for icon in [*ICONS.start(), 36, ICON, *ICONS.end()] {
                for (apps, hover) in [(7, None), (7, Some(4)), (34, None)] {
                    let name = format!("{theme}-{icon}-{apps}{}.bmp", if hover.is_some() { "-grown" } else { "" });
                    save(&out.join(name), &dock(apps, icon, if apps > 7 { 1920 } else { 1240 }, hover, colours, light));
                }
            }
        }
    }

    /// REAL=folder. The docks of this program on the real screens, beside an installed one: the size changes as when somebody drags the
    /// slider, and the widgets of the folder are there. Nobody clicks anything. Each change is a line in log.txt.
    #[test]
    #[ignore = "real screen"]
    fn real_screen() {
        use crate::{desk::{self, Card, Home, Store}, glass::{free::Free, hear, screens, Glass}};
        use std::{io::Write, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
        use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        let dir = std::path::PathBuf::from(std::env::var("REAL").unwrap());
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let mut glass = Glass::new().expect("docks on the real screens");
        let (mut store, card) = (Store::new(&dir), Card::fresh(&serde_json::json!({"kind": "temperatures", "size": "S"}), &Default::default(), true).unwrap());
        for (key, s) in desk::keyed(&screens(), &drift_engine::screens()) {
            let [w, h] = card.size().points().map(|v| s.px(v));
            store.add(&card, &Home::of(&key, "", &s, [(s.area[0] + s.area[2] - w) / 2, s.area[3] - s.px(70.0) - h, w, h]), &[]).unwrap();
        }
        glass.free = Free::new(Some(dir.clone()));
        let (start, mut log, mut last) = (Instant::now(), std::fs::File::create(dir.join("log.txt")).unwrap(), String::new());
        while start.elapsed() < Duration::from_secs(11) {
            let t = start.elapsed().as_secs_f32() - 2.0;
            glass.parts.icon = at(match t {
                t if t < 0.0 => 0.5,
                t if t < 1.5 => 0.5 + t / 3.0,
                t if t < 3.5 => 1.0 - (t - 1.5) / 2.0,
                t if t < 4.5 => (t - 3.5) / 2.0,
                _ => 0.5,
            });
            let busy = glass.step();
            hear();
            let docks: Vec<_> = glass.docks.iter().map(|d| (d.screen.area[0], d.parts.icon, d.base.size, d.old.is_some())).collect();
            let line = format!("{} docks {docks:?} widgets {:?}", glass.parts.icon, glass.free.places());
            if line != last {
                writeln!(log, "{} {line}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
                last = line;
            }
            std::thread::sleep(Duration::from_millis(if busy { 4 } else { 10 }));
        }
    }
}
