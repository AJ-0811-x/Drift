//! Everything the island knows at this moment. The sources fill it, and the pictures are drawn from it.
use crate::{
    draw::{over, Picture},
    show::{Below, Form, Thing},
    watch::Seen,
    window::Core,
};
use std::sync::Arc;

const MINUTE: u64 = 60_000;
/// A meeting shows from so long before its start until so long after it.
const BEFORE: u64 = 10 * MINUTE;
const AFTER: u64 = 5 * MINUTE;
/// Music that was paused can be started again here for so long.
const PAUSED: u64 = 30_000;
/// An app that takes another microphone lets go of the first one for a moment, and that is no end of the call.
pub const HANGS: u64 = 1500;
/// A timer that ended stays for so long, or until somebody ends it.
const ENDED: u64 = MINUTE;

#[derive(Clone, Default)]
pub struct Call {
    pub app: String,
    /// Who uses the microphone for it, as Windows names it. The call lasts until this one lets go of it.
    pub by: String,
    /// When it began. All times are ms since 1970.
    pub since: u64,
    /// The microphone is off, because the person pressed Mute here.
    pub muted: bool,
    /// The app uses the microphone, or a browser the camera. While the person is muted in it, it may use none.
    pub used: bool,
    /// It uses the microphone.
    pub speaks: bool,
    /// It began where nobody could see its buttons, and they were not seen since. Then nobody knows whether the person is muted.
    pub blind: bool,
    /// The person is muted in the app itself. None as long as nobody knows.
    pub quiet: Option<bool>,
    /// They were muted in the app, but its button cannot be seen now: the window is covered or minimized, or the app does not answer.
    pub lost: bool,
    /// At the last look the buttons of the call were there. Then it goes on, also when the app lets go of the microphone.
    pub seen: bool,
    /// The page or window of the call is not where it was. When a microphone is used from now on, it is another call.
    pub doubt: bool,
    /// The window that can be brought to the front. 0 without one.
    pub window: isize,
    /// When the app let go of the microphone. 0 while it runs. It may only have changed to another one.
    pub over: u64,
    /// The code or the name of the room in Meet, to know the same call again. It stays in memory: never show, write or log it.
    pub room: Option<String>,
}

/// So long can a room of Meet be out of our sight and still be the same call.
const ROOM: u64 = 600_000;
/// The same without a room, for all other apps. Another microphone, a broken connection or a dialog over the buttons takes some seconds. To hang up,
/// find the next person and be in a call again takes longer, and that one must begin at 0:00. With a minute two short calls would become one.
const GONE: u64 = 20_000;

/// A call that is there, or was a short time ago.
struct Known {
    app: String,
    by: String,
    /// Every code and name that its page showed, the newest last.
    rooms: Vec<String>,
    since: u64,
    /// When it was there for the last time, and when that was sure, so not only its page out of sight.
    last: u64,
    sure: u64,
}

/// The time belongs to the call and not to our sight of it. Only in memory.
#[derive(Default)]
pub struct Times {
    known: Vec<Known>,
    /// The browser or app that uses the microphone for the call now, and since when Windows says so.
    mic: Option<(String, u64)>,
}

impl Times {
    /// The call was there until now.
    pub fn still(&mut self, call: &Call, time: u64) {
        if let Some(k) = self.known.iter_mut().rev().find(|k| call.over == 0 && k.app == call.app && k.rooms.last() == call.room.as_ref()) {
            k.last = time;
            if call.used || !call.doubt {
                k.sure = time;
            }
        }
    }

    /// Throws away what was gone for too long. `call`: the one that is there now.
    pub fn forget(&mut self, call: Option<&Call>, time: u64) {
        match call.filter(|c| c.over == 0) {
            Some(call) => self.still(call, time),
            None => self.mic = None,
        }
        self.keep(time);
    }

    /// When the next one has to be thrown away.
    pub fn next(&self, time: u64) -> Option<u64> {
        self.known.iter().map(|k| k.last + ROOM + 1).filter(|t| *t > time).min()
    }

    /// A call that the microphone of now was already used for stays longer: without it that start would count for the call of now.
    fn keep(&mut self, time: u64) {
        let mic = self.mic.as_ref();
        self.known.retain(|k| time.saturating_sub(k.last) <= ROOM || mic.is_some_and(|(by, since)| (k.by == *by || k.by.is_empty()) && *since <= k.last));
    }

