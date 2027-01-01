//! How everything looks: each thing as a small pill, as a large one, and tiny. All sizes are for a screen at 100 %.
mod chart;
mod messages;

use crate::{
    draw::*,
    now::{Call, Now, Timer},
    own::Tile,
    show::{Bit, Form, Thing},
};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::{GetTimeFormatEx, TIME_NOSECONDS},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

/// The height of a pill, and of the tiny piece.
pub const SMALL: f32 = 36.0;
pub const TINY: f32 = 8.0;
/// The readable piece over a title bar, as low as it can be read.
pub const BRIEF: f32 = 22.0;
/// A longer title stays away from it, because it lies on the tabs of a browser.
const TITLE: f32 = 130.0;
/// The coloured line in the tiny piece, 44 px wide.
const LINE: [f32; 4] = [8.0, 2.0, 28.0, 3.0];
/// An opened card: one row, and never wider than this. It lies on the tabs of a browser.
pub const ROW: f32 = 44.0;
pub const WIDE: f32 = 260.0;
/// A small picture and a progress bar need a second row.
pub const TWO: f32 = 80.0;
/// A round button in a card.
const KEY: f32 = 32.0;
/// A window with an arrow: brings the window to the front.
const OPEN: &str = "\u{e8a7}";
pub const ROUND: f32 = 34.0;

const BLACK: u32 = 0xff00_0000;
/// The ground of a button, and of a line that is not full.
const PLATE: u32 = 0x29ff_ffff;
/// How much higher the quick tools are with own buttons.
const OWN: f32 = 72.0;
/// How many bars say that music plays, and how wide one of them is. The gaps are as wide.
pub const BARS: usize = 5;
const BAR: f32 = 2.0;

/// What can be pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Back,
    Play,
    Next,
    Mute,
    App,
    /// The microphone of a call that is muted in its app: to the place where that is changed.
    There,
    Join,
    Pause,
    More,
    End,
    Window,
    /// The cross of a news pill.
    Close,
    /// Starts a timer, or shows the one that runs.
    Timer,
    /// To the window that plays.
    Go,
    Tools,
    /// Who is working.
    Chart,
    /// One of the own buttons of the person.
    Own(u8),
    /// The program of this number in the list of those with messages.
    Open(u8),
    /// The messages are not counted any more.
    Clear,
    /// The page of the newest version.
    Newest,
}

/// The button under the mouse, and whether it is held.
pub type Press = Option<(Act, bool)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    /// Left, top, width and height.
    pub area: [i32; 4],
    /// What a screen reader says.
    pub name: String,
    pub act: Act,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bars {
    pub area: [i32; 4],
    pub colour: u32,
    pub plays: bool,
}

/// One piece of the island: what stands in it, and what can be pressed.
#[derive(Clone, Default)]
pub struct Face {
    /// Everything but the badge and the bars.
    pub picture: Picture,
    /// The sign at its left. From small to large it flies to its new place.
    pub badge: Option<(Picture, [i32; 2])>,
    pub bars: Option<Bars>,
    pub buttons: Vec<Button>,
    /// For a screen reader.
    pub says: String,
    /// What it is about. While this stays the same only numbers change, and nothing fades.
    pub what: String,
}

/// Seconds as 4:12 or 1:02:05.
fn clock(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// The last second of a timer is not 0:00 yet.
fn left(timer: &Timer, time: u64) -> String {
    clock(timer.left(time).div_ceil(1000))
}

fn local(time: u64) -> SYSTEMTIME {
    let ticks = (time + 11_644_473_600_000) * 10_000; // since 1601, in steps of 100 ns
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut here);
    }
    here
}

/// The time of day in the person's own format.
fn time_of_day(time: u64) -> String {
    let mut text = [0u16; 80];
    let n = unsafe { GetTimeFormatEx(None, TIME_NOSECONDS, Some(&local(time)), None, Some(&mut text)) };
    String::from_utf16_lossy(&text[..n.max(1) as usize - 1])
}

fn until(start: u64, time: u64) -> String {
    match start.saturating_sub(time).div_ceil(60_000) {
        0 => "now".into(),
        minutes => format!("in {minutes} min"),
    }
}

/// Another song or another meeting is something else, and another second of it is not.
fn about(thing: Thing, now: &Now) -> String {
    let title = match thing {
        Thing::Music => now.music.as_ref().map(|m| m.title.as_str()),
        Thing::Meeting => now.meeting().map(|m| m.title.as_str()),
        _ => None,
    };
    format!("{thing:?} {}", title.unwrap_or_default())
}

pub struct Artist {
    pen: Pen,
    scale: f32,
    /// The size of the screen at 100 %, which only the chart can fill.
    pub screen: [f32; 2],
}

impl Artist {
    pub fn new(scale: f32) -> windows::core::Result<Artist> {
        Ok(Artist { pen: Pen::new()?, scale, screen: [1280.0, 720.0] })
    }

    /// For another screen.
    pub fn scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    pub fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    fn area(&self, area: [f32; 4]) -> [f32; 4] {
        area.map(|v| self.px(v) as f32)
    }

    fn words(&self, text: &str, size: f32, weight: i32, most: f32) -> Words {
        self.pen.words(text, size * self.scale, weight, self.px(most))
    }

    fn sign(&self, sign: &str, size: f32) -> Words {
        self.pen.solid(sign, self.px(size) as f32)
    }

    fn blank(&self, w: f32, h: f32) -> Face {
        Face { picture: Picture::new(self.px(w), self.px(h)), ..Face::default() }
    }

    pub fn main(&self, form: Form, now: &Now, press: Press) -> Option<Face> {
        let (mut f, what) = match form {
            Form::Away => return None,
            Form::Line => {
                let mut f = self.blank(44.0, TINY);
                // A microphone that is off counts more than a question that waits.
                let (colour, says) = match (mic(now), now.waiting) {
                    (Some(RED), _) => (RED, "Island, microphone off"),
                    (Some(_), _) => (DIM, "Island"),
                    (_, true) => (ORANGE, "Island, Claude needs you"),
                    _ => (BLUE, "Island"),
                };
                f.says = says.into();
                let line = self.area(LINE);
                f.picture.round_box(line, line[3] / 2.0, colour);
                (f, says.into())
            }
            Form::Tools => (self.tools(now, press), "tools".into()),
            Form::Chart => (now.team.as_ref().map_or_else(|| self.tools(now, press), |t| self.chart(t, now.time, if now.own.is_empty() { 0.0 } else { OWN })), "chart".into()),
            Form::Clock => (self.clock_face(now), "clock".into()),
            Form::Tiny(thing) => (self.tiny(thing, now), about(thing, now)),
            Form::Brief(first, second) => (self.brief(first, second, now), if let Bit::Runs(thing) = first { about(thing, now) } else { "needs".into() }),
            Form::Small(thing, _) => (self.small(thing, now), about(thing, now)),
            Form::News => (self.news(now, press)?, now.news.as_ref().map(|n| format!("{:?}", std::mem::discriminant(n))).unwrap_or_default()),
            Form::Large(thing) => (self.large(thing, now, press)?, about(thing, now)),
        };
        f.what = what;
        Some(f)
    }

    /// The small round piece with what comes second.
    pub fn beside(&self, thing: Thing, now: &Now) -> Face {
        let mut f = self.blank(SMALL, SMALL);
        f.badge = Some(self.seat(self.sign_of(thing, now)));
        f.says = self.says(thing, now);
        f.what = about(thing, now);
        f
    }

    /// The round sign of a thing: 24 in a pill, 28 in a card.
    fn badge(&self, thing: Thing, now: &Now, size: f32) -> Picture {
        let s = self.px(size);
        let (mut p, all) = (Picture::new(s, s), [0.0, 0.0, s as f32, s as f32]);
        let round = s as f32 / 2.0;
        let mut disc = |colour, sign: &str| {
            p.round_box(all, round, colour);
            let sign = self.sign(sign, size * 0.6);
            sign.draw(&mut p, (s - sign.w) / 2, s / 2, BLACK);
        };
        let wide = (size * 0.125 * self.scale).max(2.0);
        match thing {
            Thing::Messages => return self.waiting_badge(now, size),
            Thing::Call => disc(GREEN, "\u{e717}"),
            Thing::Privacy if size > 24.0 => match now.uses.camera {
                Some(_) => disc(GREEN, "\u{ea0c}"),
                None => disc(ORANGE, "\u{ec71}"),
            },
            Thing::Privacy => {
                let d = self.px(10.0) as f32;
                let colour = if now.uses.camera.is_some() { GREEN } else { ORANGE };
                p.round_box([(s as f32 - d) / 2.0, (s as f32 - d) / 2.0, d, d], d / 2.0, colour);
            }
            Thing::Timer => {
                let part = now.timer.as_ref().map_or(1.0, |t| t.part(now.time));
                p.ring(all, wide, 1.0, PLATE);
                p.ring(all, wide, part, WHITE);
            }
            Thing::Copying => {
                p.ring(all, wide, 1.0, PLATE);
                p.ring(all, wide, now.copying.as_ref().map_or(0.0, |c| c.percent as f32 / 100.0), BLUE);
            }
            Thing::Meeting => {
                // A page of a calendar with the day on it.
                p.round_box(all, s as f32 * 0.36, WHITE);
                let top = s as f32 * 0.3;
                p.fill([0.0, 0.0, s as f32, top], RED, |x, y| distance(x, y, all, s as f32 * 0.36).max(y - top));
                let day = now.meeting().map_or(0, |m| local(m.start).wDay);
                let day = self.pen.words(&day.to_string(), size * 0.54 * self.scale, 600, s * 2);
                day.draw(&mut p, (s - day.w) / 2, (s as f32 * 0.65).round() as i32, 0xff1c_1c1e);
            }
            Thing::Music => {
                let corners = s as f32 * 0.36;
                if let Some(art) = now.music.as_ref().and_then(|m| m.picture.as_ref()) {
                    return art.sized(s, s).rounded(corners);
                }
                p.round_box(all, corners, 0xff3a_3a3c);
                let sign = self.sign("\u{ec4f}", size * 0.6);
                sign.draw(&mut p, (s - sign.w) / 2, s / 2, WHITE);
            }
        }
        p
    }

