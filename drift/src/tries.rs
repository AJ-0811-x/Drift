//! The background as a whole, asked through the real pipe the way the window does it. Only screens, engine and the internet are invented.
use crate::{
    app::{self, lock::REFUSED, App},
    invented::{Invented, OLD},
    pipe,
    store::{Item, Library, Widgets, DEFAULT},
    talk::{Ask, Card, Kind, Line, Question, Tell, View},
};
use drift_common::changes::{Changes, What};
use drift_engine::{Screen, Show};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const LONG: Duration = Duration::from_secs(20);

/// A website with films. The path says how: /name/<bytes>/<milliseconds between two pieces>/<jpg or mp4>
struct Site {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
    /// Downloads at this moment, and the most there ever were.
    now: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Site {
    fn new() -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = Site { address: format!("http://{}", listener.local_addr().unwrap()), asked: Default::default(), now: Default::default(), most: Default::default() };
        let (asked, now, most) = (site.asked.clone(), site.now.clone(), site.most.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (asked, now, most) = (asked.clone(), now.clone(), most.clone());
                thread::spawn(move || {
                    let mut stream = stream;
                    let head: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
                    let path = head.first().and_then(|l| l.split(' ').nth(1)).unwrap_or_default().to_string();
                    let part: Vec<&str> = path.split('/').collect();
                    let [_, name, bytes, pause, kind] = part[..] else { return };
                    asked.lock().unwrap().push(name.into());
                    most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
                    let (bytes, pause): (usize, u64) = (bytes.parse().unwrap(), pause.parse().unwrap());
                    let mut body = if kind == "jpg" { b"\xFF\xD8\xFF\xE0\0\x10JFIF\0".to_vec() } else { b"\0\0\0\x20ftypisom".to_vec() };
                    body.resize(bytes, 7);
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {bytes}\r\n\r\n");
                    let pieces: Vec<&[u8]> = body.chunks(bytes / 20 + 1).collect();
                    let (last, first) = pieces.split_last().unwrap();
                    let _ = first.iter().try_for_each(|piece| {
                        thread::sleep(Duration::from_millis(pause));
                        stream.write_all(piece)
                    });
                    now.fetch_sub(1, SeqCst); // before the last piece: with that one Drift is done, and the next may begin
                    let _ = stream.write_all(last);
                });
            }
        });
        site
    }
}

struct Try {
    dir: PathBuf,
    name: String,
    keys: String,
    fake: Arc<Invented>,
    site: Site,
    app: Arc<App>,
    watch: Option<thread::JoinHandle<()>>,
    quit: Arc<AtomicBool>,
    line: Line,
    number: Cell<u64>,
    view: RefCell<View>,
    progress: RefCell<Vec<(String, u64, u64)>>,
    /// Answers that came while another one was waited for.
    early: RefCell<BTreeMap<u64, (bool, String)>>,
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("drift-try-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn connect(name: &str) -> Line {
    let line = pipe::connect(name, LONG).unwrap();
    (line.ask)(Question { number: 1, ask: Ask::View });
    line
}

impl Try {
    fn new(name: &str) -> Try {
        Try::with(folder(name))
    }

    fn with(dir: PathBuf) -> Try {
        Try::on(dir, "http://127.0.0.1:9/")
    }

    fn on(dir: PathBuf, commons: &str) -> Try {
        let (fake, quit) = (Invented::new(), Arc::new(AtomicBool::new(false)));
        let told = quit.clone();
        let world = fake.world(commons, Box::new(move || told.store(true, SeqCst)));
        let changes = Changes::open(dir.join("changes.json"), true, &[What::Startup], "Drift", || true);
        let keys = format!("Drift unit test {}", dir.display());
        let app = App::new(dir.clone(), world, changes, keys.clone()).unwrap();
        let name = pipe::name(&dir);
        let first = pipe::take_name(&name).expect("the name is free");
        let (app_too, name_too) = (app.clone(), name.clone());
        thread::spawn(move || pipe::serve(first, name_too, app_too));
        let app_too = app.clone();
        let watch = Some(thread::spawn(move || app_too.watch()));
        let line = connect(&name);
        let t = Try {
            dir, name, keys, fake, app, watch, quit, line,
            site: Site::new(),
            number: Cell::new(2),
            view: Default::default(),
            progress: Default::default(),
            early: Default::default(),
        };
        t.until("the first state", |v| v.screens.len() == 2);
        t
    }

    /// Asks without waiting for the answer.
    fn send(&self, ask: Ask) -> u64 {
        let number = self.number.replace(self.number.get() + 1);
        (self.line.ask)(Question { number, ask });
        number
    }

    fn hear(&self, tell: Tell) {
        match tell {
            Tell::State { view } => *self.view.borrow_mut() = *view,
            Tell::Progress { id, done, total } => self.progress.borrow_mut().push((id, done, total)),
            Tell::Answer { number, ok, text } => {
                if number == 1 {
                    (self.line.ask)(Question { number, ask: Ask::View }); // as the window does
                }
                self.early.borrow_mut().insert(number, (ok, text));
            }
            _ => {}
        }
    }

    fn answer(&self, number: u64) -> (bool, String) {
        let end = Instant::now() + LONG;
        loop {
            if let Some(answer) = self.early.borrow_mut().remove(&number) {
                return answer;
            }
            self.hear(self.line.hear.recv_timeout(end.saturating_duration_since(Instant::now())).expect("an answer"));
        }
    }

    /// What `view` holds afterwards came before the answer.
    fn ask(&self, ask: Ask) -> (bool, String) {
        self.answer(self.send(ask))
    }

    #[track_caller]
    fn fine(&self, ask: Ask) -> String {
        let (ok, text) = self.ask(ask.clone());
        assert!(ok, "{ask:?}: {text}");
        text
    }

    #[track_caller]
    fn until(&self, what: &str, good: impl Fn(&View) -> bool) {
        let end = Instant::now() + LONG;
        while !good(&self.view.borrow()) {
            match self.line.hear.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(tell) => self.hear(tell),
                Err(_) => panic!("{what} did not come: {:?}", self.view.borrow()),
            }
        }
    }