    /// Gives a call that runs its first time, and its room when its page cannot be seen now.
    pub fn of(&mut self, call: &mut Call, time: u64) {
        self.mic = call.used.then(|| (call.by.clone(), call.since));
        self.keep(time);
        let code = |room: &str| room.split('-').map(str::len).eq([3, 4, 3]) && room.bytes().all(|b| b == b'-' || b.is_ascii_lowercase());
        // A page can show the code first and the name of the meeting later. Those two say nothing about each other.
        let other = |k: &Known| call.room.as_ref().is_some_and(|b| !k.rooms.contains(b) && k.rooms.iter().any(|a| code(a) == code(b)));
        let same = self.known.iter().rposition(|k| k.app == call.app && call.room.as_ref().is_some_and(|r| k.rooms.contains(r))).or_else(|| {
            let near = |k: &Known| k.app == call.app && !other(k) && time.saturating_sub(k.sure) <= GONE;
            (0..self.known.len()).filter(|i| near(&self.known[*i])).max_by_key(|i| self.known[*i].last)
        });
        // A browser can hold one microphone through two calls. What began before the last sight of another call belongs to that one.
        let taken = self.known.iter().enumerate().any(|(i, k)| Some(i) != same && (k.by == call.by || k.by.is_empty()) && call.since <= k.last);
        let since = if taken { time } else { call.since };
        let mut k = same.map_or(Known { app: call.app.clone(), by: String::new(), rooms: vec![], since, last: time, sure: time }, |i| self.known.remove(i));
        k.since = k.since.min(since);
        k.last = time;
        if call.used || !call.doubt {
            k.sure = time;
        }
        k.by = call.by.clone();
        if let Some(room) = call.room.take() {
            k.rooms.retain(|r| *r != room);
            k.rooms.push(room);
        }
        (call.since, call.room) = (k.since, k.rooms.last().cloned());
        self.known.push(k);
    }
}

impl Call {
    /// What Windows says now of the call of this app. The same one goes on, also when it took another microphone. `Times` gave it its time.
    pub fn follow(&mut self, new: Call) {
        let other = self.doubt && !self.used && (new.used || !self.seen) || new.since > self.since || new.since < self.since && new.room != self.room;
        *self = if new.app == self.app && self.over == 0 && !other {
            Call { quiet: self.quiet, lost: self.lost, seen: self.seen, doubt: self.doubt, blind: self.blind, ..new }
        } else {
            new
        };
    }

    /// The person was not muted, and the last look found it over. The title of a page that stays open does not bring it back.
    pub fn left(&self, app: &str) -> bool {
        self.app == app && self.quiet == Some(false) && !self.seen
    }

