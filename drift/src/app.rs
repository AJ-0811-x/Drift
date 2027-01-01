//! What the background program knows and does. Questions of the window come in through `ask`, and once a second `watch` looks at the screens.
//! Everything outside of it (screens, engine, browser) comes in as a `World`, so that the tests can have one of their own.
pub mod lock;

use crate::{
    feeds::{Source, SLOTS},
    google::{self, Account, Client, Urls},
    load::{self, CANCELLED},
    names,
    notes::{self, Texts},
    pipe::Link,
    search,
    stats::Stats,
    store::{now, Item, Library, Removed, DEFAULT},
    talk::{Ask, Card, Monitor, Place, Question, Res, Tell, View},
};
use drift_common::changes::{self, Changes};
use drift_engine::{Event, Facts, Screen, Show, Wall};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

/// So long the file of a removed wallpaper stays, for Undo.
const UNDO: u64 = 60_000;
/// Downloads at the same time.
const LOADS: usize = 2;
/// Slow questions at the same time, like searches.
const SLOW: usize = 24;
/// So long an answer waits for the first picture on the screen.
const FIRST: Duration = Duration::from_secs(8);
/// A file that could not be played gets another chance after this time: the graphics driver can have had a bad moment.
const AGAIN: Duration = Duration::from_secs(600);
/// So often the disk is asked if all files are still there, when nothing has changed.
const LOOK: Duration = Duration::from_secs(30);
/// A wallpaper that has played for so long does no harm.
/// shortcut: one that crashes later than this is not noticed, but until then the person can choose another one.
const HARMLESS: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 10 });
/// The longer side of a small picture. The cards are up to 330 wide at 150 %, and the opened picture starts with it.
const SMALL: u32 = 960;

/// Gives the screens their wallpapers. The engine ends when this is dropped, and then the normal wallpaper of Windows is back.
pub type Walls = Box<dyn Fn(Vec<Wall>)>;

pub struct World {
    pub screens: Box<dyn Fn() -> Vec<Screen> + Send + Sync>,
    pub covered: Box<dyn Fn(&[Screen]) -> Vec<bool> + Send + Sync>,
    /// The computer runs on its battery.
    pub battery: Box<dyn Fn() -> bool + Send + Sync>,
    pub start: Box<dyn Fn(Box<dyn Fn(Event) + Send>) -> Res<Walls> + Send + Sync>,
    pub still: Box<dyn Fn(&Path, &Path, u32) -> Res<Facts> + Send + Sync>,
    pub ridgeline: Box<dyn Fn(&Path, u32, u32, f32) -> Res<()> + Send + Sync>,
    pub lock: lock::Hand,
    /// Opens a page in the browser, or a file.
    pub open: Box<dyn Fn(&str) -> Res<()> + Send + Sync>,
    /// Ends the program, a moment later.
    pub quit: Box<dyn Fn() + Send + Sync>,
    /// The address of Wikimedia Commons.
    pub commons: String,
}

/// The library and what belongs to it.
struct Shelf {
    lib: Library,
    /// What was removed since the start, the newest last.
    undo: Vec<Removed>,
    /// Why the library cannot be read. Then nothing may be saved, or it would be gone.
    broken: Option<String>,
}

/// One download. Everybody who wants the same file waits for the same one.
#[derive(Default)]
struct Job {
    stop: AtomicBool,
    end: Mutex<Option<Res<()>>>,
}

/// A film can make the codec of Windows crash, and Drift with it. That must not happen at every start, so what is new on a screen stands in
/// this file until it has played for a while. When two starts in a row find it there, those wallpapers are left out.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Trial {
    new: Vec<String>,
    /// So many starts have found it.
    found: u32,
    /// Left out until the person chooses them again.
    out: Vec<String>,
    /// A decoder has them now, for their small pictures.
    drawing: Vec<String>,
    /// Drift ended while a decoder had them. They get no small picture until the person chooses them.
    blank: Vec<String>,
    /// Drift ends the normal way, so nothing is noted any more.
    #[serde(skip)]
    over: bool,
}

/// What the engine has said.
#[derive(Default)]
struct Seen {
    /// It knows the wishes up to this one.
    version: usize,
    /// These screens show what they should.
    shows: HashSet<String>,
    /// Files that cannot be played, and since when. None: they ended Drift, so time does not make them better.
    bad: HashMap<PathBuf, Option<Instant>>,
}

/// The small picture of a file.
#[derive(Clone, Default)]
struct Small {
    /// None: it could not be made.
    file: Option<PathBuf>,
    sharp: u32,
}

pub struct App {
    pub dir: PathBuf,
    world: World,
    changes: Changes,
    /// The name of Drift in Windows' password store.
    keys: String,
    shelf: Mutex<Shelf>,
    screens: Mutex<Vec<Screen>>,
    /// The screens that nobody can see now, or all of them on battery.
    resting: Mutex<HashSet<String>>,
    paused: AtomicBool,
    sources: Mutex<Vec<Source>>,
    /// Addresses that the sources have listed since the start. Only these may be downloaded from any website.
    offered: Mutex<HashSet<String>>,
    account: Mutex<Option<Account>>,
    sync_error: Mutex<String>,
    syncing: Mutex<()>,
    unsynced: AtomicBool,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    loads: Mutex<usize>,
    loaded: Condvar,
    /// The number of the last wish, and which wish each screen had last.
    wishes: Mutex<(u64, HashMap<String, u64>)>,
    /// Goes up with every change that can be seen on a screen.
    version: AtomicUsize,
    seen: Mutex<Seen>,
    trial: Mutex<Trial>,
    /// What the next window has to say first.
    hint: Mutex<Option<String>>,
    news: Condvar,
    small: Mutex<HashMap<String, Small>>,
    drawing: AtomicBool,
    /// One change of the lock screen at a time. It takes seconds.
    locking: Mutex<()>,
    lock_busy: AtomicBool,
    lock_problem: Mutex<Option<lock::Problem>>,
    links: Mutex<Vec<Arc<Link>>>,
    /// A window has gone.
    gone: Condvar,
    slow: AtomicUsize,
    nudged: Mutex<bool>,
    nudge: Condvar,
    leaving: AtomicBool,
    /// The person wants the library gone too, as the last thing.
    wipe: AtomicBool,
}

fn secret(service: &str, name: &str) -> Res<keyring::Entry> {
    keyring::Entry::new(service, name).map_err(|e| e.to_string())
}

fn save_secret(service: &str, name: &str, value: Option<&str>) -> Res<()> {
    let entry = secret(service, name)?;
    match value {
        Some(v) => entry.set_password(v).map_err(|e| format!("Windows' password store did not take the key. ({e})")),
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Windows' password store did not let go of the key. ({e})")),
        },
    }
}

/// The names of the keys that are in Windows' password store. Drift once had a source "pexels": its key is never used, but can still be deleted.
pub fn saved_keys(service: &str) -> Vec<&'static str> {
    SLOTS.iter().copied().chain(["google", "pexels"]).filter(|name| secret(service, name).is_ok_and(|e| e.get_password().is_ok())).collect()
}

/// Also the file of the person's own Google client, which is half of a key.
pub fn forget_keys(service: &str, dir: &Path) -> Res<()> {
    let _ = fs::remove_file(dir.join("google-client.json"));
    saved_keys(service).into_iter().try_for_each(|name| save_secret(service, name, None))
}

