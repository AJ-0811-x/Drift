//! Drift's wallpaper on the lock screen: a still picture of what the main screen shows. Off until the person wants it. Windows makes a copy of
//! every picture it takes, and the one from before Drift stays in a folder here, so that it can go back.
use super::*;
use crate::talk::LockScreen;
use sha2::{Digest, Sha256};
use windows::{core::HSTRING, Storage::StorageFile, Storage::Streams::DataReader, System::UserProfile::LockScreen as Windows};

pub const REFUSED: &str = "Windows did not take the picture";
const NO_PICTURE: &str = "Drift can't make a still picture of this wallpaper";
const UNREADABLE: &str = "Drift could not keep a copy of your lock screen picture, so nothing was changed";
const GONE: &str = "Your old picture is no longer there. Choose one in Windows Settings";
pub const FOLDER: &str = "lock";
/// So long Windows may take to show a new picture.
const WAIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// No lock screen needs a longer side than this.
const MOST: f32 = 7680.0;

/// The lock screen of Windows. Tests have one of their own.
pub struct Hand {
    /// The picture that is there now.
    pub now: Box<dyn Fn() -> Res<Vec<u8>> + Send + Sync>,
    pub set: Box<dyn Fn(&Path) -> Res<()> + Send + Sync>,
    /// Windows changes the picture by itself: Spotlight or a slideshow. No app can switch that on again.
    pub turns: Box<dyn Fn() -> bool + Send + Sync>,
}

/// What belongs to it in the library. Never synced.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lock {
    pub on: bool,
    /// The id of the wallpaper whose picture is there.
    pub shows: String,
    /// How Drift knows its own picture again. Empty: Drift has changed nothing.
    pub mine: String,
    /// Before Drift, Windows changed the picture by itself.
    pub turned: bool,
}

/// What went wrong last, so that it is not tried again every second.
pub struct Problem {
    shows: String,
    at: Instant,
    text: &'static str,
}

impl Hand {
    pub fn real() -> Hand {
        Hand { now: Box::new(|| now_there().map_err(|e| e.message())), set: Box::new(|file| set(file).map_err(|e| e.message())), turns: Box::new(turns) }
    }

    /// Done only when Windows really shows it. That is not our file but a copy of its own, with other bytes.
    fn swap(&self, file: &Path) -> Res<Vec<u8>> {
        let before = (self.now)()?;
        let new = fs::read(file).map_err(|e| e.to_string())?;
        (self.set)(file)?;
        let end = Instant::now() + WAIT;
        loop {
            if let Some(now) = (self.now)().ok().filter(|now| *now != before || *now == new) {
                return Ok(now);
            }
            if Instant::now() >= end {
                // The same picture was there already, as after a crash at this very moment.
                return if same(file, &before) { Ok(before) } else { Err("the picture from before is still there".into()) };
            }
            thread::sleep(Duration::from_millis(200));
        }
    }

    /// The picture that is there, when it is Drift's own and not one that the person has chosen since then.
    fn shows(&self, dir: &Path, lock: &Lock) -> Res<Option<Vec<u8>>> {
        let tried = files(dir, "drift-");
        if lock.mine.is_empty() && tried.is_empty() {
            return Ok(None);
        }
        let now = (self.now)()?;
        // By its look too: after a crash there is no mark yet, and Windows can take a picture later than Drift waits for it.
        Ok((mark_of(&now) == lock.mine || tried.iter().any(|f| same(f, &now))).then_some(now))
    }

    /// The last thing Drift does here.
    pub fn undo(&self, dir: &Path, lock: &Lock) -> Res<()> {
        if self.shows(dir, lock)?.is_some() {
            self.swap(&old(dir).ok_or(GONE)?)?;
        }
        let _ = fs::remove_dir_all(dir.join(FOLDER));
        Ok(())
    }
}

fn now_there() -> windows::core::Result<Vec<u8>> {
    let stream = Windows::GetImageStream()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn set(file: &Path) -> windows::core::Result<()> {
    Windows::SetImageFileAsync(&StorageFile::GetFileFromPathAsync(&HSTRING::from(file))?.join()?)?.join()
}

fn turns() -> bool {
    const PLACE: &str = r"Software\Microsoft\Windows\CurrentVersion";
    [("ContentDeliveryManager", "RotatingLockScreenEnabled"), ("Lock Screen", "SlideshowEnabled")]
        .iter()
        .any(|(key, name)| matches!(changes::read(&format!(r"{PLACE}\{key}"), name), Ok(Some((_, data))) if data.first() == Some(&1)))
}

/// Is this the picture in our file, only saved anew?
fn same(file: &Path, picture: &[u8]) -> bool {
    let look = file.with_file_name("look.part");
    let same = fs::write(&look, picture).is_ok() && drift_engine::alike(file, &look);
    let _ = fs::remove_file(&look);
    same
}

fn mark_of(picture: &[u8]) -> String {
    Sha256::digest(picture).iter().map(|b| format!("{b:02x}")).collect()
}

fn files(dir: &Path, start: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(dir.join(FOLDER)).into_iter().flatten().flatten().map(|f| f.path());
    all.filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(start))).collect()
}

