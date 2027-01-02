//! The free widgets: which ones there are, and where each one is on the screens of now. `glass::free` shows them.
pub mod edit;
pub mod library;
pub mod live;
pub mod menu;
mod pen;
mod piece;
pub mod place;
pub mod sheet;
pub mod sign;
pub mod size;
pub mod tile;
pub mod toast;

use crate::{draw::Picture, glass::Screen, heat::Heat, news::News, signs};
use drift_common::{Desk, Res};
use serde_json::{json, Value};
use sheet::Sheet;
use sign::Sign;
use tile::{Size, Tile};

/// The empty strip at the sides and at the top, and the one below that the dock needs. In points, for a screen at 100 %.
const EDGE: f32 = 16.0;
const FOOT: f32 = 88.0;
thread_local! { static MORE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) } }

pub fn foot() -> f32 {
    FOOT + MORE.get()
}

/// A dock with larger icons needs more. With smaller ones nothing moves.
pub fn room_for(icon: u32) {
    MORE.set(icon.saturating_sub(drift_common::ICON) as f32);
}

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

/// What one widget shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    Heat(Tile),
    News(Sheet),
}

impl Card {
    /// One from the library, which says its kind and its size.
    pub fn fresh(said: &Value, heat: &Heat, long: bool) -> Option<Card> {
        let size = Size::read(&said["size"])?;
        if said["kind"] == "temperatures" {
            return Some(Card::Heat(Tile::fresh(size, heat)));
        }
        let kind = sheet::KINDS.into_iter().find(|(_, key, ..)| said["kind"] == *key)?.0;
        Some(Card::News(Sheet::fresh(kind, size, long)))
    }

    /// None for what this program does not know: another kind, another size.
    pub fn read(entry: &Value) -> Option<Card> {
        if entry["kind"] == "temperatures" { Tile::read(entry).map(Card::Heat) } else { Sheet::read(entry).map(Card::News) }
    }

    pub fn write(&self, entry: &mut Value) {
        match self {
            Card::Heat(tile) => tile.write(entry),
            Card::News(sheet) => sheet.write(entry),
        }
    }

    pub fn size(&self) -> Size {
        match self {
            Card::Heat(tile) => tile.size,
            Card::News(sheet) => sheet.size,
        }
    }

    pub fn resize(&mut self, size: Size) {
        match self {
            Card::Heat(tile) => tile.size = size,
            Card::News(sheet) => sheet.size = size,
        }
    }

    /// The largest that it can be pulled to. Timer and Battery say so little that a higher one would be empty.
    pub fn most(&self) -> Size {
        let low = matches!(self, Card::News(Sheet { kind: sheet::Kind::Timer | sheet::Kind::Battery, .. }));
        Size(size::MOST, if low { Size::MEDIUM.1 } else { size::MOST })
    }

    /// Its name in the file, and the one for people.
    pub fn kind(&self) -> [&'static str; 2] {
        match self {
            Card::Heat(_) => ["temperatures", "Temperatures"],
            Card::News(sheet) => [sheet.names().0, sheet.names().1],
        }
    }

    /// Everything in its picture that changes.
    pub fn key(&self, heat: &Heat, news: &News, quiet: bool) -> (String, Option<Vec<Option<i32>>>) {
        match self {
            Card::Heat(tile) => tile.key(heat, quiet),
            Card::News(sheet) => sheet.key(news),
        }
    }

    pub fn draw(&self, heat: &Heat, news: &News, light: bool, scale: f32, quiet: bool) -> Picture {
        match self {
            Card::Heat(tile) => tile.draw(heat, light, scale, quiet),
            Card::News(sheet) => sheet.draw(news, light, scale),
        }
    }

    /// The number in the bar. Empty when there is nothing to tell: then only its sign stands there.
    fn pin(&self, heat: &Heat, news: &News) -> (String, piece::Ink) {
        match self {
            Card::Heat(tile) => tile.pin(heat),
            Card::News(sheet) => sheet.pin(news),
        }
    }

