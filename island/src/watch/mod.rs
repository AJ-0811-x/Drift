//! The sources: what Windows tells about music, microphones, battery and so on. None of them asks again and again, Windows calls them.
mod apps;
mod battery;
mod calendar;
mod messages;
mod start_menu;
mod music;
mod muted;
mod sound;
mod uses;
mod versions;

use crate::{window::Tell, Settings};
pub use battery::Battery;
pub use calendar::{add_calendar, calendars, remove_calendar, Calendar};
pub use muted::{choose_call_tab, in_sight, Muted, Search, Seen};
pub use messages::{reach, sources, Reach, Source};
pub use start_menu::window_id;
pub use sound::{deaf, tidy, Ears, Microphone};
#[cfg(test)]
pub use sound::tests::invented_off;
pub use uses::{in_browser, in_front, meet, owner, still, windows, Tab};
pub use versions::PAGE;

/// Everything that listens now. What is dropped stops listening.
#[derive(Default)]
pub struct Watch {
    pub music: Option<music::Player>,
    devices: Option<sound::Devices>,
    pub uses: Option<uses::Privacy>,
    calendar: Option<calendar::Calendar>,
    pub messages: Option<messages::Messages>,
    pub versions: Option<versions::Versions>,
    /// A widget shows what plays, also when the island does not.
    pub songs: bool,
    /// The version of this program. Empty until the dock tells it, and so in every test: then nobody is asked for a newer one.
    pub own: &'static str,
}

impl Watch {
    #[cfg(test)]
    pub fn started(&self) -> [bool; 2] {
        [self.devices.is_some(), self.uses.is_some()]
    }

    /// Starts what the person wants to see, and stops the rest. What cannot start on this computer is left out.
    pub fn set(&mut self, want: &Settings, tell: &Tell, test: bool) {
        fn keep<T>(slot: &mut Option<T>, want: bool, start: impl FnOnce() -> Option<T>) {
            match (want, slot.is_some()) {
                (true, false) => *slot = start(),
                (false, _) => *slot = None,
                _ => {}
            }
        }
        let on = want.on;
        keep(&mut self.music, on && (want.music || self.songs), || Some(music::Player::new(tell.clone())));
        // A microphone that comes while all are off goes off too, whatever the person wants to see.
        keep(&mut self.devices, on, || sound::Devices::new(tell.clone()).ok());
        keep(&mut self.uses, on && (want.privacy || want.call || want.messages), || uses::Privacy::new(test).ok());
        keep(&mut self.calendar, on && want.meeting, || Some(calendar::Calendar::new(tell.clone())));
        calendar::changed(); // the window of the settings is another program: it may have added or removed one
        keep(&mut self.messages, on && want.messages && !want.sources.is_empty() && !test, || Some(messages::Messages::new(tell.clone())));
        keep(&mut self.versions, on && want.versions && !test && !self.own.is_empty(), || versions::Versions::new(tell.clone(), self.own));
        if let Some(messages) = &self.messages {
            messages.want(&want.sources);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_microphone_is_heard_also_with_calls_off() {
        let off = Settings { call: false, privacy: false, music: false, ..Settings::default() };
        let mut watch = Watch::default();
        watch.set(&off, &Tell::new(std::sync::mpsc::channel().0, 0), true);
        assert!(watch.started()[0]);
    }

    #[test]
    fn nobody_is_asked_for_a_newer_version_without_the_switch_or_in_a_test() {
        let off = Settings { call: false, privacy: false, music: false, ..Settings::default() };
        let tell = Tell::new(std::sync::mpsc::channel().0, 0);
        let asks = |own, want: &Settings, test| {
            let mut watch = Watch { own, ..Watch::default() };
            watch.set(&off, &tell, test);
            watch.set(want, &tell, test);
            watch.versions.is_some()
        };
        assert!(asks("1.2.0", &off, false), "on at first; the thread ends with this line, long before its first request");
        assert!(!asks("1.2.0", &Settings { versions: false, ..off.clone() }, false), "switched off");
        assert!(!asks("1.2.0", &Settings { on: false, ..off.clone() }, false), "no island");
        assert!(!asks("1.2.0", &off, true) && !asks("", &off, false), "a test");
    }
}
