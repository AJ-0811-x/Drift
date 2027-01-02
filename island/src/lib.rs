//! The Dynamic Island of Drift Taskbar: a black pill at the top of the main screen, only while there is something to say.
mod claude;
mod draw;
mod face;
mod ical;
#[path = "../../dock/src/look.rs"]
mod look;
mod now;
pub mod own;
#[cfg(test)]
mod pictures;
mod place;
mod show;
#[allow(non_upper_case_globals)] // the names are those of Windows
mod speak;
mod stage;
mod watch;
mod window;

// The macro that makes COM objects looks for the package windows_core. It is the same as windows::core, so no other package is needed.
extern crate self as windows_core;
use serde::{Deserialize, Serialize};
use std::sync::{mpsc, LazyLock};
#[allow(unused_imports)]
use windows::core::*;
pub use claude::{has_t3, watch as read_claude, Agent, Does, Limits};
pub use now::Meeting;
pub use show::Thing;
pub use watch::{add_calendar, calendars, reach, remove_calendar, sources, Calendar, Reach, Source};
use window::Tell;
pub use window::exposed;
use windows::Win32::System::Com::CoIncrementMTAUsage;

/// COM for every thread of this program. Who needs it asks here, because it only seems to work without as long as another thread has started it.
fn com() {
    static READY: LazyLock<()> = LazyLock::new(|| _ = unsafe { CoIncrementMTAUsage() });
    LazyLock::force(&READY);
}

/// What the island knows, for the widgets of the dock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Told {
    /// Whether it reads what Claude does, and the calendars. What it does not read, the dock reads itself.
    pub reads: [bool; 2],
    /// None until they were read.
    pub agents: Option<Vec<Agent>>,
    pub limits: Limits,
    /// Until tomorrow evening. None until a calendar was read.
    pub meetings: Option<Vec<Meeting>>,
    #[serde(default)]
    pub timer: Option<Running>,
    /// Only for who asked for it.
    #[serde(default)]
    pub song: Option<Song>,
}

/// The timer. All of it in ms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Running {
    pub end: u64,
    /// So much is left while it is paused.
    pub paused: Option<u64>,
    pub whole: u64,
}

/// What plays in any app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Where it was at the time `told`, and how long it is. 0 when the app does not tell.
    pub at: u64,
    pub told: u64,
    pub length: u64,
    pub rate: f32,
    /// Which of back, play or pause, and next the app offers.
    pub can: [bool; 3],
    /// Its picture, COVER by COVER. Empty without one.
    pub cover: Vec<u32>,
}

/// shortcut: a large widget on a screen with a high scale shows the picture a little soft, until somebody minds the longer line for a bigger one.
pub const COVER: i32 = 112;

/// Which things may show. All on, except the calendar and the messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub music: bool,
    /// The battery is low.
    pub battery: bool,
    pub call: bool,
    pub meeting: bool,
    pub timer: bool,
    pub privacy: bool,
    /// What the agents of Claude do, and the share of the week when it is nearly used.
    pub claude: bool,
    /// Messages of other programs, and of which ones.
    pub messages: bool,
    pub sources: Vec<Source>,
    /// Asks GitHub once a day whether a newer version is out, and tells it.
    pub versions: bool,
    /// Others do not see it while the screen is shared, nor the widgets of the dock that show names. Then it is on no picture of the screen, the person's own ones too.
    pub hidden: bool,
    /// Over a window it says what runs, and is not only a line.
    pub details: bool,
    /// It moves also when "Animation effects" are off in Windows, as Wish.motion does for the dock.
    pub motion: bool,
}

/// A file of an older version names more than this. What is not here any more is left out.
impl Default for Settings {
    fn default() -> Settings {
        Settings { on: true, music: true, battery: true, call: true, meeting: false, timer: true, privacy: true, claude: true, messages: false, sources: Vec::new(), versions: true, hidden: true, details: true, motion: false }
    }
}

