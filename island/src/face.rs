//! How everything looks: each thing as a small pill, as a large one, and tiny. All sizes are for a screen at 100 %.
use crate::{
    draw::*,
    now::{Now, Timer},
    show::{Form, Thing},
};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::{GetTimeFormatEx, TIME_NOSECONDS},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

/// The height of a pill, and of the tiny piece.
pub const SMALL: f32 = 36.0;
pub const TINY: f32 = 8.0;
/// The coloured line in the tiny piece, 44 px wide.
const LINE: [f32; 4] = [8.0, 2.0, 28.0, 3.0];
const HALF: [f32; 4] = [8.0, 2.0, 13.0, 3.0];
/// The width and the corners of a large one.
const WIDE: f32 = 360.0;
pub const ROUND: f32 = 34.0;

const BLACK: u32 = 0xff00_0000;
/// The ground of a button, and of a line that is not full.
const PLATE: u32 = 0x29ff_ffff;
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
}

impl Artist {
    pub fn new(scale: f32) -> windows::core::Result<Artist> {
        Ok(Artist { pen: Pen::new()?, scale })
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
                let (colour, says) = match (now.muted, now.waiting) {
                    (true, _) => (RED, "Island, microphone off"),
                    (_, true) => (ORANGE, "Island, Claude needs you"),
                    _ => (BLUE, "Island"),
                };
                f.says = says.into();
                let line = self.area(LINE);
                f.picture.round_box(line, line[3] / 2.0, colour);
                (f, says.into())
            }
            Form::Tools => (self.tools(now, press), "tools".into()),
            Form::Clock => (self.clock_face(now), "clock".into()),
            Form::Tiny(thing) => (self.tiny(thing, now), about(thing, now)),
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
        f.badge = Some((self.badge(thing, now, 24.0), [self.px(6.0); 2]));
        f.says = self.says(thing, now);
        f.what = about(thing, now);
        f
    }

    /// The round sign of a thing: 24 in a pill, more in a large one.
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
                p.ring(all, wide, 1.0, 0x4dff_9f0a);
                p.ring(all, wide, part, ORANGE);
            }
            Thing::Copying => {
                p.ring(all, wide, 1.0, PLATE);
                p.ring(all, wide, now.copying.as_ref().map_or(0.0, |c| c.percent as f32 / 100.0), BLUE);
            }
            Thing::Meeting => {
                // A page of a calendar with the day on it.
                p.round_box(all, s as f32 * 0.26, WHITE);
                let top = s as f32 * 0.3;
                p.fill([0.0, 0.0, s as f32, top], RED, |x, y| distance(x, y, all, s as f32 * 0.26).max(y - top));
                let day = now.meeting().map_or(0, |m| local(m.start).wDay);
                let day = self.pen.words(&day.to_string(), size * 0.54 * self.scale, 600, s * 2);
                day.draw(&mut p, (s - day.w) / 2, (s as f32 * 0.65).round() as i32, 0xff1c_1c1e);
            }
            Thing::Music => {
                let corners = s as f32 * 0.26;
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
                format!("Call in {}, {}{}", c.app, clock(time.saturating_sub(c.since) / 1000), if c.muted { ". Microphone off for all apps" } else { "" })
            }),
            Thing::Meeting => now.meeting().map(|m| format!("{}, {}", m.title, until(m.start, time))),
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
            Thing::Meeting => WHITE,
            Thing::Timer => ORANGE,
            // Not blue as in its pill: that is the line at rest.
            Thing::Copying => PURPLE,
            Thing::Music => now.music.as_ref().map_or(WHITE, |m| m.colour()),
            Thing::Privacy => if now.uses.camera.is_some() { GREEN } else { ORANGE },
        };
        // A microphone that is off and a question that waits stay in sight, as on the line.
        let sign = if now.muted { Some(RED) } else { now.waiting.then_some(ORANGE) };
        // In a call both are seen: one half says the call, the other half the sign.
        let half = sign.filter(|_| thing == Thing::Call);
        let colour = if half.is_some() { colour } else { sign.unwrap_or(colour) };
        let mut line = self.area(match half {
            Some(_) => HALF,
            None if thing == Thing::Privacy => [20.0, 1.5, 4.0, 4.0],
            None => LINE,
        });
        if part < 1.0 {
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * part).max(line[3]);
        }
        f.picture.round_box(line, line[3] / 2.0, colour);
        if let Some(sign) = half {
            line[0] = self.px(HALF[0] + LINE[2] - HALF[2]) as f32;
            f.picture.round_box(line, line[3] / 2.0, sign);
        }
        f.says = self.says(thing, now);
        if now.muted {
            f.says += ", microphone off";
        } else if now.waiting {
            f.says += ", Claude needs you";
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
        f.badge = badge.map(|b| (b, [self.px(6.0); 2]));
        f
    }

    fn small(&self, thing: Thing, now: &Now) -> Face {
        let badge = Some(self.badge(thing, now, 24.0));
        let time = now.time;
        let mut f = match thing {
            Thing::Call => {
                let call = now.call.as_ref();
                let time = clock(call.map_or(0, |c| time.saturating_sub(c.since)) / 1000);
                let mut f = self.line(badge, &[(&time, GREEN, 90.0)]);
                if call.is_some_and(|c| c.muted) {
                    self.mic_off(&mut f);
                }
                f
            }
            Thing::Meeting => {
                let (title, start) = now.meeting().map_or(("", 0), |m| (&m.title, m.start));
                self.line(badge, &[(title, WHITE, 180.0), (&until(start, time), GREY, 80.0)])
            }
            Thing::Timer => {
                let text = now.timer.as_ref().map_or(String::new(), |t| if t.left(time) == 0 { "Time is up".into() } else { left(t, time) });
                self.line(badge, &[(&text, ORANGE, 90.0)])
            }
            Thing::Copying => self.line(badge, &[(&format!("{}%", now.copying.as_ref().map_or(0, |c| c.percent)), WHITE, 60.0)]),
            Thing::Music => {
                let mut f = self.line(badge, &[(&time_of_day(time), WHITE, 90.0)]);
                if now.muted {
                    self.mic_off(&mut f);
                }
                let wide = f.picture.w as f32 / self.scale + 34.0;
                f.picture = f.picture.wider(self.px(wide));
                f.bars = self.bars(now, wide - 14.0, SMALL / 2.0, 14.0);
                f
            }
            Thing::Privacy => {
                let mut f = self.line(badge, &[(&time_of_day(time), WHITE, 90.0)]);
                if now.muted {
                    self.mic_off(&mut f);
                }
                f
            }
        };
        // A muted microphone stays in sight on every pill.
        if now.muted && !matches!(thing, Thing::Call | Thing::Music | Thing::Privacy) {
            self.mic_off(&mut f);
        }
        f.says = self.says(thing, now);
        if matches!(thing, Thing::Music | Thing::Privacy) {
            f.says += &format!(", {}", time_of_day(time));
        }
        if now.muted && thing != Thing::Call {
            f.says += ", microphone off";
        }
        f
    }

    /// The crossed microphone at the right end of a pill.
    fn mic_off(&self, f: &mut Face) {
        let (sign, x) = (self.pen.sign("\u{f781}", self.px(16.0) as f32), f.picture.w - self.px(6.0));
        f.picture = f.picture.wider(x + sign.w + self.px(10.0));
        sign.draw(&mut f.picture, x, self.px(SMALL / 2.0), ORANGE);
    }

    /// The time and one number, four tools, and Claude's week.
    fn tools(&self, now: &Now, press: Press) -> Face {
        let week = now.week.filter(|w| now.time < w.1.saturating_mul(1000)).map(|w| w.0);
        let mut f = self.blank(376.0, if week.is_some() { 164.0 } else { 134.0 });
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
        let join = call.map(|c| format!("Open {}", c.app)).or(now.coming().map(|m| format!("Join {}", time_of_day(m.start))));
        let ink = if join.is_some() { WHITE } else { GREY };
        let text = join.as_deref().unwrap_or("No meeting");
        self.button(&mut f, at(3), Some(("\u{e714}", 16.0)), text, [PLATE, ink], if call.is_some() { Act::App } else { Act::Join }, text, press);
        if join.is_none() {
            f.buttons.pop();
        }

        if let Some(week) = week {
            let y = self.px(141.0);
            self.words("Claude, this week", 13.0, 400, 140.0).draw(&mut f.picture, self.px(18.0), y, GREY);
            let mut line = self.area([140.0, 138.0, 172.0, 6.0]);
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
        let words = [(text, colour, 160.0), (project, GREY, 110.0)];
        let mut f = self.line(Some(Picture::default()), &words[..if project.is_empty() { 1 } else { 2 }]);
        f.badge = None;
        // The cross, round, in the right end of the pill.
        let wide = f.picture.w as f32 / self.scale;
        f.picture = f.picture.wider(f.picture.w + self.px(20.0));
        self.button(&mut f, [wide - 4.0, 6.0, 24.0, 24.0], Some(("\u{e711}", 10.0)), "", [PLATE, GREY], Act::Close, "Close", press);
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
            Finished(project) => (self.claude("\u{e73e}", "Claude finished", project, WHITE, GREEN, press), format!("Claude finished {project}")),
            Asks(project) => (self.claude("\u{e897}", "Claude needs you", project, ORANGE, ORANGE, press), format!("Claude needs you {project}")),
        };
        f.says = says;
        Some(f)
    }

    /// The badge, a title and a second line, as every large one but the music begins.
    #[allow(clippy::too_many_arguments)]
    fn head(&self, thing: Thing, now: &Now, h: f32, title: &str, second: &str, colour: u32, most: f32) -> Face {
        let mut f = self.blank(WIDE, h);
        f.badge = Some((self.badge(thing, now, 44.0), [self.px(18.0); 2]));
        self.words(title, 15.0, 600, most).draw(&mut f.picture, self.px(75.0), self.px(31.0), WHITE);
        self.words(second, 13.0, 400, most).draw(&mut f.picture, self.px(75.0), self.px(51.0), colour);
        f.says = self.says(thing, now);
        f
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
        let sign = sign.map(|(sign, size)| self.sign(sign, size));
        let words = (!text.is_empty()).then(|| self.words(text, 13.0, 600, WIDE));
        let gap = if sign.is_some() && words.is_some() { self.px(7.0) } else { 0 };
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
            Thing::Call => {
                let call = now.call.as_ref()?;
                let mut second = clock(time.saturating_sub(call.since) / 1000);
                if call.muted {
                    second += "  Microphone off for all apps";
                }
                let mut f = self.head(thing, now, 134.0, &call.app, &second, if call.muted { ORANGE } else { GREEN }, 266.0);
                let (sign, text, look) = if call.muted { ("\u{f781}", "Unmute", [WHITE, BLACK]) } else { ("\u{ec71}", "Mute for all apps", plain) };
                let wide = if call.window != 0 { 157.0 } else { 324.0 };
                self.button(&mut f, [18.0, 80.0, wide, 36.0], Some((sign, 16.0)), text, look, Act::Mute, &format!("{text}, microphone"), press);
                if call.window != 0 {
                    let text = format!("Open {}", call.app);
                    let short = if self.words(&text, 13.0, 600, WIDE).w > self.px(135.0) { "Open app" } else { &text };
                    self.button(&mut f, [185.0, 80.0, 157.0, 36.0], None, short, plain, Act::App, &text, press);
                }
                f
            }
            Thing::Meeting => {
                let m = now.meeting()?;
                let end = if m.end > m.start { format!(" to {}", time_of_day(m.end)) } else { String::new() };
                let second = format!("{}{end}, {}", time_of_day(m.start), until(m.start, time));
                let most = if m.join.is_some() { 188.0 } else { 266.0 };
                let mut f = self.head(thing, now, 80.0, &m.title, &second, GREY, most);
                if m.join.is_some() {
                    self.button(&mut f, [272.0, 22.0, 68.0, 36.0], None, "Join", [GREEN, BLACK], Act::Join, "Join the meeting", press);
                }
                f
            }
            Thing::Timer => {
                let t = now.timer.as_ref()?;
                let mut f = self.blank(WIDE, 80.0);
                let up = t.left(time) == 0;
                // At the end no button takes another place, so a second click never hits a wrong one.
                if up {
                    f.badge = Some((self.badge(thing, now, 44.0), [self.px(18.0); 2]));
                    let bell = self.sign("\u{ea8f}", 18.0);
                    bell.draw(&mut f.picture, self.px(40.0) - bell.w / 2, self.px(40.0), ORANGE);
                } else {
                    let (sign, name) = if t.paused.is_some() { ("\u{f5b0}", "Go on") } else { ("\u{f8ae}", "Pause") };
                    self.button(&mut f, [18.0, 18.0, 44.0, 44.0], Some((sign, 18.0)), "", tinted(ORANGE), Act::Pause, name, press);
                }
                self.button(&mut f, [72.0, 18.0, 44.0, 44.0], None, "", tinted(RED), Act::End, "End the timer", press);
                f.picture.cross(self.area([87.0, 33.0, 14.0, 14.0]), 2.5 * self.scale, RED);
                self.button(&mut f, [126.0, 22.0, 68.0, 36.0], None, "+1 min", plain, Act::More, "Add 1 minute", press);
                let (text, size) = if up { ("Time is up".into(), 22.0) } else { (left(t, time), 34.0) };
                let words = self.words(&text, size, 600, 150.0);
                words.draw(&mut f.picture, self.px(338.0) - words.w, self.px(40.0), if t.paused.is_some() { GREY } else { ORANGE });
                f.says = self.says(thing, now);
                f
            }
            Thing::Copying => {
                let c = now.copying.as_ref()?;
                let what = if c.what.is_empty() { "Copying files" } else { &c.what };
                let mut f = self.head(thing, now, 80.0, what, &c.left, GREY, 188.0);
                let percent = self.words(&format!("{}%", c.percent), 11.0, 600, 44.0);
                percent.draw(&mut f.picture, self.px(40.0) - percent.w / 2, self.px(40.0), WHITE);
                self.button(&mut f, [272.0, 22.0, 68.0, 36.0], None, "Show", plain, Act::Window, "Show the window of this copy", press);
                f
            }
            Thing::Privacy => {
                let app = [&now.uses.camera, &now.uses.microphone].into_iter().flatten().next()?;
                self.head(thing, now, 80.0, &self.in_use(now), app, GREY, 266.0)
            }
        })
    }

    /// Picture and title lead to what plays, the buttons stand beside them.
    fn music(&self, now: &Now, press: Press) -> Option<Face> {
        let m = now.music.as_ref()?;
        let known = m.length > 0;
        let mut f = self.blank(WIDE, if known { 98.0 } else { 72.0 });
        let play = if m.playing { ("\u{f8ae}", "Pause") } else { ("\u{f5b0}", "Play") };
        let mut x = 318.0;
        self.button(&mut f, [x, 20.0, 32.0, 32.0], Some(("\u{e712}", 16.0)), "", [0, GREY], Act::Tools, "More", press);
        let all = [("\u{f8ac}", 16.0, Act::Back, "Previous"), (play.0, 20.0, Act::Play, play.1), ("\u{f8ad}", 16.0, Act::Next, "Next")];
        for ((sign, size, act, name), can) in all.into_iter().zip(m.can).rev() {
            if can {
                x -= 32.0;
                self.button(&mut f, [x, 20.0, 32.0, 32.0], Some((sign, size)), "", [0, WHITE], act, name, press);
            }
        }
        self.button(&mut f, [8.0, 8.0, x - 12.0, 56.0], None, "", [0, WHITE], Act::Go, &format!("Go to {}", m.title), press);
        f.badge = Some((self.badge(Thing::Music, now, 44.0), [self.px(14.0); 2]));
        let (most, two) = (x - 78.0, !m.artist.trim().is_empty());
        self.words(&m.title, 14.0, 600, most).draw(&mut f.picture, self.px(70.0), self.px(if two { 27.0 } else { 36.0 }), WHITE);
        if two {
            self.words(&m.artist, 12.0, 400, most).draw(&mut f.picture, self.px(70.0), self.px(46.0), GREY);
        }
        if known {
            let at = m.at(now.time);
            let (done, rest) = (self.words(&clock(at / 1000), 11.0, 600, 60.0), self.words(&format!("-{}", clock((m.length - at) / 1000)), 11.0, 600, 60.0));
            let middle = self.px(78.0);
            done.draw(&mut f.picture, self.px(20.0), middle, GREY);
            rest.draw(&mut f.picture, self.px(340.0) - rest.w, middle, GREY);
            let mut line = self.area([64.0, 76.0, 232.0, 4.0]);
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * at as f32 / m.length as f32).max(line[3]);
            f.picture.round_box(line, line[3] / 2.0, WHITE);
        }
        f.says = self.says(Thing::Music, now);
        Some(f)
    }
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
        assert!(off.contains(&GREEN) && off.contains(&RED), "muted in a call: both");
    }

    #[test]
    fn the_music_card_leads_to_what_plays_and_has_only_buttons_that_work() {
        let artist = Artist::new(1.0).unwrap();
        for (can, acts) in [([false, true, false], vec![Act::Tools, Act::Play, Act::Go]), ([true; 3], vec![Act::Tools, Act::Next, Act::Play, Act::Back, Act::Go])] {
            let music = crate::now::Music { title: "Episode 12".into(), length: 60_000, can, ..Default::default() };
            let f = artist.main(Form::Large(Thing::Music), &Now { music: Some(music), ..Now::default() }, None).unwrap();
            assert_eq!(f.buttons.iter().map(|b| b.act).collect::<Vec<_>>(), acts);
            let apart = |a: [i32; 4], b: [i32; 4]| a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0];
            assert!(f.buttons.iter().enumerate().all(|(i, a)| f.buttons[i + 1..].iter().all(|b| apart(a.area, b.area))), "no button lies on another");
        }
    }
}