    /// What a screen reader says about a thing.
    fn says(&self, thing: Thing, now: &Now) -> String {
        let time = now.time;
        let says = match thing {
            Thing::Call => now.call.as_ref().map(|c| {
                format!("Call in {}, {}{}", c.app, clock(time.saturating_sub(c.since) / 1000), if c.muted { ". Microphone off for all apps".into() } else { muted_in(now).map_or(String::new(), |words| format!(". {words}")) })
            }),
            Thing::Meeting => now.meeting().map(|m| {
                let end = if m.end > m.start { format!(" to {}", time_of_day(m.end)) } else { String::new() };
                format!("{}, {}{end}, {}", m.title, time_of_day(m.start), until(m.start, time))
            }),
            Thing::Timer => now.timer.as_ref().map(|t| match (t.left(time), t.paused) {
                (0, _) => "Time is up".into(),
                (_, None) => format!("Timer, {} left", left(t, time)),
                (_, Some(_)) => format!("Timer paused, {} left", left(t, time)),
            }),
            Thing::Copying => now.copying.as_ref().map(|c| format!("{}, {}% done", if c.what.is_empty() { "Copying files" } else { &c.what }, c.percent)),
            Thing::Music => now.music.as_ref().map(|m| {
                let by = if m.artist.is_empty() { String::new() } else { format!(", {}", m.artist) };
                format!("{}{by}{}", m.title, if m.playing { "" } else { ", paused" })
            }),
            Thing::Privacy => Some([Some(self.in_use(now)), now.uses.camera.clone().or(now.uses.microphone.clone())].into_iter().flatten().collect::<Vec<_>>().join(": ")),
            Thing::Messages => Some(self.waiting_says(now)),
        };
        says.unwrap_or_default()
    }

    fn in_use(&self, now: &Now) -> String {
        match (&now.uses.camera, &now.uses.microphone) {
            (Some(_), Some(_)) => "Camera and microphone in use",
            (Some(_), None) => "Camera in use",
            _ => "Microphone in use",
        }
        .into()
    }