    /// What a look at its buttons found, None when the app did not answer. True when something is different.
    pub fn looked(&mut self, seen: Option<Seen>) -> bool {
        let old = (self.seen, self.quiet, self.lost, self.blind);
        let seen = seen.unwrap_or(Seen { call: self.seen, muted: None });
        (self.seen, self.quiet) = (seen.call, seen.muted.or(self.quiet));
        self.lost = seen.muted.is_none() && self.quiet == Some(true);
        self.blind &= seen.muted.is_none();
        old != (self.seen, self.quiet, self.lost, self.blind)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meeting {
    pub title: String,
    pub start: u64,
    pub end: u64,
    /// The link of a known meeting service.
    pub join: Option<String>,
}

pub struct Timer {
    pub end: u64,
    /// So much is left while it is paused.
    pub paused: Option<u64>,
    /// How long it was set to, for the ring.
    pub whole: u64,
    /// The person heard that it ended.
    pub told: bool,
}

impl Timer {
    pub fn left(&self, time: u64) -> u64 {
        self.paused.unwrap_or(self.end.saturating_sub(time))
    }

    /// The part (0 to 1) that is left. At the end the ring is full again, so it can be seen.
    pub fn part(&self, time: u64) -> f32 {
        match self.left(time) {
            0 => 1.0,
            left => left as f32 / self.whole.max(1) as f32,
        }
    }
}

#[derive(Default)]
pub struct Copying {
    pub percent: u8,
    /// What Windows says about it: "Copying 12 items", and "About 2 minutes left". Empty until it was asked.
    pub what: String,
    pub left: String,
    /// Windows' own window for it.
    pub window: isize,
}

#[derive(Clone, Default)]
pub struct Music {
    /// The id of the app that plays.
    pub app: String,
    pub title: String,
    pub artist: String,
    /// The picture of the song, as a square with sharp corners.
    pub picture: Option<Arc<Picture>>,
    pub playing: bool,
    /// Where it was at the time `told`, and how long it is. 0 when the app does not tell.
    pub at: u64,
    pub told: u64,
    pub length: u64,
    /// How fast it plays. 1 is normal.
    pub rate: f32,
    /// Which of back, play or pause, and next the app offers.
    pub can: [bool; 3],
    /// Since when it is paused.
    pub paused: u64,
    /// The colour of its bars, from the picture. 0 without one.
    pub tint: u32,
}

impl Music {
    /// How far it is at this time.
    pub fn at(&self, time: u64) -> u64 {
        (self.at + if self.playing { (time.saturating_sub(self.told) as f64 * self.rate as f64) as u64 } else { 0 }).min(self.length)
    }

    /// Nothing that a person could see is different. It may be a second ahead or behind.
    pub fn same(&self, other: &Music) -> bool {
        let song = |m: &Music| (m.app.clone(), m.title.clone(), m.artist.clone(), m.picture.as_ref().map(Arc::as_ptr), m.playing, m.length, m.can);
        let time = other.told.max(self.told);
        song(self) == song(other) && self.at(time).abs_diff(other.at(time)) < 1000
    }

    pub fn colour(&self) -> u32 {
        if self.tint == 0 { 0xffff_ffff } else { self.tint }
    }
}

/// Which app uses the microphone, and which one the camera.
#[derive(Clone, Default, PartialEq)]
pub struct Uses {
    pub microphone: Option<String>,
    pub camera: Option<String>,
}

/// Messages that wait in one program.
#[derive(Clone)]
pub struct Waiting {
    pub id: String,
    pub name: String,
    pub icon: Option<Arc<Picture>>,
    pub number: u32,
}

impl PartialEq for Waiting {
    fn eq(&self, other: &Waiting) -> bool {
        (&self.id, &self.name, self.number) == (&other.id, &other.name, other.number)
    }
}

/// A message that has just come: from which program, where, and the first name of whom. Never what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrived {
    pub id: String,
    pub place: String,
    pub from: String,
}

/// What shows only for a moment.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// 0 to 100, and whether it is muted.
    Volume(u8, bool),
    Brightness(u8),
    /// The charger is in or out, and how full the battery is.
    Power(bool, u8),
    Low(u8),
    /// A Bluetooth device, and its battery when it is known.
    Joined(String, Option<u8>),
    TimeUp,
    /// The name of an own button, what happened, and whether that is a problem.
    Own(String, &'static str, bool),
    /// A turn of Claude ended.
    Finished(String),
    /// Claude waits for the person.
    Asks(String),
    Message(Arrived),
    /// A newer version of Drift Taskbar is out.
    Version(String),
}

#[derive(Default)]
pub struct Now {
    pub time: u64,
    /// The microphone is off because of us.
    pub muted: bool,
    /// Beside the time the battery stands, not the temperature.
    pub battery_first: bool,
    /// Every microphone is off already, not by the island.
    pub deaf: bool,
    pub call: Option<Call>,
    /// The next ones, in their order.
    pub meetings: Vec<Meeting>,
    pub timer: Option<Timer>,
    pub copying: Option<Copying>,
    pub music: Option<Music>,
    pub uses: Uses,
    pub messages: Vec<Waiting>,
    pub news: Option<News>,
    /// Degrees of the processor, and when the dock told them.
    pub heat: Option<(u8, u64)>,
    pub battery: Option<u8>,
    /// Claude waits for an answer: the line is amber.
    pub waiting: bool,
    /// Percent of Claude's week that is used.
    pub week: Option<(u8, u64)>,
    /// Who is working. None: there is nothing that could tell it, or nobody looked yet.
    pub team: Option<Vec<crate::claude::Project>>,
    /// The own buttons of the person.
    pub own: Vec<crate::own::Tile>,
}

impl Now {
    /// The app in which the person is muted, when the microphone itself is on. Only while its button is seen: red is a promise.
    pub fn quiet(&self) -> Option<&str> {
        self.muted_in().filter(|c| !c.lost).map(|c| c.app.as_str())
    }

    /// The app in which they were muted when its button was last seen, or may be because it was never seen.
    pub fn lost(&self) -> Option<&Call> {
        self.muted_in().filter(|c| c.lost).or(self.call.as_ref().filter(|c| c.blind && c.over == 0 && !self.muted))
    }