    /// The ids on both screens, as the window sees it and as the engine shows it.
    #[track_caller]
    fn shows(&self) -> [String; 2] {
        let view = self.view.borrow().screens.iter().map(|s| s.shows.clone()).collect::<Vec<_>>();
        let end = Instant::now() + LONG;
        loop {
            let walls: Vec<String> = self.fake.walls.lock().unwrap().iter().map(|w| match &w.show {
                Show::Ridgeline => DEFAULT.into(),
                Show::Video(f) | Show::Still(f) => f.file_stem().unwrap().to_string_lossy().to_string(),
            }).collect();
            if walls == view {
                return [view[0].clone(), view[1].clone()];
            }
            assert!(Instant::now() < end, "the window sees {view:?}, the screens show {walls:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn item(&self, id: &str, bytes: usize, pause: u64) -> Item {
        self.kind(id, bytes, pause, "mp4")
    }

    /// A wallpaper that a search has just found.
    fn kind(&self, id: &str, bytes: usize, pause: u64, ext: &str) -> Item {
        let url = format!("{}/{id}/{bytes}/{pause}/{ext}", self.site.address);
        self.app.offer(&url);
        Item { id: id.into(), title: format!("Wallpaper {id}"), url, ext: ext.into(), width: 3840, height: 2160, ..Default::default() }
    }

    fn put(&self, id: &str, screen: Option<&str>) {
        self.fine(Ask::Use { item: self.item(id, 5000, 0), screen: screen.map(Into::into) });
    }

    fn cards(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.view.borrow().cards.iter().map(|c| c.item.id.clone()).collect();
        ids.sort();
        ids
    }

    fn card(&self, id: &str) -> Card {
        self.view.borrow().cards.iter().find(|c| c.item.id == id).cloned().unwrap()
    }

    fn files(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.dir.join(folder)).unwrap().flatten().map(|f| f.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        names
    }

    fn saved(&self) -> Library {
        Library::load(&self.dir.join("library.json")).unwrap()
    }

    /// Ends it the way the program does.
    fn end(&mut self) {
        if let Some(watch) = self.watch.take() {
            // The window closes when it hears "Bye".
            let (app, dir) = (self.app.clone(), self.dir.clone());
            let ended = thread::spawn(move || app.end(watch).map_err(|e| format!("{e} {}", dir.display())));
            while !matches!(self.line.hear.recv_timeout(LONG), Ok(Tell::Bye) | Err(_)) {}
            self.line = Line { ask: Box::new(|_| {}), hear: std::sync::mpsc::channel().1 };
            ended.join().unwrap().unwrap();
        }
    }
}

impl Drop for Try {
    fn drop(&mut self) {
        if !thread::panicking() {
            self.end();
            crate::app::forget_keys(&self.keys, &std::env::temp_dir().join("nothing here")).unwrap();
            fs::remove_dir_all(&self.dir).unwrap();
        }
    }
}

fn two(a: &str, b: &str) -> [String; 2] {
    [a.into(), b.into()]
}

#[test]
fn removing_a_wallpaper_goes_back_on_each_screen_and_undo_brings_it_back() {
    let t = Try::new("remove");
    t.put("a", None);
    assert_eq!(t.shows(), two("a", "a"));
    t.put("b", Some("tall"));
    assert_eq!(t.shows(), two("a", "b"));
    t.put("c", None);
    assert_eq!(t.shows(), two("c", "c"));
    // On both screens. Each of them goes back to its own.
    t.fine(Ask::Remove { id: "c".into() });
    assert_eq!((t.shows(), t.cards()), (two("a", "b"), vec!["a".into(), "b".into()]));
    // Twice quickly, as in two quick clicks.
    let (one, two_) = (t.send(Ask::Remove { id: "b".into() }), t.send(Ask::Remove { id: "b".into() }));
    assert!(t.answer(one).0 && t.answer(two_).0);
    assert_eq!(t.shows(), two("a", "a"));
    // The last one goes too: the included wallpaper is there.
    t.fine(Ask::Remove { id: "a".into() });
    assert_eq!((t.shows(), t.cards().len()), (two(DEFAULT, DEFAULT), 0));
    assert_eq!(t.files("videos").len(), 3, "for a minute, so that Undo works");
    // All the way back, one after the other.
    t.fine(Ask::Undo);
    assert_eq!(t.shows(), two("a", "a"));
    t.fine(Ask::Undo);
    assert_eq!(t.shows(), two("a", "b"));
    t.fine(Ask::Undo);
    assert_eq!((t.shows(), t.cards().len()), (two("c", "c"), 3));
    assert_eq!(t.ask(Ask::Undo), (false, "There is nothing to undo.".into()), "the second click on b was no second removal");
    assert!(!t.ask(Ask::Remove { id: DEFAULT.into() }).0 && t.ask(Ask::Remove { id: "unknown".into() }).0);
    let saved = t.saved();
    assert!(saved.bin.is_empty() && saved.all().count() == 3, "the file says the same as the window");
}

#[test]
fn undo_is_still_there_when_the_library_could_not_be_saved() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Try::new("held");
    t.put("a", None);
    t.put("b", None);
    t.fine(Ask::Remove { id: "b".into() });
    // Another program reads it and lets nobody change it.
    let hold = fs::OpenOptions::new().read(true).share_mode(1).open(t.dir.join("library.json")).unwrap();
    let (ok, why) = t.ask(Ask::Undo);
    assert!(!ok && why.starts_with("The library could not be saved."), "{why}");
    let soon = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        drop(hold);
    });
    t.fine(Ask::Undo); // it waits for that moment
    soon.join().unwrap();
    assert_eq!((t.shows(), t.saved().current.as_str()), (two("b", "b"), "b"));
    assert!(!t.ask(Ask::Undo).0, "once is enough");
}

/// What a crash at this very moment leaves behind.
fn crashed(t: &Try, name: &str) -> PathBuf {
    t.until("small pictures", |v| v.cards.iter().all(|c| c.still.is_some())); // a crash while one is made has a test of its own
    let dir = folder(name);
    fs::create_dir_all(dir.join("videos")).unwrap();
    let files = t.files("videos").into_iter().map(|f| Path::new("videos").join(f));
    for file in files.chain(["library.json".into(), "starting.json".into()]) {
        fs::copy(t.dir.join(&file), dir.join(&file)).unwrap();
    }
    dir
}

#[test]
fn a_wallpaper_that_ends_drift_twice_is_left_out_until_it_is_chosen_again() {
    let mut one = Try::new("crash-1");
    one.put("a", None);
    let two_ = Try::with(crashed(&one, "crash-2"));
    assert_eq!(two_.shows(), two("a", "a"), "once can be a power cut");
    two_.put("b", Some("tall"));
    let three = Try::with(crashed(&two_, "crash-3"));
    let hint = "Drift closed twice while \u{201c}Wallpaper\u{201d} was starting. Ridgeline is on instead. You can choose another wallpaper.";
    assert_eq!(three.answer(1), (false, hint.into()), "the window says so");
    assert_eq!(three.shows(), two(DEFAULT, "b"), "b was not there when it began");
    assert_eq!(three.cards(), ["a", "b"], "nothing is lost");
    // It stays out at the next start too, without the words.
    let four = Try::with(crashed(&three, "crash-4"));
    assert_eq!(four.shows(), two(DEFAULT, "b"));
    assert!(four.early.borrow().is_empty());
    four.put("a", Some("wide"));
    assert_eq!(four.shows(), two("a", "b"), "the person wants it");
    let end = Instant::now() + LONG;
    while four.dir.join("starting.json").exists() {
        assert!(Instant::now() < end, "after a while everything is harmless");
        thread::sleep(Duration::from_millis(50));
    }
    one.put("c", None);
    assert!(one.dir.join("starting.json").exists());
    one.end();
    assert!(!one.dir.join("starting.json").exists(), "a normal end is no crash");
}

#[test]
fn a_removed_file_goes_after_a_minute_and_not_when_it_is_back() {
    let t = Try::new("bin");
    for id in ["a", "b", "c"] {
        t.put(id, None);
    }
    t.until("small pictures", |v| v.cards.iter().all(|c| c.still.is_some()));
    t.fine(Ask::Remove { id: "a".into() });
    t.fine(Ask::Remove { id: "b".into() });
    t.put("b", None); // found and used again
    let later = |ms| crate::store::now() + ms;
    t.app.empty_bin(later(50_000));
    assert_eq!(t.files("videos"), ["a.mp4", "b.mp4", "c.mp4"]);
    t.app.empty_bin(later(61_000));
    assert_eq!(t.files("videos"), ["b.mp4", "c.mp4"]);
    assert_eq!(t.files("stills").iter().filter(|f| !f.starts_with(DEFAULT)).count(), 2, "its small picture too");
    assert_eq!(t.shows(), two("b", "b"));
    let (ok, text) = t.ask(Ask::Undo);
    assert!(!ok && (text.contains("too late") || text.contains("nothing")), "{text}");
    assert_eq!(t.cards(), ["b", "c"]);
}