    /// A line of light at the edge of the screen. For a copy and a timer it is as long as what is done or left.
    fn tiny(&self, thing: Thing, now: &Now) -> Face {
        let mut f = self.blank(44.0, TINY);
        let part = match thing {
            Thing::Timer => now.timer.as_ref().map_or(1.0, |t| t.part(now.time)),
            Thing::Copying => now.copying.as_ref().map_or(0.0, |c| c.percent as f32 / 100.0),
            _ => 1.0,
        };
        let colour = match thing {
            Thing::Call => GREEN,
            // Not orange: that is a question that waits.
            Thing::Meeting | Thing::Timer | Thing::Messages => WHITE,
            // Not blue as in its pill: that is the line at rest.
            Thing::Copying => PURPLE,
            Thing::Music => now.music.as_ref().map_or(WHITE, |m| m.colour()),
            Thing::Privacy => if now.uses.camera.is_some() { GREEN } else { ORANGE },
        };
        // Muted is the whole line, no matter where. A question that waits stays in sight too, but a call stays green.
        let colour = match (mic(now), now.waiting) {
            (Some(RED), _) => RED,
            (Some(_), _) => DIM,
            (_, true) if thing != Thing::Call => ORANGE,
            _ => colour,
        };
        let mut line = self.area(if thing == Thing::Privacy { [20.0, 1.5, 4.0, 4.0] } else { LINE });
        if part < 1.0 {
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * part).max(line[3]);
        }
        f.picture.round_box(line, line[3] / 2.0, colour);
        f.says = self.says(thing, now);
        if mic(now).is_some() {
            f.says += &if thing == Thing::Call { String::new() } else { off_says(now) };
        } else if now.waiting {
            f.says += ", Claude needs you";
        }
        f
    }

    /// The sign of a thing in the readable piece, and its colour.
    fn bit(&self, bit: Bit, now: &Now) -> (&'static str, u32) {
        match bit {
            Bit::Needs => ("\u{e897}", ORANGE),
            Bit::Runs(Thing::Call) if mic(now).is_some() => ("\u{f781}", mic(now).unwrap_or(RED)),
            Bit::Runs(Thing::Call) => ("\u{e717}", GREEN),
            Bit::Runs(Thing::Meeting) => ("\u{e787}", WHITE),
            Bit::Runs(Thing::Timer) => ("\u{e916}", WHITE),
            Bit::Runs(Thing::Copying) => ("\u{e8c8}", PURPLE),
            Bit::Runs(Thing::Music) => ("\u{ec4f}", WHITE),
            Bit::Runs(Thing::Privacy) if now.uses.camera.is_some() => ("\u{ea0c}", WHITE),
            Bit::Runs(Thing::Privacy) if mic(now).is_some() => ("\u{f781}", mic(now).unwrap_or(RED)),
            Bit::Runs(Thing::Privacy) => ("\u{ec71}", WHITE),
            Bit::Runs(Thing::Messages) => ("\u{e8bd}", WHITE),
        }
    }

    /// Over a title bar: a sign and the one thing that matters, and only the sign of what comes second.
    fn brief(&self, first: Bit, second: Option<Bit>, now: &Now) -> Face {
        let (time, middle) = (now.time, self.px(BRIEF / 2.0));
        let (place, whom) = if first == Bit::Runs(Thing::Messages) { self.waiting_brief(now) } else { Default::default() };
        // The words, their colour, and the longest that they become while only numbers run.
        let (text, colour, longest) = match first {
            Bit::Needs => ("needs you".into(), ORANGE, String::new()),
            Bit::Runs(Thing::Call) => {
                let text = clock(now.call.as_ref().map_or(0, |c| time.saturating_sub(c.since)) / 1000);
                match now.lost() {
                    Some(_) => (format!("{text} ?"), GREY, "00:00 ?".into()),
                    None => (text, if now.off() { RED } else { GREEN }, "00:00".into()),
                }
            }
            Bit::Runs(Thing::Meeting) => (now.meeting().map_or(String::new(), |m| until(m.start, time)), WHITE, String::new()),
            Bit::Runs(Thing::Timer) => match &now.timer {
                Some(t) if t.left(time) > 0 => (left(t, time), if t.paused.is_some() { GREY } else { WHITE }, clock(t.whole.div_ceil(1000))),
                _ => ("Time is up".into(), WHITE, String::new()),
            },
            Bit::Runs(Thing::Copying) => (format!("{}%", now.copying.as_ref().map_or(0, |c| c.percent)), WHITE, "100%".into()),
            Bit::Runs(Thing::Music) => (now.music.as_ref().map_or(String::new(), |m| m.title.trim().into()), WHITE, String::new()),
            Bit::Runs(Thing::Privacy) => (String::new(), WHITE, String::new()),
            Bit::Runs(Thing::Messages) => (place.clone(), WHITE, String::new()),
        };
        let words = |text: &str| self.words(text, 12.0, 600, if first == Bit::Runs(Thing::Messages) { TITLE } else { 2.0 * TITLE });
        let text = (!text.is_empty()).then(|| words(&text)).filter(|w| first != Bit::Runs(Thing::Music) || w.w <= self.px(TITLE));
        // All digits are as wide as a 0, so the piece stands still while they run.
        let steady = words(&longest.replace(|c: char| c.is_ascii_digit(), "0")).w;

        let (edge, size) = (self.px(9.0), self.px(13.0));
        let sign = |bit| {
            let (sign, colour) = self.bit(bit, now);
            // Filled, a stopwatch is only a disc and a calendar only a box at this size.
            let open = matches!(bit, Bit::Runs(Thing::Timer | Thing::Meeting));
            let (mut p, sign) = (Picture::new(size, size), if open { self.pen.sign(sign, size as f32) } else { self.sign(sign, 13.0) });
            sign.draw(&mut p, (size - sign.w) / 2, size / 2, colour);
            p
        };
        let mut f = Face::default();
        let mut x = edge;
        if first == Bit::Runs(Thing::Music) && now.music.is_some() {
            let wide = self.px(BAR).max(2) * (2 * BARS as i32 - 1);
            x += wide;
            f.bars = self.bars(now, 0.0, BRIEF / 2.0, 10.0).map(|b| Bars { area: [edge, b.area[1], b.area[2], b.area[3]], ..b });
        } else {
            f.badge = Some((sign(first), [x, middle - size / 2]));
            x += size;
        }
        let at = x + self.px(5.0);
        if let Some(text) = &text {
            x = at + text.w.max(steady);
        }
        let whom = whom.map(|w| (x + self.px(5.0), w));
        let end = x; // of the words, without the name
        x = whom.as_ref().map_or(x, |(at, w)| at + w.w);
        let off = mic(now).filter(|_| [Some(first), second].into_iter().flatten().all(|b| self.bit(b, now).0 != "\u{f781}"));
        let signs = [second.map(sign), off.map(|colour| {
            let (mut p, sign) = (Picture::new(size, size), self.sign("\u{f781}", 13.0));
            sign.draw(&mut p, (size - sign.w) / 2, size / 2, colour);
            p
        })];
        let signs: Vec<Picture> = signs.into_iter().flatten().collect();
        let gap = self.px(8.0);
        f.picture = Picture::new(x + signs.len() as i32 * (gap + size) + edge, self.px(BRIEF));
        if let Some(text) = text {
            text.draw(&mut f.picture, at + (end - at - text.w) / 2, middle, colour);
        }
        if let Some((at, whom)) = whom {
            whom.draw(&mut f.picture, at, middle, GREY);
        }
        for p in signs {
            f.picture.lay(&p, x + gap, middle - size / 2, 1.0);
            x += gap + size;
        }

        let say = |bit| match bit {
            Bit::Needs => "Claude needs you".into(),
            Bit::Runs(Thing::Messages) => self.waiting_brief_says(now),
            Bit::Runs(thing) => self.says(thing, now),
        };
        f.says = [Some(first), second].into_iter().flatten().map(say).collect::<Vec<_>>().join(", ");
        if first != Bit::Runs(Thing::Call) {
            f.says += &off_says(now);
        }
        f
    }

    /// The line, opened: the time, and the temperature of the processor. Without it the battery.
    fn clock_face(&self, now: &Now) -> Face {
        let heat = now.heat.filter(|h| now.time.saturating_sub(h.1) < 30_000 && !(now.battery_first && now.battery.is_some()));
        let second = match (heat, now.battery) {
            (Some((degrees, _)), _) => Some((format!("{degrees}\u{b0}"), "processor")),
            (None, Some(percent)) => Some((format!("{percent} %"), "battery")),
            _ => None,
        };
        let time = time_of_day(now.time);
        let mut words = vec![(self.words(&time, 15.0, 600, 90.0), 0, WHITE)];
        if let Some((number, name)) = &second {
            words.push((self.words(number, 13.0, 600, 60.0), 16, WHITE));
            words.push((self.words(name, 13.0, 400, 90.0), 5, GREY));
        }
        // Gone when the week started new and nothing was heard since.
        let week = now.week.filter(|w| now.time < w.1.saturating_mul(1000)).map(|w| w.0);
        if let Some(week) = week {
            words.push((self.words("week", 13.0, 400, 60.0), 16, GREY));
            words.push((self.words(&format!("{week} %"), 13.0, 600, 60.0), 5, if week >= 85 { ORANGE } else { WHITE }));
        }
        let mut f = self.blank(if week.is_some() { 320.0 } else { 232.0 }, SMALL);
        let mut x = (f.picture.w - words.iter().map(|(w, gap, _)| w.w + self.px(*gap as f32)).sum::<i32>()) / 2;
        for (word, gap, colour) in words {
            x += self.px(gap as f32);
            word.draw(&mut f.picture, x, self.px(SMALL / 2.0), colour);
            x += word.w;
        }
        f.says = match second {
            Some((number, name)) => format!("{time}, {name} {number}"),
            None => time,
        };
        if let Some(week) = week {
            f.says += &format!(", Claude's week {week} %");
        }
        f
    }

    /// A pill with a badge and some words. Each word has its colour and its longest width.
    fn line(&self, badge: Option<Picture>, words: &[(&str, u32, f32)]) -> Face {
        let (mut x, gap) = (self.px(if badge.is_some() { 38.0 } else { 16.0 }), self.px(10.0));
        let words: Vec<(Words, i32, u32)> = words.iter().map(|(text, colour, most)| {
            let word = self.words(text, 13.0, 600, *most);
            let at = x;
            x += word.w + gap;
            (word, at, *colour)
        }).collect();
        let mut f = Face { picture: Picture::new(x - gap + self.px(14.0), self.px(SMALL)), ..Face::default() };
        for (word, x, colour) in words {
            word.draw(&mut f.picture, x, self.px(SMALL / 2.0), colour);
        }
        f.badge = badge.map(|b| self.seat(b));
        f
    }

    /// The sign in the round end of a pill. A square one is a little smaller, so its corners stay clear of the edge.
    fn sign_of(&self, thing: Thing, now: &Now) -> Picture {
        self.badge(thing, now, if matches!(thing, Thing::Meeting | Thing::Music) { 22.0 } else { 24.0 })
    }

    fn seat(&self, badge: Picture) -> (Picture, [i32; 2]) {
        let at = (self.px(SMALL) - badge.h) / 2;
        (badge, [at; 2])
    }

    fn small(&self, thing: Thing, now: &Now) -> Face {
        let badge = Some(self.sign_of(thing, now));
        let time = now.time;
        let mut f = match thing {
            Thing::Call => {
                let call = now.call.as_ref();
                let time = clock(call.map_or(0, |c| time.saturating_sub(c.since)) / 1000);
                let mut f = self.line(badge, &[(&time, if now.lost().is_some() { GREY } else { GREEN }, 90.0)]);
                if mic(now).is_some() {
                    self.mic_off(&mut f, now);
                }
                f
            }
            Thing::Meeting => {
                let (title, start) = now.meeting().map_or(("", 0), |m| (&m.title, m.start));
                self.line(badge, &[(title, WHITE, 180.0), (&until(start, time), GREY, 80.0)])
            }
            Thing::Timer => {
                let text = now.timer.as_ref().map_or(String::new(), |t| if t.left(time) == 0 { "Time is up".into() } else { left(t, time) });
                self.line(badge, &[(&text, WHITE, 90.0)])
            }
            Thing::Copying => self.line(badge, &[(&format!("{}%", now.copying.as_ref().map_or(0, |c| c.percent)), WHITE, 60.0)]),
            Thing::Music => {
                let mut f = self.line(badge, &[(&time_of_day(time), WHITE, 90.0)]);
                if mic(now).is_some() {
                    self.mic_off(&mut f, now);
                }
                let wide = f.picture.w as f32 / self.scale + 34.0;
                f.picture = f.picture.wider(self.px(wide));
                f.bars = self.bars(now, wide - 14.0, SMALL / 2.0, 14.0);
                f
            }
            Thing::Messages => self.waiting_small(now),
            Thing::Privacy => {
                let mut f = self.line(badge, &[(&time_of_day(time), WHITE, 90.0)]);
                if mic(now).is_some() {
                    self.mic_off(&mut f, now);
                }
                f
            }
        };
        // A muted microphone stays in sight on every pill.
        if mic(now).is_some() && !matches!(thing, Thing::Call | Thing::Music | Thing::Privacy) {
            self.mic_off(&mut f, now);
        }
        f.says = self.says(thing, now);
        if matches!(thing, Thing::Music | Thing::Privacy | Thing::Messages) {
            f.says += &format!(", {}", time_of_day(time));
        }
        if thing != Thing::Call {
            f.says += &off_says(now);
        }
        f
    }

    /// The crossed microphone at the right end of a pill.
    fn mic_off(&self, f: &mut Face, now: &Now) {
        let (sign, x) = (self.pen.sign("\u{f781}", self.px(16.0) as f32), f.picture.w - self.px(6.0));
        f.picture = f.picture.wider(x + sign.w + self.px(10.0));
        sign.draw(&mut f.picture, x, self.px(SMALL / 2.0), mic(now).unwrap_or(RED));
        if now.lost().is_some() {
            let (words, x) = (self.words("?", 13.0, 600, 20.0), f.picture.w - self.px(7.0));
            f.picture = f.picture.wider(x + words.w + self.px(10.0));
            words.draw(&mut f.picture, x, self.px(SMALL / 2.0), GREY);
        }
    }

    /// The time and one number, four tools, the own buttons, and last who is working beside Claude's week.
    fn tools(&self, now: &Now, press: Press) -> Face {
        let week = now.week.filter(|w| now.time < w.1.saturating_mul(1000)).map(|w| w.0);
        let more = if now.own.is_empty() { 0.0 } else { OWN };
        // The same height with the week alone, so nothing grows when the first look at the projects is done.
        let mut f = self.blank(376.0, more + if now.team.is_some() || week.is_some() { 176.0 } else { 134.0 });
        let time = time_of_day(now.time);
        let heat = now.heat.filter(|h| now.time.saturating_sub(h.1) < 30_000 && !(now.battery_first && now.battery.is_some()));
        let second = heat.map(|h| format!("{}\u{b0} processor", h.0)).or(now.battery.map(|p| format!("{p} % battery"))).unwrap_or_default();
        let big = self.words(&time, 17.0, 600, 120.0);
        big.draw(&mut f.picture, self.px(18.0), self.px(24.0), WHITE);
        self.words(&second, 13.0, 400, 160.0).draw(&mut f.picture, self.px(30.0) + big.w, self.px(24.0), GREY);
        f.says = format!("Quick tools, {time}");

        let at = |i: usize| [12.0 + (i % 2) as f32 * 179.0, 44.0 + (i / 2) as f32 * 42.0, 173.0, 36.0];
        let plain = [PLATE, WHITE];
        let timer = now.timer.as_ref().filter(|t| t.left(now.time) > 0).map(|t| format!("{} left", left(t, now.time)));
        let name = timer.as_ref().map_or("Start a timer of 5 minutes".into(), |t| format!("Timer, {t}"));
        self.button(&mut f, at(0), Some(("\u{e916}", 16.0)), timer.as_deref().unwrap_or("5 min timer"), plain, Act::Timer, &name, press);
        let (sign, text, look) = if now.muted || now.deaf { ("\u{f781}", "Mic is off", [RED, WHITE]) } else { ("\u{ec71}", "Mute mic", plain) };
        self.button(&mut f, at(1), Some((sign, 16.0)), text, look, Act::Mute, &format!("{text}, microphone"), press);
        // What is not there is grey and cannot be pressed.
        let (sign, text) = match &now.music {
            Some(m) if m.playing => ("\u{f8ae}", "Pause music"),
            Some(_) => ("\u{f5b0}", "Play music"),
            None => ("\u{ec4f}", "No music"),
        };
        let there = now.music.is_some();
        self.button(&mut f, at(2), Some((sign, 16.0)), text, [PLATE, if there { WHITE } else { GREY }], Act::Play, text, press);
        if !there {
            f.buttons.pop();
        }
        let call = now.call.as_ref().filter(|c| c.window != 0);
        let hidden = now.call.as_ref().filter(|c| c.window == 0 && c.over == 0).map(|c| format!("Call in {}", c.app));
        let join = call.map(|c| format!("Open {}", c.app)).or(now.coming().filter(|_| hidden.is_none()).map(|m| format!("Join {}", time_of_day(m.start))));
        let ink = if join.is_some() { WHITE } else { GREY };
        let text = join.as_deref().or(hidden.as_deref()).unwrap_or("No meeting");
        self.button(&mut f, at(3), Some(("\u{e714}", 16.0)), text, [PLATE, ink], if call.is_some() { Act::App } else { Act::Join }, text, press);
        if join.is_none() {
            f.buttons.pop();
            f.says += &hidden.map_or(String::new(), |words| format!(", {words}"));
        }

        self.own(&mut f, &now.own, press);
        if let Some(team) = &now.team {
            self.who(&mut f, team, week, more, press);
        } else if let Some(week) = week {
            let y = self.px(more + 146.0);
            self.words("Claude, this week", 13.0, 400, 140.0).draw(&mut f.picture, self.px(18.0), y, GREY);
            let mut line = self.area([140.0, more + 143.0, 172.0, 6.0]);
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * week.min(100) as f32 / 100.0).max(line[3]);
            let colour = if week >= 85 { ORANGE } else { WHITE };
            f.picture.round_box(line, line[3] / 2.0, colour);
            let number = self.words(&format!("{week} %"), 13.0, 600, 60.0);
            number.draw(&mut f.picture, self.px(358.0) - number.w, y, colour);
            f.says += &format!(", Claude's week {week} %");
        }
        f
    }

    /// The own buttons of the person: one row of round ones with their names below.
    fn own(&self, f: &mut Face, all: &[Tile], press: Press) {
        let wide = (352.0 / all.len().max(1) as f32).min(88.0);
        let left = (376.0 - wide * all.len() as f32) / 2.0;
        for (n, tile) in all.iter().enumerate() {
            let (middle, act) = (left + wide * (n as f32 + 0.5), Act::Own(n as u8));
            self.button(f, [middle - 22.0, 132.0, 44.0, 44.0], tile.icon.is_none().then_some((&tile.sign.to_string(), 18.0)), "", [PLATE, WHITE], act, &tile.name, press);
            if let Some(icon) = &tile.icon {
                let size = self.px(24.0);
                f.picture.lay(&icon.sized(size, size), self.px(middle) - size / 2, self.px(154.0) - size / 2, 1.0);
            }
            let name = self.words(&tile.name, 11.0, 400, wide - 6.0);
            name.draw(&mut f.picture, self.px(middle) - name.w / 2, self.px(186.0), GREY);
            // The name belongs to the button.
            if let Some(b) = f.buttons.last_mut() {
                b.area = self.area([left + wide * n as f32, 128.0, wide, 68.0]).map(|v| v as i32);
            }
        }
    }

    /// The bars that say that music plays. `right` and `middle` say where they stand.
    fn bars(&self, now: &Now, right: f32, middle: f32, high: f32) -> Option<Bars> {
        let music = now.music.as_ref()?;
        let (bar, n) = (self.px(BAR).max(2), BARS as i32);
        let (w, h) = (bar * (2 * n - 1), self.px(high / 2.0) * 2);
        Some(Bars { area: [self.px(right) - w, self.px(middle) - h / 2, w, h], colour: music.colour(), plays: music.playing })
    }

    /// A pill with a sign and a line that is full to a part.
    fn level(&self, sign: &str, percent: u8, colour: u32) -> Face {
        let mut f = self.blank(158.0, SMALL);
        let sign = self.sign(sign, 18.0);
        sign.draw(&mut f.picture, self.px(23.0) - sign.w / 2, self.px(SMALL / 2.0), WHITE);
        let mut line = self.area([42.0, 15.0, 100.0, 6.0]);
        f.picture.round_box(line, line[3] / 2.0, PLATE);
        if percent > 0 {
            line[2] = (line[2] * percent.min(100) as f32 / 100.0).max(line[3]);
            f.picture.round_box(line, line[3] / 2.0, colour);
        }
        f
    }

    /// Words at the left, and at the right how full the battery is.
    fn battery(&self, text: &str, percent: u8, colour: u32) -> Face {
        let mut f = self.line(None, &[(text, WHITE, 160.0), ("", WHITE, 1.0), (&format!("{percent}%"), colour, 60.0)]);
        let x = f.picture.w - self.px(8.0);
        f.picture = f.picture.wider(x + self.px(26.0 + 3.0 + 13.0));
        let one = self.px(1.0).max(1) as f32;
        let [x, y, w, h] = [x as f32, self.px(11.5) as f32, self.px(26.0) as f32, self.px(13.0) as f32];
        let inside = [x + 2.0 * one, y + 2.0 * one, w - 4.0 * one, h - 4.0 * one];
        f.picture.fill([x, y, w, h], 0x8cff_ffff, |px, py| (distance(px, py, [x, y, w, h], h * 0.31) + one / 2.0).abs() - one / 2.0);
        f.picture.round_box([x + w + one, y + h * 0.33, 1.5 * one, h * 0.34], 0.75 * one, 0x8cff_ffff);
        f.picture.round_box([inside[0], inside[1], (inside[2] * percent.min(100) as f32 / 100.0).max(2.0 * one), inside[3]], h * 0.17, colour);
        f
    }

    /// A sign at the left and what Claude does.
    fn claude(&self, sign: &str, text: &str, project: &str, colour: u32, mark: u32, press: Press) -> Face {
        let mut f = self.line(Some(Picture::default()), &[(text, colour, 160.0)]);
        f.badge = None;
        let mut end = f.picture.w - self.px(14.0);
        let project = (!project.is_empty()).then(|| self.words(project, 13.0, 600, 110.0));
        let at = end + self.px(5.0);
        end = project.as_ref().map_or(end, |p| at + p.w);
        // The cross in the round end of the pill, as far from the edge at the side as above and below.
        let cross = (end as f32 / self.scale).ceil() + 3.0;
        f.picture = f.picture.wider(self.px(cross + 24.0 + 6.0));
        if let Some(project) = project {
            project.draw(&mut f.picture, at, self.px(SMALL / 2.0), GREY);
        }
        self.button(&mut f, [cross, 6.0, 24.0, 24.0], Some(("\u{e711}", 10.0)), "", [0, GREY], Act::Close, "Close", press);
        let sign = self.pen.sign(sign, self.px(18.0) as f32);
        sign.draw(&mut f.picture, self.px(20.0) - sign.w / 2, self.px(SMALL / 2.0), mark);
        f
    }

    fn news(&self, now: &Now, press: Press) -> Option<Face> {
        use crate::now::News::*;
        let (mut f, says) = match now.news.as_ref()? {
            Volume(percent, muted) => {
                let sign = match percent {
                    _ if *muted => "\u{e74f}",
                    0 => "\u{e992}",
                    1..=33 => "\u{e993}",
                    34..=66 => "\u{e994}",
                    _ => "\u{e995}",
                };
                (self.level(sign, *percent, if *muted { GREY } else { WHITE }), if *muted { "Sound muted".into() } else { format!("Volume {percent}%") })
            }
            Brightness(percent) => (self.level("\u{e706}", *percent, WHITE), format!("Brightness {percent}%")),
            Power(true, percent) => (self.battery("Plugged in", *percent, GREEN), format!("Plugged in, battery {percent}%")),
            Power(false, percent) => (self.battery("On battery", *percent, WHITE), format!("On battery, {percent}%")),
            Low(percent) => (self.battery("Battery low", *percent, RED), format!("Battery low, {percent}%")),
            Joined(name, battery) => {
                let state = battery.map_or("Connected".into(), |b| format!("{b}%"));
                let mut f = self.line(Some(Picture::default()), &[(name, WHITE, 180.0), (&state, if battery.is_some() { GREEN } else { GREY }, 90.0)]);
                f.badge = None;
                let sign = self.pen.sign("\u{e702}", self.px(18.0) as f32);
                sign.draw(&mut f.picture, self.px(20.0) - sign.w / 2, self.px(SMALL / 2.0), BLUE);
                (f, format!("{name} connected{}", battery.map_or(String::new(), |b| format!(", battery {b}%"))))
            }
            TimeUp => {
                let mut ring = Picture::new(self.px(24.0), self.px(24.0));
                ring.ring([0.0, 0.0, ring.w as f32, ring.h as f32], 3.0 * self.scale, 1.0, ORANGE);
                (self.line(Some(ring), &[("Time is up", ORANGE, 160.0)]), "Time is up".into())
            }
            Own(name, said, bad) => (self.line(None, &[(name, WHITE, 130.0), (said, if *bad { ORANGE } else { GREY }, 250.0)]), format!("{name}: {said}")),
            Finished(project) => (self.claude("\u{e73e}", "Claude finished", project, WHITE, GREEN, press), format!("Claude finished {project}")),
            Message(came) => self.message(came, now),
            Version(version) => self.version(version, press),
            Asks(project) => (self.claude("\u{e897}", "Claude needs you", project, ORANGE, ORANGE, press), format!("Claude needs you {project}")),
        };
        f.says = says;
        Some(f)
    }

    /// The cross hides it until the next newer one, the rest opens the page.
    fn version(&self, version: &str, press: Press) -> (Face, String) {
        let says = format!("Version {version} is out");
        let mut f = self.claude("\u{e946}", &says, "", WHITE, BLUE, press);
        f.buttons.push(Button { area: [0, 0, f.picture.w, f.picture.h], name: "Open the download page".into(), act: Act::Newest });
        (f, format!("{says} of Drift Taskbar"))
    }

    /// An empty card with its badge.
    fn card(&self, thing: Thing, now: &Now, w: f32) -> Face {
        let mut f = self.blank(w, ROW);
        f.badge = Some((self.badge(thing, now, 28.0), [self.px(8.0); 2]));
        f.says = self.says(thing, now);
        f
    }

    /// Words in a card, and how wide they are at 100 %. Numbers that run have the place of `longest`.
    fn cell(&self, text: &str, longest: &str, size: f32, most: f32) -> (Words, f32) {
        let words = self.words(text, size, 600, most);
        // All digits are as wide as a 0.
        let steady = self.words(&longest.replace(|c: char| c.is_ascii_digit(), "0"), size, 600, most).w;
        let wide = words.w.max(steady) as f32 / self.scale;
        (words, wide.ceil())
    }

    /// A button with a sign, a word or both. `name` is what a screen reader says.
    #[allow(clippy::too_many_arguments)]
    fn button(&self, f: &mut Face, area: [f32; 4], sign: Option<(&str, f32)>, text: &str, [ground, ink]: [u32; 2], act: Act, name: &str, press: Press) {
        let area = self.area(area);
        let round = area[3] / 2.0;
        f.picture.round_box(area, round, ground);
        match press {
            Some((a, true)) if a == act => f.picture.round_box(area, round, 0x33ff_ffff),
            Some((a, false)) if a == act => f.picture.round_box(area, round, if ground >> 24 > 0x80 { 0x24ff_ffff } else { 0x1fff_ffff }),
            _ => {}
        }
        // Filled, a window with an arrow is only a box.
        let sign = sign.map(|(sign, size)| if sign == OPEN { self.pen.sign(sign, self.px(size) as f32) } else { self.sign(sign, size) });
        let words = (!text.is_empty()).then(|| self.words(text, 13.0, 600, WIDE));
        let gap = if sign.is_some() && words.is_some() { self.px(2.0) } else { 0 };
        let wide = sign.as_ref().map_or(0, |s| s.w) + gap + words.as_ref().map_or(0, |w| w.w);
        let (mut x, y) = ((area[0] + (area[2] - wide as f32) / 2.0).round() as i32, (area[1] + area[3] / 2.0) as i32);
        for part in [sign, words].into_iter().flatten() {
            part.draw(&mut f.picture, x, y, ink);
            x += part.w + gap;
        }
        f.buttons.push(Button { area: area.map(|v| v as i32), name: name.into(), act });
    }

    fn large(&self, thing: Thing, now: &Now, press: Press) -> Option<Face> {
        let (time, plain) = (now.time, [PLATE, WHITE]);
        let tinted = |colour: u32| [colour & 0x00ff_ffff | 0x4d00_0000, colour];
        Some(match thing {
            Thing::Music => self.music(now, press)?,
            Thing::Messages => self.waiting_large(now, press)?,
            Thing::Call => {
                let (call, off) = (now.call.as_ref()?, mic(now));
                let text = clock(time.saturating_sub(call.since) / 1000);
                let (words, wide) = self.cell(&text, &text, 15.0, 90.0);
                // Muted only in the app, the way back is in the app too. This microphone would go on top of it.
                let there = !call.muted && (now.quiet().is_some() || now.lost().is_some());
                let (colours, lost) = match off {
                    Some(RED) => (tinted(RED), false),
                    Some(grey) => ([PLATE, grey], true),
                    None => (plain, false),
                };
                let key = if lost { 42.0 } else { KEY };
                let open = call.window != 0;
                let mut f = self.card(thing, now, 44.0 + wide + 10.0 + key + if open { 6.0 + KEY } else { 0.0 } + 6.0);
                words.draw(&mut f.picture, self.px(44.0), self.px(ROW / 2.0), off.unwrap_or(GREEN));
                let (x, sign) = (54.0 + wide, if off.is_some() { "\u{f781}" } else { "\u{ec71}" });
                let name = match muted_in(now).filter(|_| there) {
                    Some(words) if open => format!("{words}. {}", if lost { "Open it to look" } else { "Open it to unmute" }),
                    Some(words) => words,
                    _ if call.muted => "Turn the microphone on for all apps".into(),
                    _ => "Mute for all apps".into(),
                };
                let act = if there { Act::There } else { Act::Mute };
                self.button(&mut f, [x, 6.0, key, KEY], Some((sign, 16.0)), if lost { "?" } else { "" }, colours, act, &name, press);
                if there && !open {
                    f.buttons.pop(); // only a sign: no window is known to open
                }
                if open {
                    self.button(&mut f, [x + key + 6.0, 6.0, KEY, KEY], Some((OPEN, 15.0)), "", plain, Act::App, &format!("Open {}", call.app), press);
                }
                f
            }
            Thing::Meeting => {
                let m = now.meeting()?;
                let (when, wide) = self.cell(&until(m.start, time), "", 13.0, 110.0);
                let join = if m.join.is_some() { 10.0 + 50.0 + 8.0 } else { 14.0 };
                // The time is never cut, the title has what is left.
                let title = self.words(&m.title, 13.0, 600, WIDE - 44.0 - 8.0 - wide - join);
                let x = 44.0 + (title.w as f32 / self.scale).ceil() + 8.0;
                let mut f = self.card(thing, now, x + wide + join);
                title.draw(&mut f.picture, self.px(44.0), self.px(ROW / 2.0), WHITE);
                when.draw(&mut f.picture, self.px(x), self.px(ROW / 2.0), GREY);
                if m.join.is_some() {
                    self.button(&mut f, [x + wide + 10.0, 8.0, 50.0, 28.0], None, "Join", [GREEN, BLACK], Act::Join, &format!("Join {}", m.title), press);
                }
                f
            }
            Thing::Timer => {
                let t = now.timer.as_ref()?;
                let up = t.left(time) == 0;
                let end = "Time is up";
                let longest = self.cell(end, &clock(t.whole.div_ceil(1000)), 15.0, 100.0).1;
                let text = if up { end.into() } else { left(t, time) };
                let (words, x) = (self.words(&text, 15.0, 600, 100.0), 46.0 + longest + 10.0);
                let mut f = self.card(thing, now, x + 58.0 + 6.0 + KEY + 6.0);
                // At the end no button takes another place, so a second click never hits a wrong one.
                if up {
                    let bell = self.sign("\u{ea8f}", 14.0);
                    bell.draw(&mut f.picture, self.px(22.0) - bell.w / 2, self.px(ROW / 2.0), ORANGE);
                } else {
                    f.badge = None;
                    let (sign, name) = if t.paused.is_some() { ("\u{f5b0}", "Go on") } else { ("\u{f8ae}", "Pause") };
                    self.button(&mut f, [6.0, 6.0, KEY, KEY], Some((sign, 15.0)), "", plain, Act::Pause, name, press);
                }
                words.draw(&mut f.picture, self.px(46.0), self.px(ROW / 2.0), if t.paused.is_some() { GREY } else { WHITE });
                self.button(&mut f, [x, 6.0, 58.0, KEY], None, "+1 min", plain, Act::More, "Add 1 minute", press);
                self.button(&mut f, [x + 64.0, 6.0, KEY, KEY], None, "", plain, Act::End, "End the timer", press);
                f.picture.cross(self.area([x + 75.0, 17.0, 10.0, 10.0]), 2.0 * self.scale, WHITE);
                f
            }
            Thing::Copying => {
                let c = now.copying.as_ref()?;
                let mut f = self.card(thing, now, WIDE);
                let (percent, wide) = self.cell(&format!("{}%", c.percent), "100%", 13.0, 60.0);
                percent.draw(&mut f.picture, self.px(44.0), self.px(ROW / 2.0), WHITE);
                let (x, key) = (44.0 + wide + 8.0, WIDE - KEY - 6.0);
                self.words(&c.left, 13.0, 400, key - 8.0 - x).draw(&mut f.picture, self.px(x), self.px(ROW / 2.0), GREY);
                self.button(&mut f, [key, 6.0, KEY, KEY], Some((OPEN, 15.0)), "", plain, Act::Window, "Show the window of this copy", press);
                f
            }
            Thing::Privacy => {
                let app = [&now.uses.camera, &now.uses.microphone].into_iter().flatten().next()?;
                let both = now.uses.camera.is_some() && now.uses.microphone.is_some();
                let after = if both { 8.0 + 16.0 + 14.0 } else { 14.0 };
                let (words, wide) = self.cell(app, "", 13.0, WIDE - 44.0 - after);
                let mut f = self.card(thing, now, 44.0 + wide + after);
                words.draw(&mut f.picture, self.px(44.0), self.px(ROW / 2.0), WHITE);
                if both {
                    let sign = self.sign("\u{ec71}", 16.0);
                    sign.draw(&mut f.picture, self.px(44.0 + wide + 8.0), self.px(ROW / 2.0), ORANGE);
                }
                f
            }
        })
    }

    /// Picture and title lead to what plays, the buttons and how far it is stand below them.
    fn music(&self, now: &Now, press: Press) -> Option<Face> {
        let m = now.music.as_ref()?;
        // Without a length and with nothing but play there is nothing for a second row.
        let one = m.length == 0 && !m.can[0] && !m.can[2];
        let (mut x, y) = if one { (WIDE - 38.0 - KEY, 8.0) } else { (12.0, 44.0) };
        let text = if one { x } else { WIDE - 4.0 };
        // The lower row sits in the big round corners, so it begins further in.
        let more = if one { WIDE - 38.0 } else { WIDE - 12.0 - KEY };
        let mut f = self.blank(WIDE, if one { ROW } else { TWO });
        let play = if m.playing { ("\u{f8ae}", "Pause") } else { ("\u{f5b0}", "Play") };
        self.button(&mut f, [more, y, KEY, 28.0], Some(("\u{e712}", 16.0)), "", [0, GREY], Act::Tools, "More", press);
        let all = [("\u{f8ac}", 15.0, Act::Back, "Previous"), (play.0, 18.0, Act::Play, play.1), ("\u{f8ad}", 15.0, Act::Next, "Next")];
        for ((sign, size, act, name), _) in all.into_iter().zip(m.can).filter(|(_, can)| *can) {
            self.button(&mut f, [x, y, KEY, 28.0], Some((sign, size)), "", [0, WHITE], act, name, press);
            x += KEY;
        }
        self.button(&mut f, [6.0, 6.0, text - 8.0, if one { 32.0 } else { 36.0 }], None, "", [0, WHITE], Act::Go, &format!("Go to {}", m.title), press);
        f.badge = Some((self.badge(Thing::Music, now, 28.0), [self.px(12.0), self.px(if one { 8.0 } else { 10.0 })]));
        let (most, two) = (text - 48.0 - 11.0, !m.artist.trim().is_empty());
        self.words(&m.title, 13.0, 600, most).draw(&mut f.picture, self.px(48.0), self.px(if two { 15.0 } else { 23.0 }), WHITE);
        if two {
            self.words(&m.artist, 12.0, 400, most).draw(&mut f.picture, self.px(48.0), self.px(31.0), GREY);
        }
        if m.length > 0 {
            let mut line = self.area([x + 8.0, 56.0, more - 8.0 - x - 8.0, 4.0]);
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * m.at(now.time) as f32 / m.length as f32).max(line[3]);
            f.picture.round_box(line, line[3] / 2.0, WHITE);
        }
        f.says = self.says(Thing::Music, now);
        Some(f)
    }
}

