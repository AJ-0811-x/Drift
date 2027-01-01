//! The free widgets: which ones there are, and where each one is on the screens of now. The window that shows them does not exist yet.
#![allow(dead_code)] // shortcut: only the tests use this until the trial with Win+D has shown that the window can work; take it out with the window
pub mod tile;

use crate::glass::Screen;
use drift_common::{Desk, Res};
use serde_json::{json, Value};

/// The empty strip at the sides and at the top, and the one below that the dock needs. In points, for a screen at 100 %.
const EDGE: f32 = 16.0;
const FOOT: f32 = 88.0;

/// Where the person put it: the screen by its hardware path, and how far it is from the nearer edges, in points. It changes only when the person moves it.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub screen: String,
    /// For people, when the screen is not there: "Screen 2".
    pub name: String,
    /// From the right and from the bottom edge, instead of from the left and the top.
    pub far: [bool; 2],
    pub by: [f32; 2],
}

/// What this program can show of an entry of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub n: u64,
    pub values: Vec<tile::Chosen>,
    pub home: Home,
}

const FAR: [[&str; 2]; 2] = [["left", "right"], ["top", "bottom"]];

impl Home {
    fn read(v: &Value) -> Option<Home> {
        let side = |n: usize| {
            let edge = v[["x", "y"][n]][0].as_str()?;
            let by = v[["x", "y"][n]][1].as_f64().filter(|by| by.abs() < 1e5)? as f32;
            Some((FAR[n].iter().position(|name| *name == edge)? == 1, by))
        };
        let ((right, x), (bottom, y)) = (side(0)?, side(1)?);
        let name = v["name"].as_str().unwrap_or_default().into();
        Some(Home { screen: v["screen"].as_str()?.into(), name, far: [right, bottom], by: [x, y] })
    }

    /// The home of a widget that was put down here, inside the free part of this screen.
    pub fn of(screen: &str, name: &str, s: &Screen, at: [i32; 4]) -> Home {
        let [x, y, w, h] = inside(s, at);
        let gaps = [[x - s.area[0], s.area[2] - x - w], [y - s.area[1], s.area[3] - y - h]];
        let far = gaps.map(|[near, far]| far < near);
        // Tenths are finer than a pixel, so the way back ends on the same one.
        let by = [0, 1].map(|n| (gaps[n][far[n] as usize] as f32 / s.scale * 10.0).round() / 10.0);
        Home { screen: screen.into(), name: name.into(), far, by }
    }

    fn json(&self) -> Value {
        let side = |n: usize| json!([FAR[n][self.far[n] as usize], (self.by[n] as f64 * 10.0).round() / 10.0]);
        json!({"screen": self.screen, "name": self.name, "x": side(0), "y": side(1)})
    }

    /// Left, top, width and height in pixels, on the screens of now. None while its screen is not there: then it waits, and is not moved to another one.
    pub fn place(&self, size: [f32; 2], screens: &[(String, Screen)]) -> Option<[i32; 4]> {
        let (_, s) = screens.iter().find(|(key, _)| *key == self.screen)?;
        let [w, h] = size.map(|v| s.px(v));
        let at = |n: usize, long: i32| if self.far[n] { s.area[n + 2] - s.px(self.by[n]) - long } else { s.area[n] + s.px(self.by[n]) };
        Some(inside(s, [at(0, w), at(1, h), w, h]))
    }
}

/// Moved into the free part of the screen. One that is too big for it keeps to the left and the top.
fn inside(s: &Screen, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
    let ([left, top, right, bottom], edge) = (s.area, s.px(EDGE));
    [x.min(right - edge - w).max(left + edge), y.min(bottom - s.px(FOOT) - h).max(top + edge), w, h]
}

/// None for what this program does not know: another kind, another size, a home that says nothing. That stays in the file.
pub fn shown(entry: &Value) -> Option<Shown> {
    if entry["kind"] != "temperatures" || entry["size"] != "M" {
        return None;
    }
    let values = entry["values"].as_array()?.iter().filter_map(tile::Chosen::read).collect();
    Some(Shown { n: entry["n"].as_u64()?, values, home: Home::read(&entry["home"])? })
}

