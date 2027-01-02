//! How everything looks: each thing as a small pill, as a large one, and tiny. All sizes are for a screen at 100 %.
mod chart;
mod messages;

use crate::{
    claude::Does,
    draw::*,
    look,
    now::{Call, Now, Timer},
    show::{Form, Thing},
};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::{GetTimeFormatEx, TIME_NOSECONDS},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

/// The height of a pill.
pub const SMALL: f32 = 36.0;
/// The readable piece over a title bar: the words, and below them the pieces of the agents.
pub const BRIEF: f32 = 22.0;
pub const PIECES: f32 = 28.0;
/// A longer title stays away from it, because it lies on the tabs of a browser.
const TITLE: f32 = 130.0;
/// The line at rest, always so wide and so high. Another size looks like news.
const ONE: f32 = 62.0;
pub const LINE: f32 = 11.0;
/// Its coloured part: from the left and from the right, from the top, and high.
const PART: [f32; 3] = [7.0, 4.0, 3.0];
/// Between two pieces of it.
const BETWEEN: f32 = 3.0;
/// More agents than this have no piece each.
const EACH: usize = 5;
/// An opened card: one row, and never wider than this. It lies on the tabs of a browser.
pub const ROW: f32 = 44.0;
pub const WIDE: f32 = 260.0;
/// A small picture and a progress bar need a second row.
pub const TWO: f32 = 80.0;
/// A round button in a card.
const KEY: f32 = 32.0;
/// A window with an arrow: brings the window to the front.
const OPEN: &str = "\u{e8a7}";
const MIC: &str = "\u{ec71}";
const MIC_OFF: &str = "\u{f781}";
/// On a button under the mouse, and on one that is held.
const UNDER: u32 = 0x29ff_ffff;
const HELD: u32 = 0x14ff_ffff;
/// An arrow that turns back.
const BACK: &str = "\u{e97a}";

const BLACK: u32 = 0xff00_0000;
/// The ground of a button, and of a line that is not full.
const PLATE: u32 = 0x29ff_ffff;
/// The tools are never wider.
const TOOLS: f32 = 360.0;
/// The button "Join" or "Open" in a row.
const JOIN: f32 = 50.0;
/// From one button of the tools to the next.
const APART: f32 = 2.0;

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
    /// The cross of a piece: it stays away until something new happens in it.
    Hide,
    /// Starts a timer, or shows the one that runs.
    Timer,
    /// To the window that plays.
    Go,
    Tools,
    /// The sign of a microphone that we turned off. With the mouse it opens the tools, without one it turns it on again.
    Sign,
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
    /// To this chat, see `claude::mark`: a place in the list may belong to another one when the click comes.
    Chat(u64),
    /// To the window that was in front before.
    Return,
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