/// Who muted, for a screen reader. The words of a call say it themselves.
fn off_says(now: &Now) -> String {
    match (now.quiet(), now.lost()) {
        (Some(app), _) => format!(", muted in {app}"),
        (_, Some(call)) if call.blind => format!(", can't see if you're muted in {}", call.app),
        (_, Some(call)) => format!(", was muted in {}, can't see it now", call.app),
        _ => if now.muted { ", microphone off" } else { "" }.into(),
    }
}

/// The same for a call itself. None when they did not mute in its app.
fn muted_in(now: &Now) -> Option<String> {
    let unsure = |c: &Call| if c.blind { format!("Can't see if you're muted in {}", c.app) } else { format!("Was muted in {}. Can't see it now", c.app) };
    now.quiet().map(|app| format!("Muted in {app}")).or_else(|| now.lost().map(unsure))
}

/// The colour of a crossed microphone, None without one. Red is a promise that nobody hears the person, grey says that it was so, or that nobody knows.
fn mic(now: &Now) -> Option<u32> {
    if now.off() { Some(RED) } else { now.lost().map(|_| GREY) }
}

#[cfg(test)]
mod tiny_tests {
    use super::*;

    #[test]
    fn the_tiny_piece_shows_a_muted_microphone_and_a_question() {
        let artist = Artist::new(1.0).unwrap();
        let mut now = Now { waiting: true, ..Now::default() };
        let shows = |now: &Now, colour| artist.tiny(Thing::Music, now).picture.px.contains(&colour);
        assert!(shows(&now, ORANGE) && !shows(&now, RED));
        now.muted = true;
        assert!(shows(&now, RED) && artist.tiny(Thing::Music, &now).says.ends_with("microphone off"));
    }