#[test]
fn removing_during_a_download_leaves_nothing_behind() {
    let t = Try::new("half");
    t.put("a", None);
    let slow = t.item("slow", 400_000, 60);
    let using = t.send(Ask::Use { item: slow.clone(), screen: None });
    while t.progress.borrow().iter().all(|p| p.1 == 0) {
        t.hear(t.line.hear.recv_timeout(LONG).unwrap());
    }
    assert!(t.fine(Ask::Remove { id: "slow".into() }) == "Removed");
    assert!(!t.answer(using).0);
    assert_eq!((t.shows(), t.cards(), t.files("videos")), (two("a", "a"), vec!["a".into()], vec!["a.mp4".into()]));
    // The same with the button for it, also while it only waits for its turn.
    let all: Vec<u64> = ["s1", "s2", "s3", "s4"].iter().map(|id| t.send(Ask::Keep { item: t.item(id, 200_000, 40) })).collect();
    t.fine(Ask::Cancel { id: "s4".into() });
    t.fine(Ask::Cancel { id: "s1".into() });
    let ends: Vec<bool> = all.iter().map(|n| t.answer(*n).0).collect();
    assert_eq!(ends, [false, true, true, false]);
    assert_eq!(t.files("videos"), ["a.mp4", "s2.mp4", "s3.mp4"]);
    assert_eq!(t.shows(), two("a", "a"), "Keep only puts it into the library");
    // Afterwards it works from new.
    t.put("s1", None);
    assert_eq!(t.shows(), two("s1", "s1"));
}

#[test]
fn one_download_for_all_who_want_it_and_a_later_choice_stays() {
    let t = Try::new("later");
    let slow = t.item("slow", 200_000, 40);
    let one = t.send(Ask::Use { item: slow.clone(), screen: Some("wide".into()) });
    let same = t.send(Ask::Use { item: slow.clone(), screen: Some("tall".into()) });
    while t.site.asked.lock().unwrap().is_empty() {
        thread::sleep(Duration::from_millis(5)); // on a busy computer the quick one could be over before
    }
    t.put("quick", Some("wide")); // chosen after it, and here before it
    assert_eq!(t.shows()[0], "quick");
    assert!(t.answer(one).0 && t.answer(same).0);
    assert_eq!(t.shows(), two("quick", "slow"));
    assert_eq!(t.site.asked.lock().unwrap().iter().filter(|n| *n == "slow").count(), 1);
    assert_eq!(t.site.most.swap(0, SeqCst), 2, "the slow one and the quick one");
    let all: Vec<u64> = ["s1", "s2", "s3", "s4"].iter().map(|id| t.send(Ask::Keep { item: t.item(id, 5000, 5) })).collect();
    assert!(all.iter().all(|n| t.answer(*n).0));
    assert_eq!(t.site.most.load(SeqCst), 2, "never more than two downloads at the same time");
    let seen: Vec<_> = t.progress.borrow().iter().filter(|p| p.0 == "slow").cloned().collect();
    assert!(seen.len() >= 3 && seen.len() <= 14, "about 8 in a second: {}", seen.len());
    assert!(seen.windows(2).all(|w| w[0].1 <= w[1].1) && seen.last().unwrap().2 == 200_000);
}

#[test]
fn what_cannot_be_played_gives_the_old_wallpaper_back() {
    let t = Try::new("broken");
    t.put("a", None);
    t.put("b", Some("tall"));
    t.fake.broken.lock().unwrap().insert("bad".into());
    let (ok, text) = t.ask(Ask::Use { item: t.item("bad1", 5000, 0), screen: None });
    assert!(!ok && text.starts_with("This wallpaper can't be played on this computer."), "{text}");
    assert_eq!((t.shows(), t.cards()), (two("a", "b"), vec!["a".into(), "b".into()]));
    // One that was in the library already stays there: it can be the graphics driver.
    t.fine(Ask::Keep { item: t.item("bad2", 5000, 0) });
    assert!(!t.ask(Ask::Use { item: t.item("bad2", 5000, 0), screen: Some("wide".into()) }).0);
    assert_eq!((t.shows(), t.cards()), (two("a", "b"), vec!["a".into(), "b".into(), "bad2".into()]));
    // When it works again, it can be used.
    t.fake.broken.lock().unwrap().clear();
    t.fine(Ask::Use { item: t.item("bad2", 5000, 0), screen: Some("wide".into()) });
    assert_eq!(t.shows(), two("bad2", "b"));
    // A page instead of a wallpaper.
    let text = t.ask(Ask::Use { item: Item { id: "page".into(), url: "http://127.0.0.1:9/x".into(), ext: "mp4".into(), ..Default::default() }, screen: None });
    assert!(!text.0 && text.1.contains("website"), "nobody has listed this address: {text:?}");
    let text = t.ask(Ask::Use { item: Item { id: r"..\..\x".into(), url: "https://upload.wikimedia.org/x".into(), ext: "exe".into(), ..Default::default() }, screen: None });
    assert!(!text.0 && text.1.contains("format"), "{text:?}");
    assert_eq!(t.shows(), two("bad2", "b"));
}