/// The picture from before Drift.
pub fn old(dir: &Path) -> Option<PathBuf> {
    files(dir, "before.").pop()
}

fn keep(dir: &Path, picture: &[u8]) -> std::io::Result<()> {
    let part = dir.join(FOLDER).join("keep.part");
    fs::create_dir_all(dir.join(FOLDER))?;
    drift_common::put(&part, picture)?;
    let to = part.with_file_name(format!("before.{}", load::kind(&part).unwrap_or("jpg")));
    fs::rename(&part, &to)?;
    files(dir, "before.").iter().filter(|f| **f != to).try_for_each(fs::remove_file)
}

/// The longer side of a picture of this size that fills the whole screen. 0 by 0: not known yet.
fn longest((w, h): (u32, u32), (wide, high): (u32, u32)) -> u32 {
    if w == 0 || h == 0 {
        return wide.max(high);
    }
    let scale = (wide as f32 / w as f32).max(high as f32 / h as f32);
    (w.max(h) as f32 * scale).ceil().min(MOST) as u32
}

impl App {
    pub(super) fn lock_view(&self, lock: &Lock) -> LockScreen {
        let changed = !lock.mine.is_empty();
        LockScreen {
            on: lock.on,
            changed,
            old: changed && old(&self.dir).is_some(),
            turns: if changed { lock.turned } else { (self.world.lock.turns)() },
            problem: self.lock_problem.lock().unwrap().as_ref().map(|p| p.text.into()).unwrap_or_default(),
        }
    }

    /// The main screen: the id of what it shows, and its size.
    fn lock_wish(&self, lib: &Library, here: &HashSet<String>) -> Option<(String, (u32, u32))> {
        let screens = self.screens.lock().unwrap().clone();
        let main = screens.iter().find(|s| notes::main(s)).or(screens.first())?;
        Some((lib.shown(&main.key, |id| here.contains(id)).into(), (main.at[2] as u32, main.at[3] as u32)))
    }

    /// Once a second: has the wallpaper changed?
    pub(super) fn lock_follow(self: &Arc<Self>, here: &HashSet<String>) {
        if !self.shelf.lock().unwrap().lib.lock.on {
            return;
        }
        let lib = self.shelf.lock().unwrap().lib.clone();
        let Some((id, _)) = self.lock_wish(&lib, here) else { return };
        if id == lib.lock.shows {
            // Back to the one that is there: what went wrong with another one is over.
            let over = self.lock_problem.lock().unwrap().take().is_some();
            return if over { self.show_state() };
        }
        let waits = self.lock_problem.lock().unwrap().as_ref().is_some_and(|p| p.shows == id && p.at.elapsed() < AGAIN);
        if waits || self.lock_busy.swap(true, SeqCst) {
            return;
        }
        let app = self.clone();
        thread::spawn(move || {
            let one = app.locking.lock().unwrap();
            // It can have been switched off while this one waited.
            if app.shelf.lock().unwrap().lib.lock.on && !app.leaving.load(SeqCst) {
                let _ = app.lock_put();
                app.show_state();
            }
            drop(one);
            app.lock_busy.store(false, SeqCst);
        });
    }

    /// Puts a still picture of the wallpaper there. `locking` is held.
    fn lock_put(&self) -> Res<()> {
        let lib = self.shelf.lock().unwrap().lib.clone();
        let (id, size) = self.lock_wish(&lib, &self.here(&lib, &self.files())).ok_or(NO_PICTURE)?;
        let problem = self.lock_new(&lib, &id, size).err().map(|(text, why)| {
            log(&self.dir, &format!("Lock screen, {id}: {text}: {why}"));
            Problem { shows: id, at: Instant::now(), text }
        });
        let text = problem.as_ref().map(|p| p.text);
        *self.lock_problem.lock().unwrap() = problem;
        text.map_or(Ok(()), |t| Err(t.into()))
    }