    #[test]
    fn over_a_title_bar_every_activity_says_the_one_thing_that_matters() {
        use crate::now::{Copying, Meeting, Music};
        use Bit::{Needs, Runs};
        let artist = Artist::new(1.5).unwrap();
        let brief = |now: &Now, first, second| artist.main(Form::Brief(first, second), now, None).unwrap();
        let has = |f: &Face, colour| f.picture.px.contains(&colour) || f.badge.as_ref().is_some_and(|b| b.0.px.contains(&colour));
        let only = |f: &Face, colour| [GREEN, RED, ORANGE, PURPLE].iter().all(|c| has(f, *c) == (*c == colour));
        let base = || Now {
            time: 10_000_000,
            call: Some(Call { app: "Zoom".into(), since: 9_000_000, ..Call::default() }),
            meetings: vec![Meeting { title: "Design review".into(), start: 10_480_000, ..Meeting::default() }],
            timer: Some(Timer { end: 10_252_000, paused: None, whole: 600_000, told: false }),
            copying: Some(Copying { percent: 63, ..Copying::default() }),
            music: Some(Music { title: "Paper Lanterns".into(), ..Music::default() }),
            ..Now::default()
        };
        let now = base();
        for (bit, colour) in [(Needs, ORANGE), (Runs(Thing::Call), GREEN), (Runs(Thing::Copying), PURPLE), (Runs(Thing::Timer), WHITE), (Runs(Thing::Meeting), WHITE), (Runs(Thing::Privacy), WHITE)] {
            let f = brief(&now, bit, None);
            assert!(only(&f, colour) && !f.says.is_empty() && f.picture.h == artist.px(BRIEF), "{bit:?}");
            assert!(f.picture.w < artist.px(110.0), "{bit:?} is {} px wide", f.picture.w);
        }
        let at = time_of_day(10_480_000);
        assert!(brief(&now, Runs(Thing::Meeting), None).says.starts_with(&format!("Design review, {at}, ")), "no end is known");
        let mut ends = base();
        ends.meetings[0].end = 12_280_000;
        assert!(brief(&ends, Runs(Thing::Meeting), None).says.starts_with(&format!("Design review, {at} to {}, ", time_of_day(12_280_000))));
        let off = Now { muted: true, ..base() };
        assert!(only(&brief(&off, Runs(Thing::Call), None), RED), "muted in a call: all of it is red");
        assert!(only(&brief(&off, Runs(Thing::Timer), None), RED), "and without a call it still shows");
        let wide = |now: &Now, second| brief(now, Runs(Thing::Timer), Some(second)).picture.w;
        assert!([Runs(Thing::Call), Runs(Thing::Privacy)].iter().all(|b| wide(&off, *b) == wide(&now, *b)), "one crossed microphone is enough");
        // It stands still while the numbers run, also from ten minutes to nine.
        let wide = |left: u64, whole| brief(&Now { timer: Some(Timer { end: 10_000_000 + left, paused: None, whole, told: false }), ..base() }, Runs(Thing::Timer), None).picture.w;
        assert!([599_000, 111_000, 9_000].iter().all(|l: &u64| wide(*l, 600_000) == wide(600_000, 600_000)));
        assert!(wide(7_199_000, 7_200_000) > wide(600_000, 600_000));
        // A long title would lie on the tabs of a browser.
        let song = |title: &str| brief(&Now { music: Some(Music { title: title.into(), ..Music::default() }), ..base() }, Runs(Thing::Music), None);
        let (short, long, none) = (song("Paper Lanterns"), song("Rain on a tin roof, two hours of quiet"), song(""));
        assert!(short.picture.w > long.picture.w && long.picture.w == none.picture.w && long.bars.is_some() && long.says.contains("two hours"));
        let two = brief(&now, Runs(Thing::Timer), Some(Needs));
        assert!(has(&two, ORANGE) && two.says.ends_with("Claude needs you") && two.picture.w > brief(&now, Runs(Thing::Timer), None).picture.w);
    }

