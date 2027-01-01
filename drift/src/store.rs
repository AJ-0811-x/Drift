//! The library: what is saved on disk and what is synced.
use crate::old;
use serde::{Deserialize, Serialize};
pub use drift_common::now;
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::Path,
    thread::sleep,
    time::Duration,
};

pub const DEFAULT: &str = "ridgeline";
/// The endings of still pictures. Everything else in the library moves.
pub const PICTURES: [&str; 3] = ["jpg", "png", "webp"];
pub const VIDEOS: [&str; 3] = ["mp4", "webm", "mov"];

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub author: String,
    pub license: String,
    pub page: String,
    pub url: String,
    pub thumb: String,
    pub preview: String,
    pub ext: String,
    pub width: u32,
    pub height: u32,
    pub seconds: u32,
    pub updated: u64,
    pub removed: bool,
}

impl Item {
    /// Items can arrive from a synced file, and the id becomes a file name.
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() < 64
            && self.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && (self.still() || VIDEOS.contains(&self.ext.as_str()))
    }

    pub fn still(&self) -> bool {
        PICTURES.contains(&self.ext.as_str())
    }

    /// Made for a screen of this shape. The size of someone's own video is not known, so it always fits.
    pub fn fits(&self, tall: bool) -> bool {
        self.height == 0 || (self.height > self.width) == tall
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Played {
    pub id: String,
    pub at: u64,
}

/// One small thing on the wallpaper. What it shows is in notes.rs.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widget {
    pub kind: String,
    pub on: bool,
    /// The key of a screen, "main", or empty for every screen.
    pub screen: String,
    pub place: String,
    /// 1 to 3.
    pub size: u32,
    /// In percent.
    pub opacity: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widgets {
    /// All of them, from the menu of Drift's icon.
    pub hidden: bool,
    pub theme: String,
    pub list: Vec<Widget>,
}

impl Default for Widgets {
    /// Quiet: one small clock on the main screen, and nothing else.
    fn default() -> Self {
        let widget = |kind: &str| Widget { kind: kind.into(), on: kind == "clock", screen: "main".into(), place: "top-right".into(), size: 1, opacity: 90 };
        Widgets { hidden: false, theme: "light".into(), list: ["clock", "date", "stats"].map(widget).into() }
    }
}

impl Widgets {
    /// Only what this Drift knows: they come from the window, or from the file of another version.
    pub fn tidy(mut self) -> Widgets {
        let own = Widgets::default();
        if !["light", "dark", "backed"].contains(&self.theme.as_str()) {
            self.theme = own.theme;
        }
        let mine = std::mem::take(&mut self.list);
        self.list = own.list;
        for w in &mut self.list {
            let Some(mut found) = mine.iter().find(|m| m.kind == w.kind).cloned() else { continue };
            if !["top-left", "top-right", "bottom-left", "bottom-right"].contains(&found.place.as_str()) {
                found.place = w.place.clone();
            }
            (found.size, found.opacity) = (found.size.clamp(1, 3), found.opacity.clamp(20, 100));
            *w = found;
        }
        self
    }

    pub fn wants_numbers(&self) -> bool {
        !self.hidden && self.list.iter().any(|w| w.on && w.kind == "stats")
    }
}

/// A mistake in the widgets must not cost the library.
fn widgets_or_default<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Widgets, D::Error> {
    or_default(from).map(Widgets::tidy)
}

/// The same for the other small things.
fn or_default<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(from: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(from)?).unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// Videos.
    pub items: Vec<Item>,
    /// Still pictures. In a list of their own, because Drift 0.4.0 knows only videos. It throws this one out when it saves, see `old`.
    pub stills: Vec<Item>,
    pub history: Vec<Played>,
    pub current: String,
    pub current_at: u64,
    pub battery_pause: bool,
    pub battery_at: u64,
    /// This and the next one are only for going back to a Drift before 1.0. The taskbar is an app of its own now.
    pub taskbar: String,
    pub autohide: bool,
    // Everything below belongs to this computer and is never synced, see `shared`.
    /// Screen key -> its own wallpaper. The other screens show `current`.
    pub screens: BTreeMap<String, String>,
    /// Off: one wallpaper for the whole setup, and `screens` waits.
    pub per_screen: bool,
    #[serde(deserialize_with = "widgets_or_default")]
    pub widgets: Widgets,
    #[serde(deserialize_with = "or_default")]
    pub lock: crate::app::lock::Lock,
    /// Screen key -> what it showed before, the newest first. Removing a wallpaper goes back to it.
    #[serde(deserialize_with = "or_default")]
    pub past: BTreeMap<String, Vec<String>>,
    /// Removed here, and when. The file is deleted a minute later.
    #[serde(deserialize_with = "or_default")]
    pub bin: Vec<Played>,
}