/// The pipe without the rules of the window. For a moment after somebody else has come there is no free end.
fn raw(name: &str) -> fs::File {
    let end = Instant::now() + LONG;
    loop {
        match fs::OpenOptions::new().read(true).write(true).open(name) {
            Ok(pipe) => return pipe,
            Err(e) => assert!(Instant::now() < end, "{e}"),
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn nonsense_ends_only_the_connection_it_came_from() {
    let t = Try::new("nonsense");
    for bad in ["hello\n".into(), "{\"number\":1,\"ask\":\"format-c\"}\n".into(), "{\"number\":1}\n".into(), "[]\n".into(), "\n".into(), "x".repeat(70_000)] as [String; 6] {
        let mut pipe = raw(&t.name);
        let _ = pipe.write_all(bad.as_bytes());
        assert!(!pipe.read(&mut [0; 100]).is_ok_and(|n| n > 0), "no answer, only the end: {}", &bad[..bad.len().min(40)]);
    }
    let mut good = raw(&t.name);
    good.write_all(b"{\"number\":7,\"ask\":\"pau").unwrap(); // in two pieces
    thread::sleep(Duration::from_millis(30));
    good.write_all(b"se\",\"on\":true}\n{\"number\":8,\"ask\":\"pause\",\"on\":false}\n").unwrap();
    let mut lines = BufReader::new(good).lines();
    assert_eq!(lines.next().unwrap().unwrap(), r#"{"tell":"answer","number":7,"ok":true,"text":"Wallpapers paused"}"#);
    assert!(lines.next().unwrap().unwrap().contains("\"number\":8"));
    drop(lines);
    // Another Drift with the same folder cannot take the name.
    assert!(pipe::take_name(&t.name).is_none());
    // This window has not noticed any of it. 200 quick questions, each with one answer, in their order.
    let all: Vec<u64> = (0..200).map(|n| t.send(Ask::Pause { on: n % 2 == 1 })).collect();
    let start = Instant::now();
    assert!(all.iter().all(|n| t.answer(*n).0));
    println!("200 questions took {:?}", start.elapsed());
    assert!(t.view.borrow().paused, "the last one counts");
}

#[test]
fn two_windows_see_the_same_and_one_that_hangs_holds_nobody_up() {
    let t = Try::new("two");
    let second = connect(&t.name);
    // Never reads. Its line is full after a while, and then it is cut off.
    let mut hangs = raw(&t.name);
    hangs.write_all(b"{\"number\":1,\"ask\":\"view\"}\n").unwrap();
    t.put("a", None);
    let end = Instant::now() + LONG;
    while Instant::now() < end {
        if let Ok(Tell::State { view }) = second.hear.recv_timeout(LONG) {
            if view.screens.iter().all(|s| s.shows == "a") {
                break;
            }
        }
    }
    assert!(Instant::now() < end, "the second window hears it too");
    drop(second);
    for n in 0..30 {
        t.fine(Ask::Pause { on: n % 2 == 0 });
    }
    assert!(!t.view.borrow().paused);
}

#[test]
fn it_rests_when_nobody_looks_on_battery_and_when_paused() {
    let t = Try::new("rest");
    t.put("a", None);
    let playing = |want: [bool; 2]| {
        t.until("the change", |v| v.screens.iter().map(|s| s.playing).eq(want));
        let end = Instant::now() + LONG;
        while !t.fake.walls.lock().unwrap().iter().map(|w| w.playing).eq(want) {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(10));
        }
    };
    playing([true, true]);
    t.fake.covered.lock().unwrap().insert("tall".into());
    playing([true, false]);
    t.fake.covered.lock().unwrap().clear();
    *t.fake.battery.lock().unwrap() = true;
    playing([false, false]);
    t.fine(Ask::BatteryPause { on: false });
    playing([true, true]);
    t.fine(Ask::Pause { on: true });
    playing([false, false]);
    assert!(t.view.borrow().paused);
    t.fine(Ask::Pause { on: false });
    playing([true, true]);
    // A screen goes and comes back with its wallpaper.
    t.put("b", Some("tall"));
    let both = t.fake.screens.lock().unwrap().clone();
    t.fake.screens.lock().unwrap().pop();
    t.until("one screen", |v| v.screens.len() == 1);
    *t.fake.screens.lock().unwrap() = both;
    t.until("both screens", |v| v.screens.len() == 2);
    assert_eq!(t.shows(), two("a", "b"));
}

#[test]
fn next_gives_each_screen_one_of_its_shape() {
    let t = Try::new("next");
    let upright = Item { width: 2160, height: 3840, ..t.item("up", 5000, 0) };
    t.fine(Ask::Keep { item: upright });
    for id in ["w1", "w2"] {
        t.fine(Ask::Keep { item: t.item(id, 5000, 0) });
    }
    t.fine(Ask::Use { item: Item { id: DEFAULT.into(), ..Default::default() }, screen: Some("wide".into()) });
    let mut seen = vec![];
    for _ in 0..3 {
        t.app.next();
        t.fine(Ask::Pause { on: false });
        seen.push(t.shows());
    }
    assert_eq!(seen, [two("w2", "up"), two("w1", DEFAULT), two(DEFAULT, "up")]);
}

#[test]
fn files_of_ones_own_are_copied_and_wrong_ones_refused() {
    let t = Try::new("import");
    let other = folder("import-from");
    let file = |name: &str, bytes: &[u8]| {
        let path = other.join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let video = file("My trip to Goa.MP4", b"\0\0\0\x20ftypisom and more");
    let picture = file("beach.jpeg", b"\xFF\xD8\xFF\xE0\0\x10JFIF\0 and more");
    assert_eq!(t.fine(Ask::Import { file: video.clone() }), "Added to your wallpapers");
    t.fine(Ask::Import { file: picture });
    assert_eq!(t.cards().len(), 2);
    let new = t.view.borrow().cards.iter().find(|c| c.name == "My trip to Goa").cloned().unwrap();
    assert!(new.item.id.starts_with("file-") && new.item.ext == "mp4" && (new.item.width, new.item.seconds, new.sharp) == (3840, 12, 3700));
    assert!(new.file.unwrap().exists() && new.still.unwrap().exists() && video.exists(), "the original stays where it is");
    assert_eq!((t.files("videos").len(), t.files("pictures").len()), (1, 1));
    let iphone = file("IMG_1.heic", b"\0\0\0\x20ftypheic and more");
    let program = file("fun.mp4", b"MZ and more than twelve bytes");
    for wrong in [iphone, program, other.join("not there.mp4"), other.clone()] {
        let (ok, text) = t.ask(Ask::Import { file: wrong });
        assert!(!ok && text.starts_with("Drift can't show this file."), "{text}");
    }
    // Another program has it open, or OneDrive could not bring it: the kind of the file is not the reason.
    use std::os::windows::fs::OpenOptionsExt;
    let held = file("held.mp4", b"\0\0\0\x20ftypisom and more");
    let hold = fs::OpenOptions::new().read(true).share_mode(0).open(&held).unwrap();
    let (ok, text) = t.ask(Ask::Import { file: held });
    assert!(!ok && text.starts_with("Drift can't open this file."), "{text}");
    drop(hold);
    assert_eq!((t.files("videos").len(), t.files("pictures").len()), (1, 1), "no copy of them is left");
    // A path of more than 300 signs, with Hebrew and emoji.
    let far = other.join("\u{05E9}".repeat(120)).join("\u{1F30A}".repeat(60)).join("x".repeat(100));
    fs::create_dir_all(&far).unwrap();
    let far = far.join("\u{05E9}\u{05E7}\u{05D9}\u{05E2}\u{05D4} \u{1F305}.mp4");
    fs::write(&far, b"\0\0\0\x20ftypisom and more").unwrap();
    t.fine(Ask::Import { file: far });
    t.until("its name", |v| v.cards.iter().any(|c| c.name == "\u{05E9}\u{05E7}\u{05D9}\u{05E2}\u{05D4} \u{1F305}"));
    fs::remove_dir_all(other).unwrap();
}

/// Somebody makes room by hand while Drift runs.
#[test]
fn folders_that_are_deleted_by_hand_come_back() {
    let t = Try::new("cleaned");
    t.put("a", None);
    // Drift can be writing a picture into the folder at this moment.
    let gone = |folder: &str| {
        let end = Instant::now() + LONG;
        while let Err(e) = fs::remove_dir_all(t.dir.join(folder)) {
            assert!(Instant::now() < end, "{folder}: {e}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    for folder in ["videos", "pictures", "stills"] {
        gone(folder);
    }
    t.put("b", None);
    assert_eq!(t.shows(), two("b", "b"));
    t.until("its small picture", |v| v.cards.iter().any(|c| c.item.id == "b" && c.still.is_some()));
    t.put("a", None); // it is loaded again
    assert_eq!((t.shows(), t.files("videos").len()), (two("a", "a"), 2));
    // Nothing new comes: the picture of Ridgeline comes back all the same.
    gone("stills");
    let end = Instant::now() + LONG;
    while fs::read_dir(t.dir.join("stills")).into_iter().flatten().next().is_none() {
        assert!(Instant::now() < end, "Ridgeline has no picture");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_library_that_cannot_be_read_is_never_overwritten() {
    let dir = folder("locked");
    let file = dir.join("library.json");
    let text = br#"{"items":[{"id":"mine","ext":"mp4","url":"https://upload.wikimedia.org/x.mp4"}],"history":[],"current":"mine"}"#;
    fs::write(&file, text).unwrap();
    // Another program holds it and shares nothing.
    use std::os::windows::fs::OpenOptionsExt;
    let hold = fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
    let t = Try::with(dir);
    let (ok, why) = t.ask(Ask::Widgets { widgets: Widgets { hidden: true, ..Default::default() } });
    assert!(!ok && why.starts_with("Drift can't read its library."), "{why}");
    assert!(!t.ask(Ask::Use { item: t.item("a", 5000, 0), screen: None }).0);
    drop(hold);
    t.app.empty_bin(u64::MAX / 2);
    assert_eq!(fs::read(&file).unwrap(), text, "not a letter is different");
    // Nobody has to restart the computer for that.
    t.until("the library, as soon as it can be read", |v| v.cards.iter().any(|c| c.item.id == "mine"));
    t.put("a", None);
    assert_eq!((t.shows(), t.saved().items.len()), (two("a", "a"), 2));
}

#[test]
fn a_very_large_library_makes_nobody_wait() {
    let dir = folder("large");
    fs::create_dir_all(dir.join("videos")).unwrap();
    let items: Vec<Item> = (0..2000).map(|n| Item { id: format!("w{n}"), title: format!("Wallpaper {n}"), ext: "mp4".into(), width: 3840, height: 2160, ..Default::default() }).collect();
    items.iter().for_each(|i| fs::write(dir.join("videos").join(format!("{}.mp4", i.id)), b"\0\0\0\x20ftypisom and more").unwrap());
    fs::write(dir.join("library.json"), serde_json::to_vec(&Library { items, current: "w0".into(), ..Default::default() }).unwrap()).unwrap();
    let begin = Instant::now();
    let t = Try::with(dir);
    println!("start {:.0?}", begin.elapsed());
    let begin = Instant::now();
    assert!((0..2000).all(|n| t.dir.join("videos").join(format!("w{n}.mp4")).exists()));
    let single = begin.elapsed();
    let view = (0..5).map(|_| {
        let begin = Instant::now();
        assert_eq!(t.app.view().cards.iter().filter(|c| c.file.is_some()).count(), 2000);
        begin.elapsed()
    });
    let view = view.min().unwrap();
    println!("one view {view:.0?}, asking the disk for each file alone {single:.0?}");
    assert!(view < single * 2, "every window waits for this after every change: {view:?}, and one question for each file takes {single:?}");
    let begin = Instant::now();
    t.fine(Ask::Use { item: Item { id: "w1500".into(), ext: "mp4".into(), ..Default::default() }, screen: None });
    println!("another wallpaper {:.0?}", begin.elapsed());
    let begin = Instant::now();
    t.fine(Ask::Remove { id: "w1500".into() });
    println!("remove {:.0?}", begin.elapsed());
}

/// By hand, it takes about a minute: thousands of quiet seconds, and what a person does in a long day.
#[test]
#[ignore]
fn a_day_leaves_nothing_behind() {
    use crate::{notes, stats::Stats};
    use windows::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetProcessHandleCount, GetProcessTimes},
        },
    };
    // Wikimedia: every question gets 50 other films.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let commons = format!("http://{}/api", listener.local_addr().unwrap());
    thread::spawn(move || {
        for (n, mut stream) in listener.incoming().flatten().enumerate() {
            BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).find(String::is_empty);
            let film = |k: usize| {
                let id = n * 50 + k;
                let word: String = format!("{id:06}").bytes().map(|b| (b + b'a' - b'0') as char).collect();
                serde_json::json!({"pageid": id, "index": k, "title": format!("File:{word}.webm"), "videoinfo": [{
                    "width": 3840, "height": 2160, "duration": 20.0, "size": 50_000_000, "mime": "video/webm",
                    "url": format!("https://upload.wikimedia.org/wikipedia/commons/a/ab/{word}.webm"), "extmetadata": {"Artist": {"value": "Ann"}}}]})
            };
            let text = serde_json::json!({"query": {"pages": (0..50).map(film).collect::<Vec<_>>()}}).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len());
        }
    });
    let t = Try::on(folder("day"), &commons);
    let used = || unsafe {
        let (mut m, mut handles) = (PROCESS_MEMORY_COUNTERS_EX::default(), 0);
        GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of_val(&m) as u32).unwrap();
        GetProcessHandleCount(GetCurrentProcess(), &mut handles).unwrap();
        (m.PrivateUsage >> 10, handles)
    };
    let (mut stats, mut turns, mut took, mut all) = (Stats::default(), 0, [Duration::ZERO; 4], vec![]);
    for hour in 0..24 {
        let end = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < end {
            let mut last = Instant::now();
            let mut part = |n: usize| took[n] += std::mem::replace(&mut last, Instant::now()).elapsed();
            let screens = drift_engine::screens();
            part(0);
            drift_engine::covered(&screens);
            part(1);
            notes::time_and_date();
            part(2);
            notes::numbers(&mut stats);
            part(3);
            turns += 1;
        }
        for n in 0..6 {
            t.put(["a", "b", "c"][n % 3], [None, Some("wide")][n % 2]);
        }
        t.fine(Ask::Remove { id: "c".into() });
        t.app.empty_bin(u64::MAX / 2);
        (0..10).for_each(|_| drop(connect(&t.name)));
        for n in 0..5 {
            let number = t.send(Ask::Search { kind: Kind::Live, words: format!("w{hour} {n}"), topic: String::new(), page: 1, tall: false });
            loop {
                match t.line.hear.recv_timeout(LONG).expect("an answer") {
                    Tell::Found { number: of, cards, problem, .. } if of == number => break assert_eq!((cards.len(), problem.as_str()), (50, "")),
                    Tell::Answer { number: of, text, .. } if of == number => panic!("{text}"),
                    _ => {}
                }
            }
        }
        all.push(used());
    }
    println!("{turns} quiet seconds, each: screens, covered, time, numbers {:.0?}", took.map(|d| d / turns));
    println!("KB and handles after each hour: {all:?}");
    let time = || unsafe {
        let mut t = [FILETIME::default(); 4];
        let [a, b, kernel, user] = &mut t;
        GetProcessTimes(GetCurrentProcess(), a, b, kernel, user).unwrap();
        (kernel.dwLowDateTime as u64 + user.dwLowDateTime as u64) / 10
    };
    let before = time();
    thread::sleep(Duration::from_secs(10));
    println!("everything else, 10 s: {} microseconds of the processor", time() - before);
    let (early, end) = (all[3], all[23]);
    assert!(end.0 < early.0 + (8 << 10) && end.1 < early.1 + 20, "{early:?} became {end:?}");
}

#[test]
fn a_library_of_0_4_0_works_on_and_keeps_a_copy() {
    let dir = folder("old");
    fs::create_dir_all(dir.join("videos")).unwrap();
    let old = br#"{"items":[{"id":"pixabay-1","title":"sunset, mountain","ext":"mp4","url":"https://cdn.pixabay.com/x.mp4","width":3840,"height":2160},
        {"id":"file-1700000000000","title":"Mine","ext":"mp4"}],"history":[{"id":"pixabay-1","at":2},{"id":"file-1700000000000","at":1}],"current":"pixabay-1","per_screen":true,
        "screens":{"tall":"file-1700000000000"},"battery_pause":true,"taskbar":"dock","autohide":true}"#;
    fs::write(dir.join("library.json"), old).unwrap();
    for id in ["pixabay-1", "file-1700000000000"] {
        fs::write(dir.join("videos").join(format!("{id}.mp4")), b"\0\0\0\x20ftypisom and more").unwrap();
    }
    fs::write(dir.join("videos").join("pixabay-2.part"), b"x").unwrap(); // the name that 0.4.0 gave it
    let t = Try::with(dir);
    assert_eq!(t.shows(), two("pixabay-1", "file-1700000000000"));
    t.until("small pictures and the size of the own file", |v| v.cards.iter().all(|c| c.still.is_some() && c.item.width > 0));
    assert_eq!((t.card("pixabay-1").name, t.card("file-1700000000000").name), ("Sunset, mountain".into(), "Mine".into()));
    assert_eq!(t.files("videos").len(), 2, "half a file from before is gone");
    t.fine(Ask::Remove { id: "file-1700000000000".into() });
    assert_eq!(t.shows(), two("pixabay-1", DEFAULT), "nothing else in the history is upright");
    assert_eq!(fs::read(t.dir.join("library.before-1.0.json")).unwrap(), old);
    let saved = t.saved();
    assert_eq!((saved.taskbar.as_str(), saved.autohide), ("dock", true), "for going back to 0.4.0");
}

