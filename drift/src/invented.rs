//! An invented computer for tests: two screens and an engine that only remembers what it should show. The real program uses it
//! in a test profile with DRIFT_NO_SCREEN, so that everything but the pictures can be tried without the screen.
use crate::{
    app::{lock::Hand, Walls, World},
    load,
    talk::Res,
};
use drift_engine::{Event, Facts, Screen, Show, Wall};
use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

#[derive(Default)]
pub struct Invented {
    pub screens: Mutex<Vec<Screen>>,
    /// Keys of screens that another app covers.
    pub covered: Mutex<HashSet<String>>,
    pub battery: Mutex<bool>,
    /// What the engine shows.
    pub walls: Mutex<Vec<Wall>>,
    /// The beginning of ids that cannot be played.
    pub broken: Mutex<HashSet<String>>,
    /// What the lock screen shows, and if it takes no other picture.
    pub lock: Mutex<(Vec<u8>, bool)>,
    /// Windows changes the lock screen by itself.
    pub turns: Mutex<bool>,
    /// Pages and files that were opened.
    pub opened: Mutex<Vec<String>>,
}

/// The smallest thing that says it is a JPG.
const PICTURE: &[u8] = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xFF\xD9";

/// The lock screen before Drift.
pub const OLD: &[u8] = b"\x89PNG the picture of the person";

impl Invented {
    pub fn new() -> Arc<Invented> {
        let screens = vec![Screen { key: "wide".into(), at: [0, 0, 2560, 1440] }, Screen { key: "tall".into(), at: [2560, -304, 1080, 1920] }];
        Arc::new(Invented { screens: Mutex::new(screens), lock: Mutex::new((OLD.into(), false)), ..Default::default() })
    }

    pub fn world(self: &Arc<Self>, commons: &str, quit: Box<dyn Fn() + Send + Sync>) -> World {
        let me = || self.clone();
        let (a, b, c, d, e, f, g, h) = (me(), me(), me(), me(), me(), me(), me(), me());
        World {
            screens: Box::new(move || a.screens.lock().unwrap().clone()),
            covered: Box::new(move |screens| screens.iter().map(|s| b.covered.lock().unwrap().contains(&s.key)).collect()),
            battery: Box::new(move || *c.battery.lock().unwrap()),
            start: Box::new(move |tell| Ok(d.clone().engine(tell))),
            still: Box::new(still),
            ridgeline: Box::new(|to, _, _, _| fs::write(to, PICTURE).map_err(|e| e.to_string())),
            lock: Hand {
                now: Box::new(move || Ok(f.lock.lock().unwrap().0.clone())),
                // Like the real one: it shows a copy of its own. Only a picture that was there before comes back the same.
                set: Box::new(move |file| {
                    let (there, refuses) = &mut *g.lock.lock().unwrap();
                    let new = fs::read(file).map_err(|e| e.to_string())?;
                    if !*refuses {
                        *there = if new == OLD { new } else { format!("copy of {}", file.display()).into() };
                    }
                    Ok(())
                }),
                turns: Box::new(move || *h.turns.lock().unwrap()),
            },
            open: Box::new(move |what| {
                e.opened.lock().unwrap().push(what.into());
                Ok(())
            }),
            quit,
            commons: commons.into(),
        }
    }

    fn engine(self: Arc<Self>, tell: Box<dyn Fn(Event) + Send>) -> Walls {
        let tell = Arc::new(Mutex::new(tell));
        Box::new(move |walls| {
            let old = std::mem::replace(&mut *self.walls.lock().unwrap(), walls.clone());
            let new = walls.into_iter().filter(|w| !old.iter().any(|o| o.screen.key == w.screen.key && o.show == w.show));
            let events: Vec<Event> = new.map(|w| self.play(w)).collect();
            let tell = tell.clone();
            // Like the real one: on another thread, a moment later.
            thread::spawn(move || events.into_iter().for_each(|e| tell.lock().unwrap()(e)));
        })
    }

    fn play(&self, wall: Wall) -> Event {
        let key = wall.screen.key;
        let (Show::Video(file) | Show::Still(file)) = wall.show else { return Event::Shows { key } };
        let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
        let bad = load::kind(&file).is_none() || self.broken.lock().unwrap().iter().any(|b| name.starts_with(b));
        if bad { Event::CannotShow { key, file, why: "invented".into() } } else { Event::Shows { key } }
    }
}

fn still(file: &Path, to: &Path, _longest: u32) -> Res<Facts> {
    let kind = load::kind(file).ok_or("no picture")?;
    fs::write(to, PICTURE).map_err(|e| e.to_string())?;
    Ok(Facts { width: 3840, height: 2160, seconds: if ["mp4", "webm", "mov"].contains(&kind) { 12.4 } else { 0.0 }, sharp: 3700 })
}