/// Lives on its own thread. Dropping it takes everything away and undoes a mute.
pub struct Island {
    tell: Tell,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What the right-click menu leads to: Some switches a kind off, None opens the settings.
pub type Pick = std::sync::Arc<dyn Fn(Option<fn(&mut Settings)>) + Send + Sync>;

impl Island {
    pub fn start(settings: Settings, test: bool) -> std::result::Result<Island, String> {
        let ((all, changes), (ready, heard)) = (mpsc::channel(), mpsc::channel());
        let own = all.clone();
        let thread = std::thread::Builder::new().name("island".into()).spawn(move || window::run(settings, test, own, changes, ready));
        let thread = thread.map_err(|e| format!("The island could not start: {e}"))?;
        match heard.recv() {
            Ok(Ok(tell)) => Ok(Island { tell, thread: Some(thread) }),
            Ok(Err(e)) => Err(format!("The island could not start: {}", e.message())),
            Err(_) => Err("The island could not start.".into()),
        }
    }

    pub fn set(&self, settings: Settings) {
        self.tell.tell(|core| core.set(settings));
    }

    /// The choices belong to the dock, so it does what the menu of the right button asks for.
    pub fn picks(&self, pick: Pick) {
        self.tell.tell(move |core| core.pick = Some(pick));
    }

    /// The dock tells its version. From now on a newer one is looked for, if the person wants that.
    pub fn version(&self, own: &'static str) {
        self.tell.tell(move |core| core.version(own));
    }

    /// Starts a timer. 0 ends the one that runs.
    pub fn timer(&self, seconds: u32) {
        self.tell.tell(move |core| core.timer(seconds));
    }

    /// Somebody pressed it on a widget: back, play or pause, next, and for the timer pause or go on.
    pub fn press(&self, which: usize) {
        self.tell.tell(move |core| core.press(which));
    }

    /// The dock shows the time itself, so the island does not say it once more.
    pub fn clock(&self, shown: bool) {
        self.tell.tell(move |core| core.clock(shown));
    }

    /// None when it does not answer in time. `songs`: also what plays, which is read only then when the island itself does not show it.
    pub fn told(&self, songs: bool) -> Option<Told> {
        let (answer, heard) = mpsc::channel();
        self.tell.tell(move |core| _ = answer.send(core.told(songs)));
        heard.recv_timeout(std::time::Duration::from_secs(1)).ok()
    }

    /// Invented content, for the example and for tests.
    #[doc(hidden)]
    pub fn invent(&self, what: &str) {
        let what = what.to_owned();
        self.tell.tell(move |core| now::invent(core, &what));
    }
}

/// Turns the microphone on again if an island turned it off and did not end well. For the start of the dock, and for its undo.
pub fn tidy() {
    watch::tidy();
}

impl Drop for Island {
    fn drop(&mut self) {
        self.tell.tell(|core| core.quit());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real island, but nothing shows. Without music, because its thread makes Windows ready for the others too, and that hid a mistake.
    /// cargo test -p drift-island --lib every_source -- --ignored
    #[test]
    #[ignore]
    fn every_source_starts_by_itself() {
        let island = Island::start(Settings { music: false, ..Settings::default() }, false).unwrap();
        island.invent("full");
        let (tell, heard) = mpsc::channel();
        island.tell.tell(move |core| _ = tell.send(core.watch.started()));
        assert_eq!(heard.recv_timeout(std::time::Duration::from_secs(5)), Ok([true; 2]), "sound devices, microphone");
    }
}

#[cfg(test)]
mod old_tests {
    use super::*;

    #[test]
    fn an_old_file_keeps_what_was_switched_off() {
        let old: Settings = serde_json::from_str(r#"{"music":false,"volume":false,"brightness":true,"bluetooth":true,"copying":true,"clock_battery":true,"battery":false,"details":false,"order":["Copying","Timer","Music","Call"]}"#).unwrap();
        assert!(!old.music && !old.battery && !old.details && old.claude && old.versions && old.hidden);
    }
}