    /// The same number for the bar itself.
    pub fn bar(&self, n: u64, heat: &Heat, news: &News) -> signs::Pin {
        match self {
            Card::Heat(tile) => {
                let (text, value, zone, name) = tile.bar(heat);
                signs::Pin { n, sign: Sign::Temperatures, text, value, zone, name }
            }
            Card::News(sheet) => {
                let (text, zone) = sheet.bar(news);
                let name = sheet.says(news, &text);
                signs::Pin { n, sign: sheet.sign(), text, value: sheet.plays(news), zone, name }
            }
        }
    }

    /// It tells what others should not read while the screen is shared.
    pub fn private(&self) -> bool {
        matches!(self, Card::News(sheet) if sheet.private())
    }

    /// The news without names, for when Windows does not hide it. None when it shows no names.
    pub fn without_names(&self, news: &News) -> Option<News> {
        match self {
            Card::News(sheet) if sheet.private() => Some(sheet.without_names(news)),
            _ => None,
        }
    }

    /// Which news it needs: what Claude does, the calendars, what plays, and the timer or the battery.
    pub fn wants(&self) -> [bool; 4] {
        use sheet::Kind::*;
        match self {
            Card::Heat(_) => [false; 4],
            Card::News(sheet) => [matches!(sheet.kind, Agents | Limit), sheet.kind == Today, sheet.kind == Music, matches!(sheet.kind, Timer | Battery)],
        }
    }

    /// What a click here does, in points from its left upper corner. None: there is no button.
    pub fn press(&self, at: [f32; 2], news: &News) -> Option<live::Press> {
        match self {
            Card::Heat(_) => None,
            Card::News(sheet) => sheet.press(at, news),
        }
    }

    /// It needs the clock every second.
    pub fn runs(&self, news: &News) -> bool {
        matches!(self, Card::News(sheet) if live::runs(sheet.kind, news))
    }

    /// It can stand in the bar too.
    pub fn for_bar(&self) -> bool {
        !matches!(self, Card::News(Sheet { kind: sheet::Kind::Battery, .. }))
    }
}

/// What this program can show of an entry of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub n: u64,
    pub card: Card,
    /// In front of the other windows, and not on the wallpaper.
    pub top: bool,
    pub home: Home,
}

/// A number in the bar. It remembers where it stood on the desktop, if it ever did.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub n: u64,
    pub card: Card,
    pub home: Option<Home>,
}

/// The way back after the last change.
#[derive(Clone, Debug)]
pub enum Undo {
    /// These were taken out, each with its place in the row.
    Gone(Vec<(usize, Value)>),
    /// This one was like that.
    Was(Value),
}

const FAR: [[&str; 2]; 2] = [["left", "right"], ["top", "bottom"]];