/// For finding faults: what the engine could not do, and when. Only ids of wallpapers, nothing about the person.
pub fn log(dir: &Path, text: &str) {
    let file = dir.join("drift.log");
    if fs::metadata(&file).is_ok_and(|m| m.len() > 200_000) {
        let _ = fs::rename(&file, dir.join("drift.old.log"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let (clock, date) = notes::time_and_date();
        let _ = writeln!(f, "{date} {clock}  {text}");
    }
}

/// An id that Drift makes: one of its starts, and then a number. Only such files are its own.
pub fn made_here(id: &str) -> bool {
    ["commons", "pixabay", "pexels", "pexels-photo", "own", "file", "ridgeline"].iter().any(|start| {
        let number = id.strip_prefix(start).and_then(|rest| rest.strip_prefix('-'));
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

/// Named by Drift itself: `<id>.part` or `<id>.<number>.part`. The folder can be a link to one where a browser puts its downloads.
fn half_of_drift(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
    match name.split('.').collect::<Vec<_>>()[..] {
        [id, "part"] => made_here(id),
        [id, number, "part"] => made_here(id) && number.parse::<u32>().is_ok(),
        _ => false,
    }
}

/// A file that changed gets a new small picture.
fn mark(file: &Path) -> Option<String> {
    let about = fs::metadata(file).ok()?;
    Some(format!("{:x}-{:x}", about.len(), about.modified().ok()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()))
}

impl App {
    pub fn new(dir: PathBuf, world: World, changes: Changes, keys: String) -> Res<Arc<App>> {
        for name in ["videos", "pictures", "stills"] {
            let dir = dir.join(name);
            fs::create_dir_all(&dir).map_err(|e| format!("Drift can't use its folder {}. ({e})", dir.display()))?;
            // Left behind by a Drift that ended in the middle of a download.
            let half = fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| half_of_drift(f));
            half.for_each(|f| drop(fs::remove_file(f)));
        }
        let (lib, broken) = match Library::load(&dir.join("library.json")) {
            Ok(lib) => (lib, None),
            Err(why) => (Library::default(), Some(why)),
        };
        let read = |name: &str| secret(&keys, name).ok()?.get_password().ok();
        let app = App {
            sources: Mutex::new(SLOTS.iter().filter_map(|id| Source::restore(id, &read(id)?)).collect()),
            account: Mutex::new(read("google").and_then(|t| serde_json::from_str(&t).ok())),
            shelf: Mutex::new(Shelf { lib, undo: vec![], broken }),
            screens: Mutex::new((world.screens)()),
            unsynced: true.into(),
            dir,
            world,
            changes,
            keys,
            resting: Default::default(),
            paused: Default::default(),
            offered: Default::default(),
            sync_error: Default::default(),
            syncing: Default::default(),
            jobs: Default::default(),
            loads: Default::default(),
            loaded: Default::default(),
            wishes: Default::default(),
            version: Default::default(),
            seen: Default::default(),
            trial: Default::default(),
            hint: Default::default(),
            news: Default::default(),
            small: Default::default(),
            drawing: Default::default(),
            locking: Default::default(),
            lock_busy: Default::default(),
            lock_problem: Default::default(),
            links: Default::default(),
            gone: Default::default(),
            slow: Default::default(),
            nudged: Default::default(),
            nudge: Default::default(),
            leaving: Default::default(),
            wipe: Default::default(),
        };
        app.known_pictures();
        app.last_time();
        Ok(Arc::new(app))
    }

    fn trial_file(&self) -> PathBuf {
        self.dir.join("starting.json")
    }

    /// Did the last Drift end while a wallpaper was new?
    fn last_time(&self) {
        let mut trial: Trial = fs::read(self.trial_file()).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let shelf = self.shelf.lock().unwrap();
        let lib = &shelf.lib;
        if !trial.new.is_empty() {
            trial.found += 1;
        }
        // Once can be a power cut.
        if trial.found >= 2 {
            let names: Vec<String> = trial.new.iter().filter_map(|id| Some(format!("\u{201c}{}\u{201d}", names::name(lib.get(id)?)))).collect();
            log(&self.dir, &format!("Left out, Drift ended twice with it: {}", trial.new.join(", ")));
            if !names.is_empty() {
                let was = if names.len() == 1 { "was" } else { "were" };
                *self.hint.lock().unwrap() = Some(format!("Drift closed twice while {} {was} starting. Ridgeline is on instead. You can choose another wallpaper.", names.join(" and ")));
            }
            trial.out.append(&mut trial.new);
            trial.found = 0;
        }
        // Here once is enough: all that is lost is the picture on a card.
        if !trial.drawing.is_empty() {
            log(&self.dir, &format!("No small picture, Drift ended while it was made: {}", trial.drawing.join(", ")));
        }
        if shelf.broken.is_none() {
            // A file of one's own that was just taken in is in no library yet. Nobody could see it or delete it.
            let lost = |f: &PathBuf| trial.drawing.iter().any(|id| lib.get(id).is_none() && f.file_stem().is_some_and(|name| name == id.as_str()));
            self.files().iter().filter(|f| lost(f)).for_each(|f| drop(fs::remove_file(f)));
        }
        trial.blank.append(&mut trial.drawing);
        trial.blank.retain(|id| shelf.broken.is_some() || lib.get(id).is_some());
        for id in &trial.blank {
            self.small.lock().unwrap().entry(id.clone()).or_default();
        }
        let out = trial.out.iter().filter_map(|id| Some((self.file(lib.get(id)?)?, None)));
        self.seen.lock().unwrap().bad.extend(out);
        self.keep_trial(&trial);
        *self.trial.lock().unwrap() = trial;
    }

    fn keep_trial(&self, trial: &Trial) {
        if trial.over {
            return;
        }
        let file = self.trial_file();
        let _ = if [&trial.new, &trial.out, &trial.drawing, &trial.blank].iter().all(|ids| ids.is_empty()) { fs::remove_file(file) } else { serde_json::to_vec(trial).map_err(Into::into).and_then(|t| fs::write(file, t)) };
    }

    /// A decoder gets this file for its small picture, or is done with it.
    fn draws(&self, id: &str, now: bool) {
        let mut trial = self.trial.lock().unwrap();
        trial.drawing.retain(|d| d != id);
        trial.drawing.extend(now.then(|| id.into()));
        self.keep_trial(&trial);
    }

    /// Drift ends the normal way, or Windows does. Whatever happens from now on is no crash.
    pub fn no_crash(&self) {
        let mut trial = self.trial.lock().unwrap();
        (trial.new, trial.drawing, trial.found) = (vec![], vec![], 0);
        self.keep_trial(&trial);
        trial.over = true;
    }

    /// These files are new on a screen now. None: all of them have played for a while.
    fn try_out(&self, files: &[(PathBuf, bool)]) {
        let mut trial = self.trial.lock().unwrap();
        let mut new: Vec<String> = files.iter().filter_map(|(f, _)| Some(f.file_stem()?.to_string_lossy().into())).collect();
        new.dedup();
        if trial.found > 0 && new.iter().any(|id| trial.new.contains(id)) {
            new.retain(|id| trial.new.contains(id)); // the others were not there when Drift ended
        } else {
            trial.found = 0;
        }
        if trial.new != new {
            trial.new = new;
            self.keep_trial(&trial);
        }
    }

    // ---- The library ----

    /// Where its file is or will be. An id from a synced file becomes a file name, so it is looked at first.
    fn file(&self, item: &Item) -> Option<PathBuf> {
        let folder = if item.still() { "pictures" } else { "videos" };
        item.valid().then(|| self.dir.join(folder).join(format!("{}.{}", item.id, item.ext)))
    }

    /// Somebody can have deleted the folder of this file by hand, to make room.
    fn folder(&self, file: &Path) {
        let _ = fs::create_dir_all(file.parent().unwrap_or(&self.dir));
    }

    /// The files of all wallpapers on this computer. One question to the disk: with thousands of wallpapers single ones take a second.
    fn files(&self) -> HashSet<PathBuf> {
        let list = |folder: &str| fs::read_dir(self.dir.join(folder)).into_iter().flatten().flatten().map(|f| f.path());
        list("videos").chain(list("pictures")).collect()
    }

    /// Those whose file is among these and can be shown.
    fn here(&self, lib: &Library, files: &HashSet<PathBuf>) -> HashSet<String> {
        let seen = self.seen.lock().unwrap();
        let good = |i: &&Item| self.file(i).is_some_and(|f| !seen.bad.contains_key(&f) && files.contains(&f));
        lib.all().filter(good).map(|i| i.id.clone()).collect()
    }

    /// Every change of the library goes through here. It is saved, or it did not happen. Then the screens and the windows hear of it.
    fn change<T>(&self, edit: impl FnOnce(&mut Library) -> Res<T>) -> Res<T> {
        let screens = self.screens.lock().unwrap().clone();
        let done = {
            let shelf = &mut *self.shelf.lock().unwrap();
            if self.leaving.load(SeqCst) {
                return Err("Drift is closing.".into());
            }
            if let Some(why) = &shelf.broken {
                return Err(why.clone());
            }
            let (old, files) = (shelf.lib.clone(), self.files());
            let before = self.here(&old, &files);
            let done = edit(&mut shelf.lib).and_then(|done| {
                let after = self.here(&shelf.lib, &files);
                for s in &screens {
                    let was = old.shown(&s.key, |id| before.contains(id));
                    if was != shelf.lib.shown(&s.key, |id| after.contains(id)) {
                        shelf.lib.was_on(&s.key, was);
                    }
                }
                shelf.lib.save(&self.dir.join("library.json"))?;
                Ok(done)
            });
            if done.is_err() {
                shelf.lib = old;
            }
            done?
        };
        self.unsynced.store(true, SeqCst);
        self.changed();
        Ok(done)
    }

    /// Another program held the library at the start for longer than Drift waits. As soon as it lets go, everything is there again.
    fn library_again(&self) {
        let file = self.dir.join("library.json");
        let mut shelf = self.shelf.lock().unwrap();
        if shelf.broken.is_none() || fs::read(&file).is_err() {
            return;
        }
        let Ok(lib) = Library::load(&file) else { return };
        (shelf.lib, shelf.broken) = (lib, None);
        drop(shelf);
        self.known_pictures();
        self.changed();
    }

    /// Small things that nobody has to hear of, like the size of a file.
    fn note(&self, edit: impl FnOnce(&mut Library)) {
        let shelf = &mut *self.shelf.lock().unwrap();
        if shelf.broken.is_none() && !self.leaving.load(SeqCst) {
            edit(&mut shelf.lib);
            let _ = shelf.lib.save(&self.dir.join("library.json"));
        }
    }

    /// Something is new for the screens and the windows.
    fn changed(&self) {
        self.version.fetch_add(1, SeqCst);
        *self.nudged.lock().unwrap() = true;
        self.nudge.notify_all();
        self.show_state();
    }

    /// The connected screens, the main one first, and if they are upright.
    fn shapes(&self) -> Vec<(String, bool)> {
        let mut all = self.screens.lock().unwrap().clone();
        all.sort_by_key(|s| !notes::main(s));
        all.iter().map(|s| (s.key.clone(), notes::tall(s))).collect()
    }

    /// `file`: none when it is not on this computer.
    fn card(&self, item: &Item, file: Option<PathBuf>) -> Card {
        let small = self.small.lock().unwrap().get(&item.id).cloned().filter(|_| file.is_some()).unwrap_or_default();
        Card { item: item.clone(), name: names::name(item), file, still: small.file, sharp: small.sharp }
    }

    /// Everything that the window draws. It never contains a secret.
    pub fn view(&self) -> View {
        let lib = self.shelf.lock().unwrap().lib.clone();
        let files = self.files();
        let (here, screens, resting) = (self.here(&lib, &files), self.screens.lock().unwrap().clone(), self.resting.lock().unwrap().clone());
        let paused = self.paused.load(SeqCst);
        let monitor = |(s, name): (&Screen, String)| Monitor {
            key: s.key.clone(),
            name,
            at: s.at,
            shows: lib.shown(&s.key, |id| here.contains(id)).into(),
            playing: !paused && !resting.contains(&s.key),
        };
        let autostart = self.changes.startup_on();
        let lock = self.lock_view(&lib.lock);
        let changes = [(autostart, "Drift starts with Windows"), (lock.changed, "the lock screen shows a picture from Drift")];
        View {
            version: env!("CARGO_PKG_VERSION").into(),
            cards: lib.all().filter(|i| i.valid()).map(|i| self.card(i, self.file(i).filter(|f| files.contains(f)))).collect(),
            screens: screens.iter().zip(notes::screen_names(&screens)).map(monitor).collect(),
            paused,
            battery_pause: lib.battery_pause,
            autostart,
            sources: self.sources.lock().unwrap().iter().map(|s| Place { id: s.id.clone(), name: s.name.clone() }).collect(),
            account: self.account.lock().unwrap().as_ref().map(|a| a.email.clone()),
            google_ready: self.client().is_some(),
            sync_error: self.sync_error.lock().unwrap().clone(),
            changes: changes.iter().filter(|c| c.0).map(|c| c.1.into()).collect(),
            lock,
            ridgeline: Some(self.light(half_hour())).filter(|f| f.exists()),
            history: lib.history,
            widgets: lib.widgets,
        }
    }

    // ---- The windows ----

    pub fn joined(&self, link: &Arc<Link>) {
        self.links.lock().unwrap().push(link.clone());
    }

    pub fn left(&self, link: &Arc<Link>) {
        self.links.lock().unwrap().retain(|l| !Arc::ptr_eq(l, link));
        self.gone.notify_all();
    }

    fn links(&self) -> Vec<Arc<Link>> {
        self.links.lock().unwrap().clone()
    }

    fn show_state(&self) {
        self.links().iter().for_each(|l| l.state(false));
    }

    fn tell_all(&self, tell: Tell) {
        self.links().iter().for_each(|l| l.tell(tell.clone()));
    }

    /// Brings the window of this process to the front. False: it has not asked for anything yet.
    pub fn show_window(&self, process: u32) -> bool {
        let there = self.links().into_iter().find(|l| l.process == process && l.looks());
        there.inspect(|l| l.tell(Tell::Show { page: String::new() })).is_some()
    }

    /// Quick questions are answered in their order. The others get a thread each, and the next question does not wait for them.
    pub fn ask(self: &Arc<Self>, link: &Arc<Link>, question: Question) {
        let number = question.number;
        let answer = move |link: &Link, result: Res<String>| {
            let (ok, text) = result.map_or_else(|e| (false, e), |t| (true, t));
            link.tell(Tell::Answer { number, ok, text });
        };
        let quick = |result| answer(link, result);
        let slow = |work: Box<dyn FnOnce(&Arc<App>) -> Res<String> + Send>| self.slowly(link, number, move |app, link| answer(link, work(app)));
        match question.ask {
            // The window shows it as a message and then asks again. Number 0 is a command, not a window.
            Ask::View => match self.hint.lock().unwrap().take_if(|_| number > 0) {
                Some(text) => quick(Err(text)),
                None => link.state(true),
            },
            Ask::Search { kind, words, topic, page, tall } => {
                let wish = search::Wish { kind, words, topic, page, tall };
                self.slowly(link, number, move |app, link| match app.search(&wish) {
                    Ok((cards, problem, more)) => link.tell(Tell::Found { number, cards, problem, more }),
                    Err(text) => answer(link, Err(text)),
                });
            }
            Ask::Use { item, screen } => {
                // Noted right now, so that what is asked after it also counts as later.
                let (wish, job) = (self.wish(screen.as_deref()), self.job(&item.id));
                slow(Box::new(move |app| app.use_item(item, screen, wish, &job)));
            }
            Ask::Keep { item } => {
                let job = self.job(&item.id);
                slow(Box::new(move |app| app.keep(&item, &job).map(|_| "Added to your wallpapers".into())));
            }
            Ask::Cancel { id } => {
                self.cancel(&id);
                quick(Ok("Download stopped".into()));
            }
            Ask::Remove { id } => quick(self.remove(&id)),
            Ask::Undo => quick(self.undo()),
            Ask::Pause { on } => quick(Ok(self.pause(on))),
            Ask::BatteryPause { on } => quick(self.change(|lib| {
                (lib.battery_pause, lib.battery_at) = (on, now());
                Ok("Saved".into())
            })),
            Ask::Autostart { on } => {
                let done = self.changes.set_startup(on);
                self.show_state();
                quick(done.map(|_| if on { "Drift now starts with Windows" } else { "Drift no longer starts with Windows" }.into()));
            }
            Ask::LockScreen { on } => slow(Box::new(move |app| app.lock_screen(on))),
            Ask::LockBack => slow(Box::new(|app| app.lock_back())),
            Ask::LockSettings => slow(Box::new(|app| (app.world.open)("ms-settings:lockscreen").map(|_| String::new()))),
            Ask::Widgets { widgets } => quick(self.change(|lib| {
                lib.widgets = widgets.tidy();
                Ok("Saved".into())
            })),
            Ask::AddSource { id, address, key } => slow(Box::new(move |app| app.add_source(&id, address.trim(), key.trim()))),
            Ask::RemoveSource { id } => quick(self.remove_source(&id)),
            Ask::Import { file } => slow(Box::new(move |app| app.import(&file))),
            Ask::GoogleClient { file } => quick(self.google_client(&file)),
            Ask::SignIn => slow(Box::new(|app| app.sign_in())),
            Ask::SignOut => quick(self.sign_out()),
            Ask::SyncNow => slow(Box::new(|app| {
                app.sync();
                let problem = app.sync_error.lock().unwrap().clone();
                if problem.is_empty() { Ok("Everything is up to date".into()) } else { Err(problem) }
            })),
            Ask::Open { url } => slow(Box::new(move |app| {
                let safe = url.starts_with("https://");
                if safe { (app.world.open)(&url).map(|_| String::new()) } else { Err("This link can't be opened.".into()) }
            })),
            Ask::Recovery => slow(Box::new(|app| {
                let steps = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("Recovery steps.txt");
                (app.world.open)(&steps.display().to_string()).map(|_| String::new())
            })),
            Ask::RemoveAll { keys, library } => slow(Box::new(move |app| app.remove_all(keys, library))),
        }
    }

    fn slowly(self: &Arc<Self>, link: &Arc<Link>, number: u64, work: impl FnOnce(&Arc<App>, &Link) + Send + 'static) {
        let (app, to) = (self.clone(), link.clone());
        let started = self.slow.fetch_add(1, SeqCst) < SLOW
            && thread::Builder::new().name("question".into()).spawn(move || {
                work(&app, &to);
                app.slow.fetch_sub(1, SeqCst);
            }).is_ok();
        if !started {
            self.slow.fetch_sub(1, SeqCst);
            link.tell(Tell::Answer { number, ok: false, text: "Drift is busy. Try again in a moment.".into() });
        }
    }

    // ---- Search and downloads ----

    fn search(&self, wish: &search::Wish) -> Res<(Vec<Card>, String, bool)> {
        let sources = self.sources.lock().unwrap().clone();
        let found = search::search(&self.dir.join("found.json"), &self.world.commons, &sources, wish)?;
        self.offered.lock().unwrap().extend(found.items.iter().map(|i| i.url.clone()));
        let lib = self.shelf.lock().unwrap().lib.clone();
        let mine = |i: &Item| self.file(i).filter(|f| lib.get(&i.id).is_some() && f.exists());
        Ok((found.items.iter().map(|i| self.card(i, mine(i))).collect(), found.problem, found.more))
    }

    /// As if a source had just listed it.
    #[cfg(test)]
    pub fn offer(&self, url: &str) {
        self.offered.lock().unwrap().insert(url.into());
    }

    fn job(&self, id: &str) -> Arc<Job> {
        self.jobs.lock().unwrap().entry(id.into()).or_default().clone()
    }

    fn cancel(&self, id: &str) -> bool {
        self.jobs.lock().unwrap().remove(id).inspect(|job| job.stop.store(true, SeqCst)).is_some()
    }

    /// Gets its file onto this computer. Who asks second waits for the first one.
    fn fetch(&self, item: &Item, job: &Arc<Job>) -> Res<()> {
        let mut end = job.end.lock().unwrap();
        if let Some(end) = &*end {
            return end.clone();
        }
        let result = self.load(item, job);
        *end = Some(result.clone());
        // The next one who asks starts from new.
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.get(&item.id).is_some_and(|j| Arc::ptr_eq(j, job)) {
            jobs.remove(&item.id);
        }
        result
    }

    fn load(&self, item: &Item, job: &Job) -> Res<()> {
        let to = self.file(item).ok_or("This wallpaper has an unknown format. Try another one.")?;
        if to.exists() {
            return Ok(());
        }
        if item.url.is_empty() {
            return Err("The file of this wallpaper is not on this computer. Add the file to use it.".into());
        }
        let progress = |done, total| self.tell_all(Tell::Progress { id: item.id.clone(), done, total });
        progress(0, 0);
        self.folder(&to);
        {
            let mut loads = self.loads.lock().unwrap();
            while *loads >= LOADS {
                if job.stop.load(SeqCst) {
                    return Err(CANCELLED.into());
                }
                loads = self.loaded.wait_timeout(loads, Duration::from_millis(200)).unwrap().0;
            }
            *loads += 1;
        }
        let offered = self.offered.lock().unwrap().contains(&item.url);
        let mut last = Instant::now();
        let result = load::download(&item.url, &to, offered, |done, total| {
            if last.elapsed() >= Duration::from_millis(125) {
                last = Instant::now();
                progress(done, total);
            }
            !job.stop.load(SeqCst)
        });
        *self.loads.lock().unwrap() -= 1;
        self.loaded.notify_all();
        result
    }

    /// Downloads it when it is not here, and puts it into the library. True when it is new there.
    fn keep(self: &Arc<Self>, item: &Item, job: &Arc<Job>) -> Res<bool> {
        for _ in 0..3 {
            // What the library knows of it is older and better than what the window says.
            let item = self.shelf.lock().unwrap().lib.get(&item.id).cloned().unwrap_or(item.clone());
            self.fetch(&item, job)?;
            let file = self.file(&item).ok_or(CANCELLED)?;
            let put = self.change(|lib| {
                if job.stop.load(SeqCst) {
                    return Err(CANCELLED.into());
                }
                // A file that was waiting to be deleted can be gone at just this moment.
                if !file.exists() {
                    return Ok(None);
                }
                let new = lib.get(&item.id).is_none();
                if new {
                    lib.put(item.clone());
                }
                Ok(Some(new))
            });
            match put {
                Ok(Some(new)) => return Ok(new),
                Ok(None) => continue,
                Err(e) => {
                    // A file that nobody knows would stay for ever.
                    let shelf = self.shelf.lock().unwrap();
                    if shelf.broken.is_none() && !shelf.lib.items.iter().chain(&shelf.lib.stills).any(|i| i.id == item.id) {
                        let _ = fs::remove_file(file);
                    }
                    return Err(e);
                }
            }
        }
        Err("The wallpaper could not be saved. Try again.".into())
    }

    // ---- What the screens show ----

    /// The newest wish for these screens. A slow download never replaces what was chosen after it.
    fn wish(&self, screen: Option<&str>) -> u64 {
        let screens = self.screens.lock().unwrap().clone();
        let (last, wishes) = &mut *self.wishes.lock().unwrap();
        *last += 1;
        match screen {
            Some(key) => drop(wishes.insert(key.into(), *last)),
            None => wishes.extend(screens.into_iter().map(|s| (s.key, *last))),
        }
        *last
    }

    fn use_item(self: &Arc<Self>, item: Item, screen: Option<String>, wish: u64, job: &Arc<Job>) -> Res<String> {
        let id = item.id.clone();
        if let Some(file) = self.file(&item) {
            self.seen.lock().unwrap().bad.remove(&file); // the person wants it, so it gets another chance
            let mut trial = self.trial.lock().unwrap();
            if trial.out.contains(&id) {
                trial.out.retain(|out| *out != id);
                self.keep_trial(&trial);
            }
            if trial.blank.contains(&id) {
                trial.blank.retain(|blank| *blank != id);
                self.keep_trial(&trial);
                self.small.lock().unwrap().remove(&id);
            }
        }
        let new = if id == DEFAULT { false } else { self.keep(&item, job)? };
        let all: Vec<String> = self.screens.lock().unwrap().iter().map(|s| s.key.clone()).collect();
        let mine: Vec<String> = {
            let wishes = self.wishes.lock().unwrap();
            let still_mine = |key: &&String| wishes.1.get(*key).is_none_or(|w| *w <= wish);
            screen.iter().chain(all.iter().filter(|_| screen.is_none())).filter(still_mine).cloned().collect()
        };
        self.change(|lib| {
            if id != DEFAULT && lib.get(&id).is_none() {
                return Err(CANCELLED.into()); // removed a moment ago
            }
            if screen.is_none() && mine.len() == all.len() {
                lib.play(&id);
            } else {
                mine.iter().for_each(|key| lib.play_on(key, &id));
            }
            Ok(())
        })?;
        let file = self.file(&item);
        if self.shown(&mine, file.as_deref()) {
            return Ok("Your wallpaper is on".into());
        }
        // It cannot be played, so everything goes back to how it was.
        let shapes = self.shapes();
        self.change(|lib| {
            let here = self.here(lib, &self.files());
            let gone = lib.remove(&id, &shapes, |id| here.contains(id)).ok_or(CANCELLED)?;
            if !new {
                lib.keep_out(&gone);
            }
            Ok(())
        })?;
        Err("This wallpaper can't be played on this computer. Your screens show what they showed before.".into())
    }

    /// Waits until these screens show it. False: it cannot be played.
    /// shortcut: after 8 seconds it counts as shown, for example while another app covers the screen.
    fn shown(&self, screens: &[String], file: Option<&Path>) -> bool {
        let (version, end) = (self.version.load(SeqCst), Instant::now() + FIRST);
        let mut seen = self.seen.lock().unwrap();
        loop {
            if file.is_some_and(|f| seen.bad.contains_key(f)) {
                return false;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.leaving.load(SeqCst) || seen.version >= version && screens.iter().all(|key| seen.shows.contains(key)) {
                return true;
            }
            seen = self.news.wait_timeout(seen, left).unwrap().0;
        }
    }

    /// From the engine, on its own thread.
    fn hear(&self, event: Event) {
        match event {
            Event::Shows { key } => drop(self.seen.lock().unwrap().shows.insert(key)),
            Event::CannotShow { key, file, why } => {
                log(&self.dir, &format!("Screen {key} cannot show {}: {why}", file.file_name().unwrap_or_default().display()));
                // Without a file it is about the graphics driver, and the wallpaper stands still for a while.
                if !file.as_os_str().is_empty() {
                    self.seen.lock().unwrap().bad.insert(file, Some(Instant::now()));
                    self.changed();
                }
            }
        }
        self.news.notify_all();
    }

    fn remove(&self, id: &str) -> Res<String> {
        if id == DEFAULT {
            return Err("Ridgeline belongs to Drift and stays. You can choose another wallpaper.".into());
        }
        self.cancel(id); // first, so a download that ends now does not bring it back
        if self.shelf.lock().unwrap().lib.get(id).is_none() {
            return Ok("Removed".into()); // it was a download, or this is the second click
        }
        let shapes = self.shapes();
        let gone = self.change(|lib| {
            let here = self.here(lib, &self.files());
            Ok(lib.remove(id, &shapes, |id| here.contains(id)))
        })?;
        self.shelf.lock().unwrap().undo.extend(gone);
        Ok("Removed".into())
    }

    fn undo(&self) -> Res<String> {
        let last = self.shelf.lock().unwrap().undo.last().cloned().ok_or("There is nothing to undo.")?;
        let synced = self.account.lock().unwrap().is_some();
        let mut late = false;
        let done = self.change(|lib| {
            late = !lib.restore(&last, synced);
            if late { Err("It is too late to undo this. Search for the wallpaper to add it again.".into()) } else { Ok("It is back".into()) }
        });
        // When it could not be saved, the person can try once more.
        if done.is_ok() || late {
            self.shelf.lock().unwrap().undo.retain(|r| !r.same(&last));
        }
        done
    }

    pub fn pause(&self, on: bool) -> String {
        self.paused.store(on, SeqCst);
        self.changed();
        if on { "Wallpapers paused" } else { "Wallpapers play again" }.into()
    }

    pub fn paused(&self) -> bool {
        self.paused.load(SeqCst)
    }

    pub fn widgets_hidden(&self) -> bool {
        self.shelf.lock().unwrap().lib.widgets.hidden
    }

    /// From the menu of the icon.
    pub fn hide_widgets(&self, hidden: bool) {
        let _ = self.change(|lib| {
            lib.widgets.hidden = hidden;
            Ok(())
        });
    }

    /// Every screen moves on to the next wallpaper of its shape.
    pub fn next(&self) {
        self.wish(None);
        let shapes = self.shapes();
        let _ = self.change(|lib| {
            let here = self.here(lib, &self.files());
            let ring = |tall: Option<bool>| -> Vec<String> {
                let fit = lib.all().filter(|i| here.contains(&i.id) && tall.is_none_or(|t| i.fits(t)));
                [DEFAULT.to_string()].into_iter().chain(fit.map(|i| i.id.clone())).collect()
            };
            let after = |all: &[String], id: &str| all[(all.iter().position(|i| i == id).unwrap_or(0) + 1) % all.len()].clone();
            if !lib.per_screen {
                let id = after(&ring(None), lib.shown("", |id| here.contains(id)));
                lib.play(&id);
                return Ok(());
            }
            let next = shapes.iter().map(|(key, tall)| {
                let mut all = ring(Some(*tall));
                if all.len() < 2 {
                    all = ring(None); // nothing has its shape
                }
                (key, after(&all, lib.shown(key, |id| here.contains(id))))
            });
            for (key, id) in next.collect::<Vec<_>>() {
                lib.play_on(key, &id);
            }
            Ok(())
        });
    }

    /// Copies a file of the person into the library.
    fn import(self: &Arc<Self>, from: &Path) -> Res<String> {
        let ext = load::kind(from).ok_or_else(|| match fs::File::open(from).and_then(|mut f| f.read(&mut [0])) {
            // Another program holds it, or OneDrive has not brought it to this computer.
            Err(e) if from.is_file() => format!("Drift can't open this file. Close it in other programs and check that it is on this computer, then try again. ({e})"),
            _ => "Drift can't show this file. Choose an MP4, WebM or MOV video, or a JPG, PNG or WebP picture.".into(),
        })?;
        let name = from.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let mut item = Item { id: format!("file-{}", now()), title: name, ext: ext.into(), ..Default::default() };
        while self.file(&item).is_none_or(|f| f.exists()) {
            thread::sleep(Duration::from_millis(2));
            item.id = format!("file-{}", now()); // two at the same moment
        }
        let to = self.file(&item).ok_or(CANCELLED)?;
        let part = to.with_extension("part");
        self.folder(&to);
        load::room(&to, fs::metadata(from).map_or(0, |m| m.len()))?;
        let copied = fs::copy(from, &part).and_then(|_| load::rename(&part, &to)).map_err(|e| {
            let _ = fs::remove_file(&part);
            format!("The file could not be copied. Check that the disk has free space. ({e})")
        });
        copied?;
        let done = self.draw_one(&item, &to).and_then(|facts| {
            (item.width, item.height, item.seconds) = (facts.width, facts.height, facts.seconds.round() as u32);
            self.change(|lib| {
                lib.put(item.clone());
                Ok("Added to your wallpapers".into())
            })
        });
        if let Err(why) = &done {
            log(&self.dir, &format!("{} was not added: {why}", item.id));
            let _ = fs::remove_file(&to);
        }
        done
    }

    // ---- Small pictures ----

    /// Ridgeline at this half hour of the day.
    fn light(&self, half: u32) -> PathBuf {
        self.dir.join("stills").join(format!("ridgeline-{half}.jpg"))
    }

    /// Everything about a small picture is in its name: `<id>.<size and date of the file>.<sharp>.jpg`. What belongs to nothing any more goes.
    fn known_pictures(&self) {
        let lib = self.shelf.lock().unwrap().lib.clone();
        let mut small = self.small.lock().unwrap();
        for file in fs::read_dir(self.dir.join("stills")).into_iter().flatten().flatten().map(|f| f.path()) {
            let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
            let part: Vec<&str> = name.split('.').collect();
            let [id, made, sharp, "jpg"] = part[..] else { continue };
            let same = lib.get(id).and_then(|i| mark(&self.file(i)?)).is_some_and(|m| m == made);
            match sharp.parse() {
                Ok(sharp) if same => drop(small.insert(id.into(), Small { file: Some(file), sharp })),
                _ => drop(fs::remove_file(file)),
            }
        }
    }

    fn draw_one(&self, item: &Item, file: &Path) -> Res<Facts> {
        let dir = self.dir.join("stills");
        let new = dir.join(format!("{}.part", item.id));
        self.folder(&new);
        self.draws(&item.id, true);
        let made = (self.world.still)(file, &new, SMALL);
        self.draws(&item.id, false);
        let made = made.and_then(|facts| {
            let to = dir.join(format!("{}.{}.{}.jpg", item.id, mark(file).ok_or("The file is gone")?, facts.sharp));
            load::rename(&new, &to).map_err(|e| e.to_string())?;
            Ok((facts, to))
        });
        if made.is_err() {
            let _ = fs::remove_file(&new);
        }
        let (small, result) = match made {
            Ok((facts, to)) => (Small { file: Some(to), sharp: facts.sharp }, Ok(facts)),
            Err(why) => (Small::default(), Err(format!("Drift can't show this file. Try another one. ({why})"))),
        };
        self.small.lock().unwrap().insert(item.id.clone(), small);
        result
    }

    /// The next wallpaper without a small picture. One that failed is not tried again before the next start.
    fn undrawn(&self) -> Option<(Item, PathBuf)> {
        let (lib, files) = (self.shelf.lock().unwrap().lib.clone(), self.files());
        let small = self.small.lock().unwrap();
        let next = lib.all().filter(|i| !small.contains_key(&i.id)).find_map(|i| Some((i.clone(), self.file(i).filter(|f| files.contains(f))?)));
        next
    }

    /// Makes what is missing, on a thread that ends when everything is there. `looked`: the disk was asked just now.
    fn draw(self: &Arc<Self>, looked: bool) {
        let (half, window) = (half_hour(), self.links().iter().any(|l| l.looks()));
        let light = Some(self.light(half)).filter(|f| window && !f.exists());
        if light.is_none() && !(looked && self.undrawn().is_some()) || self.drawing.swap(true, SeqCst) {
            return;
        }
        let app = self.clone();
        thread::spawn(move || {
            if let Some(to) = light {
                let new = to.with_extension("part");
                app.folder(&new);
                let made = (app.world.ridgeline)(&new, SMALL, SMALL * 9 / 16, half as f32 / 2.0 + 0.25);
                if made.is_ok_and(|_| fs::rename(&new, &to).is_ok()) {
                    app.show_state();
                }
            }
            while let Some((item, file)) = app.undrawn().filter(|_| !app.leaving.load(SeqCst)) {
                match app.draw_one(&item, &file) {
                    // The size of a file of one's own is only known now. It decides on which screens it fits.
                    Ok(facts) if item.width == 0 => app.note(|lib| {
                        if let Some(i) = lib.find(&item.id) {
                            (i.width, i.height, i.seconds) = (facts.width, facts.height, facts.seconds.round() as u32);
                        }
                    }),
                    Ok(_) => {}
                    Err(why) => log(&app.dir, &format!("No small picture of {}: {why}", item.id)),
                }
                app.show_state();
            }
            app.drawing.store(false, SeqCst);
        });
    }

    // ---- Sources and the Google account ----

    /// Tries the source with a real search, then keeps it in Windows' password store.
    fn add_source(&self, id: &str, address: &str, key: &str) -> Res<String> {
        let source = match Source::known(id, key) {
            Some(_) if key.is_empty() => return Err("Paste your key first.".into()),
            Some(known) => known,
            None => {
                let all = self.sources.lock().unwrap().clone();
                let same = all.iter().find(|x| x.address == address).map(|x| x.id.as_str());
                let free = || SLOTS[1..].iter().copied().find(|id| all.iter().all(|x| x.id != *id));
                let id = same.or_else(free).ok_or("You can add five websites of your own. Remove one first.")?;
                Source::own(id, address, key)?
            }
        };
        let message = source.try_out()?;
        save_secret(&self.keys, &source.id, Some(&source.stored()))?;
        {
            let mut all = self.sources.lock().unwrap();
            all.retain(|x| x.id != source.id);
            all.push(source);
        }
        self.show_state();
        Ok(message)
    }

    fn remove_source(&self, id: &str) -> Res<String> {
        if !SLOTS.contains(&id) {
            return Err("This website is not known.".into());
        }
        save_secret(&self.keys, id, None)?;
        self.sources.lock().unwrap().retain(|x| x.id != id);
        search::forget(&self.dir.join("found.json"), id);
        self.show_state();
        Ok("Website removed".into())
    }

    fn client(&self) -> Option<Client> {
        let own = fs::read_to_string(self.dir.join("google-client.json")).ok().and_then(|t| Client::parse(&t));
        own.or_else(|| Client::parse(option_env!("GOOGLE_CLIENT")?))
    }

    fn google_client(&self, file: &Path) -> Res<String> {
        let small = fs::metadata(file).is_ok_and(|m| m.len() < 100_000);
        let text = Some(file).filter(|_| small).and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
        Client::parse(&text).ok_or("Choose the file of a Google client of the type Desktop app.")?;
        fs::write(self.dir.join("google-client.json"), text).map_err(|e| format!("The file could not be saved. ({e})"))?;
        self.show_state();
        Ok("Now you can sign in".into())
    }

    fn sign_in(&self) -> Res<String> {
        let client = self.client().ok_or("Google sign-in is not set up yet. Choose your client file first.")?;
        let account = google::sign_in(&client, &Urls::default(), |url| (self.world.open)(url))?;
        save_secret(&self.keys, "google", Some(&serde_json::json!(account).to_string()))?;
        *self.account.lock().unwrap() = Some(account);
        self.show_state();
        self.sync();
        Ok("You are signed in".into())
    }

    fn sign_out(&self) -> Res<String> {
        save_secret(&self.keys, "google", None)?;
        *self.account.lock().unwrap() = None;
        self.sync_error.lock().unwrap().clear();
        self.show_state();
        Ok("You are signed out".into())
    }

    fn sync(&self) {
        let (Some(client), Some(account)) = (self.client(), self.account.lock().unwrap().clone()) else { return };
        let _turn = self.syncing.lock().unwrap();
        self.unsynced.store(false, SeqCst);
        let local = {
            let shelf = self.shelf.lock().unwrap();
            if shelf.broken.is_some() {
                return;
            }
            shelf.lib.shared()
        };
        let urls = Urls::default();
        let result = google::access(&client, &urls, &account).and_then(|token| google::sync(&urls, &token, &local));
        let error = match result {
            Ok(merged) => {
                // Once more into the newest one, as something may have changed meanwhile. The account can be gone by now too.
                self.note(|lib| lib.merge(merged));
                String::new()
            }
            Err(e) => e,
        };
        if self.account.lock().unwrap().is_some() {
            *self.sync_error.lock().unwrap() = error;
        }
        self.changed();
        // On a new computer, get the wallpaper that was in use.
        let current = {
            let shelf = self.shelf.lock().unwrap();
            shelf.lib.get(&shelf.lib.current).cloned()
        };
        if let Some(item) = current.filter(|i| !i.url.is_empty() && self.file(i).is_some_and(|f| !f.exists())) {
            let _ = self.fetch(&item, &self.job(&item.id));
            self.changed();
        }
    }

    // ---- Once a second ----

    fn walls(&self, here: &HashSet<String>, texts: &Texts) -> Vec<Wall> {
        let lib = self.shelf.lock().unwrap().lib.clone();
        let (resting, paused) = (self.resting.lock().unwrap().clone(), self.paused.load(SeqCst));
        let show = |id: &str| match lib.get(id).and_then(|i| Some((i.still(), self.file(i)?))) {
            Some((true, file)) => Show::Still(file),
            Some((false, file)) => Show::Video(file),
            None => Show::Ridgeline,
        };
        let wall = |screen: &Screen| Wall {
            show: show(lib.shown(&screen.key, |id| here.contains(id))),
            playing: !paused && !resting.contains(&screen.key),
            notes: notes::notes(&lib.widgets, screen, texts),
            theme: notes::theme(&lib.widgets),
            screen: screen.clone(),
        };
        self.screens.lock().unwrap().iter().map(wall).collect()
    }

    /// Follows the screens, rests when nobody looks, writes the time, cleans up and syncs. Ends when the program ends, and the engine with it.
    pub fn watch(self: &Arc<Self>) {
        let mut set: Option<Walls> = None;
        let mut start_at = Instant::now();
        let (mut last, mut numbers, mut texts) = (vec![], None::<Stats>, Texts::default());
        let (mut second, mut count) = (Instant::now(), 0u64);
        let mut synced = Instant::now();
        let (mut here, mut looked) = (HashSet::new(), None::<(usize, Instant)>);
        // Files, and if they play or only stand still: a film can crash at its opening or later.
        let (mut harmless, mut new, mut new_since) = (HashSet::<(PathBuf, bool)>::new(), vec![], Instant::now());
        while !self.leaving.load(SeqCst) {
            self.library_again();
            let screens = (self.world.screens)();
            // For a moment there can be none, while a screen is plugged in.
            if !screens.is_empty() && *self.screens.lock().unwrap() != screens {
                *self.screens.lock().unwrap() = screens.clone();
                self.show_state();
            }
            let (battery_pause, wants_numbers, bin) = {
                let lib = &self.shelf.lock().unwrap().lib;
                (lib.battery_pause, lib.widgets.wants_numbers(), !lib.bin.is_empty())
            };
            let saving = battery_pause && (self.world.battery)();
            let covered = (self.world.covered)(&screens);
            let rest: HashSet<String> = screens.iter().zip(covered).filter(|(_, covered)| *covered || saving).map(|(s, _)| s.key.clone()).collect();
            let all_rest = rest.len() == screens.len();
            if *self.resting.lock().unwrap() != rest {
                *self.resting.lock().unwrap() = rest;
                self.show_state();
            }
            (texts.clock, texts.date) = notes::time_and_date();
            if !wants_numbers {
                (numbers, texts.stats) = (None, String::new()); // the processor is measured from new when it shows again
            } else if !all_rest && (texts.stats.is_empty() || count % 2 == 0) {
                texts.stats = notes::numbers(numbers.get_or_insert_with(Default::default));
            }
            if set.is_none() && Instant::now() >= start_at {
                let app = self.clone();
                match (self.world.start)(Box::new(move |event| app.hear(event))) {
                    Ok(walls) => (set, last) = (Some(walls), vec![]),
                    Err(why) => {
                        log(&self.dir, &format!("The wallpaper did not start: {why}"));
                        start_at = Instant::now() + Duration::from_secs(30);
                    }
                }
            }
            // First the number: a change that comes in between has a higher one, and the next turn is for it.
            let version = self.version.load(SeqCst);
            let look = looked.is_none_or(|(seen, at)| seen != version || at.elapsed() >= LOOK);
            if look {
                let lib = self.shelf.lock().unwrap().lib.clone();
                (here, looked) = (self.here(&lib, &self.files()), Some((version, Instant::now())));
            }
            if let Some(set) = &set {
                let walls = self.walls(&here, &texts);
                let file = |w: &Wall| match &w.show {
                    Show::Video(f) | Show::Still(f) => Some((f.clone(), w.playing)),
                    Show::Ridgeline => None,
                };
                let now: Vec<(PathBuf, bool)> = walls.iter().filter_map(file).filter(|f| !harmless.contains(f)).collect();
                if now != new {
                    self.try_out(&now);
                    (new, new_since) = (now, Instant::now());
                } else if !new.is_empty() && new_since.elapsed() >= HARMLESS {
                    harmless.extend(new.drain(..));
                    self.try_out(&[]);
                }
                let mut seen = self.seen.lock().unwrap();
                for w in &walls {
                    if !last.iter().any(|l: &Wall| l.screen.key == w.screen.key && l.show == w.show) {
                        seen.shows.remove(&w.screen.key);
                    }
                }
                if walls != last {
                    set(walls.clone());
                    last = walls;
                }
                seen.version = version;
                let many = seen.bad.len();
                seen.bad.retain(|_, since| since.is_none_or(|at| at.elapsed() < AGAIN));
                let again = seen.bad.len() < many;
                drop(seen);
                self.news.notify_all();
                if again {
                    self.changed();
                }
            }
            self.draw(look);
            self.lock_follow(&here);
            if bin {
                self.empty_bin(now());
            }
            // A few seconds later, so that quick changes go out together. Every 10 minutes to hear from other computers.
            let (since, new) = (synced.elapsed().as_secs(), self.unsynced.load(SeqCst));
            if (new && since >= 5 || since >= 600) && self.account.lock().unwrap().is_some() {
                synced = Instant::now();
                let app = self.clone();
                thread::spawn(move || app.sync());
            }
            // Until the next second, or until something changes.
            let mut nudged = self.nudged.lock().unwrap();
            while !*nudged && !self.leaving.load(SeqCst) {
                let left = Duration::from_secs(1).saturating_sub(second.elapsed());
                if left.is_zero() {
                    break;
                }
                nudged = self.nudge.wait_timeout(nudged, left).unwrap().0;
            }
            *nudged = false;
            if second.elapsed() >= Duration::from_secs(1) {
                (second, count) = (Instant::now(), count + 1);
            }
        }
        self.no_crash();
    }

    /// Deletes the files of what was removed a minute ago. One that is still in use is tried again.
    pub fn empty_bin(&self, time: u64) {
        let mut shelf = self.shelf.lock().unwrap();
        let due: Vec<Item> = {
            let ids: Vec<String> = shelf.lib.bin.iter().filter(|b| time >= b.at + UNDO).map(|b| b.id.clone()).collect();
            // Only what is really removed: the list and the library could have come from different times.
            let mut items: Vec<Item> = ids.iter().filter_map(|id| shelf.lib.find(id).cloned()).collect();
            shelf.lib.bin.retain(|b| !ids.contains(&b.id) || items.iter().any(|i| i.id == b.id && i.removed));
            items.retain(|i| i.removed);
            items
        };
        if due.is_empty() {
            return;
        }
        let gone: Vec<String> = due
            .iter()
            .filter(|i| self.file(i).is_none_or(|f| fs::remove_file(&f).is_ok() || !f.exists()))
            .map(|i| i.id.clone())
            .collect();
        if gone.is_empty() {
            return;
        }
        shelf.lib.bin.retain(|b| !gone.contains(&b.id));
        let _ = shelf.lib.save(&self.dir.join("library.json"));
        drop(shelf);
        let mut small = self.small.lock().unwrap();
        for picture in gone.iter().filter_map(|id| small.remove(id)?.file) {
            let _ = fs::remove_file(picture);
        }
    }

    // ---- The end ----

    /// Undoes every change in Windows and ends Drift. Keys and library only go when the person wants that.
    fn remove_all(&self, keys: bool, library: bool) -> Res<String> {
        self.changes.undo(|_| true)?;
        let more = self.lock_leave();
        if keys {
            forget_keys(&self.keys, &self.dir)?;
            self.sources.lock().unwrap().clear();
            *self.account.lock().unwrap() = None;
        }
        self.wipe.store(library, SeqCst);
        (self.world.quit)();
        Ok(more.map_or("Everything in Windows is back to how it was. Drift closes now.".into(), |more| format!("Drift closes now. {more}")))
    }

    /// The last thing before the program ends. The window closes first, then the wallpaper, and then nobody holds a file any more.
    pub fn end(&self, watch: thread::JoinHandle<()>) -> Res<()> {
        self.jobs.lock().unwrap().values().for_each(|job| job.stop.store(true, SeqCst));
        let mut links = self.links.lock().unwrap();
        links.iter().for_each(|l| l.tell(Tell::Bye));
        let end = Instant::now() + Duration::from_secs(3);
        while !links.is_empty() && Instant::now() < end {
            links = self.gone.wait_timeout(links, Duration::from_millis(100)).unwrap().0;
        }
        drop(links);
        // A save that was under way is done after this, and no new one begins.
        let shelf = self.shelf.lock().unwrap();
        self.leaving.store(true, SeqCst);
        drop(shelf);
        *self.nudged.lock().unwrap() = true;
        self.nudge.notify_all();
        self.news.notify_all();
        let _ = watch.join();
        let _ = self.changes.close();
        if self.wipe.load(SeqCst) { wipe(&self.dir, crate::commands::dock_there()) } else { Ok(()) }
    }
}

/// Deletes the library: only what Drift has made. Everything else in its folder stays, like the choices of Drift Taskbar as long as that is there.
pub fn wipe(dir: &Path, dock: bool) -> Res<()> {
    // A dock that still has something changed in Windows was not removed the normal way. Its files stay, above all the note of how it was before.
    let dock = dock || !changes::listed(&dir.join("taskbar-changes.json")).is_empty();
    let mine = ["library.json", "library.tmp", "library.before-1.0.json", "library.before-1.0.part", "library.newest.json", "library.newest.part", "found.json", "found.tmp", "starting.json", "window.json", "drift.log", "drift.old.log"];
    let docks = ["taskbar.json", "dock.json", "island.json", "taskbar.damaged.json", "dock.damaged.json", "island.damaged.json", "island-muted.json", "island-muted.tmp", "island-version.json", "island-version.tmp", "island-buttons.dat", "island-buttons.tmp", "island-buttons-damaged.dat", "widgets.json", "widgets.tmp", "widgets.damaged.json", "taskbar-window.json", "taskbar-changes.json", "taskbar-changes.bak", "taskbar-crash.txt"];
    let damaged = fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| {
        let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
        name.starts_with("library.damaged") && name.ends_with(".json")
    });
    let files: Vec<PathBuf> = mine.iter().chain(docks.iter().filter(|_| !dock)).map(|n| dir.join(n)).chain(damaged).collect();
    // While something in Windows is still changed, the list of how it was before has to stay.
    if changes::listed(&dir.join("changes.json")).is_empty() {
        for name in ["changes.json", "changes.bak"] {
            let _ = fs::remove_file(dir.join(name));
        }
    }
    // "thumbs" and "EBWebView" belong to Drifts before 1.0: small pictures, and what their web windows kept.
    let folders: Vec<PathBuf> = ["videos", "pictures", "stills", "thumbs", "EBWebView"].iter().chain(["island-icons"].iter().filter(|_| !dock)).map(|n| dir.join(n)).collect();
    for _ in 0..20 {
        files.iter().for_each(|f| drop(fs::remove_file(f)));
        folders.iter().for_each(|f| drop(fs::remove_dir_all(f)));
        if !files.iter().chain(&folders).any(|f| f.exists()) {
            // Only when nothing else is in it. A link to a full folder would go too, and Drift Taskbar would no longer find its files.
            if fs::read_dir(dir).is_ok_and(|mut all| all.next().is_none()) {
                let _ = fs::remove_dir(dir);
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(500));
    }
    Err(format!("Some files could not be deleted. You can delete them yourself. They are in {}", dir.display()))
}

/// 0 to 47, by the clock of this computer.
fn half_hour() -> u32 {
    let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    time.wHour as u32 * 2 + time.wMinute as u32 / 30
}