    #[test]
    fn the_line_is_blue_at_rest_and_changes_for_a_question_and_a_muted_microphone() {
        let artist = Artist::new(1.0).unwrap();
        for (muted, waiting, colour) in [(false, false, BLUE), (false, true, ORANGE), (true, true, RED)] {
            let p = artist.main(Form::Line, &Now { muted, waiting, ..Now::default() }, None).unwrap().picture;
            assert_eq!([p.w, p.h], [44, TINY as i32]);
            assert!([BLUE, ORANGE, RED].iter().all(|c| p.px.contains(c) == (*c == colour)));
        }
        let call = artist.tiny(Thing::Call, &Now::default()).picture.px;
        assert!(call.contains(&GREEN) && !call.contains(&BLUE), "a call does not look like rest");
        let off = artist.tiny(Thing::Call, &Now { muted: true, ..Now::default() }).picture.px;
        assert!(!off.contains(&GREEN) && off.contains(&RED), "muted in a call: the whole line");
        // The same when the person muted in the app. Not known is not muted, and after the call the line is at rest.
        let call = |quiet, over| Now { call: Some(crate::now::Call { app: "Google Meet".into(), quiet, over, ..Default::default() }), waiting: true, ..Now::default() };
        for (quiet, colour) in [(None, GREEN), (Some(false), GREEN), (Some(true), RED)] {
            let f = artist.tiny(Thing::Call, &call(quiet, 0));
            assert!([BLUE, GREEN, ORANGE, RED].iter().all(|c| f.picture.px.contains(c) == (*c == colour)), "{quiet:?}");
        }
        assert!(!call(Some(true), 5).off(), "the call is over");
        // Full red only while the button is seen. Not seen, not answered: dimmed, and never red again by itself.
        use crate::watch::Seen;
        let mut now = call(None, 0);
        now.timer = Some(Timer { end: 252_000, paused: None, whole: 600_000, told: false });
        let (muted, open, unclear, gone) = (Some(Seen { call: true, muted: Some(true) }), Some(Seen { call: true, muted: Some(false) }), Some(Seen { call: true, muted: None }), Some(Seen::default()));
        for (n, (seen, colour)) in [(unclear, GREEN), (muted, RED), (unclear, DIM), (gone, DIM), (None, DIM), (unclear, DIM), (muted, RED), (None, DIM), (open, GREEN), (gone, GREEN), (None, GREEN)].into_iter().enumerate() {
            now.call.as_mut().unwrap().looked(seen);
            let f = artist.tiny(Thing::Call, &now);
            assert!([GREEN, RED, DIM, ORANGE].iter().all(|c| f.picture.px.contains(c) == (*c == colour)), "{n}: {seen:?}");
            let says = "Was muted in Google Meet. Can't see it now";
            assert_eq!((f.says.contains(says), now.off(), now.lost().is_some()), (colour == DIM, colour == RED, colour == DIM));
            let all = [Form::Large(Thing::Call), Form::Small(Thing::Call, None), Form::Small(Thing::Timer, None), Form::Brief(Bit::Runs(Thing::Call), None), Form::Brief(Bit::Runs(Thing::Timer), None)];
            for form in all {
                let f = artist.main(form, &now, None).unwrap();
                let red = f.picture.px.contains(&RED) || f.badge.is_some_and(|b| b.0.px.contains(&RED));
                assert_eq!((red, f.says.to_lowercase().contains("was muted")), (colour == RED, colour == DIM), "{n}: {form:?}");
            }
        }
        // Found behind other tabs: nobody saw its button yet, so no green, and no "was muted" either.
        let mut found = call(None, 0);
        found.call.as_mut().unwrap().blind = true;
        for form in [Form::Large(Thing::Call), Form::Small(Thing::Call, None), Form::Tiny(Thing::Call)] {
            let f = artist.main(form, &found, None).unwrap();
            assert!(f.says.to_lowercase().contains("can't see if you're muted in google meet"), "{form:?}: {}", f.says);
            assert!(!f.picture.px.contains(&GREEN) && !f.picture.px.contains(&RED), "{form:?}");
        }
        let tools = artist.main(Form::Tools, &found, None).unwrap().says;
        assert!(tools.contains("Call in Google Meet") && !tools.contains("No meeting"), "{tools}");
        found.call.as_mut().unwrap().window = 1;
        let tools = artist.main(Form::Tools, &found, None).unwrap();
        assert!(tools.buttons.iter().any(|b| b.act == Act::App && b.name == "Open Google Meet"));
        found.call.as_mut().unwrap().looked(open);
        assert!(artist.tiny(Thing::Call, &found).picture.px.contains(&GREEN), "its button was seen");
        now.call.as_mut().unwrap().looked(muted);
        now.call.as_mut().unwrap().looked(None);
        now.muted = true;
        assert!(now.off() && now.lost().is_none(), "the microphone itself is off: that is sure");
        let says = |now: &Now| artist.main(Form::Large(Thing::Call), now, None).unwrap().says;
        let mut now = call(Some(true), 0);
        assert!(says(&now).contains("Muted in Google Meet") && !says(&now).contains("all apps"));
        let panel = artist.main(Form::Large(Thing::Call), &now, None).unwrap().picture.px;
        assert!(panel.contains(&RED) && !panel.contains(&ORANGE), "orange is only for what needs the person");
        now.muted = true;
        now.call.iter_mut().for_each(|c| c.muted = true);
        assert!(says(&now).contains("all apps") && !says(&now).contains("Muted in"));
    }