impl Home {
    pub fn read(v: &Value) -> Option<Home> {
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

    /// Left, top, width and height in pixels on this screen, also where it would leave the free part.
    pub fn on(&self, s: &Screen, size: [f32; 2]) -> [i32; 4] {
        let [w, h] = size.map(|v| s.px(v));
        let at = |n: usize, long: i32| if self.far[n] { s.area[n + 2] - s.px(self.by[n]) - long } else { s.area[n] + s.px(self.by[n]) };
        [at(0, w), at(1, h), w, h]
    }
}

/// The part of a screen where widgets may lie: left, top, right, bottom.
fn area(s: &Screen) -> [i32; 4] {
    let ([left, top, right, bottom], edge) = (s.area, s.px(EDGE));
    [left + edge, top + edge, right - edge, bottom - s.px(foot())]
}

/// Moved into the free part of the screen. One that is too big for it keeps to the left and the top.
pub fn inside(s: &Screen, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
    let [left, top, right, bottom] = area(s);
    [x.min(right - w).max(left), y.min(bottom - h).max(top), w, h]
}

/// Each screen with its hardware path, which stays the same after a restart. One that Windows is just adding or taking away has none yet and is left out:
/// its widgets wait until the next look.
pub fn keyed(screens: &[Screen], known: &[drift_engine::Screen]) -> Vec<(String, Screen)> {
    let same = |s: &Screen, k: &drift_engine::Screen| [k.at[0], k.at[1], k.at[0] + k.at[2], k.at[1] + k.at[3]] == s.area;
    screens.iter().filter_map(|s| Some((known.iter().find(|k| same(s, k))?.key.clone(), *s))).collect()
}

/// None for what this program does not know: another kind, another size, a home that says nothing. That stays in the file.
pub fn shown(entry: &Value) -> Option<Shown> {
    if entry["bar"] == true {
        return None;
    }
    Some(Shown { n: entry["n"].as_u64()?, card: Card::read(entry)?, top: entry["top"] == true, home: Home::read(&entry["home"])? })
}

fn pin(entry: &Value) -> Option<Pin> {
    (entry["bar"] == true).then_some(())?;
    Some(Pin { n: entry["n"].as_u64()?, card: Card::read(entry)?, home: Home::read(&entry["home"]) })
}

/// The one widget that says that HWiNFO is off: the biggest of those that want degrees. The others stay quiet.
/// Only ask with widgets that have a place now, or it may be one that nobody sees.
pub fn teller(all: &[Shown], heat: &Heat) -> Option<u64> {
    let off = all.iter().filter(|w| matches!(&w.card, Card::Heat(tile) if tile.off(heat)));
    let large = |w: &Shown| w.card.size().0 as u32 * w.card.size().1 as u32;
    off.max_by_key(|w| (large(w), std::cmp::Reverse(w.n))).map(|w| w.n)
}

/// The file with the widgets. While it cannot be read nothing is shown and nothing is saved, or all widgets in it would be lost.
pub struct Store {
    dir: std::path::PathBuf,
    desk: Option<Desk>,
}

impl Store {
    pub fn new(dir: &std::path::Path) -> Store {
        Store { dir: dir.into(), desk: None }
    }

    /// Reads the file when that did not work before. Ask again after an error.
    pub fn desk(&mut self) -> Res<&Desk> {
        if self.desk.is_none() {
            self.desk = Some(drift_common::saved_desk(&self.dir).map_err(|e| format!("widgets.json cannot be read now: {e}"))?);
        }
        Ok(self.desk.as_ref().expect("just read"))
    }

    pub fn shown(&mut self) -> Res<Vec<Shown>> {
        Ok(self.desk()?.widgets.iter().filter_map(shown).collect())
    }

    /// The numbers in the bar, in the order of the file.
    pub fn pins(&mut self) -> Res<Vec<Pin>> {
        Ok(self.desk()?.widgets.iter().filter_map(pin).collect())
    }

    /// Changes the widgets and saves them. After an error everything is as it was, here and in the file.
    fn change<T>(&mut self, how: impl FnOnce(&mut Desk) -> Res<T>) -> Res<T> {
        let mut new = self.desk()?.clone();
        let back = how(&mut new)?;
        drift_common::save_desk(&self.dir, &new)?;
        self.desk = Some(new);
        Ok(back)
    }

    /// Adds a widget and gives back its number. `moved` are the homes of those that make room for it: both or nothing.
    pub fn add(&mut self, card: &Card, home: &Home, moved: &[(u64, Home)]) -> Res<u64> {
        self.change(|desk| {
            let n = next(desk);
            let mut entry = json!({"n": n, "top": false, "home": home.json()});
            card.write(&mut entry);
            desk.widgets.push(entry);
            settle(desk, moved)?;
            Ok(n)
        })
    }

    /// Adds a number to the bar and gives back the one of the widget.
    pub fn pin(&mut self, card: &Card) -> Res<u64> {
        self.change(|desk| {
            let n = next(desk);
            let mut entry = json!({"n": n, "top": false, "bar": true});
            card.write(&mut entry);
            desk.widgets.push(entry);
            Ok(n)
        })
    }

    /// Off the desktop and into the bar. Its size and its home stay in the file.
    pub fn to_bar(&mut self, n: u64) -> Res<Undo> {
        self.change(|desk| {
            let entry = find(desk, n)?;
            let was = entry.clone();
            entry["bar"] = true.into();
            Ok(Undo::Was(was))
        })
    }

    /// The line about the temperatures, that were in the bar until now, was closed. It never comes again.
    pub fn told(&mut self) -> Res<()> {
        self.change(|desk| {
            desk.rest.insert("told".into(), true.into());
            Ok(())
        })
    }