/// What a removal changed, so that it can be undone.
#[derive(Clone, Debug)]
pub struct Removed {
    pub id: String,
    /// When the item was changed last before that. The window sorts by it.
    updated: u64,
    /// The screens that got something else, and what. False: until then they had shown what all share.
    screens: Vec<(String, String, bool)>,
    /// What all screens got instead.
    current: Option<String>,
}

impl Removed {
    pub fn same(&self, other: &Removed) -> bool {
        (&self.id, self.updated) == (&other.id, other.updated)
    }
}

impl Default for Library {
    fn default() -> Self {
        Library {
            items: vec![],
            stills: vec![],
            history: vec![],
            current: DEFAULT.into(),
            current_at: 0,
            battery_pause: true,
            battery_at: 0,
            taskbar: "standard".into(),
            autohide: false,
            screens: BTreeMap::new(),
            per_screen: false,
            widgets: Widgets::default(),
            lock: Default::default(),
            past: BTreeMap::new(),
            bin: vec![],
        }
    }
}

impl Library {
    /// An error means that a library is there but cannot be read. Then nothing may be saved, or it would be gone.
    pub fn load(path: &Path) -> Result<Library, String> {
        let mut text = fs::read(path);
        for _ in 0..10 {
            // Something else can hold the file for a moment, like a virus scanner after the start of Windows.
            if text.as_ref().map_or_else(|e| e.kind() == ErrorKind::NotFound, |_| true) {
                break;
            }
            sleep(Duration::from_millis(300));
            text = fs::read(path);
        }
        let text = match text {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Library::default()),
            Err(e) => return Err(format!("Drift can't read its library. Restart the computer, then open Drift again. ({e})")),
        };
        match serde_json::from_slice(&text) {
            Ok(mut lib) => {
                if old::before_1_0(&text) {
                    old::bring_back(&mut lib, path);
                }
                Ok(lib)
            }
            Err(_) => {
                // Keep a damaged file so nothing is lost for good, and never replace one that was kept before.
                let name = |n: u32| path.with_extension(if n == 1 { "damaged.json".into() } else { format!("damaged-{n}.json") });
                let free = (1..).map(name).find(|p| !p.exists()).unwrap_or_else(|| name(1));
                fs::rename(path, free).map_err(|e| format!("Drift's library is damaged and could not be put aside. ({e})"))?;
                Ok(Library::default())
            }
        }
    }

    /// Into a second file first, so there is never half a library when the computer goes off in between.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = path.with_extension("tmp");
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let write = || -> std::io::Result<()> {
            keep_the_old_one(path)?;
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&text)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, path)?;
            old::keep(path);
            Ok(())
        };
        let mut done = write();
        for _ in 0..10 {
            // Another program holds the file for a moment, like a backup or a virus check: no access, in use, locked.
            if !done.as_ref().is_err_and(|e| matches!(e.raw_os_error(), Some(5 | 32 | 33))) {
                break;
            }
            sleep(Duration::from_millis(100));
            done = write();
        }
        done.map_err(|e| format!("The library could not be saved. Check that the disk has free space. ({e})"))
    }

    /// What other computers may get: not the screens and widgets of this one.
    pub fn shared(&self) -> Library {
        let own = Library::default();
        Library { screens: own.screens, per_screen: own.per_screen, widgets: own.widgets, lock: own.lock, past: own.past, bin: own.bin, ..self.clone() }
    }

    /// Videos and pictures, without the removed ones.
    pub fn all(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().chain(&self.stills).filter(|i| !i.removed)
    }

    pub fn get(&self, id: &str) -> Option<&Item> {
        self.all().find(|i| i.id == id)
    }

    /// Also when it is removed.
    pub fn find(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().chain(&mut self.stills).find(|i| i.id == id)
    }

    pub fn put(&mut self, mut item: Item) {
        item.updated = now();
        item.removed = false;
        self.bin.retain(|b| b.id != item.id);
        self.items.retain(|i| i.id != item.id);
        self.stills.retain(|i| i.id != item.id);
        if item.still() { &mut self.stills } else { &mut self.items }.insert(0, item);
    }

    fn remember(&mut self, id: &str) {
        self.history.insert(0, Played { id: id.into(), at: now() });
        self.history.truncate(200);
    }

    fn share(&mut self, id: &str) {
        self.current = id.into();
        self.current_at = now();
    }

    /// On every screen.
    pub fn play(&mut self, id: &str) {
        self.screens.clear();
        self.share(id);
        self.remember(id);
    }

    /// On one screen. The others keep what they show.
    pub fn play_on(&mut self, screen: &str, id: &str) {
        if !self.per_screen {
            self.screens.clear(); // from the last time each screen had its own
            self.per_screen = true;
        }
        self.screens.insert(screen.into(), id.into());
        self.remember(id);
    }

    /// What a screen shows: its own wallpaper, else the shared one, else the default.
    pub fn shown(&self, screen: &str, here: impl Fn(&str) -> bool) -> &str {
        let own = self.screens.get(screen).filter(|_| self.per_screen).map(String::as_str);
        own.into_iter().chain([self.current.as_str()]).find(|id| *id == DEFAULT || here(id)).unwrap_or(DEFAULT)
    }

    /// Notes what a screen showed before a change.
    pub fn was_on(&mut self, screen: &str, id: &str) {
        let past = self.past.entry(screen.into()).or_default();
        past.retain(|p| p != id);
        past.insert(0, id.into());
        past.truncate(20);
    }

    /// What this screen goes back to without `id`: the newest it showed before that is still here.
    fn before(&self, screen: &str, id: &str, here: impl Fn(&str) -> bool, fits: impl Fn(&str) -> bool) -> String {
        let good = |p: &&str| *p != id && (*p == DEFAULT || here(p));
        let past = self.past.get(screen).into_iter().flatten().map(String::as_str).find(|p| good(p));
        // A library from before 1.0 has no past for each screen, only the common history.
        let older = || self.history.iter().map(|h| h.id.as_str()).filter(|h| fits(h)).find(|h| good(h));
        past.or_else(|| if self.past.contains_key(screen) { None } else { older() }).unwrap_or(DEFAULT).into()
    }

    /// Takes it out of the library. Every screen that shows it goes back to what it showed before.
    /// `screens`: the connected ones and if they are upright, the main one first.
    pub fn remove(&mut self, id: &str, screens: &[(String, bool)], here: impl Fn(&str) -> bool) -> Option<Removed> {
        let updated = self.get(id)?.updated;
        let sizes: Vec<Item> = self.all().cloned().collect();
        let tall = |key: &str| screens.iter().find(|s| s.0 == key).map(|s| s.1);
        let instead = |lib: &Library, key: &str| {
            let fits = |h: &str| h == DEFAULT || tall(key).is_none_or(|t| sizes.iter().any(|i| i.id == h && i.fits(t)));
            lib.before(key, id, &here, fits)
        };
        let mut own: Vec<(String, String, bool)> = self.screens.iter().filter(|(_, own)| *own == id).map(|(key, _)| (key.clone(), instead(self, key), true)).collect();
        let current = (self.current == id).then(|| {
            // The main screen decides what all share from now on. A screen that showed something else before gets that for itself.
            let shares: Vec<&String> = screens.iter().map(|s| &s.0).filter(|key| !self.per_screen || !self.screens.contains_key(*key)).collect();
            let new = shares.first().copied().or(screens.first().map(|s| &s.0)).map_or(DEFAULT.into(), |key| instead(self, key));
            own.extend(shares.iter().skip(1).map(|key| (key.to_string(), instead(self, key), false)).filter(|(_, own, _)| *own != new));
            new
        });
        if !self.per_screen && own.iter().any(|o| !o.2) {
            self.screens.clear(); // from the last time each screen had its own
            self.per_screen = true;
        }
        for (key, new, _) in &own {
            self.screens.insert(key.clone(), new.clone());
        }
        if let Some(new) = &current {
            self.share(new);
        }
        if let Some(item) = self.find(id) {
            (item.removed, item.updated) = (true, now());
        }
        self.bin.push(Played { id: id.into(), at: now() });
        Some(Removed { id: id.into(), updated, screens: own, current })
    }

    /// Only its screens went back, and it stays in the library: it could not be played just now.
    pub fn keep_out(&mut self, gone: &Removed) {
        self.bin.retain(|b| b.id != gone.id);
        if let Some(item) = self.find(&gone.id) {
            (item.removed, item.updated) = (false, gone.updated);
        }
    }

    /// Brings it back, also on its screens when they still show what they got instead. False when its file is deleted already.
    /// `synced`: other computers can know about the removal, so this must be the newer change.
    pub fn restore(&mut self, gone: &Removed, synced: bool) -> bool {
        if !self.bin.iter().any(|b| b.id == gone.id) {
            return false;
        }
        self.bin.retain(|b| b.id != gone.id);
        let Some(item) = self.find(&gone.id) else { return false };
        (item.removed, item.updated) = (false, if synced { now() } else { gone.updated });
        let shared = gone.current.as_ref() == Some(&self.current);
        for (key, new, had) in &gone.screens {
            if self.screens.get(key) != Some(new) {
                continue; // it shows something else by now
            }
            if *had || !shared {
                self.screens.insert(key.clone(), gone.id.clone());
            } else {
                self.screens.remove(key);
            }
        }
        if shared {
            self.share(&gone.id);
        }
        true
    }

    /// The newest change of each item wins, so two devices never erase each other.
    pub fn merge(&mut self, other: Library) {
        for (mine, theirs, still) in [(&mut self.items, other.items, false), (&mut self.stills, other.stills, true)] {
            for item in theirs.into_iter().filter(|i| i.valid() && i.still() == still) {
                match mine.iter_mut().find(|i| i.id == item.id) {
                    Some(own) if item.updated > own.updated => {
                        if item.removed && !own.removed {
                            self.bin.push(Played { id: item.id.clone(), at: now() }); // its file is on this computer too
                        }
                        *own = item;
                    }
                    Some(_) => {}
                    None => mine.push(item),
                }
            }
            mine.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.id.cmp(&b.id)));
        }
        self.history.extend(other.history);
        self.history.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));
        self.history.dedup();
        self.history.truncate(200);
        if other.current_at > self.current_at {
            self.current = other.current;
            self.current_at = other.current_at;
        }
        if other.battery_at > self.battery_at {
            self.battery_pause = other.battery_pause;
            self.battery_at = other.battery_at;
        }
    }
}