/// Notes the new home of widget `n` and saves. Everything else in the file stays, also what this program does not know.
pub fn moved(dir: &std::path::Path, desk: &mut Desk, n: u64, home: &Home) -> Res<()> {
    let entry = desk.widgets.iter_mut().find(|entry| entry["n"] == n).ok_or("This widget is not there any more")?;
    entry["home"] = home.json();
    drift_common::save_desk(dir, desk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use drift_common::{save_desk, saved_desk};

    const M: [f32; 2] = tile::SIZE;

    fn screen(area: [i32; 4], scale: f32) -> Screen {
        Screen { id: 1, area, scale }
    }

    fn home(far: [bool; 2], by: [f32; 2]) -> Home {
        Home { screen: "one".into(), name: "Screen 1".into(), far, by }
    }

    fn entry(n: u64) -> Value {
        json!({"n": n, "kind": "temperatures", "size": "M", "values": [{"k": "cpu", "m": "b"}, {"k": "ssd", "m": "t"}], "hour": true, "top": false,
            "home": {"screen": "one", "name": "Screen 1", "x": ["right", 16], "y": ["top", 200.5]}})
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("drift-desk-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_widget_is_at_the_same_points_at_every_scale() {
        for scale in [1.0, 1.5, 2.0] {
            let px = |v: f32| (v * scale) as i32;
            let screens = [("one".to_string(), screen([-px(1920.0), 0, 0, px(1080.0)], scale))];
            assert_eq!(home([true, false], [40.0, 200.0]).place(M, &screens), Some([-px(392.0), px(200.0), px(352.0), px(168.0)]), "from the right, at {scale}");
            assert_eq!(home([false, true], [40.0, 100.0]).place(M, &screens), Some([-px(1880.0), px(812.0), px(352.0), px(168.0)]), "from the bottom, at {scale}");
        }
    }

    #[test]
    fn put_down_it_stays_on_its_pixel_and_inside_the_free_part() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let s = screen([100, -300, 3940, 1860], scale);
            let ([w, h], screens) = (M.map(|v| s.px(v)), [("one".to_string(), s)]);
            for (x, y) in (0..400).map(|n| (n * 13 - 700, n * 7 - 900)) {
                let at = inside(&s, [x, y, w, h]);
                let home = Home::of("one", "Screen 1", &s, [x, y, w, h]);
                assert_eq!(home.place(M, &screens), Some(at), "{x} {y} at {scale}");
                assert_eq!(Home::read(&home.json()), Some(home), "the file says the same");
                assert!(at[0] >= 100 + s.px(16.0) && at[1] >= -300 + s.px(16.0) && at[0] + w <= 3940 - s.px(16.0) && at[1] + h <= 1860 - s.px(88.0));
            }
        }
    }

    #[test]
    fn a_small_screen_for_one_evening_changes_nothing() {
        let home = home([false, false], [1500.0, 800.0]);
        let on = |area: [i32; 4], scale: f32| home.place(M, &[("one".to_string(), screen(area, scale))]);
        let before = on([0, 0, 1920, 1080], 1.0);
        assert_eq!(on([0, 0, 1280, 720], 1.0), Some([912, 464, 352, 168]), "as far as it can go");
        assert_eq!(on([0, 0, 300, 200], 1.0), Some([16, 16, 352, 168]), "too small for it");
        assert_eq!(on([0, 0, 1920, 1080], 1.0), before);
    }

    #[test]
    fn without_its_screen_a_widget_waits() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let home = home([false, false], [40.0, 40.0]);
        assert_eq!(home.place(M, &[("two".to_string(), s)]), None, "it does not go to another screen");
        assert_eq!(home.place(M, &[]), None);
        assert!(home.place(M, &[("two".to_string(), s), ("one".to_string(), s)]).is_some(), "plugged in again");
    }

    #[test]
    fn what_the_program_does_not_know_stays_in_the_file() {
        let dir = folder("unknown");
        let odd = json!({"n": 2, "kind": "weather", "town": "Oslo"});
        let (mut large, mut lost) = (entry(3), entry(4));
        (large["size"], lost["home"]["x"]) = ("L".into(), json!(["middle", 3]));
        let all = json!({"version": 3, "later": [1], "widgets": [entry(1), odd, large, lost]});
        std::fs::write(dir.join("widgets.json"), all.to_string()).unwrap();
        let mut desk = saved_desk(&dir).unwrap();
        assert_eq!(desk.widgets.iter().map(|w| shown(w).is_some()).collect::<Vec<_>>(), [true, false, false, false]);

        let s = screen([0, 0, 1920, 1080], 1.0);
        moved(&dir, &mut desk, 1, &Home::of("two", "Screen 2", &s, [100, 90, 352, 168])).unwrap();
        let mut now: Value = serde_json::from_slice(&std::fs::read(dir.join("widgets.json")).unwrap()).unwrap();
        assert_eq!(now["widgets"][0]["home"], json!({"screen": "two", "name": "Screen 2", "x": ["left", 100.0], "y": ["top", 90.0]}));
        now["widgets"][0]["home"] = all["widgets"][0]["home"].clone();
        assert_eq!(now, all, "only its home is new");
        assert!(moved(&dir, &mut desk, 9, &home([false; 2], [0.0; 2])).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_a_held_one_is_not_taken_for_empty() {
        let dir = folder("damaged");
        assert_eq!(saved_desk(&dir).unwrap().widgets, Vec::<Value>::new(), "a new computer");
        for damaged in ["", "\0\0\0", r#"{"version":1,"widgets":[{"n""#, "[]", r#"{"version":1,"widgets":7}"#] {
            std::fs::write(dir.join("widgets.json"), damaged).unwrap();
            let desk = saved_desk(&dir).unwrap();
            assert!(desk.widgets.is_empty(), "{damaged}");
            save_desk(&dir, &desk).unwrap();
            assert_eq!(std::fs::read_to_string(dir.join("widgets.damaged.json")).ok().as_deref(), Some(damaged));
        }
        std::fs::write(dir.join("widgets.json"), json!({"version": 1, "widgets": [entry(1)]}).to_string()).unwrap();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 4).open(dir.join("widgets.json")).unwrap();
        assert!(saved_desk(&dir).is_err(), "nobody can read it now, so nobody may think there are none");
        drop(held);
        assert_eq!(shown(&saved_desk(&dir).unwrap().widgets[0]).unwrap().home, home([true, false], [16.0, 200.5]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