    pub fn is_told(&mut self) -> bool {
        self.desk().is_ok_and(|desk| desk.rest.get("told") == Some(&true.into()))
    }

    /// Out of the bar and onto the desktop.
    pub fn to_desk(&mut self, n: u64, card: &Card, home: &Home) -> Res<Undo> {
        self.change(|desk| {
            let entry = find(desk, n)?;
            let was = entry.clone();
            card.write(entry);
            (entry["bar"], entry["home"]) = (false.into(), home.json());
            Ok(Undo::Was(was))
        })
    }

    /// What it shows, whether it is in front, and the homes that change with its size.
    pub fn set(&mut self, n: u64, card: &Card, top: bool, moved: &[(u64, Home)]) -> Res<()> {
        self.change(|desk| {
            let entry = find(desk, n)?;
            card.write(entry);
            entry["top"] = top.into();
            settle(desk, moved)
        })
    }

    /// The new homes of these widgets, in one go. Everything else in the file stays, also what this program does not know.
    pub fn moved(&mut self, homes: &[(u64, Home)]) -> Res<()> {
        self.change(|desk| settle(desk, homes))
    }

    /// Takes it out. What comes back is for `undo`.
    pub fn remove(&mut self, n: u64) -> Res<Undo> {
        self.change(|desk| {
            let at = desk.widgets.iter().position(|entry| entry["n"] == n).ok_or(GONE)?;
            Ok(Undo::Gone(vec![(at, desk.widgets.remove(at))]))
        })
    }

    /// Takes all of them out. Those that only a later version knows stay.
    pub fn clear(&mut self) -> Res<Undo> {
        self.change(|desk| {
            let (known, other): (Vec<_>, Vec<_>) = std::mem::take(&mut desk.widgets).into_iter().enumerate().partition(|(_, w)| shown(w).is_some() || pin(w).is_some());
            desk.widgets = other.into_iter().map(|(_, w)| w).collect();
            if known.is_empty() { Err(GONE.into()) } else { Ok(Undo::Gone(known)) }
        })
    }

