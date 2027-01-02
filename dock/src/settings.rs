//! What the person chose for the taskbar: reading it, checking it, changing the taskbar with it, and saving it. There is no window in here.
use drift_common::{
    changes::{Changes, What, ALL},
    now, save_wish, saved_wish, Parts, Request, Res, Trial, Wish,
};
use drift_island::Settings as Shows;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{channel, Receiver, Sender, TryRecvError},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE};

/// What can be on the dock: its name, a line about it, and its switch. The settings show the first one only with two screens or more.
pub const PARTS: [(&str, &str, fn(&mut Parts) -> &mut bool); 6] = [
    (EVERYWHERE, "", |p| &mut p.everywhere),
    ("Start", "", |p| &mut p.start),
    ("Recycle Bin", "", |p| &mut p.bin),
    ("Arrow for hidden icons", "", |p| &mut p.arrow),
    ("Wi-Fi, sound and battery", "", |p| &mut p.signs),
    ("Date and time", "", |p| &mut p.clock),
];

pub const EVERYWHERE: &str = "Same apps on every screen";

/// A wish, and where the answer goes: the problem, if there is one.
pub type Ask = (Wish, Sender<Option<String>>);

/// A change to Windows: its name, and the question that comes before it.
pub struct Word {
    pub what: What,
    pub name: String,
    pub question: Question,
}

pub struct Question {
    pub title: String,
    pub text: String,
    pub yes: String,
    /// The person can also try it for some minutes. See TRY_MINUTES.
    pub can_try: bool,
}

pub struct Settings {
    dir: PathBuf,
    pub changes: Changes,
    wish: Mutex<Wish>,
    /// While a look is on trial: what comes back, and when.
    trying: Mutex<Option<(Wish, u64)>>,
    /// To the engine. Without this it puts everything back and ends the app.
    tell: Mutex<Option<Sender<Ask>>>,
    busy: AtomicBool,
    /// Called after every change. The windows look again at what is true, and at when a trial ends.
    changed: fn(),
}

impl Settings {
    /// Reads what was chosen last. A trial never outlives the program, so the file is written again without it. The other thing is for the engine.
    pub fn open(dir: PathBuf, changes: Changes, changed: fn()) -> (Settings, Receiver<Ask>) {
        drift_common::wait_for(&dir.join("taskbar.json"));
        let mut wish = saved_wish(&dir);
        // It only says that the temperatures were in the bar before there were widgets. A new computer never had them there.
        wish.parts.heat &= dir.join("taskbar.json").exists();
        let _ = save_wish(&dir, &wish, None, None);
        if changes.startup_on() {
            let _ = changes.set_startup(true); // the entry can still open an older program, for example the one that came with Drift
        }
        let (tell, asks) = channel();
        let _ = tell.send((wish.clone(), channel().0));
        let (wish, tell) = (Mutex::new(wish), Mutex::new(Some(tell)));
        (Settings { dir, changes, wish, trying: Default::default(), tell, busy: Default::default(), changed }, asks)
    }

    /// What is on now, also while it is only on trial.
    pub fn current(&self) -> Wish {
        self.wish.lock().unwrap().clone()
    }

    /// When the trial ends, if there is one.
    pub fn trial(&self) -> Option<u64> {
        self.trying.lock().unwrap().as_ref().map(|(_, until)| *until)
    }

    /// Changes the taskbar and remembers it. After a problem everything is as it was. For the minutes see Request.
    /// The file keeps the look from before until the new one is kept, so a trial also ends when the program does.
    pub fn set(&self, new: Wish, minutes: Option<f64>) -> Res<()> {
        if !new.valid() {
            return Err("Drift Taskbar does not know this look.".into());
        }
        if self.busy.swap(true, SeqCst) {
            return Err("Drift Taskbar is busy. Try again.".into());
        }
        let old = self.current();
        let result = self.ask(&new);
        let before = self.trying.lock().unwrap().clone();
        let (wish, trying) = match (&result, minutes) {
            (Err(_), _) => {
                let _ = self.ask(&old);
                (old, before)
            }
            (_, None) => (new, before),
            (_, Some(m)) if m > 0.0 => (new, Some((before.map_or(old, |b| b.0), now() + (m * 60_000.0) as u64))),
            _ => (new, None),
        };
        let trying = trying.filter(|(back, _)| *back != wish); // nothing to go back to
        let trial = trying.as_ref().map(|(_, until)| Trial { wish: wish.clone(), until: *until });
        let kept = trying.as_ref().map_or(&wish, |(back, _)| back);
        let _ = std::fs::create_dir_all(&self.dir); // somebody can have deleted it meanwhile
        let saved = save_wish(&self.dir, kept, trial.as_ref(), result.as_ref().err().map(String::as_str));
        *self.trying.lock().unwrap() = trying;
        *self.wish.lock().unwrap() = wish;
        self.busy.store(false, SeqCst);
        (self.changed)();
        result.and(saved)
    }