    /// Is Drift's picture there? If not, it is the person's, perhaps chosen a minute ago, and a copy comes before anything else.
    fn lock_keep(&self, lock: &Lock) -> Res<()> {
        let hand = &self.world.lock;
        if let Some(ours) = hand.shows(&self.dir, lock)? {
            let mark = mark_of(&ours);
            if mark != lock.mine {
                // It came late. Its mark is saved now, because its file goes with the next try. Of which wallpaper it is, nobody knows any more.
                self.note(|lib| (lib.lock.shows, lib.lock.mine) = (String::new(), mark));
            }
            return Ok(());
        }
        let (turned, picture) = ((hand.turns)(), (hand.now)()?);
        if picture.is_empty() {
            return Err("an empty picture".into());
        }
        keep(&self.dir, &picture).map_err(|e| e.to_string())?;
        self.note(|lib| lib.lock = Lock { on: lib.lock.on, turned, ..Default::default() });
        Ok(())
    }

    fn lock_new(&self, lib: &Library, id: &str, size: (u32, u32)) -> Result<(), (&'static str, String)> {
        let hand = &self.world.lock;
        if id == lib.lock.shows && mark_of(&(hand.now)().map_err(|why| (UNREADABLE, why))?) == lib.lock.mine {
            return Ok(());
        }
        // Not yet called drift-: until it is offered to Windows, a picture that looks like it is the person's.
        let made = self.dir.join(FOLDER).join("next.jpg");
        self.folder(&made);
        let drawn = match lib.get(id).and_then(|i| Some((i, self.file(i)?))) {
            // A decoder has crashed on it.
            Some(_) if self.trial.lock().unwrap().blank.iter().any(|b| b == id) => Err("left out".into()),
            Some((item, file)) => {
                self.draws(id, true);
                let drawn = (self.world.still)(&file, &made, longest((item.width, item.height), size));
                self.draws(id, false);
                drawn.map(drop)
            }
            None => (self.world.ridgeline)(&made, size.0, size.1, half_hour() as f32 / 2.0 + 0.25),
        };
        drawn.map_err(|why| (NO_PICTURE, why))?;
        // Only now: drawing takes seconds, and another picture can come there meanwhile.
        self.lock_keep(&lib.lock).map_err(|why| (UNREADABLE, why))?;
        // A new name each time: Windows can hold on to one that it knows.
        let new = made.with_file_name(format!("drift-{}.jpg", now()));
        fs::rename(&made, &new).map_err(|e| (NO_PICTURE, e.to_string()))?;
        let done = hand.swap(&new);
        files(&self.dir, "drift-").iter().filter(|f| **f != new).for_each(|f| drop(fs::remove_file(f)));
        let there = done.map_err(|why| (REFUSED, why))?;
        self.note(|lib| (lib.lock.shows, lib.lock.mine) = (id.into(), mark_of(&there)));
        Ok(())
    }

    pub(super) fn lock_screen(&self, on: bool) -> Res<String> {
        let _one = self.locking.lock().unwrap();
        *self.lock_problem.lock().unwrap() = None;
        if !on {
            return self.change(|lib| {
                lib.lock.on = false;
                Ok(if lib.lock.mine.is_empty() { "Saved" } else { "The last picture stays on the lock screen" }.into())
            });
        }
        self.change(|lib| {
            lib.lock.on = true;
            Ok(())
        })?;
        if let Err(why) = self.lock_put() {
            self.change(|lib| {
                lib.lock.on = false;
                Ok(())
            })?;
            return Err(why);
        }
        self.show_state();
        Ok("Your wallpaper is on the lock screen".into())
    }

    /// Switches it off too, or the old picture would be gone with the next wallpaper.
    pub(super) fn lock_back(&self) -> Res<String> {
        let _one = self.locking.lock().unwrap();
        let file = old(&self.dir).ok_or(GONE)?;
        if let Err(why) = self.world.lock.swap(&file) {
            log(&self.dir, &format!("Lock screen, the old picture: {why}"));
            return Err(REFUSED.into());
        }
        *self.lock_problem.lock().unwrap() = None;
        self.change(|lib| {
            lib.lock = Lock::default();
            Ok(())
        })?;
        let _ = fs::remove_dir_all(self.dir.join(FOLDER));
        Ok("Your old picture is back on the lock screen".into())
    }

    /// Before Drift goes for good. Answer: what the person has to know about it.
    pub(super) fn lock_leave(&self) -> Option<String> {
        let _one = self.locking.lock().unwrap();
        let lock = self.shelf.lock().unwrap().lib.lock.clone();
        let done = self.world.lock.undo(&self.dir, &lock);
        if let Err(why) = &done {
            log(&self.dir, &format!("Lock screen, the old picture: {why}"));
        }
        self.note(|lib| if done.is_ok() { lib.lock = Lock::default() } else { lib.lock.on = false });
        match (done, old(&self.dir)) {
            (Ok(()), _) => (lock.turned && !lock.mine.is_empty()).then(|| "Choose your lock screen picture again in Windows Settings.".into()),
            (Err(_), Some(file)) => Some(format!("Windows did not take your old lock screen picture. It stays in {}", file.display())),
            (Err(_), None) => Some("Choose another lock screen picture in Windows Settings.".into()),
        }
    }
}

