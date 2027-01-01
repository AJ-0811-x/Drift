//! Everything the island knows at this moment. The sources fill it, and the pictures are drawn from it.
use crate::{
    draw::{over, Picture},
    show::{Below, Form, Thing},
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
    /// The window that can be brought to the front. 0 without one.
    pub window: isize,
    /// When the app let go of the microphone. 0 while it runs. It may only have changed to another one.
    pub over: u64,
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
    /// A turn of Claude ended.
    Finished(String),
    /// Claude waits for the person.
    Asks(String),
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
    pub news: Option<News>,
    /// Degrees of the processor, and when the dock told them.
    pub heat: Option<(u8, u64)>,
    pub battery: Option<u8>,
    /// Claude waits for an answer: the line is amber.
    pub waiting: bool,
    /// Percent of Claude's week that is used.
    pub week: Option<(u8, u64)>,
}

impl Now {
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
                let clock = matches!(main, Thing::Music | Thing::Privacy).then_some(minute);
                second(main, false, true).into_iter().chain(beside.and_then(|t| second(t, false, false))).chain(clock).min()
            }
            Form::Tools => second(Thing::Timer, true, true).into_iter().chain([minute]).min(),
            Form::Large(thing) => second(thing, true, true),
            Form::Tiny(thing) => second(thing, false, false),
            Form::Clock => Some(minute),
            Form::News | Form::Away | Form::Line => None,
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
        "week" => n.week = Some((number.unwrap_or(85) as u8, u64::MAX)),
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
