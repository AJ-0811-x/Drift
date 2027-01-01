//! The Dynamic Island of Drift Taskbar: a black pill at the top of the main screen, only while there is something to say.
mod claude;
mod draw;
mod face;
mod ical;
mod now;
mod overlay;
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
pub use show::Thing;
pub use watch::{add_calendar, calendars, reach, remove_calendar, sources, Reach, Source};
use window::Tell;
use windows::Win32::System::Com::CoIncrementMTAUsage;

/// COM for every thread of this program. Who needs it asks here, because it only seems to work without as long as another thread has started it.
fn com() {
    static READY: LazyLock<()> = LazyLock::new(|| _ = unsafe { CoIncrementMTAUsage() });
    LazyLock::force(&READY);
}

/// Which things may show. All on, except the calendar and the messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub music: bool,
    pub volume: bool,
    pub brightness: bool,
    pub battery: bool,
    pub bluetooth: bool,
    pub copying: bool,
    pub call: bool,
    pub meeting: bool,
    pub timer: bool,
    pub privacy: bool,
    /// Claude finished, Claude needs you, and the share of the week.
    pub claude: bool,
    /// The number beside the time: the battery, also while there is a temperature.
    pub clock_battery: bool,
    /// Messages of other programs, and of which ones.
    pub messages: bool,
    pub sources: Vec<Source>,
    /// Asks GitHub once a day whether a newer version is out, and tells it.
    pub versions: bool,
    /// Which goes first when several things run. What is not named keeps its usual place.
    pub order: Vec<Thing>,
    /// Over a window it says what runs, and is not only a line.
    pub details: bool,
    /// It moves also when "Animation effects" are off in Windows, as Wish.motion does for the dock.
    pub motion: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { on: true, music: true, volume: true, brightness: true, battery: true, bluetooth: true, copying: true, call: true, meeting: false, timer: true, privacy: true, claude: true, clock_battery: false, messages: false, sources: Vec::new(), versions: true, order: Vec::new(), details: true, motion: false }
    }
}

impl Settings {
    /// Every thing that runs, the one that goes first at the front.
    pub fn order(&self) -> Vec<Thing> {
        use Thing::*;
        let mut all = vec![Call, Meeting, Timer, Copying, Music, Privacy, Messages];
        all.sort_by_key(|t| self.order.iter().position(|o| o == t).unwrap_or(usize::MAX));
        all
    }
}

/// Lives on its own thread. Dropping it takes everything away and undoes a mute.
pub struct Island {
    tell: Tell,
    thread: Option<std::thread::JoinHandle<()>>,
}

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

    /// The dock tells its version. From now on a newer one is looked for, if the person wants that.
    pub fn version(&self, own: &'static str) {
        self.tell.tell(move |core| core.version(own));
    }

    /// Starts a timer. 0 ends the one that runs.
    pub fn timer(&self, seconds: u32) {
        self.tell.tell(move |core| core.timer(seconds));
    }

    /// The dock reads the sensors and tells the temperature of the processor, for the clock.
    pub fn heat(&self, degrees: u8) {
        self.tell.tell(move |core| core.now.heat = Some((degrees, drift_common::now())));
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
        assert_eq!(heard.recv_timeout(std::time::Duration::from_secs(5)), Ok([true; 4]), "volume, microphone, copying, Bluetooth");
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn what_the_person_put_first_goes_first_and_an_old_file_keeps_the_usual_order() {
        let old: Settings = serde_json::from_str(r#"{"music":false}"#).unwrap();
        assert!(old.claude && old.versions && !old.clock_battery);
        assert_eq!(old.order()[..2], [Thing::Call, Thing::Meeting]);
        let mine = Settings { order: vec![Thing::Music, Thing::Call], ..old };
        assert_eq!(mine.order()[..3], [Thing::Music, Thing::Call, Thing::Meeting]);
    }
}