    /// What is on trial stays for good.
    pub fn keep(&self) -> Res<()> {
        self.set(self.current(), Some(0.0))
    }

    /// Call this at the time that trial() tells. What was there before comes back. False while the trial is still on.
    pub fn time_up(&self) -> bool {
        let Some((back, until)) = self.trying.lock().unwrap().clone() else { return true };
        if now() < until {
            return false; // a timer can be early
        }
        let done = self.set(back.clone(), Some(0.0)).is_ok();
        if !done {
            *self.trying.lock().unwrap() = Some((back, now() + 5_000)); // Explorer was busy
            (self.changed)();
        }
        done
    }

    /// Also false when the person turned it off in Task Manager.
    pub fn startup(&self) -> bool {
        self.changes.startup_on()
    }

    pub fn set_startup(&self, on: bool) -> Res<()> {
        let _ = std::fs::create_dir_all(&self.dir);
        let done = self.changes.set_startup(on);
        (self.changed)();
        done
    }

    /// A wish from Drift, which has asked the person already. True when it is done.
    pub fn request(&self, text: &[u8]) -> bool {
        request(text, &self.current()).is_some_and(|r| self.set(r.wish, r.minutes).is_ok())
    }

    /// False once the program is on its way out.
    pub fn works(&self) -> bool {
        self.tell.lock().unwrap().is_some()
    }

    /// The engine puts everything back and ends the program.
    pub fn close(&self) {
        self.tell.lock().unwrap().take();
    }

    /// Asks the engine and waits for its answer.
    fn ask(&self, wish: &Wish) -> Res<()> {
        let (reply, answer) = channel();
        let sent = self.tell.lock().unwrap().as_ref().is_some_and(|t| t.send((wish.clone(), reply)).is_ok());
        let start = Instant::now();
        while sent && start.elapsed() < Duration::from_secs(15) {
            match answer.try_recv() {
                Ok(problem) => return problem.map_or(Ok(()), Err),
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => unsafe {
                    // Lets through what Windows sends meanwhile. Explorer can be waiting for this window.
                    let mut m: MSG = std::mem::zeroed();
                    PeekMessageW(&mut m, null_mut(), 0, 0, PM_NOREMOVE);
                    thread::sleep(Duration::from_millis(5));
                },
            }
        }
        Err("The taskbar does not answer. Try again.".into())
    }
}

/// What the person has to agree to before this wish: the changes to Windows that are not there yet. Empty when there is nothing to ask.
pub fn missing(on: &[What], new: &Wish) -> Vec<What> {
    let glass = new.look == "glass"; // hides the taskbar in its own way, and asks for that in its own words
    let wants = [(What::Taskbar, !glass && new.look != "standard"), (What::AutoHide, !glass && new.autohide), (What::Glass, glass)];
    wants.into_iter().filter(|(what, wanted)| *wanted && !on.contains(what)).map(|(what, _)| what).collect()
}

/// Every change to Windows, with its name and the question that comes before it. The same words as in the dry run, from changes.rs.
pub fn words(changes: &Changes) -> Vec<Word> {
    let all = changes.describe(&[]);
    let all = all.as_array().map(Vec::as_slice).unwrap_or_default();
    let word = |what: What| {
        let c = all.iter().find(|c| c["id"] == json!(what))?;
        let lines: Vec<&str> = c["lines"].as_array()?.iter().filter_map(Value::as_str).collect();
        let text = |name: &str| c[name].as_str().unwrap_or_default().to_string();
        let question = Question { title: text("ask"), text: lines.join("\n\n"), yes: text("yes"), can_try: what.temporary() };
        Some(Word { what, name: text("name"), question })
    };
    ALL.into_iter().filter_map(word).collect()
}

