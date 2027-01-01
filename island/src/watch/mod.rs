//! The sources: what Windows tells about music, sound, battery and so on. None of them asks again and again, Windows calls them.
mod apps;
mod battery;
mod bluetooth;
mod calendar;
mod copying;
mod messages;
mod start_menu;
mod music;
mod muted;
mod sound;
mod uses;
mod versions;

use crate::{window::Tell, Settings};
pub use battery::Battery;
pub use calendar::{add_calendar, calendars, remove_calendar};
pub use muted::{choose_call_tab, in_sight, Muted, Search, Seen};
pub use messages::{reach, sources, Reach, Source};
pub use start_menu::window_id;
pub use sound::{deaf, tidy, Ears, Microphone};
pub use uses::{in_browser, meet, windows, Tab};
pub use versions::PAGE;

/// Everything that listens now. What is dropped stops listening.
#[derive(Default)]
pub struct Watch {
    pub music: Option<music::Player>,
    volume: Option<sound::Volume>,
    pub uses: Option<uses::Privacy>,
    bluetooth: Option<bluetooth::Bluetooth>,
    pub copying: Option<copying::Copies>,
    calendar: Option<calendar::Calendar>,
    pub messages: Option<messages::Messages>,
    pub versions: Option<versions::Versions>,
    /// The version of this program. Empty until the dock tells it, and so in every test: then nobody is asked for a newer one.
    pub own: &'static str,
}

impl Watch {
    #[cfg(test)]
    pub fn started(&self) -> [bool; 4] {
        [self.volume.is_some(), self.uses.is_some(), self.copying.is_some(), self.bluetooth.is_some()]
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
        keep(&mut self.music, on && want.music, || Some(music::Player::new(tell.clone())));
        // It also hears of a microphone that comes while they are off, so it runs whenever the island does.
        keep(&mut self.volume, on, || sound::Volume::new(tell.clone()).ok());
        keep(&mut self.uses, on && (want.privacy || want.call || want.messages), || uses::Privacy::new(test).ok());
        keep(&mut self.calendar, on && want.meeting, || Some(calendar::Calendar::new(tell.clone())));
        calendar::changed(); // the window of the settings is another program: it may have added or removed one
        keep(&mut self.copying, on && want.copying, || Some(copying::Copies::new(tell.clone(), test)));
        keep(&mut self.bluetooth, on && want.bluetooth, || bluetooth::Bluetooth::new(tell.clone()).ok());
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
    fn a_new_microphone_is_heard_also_with_volume_and_calls_off() {
        let off = Settings { volume: false, call: false, privacy: false, music: false, meeting: false, copying: false, bluetooth: false, ..Settings::default() };
        let mut watch = Watch::default();
        watch.set(&off, &Tell::new(std::sync::mpsc::channel().0, 0), true);
        assert!(watch.started()[0]);
    }

    #[test]
    fn nobody_is_asked_for_a_newer_version_without_the_switch_or_in_a_test() {
        let off = Settings { volume: false, call: false, privacy: false, music: false, copying: false, bluetooth: false, ..Settings::default() };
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