    fn muted_in(&self) -> Option<&Call> {
        self.call.as_ref().filter(|c| c.quiet == Some(true) && c.over == 0 && !self.muted)
    }

    /// Nobody hears the person, no matter where they muted.
    pub fn off(&self) -> bool {
        self.muted || self.quiet().is_some()
    }

    /// What shows, the most important thing first.
    pub fn running(&self) -> Vec<Thing> {
        let ended = |t: &Timer| t.paused.is_none() && self.time >= t.end + ENDED;
        let all = [
            (Thing::Call, self.call.as_ref().is_some_and(|c| c.over == 0 || self.time < c.over + HANGS)),
            (Thing::Meeting, self.meeting().is_some()),
            (Thing::Timer, self.timer.as_ref().is_some_and(|t| !ended(t))),
            (Thing::Copying, self.copying.is_some()),
            (Thing::Music, self.music.as_ref().is_some_and(|m| m.playing || self.time < m.paused + PAUSED)),
            (Thing::Privacy, self.uses != Uses::default()),
            (Thing::Messages, !self.messages.is_empty()),
        ];
        all.into_iter().filter(|(_, on)| *on).map(|(thing, _)| thing).collect()
    }

    /// The one that comes next, or has just begun.
    pub fn meeting(&self) -> Option<&Meeting> {
        self.meetings.iter().find(|m| self.time + BEFORE >= m.start && self.time < m.start + AFTER)
    }

    /// The next one that has a link and is not long begun.
    pub fn coming(&self) -> Option<&Meeting> {
        self.meetings.iter().filter(|m| m.join.is_some() && self.time < m.start + AFTER).min_by_key(|m| m.start)
    }

    /// When running() can change by itself: a meeting comes near, a pause was long enough, a timer ends.
    pub fn next(&self) -> Option<u64> {
        let meetings = self.meetings.iter().flat_map(|m| [m.start.saturating_sub(BEFORE), m.start + AFTER]);
        let timer = self.timer.iter().filter(|t| t.paused.is_none()).flat_map(|t| [t.end, t.end + ENDED]);
        let music = self.music.iter().filter(|m| !m.playing).map(|m| m.paused + PAUSED);
        let call = self.call.iter().filter(|c| c.over > 0).map(|c| c.over + HANGS);
        meetings.chain(timer).chain(music).chain(call).filter(|t| *t > self.time).min()
    }

    /// ms until this form has to be drawn again, because it shows a time or a part of something.
    pub fn tick(&self, form: Form) -> Option<u64> {
        let second = |thing: Thing, large: bool, words: bool| match thing {
            Thing::Call if words => self.call.as_ref().map(|c| 1000 - self.time.saturating_sub(c.since) % 1000),
            Thing::Meeting if words => self.meeting().and_then(|m| m.start.checked_sub(self.time)).filter(|t| *t > 0).map(|t| (t - 1) % MINUTE + 1),
            Thing::Timer => self.timer.as_ref().filter(|t| t.paused.is_none() && t.left(self.time) > 0).map(|t| {
                // A ring without a number needs only as many steps as it has pixels.
                if words { (t.left(self.time) - 1) % 1000 + 1 } else { (t.whole / 60).max(1000) }
            }),
            Thing::Music if large => self.music.as_ref().filter(|m| m.playing && m.at(self.time) < m.length).map(|m| 1000 - m.at(self.time) % 1000),
            _ => None,
        };
        let minute = MINUTE - self.time % MINUTE;
        match form {
            Form::Small(main, beside) => {
                let clock = matches!(main, Thing::Music | Thing::Privacy | Thing::Messages).then_some(minute);
                second(main, false, true).into_iter().chain(beside.and_then(|t| second(t, false, false))).chain(clock).min()
            }
            Form::Tools => second(Thing::Timer, true, true).into_iter().chain([minute]).min(),
            Form::Large(thing) => second(thing, true, true),
            Form::Tiny(thing) => second(thing, false, false),
            Form::Brief(crate::show::Bit::Runs(thing), _) => second(thing, false, true),
            Form::Clock | Form::Chart => Some(minute),
            Form::News | Form::Away | Form::Line | Form::Brief(..) => None,
        }
    }
}

const COVER: [i32; 2] = [96, 96];

/// An invented record cover: an evening sun over the sea.
pub fn cover() -> Picture {
    let [w, h] = COVER;
    let mut p = Picture::new(w, h);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| (0..3).fold(0xff00_0000, |c, i| c | ((a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) as u32) << (16 - 8 * i));
    for (i, c) in p.px.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % w) as f32 / w as f32 - 0.5, (i as i32 / w) as f32 / h as f32);
        let sun = 0.22 - (x * x + (y - 0.56) * (y - 0.56)).sqrt();
        if y < 0.64 {
            *c = over(mix([58.0, 34.0, 92.0], [255.0, 138.0, 92.0], y / 0.64), 0xffff_e0a8, sun * w as f32 + 0.5);
        } else {
            *c = mix([196.0, 74.0, 92.0], [38.0, 22.0, 64.0], (y - 0.64) / 0.36);
            // Light on the waves, wider and paler towards the front.
            if (y * h as f32) as i32 % 4 < 2 && x.abs() < 0.24 - (y - 0.65) * 0.45 {
                *c = over(*c, 0xffff_d9a0, 0.75 - (y - 0.65) * 2.0);
            }
        }
    }
    p
}