/// One piece of the island: what stands in it, and what can be pressed.
#[derive(Clone, Default)]
pub struct Face {
    /// Everything but the badge.
    pub picture: Picture,
    /// The sign at its left. From small to large it flies to its new place.
    pub badge: Option<(Picture, [i32; 2])>,
    pub buttons: Vec<Button>,
    /// The pieces of the line: left, top, width and height, and the colour. They walk to their new places.
    pub pieces: Vec<([i32; 4], u32)>,
    /// What the sign under the mouse is called, and where that stands, from the corner of the picture.
    pub name: Option<(Picture, [i32; 2])>,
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

/// The one colour of the whole line in a call, or while the microphone is off.
fn whole(now: &Now) -> Option<u32> {
    match mic(now) {
        Some(RED) => Some(look::OFF),
        Some(_) => Some(DIM),
        _ => now.call.as_ref().is_some_and(|c| c.over == 0).then_some(look::CALL),
    }
}

/// Another song or another meeting is something else, and another second of it is not.
fn about(thing: Thing, now: &Now) -> String {
    let title = match thing {
        Thing::Music => now.music.as_ref().map(|m| m.title.as_str()),
        Thing::Meeting => now.meeting().map(|m| m.title.as_str()),
        Thing::Needs => now.needs().map(|a| a.id.as_str()),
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
        self.pen.sign(sign, self.px(size) as f32)
    }

    fn blank(&self, w: f32, h: f32) -> Face {
        Face { picture: Picture::new(self.px(w), self.px(h)), ..Face::default() }
    }

    pub fn main(&self, form: Form, now: &Now, press: Press) -> Option<Face> {
        let (mut f, what) = match form {
            Form::Away => return None,
            Form::Line => {
                let mut f = self.rest(now);
                f.says = match mic(now) {
                    // A microphone that is off counts more than everything else.
                    Some(RED) => "Island, microphone off".into(),
                    None if !now.agents.is_empty() => format!("Island, {}", agents_say(now)),
                    _ => "Island".into(),
                };
                let what = f.says.clone();
                (f, what)
            }
            Form::Tools => (self.tools(now, press), "tools".into()),
            Form::Chart => (self.chart(now, press).unwrap_or_else(|| self.tools(now, press)), "chart".into()),
            Form::Tiny(thing) => (self.tiny(thing, now), about(thing, now)),
            Form::Brief(first, second) => (self.brief(first, second, now), about(first, now)),
            // A time needs no more room than over a title bar.
            Form::Small(thing @ (Thing::Call | Thing::Timer), second) => (self.brief(thing, second, now), about(thing, now)),
            // These two have no larger size.
            Form::Small(thing, _) | Form::Large(thing @ (Thing::Needs | Thing::Back)) => (self.small(thing, now, press), about(thing, now)),
            Form::News => (self.news(now, press)?, now.news.as_ref().map(|n| format!("{:?}", std::mem::discriminant(n))).unwrap_or_default()),
            Form::Large(thing) => (self.large(thing, now, press)?, about(thing, now)),
        };
        f.what = what;
        Some(f)
    }

    /// The place of the coloured part of the line.
    fn one(&self) -> [i32; 4] {
        let [x, y, h] = PART.map(|v| self.px(v));
        [x, y, self.px(ONE) - 2 * x, h]
    }

    /// The line at rest. It has one size, whatever runs: only its coloured part is divided, in a piece for each agent. Too many for that are a piece for each state.
    fn rest(&self, now: &Now) -> Face {
        let [works, done, needs] = now.agents();
        let most = if now.agents.len() > EACH { 1 } else { EACH };
        // In the order of the words.
        let agents = [(needs, look::NEEDS_PIECE), (works, look::WORKS), (done, look::DONE)].into_iter().flat_map(|(n, colour)| std::iter::repeat_n(colour, n.min(most)));
        let mut colours: Vec<u32> = whole(now).map_or_else(|| agents.collect(), |colour| vec![colour]);
        if colours.is_empty() {
            colours.push(look::WORKS);
        }
        let ([x, y, w, h], gap, n) = (self.one(), self.px(BETWEEN), colours.len() as i32);
        // What does not divide evenly makes some pieces 1 px wider, so the whole part always ends at the same place.
        let at = |i: i32| i * (w + gap) / n;
        let pieces = (0..n).zip(colours).map(|(i, colour)| ([x + at(i), y, at(i + 1) - gap - at(i), h], colour)).collect();
        Face { pieces, ..self.blank(ONE, LINE) }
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
        // The sign alone: a ground behind it says nothing.
        let mut disc = |colour, sign: &str| {
            let sign = self.sign(sign, 20.0);
            sign.draw(&mut p, (s - sign.w) / 2, s / 2, colour);
        };
        let wide = (size * 0.125 * self.scale).max(2.0);
        match thing {
            Thing::Messages => return self.waiting_badge(now, size),
            // Green says that others can hear the person. Not known: grey.
            Thing::Call => disc(if now.lost().is_some() { GREY } else { GREEN }, "\u{e717}"),
            Thing::Needs => disc(ORANGE, "\u{e897}"),
            Thing::Back => disc(WHITE, BACK),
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
            Thing::Meeting => disc(WHITE, "\u{e787}"),
            Thing::Music => {
                let corners = s as f32 * 0.36;
                if let Some(art) = now.music.as_ref().and_then(|m| m.picture.as_ref()) {
                    return art.sized(s, s).rounded(corners);
                }
                disc(WHITE, "\u{ec4f}");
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
            Thing::Needs => now.needs().map(|a| format!("{} needs you{}. {}", a.name, match waited(time, a.since) { t if t.is_empty() => t, t => format!(", {t}") }, a.title)),
            Thing::Back => now.back.as_ref().map(|b| format!("Back to {}", b.title)),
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

    /// The line while something runs and words would be in the way. For a timer it is as long as what is left.
    fn tiny(&self, thing: Thing, now: &Now) -> Face {
        let mut f = self.rest(now);
        if let (Thing::Timer, None, true, Some(t)) = (thing, mic(now), now.agents.is_empty(), &now.timer) {
            let ([x, y, w, h], colour) = f.pieces[0];
            f.picture.round_box([x, y, w, h].map(|v| v as f32), h as f32 / 2.0, PLATE);
            f.pieces[0] = ([x, y, ((w as f32 * t.part(now.time)) as i32).max(h), h], colour);
        }
        f.says = self.says(thing, now);
        if thing != Thing::Call {
            f.says += &off_says(now);
        }
        f
    }

    /// The sign of a thing in the readable piece, and its colour.
    fn bit(&self, thing: Thing, now: &Now) -> (&'static str, u32) {
        match thing {
            Thing::Needs => ("\u{e897}", ORANGE),
            Thing::Back => (BACK, WHITE),
            Thing::Call if mic(now).is_some() => ("\u{f781}", mic(now).unwrap_or(RED)),
            Thing::Call => ("\u{e717}", GREEN),
            Thing::Meeting => ("\u{e787}", WHITE),
            Thing::Timer => ("\u{e916}", WHITE),
            Thing::Music => ("\u{ec4f}", WHITE),
            Thing::Privacy if now.uses.camera.is_some() => ("\u{ea0c}", WHITE),
            Thing::Privacy if mic(now).is_some() => ("\u{f781}", mic(now).unwrap_or(RED)),
            Thing::Privacy => ("\u{ec71}", WHITE),
            Thing::Messages => ("\u{e8bd}", WHITE),
        }
    }

    /// A call, a timer, and everything over a title bar: a sign and the one thing that matters, only the sign of what comes second, and the line below.
    fn brief(&self, first: Thing, second: Option<Thing>, now: &Now) -> Face {
        let (time, middle) = (now.time, self.px(BRIEF / 2.0));
        let (place, whom) = if first == Thing::Messages { self.waiting_brief(now) } else { Default::default() };
        // The words, their colour, and the longest that they become while only numbers run.
        let (text, colour, longest) = match first {
            Thing::Call if now.off() => ("Muted".into(), RED, String::new()),
            Thing::Call => {
                let text = clock(now.call.as_ref().map_or(0, |c| time.saturating_sub(c.since)) / 1000);
                match now.lost() {
                    Some(_) => (format!("{text} ?"), GREY, "00:00 ?".into()),
                    None => (text, GREEN, "00:00".into()),
                }
            }
            Thing::Meeting => (now.meeting().map_or(String::new(), |m| until(m.start, time)), WHITE, String::new()),
            Thing::Timer => match &now.timer {
                Some(t) if t.left(time) > 0 => (left(t, time), if t.paused.is_some() { GREY } else { WHITE }, clock(t.whole.div_ceil(1000))),
                _ => ("Time is up".into(), WHITE, String::new()),
            },
            // The first two are a whole pill here too, and music is never here.
            Thing::Needs | Thing::Back | Thing::Music | Thing::Privacy => (String::new(), WHITE, String::new()),
            Thing::Messages => (place.clone(), WHITE, String::new()),
        };
        let words = |text: &str| self.words(text, 12.0, 600, if first == Thing::Messages { TITLE } else { 2.0 * TITLE });
        let text = (!text.is_empty()).then(|| words(&text));
        // All digits are as wide as a 0, so the piece stands still while they run.
        let steady = words(&longest.replace(|c: char| c.is_ascii_digit(), "0")).w;

        let (edge, size) = (self.px(9.0), self.px(13.0));
        let sign = |bit| {
            let (sign, colour) = self.bit(bit, now);
            // Filled, a stopwatch is only a disc and a calendar only a box at this size.
            let open = matches!(bit, Thing::Timer | Thing::Meeting);
            let (mut p, sign) = (Picture::new(size, size), if open { self.pen.sign(sign, size as f32) } else { self.sign(sign, 13.0) });
            sign.draw(&mut p, (size - sign.w) / 2, size / 2, colour);
            p
        };
        let mut f = Face::default();
        let mut x = edge;
        f.badge = Some((sign(first), [x, middle - size / 2]));
        x += size;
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

        let rest = self.rest(now);
        let wide = f.picture.w.max(rest.picture.w);
        let (more, left) = ((wide - f.picture.w) / 2, (wide - rest.picture.w) / 2);
        let mut both = Picture::new(wide, self.px(PIECES));
        both.lay(&f.picture, more, 0, 1.0);
        f.picture = both;
        if let Some((_, at)) = &mut f.badge {
            at[0] += more;
        }
        f.pieces = rest.pieces.into_iter().map(|([x, _, w, h], colour)| ([x + left, self.px(BRIEF - 1.0), w, h], colour)).collect();

        let say = |thing| if thing == Thing::Messages { self.waiting_brief_says(now) } else { self.says(thing, now) };
        f.says = [Some(first), second].into_iter().flatten().map(say).collect::<Vec<_>>().join(", ");
        if first != Thing::Call {
            f.says += &off_says(now);
        }
        f
    }

    /// A pill with a badge and some words. Each word has its colour and its longest width.
    fn line(&self, badge: Option<Picture>, words: &[(&str, u32, f32)]) -> Face {
        let (mut x, gap) = (self.px(if badge.is_some() { 38.0 } else { 16.0 }), self.px(10.0));
        let words: Vec<(Words, i32, u32)> = words.iter().map(|(text, colour, most)| {
            let word = self.words(text, look::TEXT[0], if *colour == GREY { look::NORMAL } else { look::STRONG }, *most);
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

    fn small(&self, thing: Thing, now: &Now, press: Press) -> Face {
        let badge = Some(self.sign_of(thing, now));
        let time = now.time;
        let mut f = match thing {
            Thing::Meeting => {
                let (title, start) = now.meeting().map_or(("", 0), |m| (&m.title, m.start));
                self.line(badge, &[(title, WHITE, 210.0), (&until(start, time), GREY, 80.0)])
            }
            Thing::Call | Thing::Timer => return self.brief(thing, None, now),
            Thing::Needs => self.needs(now, press),
            Thing::Back => self.back(now, press),
            Thing::Messages => self.waiting_small(now),
            Thing::Privacy | Thing::Music => {
                let mut f = self.line(badge, &[(&time_of_day(time), WHITE, 90.0)]);
                if mic(now).is_some() {
                    self.mic_off(&mut f, now);
                }
                f
            }
        };
        let sign = f.picture.w - self.px(6.0);
        // A muted microphone stays in sight on every pill.
        if mic(now).is_some() && !matches!(thing, Thing::Music | Thing::Privacy) {
            self.mic_off(&mut f, now);
        }
        if matches!(thing, Thing::Needs | Thing::Back) {
            // The one button is as large as the whole pill. Only the sign of a microphone that we turned off is not part of it: the tools turn it on again.
            let chat = [0, 0, if now.muted { sign } else { f.picture.w }, f.picture.h];
            f.buttons.iter_mut().for_each(|b| b.area = chat);
            self.give_back(&mut f, sign, now);
            if now.under {
                let after = if mic(now).is_some() { 10.0 } else { 18.0 };
                self.cross(&mut f, after, Act::Hide, "Close", press);
                f.buttons.rotate_right(1); // it goes before the whole pill
            }
        }
        f.says = self.says(thing, now);
        if matches!(thing, Thing::Privacy | Thing::Messages) {
            f.says += &format!(", {}", time_of_day(time));
        }
        if thing != Thing::Call {
            f.says += &off_says(now);
        }
        f
    }

    /// The crossed microphone at the right end of a pill.
    fn mic_off(&self, f: &mut Face, now: &Now) {
        let (sign, x) = (self.pen.sign("\u{f781}", self.px(look::SIGN) as f32), f.picture.w - self.px(6.0));
        f.picture = f.picture.wider(x + sign.w + self.px(10.0));
        let middle = f.picture.h / 2;
        sign.draw(&mut f.picture, x, middle, mic(now).unwrap_or(RED));
        if now.lost().is_some() {
            let (words, x) = (self.words("?", look::TEXT[0], look::STRONG, 20.0), f.picture.w - self.px(7.0));
            f.picture = f.picture.wider(x + words.w + self.px(10.0));
            words.draw(&mut f.picture, x, middle, GREY);
        }
    }

    /// The sign from `x` on is the way to turn the microphone on again.
    fn give_back(&self, f: &mut Face, x: i32, now: &Now) {
        if now.muted {
            f.buttons.push(Button { area: [x, 0, f.picture.w - x, f.picture.h], name: "Microphone off for all apps. Turn it on".into(), act: Act::Sign });
        }
    }

    /// An agent that waits: what its chat is about and whose it is. All of it leads there.
    fn needs(&self, now: &Now, press: Press) -> Face {
        let Some(agent) = now.needs() else { return self.blank(SMALL, SMALL) };
        let mut f = self.whole(32.0, (&agent.title, look::NEEDS), &agent.name, now, Act::Chat(crate::claude::mark(&agent.id)), &format!("Open {}", agent.title), press);
        f.pieces.push(([16.0, 10.0, 4.0, 16.0].map(|v| self.px(v)), look::NEEDS_PIECE));
        f
    }

    /// The way back to the window before.
    fn back(&self, now: &Now, press: Press) -> Face {
        let title = now.back.as_ref().map_or("", |b| b.title.as_str());
        let mut f = self.whole(40.0, ("Back to", WHITE), title, now, Act::Return, &format!("Back to {title}"), press);
        let sign = self.sign(BACK, look::SIGN);
        sign.draw(&mut f.picture, self.px(12.0), self.px(SMALL / 2.0), WHITE);
        f
    }

    /// A pill that is one button, with what counts and something grey beside it. Both are only cut when the pill would get wider than the tools.
    #[allow(clippy::too_many_arguments)]
    fn whole(&self, left: f32, (first, ink): (&str, u32), second: &str, now: &Now, act: Act, name: &str, press: Press) -> Face {
        // The cross and the sign of the microphone come on top of it, and then no word may jump.
        let more = if now.lost().is_some() { 58.0 } else if mic(now).is_some() { 47.0 } else { 15.0 };
        // Four less: a text and the sign of the microphone are each a pixel wider on both sides, see `Pen::write`.
        let room = (TOOLS - left - 8.0 - 22.0 - more) * self.scale;
        let chat = matches!(act, Act::Chat(_));
        // Under the mouse an agent has a button like every other in the place of its project.
        let least = self.words(second, look::TEXT[0], look::NORMAL, 80.0).w.max(if chat { self.px(JOIN) } else { 0 });
        // Pressed, its words get smaller in their places.
        let part = if press == Some((act, true)) { look::PRESSED } else { 1.0 };
        let draw = |f: &mut Face, text, x, weight, most: f32, ink| {
            let wide = self.words(text, look::TEXT[0], weight, most / self.scale).w;
            f.picture = f.picture.wider(x + wide + self.px(18.0));
            self.words(text, look::TEXT[0] * part, weight, most / self.scale).draw(&mut f.picture, x, self.px(SMALL / 2.0), ink);
            wide
        };
        let mut f = self.blank(0.0, SMALL);
        let x = self.px(left);
        let wide = draw(&mut f, first, x, look::STRONG, room - least as f32, ink);
        let x = x + wide + self.px(8.0);
        if chat && now.under {
            // The piece never gets narrower under the mouse, or it would slip away from it. 15 is what the cross adds.
            let project = self.words(second, look::TEXT[0], look::NORMAL, (room - wide as f32) / self.scale).w as f32 / self.scale;
            let x = x as f32 / self.scale + (project.ceil() - 15.0 - JOIN).max(0.0);
            f.picture = f.picture.wider(self.px(x + JOIN + 18.0));
            self.button(&mut f, [x, look::CROSS_EDGE, JOIN, SMALL - 2.0 * look::CROSS_EDGE], None, "Open", [PLATE, WHITE], act, name, press);
            f.buttons.clear();
        } else if !second.is_empty() {
            draw(&mut f, second, x, look::NORMAL, room - wide as f32, GREY);
        }
        f.buttons.push(Button { area: [0, 0, f.picture.w, f.picture.h], name: name.into(), act });
        f
    }

    /// One row that is never wider than `TOOLS`. Of too much the week gives way first, then the time, and at last the own buttons go
    /// to a second row, where week and time may have room again. Who hears the screen hears them all the same.
    fn tools(&self, now: &Now, press: Press) -> Face {
        let give_way = [[true, true], [false, true], [false, false]];
        let mut all = [false, true].into_iter().flat_map(|second| give_way.map(|[week, time]| self.tools_with(now, press, second, week, time)));
        let fits = |f: &Face| f.picture.w <= self.px(TOOLS);
        all.find(fits).unwrap_or_else(|| self.tools_with(now, press, true, false, false))
    }

    /// Only what there is: the time if the dock does not show it, the microphone, the timer, the call, who works, the own buttons.
    fn tools_with(&self, now: &Now, press: Press, second: bool, week_too: bool, time_too: bool) -> Face {
        let mut f = self.blank(0.0, ROW);
        let (time, plain, big) = (time_of_day(now.time), [0, WHITE], [PLATE, WHITE]);
        let mut x = look::AROUND_SMALL;
        f.says = "Quick tools".into();
        if !now.clock {
            if time_too {
                let words = self.words(&time, look::TEXT[0], look::NORMAL, 90.0);
                f.picture = f.picture.wider(self.px(x + 8.0) + words.w);
                words.draw(&mut f.picture, self.px(x + 8.0), self.px(ROW / 2.0), GREY);
                x += 8.0 + (words.w as f32 / self.scale).ceil() + 8.0;
            }
            f.says += &format!(", {time}");
            f.says += &now.battery.map_or(String::new(), |percent| format!(", battery {percent} %"));
        }

        let call = now.call.as_ref();
        if call.is_some() || now.muted || now.deaf {
            let (off, lost) = (mic(now) == Some(RED), now.lost().is_some());
            let time = call.map_or(String::new(), |c| clock(now.time.saturating_sub(c.since) / 1000));
            let text = match (lost, time.is_empty()) {
                (true, _) => format!("{time} ?"),
                (_, true) => "Muted".into(),
                _ => time,
            };
            // Muted only in the app, the way back is in the app too. This microphone would go on top of it.
            let there = !now.muted && call.is_some_and(|c| !c.muted && c.window != 0) && (now.quiet().is_some() || lost);
            let name = match muted_in(now).filter(|_| there) {
                Some(words) => format!("{words}. {}", if lost { "Open it to look" } else { "Open it to unmute" }),
                None if off => "Unmute, microphone".into(),
                None => "Mute, microphone".into(),
            };
            let (sign, colours) = if off { (MIC_OFF, [look::MUTED, WHITE]) } else { (MIC, big) };
            self.tool(&mut f, &mut x, sign, &text, colours, if there { Act::There } else { Act::Mute }, &name, press);
        }
        let timer = now.timer.as_ref().filter(|t| t.left(now.time) > 0).map(|t| left(t, now.time));
        let name = timer.as_ref().map_or("Start a timer of 5 minutes".into(), |t| format!("Timer, {t} left"));
        let text = timer.as_deref().unwrap_or("5 min");
        self.tool(&mut f, &mut x, "\u{e916}", if call.is_none() { text } else { "" }, if call.is_none() { big } else { plain }, Act::Timer, &name, press);
        if let Some(call) = call {
            if call.window != 0 {
                self.tool(&mut f, &mut x, OPEN, "", plain, Act::App, &format!("Open {}", call.app), press);
            } else if call.over == 0 {
                f.says += &format!(", call in {}", call.app);
            }
        } else if let Some(m) = now.coming() {
            self.tool(&mut f, &mut x, "\u{e714}", "", plain, Act::Join, &format!("Join {}, {}", m.title, time_of_day(m.start)), press);
        }

        let rows = chart::rows(now);
        if !rows.is_empty() {
            let (shown, needs) = (rows.len().min(EACH), rows.iter().filter(|r| r.does == Does::Needs).count());
            let words = self.words(&rows.len().to_string(), look::TEXT[0], look::NORMAL, 40.0);
            let wide = 8.0 + shown as f32 * 8.0 + 4.0 + (words.w as f32 / self.scale).ceil() + 12.0;
            f.picture = f.picture.wider(self.px(x + wide));
            let name = if needs == 0 { "Your agents".into() } else { format!("Your agents, {}", needs_you(needs)) };
            self.button(&mut f, [x, 6.0, wide, KEY], None, "", plain, Act::Chart, &name, press);
            for (i, row) in rows[..shown].iter().enumerate() {
                let piece = self.area([x + 8.0 + i as f32 * 8.0, 15.0, 4.0, 14.0]);
                f.picture.round_box(piece, piece[2] / 2.0, row.colour());
            }
            words.draw(&mut f.picture, self.px(x + wide - 12.0) - words.w, self.px(ROW / 2.0), WHITE);
            x += wide + APART;
        }
        if let Some(week) = now.week_near() {
            if week_too {
                let words = self.words(&format!("week {week} % left"), look::TEXT[0], look::NORMAL, 110.0);
                f.picture = f.picture.wider(self.px(x + 8.0) + words.w);
                words.draw(&mut f.picture, self.px(x + 8.0), self.px(ROW / 2.0), ORANGE);
                x += 8.0 + (words.w as f32 / self.scale).ceil() + 8.0;
            }
            f.says += &format!(", Claude's week {week} % left");
        }

        let mut wide = f.picture.w;
        let own = now.own.len() as f32 * (KEY + APART);
        let second = second && own > 0.0;
        if second {
            let mut two = Picture::new(wide.max(self.px(look::AROUND_SMALL + own)), self.px(ROW + KEY + APART));
            two.lay(&f.picture, 0, 0, 1.0);
            f.picture = two;
            x = look::AROUND_SMALL;
        }
        for (n, tile) in now.own.iter().enumerate() {
            f.picture = f.picture.wider(f.picture.w.max(self.px(x + KEY)));
            let (y, sign) = (if second { ROW - look::AROUND_SMALL + APART } else { look::AROUND_SMALL }, tile.sign.to_string());
            self.button(&mut f, [x, y, KEY, KEY], tile.icon.is_none().then_some((&sign, look::SIGN)), "", plain, Act::Own(n as u8), &tile.name, press);
            if let Some(icon) = &tile.icon {
                let size = self.px(look::SIGN);
                f.picture.lay(&icon.sized(size, size), self.px(x + KEY / 2.0) - size / 2, self.px(y + KEY / 2.0) - size / 2, 1.0);
            }
            x += KEY + APART;
        }
        wide = wide.max(f.picture.w);
        f.picture = f.picture.wider(wide + self.px(look::AROUND_SMALL));

        // A sign says its name while the mouse is on it. The ones with words say it already.
        if let Some(b) = press.and_then(|(act, _)| f.buttons.iter().find(|b| b.act == act && b.area[2] <= self.px(KEY) + 1)) {
            let words = self.words(&b.name, look::TEXT[0], look::NORMAL, 260.0);
            let mut name = Picture::new(words.w + self.px(24.0), self.px(KEY));
            let all = [0.0, 0.0, name.w as f32, name.h as f32];
            // shortcut: black like the island and not glass, because Windows makes glass only behind a whole window
            name.round_box(all, self.px(look::NAME) as f32, BLACK);
            words.draw(&mut name, self.px(12.0), self.px(KEY / 2.0), WHITE);
            let at = [b.area[0] + (b.area[2] - name.w) / 2, f.picture.h + self.px(8.0)];
            f.name = Some((name, at));
        }
        f
    }

    /// The next button of the tools, from `x` on: a sign, and words if it is the one that counts.
    #[allow(clippy::too_many_arguments)]
    fn tool(&self, f: &mut Face, x: &mut f32, sign: &str, text: &str, colours: [u32; 2], act: Act, name: &str, press: Press) {
        // The place of numbers that run stays the same.
        let words = self.words(&text.replace(|c: char| c.is_ascii_digit(), "0"), look::TEXT[0], look::STRONG, 140.0).w;
        let wide = if text.is_empty() { KEY } else { 8.0 + look::SIGN + 8.0 + (words as f32 / self.scale).ceil() + 12.0 };
        f.picture = f.picture.wider(self.px(*x + wide));
        self.button(f, [*x, look::AROUND_SMALL, wide, KEY], Some((sign, look::SIGN)), text, colours, act, name, press);
        *x += wide + APART;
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

    fn news(&self, now: &Now, press: Press) -> Option<Face> {
        use crate::now::News::*;
        let (mut f, says) = match now.news.as_ref()? {
            Low(percent) => (self.battery("Battery low", *percent, RED), format!("Battery low, {percent}%")),
            TimeUp => {
                let mut ring = Picture::new(self.px(24.0), self.px(24.0));
                ring.ring([0.0, 0.0, ring.w as f32, ring.h as f32], 3.0 * self.scale, 1.0, ORANGE);
                (self.line(Some(ring), &[("Time is up", ORANGE, 160.0)]), "Time is up".into())
            }
            Own(name, said, bad) => (self.line(None, &[(name, WHITE, 130.0), (said, if *bad { ORANGE } else { GREY }, 250.0)]), format!("{name}: {said}")),
            Message(came) => self.message(came, now),
            Version(version) => self.version(version, press),
        };
        // The end of a timer and a message open their card under the mouse, and that has its own.
        let after = match now.news {
            Some(Low(_)) => Some(13.0),
            Some(Own(..)) => Some(14.0),
            _ => None,
        };
        if let Some(after) = after.filter(|_| now.under) {
            self.cross(&mut f, after, Act::Close, "Close", press);
        }
        f.says = says;
        Some(f)
    }

    /// The cross at the right end, as far from the edge at the side as above and below. `after`: how much room is free at the right now.
    fn cross(&self, f: &mut Face, after: f32, act: Act, name: &str, press: Press) {
        // In a low pill its plate is smaller, so that it is as far from above as from the side.
        let (gap, high) = (look::CROSS_EDGE, f.picture.h as f32 / self.scale);
        let size = look::CROSS_PLATE.min(high - 2.0 * gap);
        let x = ((f.picture.w - self.px(after)) as f32 / self.scale).ceil() + 3.0;
        f.picture = f.picture.wider(self.px(x + size + gap));
        self.cross_at(f, [x, (high - size) / 2.0], size, act, name, press);
        // The whole round end belongs to it.
        let [w, h] = [f.picture.w, f.picture.h];
        if let Some(b) = f.buttons.last_mut() {
            b.area = [b.area[0], 0, w - b.area[0], h];
        }
    }

    /// A cross without a ground. Only under the mouse it has a round one.
    fn cross_at(&self, f: &mut Face, [x, y]: [f32; 2], plate: f32, act: Act, name: &str, press: Press) {
        let size = look::CROSS;
        self.button(f, [x, y, plate, plate], None, "", [0, GREY], act, name, press);
        let in_it = (plate - size) / 2.0;
        f.picture.cross(self.area([x + in_it, y + in_it, size, size]), look::STROKE * self.scale, GREY);
    }

    /// The cross hides it until the next newer one, the rest opens the page.
    fn version(&self, version: &str, press: Press) -> (Face, String) {
        let says = format!("Version {version} is out");
        let mut f = self.line(Some(Picture::default()), &[(&says, WHITE, 160.0)]);
        f.badge = None;
        self.cross(&mut f, 14.0, Act::Close, "Close", press);
        let sign = self.pen.sign("\u{e946}", self.px(look::SIGN) as f32);
        sign.draw(&mut f.picture, self.px(20.0) - sign.w / 2, self.px(SMALL / 2.0), BLUE);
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
    fn cell(&self, text: &str, longest: &str, weight: i32, most: f32) -> (Words, f32) {
        let words = self.words(text, look::TEXT[0], weight, most);
        // All digits are as wide as a 0.
        let steady = self.words(&longest.replace(|c: char| c.is_ascii_digit(), "0"), look::TEXT[0], weight, most).w;
        let wide = words.w.max(steady) as f32 / self.scale;
        (words, wide.ceil())
    }

    /// A button with a sign, a word or both. `name` is what a screen reader says.
    #[allow(clippy::too_many_arguments)]
    fn button(&self, f: &mut Face, area: [f32; 4], sign: Option<(&str, f32)>, text: &str, [ground, ink]: [u32; 2], act: Act, name: &str, press: Press) {
        let mut area = self.area(area);
        let whole = area;
        let round = if matches!(act, Act::Close | Act::Hide | Act::End | Act::Clear) { area[3] / 2.0 } else { self.px(look::ROW_SMALL) as f32 };
        let held = press == Some((act, true));
        let part = if held { look::PRESSED } else { 1.0 };
        if held {
            let [x, y, w, h] = area;
            area = [x + w * (1.0 - part) / 2.0, y + h * (1.0 - part) / 2.0, w * part, h * part];
        }
        f.picture.round_box(area, round, ground);
        if press.is_some_and(|(a, _)| a == act) {
            f.picture.round_box(area, round, if held { HELD } else { UNDER });
        }
        let sign = sign.map(|(sign, size)| self.sign(sign, size * part));
        // Only the one that counts has a ground, and that is strong.
        let words = (!text.is_empty()).then(|| self.words(text, look::TEXT[0] * part, if ground == 0 { look::NORMAL } else { look::STRONG }, WIDE));
        let gap = if sign.is_some() && words.is_some() { self.px(8.0) } else { 0 };
        let wide = sign.as_ref().map_or(0, |s| s.w) + gap + words.as_ref().map_or(0, |w| w.w);
        let (mut x, y) = ((area[0] + (area[2] - wide as f32) / 2.0).round() as i32, (area[1] + area[3] / 2.0) as i32);
        for part in [sign, words].into_iter().flatten() {
            part.draw(&mut f.picture, x, y, ink);
            x += part.w + gap;
        }
        let area = whole;
        f.buttons.push(Button { area: area.map(|v| v as i32), name: name.into(), act });
    }

    fn large(&self, thing: Thing, now: &Now, press: Press) -> Option<Face> {
        let (time, plain) = (now.time, [PLATE, WHITE]);
                Some(match thing {
            Thing::Music => self.music(now, press)?,
            Thing::Messages => self.waiting_large(now, press)?,
            Thing::Call => {
                let (call, off) = (now.call.as_ref()?, mic(now));
                let text = clock(time.saturating_sub(call.since) / 1000);
                let (words, wide) = self.cell(&text, &text, look::STRONG, 90.0);
                // Muted only in the app, the way back is in the app too. This microphone would go on top of it.
                let there = !call.muted && (now.quiet().is_some() || now.lost().is_some());
                let (colours, lost) = match off {
                    Some(RED) => ([look::MUTED, WHITE], false),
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
                self.button(&mut f, [x, 6.0, key, KEY], Some((sign, look::SIGN)), if lost { "?" } else { "" }, colours, act, &name, press);
                if there && !open {
                    f.buttons.pop(); // only a sign: no window is known to open
                }
                if open {
                    self.button(&mut f, [x + key + 6.0, 6.0, KEY, KEY], Some((OPEN, look::SIGN)), "", plain, Act::App, &format!("Open {}", call.app), press);
                }
                self.cross(&mut f, 6.0, Act::Hide, "Hide. The call goes on", press);
                f
            }
            Thing::Meeting => {
                let m = now.meeting()?;
                let (when, wide) = self.cell(&until(m.start, time), "", look::NORMAL, 110.0);
                let join = if m.join.is_some() { 10.0 + JOIN + 8.0 } else { 14.0 };
                // The time is never cut, the title has what is left beside the cross.
                let title = self.words(&m.title, look::TEXT[0], look::STRONG, TOOLS - 44.0 - 8.0 - wide - join - 36.0);
                let x = 44.0 + (title.w as f32 / self.scale).ceil() + 8.0;
                let mut f = self.card(thing, now, x + wide + join);
                title.draw(&mut f.picture, self.px(44.0), self.px(ROW / 2.0), WHITE);
                when.draw(&mut f.picture, self.px(x), self.px(ROW / 2.0), GREY);
                if m.join.is_some() {
                    self.button(&mut f, [x + wide + 10.0, 8.0, JOIN, 28.0], None, "Join", [PLATE, WHITE], Act::Join, &format!("Join {}", m.title), press);
                }
                self.cross(&mut f, if m.join.is_some() { 8.0 } else { 14.0 }, Act::Hide, "Close", press);
                f
            }
            Thing::Timer => {
                let t = now.timer.as_ref()?;
                let up = t.left(time) == 0;
                let end = "Time is up";
                let longest = self.cell(end, &clock(t.whole.div_ceil(1000)), look::STRONG, 100.0).1;
                let text = if up { end.into() } else { left(t, time) };
                let (words, x) = (self.words(&text, look::TEXT[0], look::STRONG, 100.0), 46.0 + longest + 10.0);
                let mut f = self.card(thing, now, x + 58.0 + 6.0 + KEY + 6.0);
                // At the end no button takes another place, so a second click never hits a wrong one.
                if up {
                    let bell = self.sign("\u{ea8f}", look::SIGN);
                    bell.draw(&mut f.picture, self.px(22.0) - bell.w / 2, self.px(ROW / 2.0), ORANGE);
                } else {
                    f.badge = None;
                    let (sign, name) = if t.paused.is_some() { ("\u{f5b0}", "Go on") } else { ("\u{f8ae}", "Pause") };
                    self.button(&mut f, [6.0, 6.0, KEY, KEY], Some((sign, look::SIGN)), "", plain, Act::Pause, name, press);
                }
                words.draw(&mut f.picture, self.px(46.0), self.px(ROW / 2.0), if t.paused.is_some() { GREY } else { WHITE });
                self.button(&mut f, [x, 6.0, 58.0, KEY], None, "+1 min", plain, Act::More, "Add 1 minute", press);
                self.cross_at(&mut f, [x + 64.0, 6.0], look::CROSS_PLATE, Act::End, "End the timer", press);
                f
            }
            Thing::Needs | Thing::Back => return None,
            Thing::Privacy => {
                let app = [&now.uses.camera, &now.uses.microphone].into_iter().flatten().next()?;
                let both = now.uses.camera.is_some() && now.uses.microphone.is_some();
                let after = if both { 8.0 + 16.0 + 14.0 } else { 14.0 };
                let (words, wide) = self.cell(app, "", look::STRONG, TOOLS - 44.0 - after - 36.0);
                let mut f = self.card(thing, now, 44.0 + wide + after);
                words.draw(&mut f.picture, self.px(44.0), self.px(ROW / 2.0), WHITE);
                if both {
                    let sign = self.sign(MIC, look::SIGN);
                    sign.draw(&mut f.picture, self.px(44.0 + wide + 8.0), self.px(ROW / 2.0), ORANGE);
                }
                self.cross(&mut f, 14.0, Act::Hide, "Close", press);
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
        let text = if one { x } else { WIDE - 42.0 };
        // The lower row sits in the big round corners, so it begins further in.
        let more = if one { WIDE - 38.0 } else { WIDE - 12.0 - KEY };
        let mut f = self.blank(WIDE, if one { ROW } else { TWO });
        let play = if m.playing { ("\u{f8ae}", "Pause") } else { ("\u{f5b0}", "Play") };
        self.button(&mut f, [more, y, KEY, 28.0], Some(("\u{e712}", look::SIGN)), "", [0, GREY], Act::Tools, "More", press);
        let all = [("\u{f8ac}", look::SIGN, Act::Back, "Previous"), (play.0, look::SIGN, Act::Play, play.1), ("\u{f8ad}", look::SIGN, Act::Next, "Next")];
        for ((sign, size, act, name), _) in all.into_iter().zip(m.can).filter(|(_, can)| *can) {
            self.button(&mut f, [x, y, KEY, 28.0], Some((sign, size)), "", [0, WHITE], act, name, press);
            x += KEY;
        }
        self.button(&mut f, [6.0, 6.0, text - 8.0, if one { 32.0 } else { 36.0 }], None, "", [0, WHITE], Act::Go, &format!("Go to {}", m.title), press);
        f.badge = Some((self.badge(Thing::Music, now, 28.0), [self.px(12.0), self.px(if one { 8.0 } else { 10.0 })]));
        let (most, two) = (text - 48.0 - 11.0, !one && !m.artist.trim().is_empty());
        self.words(&m.title, look::TEXT[0], look::STRONG, most).draw(&mut f.picture, self.px(48.0), self.px(if one { ROW / 2.0 } else if two { 14.0 } else { 23.0 }), WHITE);
        if two {
            self.words(&m.artist, look::TEXT[0], look::NORMAL, most).draw(&mut f.picture, self.px(48.0), self.px(33.0), GREY);
        }
        if m.length > 0 {
            let mut line = self.area([x + 8.0, 56.0, more - 8.0 - x - 8.0, 4.0]);
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * m.at(now.time) as f32 / m.length as f32).max(line[3]);
            f.picture.round_box(line, line[3] / 2.0, WHITE);
        }
        if one {
            self.cross(&mut f, 6.0, Act::Hide, "Close", press);
        } else {
            // In one column with "More", and as far from the side as from above.
            self.cross_at(&mut f, [WIDE - look::CROSS_EDGE - KEY, 10.0], look::CROSS_PLATE, Act::Hide, "Close", press);
        }
        f.says = self.says(Thing::Music, now);
        Some(f)
    }
}

fn needs_you(n: usize) -> String {
    format!("{n} {} you", if n == 1 { "needs" } else { "need" })
}

/// What the agents do, for a screen reader.
fn agents_say(now: &Now) -> String {
    let [works, done, needs] = now.agents();
    let all = [(needs, needs_you(needs)), (works, format!("{works} working")), (done, format!("{done} done"))];
    all.into_iter().filter(|(n, _)| *n > 0).map(|(_, words)| words).collect::<Vec<_>>().join(", ")
}

/// How long somebody waits. Nothing in the first minute.
/// Empty under a minute, and when nobody knows since when (0).
fn waited(time: u64, since: u64) -> String {
    match time.saturating_sub(since) / 60_000 {
        _ if since == 0 => String::new(),
        0 => String::new(),
        m @ 1..=59 => format!("{m} min"),
        m @ 60..=1439 if m % 60 == 0 => format!("{} h", m / 60),
        m @ 60..=1439 => format!("{} h {} min", m / 60, m % 60),
        m if m < 2880 => "1 day".into(),
        m => format!("{} days", m / 1440),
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

    /// Whether a colour is anywhere in it: in its words and signs, in the sign at its left, or in the pieces of the line.
    fn shows(f: &Face, colour: u32) -> bool {
        let of = |p: &Picture| p.px.contains(&colour);
        of(&f.picture) || f.badge.as_ref().is_some_and(|b| of(&b.0)) || f.pieces.iter().any(|p| p.1 == colour)
    }

    #[test]
    fn the_tiny_piece_shows_a_muted_microphone_and_an_agent_that_waits() {
        let artist = Artist::new(1.0).unwrap();
        let mut now = Now { agents: crate::claude::invented(1, 0, 0, 1), ..Now::default() };
        let shows = |now: &Now, colour| shows(&artist.tiny(Thing::Needs, now), colour);
        assert!(shows(&now, look::NEEDS_PIECE) && !shows(&now, RED));
        now.muted = true;
        assert!(shows(&now, RED) && artist.tiny(Thing::Needs, &now).says.ends_with("microphone off"));
    }

    #[test]
    fn the_sign_of_a_muted_microphone_is_no_part_of_the_way_to_a_chat() {
        let artist = Artist::new(1.0).unwrap();
        let back = crate::now::Back { window: 1, owner: [1; 2], title: "Letter".into(), since: 0 };
        let mut now = Now { agents: crate::claude::invented(1, 0, 0, 1), back: Some(back), ..Now::default() };
        for (thing, way) in [(Thing::Needs, Act::Chat(crate::claude::mark("0"))), (Thing::Back, Act::Return)] {
            now.muted = false;
            let pill = artist.main(Form::Small(thing, None), &now, None).unwrap();
            assert_eq!(pill.buttons.iter().map(|b| (b.act, b.area)).collect::<Vec<_>>(), [(way, [0, 0, pill.picture.w, pill.picture.h])]);
            now.muted = true;
            let pill = artist.main(Form::Small(thing, None), &now, None).unwrap();
            let at = |x: i32| pill.buttons.iter().filter(|b| (b.area[0]..b.area[0] + b.area[2]).contains(&x)).map(|b| b.act).collect::<Vec<_>>();
            let (w, h) = (pill.picture.w, pill.picture.h);
            let red: Vec<i32> = (0..w * h).filter(|i| pill.picture.px[*i as usize] == RED).map(|i| i % w).collect();
            assert!(!red.is_empty() && red.iter().all(|x| at(*x) == [Act::Sign]), "{thing:?}");
            assert_eq!((at(0), at(w / 2), at(w - 1)), (vec![way], vec![way], vec![Act::Sign]), "{thing:?}");
        }
    }

    #[test]
    fn nobody_knows_since_when_an_agent_without_a_date_waits() {
        let artist = Artist::new(1.0).unwrap();
        let time = 1_798_761_600_000;
        let mut now = Now { time, agents: crate::claude::invented(time, 0, 0, 1), ..Now::default() };
        assert!(artist.says(Thing::Needs, &now).contains("needs you, 6 min."));
        now.agents[0].since = 0;
        assert!(artist.says(Thing::Needs, &now).contains("needs you. "));
    }

    #[test]
    fn over_a_title_bar_every_activity_says_the_one_thing_that_matters() {
        use crate::now::Meeting;
        let artist = Artist::new(1.5).unwrap();
        let brief = |now: &Now, first, second| artist.main(Form::Brief(first, second), now, None).unwrap();
        // Without the pieces of the agents below.
        let only = |f: &Face, colour| [GREEN, RED, ORANGE].iter().all(|c| f.picture.px.contains(c) == (*c == colour));
        let base = || Now {
            time: 10_000_000,
            call: Some(Call { app: "Zoom".into(), since: 9_000_000, ..Call::default() }),
            meetings: vec![Meeting { title: "Design review".into(), start: 10_480_000, ..Meeting::default() }],
            timer: Some(Timer { end: 10_252_000, paused: None, whole: 600_000, told: false }),
            agents: crate::claude::invented(10_000_000, 0, 0, 1),
            ..Now::default()
        };
        let now = base();
        for (bit, colour) in [(Thing::Call, GREEN), (Thing::Timer, WHITE), (Thing::Meeting, WHITE), (Thing::Privacy, WHITE)] {
            let f = brief(&now, bit, None);
            assert!(only(&f, colour) && !f.says.is_empty() && f.picture.h == artist.px(PIECES), "{bit:?}");
            assert!(f.picture.w < artist.px(110.0), "{bit:?} is {} px wide", f.picture.w);
        }
        let at = time_of_day(10_480_000);
        assert!(brief(&now, Thing::Meeting, None).says.starts_with(&format!("Design review, {at}, ")), "no end is known");
        let mut ends = base();
        ends.meetings[0].end = 12_280_000;
        assert!(brief(&ends, Thing::Meeting, None).says.starts_with(&format!("Design review, {at} to {}, ", time_of_day(12_280_000))));
        let off = Now { muted: true, ..base() };
        assert!(only(&brief(&off, Thing::Call, None), RED), "muted in a call: all of it is red");
        assert!(only(&brief(&off, Thing::Timer, None), RED), "and without a call it still shows");
        let wide = |now: &Now, second| brief(now, Thing::Timer, Some(second)).picture.w;
        assert!([Thing::Call, Thing::Privacy].iter().all(|b| wide(&off, *b) == wide(&now, *b)), "one crossed microphone is enough");
        // It stands still while the numbers run, also from ten minutes to nine.
        let wide = |left: u64, whole| brief(&Now { timer: Some(Timer { end: 10_000_000 + left, paused: None, whole, told: false }), ..base() }, Thing::Timer, None).picture.w;
        assert!([599_000, 111_000, 9_000].iter().all(|l: &u64| wide(*l, 600_000) == wide(600_000, 600_000)));
        assert!(wide(7_199_000, 7_200_000) > wide(600_000, 600_000));
        let two = brief(&now, Thing::Timer, Some(Thing::Needs));
        assert!(shows(&two, ORANGE) && two.says.contains("needs you") && two.picture.w > brief(&now, Thing::Timer, None).picture.w);
    }

    #[test]
    fn the_line_is_blue_at_rest_and_has_a_piece_for_each_agent_unless_the_microphone_is_off() {
        let artist = Artist::new(1.0).unwrap();
        let line = |muted, [works, done, needs]: [usize; 3]| artist.main(Form::Line, &Now { muted, agents: crate::claude::invented(1, works, done, needs), ..Now::default() }, None).unwrap();
        let only = |f: &Face, colours: &[u32]| [BLUE, look::DONE, GREEN, look::NEEDS_PIECE, RED].iter().all(|c| shows(f, *c) == colours.contains(c));
        for (muted, agents, colours) in [(false, [0, 0, 0], &[BLUE][..]), (false, [2, 1, 1], &[BLUE, look::DONE, look::NEEDS_PIECE]), (false, [0, 1, 0], &[look::DONE]), (true, [2, 1, 1], &[RED])] {
            let f = line(muted, agents);
            assert!(only(&f, colours) && f.picture.h == LINE as i32, "{agents:?}");
        }
        let pieces = |f: &Face| f.pieces.iter().map(|p| p.1).collect::<Vec<_>>();
        let (five, six) = (line(false, [4, 0, 1]), line(false, [4, 1, 1]));
        assert_eq!(pieces(&five), [look::NEEDS_PIECE, BLUE, BLUE, BLUE, BLUE]);
        assert_eq!(pieces(&six), [look::NEEDS_PIECE, BLUE, look::DONE], "from six on a piece for each state");
        assert_eq!(pieces(&line(false, [20, 0, 0])), [BLUE]);
        assert_eq!(six.says, "Island, 1 needs you, 4 working, 1 done");
        let call = artist.tiny(Thing::Call, &Now { call: Some(Default::default()), ..Now::default() });
        assert!(shows(&call, GREEN) && !shows(&call, BLUE), "a call does not look like rest");
        let off = artist.tiny(Thing::Call, &Now { call: Some(Default::default()), muted: true, ..Now::default() });
        assert!(!shows(&off, GREEN) && shows(&off, RED), "muted in a call: the whole line");
        // The same when the person muted in the app. Not known is not muted, and after the call the line is at rest.
        let call = |quiet, over| Now { call: Some(crate::now::Call { app: "Google Meet".into(), quiet, over, ..Default::default() }), agents: crate::claude::invented(1, 1, 1, 1), ..Now::default() };
        for (quiet, colour) in [(None, GREEN), (Some(false), GREEN), (Some(true), RED)] {
            let f = artist.tiny(Thing::Call, &call(quiet, 0));
            assert!([BLUE, GREEN, look::NEEDS_PIECE, RED].iter().all(|c| shows(&f, *c) == (*c == colour)), "{quiet:?}");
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
            assert!([GREEN, RED, DIM, look::NEEDS_PIECE].iter().all(|c| shows(&f, *c) == (*c == colour)), "{n}: {seen:?}");
            let says = "Was muted in Google Meet. Can't see it now";
            assert_eq!((f.says.contains(says), now.off(), now.lost().is_some()), (colour == DIM, colour == RED, colour == DIM));
            let all = [Form::Large(Thing::Call), Form::Small(Thing::Call, None), Form::Small(Thing::Timer, None), Form::Brief(Thing::Call, None), Form::Brief(Thing::Timer, None)];
            for form in all {
                let f = artist.main(form, &now, None).unwrap();
                let red = shows(&f, RED);
                assert_eq!((red, f.says.to_lowercase().contains("was muted")), (colour == RED, colour == DIM), "{n}: {form:?}");
            }
        }
        // Found behind other tabs: nobody saw its button yet, so no green, and no "was muted" either.
        let mut found = call(None, 0);
        found.call.as_mut().unwrap().blind = true;
        for form in [Form::Large(Thing::Call), Form::Small(Thing::Call, None), Form::Tiny(Thing::Call)] {
            let f = artist.main(form, &found, None).unwrap();
            assert!(f.says.to_lowercase().contains("can't see if you're muted in google meet"), "{form:?}: {}", f.says);
            assert!(!shows(&f, GREEN) && !shows(&f, RED), "{form:?}");
        }
        let tools = artist.main(Form::Tools, &found, None).unwrap().says;
        assert!(tools.contains("call in Google Meet"), "{tools}");
        found.call.as_mut().unwrap().window = 1;
        let tools = artist.main(Form::Tools, &found, None).unwrap();
        assert!(tools.buttons.iter().any(|b| b.act == Act::App && b.name == "Open Google Meet"));
        found.call.as_mut().unwrap().looked(open);
        assert!(shows(&artist.tiny(Thing::Call, &found), GREEN), "its button was seen");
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
        for (can, acts) in [([false, true, false], vec![Act::Tools, Act::Play, Act::Go, Act::Hide]), ([true; 3], vec![Act::Tools, Act::Back, Act::Play, Act::Next, Act::Go, Act::Hide])] {
            let music = crate::now::Music { title: "Episode 12".into(), length: 60_000, can, ..Default::default() };
            let f = artist.main(Form::Large(Thing::Music), &Now { music: Some(music), ..Now::default() }, None).unwrap();
            assert_eq!(f.buttons.iter().map(|b| b.act).collect::<Vec<_>>(), acts);
        }
    }

    /// Everything at once, with the longest names: never wider than `TOOLS`. Only week and time give way, no button ever does.
    #[test]
    fn the_tools_are_never_wider_than_their_room_and_lose_no_button() {
        use crate::now::Meeting;
        let long = || "Quarterly planning with the whole Lisbon team".to_string();
        let time = 100_000_000;
        let call = |over| Call { app: long(), since: 1, window: 1, over, ..Call::default() };
        let meeting = Meeting { title: long(), start: time + 60_000, join: Some("https://example.com".into()), ..Meeting::default() };
        let timer = || Timer { end: 190_000_000, paused: None, whole: 90_000_000, told: false };
        let (mut two_rows, mut gave_way) = (0, 0);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let artist = Artist::new(scale).unwrap();
            for (n, own, clock) in (0..16).flat_map(|n| [0, 1, 3, 6].map(|own| (n, own, n & 8 > 0))) {
                let now = Now {
                    time, clock, muted: n & 1 > 0,
                    call: (n & 2 > 0).then(|| call(0)), meetings: vec![meeting.clone()],
                    timer: (n & 4 > 0).then(timer), battery: Some(100), week: Some((20, u64::MAX)),
                    agents: crate::claude::invented(time, 12, 27, 10), own: crate::own::invented(own), ..Now::default()
                };
                let f = artist.main(Form::Tools, &now, None).unwrap();
                assert!(f.picture.w <= artist.px(TOOLS), "{} at {scale}, state {n}, {own} own", f.picture.w);
                let has = |act| f.buttons.iter().any(|b| b.act == act);
                let way = if now.call.is_some() { Act::App } else { Act::Join };
                assert!(has(Act::Mute) == (now.muted || now.call.is_some()) && has(way) && has(Act::Timer) && has(Act::Chart), "state {n}");
                assert!((0..own).all(|i| has(Act::Own(i as u8))) && f.says.contains("week 20 % left") && f.says.contains("battery") != clock, "state {n}: {}", f.says);
                two_rows += u32::from(f.picture.h > artist.px(ROW));
                gave_way += u32::from(f.picture.px != artist.tools_with(&now, None, f.picture.h > artist.px(ROW), true, true).picture.px);
            }
        }
        assert!(two_rows > 0 && gave_way > 0, "{two_rows} {gave_way}");
    }

    /// Every pill and card, also with the mouse on each button: 6 stay free at every edge, and 5 at the round corners,
    /// whose circle is a little larger than the one of a button 6 away from both edges.
    #[test]
    fn the_line_has_one_size_whatever_runs() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            let artist = Artist::new(scale).unwrap();
            let call = |quiet| Some(Call { app: "Google Meet".into(), quiet: Some(quiet), ..Call::default() });
            let timer = || Some(Timer { end: 600_000, paused: None, whole: 600_000, told: false });
            let mut briefs = vec![];
            for agents in [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 1, 0], [1, 1, 1], [2, 1, 1], [3, 1, 1], [4, 1, 1], [6, 0, 0], [12, 5, 3]] {
                let now = |muted, call| Now { muted, call, timer: timer(), agents: crate::claude::invented(1, agents[0], agents[1], agents[2]), ..Now::default() };
                for now in [now(false, None), now(true, None), now(false, call(false)), now(false, call(true)), now(true, call(false))] {
                    for form in [Form::Line, Form::Tiny(Thing::Call), Form::Tiny(Thing::Needs)] {
                        let f = artist.main(form, &now, None).unwrap();
                        let what = format!("{agents:?}, {form:?}, {scale}");
                        assert_eq!([f.picture.w, f.picture.h], [artist.px(62.0), artist.px(11.0)], "{what}");
                        let [x, y, w, h] = artist.one();
                        let (first, last) = (f.pieces[0].0, f.pieces[f.pieces.len() - 1].0);
                        assert_eq!((first[0], last[0] + last[2]), (x, x + w), "the coloured part: {what}");
                        assert!(f.pieces.iter().all(|p| p.0[1] == y && p.0[3] == h && (p.0[2] - first[2]).abs() <= 1), "equal pieces: {what}");
                        assert!(f.pieces.windows(2).all(|p| p[1].0[0] - p[0].0[0] - p[0].0[2] == artist.px(BETWEEN)), "gaps: {what}");
                        assert!(f.pieces.len() == 1 || !now.muted && now.call.is_none(), "a call and a muted microphone have all of it: {what}");
                    }
                }
                briefs.push(artist.main(Form::Brief(Thing::Timer, None), &now(false, None), None).unwrap().picture.w);
            }
            assert!(briefs.iter().all(|w| *w == briefs[0] && *w < artist.px(90.0)), "only the words make the piece over windows wider: {briefs:?}");
        }
    }

    #[test]
    fn nothing_comes_near_the_edge_or_the_round_corners() {
        use crate::{draw::distance, now::{Music, News::*, Uses}, pictures::full};
        let long = || "Quarterly planning with the whole Lisbon team".to_string();
        let call = |c: Call| Now { call: Some(Call { app: "Google Meet".into(), since: 1, window: 1, ..c }), ..full() };
        let all = |mut now: Now| {
            (now.week, now.team, now.own) = (Some((8, u64::MAX)), Some(crate::claude::made_up(now.time)), crate::own::invented(6));
            now
        };
        let few = |now: Now| Now { music: now.music.map(|m| Music { length: 0, can: [false, true, false], ..m }), timer: now.timer.map(|t| Timer { end: 1, ..t }), ..now };
        let (camera, microphone) = (Some("Camera".to_string()), Some("Camera".to_string()));
        let wait = |many: usize, number| Now { messages: (0..many).map(|i| crate::now::Waiting { id: i.to_string(), name: long(), icon: None, number }).collect(), ..full() };
        let came = |place: &str, from: &str| Message(crate::now::Arrived { id: "0".into(), place: place.into(), from: from.into() });
        let busy = |muted| Now { muted, agents: crate::claude::invented(crate::pictures::TIME, 12, 27, 10), back: Some(crate::now::Back { window: 1, owner: [1; 2], title: long(), since: 0 }), ..full() };
        let states = [busy(false), busy(true), Now { under: true, ..busy(false) }, Now { under: true, ..busy(true) }, wait(1, 3), wait(3, 400), wait(9, 400), Now { news: Some(came("#harbour", "Mina")), ..wait(1, 1) }, Now { news: Some(came(&long(), "Mina")), ..wait(1, 1) }, full(), all(full()), Now { team: None, ..all(full()) }, few(full()), Now::default(), Now { muted: true, ..full() }, call(Call { blind: true, ..Call::default() }), call(Call { quiet: Some(true), ..Call::default() }), Now { uses: Uses { camera, microphone }, ..full() }];
        let things = [Thing::Call, Thing::Meeting, Thing::Timer, Thing::Needs, Thing::Back, Thing::Music, Thing::Privacy, Thing::Messages];
        let mut forms: Vec<(Form, std::sync::Arc<Now>)> = vec![];
        for now in states.map(std::sync::Arc::new) {
            forms.extend(things.iter().flat_map(|t| [Form::Small(*t, None), Form::Large(*t), Form::Brief(*t, None), Form::Small(Thing::Needs, Some(*t))]).chain([Form::Tools, Form::Chart]).map(|f| (f, now.clone())));
        }
        for news in [Low(4), TimeUp, Own(long(), "Not found. Was it moved or deleted?", true), came("#harbour", "Mina"), came(&long(), "Maximiliana"), Version("1.3.0".into()), Version("999.999.999".into())] {
            forms.push((Form::News, Now { news: Some(news.clone()), ..wait(1, 1) }.into()));
            forms.push((Form::News, Now { news: Some(news), under: true, ..wait(1, 1) }.into()));
        }
        // Each size on a thread of its own, because this is the slowest of the small tests.
        let look = &|scale: f32| {
            let mut wrong = vec![];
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
                    for area in f.buttons.iter().map(|b| b.area).filter(|a| (a[1], a[3]) != (0, h)) {
                        // The ends of a button are round. One as high as the pill is not seen.
                        let area = area.map(|v| v as f32);
                        seen.round_box(area, area[2].min(area[3]) / 2.0, 0xffff_ffff);
                    }
                    // A call, a timer and a piece over a title bar are only 22 high: its words have less above and below.
                    let (edge, high) = (6.0 * scale - 1.0, if matches!(form, Form::Brief(..) | Form::Small(Thing::Call | Thing::Timer, _)) { 2.0 } else { 6.0 } * scale - 1.0);
                    let round = (h as f32 / 2.0).min(look::SMALL * scale);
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
            wrong
        };
        let mut wrong: Vec<String> = std::thread::scope(|s| [1.0, 1.5, 2.0].map(|scale| s.spawn(move || look(scale))).into_iter().flat_map(|t| t.join().unwrap()).collect());
        wrong.sort();
        wrong.dedup();
        assert!(wrong.is_empty(), "closer to the edge than 6:\n{}", wrong.join("\n"));
    }

    #[test]
    fn an_opened_card_is_small_and_every_sign_in_it_has_a_name() {
        use crate::now::{Meeting, Music, Uses};
        let long = "Quarterly planning with the whole Lisbon team, second part";
        let call = |since, quiet, lost, window| Some(Call { app: long.into(), since, quiet, lost, window, ..Call::default() });
        let base = || Now {
            time: 100_000_000,
            call: call(10_000, Some(true), true, 1),
            meetings: vec![Meeting { title: long.into(), start: 100_000_000 + 10 * 60_000, join: Some("https://example.com".into()), ..Meeting::default() }],
            timer: Some(Timer { end: 190_000_000, paused: None, whole: 90_000_000, told: false }),
            music: Some(Music { title: long.into(), artist: long.into(), length: 60_000, can: [true; 3], ..Music::default() }),
            uses: Uses { camera: Some(long.into()), microphone: Some(long.into()) },
            ..Now::default()
        };
        let apart = |a: [i32; 4], b: [i32; 4]| a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let artist = Artist::new(scale).unwrap();
            for now in [base(), Now { call: call(99_990_000, None, false, 0), timer: Some(Timer { end: 1, paused: None, whole: 60_000, told: true }), music: Some(Music { title: long.into(), artist: long.into(), can: [false, true, false], ..Music::default() }), ..base() }] {
                for thing in [Thing::Call, Thing::Meeting, Thing::Timer, Thing::Music, Thing::Privacy] {
                    let f = artist.main(Form::Large(thing), &now, None).unwrap();
                    let (w, h) = (f.picture.w, f.picture.h);
                    let (most, high) = if thing == Thing::Music && now.music.as_ref().unwrap().length > 0 { (WIDE, TWO) } else { (TOOLS, ROW) };
                    assert!(w <= artist.px(most) + 1 && h == artist.px(high), "{thing:?} {w} x {h} at {scale}");
                    assert!(!f.says.is_empty() && f.buttons.iter().all(|b| !b.name.is_empty() && b.area[0] >= 0 && b.area[0] + b.area[2] <= w && b.area[1] + b.area[3] <= h), "{thing:?}");
                    assert!(f.buttons.iter().enumerate().all(|(i, a)| f.buttons[i + 1..].iter().all(|b| apart(a.area, b.area))), "no button lies on another: {thing:?}");
                }
            }
        }
    }

    #[test]
    fn a_name_is_only_cut_when_its_piece_is_as_wide_as_the_tools() {
        use crate::pictures::full;
        let long = "A very long name of a chat that goes on and on and on, and then some more";
        for scale in [1.0, 1.25, 1.5] {
            let artist = Artist::new(scale).unwrap();
            let wide = |under, muted, name: &str, thing| {
                let mut now = Now { under, muted, agents: crate::claude::invented(1, 0, 0, 1), back: Some(crate::now::Back { window: 1, owner: [1; 2], title: name.into(), since: 0 }), ..full() };
                (now.agents[0].title, now.agents[0].name) = (name.into(), name.into());
                now.meetings[0].title = name.into();
                artist.main(Form::Large(thing), &now, None).unwrap().picture.w as f32 / scale
            };
            for thing in [Thing::Needs, Thing::Back, Thing::Meeting] {
                for muted in [false, true] {
                    let most = wide(true, muted, long, thing);
                    // The place of its project is kept free, and a word ends with a whole letter.
                    assert!((320.0..=361.0).contains(&most), "{thing:?} {muted} {most}");
                    assert!(wide(false, muted, long, thing) <= most);
                }
                assert!(wide(false, false, "Customer portal", thing) <= wide(true, false, "Customer portal", thing), "it slips away from the mouse: {thing:?}");
                let (short, whole) = (wide(true, false, "Design review", thing), wide(true, false, "Design review, part 2", thing));
                assert!(short + 30.0 < whole && whole < 359.0, "nothing of it is cut: {thing:?} {short} {whole}");
            }
        }
    }

    #[test]
    fn every_piece_has_one_cross_at_the_right_while_the_mouse_lies_on_it() {
        use crate::{now::News, pictures::full};
        let back = crate::now::Back { window: 1, owner: [1; 2], title: "Letter".into(), since: 0 };
        let waiting = crate::now::Waiting { id: "0".into(), name: "Mina".into(), icon: None, number: 1 };
        let now = |under, news| Now { under, news, agents: crate::claude::invented(1, 0, 0, 1), back: Some(back.clone()), messages: vec![waiting.clone()], ..full() };
        let crosses = |form, now: &Now, scale| {
            let f = Artist::new(scale).unwrap().main(form, now, None).unwrap();
            let all: Vec<Act> = f.buttons.iter().filter(|b| matches!(b.act, Act::Hide | Act::Close | Act::End | Act::Clear)).map(|b| b.act).collect();
            let at = f.buttons.iter().position(|b| b.area[0] + b.area[2] > f.picture.w - f.picture.h / 2 && b.area[1] <= 14 * scale as i32 + 14);
            (all, at.map(|i| f.buttons[i].act))
        };
        use {Form::*, Thing::*};
        let opened = [(Large(Call), Act::Hide), (Large(Meeting), Act::Hide), (Large(Privacy), Act::Hide), (Large(Music), Act::Hide), (Large(Timer), Act::End), (Large(Messages), Act::Clear)];
        for scale in [1.0, 1.5] {
            for (form, act) in opened.into_iter().chain([(Small(Needs, None), Act::Hide), (Small(Back, None), Act::Hide)]) {
                assert_eq!(crosses(form, &now(true, None), scale), (vec![act], Some(act)), "{form:?} at {scale}");
            }
            for news in [News::Low(4), News::Own("Build".into(), "Started", false), News::Version("1.3.0".into())] {
                assert_eq!(crosses(Form::News, &now(true, Some(news)), scale), (vec![Act::Close], Some(Act::Close)));
            }
            for thing in [Needs, Back] {
                assert!(crosses(Small(thing, None), &now(false, None), scale).0.is_empty(), "nothing at rest: {thing:?}");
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
        assert_eq!(first(Some(true), false, false, 0), Some((Act::Hide, "Hide. The call goes on".into())), "no window is known: a sign and only the cross");
    }
}