    #[test]
    fn the_music_card_leads_to_what_plays_and_has_only_buttons_that_work() {
        let artist = Artist::new(1.0).unwrap();
        for (can, acts) in [([false, true, false], vec![Act::Tools, Act::Play, Act::Go]), ([true; 3], vec![Act::Tools, Act::Back, Act::Play, Act::Next, Act::Go])] {
            let music = crate::now::Music { title: "Episode 12".into(), length: 60_000, can, ..Default::default() };
            let f = artist.main(Form::Large(Thing::Music), &Now { music: Some(music), ..Now::default() }, None).unwrap();
            assert_eq!(f.buttons.iter().map(|b| b.act).collect::<Vec<_>>(), acts);
        }
    }

    /// Every pill and card, also with the mouse on each button: 6 stay free at every edge, and 5 at the round corners,
    /// whose circle is a little larger than the one of a button 6 away from both edges.
    #[test]
    fn nothing_comes_near_the_edge_or_the_round_corners() {
        use crate::{draw::distance, now::{Music, News::*, Uses}, pictures::full};
        let long = || "Quarterly planning with the whole Lisbon team".to_string();
        let call = |c: Call| Now { call: Some(Call { app: "Google Meet".into(), since: 1, window: 1, ..c }), ..full() };
        let all = |mut now: Now| {
            (now.week, now.team, now.own) = (Some((62, u64::MAX)), Some(crate::claude::made_up(now.time)), crate::own::invented(6));
            now
        };
        let few = |now: Now| Now { music: now.music.map(|m| Music { length: 0, can: [false, true, false], ..m }), timer: now.timer.map(|t| Timer { end: 1, ..t }), ..now };
        let (camera, microphone) = (Some("Camera".to_string()), Some("Camera".to_string()));
        let wait = |many: usize, number| Now { messages: (0..many).map(|i| crate::now::Waiting { id: i.to_string(), name: long(), icon: None, number }).collect(), ..full() };
        let came = |place: &str, from: &str| Message(crate::now::Arrived { id: "0".into(), place: place.into(), from: from.into() });
        let states = [wait(1, 3), wait(3, 400), wait(9, 400), Now { news: Some(came("#harbour", "Mina")), ..wait(1, 1) }, Now { news: Some(came(&long(), "Mina")), ..wait(1, 1) }, full(), all(full()), Now { team: None, ..all(full()) }, few(full()), Now::default(), Now { muted: true, ..full() }, call(Call { blind: true, ..Call::default() }), call(Call { quiet: Some(true), ..Call::default() }), Now { uses: Uses { camera, microphone }, ..full() }];
        let things = [Thing::Call, Thing::Meeting, Thing::Timer, Thing::Copying, Thing::Music, Thing::Privacy, Thing::Messages];
        let mut forms: Vec<(Form, std::rc::Rc<Now>)> = vec![];
        for now in states.map(std::rc::Rc::new) {
            forms.extend(things.iter().flat_map(|t| [Form::Small(*t, None), Form::Large(*t), Form::Brief(Bit::Runs(*t), None), Form::Brief(Bit::Needs, Some(Bit::Runs(*t)))]).chain([Form::Tools, Form::Clock]).map(|f| (f, now.clone())));
        }
        for news in [Volume(100, false), Volume(0, true), Brightness(100), Power(true, 100), Low(4), Joined(long(), Some(100)), Joined("i".into(), None), TimeUp, Own(long(), "Not found. Was it moved or deleted?", true), Finished(String::new()), Finished("Website".into()), Finished(long()), Asks("i".into()), Asks(long()), came("#harbour", "Mina"), came(&long(), "Maximiliana"), Version("1.3.0".into()), Version("999.999.999".into())] {
            forms.push((Form::News, Now { news: Some(news), ..wait(1, 1) }.into()));
        }
        let mut wrong = vec![];
        for scale in [1.0, 1.5, 2.0] {
            let artist = Artist::new(scale).unwrap();
            for (form, now) in &forms {
                let Some(rest) = artist.main(*form, now, None) else { continue };
                for press in std::iter::once(None).chain(rest.buttons.iter().map(|b| Some((b.act, true)))) {
                    let f = artist.main(*form, now, press).unwrap();
                    let (w, h) = (f.picture.w, f.picture.h);
                    let mut seen = f.picture.clone();
                    if let Some((badge, [x, y])) = &f.badge {
                        seen.lay(badge, *x, *y, 1.0);
                    }
                    for area in f.bars.iter().map(|b| b.area).chain(f.buttons.iter().map(|b| b.area)).filter(|a| *a != [0, 0, w, h]) {
                        // The ends of a button are round. One under the whole pill is not seen.
                        let area = area.map(|v| v as f32);
                        seen.round_box(area, area[2].min(area[3]) / 2.0, 0xffff_ffff);
                    }
                    // A piece over a title bar is only 22 high: its words have less above and below.
                    let (edge, high) = (6.0 * scale - 1.0, if matches!(form, Form::Brief(..)) { 2.0 } else { 6.0 } * scale - 1.0);
                    let round = ((h as f32 + 4.0 * scale) / 2.0).min(ROUND * scale);
                    let (mut sides, mut corner) = ([w, h, w, h], f32::MAX);
                    for (i, _) in seen.px.iter().enumerate().filter(|(_, c)| **c >> 24 > 8) {
                        let (x, y) = (i as i32 % w, i as i32 / w);
                        sides = [sides[0].min(x), sides[1].min(y), sides[2].min(w - 1 - x), sides[3].min(h - 1 - y)];
                        corner = corner.min(-distance(x as f32 + 0.5, y as f32 + 0.5, [0.0, -500.0, w as f32, h as f32 + 500.0], round));
                    }
                    let [left, top, right, bottom] = sides.map(|v| v as f32);
                    if left.min(right) < edge || top.min(bottom) < high || corner < high.min(5.0 * scale - 1.0) {
                        wrong.push(format!("{form:?} {:?} {press:?} at {scale}: {sides:?}, corner {corner:.1}", now.news));
                    }
                }
            }
        }
        wrong.sort();
        wrong.dedup();
        assert!(wrong.is_empty(), "closer to the edge than 6:\n{}", wrong.join("\n"));
    }