/// Pexels is no source any more. What people have from there stays, with its credit.
#[test]
fn a_library_with_old_wallpapers_of_pexels_still_opens() {
    let dir = folder("pexels");
    fs::create_dir_all(dir.join("videos")).unwrap();
    let item = |id: &str, ext: &str| serde_json::json!({"id": id, "title": "waves", "author": "Ann", "license": "Pexels", "page": "https://www.pexels.com/video/waves-1/",
        "url": format!("https://videos.pexels.com/{id}.{ext}"), "ext": ext, "width": 3840, "height": 2160});
    let old = serde_json::json!({"items": [item("pexels-1", "mp4")], "stills": [item("pexels-photo-2", "jpg")], "history": [{"id": "pexels-1", "at": 2}], "current": "pexels-1"});
    fs::write(dir.join("library.json"), old.to_string()).unwrap();
    fs::write(dir.join("videos").join("pexels-1.mp4"), b"\0\0\0\x20ftypisom and more").unwrap();
    let t = Try::with(dir);
    assert_eq!((t.cards(), t.shows()), (vec!["pexels-1".into(), "pexels-photo-2".into()], two("pexels-1", "pexels-1")));
    assert_eq!((t.card("pexels-1").item.author.as_str(), t.card("pexels-1").item.license.as_str()), ("Ann", "Pexels"));
    assert!(!t.ask(Ask::AddSource { id: "pexels".into(), address: "".into(), key: "k".into() }).0, "it cannot be searched");
    t.fine(Ask::Remove { id: "pexels-photo-2".into() });
    assert_eq!((t.cards(), t.files("videos")), (vec!["pexels-1".to_string()], vec!["pexels-1.mp4".to_string()]));
}