/// The same for the command, when no Drift runs.
pub fn leave(dir: &Path, hand: &Hand) -> Res<()> {
    let file = dir.join("library.json");
    // Only looked at: a library that cannot be read is none of this command's business.
    let Some(mut lib) = fs::read(&file).ok().and_then(|t| serde_json::from_slice::<Library>(&t).ok()) else { return Ok(()) };
    hand.undo(dir, &lib.lock).map_err(|why| format!("The lock screen keeps Drift's picture. Choose another one in Windows Settings. ({why})"))?;
    if lib.lock == Lock::default() {
        return Ok(());
    }
    lib.lock = Lock::default();
    lib.save(&file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_fills_the_screen_whatever_its_shape() {
        assert_eq!(longest((3840, 2160), (2560, 1440)), 2560);
        assert_eq!(longest((2160, 3840), (2560, 1440)), 4552, "an upright film on a wide screen: 2560 wide, and what is above and below is cut off");
        assert_eq!(longest((3440, 1440), (1920, 1080)), 2580);
        assert_eq!(longest((0, 0), (1080, 1920)), 1920);
        assert_eq!(longest((10, 9000), (3840, 2160)), 7680);
    }

    #[test]
    fn it_is_only_done_when_windows_shows_it() {
        let dir = std::env::temp_dir().join(format!("drift-lock-{}", std::process::id()));
        fs::create_dir_all(dir.join(FOLDER)).unwrap();
        let file = |name: &str| dir.join(FOLDER).join(name);
        drift_engine::ridgeline(&file("noon.jpg"), 320, 180, 12.0).unwrap();
        drift_engine::ridgeline(&file("night.jpg"), 320, 180, 0.0).unwrap();
        let there = Arc::new(Mutex::new(fs::read(file("noon.jpg")).unwrap()));
        let (show, save, copy) = (there.clone(), there.clone(), file("windows.jpg"));
        // Saves every picture anew, as Windows does.
        let good = Hand {
            now: Box::new(move || Ok(show.lock().unwrap().clone())),
            set: Box::new(move |f| {
                drift_engine::still(f, &copy, 320)?;
                *save.lock().unwrap() = fs::read(&copy).unwrap();
                Ok(())
            }),
            turns: Box::new(|| false),
        };
        let night = good.swap(&file("night.jpg")).unwrap();
        assert_ne!(night, fs::read(file("night.jpg")).unwrap(), "a copy with other bytes");
        assert_eq!(good.swap(&file("night.jpg")), Ok(night.clone()), "the same one again is no refusal");
        let deaf = Hand { now: Box::new(move || Ok(night.clone())), set: Box::new(|_| Ok(())), turns: Box::new(|| false) };
        assert!(deaf.swap(&file("noon.jpg")).is_err(), "Windows said yes and did nothing");
        fs::remove_dir_all(dir).unwrap();
    }

    /// Changes the real lock screen for some seconds and puts the picture from before back. Only by hand. DRIFT_LOCK: an empty folder for the copy.
    #[test]
    #[ignore]
    fn on_the_real_lock_screen() {
        let dir = PathBuf::from(std::env::var("DRIFT_LOCK").unwrap());
        let hand = Hand::real();
        let before = (hand.now)().unwrap();
        keep(&dir, &before).unwrap();
        println!("Windows changes it by itself: {}", (hand.turns)());
        let tried: Vec<Res<String>> = [12.0, 0.0].iter().enumerate().map(|(i, hour)| {
            let file = dir.join(FOLDER).join(format!("drift-{i}.jpg"));
            drift_engine::ridgeline(&file, 2560, 1440, *hour)?;
            let start = Instant::now();
            let there = hand.swap(&file)?;
            Ok(format!("taken after {} ms, the same to look at: {}, twice the same bytes: {}", start.elapsed().as_millis(), same(&file, &there), (hand.now)()? == there))
        }).collect();
        println!("{tried:#?}");
        let back = hand.swap(&old(&dir).unwrap());
        assert!(back.as_ref() == Ok(&before), "the copy is in {}: {:?}", dir.display(), back.map(|b| b.len()));
        assert!(tried.iter().all(Result::is_ok));
    }
}