    #[test]
    fn an_opened_card_is_small_and_every_sign_in_it_has_a_name() {
        use crate::now::{Copying, Meeting, Music, Uses};
        let long = "Quarterly planning with the whole Lisbon team, second part";
        let call = |since, quiet, lost, window| Some(Call { app: long.into(), since, quiet, lost, window, ..Call::default() });
        let base = || Now {
            time: 100_000_000,
            call: call(10_000, Some(true), true, 1),
            meetings: vec![Meeting { title: long.into(), start: 100_000_000 + 10 * 60_000, join: Some("https://example.com".into()), ..Meeting::default() }],
            timer: Some(Timer { end: 190_000_000, paused: None, whole: 90_000_000, told: false }),
            copying: Some(Copying { percent: 100, what: long.into(), left: "About 2 hours and 45 minutes left".into(), window: 1 }),
            music: Some(Music { title: long.into(), artist: long.into(), length: 60_000, can: [true; 3], ..Music::default() }),
            uses: Uses { camera: Some(long.into()), microphone: Some(long.into()) },
            ..Now::default()
        };
        let apart = |a: [i32; 4], b: [i32; 4]| a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let artist = Artist::new(scale).unwrap();
            for now in [base(), Now { call: call(99_990_000, None, false, 0), timer: Some(Timer { end: 1, paused: None, whole: 60_000, told: true }), music: Some(Music { title: long.into(), artist: long.into(), can: [false, true, false], ..Music::default() }), ..base() }] {
                for thing in [Thing::Call, Thing::Meeting, Thing::Timer, Thing::Copying, Thing::Music, Thing::Privacy] {
                    let f = artist.main(Form::Large(thing), &now, None).unwrap();
                    let (w, h) = (f.picture.w, f.picture.h);
                    assert!(w <= artist.px(WIDE) + 1 && h == artist.px(if thing == Thing::Music && now.music.as_ref().unwrap().length > 0 { TWO } else { ROW }), "{thing:?} {w} x {h} at {scale}");
                    assert!(!f.says.is_empty() && f.buttons.iter().all(|b| !b.name.is_empty() && b.area[0] >= 0 && b.area[0] + b.area[2] <= w && b.area[1] + b.area[3] <= h), "{thing:?}");
                    assert!(f.buttons.iter().enumerate().all(|(i, a)| f.buttons[i + 1..].iter().all(|b| apart(a.area, b.area))), "no button lies on another: {thing:?}");
                }
            }
        }
    }

    #[test]
    fn the_microphone_of_a_call_leads_to_the_place_where_it_was_muted() {
        let artist = Artist::new(1.0).unwrap();
        let first = |quiet, lost, muted, window| {
            let call = Call { app: "Google Meet".into(), quiet, lost, muted, window, ..Call::default() };
            artist.main(Form::Large(Thing::Call), &Now { muted, call: Some(call), ..Now::default() }, None).unwrap().buttons.into_iter().map(|b| (b.act, b.name)).next()
        };
        assert_eq!(first(None, false, false, 1), Some((Act::Mute, "Mute for all apps".into())));
        assert_eq!(first(Some(true), false, true, 1), Some((Act::Mute, "Turn the microphone on for all apps".into())), "off for all counts first");
        assert_eq!(first(Some(true), false, false, 1), Some((Act::There, "Muted in Google Meet. Open it to unmute".into())));
        assert_eq!(first(Some(true), true, false, 1), Some((Act::There, "Was muted in Google Meet. Can't see it now. Open it to look".into())));
        assert_eq!(first(Some(true), false, false, 0), None, "no window is known: a sign and no button");
    }
}