/// What the island may show. A file of its own: a look on trial goes back after some minutes, and with it everything in taskbar.json.
pub fn saved_shows(dir: &Path) -> Shows {
    let file = dir.join("island.json");
    drift_common::wait_for(&file);
    std::fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

pub fn save_shows(dir: &Path, shows: &Shows) -> Res<()> {
    let _ = std::fs::create_dir_all(dir);
    drift_common::save_json::<Shows>(dir, "island.json", json!(shows).to_string())
}

/// Reads what Drift sends. A Drift from before 0.5 knows nothing about how Glass moves and what is on it, so that stays as it is.
fn request(text: &[u8], now: &Wish) -> Option<Request> {
    let mut v: Value = serde_json::from_slice(text).ok()?;
    let own = json!(now);
    for part in ["small", "motion", "parts"] {
        v.as_object_mut()?.entry(part).or_insert_with(|| own[part].clone());
    }
    serde_json::from_value(v).ok()
}

/// For uninstalling: a later start leaves the taskbar normal, also one of the older program that came with Drift. Everything else that was
/// chosen stays.
pub fn stay_normal(dir: &Path) {
    let file = dir.join("taskbar.json");
    drift_common::wait_for(&file);
    if file.exists() {
        let _ = save_wish(dir, &Wish { autohide: false, ..saved_wish(dir).with("standard") }, None, None);
    }
}

/// A file that somebody made read only cannot remember anything, and the list of the changes has to.
pub fn writable(dir: &Path) {
    for name in ["taskbar.json", "dock.json", "island.json", "taskbar-changes.json", "taskbar-changes.bak"] {
        let file = dir.join(name);
        if let Some(mut how) = file.metadata().ok().map(|m| m.permissions()).filter(|p| p.readonly()) {
            #[allow(clippy::permissions_set_readonly_false)] // it means everybody on other systems, but not on Windows
            how.set_readonly(false);
            let _ = std::fs::set_permissions(file, how);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drift_common::{saved_problem, saved_trial};

    /// Settings in a folder of their own, and an engine that says yes to every look but "rounded".
    fn place(name: &str) -> (PathBuf, Settings) {
        let dir = std::env::temp_dir().join(format!("drift-settings-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let changes = Changes::open(dir.join("taskbar-changes.json"), true, &ALL, "Drift Taskbar", || true);
        let (settings, asks) = Settings::open(dir.clone(), changes, || {});
        thread::spawn(move || {
            while let Ok((wish, to)) = asks.recv() {
                let _ = to.send((wish.look == "rounded").then(|| "Windows says no.".to_string()));
            }
        });
        (dir, settings)
    }

    fn look(name: &str) -> Wish {
        Wish::default().with(name)
    }

    #[test]
    fn every_switch_changes_one_part_and_together_all_of_them() {
        let mut parts = Parts::default();
        for (n, (.., switch)) in PARTS.iter().enumerate() {
            *switch(&mut parts) = false;
            let left = PARTS.iter().filter(|(.., switch)| *switch(&mut parts)).count();
            assert_eq!(left, PARTS.len() - 1 - n);
        }
        assert_eq!(parts, Parts { start: false, bin: false, heat: true, arrow: false, signs: false, clock: false, everywhere: false, icon: 52 });
    }

    #[test]
    fn a_choice_is_saved_and_a_problem_changes_nothing() {
        let (dir, settings) = place("set");
        settings.set(look("dock"), None).unwrap();
        assert_eq!((settings.current(), saved_wish(&dir)), (look("dock"), look("dock")));
        assert_eq!(settings.set(look("rounded"), None), Err("Windows says no.".into()));
        assert_eq!((settings.current(), saved_wish(&dir)), (look("dock"), look("dock")), "as before");
        assert!(saved_problem(&dir).is_some(), "Drift can read it");
        assert!(settings.set(look("neon"), None).is_err() && settings.current() == look("dock"), "an unknown look");
        std::fs::remove_dir_all(&dir).unwrap();
        settings.set(look("glass"), None).unwrap();
        assert_eq!(saved_wish(&dir), look("glass"), "the folder was gone and is there again");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_trial_ends_and_the_look_from_before_comes_back() {
        let (dir, settings) = place("trial");
        settings.set(look("dock"), None).unwrap();
        settings.set(look("glass"), Some(0.002)).unwrap(); // 0.12 s
        assert_eq!((settings.current(), saved_wish(&dir)), (look("glass"), look("dock")), "a start after a crash is not on trial any more");
        assert!(saved_trial(&dir).is_some() && settings.trial().is_some() && !settings.time_up(), "not over yet");
        thread::sleep(Duration::from_millis(150));
        assert!(settings.time_up() && settings.trial().is_none());
        assert_eq!((settings.current(), saved_wish(&dir)), (look("dock"), look("dock")));
        settings.set(look("glass"), Some(5.0)).unwrap();
        settings.keep().unwrap();
        assert!(settings.trial().is_none() && saved_wish(&dir) == look("glass"), "kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn it_asks_only_for_what_is_new() {
        assert_eq!(missing(&[], &look("glass")), [What::Glass]);
        assert_eq!(missing(&[], &Wish { autohide: true, ..look("dock") }), [What::Taskbar, What::AutoHide]);
        assert!(missing(&[], &look("standard")).is_empty());
        assert!(missing(&[What::Taskbar], &look("rounded")).is_empty(), "the shape was changed before");
        let (dir, settings) = place("ask");
        let words = words(&settings.changes);
        assert_eq!(words.iter().map(|w| w.what).collect::<Vec<_>>(), ALL, "each change has its words");
        let of = |what| &words.iter().find(|w| w.what == what).unwrap().question;
        assert!(of(What::Startup).text.contains("So does uninstalling Drift Taskbar.") && !of(What::Startup).can_try);
        assert!(of(What::Glass).can_try && of(What::Glass).text.contains("uninstall Drift Taskbar"), "in its own name");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_the_island_shows_is_kept_and_a_damaged_file_means_the_usual() {
        let dir = std::env::temp_dir().join(format!("drift-shows-{}", std::process::id()));
        assert_eq!(saved_shows(&dir), Shows::default(), "a new computer");
        let mine = Shows { music: false, meeting: true, ..Shows::default() };
        save_shows(&dir, &mine).unwrap();
        assert_eq!(saved_shows(&dir), mine);
        std::fs::write(dir.join("island.json"), r#"{"music":false}"#).unwrap();
        assert!(saved_shows(&dir).details, "on for somebody who comes from an older version");
        std::fs::write(dir.join("island.json"), r#"{"music":fal"#).unwrap();
        assert_eq!(saved_shows(&dir), Shows::default());
        save_shows(&dir, &mine).unwrap();
        assert!(saved_shows(&dir) == mine && dir.join("island.damaged.json").exists(), "the damaged one is put aside");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_older_drift_does_not_switch_parts_of_the_dock_on_again() {
        let now = Wish { motion: true, parts: Parts { clock: false, ..Parts::default() }, ..look("glass") };
        let got = request(br#"{"look":"dock","autohide":true,"minutes":null}"#, &now).unwrap();
        assert_eq!(got.wish, Wish { look: "dock".into(), autohide: true, ..now.clone() });
        let got = request(br#"{"look":"dock","autohide":false,"motion":false,"minutes":10}"#, &now).unwrap();
        assert!(!got.wish.motion && got.minutes == Some(10.0), "a newer one says what it wants");
        for wrong in ["", "[]", "7", r#"{"autohide":true}"#] {
            assert!(request(wrong.as_bytes(), &now).is_none(), "{wrong}");
        }
    }

    #[test]
    fn after_uninstalling_a_start_is_normal_and_the_other_choices_stay() {
        let (dir, settings) = place("undo");
        let mine = Wish { motion: true, parts: Parts { bin: false, ..Parts::default() }, ..look("glass") };
        settings.set(mine.clone(), None).unwrap();
        stay_normal(&dir);
        assert_eq!(saved_wish(&dir), Wish { look: "standard".into(), ..mine });
        std::fs::remove_dir_all(&dir).unwrap();
        stay_normal(&dir);
        assert!(!dir.exists(), "nothing was chosen, so nothing is written");
    }

    #[test]
    fn a_read_only_file_can_be_written_again() {
        let (dir, settings) = place("readonly");
        let file = dir.join("taskbar.json");
        let mut how = file.metadata().unwrap().permissions();
        how.set_readonly(true);
        std::fs::set_permissions(&file, how).unwrap();
        assert!(settings.set(look("dock"), None).is_err() && settings.current() == look("dock"), "the look is there, and it says that it is not saved");
        writable(&dir);
        settings.set(look("glass"), None).unwrap();
        assert_eq!(saved_wish(&dir), look("glass"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