/// Before the first save by this version: the library as the Drift before 1.0 left it.
fn keep_the_old_one(path: &Path) -> std::io::Result<()> {
    let copy = path.with_file_name("library.before-1.0.json");
    if copy.exists() || !path.exists() {
        return Ok(());
    }
    if old::before_1_0(&fs::read(path)?) {
        let tmp = copy.with_extension("part");
        fs::copy(path, &tmp)?;
        fs::rename(tmp, copy)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, updated: u64, removed: bool) -> Item {
        Item { id: id.into(), ext: "mp4".into(), updated, removed, ..Default::default() }
    }

    #[test]
    fn merge_keeps_both_sides_and_the_newest_change() {
        let mut a = Library { items: vec![item("a", 5, false), item("both", 1, false)], ..Default::default() };
        let mut b = Library { items: vec![item("b", 3, false), item("both", 9, true)], ..Default::default() };
        a.history = vec![Played { id: "a".into(), at: 5 }];
        b.history = vec![Played { id: "b".into(), at: 7 }, Played { id: "a".into(), at: 5 }];
        b.current = "b".into();
        b.current_at = 7;
        let (mut ab, mut ba) = (a.clone(), b.clone());
        ab.merge(b);
        ba.merge(a);
        assert_eq!(ab.shared(), ba.shared(), "both devices end the same");
        assert_eq!((ab.bin.len(), ba.bin.len()), (1, 0), "only one of them still has the file");
        assert!(ab.get("a").is_some() && ab.get("b").is_some());
        assert!(ab.get("both").is_none(), "the later removal wins");
        assert_eq!(ab.current, "b");
        assert_eq!(ab.history.len(), 2);
    }

    #[test]
    fn a_synced_id_cannot_leave_the_video_folder() {
        for id in ["../evil", "a/b", "a\\b", "c:x", ""] {
            assert!(!item(id, 1, false).valid(), "{id}");
        }
        let mut bad = item("fine", 1, false);
        bad.ext = "exe".into();
        assert!(!bad.valid());
        let mut lib = Library::default();
        lib.merge(Library { items: vec![item("../evil", 1, false)], ..Default::default() });
        assert!(lib.items.is_empty());
    }

    /// A library with these wallpapers, all of them on this computer.
    fn with(ids: &[&str]) -> Library {
        let mut lib = Library::default();
        for id in ids {
            let ext = if id.starts_with("still") { "jpg" } else { "mp4" };
            lib.put(Item { id: id.to_string(), ext: ext.into(), ..Default::default() });
        }
        lib
    }

    fn two() -> [(String, bool); 2] {
        [("left".into(), false), ("right".into(), true)]
    }

    /// As the app does it: notes what each screen showed before.
    fn change(lib: &mut Library, edit: impl FnOnce(&mut Library)) {
        let old = lib.clone();
        edit(lib);
        for (key, _) in two() {
            let was = old.shown(&key, |id| old.get(id).is_some());
            if was != lib.shown(&key, |id| lib.get(id).is_some()) {
                lib.was_on(&key, was);
            }
        }
    }

    fn take_out(lib: &mut Library, id: &str) -> Option<Removed> {
        let here: Vec<String> = lib.all().map(|i| i.id.clone()).collect();
        let mut gone = None;
        change(lib, |lib| gone = lib.remove(id, &two(), |x| here.iter().any(|h| h == x)));
        gone
    }

    fn on(lib: &Library) -> (&str, &str) {
        let here = |id: &str| lib.get(id).is_some();
        (lib.shown("left", here), lib.shown("right", here))
    }

    #[test]
    fn removing_goes_back_to_what_each_screen_showed_before_and_undo_brings_all_of_it_back() {
        let mut lib = with(&["a", "b", "still-c"]);
        change(&mut lib, |l| l.play("a"));
        change(&mut lib, |l| l.play_on("right", "b"));
        change(&mut lib, |l| l.play_on("left", "still-c"));
        change(&mut lib, |l| l.play_on("right", "still-c"));
        assert_eq!(on(&lib), ("still-c", "still-c"), "on both screens");
        let history = lib.history.clone();
        let gone = take_out(&mut lib, "still-c").unwrap();
        assert_eq!(on(&lib), ("a", "b"), "each goes back to its own");
        assert!(lib.get("still-c").is_none() && lib.stills[0].removed, "gone, and other computers will hear of it");
        assert!(take_out(&mut lib, "still-c").is_none(), "twice quickly is no second removal");
        assert!(lib.restore(&gone, true));
        assert_eq!(on(&lib), ("still-c", "still-c"));
        assert_eq!((lib.history, lib.bin.len()), (history, 0), "its place in the history is the old one");
    }

    #[test]
    fn removing_all_of_them_one_after_another_ends_with_the_default() {
        let mut lib = with(&["a", "b", "c"]);
        for id in ["a", "b", "c"] {
            change(&mut lib, |l| l.play(id));
        }
        for (id, left) in [("c", "b"), ("b", "a"), ("a", DEFAULT)] {
            take_out(&mut lib, id).unwrap();
            assert_eq!(on(&lib), (left, left));
        }
        assert_eq!((lib.current.as_str(), lib.all().count(), lib.bin.len()), (DEFAULT, 0, 3));
    }

    #[test]
    fn a_library_from_before_1_0_goes_back_by_its_history_and_the_shape_of_the_screen() {
        let mut lib = with(&["wide", "tall", "now"]);
        for (id, w, h) in [("wide", 3840, 2160), ("tall", 2160, 3840), ("now", 3840, 2160)] {
            let item = lib.find(id).unwrap();
            (item.width, item.height) = (w, h);
        }
        for id in ["wide", "tall", "now"] {
            lib.play(id);
        }
        lib.play_on("right", "now");
        assert!(lib.past.is_empty());
        take_out(&mut lib, "now").unwrap();
        assert_eq!(on(&lib), ("wide", "tall"));
    }

    #[test]
    fn undo_leaves_a_screen_alone_that_shows_something_else_by_now() {
        let mut lib = with(&["a", "b"]);
        lib.per_screen = true;
        change(&mut lib, |l| l.play_on("left", "a"));
        change(&mut lib, |l| l.play_on("right", "a"));
        let gone = take_out(&mut lib, "a").unwrap();
        assert_eq!(on(&lib), (DEFAULT, DEFAULT), "it was the only one");
        change(&mut lib, |l| l.play_on("right", "b"));
        assert!(lib.restore(&gone, false));
        assert_eq!(on(&lib), ("a", "b"));
        let gone = take_out(&mut lib, "b").unwrap();
        lib.bin.clear();
        assert!(!lib.restore(&gone, false) && lib.get("b").is_none(), "its file is deleted");
    }

    #[test]
    fn a_removed_wallpaper_that_is_added_again_keeps_its_file() {
        let mut lib = with(&["a"]);
        take_out(&mut lib, "a").unwrap();
        lib.put(item("a", 0, false));
        assert!(lib.bin.is_empty() && lib.items.len() == 1);
    }

    #[test]
    fn each_screen_keeps_its_own_wallpaper() {
        let mut lib = with(&["a", "b", "c"]);
        lib.screens.insert("left".into(), "c".into()); // waits from an older Drift, where one wallpaper for all was switched on
        lib.play("a");
        lib.play_on("left", "b");
        assert_eq!(on(&lib), ("b", "a"));
        lib.play_on("right", "c");
        assert_eq!(on(&lib), ("b", "c"));
        assert_eq!(lib.shown("right", |_| false), DEFAULT, "a missing file shows the default");
        lib.play("c");
        assert!(lib.screens.is_empty() && on(&lib) == ("c", "c"), "all screens means all");
        lib.per_screen = false;
        lib.screens.insert("left".into(), "a".into());
        lib.play_on("right", "b");
        assert_eq!(on(&lib), ("c", "b"), "what waited does not come back");
    }

    #[test]
    fn stills_have_their_own_list_and_nothing_of_this_computer_is_shared() {
        let mut lib = with(&["a", "still-b"]);
        assert_eq!((lib.items.len(), lib.stills.len()), (1, 1));
        lib.play_on("left", "a");
        lib.was_on("left", "still-b");
        lib.bin.push(Played { id: "x".into(), at: 1 });
        lib.widgets.hidden = true;
        lib.lock.on = true;
        let shared = lib.shared();
        assert!(shared.screens.is_empty() && shared.past.is_empty() && shared.bin.is_empty() && !shared.per_screen && !shared.widgets.hidden && !shared.lock.on);
        let mut other = Library::default();
        other.merge(shared);
        assert!(other.get("still-b").is_some() && other.get("a").is_some());
        let mut mixed = with(&["still-c"]);
        mixed.items = std::mem::take(&mut mixed.stills); // a picture among the videos: not from a Drift
        other.merge(mixed);
        assert!(other.get("still-c").is_none());
    }

    /// A folder of its own for one test.
    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("drift-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_library_from_before_1_0_is_kept_once_and_a_damaged_one_is_never_overwritten() {
        let dir = folder("keep");
        let (file, copy) = (dir.join("library.json"), dir.join("library.before-1.0.json"));
        with(&["new"]).save(&file).unwrap();
        with(&["new"]).save(&file).unwrap();
        assert!(!copy.exists(), "a new library has nothing old");
        let old = r#"{"items":[{"id":"a","ext":"mp4"}],"current":"a","taskbar":"dock"}"#;
        fs::write(&file, old).unwrap();
        let mut lib = Library::load(&file).unwrap();
        lib.put(item("b", 0, false));
        lib.save(&file).unwrap();
        lib.save(&file).unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), old);
        assert_eq!(Library::load(&file).unwrap(), lib);
        assert_eq!((lib.taskbar.as_str(), lib.items.len()), ("dock", 2));
        for _ in 0..2 {
            fs::write(&file, "half a li").unwrap();
            assert_eq!(Library::load(&file).unwrap(), Library::default());
            Library::default().save(&file).unwrap();
        }
        for name in ["library.damaged.json", "library.damaged-2.json"] {
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), "half a li", "{name}");
        }
        // There, but not readable: that is not an empty library.
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(Library::load(&file).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn widgets_start_quiet_and_a_mistake_in_them_never_costs_the_library() {
        let read = |text: &str| serde_json::from_str::<Library>(text).unwrap();
        let old = read(r#"{"current":"a"}"#);
        assert_eq!(old.widgets.list.iter().filter(|w| w.on).map(|w| (w.kind.as_str(), w.size)).collect::<Vec<_>>(), [("clock", 1)]);
        for text in [r#"{"current":"a","widgets":7,"past":[1],"bin":{}}"#, r#"{"current":"a","widgets":{"list":[{"kind":3}]}}"#] {
            assert!(read(text).current == "a" && read(text).widgets == Widgets::default(), "{text}");
        }
        let odd = read(r#"{"widgets":{"theme":"pink","list":[{"kind":"evil","on":true},{"kind":"date","on":true,"size":9,"opacity":1,"place":"middle"}]}}"#).widgets;
        let date = &odd.list[1];
        assert_eq!((odd.theme.as_str(), odd.list.len(), date.on, date.size, date.opacity, date.place.as_str()), ("light", 3, true, 3, 20, "top-right"));
        assert_eq!(serde_json::from_value::<Library>(serde_json::to_value(&old).unwrap()).unwrap(), old, "saved and read again");
    }

    #[test]
    fn screens_stay_on_this_computer_and_old_libraries_load() {
        let mut lib = Library::default();
        lib.play_on("mine", "a");
        lib.merge(Library { screens: [("theirs".to_string(), "b".to_string())].into(), ..Default::default() });
        assert_eq!(lib.screens.keys().collect::<Vec<_>>(), ["mine"]);
        let old: Library = serde_json::from_str(r#"{"current":"a","taskbar":"dock"}"#).unwrap();
        assert!(old.screens.is_empty() && old.current == "a" && old.taskbar == "dock" && !old.autohide);
    }
}