    /// One gets a new number when another that came later has its number. A kind that is in the bar by now is not there twice.
    pub fn undo(&mut self, back: Undo) -> Res<()> {
        self.change(|desk| {
            let once = |desk: &mut Desk, entry: &Value| {
                if entry["bar"] == true {
                    desk.widgets.retain(|w| w["bar"] != true || w["kind"] != entry["kind"]);
                }
            };
            match back {
                Undo::Gone(all) => {
                    for (at, mut entry) in all {
                        once(desk, &entry);
                        if desk.widgets.iter().any(|w| w["n"] == entry["n"]) {
                            entry["n"] = next(desk).into();
                        }
                        desk.widgets.insert(at.min(desk.widgets.len()), entry);
                    }
                }
                Undo::Was(entry) => {
                    once(desk, &entry);
                    let n = entry["n"].as_u64().ok_or(GONE)?;
                    *find(desk, n)? = entry;
                }
            }
            Ok(())
        })
    }
}

fn settle(desk: &mut Desk, homes: &[(u64, Home)]) -> Res<()> {
    homes.iter().try_for_each(|(n, home)| Ok(find(desk, *n)?["home"] = home.json()))
}

/// A number that no widget has.
fn next(desk: &Desk) -> u64 {
    1 + desk.widgets.iter().filter_map(|w| w["n"].as_u64()).max().unwrap_or(0)
}

const GONE: &str = "This widget is not there any more";

fn find(desk: &mut Desk, n: u64) -> Res<&mut Value> {
    desk.widgets.iter_mut().find(|entry| entry["n"] == n).ok_or_else(|| GONE.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use drift_common::{save_desk, saved_desk};

    const M: [f32; 2] = [328.0, 156.0];

    /// The place of one alone.
    fn placed(home: &Home, screens: &[(String, Screen)]) -> Option<[i32; 4]> {
        match place::layout(&[(home.clone(), M)], screens)[0] {
            place::At::On(_, at) => Some(at),
            _ => None,
        }
    }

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
            assert_eq!(placed(&home([true, false], [40.0, 200.0]), &screens), Some([-px(368.0), px(200.0), px(328.0), px(156.0)]), "from the right, at {scale}");
            assert_eq!(placed(&home([false, true], [40.0, 100.0]), &screens), Some([-px(1880.0), px(824.0), px(328.0), px(156.0)]), "from the bottom, at {scale}");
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
                assert_eq!(placed(&home, &screens), Some(at), "{x} {y} at {scale}");
                assert_eq!(Home::read(&home.json()), Some(home), "the file says the same");
                assert!(at[0] >= 100 + s.px(16.0) && at[1] >= -300 + s.px(16.0) && at[0] + w <= 3940 - s.px(16.0) && at[1] + h <= 1860 - s.px(88.0));
            }
        }
    }

    #[test]
    fn a_small_screen_for_one_evening_changes_nothing() {
        let home = home([false, false], [1500.0, 800.0]);
        let on = |area: [i32; 4], scale: f32| placed(&home, &[("one".to_string(), screen(area, scale))]);
        let before = on([0, 0, 1920, 1080], 1.0);
        assert_eq!(on([0, 0, 1280, 720], 1.0), Some([936, 476, 328, 156]), "as far as it can go");
        assert_eq!(on([0, 0, 300, 200], 1.0), None, "too small for it, so it waits");
        assert_eq!(on([0, 0, 1920, 1080], 1.0), before);
    }

    #[test]
    fn without_its_screen_a_widget_waits() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let home = home([false, false], [40.0, 40.0]);
        assert_eq!(placed(&home, &[("two".to_string(), s)]), None, "it does not go to another screen");
        assert_eq!(placed(&home, &[]), None);
        assert!(placed(&home, &[("two".to_string(), s), ("one".to_string(), s)]).is_some(), "plugged in again");
    }

    #[test]
    fn what_the_program_does_not_know_stays_in_the_file() {
        let dir = folder("unknown");
        let odd = json!({"n": 2, "kind": "weather", "town": "Oslo"});
        let (mut huge, mut lost, mut first) = (entry(3), entry(4), entry(1));
        (huge["size"], lost["home"]["x"]) = ("XL".into(), json!(["middle", 3]));
        first["values"] = json!([{"k": "fan", "m": "t"}, {"k": "cpu", "m": "b"}]);
        let all = json!({"version": 3, "later": [1], "widgets": [first, odd, huge, lost]});
        std::fs::write(dir.join("widgets.json"), all.to_string()).unwrap();
        let mut store = Store::new(&dir);
        assert_eq!(store.desk().unwrap().widgets.iter().map(|w| shown(w).is_some()).collect::<Vec<_>>(), [true, false, false, false]);

        let s = screen([0, 0, 1920, 1080], 1.0);
        store.moved(&[(1, Home::of("two", "Screen 2", &s, [100, 90, 328, 156]))]).unwrap();
        let mut now: Value = serde_json::from_slice(&std::fs::read(dir.join("widgets.json")).unwrap()).unwrap();
        assert_eq!(now["widgets"][0]["home"], json!({"screen": "two", "name": "Screen 2", "x": ["left", 100.0], "y": ["top", 90.0]}));
        now["widgets"][0]["home"] = all["widgets"][0]["home"].clone();
        assert_eq!(now, all, "only its home is new");
        assert!(store.moved(&[(9, home([false; 2], [0.0; 2]))]).is_err());

        let Card::Heat(mut tile) = store.shown().unwrap()[0].card.clone() else { panic!("another kind") };
        (tile.size, tile.values) = (tile::Size::SMALL, vec![tile::Chosen(8, tile::Mode::Degrees)]);
        let card = Card::Heat(tile);
        store.set(1, &card, true, &[]).unwrap();
        let first = &store.desk().unwrap().widgets[0];
        assert_eq!(first["values"], json!([{"k": "c", "m": "t"}, {"k": "fan", "m": "t"}]), "the strange value is still there");
        assert_eq!((shown(first).unwrap().card, &first["top"]), (card, &json!(true)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A file as 1.2.0 wrote it, when a small one was 168 points and a large one 352. The last one has an own size, which came after it.
    #[test]
    fn the_widgets_of_an_older_version_stay_where_they_were() {
        let (dir, old) = (folder("older"), |size: &str| match size { "S" => [168.0, 168.0], "M" => [352.0, 168.0], _ => [300.0, 200.0] });
        let one = |n: u64, size: Value, x: Value, y: Value| {
            json!({"n": n, "kind": "temperatures", "size": size, "values": [{"k": "cpu", "m": "b"}], "hour": false, "top": n == 2,
                "home": {"screen": "one", "name": "Screen 1", "x": x, "y": y}})
        };
        let all = json!({"version": 1, "widgets": [
            one(1, "S".into(), json!(["right", 16.0]), json!(["top", 16.0])), one(2, "S".into(), json!(["right", 200.0]), json!(["top", 16.0])),
            one(3, "M".into(), json!(["right", 16.0]), json!(["top", 200.0])), one(4, json!([300, 200]), json!(["left", 40.5]), json!(["bottom", 120.0]))]});
        std::fs::write(dir.join("widgets.json"), all.to_string()).unwrap();
        let mut store = Store::new(&dir);
        let shown = store.shown().unwrap();
        assert_eq!(shown.iter().map(|w| (w.n, w.top)).collect::<Vec<_>>(), [(1, false), (2, true), (3, false), (4, false)], "every one is there");
        let homes: Vec<_> = shown.iter().map(|w| (w.home.clone(), w.card.size().points())).collect();
        for scale in [1.0, 1.25, 1.5] {
            let s = screen([0, 0, 2880, 1800], scale);
            let at: Vec<[i32; 4]> = place::layout(&homes, &[("one".into(), s)]).into_iter().map(|at| if let place::At::On(0, r) = at { r } else { panic!("{at:?}") }).collect();
            for (w, r) in shown.iter().zip(&at) {
                let size = all["widgets"][w.n as usize - 1]["size"].as_str().unwrap_or_default();
                let was = w.home.on(&s, old(size));
                // The corner that it keeps its distance to.
                let corner = |r: &[i32; 4]| [0, 1].map(|n| if w.home.far[n] { r[n] + r[n + 2] } else { r[n] });
                assert_eq!(corner(r), corner(&was), "{} at {scale}", w.n);
            }
            let apart = |a: &[i32; 4], b: &[i32; 4]| a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
            assert!((0..4).all(|a| (0..a).all(|b| apart(&at[a], &at[b]))), "nothing lies over another at {scale}");
        }
        // The first save: one is dragged, and only that one is different after it.
        let s = screen([0, 0, 2880, 1800], 1.5);
        store.moved(&[(2, Home::of("one", "Screen 1", &s, [900, 600, 234, 234]))]).unwrap();
        let mut now: Value = serde_json::from_slice(&std::fs::read(dir.join("widgets.json")).unwrap()).unwrap();
        assert_eq!(now["widgets"][1]["home"], json!({"screen": "one", "name": "Screen 1", "x": ["left", 600.0], "y": ["top", 400.0]}));
        now["widgets"][1]["home"] = all["widgets"][1]["home"].clone();
        assert_eq!(now, all);
        assert_eq!(Store::new(&dir).shown().unwrap().len(), 4, "and it can be read again");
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
        let before = std::fs::read(dir.join("widgets.json")).unwrap();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 4).open(dir.join("widgets.json")).unwrap();
        assert!(saved_desk(&dir).is_err(), "nobody can read it now, so nobody may think there are none");
        let (mut store, tile) = (Store::new(&dir), Card::Heat(Tile::fresh(Size::SMALL, &Heat::default())));
        assert!(store.shown().is_err() && store.add(&tile, &home([false; 2], [16.0; 2]), &[]).is_err(), "and nobody saves over it");
        drop(held);
        assert_eq!(std::fs::read(dir.join("widgets.json")).unwrap(), before);
        let gone = [(9, home([false; 2], [0.0; 2]))];
        assert!(store.add(&tile, &home([false; 2], [16.0; 2]), &gone).is_err(), "one that makes room is gone: nothing is added");
        assert_eq!(store.add(&tile, &home([false; 2], [16.0; 2]), &[]), Ok(2), "the next time it works, and the first one is still there");
        let gone = store.remove(1).unwrap();
        assert_eq!(store.shown().unwrap().iter().map(|w| w.n).collect::<Vec<_>>(), [2]);
        store.undo(gone).unwrap();
        assert_eq!(store.shown().unwrap().iter().map(|w| w.n).collect::<Vec<_>>(), [1, 2], "back at its place in the row");
        assert_eq!(Store::new(&dir).shown(), store.shown(), "the file says the same");
        let (taken, first) = (store.remove(2).unwrap(), store.shown().unwrap()[0].clone());
        assert_eq!(store.add(&first.card, &first.home, &[]).unwrap(), 2);
        store.undo(taken).unwrap();
        assert_eq!(store.shown().unwrap().iter().map(|w| w.n).collect::<Vec<_>>(), [1, 3, 2], "no number twice");
        assert_eq!(shown(&saved_desk(&dir).unwrap().widgets[0]).unwrap().home, home([true, false], [16.0, 200.5]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn into_the_bar_and_back_it_keeps_its_size_and_its_place() {
        let dir = folder("bar");
        std::fs::write(dir.join("widgets.json"), json!({"version": 1, "widgets": [entry(1), entry(2)]}).to_string()).unwrap();
        let mut store = Store::new(&dir);
        let before = store.shown().unwrap();
        let back = store.to_bar(1).unwrap();
        let pins = store.pins().unwrap();
        assert_eq!((pins.len(), store.shown().unwrap()), (1, before[1..].to_vec()), "it is at one of the two, never at both");
        assert_eq!((&pins[0].card, &pins[0].home), (&before[0].card, &Some(before[0].home.clone())));
        assert_eq!(Store::new(&dir).pins().unwrap(), pins, "the file says the same");
        store.undo(back).unwrap();
        assert_eq!((store.shown().unwrap(), store.pins().unwrap()), (before.clone(), vec![]));

        store.to_bar(1).unwrap();
        let back = store.to_desk(1, &before[0].card, &before[0].home).unwrap();
        assert_eq!((store.shown().unwrap(), store.pins().unwrap()), (before.clone(), vec![]), "the other way");
        // Another one of its kind came into the bar before the way back.
        let card = Card::Heat(Tile::fresh(Size::SMALL, &Heat::default()));
        let n = store.pin(&card).unwrap();
        assert_eq!(store.pins().unwrap(), [Pin { n, card, home: None }], "one that never stood on the desktop");
        store.undo(back).unwrap();
        assert_eq!(store.pins().unwrap().iter().map(|p| p.n).collect::<Vec<_>>(), [1], "a kind is there only once");
        assert!(store.to_bar(9).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screen_gets_the_key_of_the_one_at_its_place() {
        let (one, two) = (screen([0, 0, 1920, 1080], 1.0), screen([-2560, 0, 0, 1440], 1.5));
        let known = [drift_engine::Screen { key: "b".into(), at: [-2560, 0, 2560, 1440] }, drift_engine::Screen { key: "a".into(), at: [0, 0, 1920, 1080] }];
        assert_eq!(keyed(&[one, two], &known).iter().map(|s| (s.0.as_str(), s.1.area)).collect::<Vec<_>>(), [("a", one.area), ("b", two.area)]);
        assert_eq!(keyed(&[one, two], &known[..1]).len(), 1, "the other one is not known yet");
    }

    #[test]
    fn only_one_widget_says_that_hwinfo_is_off() {
        let widget = |n: u64, size: &str, mode: &str| {
            let mut e = entry(n);
            (e["size"], e["values"]) = (size.into(), json!([{"k": "cpu", "m": mode}]));
            shown(&e).unwrap()
        };
        let all = [widget(1, "S", "t"), widget(2, "M", "b"), widget(3, "M", "t"), widget(4, "L", "u")];
        assert_eq!(teller(&all, &Heat::default()), Some(2), "the biggest that wants degrees, and the older of two");
        assert_eq!(teller(&all[3..], &Heat::default()), None);
        assert_eq!(teller(&all, &crate::heat::tests::invented([[Some(50), Some(5)]; 5])), None);
    }
}