fn messages() -> Vec<Waiting> {
    [("a", "Team", 3, 0xff8e_5bd6), ("b", "Letters", 1, 0xff3f_7ee8)].map(|(id, name, number, colour)| {
        let mut icon = Picture::new(64, 64);
        icon.round_box([0.0, 0.0, 64.0, 64.0], 16.0, colour);
        Waiting { id: id.into(), name: name.into(), icon: Some(Arc::new(icon)), number }
    }).into()
}

/// Invented content, so everything can be seen without waiting for it. All names in it are invented.
pub fn invent(core: &mut Core, what: &str) {
    let (time, n) = (drift_common::now(), &mut core.now);
    let (what, number) = what.split_once('=').map_or((what, None), |(a, b)| (a, b.parse::<u64>().ok()));
    match what {
        "music" => {
            let can = [true; 3];
            n.music = Some(Music { app: String::new(), title: "Paper Lanterns".into(), artist: "The Quiet Coast".into(), picture: Some(Arc::new(cover())), playing: true, at: 83_000, told: time, length: 227_000, rate: 1.0, can, paused: 0, tint: 0xffff_8a5c });
        }
        "pause" => n.music.iter_mut().for_each(|m| (m.playing, m.at, m.paused) = (false, m.at(time), time)),
        "call" => n.call = Some(Call { app: "Zoom".into(), since: time - 754_000, window: 1, ..Call::default() }),
        "meeting" => n.meetings = vec![Meeting { title: "Design review".into(), start: time + 8 * MINUTE, end: time + 38 * MINUTE, join: Some("https://meet.google.com/abc-defg-hij".into()) }],
        "timer" => core.timer(number.unwrap_or(252) as u32),
        "copying" => n.copying = Some(Copying { percent: number.unwrap_or(37) as u8, what: "Copying 128 items".into(), left: "About 2 minutes left".into(), window: 0 }),
        "microphone" => n.uses.microphone = Some("Zoom".into()),
        "camera" => n.uses.camera = Some("Zoom".into()),
        "volume" => core.news(News::Volume(number.unwrap_or(62) as u8, false)),
        "brightness" => core.news(News::Brightness(number.unwrap_or(90) as u8)),
        "charger" => core.news(News::Power(true, number.unwrap_or(80) as u8)),
        "battery" => core.news(News::Low(number.unwrap_or(20) as u8)),
        "bluetooth" => core.news(News::Joined("Mina's headphones".into(), Some(80))),
        "finished" => core.news(News::Finished("Drift".into())),
        "asks" => {
            n.waiting = true;
            core.news(News::Asks("Drift".into()))
        }
        "buttons" => n.own = crate::own::invented(number.unwrap_or(6) as usize),
        "messages" => n.messages = messages(),
        "message" => {
            n.messages = messages();
            core.news(News::Message(Arrived { id: "a".into(), place: "#harbour".into(), from: "Mina".into() }))
        }
        "version" => core.news(News::Version("1.3.0".into())),
        "week" => n.week = Some((number.unwrap_or(85) as u8, u64::MAX)),
        "team" => n.team = Some(crate::claude::made_up(time)),
        "heat" => n.heat = Some((number.unwrap_or(54) as u8, time)),
        "free" => core.invented = Some(Below::Free),
        "bar" => core.invented = Some(Below::Bar),
        "full" => core.invented = Some(Below::Full),
        _ => *n = Now::default(),
    }
    core.look();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_call_that_ended_without_mute_is_left() {
        let left = |app: &str, quiet, seen| Call { app: app.into(), quiet, seen, ..Call::default() }.left("Google Meet");
        assert!(left("Google Meet", Some(false), false));
        assert!(!left("Google Meet", Some(false), true) && !left("Google Meet", Some(true), false) && !left("Google Meet", None, false) && !left("Slack", Some(false), false));
    }

    #[test]
    fn what_was_seen_of_a_call_is_not_said_of_the_next_one() {
        let old = Call { app: "Google Meet".into(), by: "chrome".into(), since: 5, seen: true, quiet: Some(true), ..Call::default() };
        let after = |old: Call, used| {
            let mut call = old.clone();
            call.follow(Call { used, over: 0, quiet: None, seen: false, doubt: false, ..old });
            call.quiet
        };
        assert_eq!(after(old.clone(), true), Some(true), "they unmute");
        let gone = Call { doubt: true, ..old.clone() };
        assert_eq!(after(gone.clone(), false), Some(true), "not sure yet");
        assert_eq!(after(gone.clone(), true), None, "its page was closed or left, and now a microphone is used");
        assert_eq!(after(Call { seen: false, ..gone.clone() }, false), None, "it ended, and another room is open");
        assert_eq!(after(Call { used: true, over: 80, ..gone }, true), None, "another microphone");
        let mut next = old.clone();
        next.follow(Call { since: 90, used: true, quiet: None, ..old });
        assert_eq!((next.since, next.quiet), (90, None), "another room");
    }

    /// What is seen of a call, second after second. An empty app: nothing is seen. Gives the time at which the call in sight began.
    #[derive(Default)]
    struct Day(Times, Option<Call>);

    impl Day {
        /// `mic`: when Windows says the browser began to use it.
        fn see(&mut self, second: u64, app: &str, room: &str, mic: Option<u64>) -> u64 {
            let time = second * 1000;
            if let Some(old) = &self.1 {
                self.0.still(old, time);
            }
            self.1 = (!app.is_empty()).then(|| {
                let room = (!room.is_empty()).then(|| room.to_owned());
                let by = if mic.is_some() { "chrome" } else { "" }.to_owned();
                let mut call = Call { app: app.into(), by, room, used: mic.is_some(), since: mic.map_or(time, |s| s * 1000), ..Call::default() };
                self.0.of(&mut call, time);
                call
            });
            self.0.forget(self.1.as_ref(), time); // as `update` does after every look
            self.1.as_ref().map_or(0, |c| c.since / 1000)
        }
    }

    const A: &str = "abc-defg-hij";
    const B: &str = "xyz-uvwx-rst";
    const MEET: &str = "Google Meet";

    #[test]
    fn a_room_of_meet_keeps_its_time_however_often_it_is_lost() {
        let mut d = Day::default();
        assert_eq!(d.see(100, MEET, A, Some(95)), 95);
        d.see(200, "", "", None);
        assert_eq!(d.see(260, MEET, A, None), 95, "muted, a minute in another tab, and back");
        for turn in 0..10 {
            assert_eq!(d.see(300 + turn * 10, MEET, A, Some(300 + turn * 10)), 95, "unmuted");
            assert_eq!(d.see(305 + turn * 10, MEET, A, None), 95, "muted");
        }
        assert_eq!(d.see(400, MEET, "", Some(399)), 95, "another microphone, and its page is not in front");
        assert_eq!(d.1.as_ref().unwrap().room.as_deref(), Some(A), "the room is still known");
        d.see(410, "", "", None);
        assert_eq!(d.see(411, MEET, A, Some(411)), 95, "the same with a gap");
        for second in [500, 510, 520] {
            assert_eq!(d.see(second, MEET, A, Some(411)), 95, "the screen is shared, and not any more: Windows says the same of the microphone");
        }
        d.see(600, "", "", None);
        assert_eq!(d.see(780, MEET, A, None), 95, "the same room after 3 minutes");
        d.see(800, "", "", None);
        assert_eq!(d.see(1401, MEET, A, None), 1401, "after more than 10 minutes it is a new call");
    }

    #[test]
    fn another_room_has_its_own_time() {
        let mut d = Day::default();
        d.see(100, MEET, A, Some(95));
        d.see(200, "", "", None);
        assert_eq!(d.see(202, MEET, B, Some(201)), 201, "right after");
        assert_eq!(d.see(210, MEET, A, Some(201)), 95, "back in the first one");
        let mut d = Day::default();
        d.see(100, MEET, A, Some(95));
        assert_eq!(d.see(200, MEET, B, Some(95)), 200, "the browser never let go of the microphone");
        assert_eq!(d.see(210, MEET, B, Some(95)), 200, "and that stays so");
        assert_eq!(d.see(220, MEET, A, Some(95)), 95);
        let mut d = Day::default();
        d.see(100, MEET, A, Some(95));
        assert_eq!(d.see(110, MEET, "Design review", Some(95)), 95, "first the code is in the title, then the name");
        d.see(115, "", "", None);
        assert_eq!(d.see(120, MEET, "Weekly", Some(119)), 119, "the next meeting with a name");
    }

    #[test]
    fn a_call_is_known_by_every_code_and_name_it_had() {
        let named = || {
            let mut d = Day::default();
            d.see(100, MEET, A, Some(95));
            d.see(110, MEET, "Design review", Some(95));
            d.see(1000, MEET, "Design review", Some(95));
            d.see(1005, "", "", None);
            d
        };
        let mut d = named();
        assert_eq!(d.see(1012, MEET, B, Some(1010)), 1010, "the next room shows its code, the one before had a name too");
        assert_eq!(d.see(1020, MEET, "Weekly", Some(1010)), 1010, "and then its name");
        let mut d = named();
        assert_eq!(d.see(1180, MEET, A, Some(1178)), 95, "the same meeting after 3 minutes, its code first");
        assert_eq!(d.see(1190, MEET, "Design review", Some(1178)), 95);
    }

    #[test]
    fn a_microphone_that_is_never_let_go_does_not_mix_two_rooms() {
        let mut d = Day::default();
        d.see(100, MEET, A, Some(95));
        for second in (200..1500).step_by(2) {
            assert_eq!(d.see(second, MEET, B, Some(95)), 200, "the second room, at {second}");
        }
        let mut d = Day::default();
        d.see(100, MEET, A, Some(95));
        d.see(1000, MEET, A, Some(95));
        for second in (1002..1900).step_by(2) {
            d.see(second, MEET, if second == 1002 { B } else { "" }, Some(95));
        }
        assert_eq!(d.see(1902, MEET, A, Some(95)), 95, "a look at another room, 15 minutes on other pages, and back");
    }

    #[test]
    fn a_room_is_forgotten_after_10_minutes_also_when_no_call_comes() {
        let mut d = Day::default();
        d.see(100, MEET, A, Some(95));
        d.see(101, "", "", None);
        d.0.forget(None, 701_000);
        assert_eq!((d.0.known.len(), d.0.next(701_000)), (1, Some(701_001)), "the island wakes up for it");
        d.0.forget(None, 701_001);
        assert_eq!((d.0.known.len(), d.0.next(701_001)), (0, None), "and then sleeps");
        // The old room stays as long as the microphone does, and nobody wakes up again and again for it.
        d.see(1000, MEET, A, Some(995));
        d.see(1100, MEET, B, Some(995));
        d.see(3000, MEET, B, Some(995));
        assert_eq!((d.0.known.len(), d.0.next(3_000_000)), (2, Some(3_600_001)));
        d.see(3001, MEET, B, None);
        assert_eq!(d.0.known.len(), 1, "the browser let go of it");
    }

    #[test]
    fn the_earliest_start_counts() {
        let mut d = Day::default();
        assert_eq!(d.see(100, MEET, A, None), 100, "found while muted");
        assert_eq!(d.see(110, MEET, A, Some(60)), 60, "the camera runs since before");
        assert_eq!(d.see(120, MEET, A, Some(115)), 60);
    }

    #[test]
    fn an_app_without_a_room_goes_on_after_seconds_only() {
        let mut d = Day::default();
        d.see(100, "Slack", "", Some(95));
        d.see(3000, "", "", None);
        assert_eq!(d.see(3005, "Slack", "", Some(3004)), 95, "an hour of silence between two looks is no gap, and 5 s are another microphone");
        d.see(3100, "", "", None);
        assert_eq!(d.see(3130, "Slack", "", Some(3129)), 3129, "the next call");
        assert_eq!(d.see(3131, "Zoom", "", Some(3130)), 3131, "another app in the same browser, while the first one was still there");
    }

    #[test]
    fn a_page_out_of_sight_is_not_sure_to_be_the_same_call() {
        let back = |second| {
            let mut d = Day::default();
            d.see(100, "Teams", "", Some(95));
            d.see(200, "Teams", "", None);
            d.1.as_mut().unwrap().doubt = true;
            d.see(second, "Teams", "", Some(second))
        };
        assert_eq!((back(210), back(300)), (95, 300));
        let mut d = Day::default();
        d.see(100, MEET, A, None);
        d.1.as_mut().unwrap().doubt = true;
        assert_eq!(d.see(4000, MEET, A, Some(4000)), 100, "but its room says it");
    }

    #[test]
    fn a_meeting_shows_from_10_minutes_before_until_5_minutes_after_its_start() {
        let meeting = |start| Meeting { title: format!("{start}"), start: start * MINUTE, ..Meeting::default() };
        let mut now = Now { meetings: vec![meeting(60), meeting(65)], ..Now::default() };
        let mut at = |minute: u64| {
            now.time = minute * MINUTE;
            (now.meeting().map(|m| m.title.clone()).unwrap_or_default(), now.next().unwrap_or_default() / MINUTE)
        };
        assert_eq!(at(49), ("".into(), 50));
        assert_eq!(at(50), ("60".into(), 55), "the next change is the one before the second meeting");
        assert_eq!(at(64), ("60".into(), 65));
        assert_eq!(at(65), ("65".into(), 70), "the first one had its time");
        assert_eq!(at(70), ("".into(), 0));
    }

    #[test]
    fn a_pause_and_a_timer_that_ended_go_by_themselves() {
        let music = Music { paused: 1000, ..Music::default() };
        let timer = Timer { end: 5000, paused: None, whole: 5000, told: false };
        let mut now = Now { time: 1000, music: Some(music), timer: Some(timer), ..Now::default() };
        assert_eq!((now.running(), now.next()), (vec![Thing::Timer, Thing::Music], Some(5000)));
        now.time = 5000;
        assert_eq!((now.running().len(), now.next()), (2, Some(31_000)), "its end can be seen");
        now.time = 31_000;
        assert_eq!((now.running(), now.next()), (vec![Thing::Timer], Some(65_000)));
        now.time = 65_000;
        assert_eq!((now.running(), now.next()), (vec![], None));
        now.timer = Some(Timer { end: 0, paused: Some(9000), whole: 9000, told: false });
        assert_eq!((now.running(), now.next()), (vec![Thing::Timer], None), "a paused one stays, and nothing has to wake up for it");
    }

    #[test]
    fn it_is_drawn_again_exactly_when_a_number_changes() {
        let timer = |end, whole| Some(Timer { end, paused: None, whole, told: false });
        let mut now = Now { time: 10_300, timer: timer(15_000, 600_000), ..Now::default() };
        let small = Form::Small(Thing::Timer, None);
        assert_eq!(now.tick(small), Some(700), "4.7 s are left and it says 0:05, at 4.0 it says 0:04");
        now.time = 11_000;
        assert_eq!((now.tick(small), now.tick(Form::Tiny(Thing::Timer))), (Some(1000), Some(10_000)), "a line needs only one step for each pixel");
        assert_eq!(now.tick(Form::Brief(crate::show::Bit::Runs(Thing::Timer), None)), Some(1000), "over a title bar its seconds can be read");
        now.call = Some(Call { app: "Zoom".into(), since: 10_250, ..Call::default() });
        assert_eq!(now.tick(Form::Small(Thing::Call, Some(Thing::Timer))), Some(250));
        now.music = Some(Music { playing: true, at: 500, told: 11_000, length: 9000, rate: 1.0, ..Music::default() });
        assert_eq!((now.tick(Form::Small(Thing::Music, None)), now.tick(Form::Large(Thing::Music))), (Some(MINUTE - now.time % MINUTE), Some(500)), "a small one shows only the time of day");
        now.meetings = vec![Meeting { start: 11_000 + 8 * MINUTE - 1, end: 0, ..Meeting::default() }];
        assert_eq!(now.tick(Form::Small(Thing::Meeting, None)), Some(MINUTE - 1), "from 8 min to 7 min");
        now.time = 15_000;
        assert_eq!(now.tick(small), None, "it ended");
        assert_eq!((now.tick(Form::Line), now.tick(Form::Clock)), (None, Some(45_000)), "the line never, the clock at the next minute");
    }
}