#[test]
fn keys_settings_and_the_end() {
    let mut t = Try::new("end");
    assert!(!t.ask(Ask::AddSource { id: "pixabay".into(), address: "".into(), key: " ".into() }).0);
    assert!(!t.ask(Ask::AddSource { id: "".into(), address: "http://example.com/?q={query}".into(), key: "".into() }).0);
    assert!(!t.ask(Ask::RemoveSource { id: "google".into() }).0, "that is no source");
    let known = serde_json::json!({"at": crate::store::now(), "items": [], "more": false});
    fs::write(t.dir.join("found.json"), serde_json::json!({"pixabay:1|Live": known, "commons|Still": known}).to_string()).unwrap();
    t.fine(Ask::RemoveSource { id: "pixabay".into() });
    let memory = fs::read_to_string(t.dir.join("found.json")).unwrap();
    assert!(memory.contains("commons|") && !memory.contains("pixabay"), "what a source has found goes with it: {memory}");
    assert!(!t.ask(Ask::Open { url: "file:///c:/windows/system32/calc.exe".into() }).0);
    t.fine(Ask::Open { url: "https://commons.wikimedia.org/".into() });
    assert_eq!(*t.fake.opened.lock().unwrap(), ["https://commons.wikimedia.org/"]);
    let wrong = t.dir.join("client.json");
    fs::write(&wrong, "{}").unwrap();
    assert!(!t.ask(Ask::GoogleClient { file: wrong.clone() }).0 && !t.ask(Ask::SignIn).0 && !t.view.borrow().google_ready);
    fs::write(&wrong, r#"{"installed":{"client_id":"a","client_secret":"b"}}"#).unwrap();
    t.fine(Ask::GoogleClient { file: wrong });
    assert!(t.view.borrow().google_ready);
    t.put("a", None);
    t.fine(Ask::Keep { item: t.kind("p", 5000, 0, "jpg") });
    // Another file in the folder, from Drift Taskbar.
    fs::write(t.dir.join("taskbar.json"), "{}").unwrap();
    fs::write(t.dir.join("library.damaged.json"), "x").unwrap();
    t.fine(Ask::RemoveAll { keys: true, library: true });
    assert!(t.quit.load(SeqCst));
    t.end();
    let mut left: Vec<String> = fs::read_dir(&t.dir).unwrap().flatten().map(|f| f.file_name().to_string_lossy().to_string()).collect();
    left.sort();
    left.retain(|name| name != "taskbar.json"); // that depends on whether this computer has the dock
    assert_eq!(left, ["client.json"], "only what Drift made is gone");
}

#[test]
fn deleting_the_library_spares_the_dock_and_what_is_not_from_drift() {
    let dir = folder("wipe");
    let left = |dock: bool| {
        for name in ["library.json", "found.json", "taskbar.json", "dock.json", "holiday.txt"] {
            fs::write(dir.join(name), "{}").unwrap();
        }
        // Drift still starts with Windows, and this says how it was before.
        fs::write(dir.join("changes.json"), if dock { r#"[{"what":"startup","at":1,"before":[]}]"# } else { "[]" }).unwrap();
        fs::create_dir_all(dir.join("videos")).unwrap();
        fs::write(dir.join("videos").join("a.mp4"), "x").unwrap();
        app::wipe(&dir, dock).unwrap();
        let mut left: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        left
    };
    assert_eq!(left(true), ["changes.json", "dock.json", "holiday.txt", "taskbar.json"], "Drift Taskbar is still there and uses its files");
    assert_eq!(left(false), ["holiday.txt"]);
    fs::remove_file(dir.join("holiday.txt")).unwrap();
    app::wipe(&dir, false).unwrap();
    assert!(!dir.exists(), "an empty folder goes too");
}

#[test]
fn a_search_that_finds_nobody_says_so_once() {
    let t = Try::new("offline");
    let number = t.send(Ask::Search { kind: Kind::Live, words: "sea".into(), topic: "".into(), page: 1, tall: false });
    let (ok, text) = t.answer(number);
    assert!(!ok && text.starts_with("No connection. Your own wallpapers still work"), "{text}");
    let screens = vec![Screen { key: "one".into(), at: [0, 0, 1920, 1080] }];
    *t.fake.screens.lock().unwrap() = screens;
    t.until("the new screen", |v| v.screens.len() == 1);
}

// ---- Faults that were found once, now the other way round ----

const FILM: &[u8] = b"\0\0\0\x20ftypisom and more";

fn known(id: &str) -> Item {
    Item { id: id.into(), title: format!("Wallpaper {id}"), url: "https://example.org/a.mp4".into(), ext: "mp4".into(), width: 3840, height: 2160, ..Default::default() }
}

/// A data folder with these wallpapers. The first one is the first that gets a small picture.
fn folder_with(name: &str, ids: &[&str]) -> PathBuf {
    let dir = folder(name);
    fs::create_dir_all(dir.join("videos")).unwrap();
    let mut lib = Library::default();
    for id in ids.iter().rev() {
        lib.put(known(id));
        fs::write(dir.join("videos").join(format!("{id}.mp4")), FILM).unwrap();
    }
    lib.save(&dir.join("library.json")).unwrap();
    dir
}

/// A Drift without a window. `still` opens the films for their small pictures.
fn start(dir: &Path, still: impl Fn(&Path) -> crate::talk::Res<drift_engine::Facts> + Send + Sync + 'static) -> Arc<App> {
    let mut world = Invented::new().world("http://127.0.0.1:9/", Box::new(|| ()));
    world.still = Box::new(move |file: &Path, _: &Path, _| still(file));
    let changes = Changes::open(dir.join("changes.json"), true, &[What::Startup], "Drift", || true);
    App::new(dir.to_path_buf(), world, changes, format!("Drift unit test {}", dir.display())).unwrap()
}

/// The first picture of a film can make a decoder end the whole program.
#[test]
fn a_film_that_ended_drift_is_not_opened_again_at_every_start() {
    let dir = folder_with("boom", &["boom", "fine"]);
    let (videos, note) = (dir.join("videos"), dir.join("starting.json"));
    // The films that one start opens, each with the note as it was at that moment.
    let run = || {
        let opened: Arc<Mutex<Vec<(String, String)>>> = Default::default();
        let (seen, file) = (opened.clone(), note.clone());
        let app = start(&dir, move |film| {
            seen.lock().unwrap().push((film.file_stem().unwrap().to_string_lossy().into(), fs::read_to_string(&file).unwrap_or_default()));
            Err("none".into())
        });
        let too = app.clone();
        let watch = thread::spawn(move || too.watch());
        let end = Instant::now() + LONG;
        while opened.lock().unwrap().iter().all(|o| o.0 != "fine") {
            assert!(Instant::now() < end, "the other film comes after it");
            thread::sleep(Duration::from_millis(10));
        }
        app.end(watch).unwrap();
        let opened = opened.lock().unwrap().clone();
        opened
    };
    let ids = |opened: &[(String, String)]| opened.iter().map(|o| o.0.clone()).collect::<Vec<_>>();
    let first = run();
    assert_eq!(ids(&first), ["boom", "fine"]);
    assert!(!note.exists(), "it did not end, so nothing is left of it");
    fs::write(&note, &first[0].1).unwrap(); // as if Drift had ended with it
    assert_eq!(ids(&run()), ["fine"], "the start after it");
    assert_eq!(ids(&run()), ["fine"], "and every other one");
    // The same with a file of one's own that was just taken in: no library knows it yet.
    fs::write(videos.join("file-1.mp4"), FILM).unwrap();
    fs::write(&note, first[0].1.replace("boom", "file-1")).unwrap();
    run();
    assert!(!videos.join("file-1.mp4").exists() && videos.join("boom.mp4").exists() && videos.join("fine.mp4").exists());
    // The person wants it: then it gets another chance.
    fs::write(&note, &first[0].1).unwrap();
    let t = Try::with(dir);
    assert!(t.card("boom").still.is_none());
    t.fine(Ask::Use { item: known("boom"), screen: None });
    t.until("its small picture", |v| v.cards.iter().any(|c| c.item.id == "boom" && c.still.is_some()));
}

#[test]
fn the_end_while_a_small_picture_is_made_is_no_crash() {
    let dir = folder_with("half-drawn", &["a"]);
    let (opened, free) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (told, wait) = (opened.clone(), free.clone());
    let app = start(&dir, move |_| {
        told.store(true, SeqCst);
        while !wait.load(SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        Err("none".into())
    });
    let too = app.clone();
    let watch = thread::spawn(move || too.watch());
    while !opened.load(SeqCst) {
        thread::sleep(Duration::from_millis(5));
    }
    app.end(watch).unwrap();
    assert!(!dir.join("starting.json").exists());
    free.store(true, SeqCst);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_wallpaper_removed_on_another_computer_takes_its_film_along() {
    let dir = folder_with("removed-there", &["gone", "stays"]);
    let mut lib = Library::load(&dir.join("library.json")).unwrap();
    let mut there = lib.shared();
    let gone = there.find("gone").unwrap();
    (gone.removed, gone.updated) = (true, gone.updated + 60_000);
    lib.merge(there);
    lib.save(&dir.join("library.json")).unwrap();
    let app = start(&dir, |_| Err("none".into()));
    app.empty_bin(crate::store::now() + 120_000);
    let film = |id: &str| dir.join("videos").join(format!("{id}.mp4")).exists();
    assert!(!film("gone"), "nobody could see it or delete it");
    assert!(film("stays"));
    fs::remove_dir_all(&dir).unwrap();
}

/// The program of the dock is gone, but the dock was not removed the normal way.
#[test]
fn deleting_the_library_keeps_the_note_of_how_the_taskbar_was() {
    let dir = folder("forget");
    let docks = ["taskbar.json", "dock.json", "island.json", "taskbar.damaged.json", "dock.damaged.json", "island.damaged.json", "island-muted.json", "island-muted.tmp", "island-version.json", "island-version.tmp", "island-buttons.dat", "island-buttons.tmp", "island-buttons-damaged.dat", "widgets.json", "widgets.tmp", "widgets.damaged.json", "taskbar-window.json", "taskbar-changes.bak", "taskbar-crash.txt"];
    docks.iter().chain(&["library.json"]).for_each(|name| fs::write(dir.join(name), "[]").unwrap());
    fs::create_dir(dir.join("island-icons")).unwrap();
    fs::write(dir.join("taskbar-changes.json"), r#"[{"what":"autohide","at":1,"before":[]}]"#).unwrap();
    app::wipe(&dir, false).unwrap();
    assert!(!dir.join("library.json").exists());
    assert!(docks.iter().chain(&["taskbar-changes.json", "island-icons"]).all(|name| dir.join(name).exists()), "the taskbar still hides");
    fs::write(dir.join("taskbar-changes.json"), "[]").unwrap();
    app::wipe(&dir, false).unwrap();
    assert!(!dir.exists(), "nothing is changed any more, so everything goes");
}

/// Somebody has moved the data folder to another disk, and a link leads to it. Drift goes with its library, the dock stays.
#[test]
fn deleting_the_library_leaves_a_linked_folder_to_the_dock() {
    let all = folder("link");
    let (real, link) = (all.join("real"), all.join("data"));
    fs::create_dir_all(&real).unwrap();
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).args([&link, &real]).output().unwrap().status.success());
    ["library.json", "dock.json"].iter().for_each(|name| fs::write(link.join(name), "[]").unwrap());
    app::wipe(&link, true).unwrap();
    assert!(link.join("dock.json").exists() && !real.join("library.json").exists());
    fs::remove_file(real.join("dock.json")).unwrap();
    app::wipe(&link, true).unwrap();
    assert!(!link.exists(), "nothing is in it any more");
    fs::remove_dir_all(&all).unwrap();
}

/// `videos` can be a link to the folder where a browser puts its downloads.
#[test]
fn only_half_files_of_drift_itself_are_deleted_at_the_start() {
    let dir = folder("part");
    let mine = ["videos/commons-12.3.part", "videos/own-1f.0.part", "videos/file-17.part", "stills/pixabay-9.part", "stills/ridgeline-7.part"];
    let others = ["videos/Our holiday.mkv.part", "videos/k3Xw9a.mp4.part", "videos/setup.part", "videos/file-17.zip.part"];
    ["videos", "stills"].iter().for_each(|name| fs::create_dir_all(dir.join(name)).unwrap());
    mine.iter().chain(&others).for_each(|name| fs::write(dir.join(name), "half").unwrap());
    start(&dir, |_| Err("none".into()));
    let left: Vec<&&str> = mine.iter().chain(&others).filter(|name| dir.join(name).exists()).collect();
    assert_eq!(left, others.iter().collect::<Vec<_>>());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_lock_screen_follows_the_main_screen_and_the_old_picture_comes_back() {
    let t = Try::new("lock");
    let there = || String::from_utf8_lossy(&t.fake.lock.lock().unwrap().0).to_string();
    let lock = || t.view.borrow().lock.clone();
    let old = String::from_utf8_lossy(OLD).to_string();
    t.put("a", None);
    assert!(!lock().on && there() == old && !t.dir.join("lock").exists(), "off at first");
    *t.fake.turns.lock().unwrap() = true;
    t.fine(Ask::LockScreen { on: true });
    let first = there();
    assert!(first.contains("drift-") && lock().on && lock().old && lock().turns, "{first}, {:?}", lock());
    assert_eq!((t.saved().lock.shows.as_str(), t.files("lock").len()), ("a", 2), "the old picture and the new one");
    assert_eq!(fs::read(t.dir.join("lock").join("before.png")).unwrap(), OLD);
    assert!(t.view.borrow().changes.iter().any(|c| c.contains("lock screen")));

    let soon = |what: &str, good: &dyn Fn() -> bool| {
        let end = Instant::now() + LONG;
        while !good() {
            assert!(Instant::now() < end, "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    t.put("b", Some("tall"));
    t.put("c", Some("wide"));
    soon("the next wallpaper", &|| t.saved().lock.shows == "c");
    assert!(there() != first && t.files("lock").len() == 2, "{:?}", t.files("lock"));

    // Off: the last one stays. On again with the same wallpaper: it is there already, and the old one is still the person's.
    let last = there();
    assert!(t.fine(Ask::LockScreen { on: false }).contains("stays"));
    t.put("d", None);
    thread::sleep(Duration::from_millis(1500));
    assert!(there() == last && lock().old && !lock().on);
    t.put("c", None);
    t.fine(Ask::LockScreen { on: true });
    assert_eq!((there(), fs::read(t.dir.join("lock").join("before.png")).unwrap()), (last, OLD.to_vec()));

    t.fine(Ask::LockBack);
    assert!(there() == old && !t.dir.join("lock").exists());
    assert_eq!(t.saved().lock, Default::default());
}

#[test]
fn a_lock_screen_that_windows_refuses_is_said_and_not_kept_on() {
    let t = Try::new("lock-no");
    t.put("a", None);
    t.fake.lock.lock().unwrap().1 = true;
    assert_eq!(t.ask(Ask::LockScreen { on: true }), (false, REFUSED.into()));
    t.until("the line about it", |v| v.lock.problem == REFUSED && !v.lock.on && !v.lock.old);
    t.fine(Ask::LockSettings);
    assert_eq!(t.fake.opened.lock().unwrap().last().unwrap(), "ms-settings:lockscreen");
    // Later it refuses only the next picture: the switch stays on, and the one from before is still offered.
    t.fake.lock.lock().unwrap().1 = false;
    t.fine(Ask::LockScreen { on: true });
    t.fake.lock.lock().unwrap().1 = true;
    t.put("b", None);
    t.until("the line about the next one", |v| v.lock.problem == REFUSED && v.lock.on && v.lock.old);
    assert_eq!(t.files("lock").len(), 2, "the old picture and the newest one");
    assert_eq!(t.ask(Ask::LockBack), (false, REFUSED.into()));
    assert!(t.view.borrow().lock.old, "it can be tried again");
}

#[test]
fn a_picture_chosen_in_windows_is_kept_before_the_next_wallpaper_takes_its_place() {
    let t = Try::new("lock-chosen");
    t.put("a", None);
    t.fine(Ask::LockScreen { on: true });
    t.fake.lock.lock().unwrap().0 = b"holiday".to_vec();
    t.put("b", None);
    t.until("the next one", |v| v.lock.old && !v.lock.turns && t.saved().lock.shows == "b");
    assert_ne!(t.fake.lock.lock().unwrap().0, b"holiday");
    // The problem with one wallpaper is over when the one that is there comes back.
    t.fake.lock.lock().unwrap().1 = true;
    t.put("c", None);
    t.until("the line", |v| v.lock.problem == REFUSED);
    t.put("b", None);
    t.until("no line", |v| v.lock.problem.is_empty());
    t.fake.lock.lock().unwrap().1 = false;
    t.fine(Ask::LockBack);
    // The invented Windows gives every picture but the first one another name.
    assert!(String::from_utf8_lossy(&t.fake.lock.lock().unwrap().0).contains("before."));
}

#[test]
fn a_picture_that_windows_takes_late_is_never_kept_as_the_persons() {
    let t = Try::new("lock-late");
    let tried = || t.files("lock").into_iter().find(|f| f.contains("drift-")).unwrap();
    let refused = |id: &str, before: String| {
        t.put(id, None);
        let end = Instant::now() + LONG;
        // The file from before goes when Windows has refused the new one.
        while tried() == before {
            assert!(Instant::now() < end, "{id}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    t.put("a", None);
    t.fine(Ask::LockScreen { on: true });
    t.fake.lock.lock().unwrap().1 = true;
    refused("b", tried());
    // Now it comes after all, saved anew as Windows does, and the one after it is refused.
    let (file, copy) = (t.dir.join("lock").join(tried()), t.dir.join("copy.jpg"));
    drift_engine::ridgeline(&file, 320, 180, 12.0).unwrap();
    drift_engine::still(&file, &copy, 320).unwrap();
    t.fake.lock.lock().unwrap().0 = fs::read(&copy).unwrap();
    refused("c", tried());
    t.fake.lock.lock().unwrap().1 = false;
    t.put("d", None);
    t.until("the next one", |_| t.saved().lock.shows == "d");
    assert_eq!(fs::read(t.dir.join("lock").join("before.png")).unwrap(), OLD);
    t.fine(Ask::LockBack);
    assert_eq!(t.fake.lock.lock().unwrap().0, OLD);
}

#[test]
fn the_only_copy_of_the_old_picture_is_never_deleted() {
    let mut t = Try::new("lock-stuck");
    t.put("a", None);
    t.fine(Ask::LockScreen { on: true });
    t.fake.lock.lock().unwrap().1 = true;
    let text = t.fine(Ask::RemoveAll { keys: true, library: true });
    assert!(text.contains("before.png"), "{text}");
    t.end();
    assert_eq!(fs::read(t.dir.join("lock").join("before.png")).unwrap(), OLD);
}

#[test]
fn removing_everything_leaves_a_lock_screen_of_the_persons_own() {
    for (name, chosen, turns) in [("lock-gone", false, false), ("lock-spot", false, true), ("lock-own", true, false)] {
        let mut t = Try::new(name);
        t.put("a", None);
        *t.fake.turns.lock().unwrap() = turns;
        t.fine(Ask::LockScreen { on: true });
        if chosen {
            t.fake.lock.lock().unwrap().0 = b"holiday".to_vec();
        }
        let text = t.fine(Ask::RemoveAll { keys: true, library: false });
        assert_eq!(text.contains("Choose your lock screen picture again"), turns, "{text}");
        t.end();
        assert_eq!(t.fake.lock.lock().unwrap().0, if chosen { b"holiday".to_vec() } else { OLD.to_vec() });
        assert!(!t.dir.join("lock").exists());
    }
}
