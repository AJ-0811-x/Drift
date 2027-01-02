//! The widgets for what runs: the music of any app, the one timer, and the battery. Music and the timer have buttons. What they do, the island does.
use super::{
    piece::{Brief, Font, Ground, Ink, Piece, Pieces, Row, Side},
    sheet::Kind,
    sign::Sign,
    size::{Size, Step},
    tile::{round, PAD},
};
use crate::look;
use crate::news::{hour, News, Power};
use drift_island::{Running, Song};
use std::sync::Arc;

/// What a button on a widget does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Back,
    Play,
    Next,
    /// The timer: pause, or go on.
    Pause,
    /// In seconds.
    Start(u32),
    End,
}

#[cfg(test)]
thread_local! { pub static PRESSED: std::cell::RefCell<Vec<Press>> = const { std::cell::RefCell::new(vec![]) } }

impl Press {
    /// False: the timer needs the island, and that is off.
    #[cfg(not(test))]
    pub fn go(self) -> bool {
        match self {
            Press::Back => crate::island::press(0),
            Press::Play => crate::island::press(1),
            Press::Next => crate::island::press(2),
            Press::Pause => crate::island::press(3),
            Press::Start(seconds) => return crate::app::timer(seconds as usize),
            Press::End => return crate::app::timer(0),
        }
        true
    }

    /// A test must never press something in the island of the person.
    #[cfg(test)]
    pub fn go(self) -> bool {
        PRESSED.with_borrow_mut(|all| all.push(self));
        true
    }
}

const BUTTON: f32 = 40.0;
/// Of a button with a word.
const HIGH: f32 = 32.0;
const GAP: f32 = 8.0;
/// In minutes. The first is the one of the small layouts.
const TIMES: [u32; 6] = [5, 10, 15, 25, 45, 60];
/// From here down the battery is low.
const LOW: u8 = 20;

/// "4:12", and from an hour on "1:04:12". The last second counts until it is over.
fn clock(ms: u64) -> String {
    let all = ms.div_ceil(1000);
    let (h, m, s) = (all / 3600, all / 60 % 60, all % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Where the song is now, and how long it is.
fn position(song: &Song, now: u64) -> u64 {
    let since = if song.playing { (now.saturating_sub(song.told) as f32 * song.rate.max(0.0)) as u64 } else { 0 };
    (song.at + since).min(song.length)
}

/// So much is left of the timer.
fn left(t: &Running, now: u64) -> u64 {
    t.paused.unwrap_or(t.end.saturating_sub(now))
}

/// Something in this widget moves by itself, so it needs the clock every second.
pub(super) fn runs(kind: Kind, news: &News) -> bool {
    match kind {
        Kind::Music => news.music.as_ref().is_some_and(|song| song.playing && song.length > 0),
        Kind::Timer => news.timer.is_some_and(|t| t.paused.is_none() && t.end + 1000 > news.tick),
        _ => false,
    }
}

/// What stands in the bar. The one of music is a button without words.
pub(super) fn pin(kind: Kind, news: &News) -> (String, Ink) {
    match (kind, news.timer, news.power) {
        (Kind::Timer, Some(t), _) => match left(&t, news.tick) {
            0 => ("0:00".into(), Ink::Zone(1)),
            ms if ms >= 3_600_000 => (format!("{} min", ms.div_ceil(60_000)), Ink::Text),
            ms => (clock(ms), Ink::Text),
        },
        (Kind::Battery, _, Some(power)) => (format!("{}%", power.percent), ink(&power)),
        _ => (String::new(), Ink::Text),
    }
}

/// The same for people, and for a screen reader.
pub(super) fn timer_says(news: &News) -> String {
    match news.timer.map(|t| (left(&t, news.tick), t.paused)) {
        None => "Timer".into(),
        Some((0, _)) => "Timer, time is up".into(),
        Some((ms, paused)) => format!("Timer{}, {} left", if paused.is_some() { " paused" } else { "" }, clock(ms)),
    }
}

pub(super) fn pieces(kind: Kind, size: Size, news: &News, p: &mut Pieces) {
    let small = matches!(size.step(), Step::Mini | Step::Low | Step::Thin | Step::Word);
    let off = news.away && kind != Kind::Battery;
    match kind {
        Kind::Music if off || news.music.is_none() => match small {
            true => p.brief(size, &brief(Sign::Music, ["Music", if off { "Island off" } else { "Nothing plays" }], "–")),
            false if off => island_off(size, Sign::Music, p),
            false => empty(size, Sign::Music, ["Nothing is", "playing"], ["Start it in any app", ""], p),
        },
        Kind::Music => music(size, news, news.music.as_ref().expect("looked"), p),
        Kind::Battery => battery(size, news, p),
        _ if off => match small {
            true => p.brief(size, &brief(Sign::Timer, ["Timer", "Island off"], "–")),
            false => island_off(size, Sign::Timer, p),
        },
        _ => timer(size, news, small, p),
    }
}

/// With its name, and a word below the number.
fn brief(sign: Sign, [title, word]: [&str; 2], number: &str) -> Brief {
    Brief {
        sign,
        title: vec![title.into()],
        rows: vec![Row { names: vec![title.into()], number: number.into(), tail: "", ink: if number == "–" { Ink::Soft } else { Ink::Text } }],
        word: (Ink::Soft, vec![word.into()]),
        low: [(Font::Strong, Ink::Text, title.into()), (Font::Plain, Ink::Soft, word.into())],
        mark: false,
        side: Side::None,
        foot: (Ink::Soft, word.into()),
    }
}

fn empty(size: Size, sign: Sign, text: [&str; 2], about: [&str; 2], p: &mut Pieces) {
    p.0.push(Piece::Sign { sign, name: String::new(), at: [PAD; 2], ink: Ink::Soft });
    p.nothing(size, text, about);
}

fn island_off(size: Size, sign: Sign, p: &mut Pieces) {
    empty(size, sign, ["The island", "is off"], ["Turn it on in", "the settings"], p);
}

/// Buttons side by side, as many as the app offers and the room has, with play in the middle of them.
fn buttons(p: &mut Pieces, song: &Song, [x, y, w]: [f32; 3], ground: Ground) {
    let play = (Press::Play, if song.playing { Sign::Pause } else { Sign::Play }, if song.playing { "Pause" } else { "Play" });
    let all = [(Press::Back, Sign::Back, "Back"), play, (Press::Next, Sign::Next, "Next")];
    let least = match w {
        w if w >= 3.0 * BUTTON + 2.0 * GAP => 0,
        w if w >= 2.0 * BUTTON => 1,
        _ => 2,
    };
    let shown: Vec<_> = all.into_iter().zip(song.can).enumerate().filter(|(n, (_, can))| *can && (*n == 1 || *n >= least && least < 2)).map(|(_, (one, _))| one).collect();
    // Two of them stand close together where there is no room for more.
    let gap = if shown.len() == 2 { (w - 2.0 * BUTTON).clamp(0.0, GAP) } else { GAP };
    let wide = shown.len() as f32 * (BUTTON + gap) - gap;
    for (n, (press, sign, name)) in shown.into_iter().enumerate() {
        let at = [x + (w - wide) / 2.0 + n as f32 * (BUTTON + gap), y, BUTTON, BUTTON];
        p.0.push(Piece::Button { sign: Some(sign), name: name.into(), at, press, ground: if press == Press::Play { ground } else { Ground::None } });
    }
}

fn music(size: Size, news: &News, song: &Arc<Song>, p: &mut Pieces) {
    let [w, h] = size.points();
    let cover = |p: &mut Pieces, at: [f32; 4], round: f32, name: String| p.0.push(Piece::Cover { at, round, song: song.clone(), name });
    let words = |p: &mut Pieces, at: [f32; 3]| {
        p.left(Font::Strong, Ink::Text, &song.title, at);
        p.left(Font::Plain, Ink::Soft, &song.artist, [at[0], at[1] + look::TEXT[1], at[2]]);
    };
    let now = position(song, news.tick);
    let bar = |p: &mut Pieces, at: [f32; 4]| {
        if song.length > 0 {
            p.0.push(Piece::Bar { at, full: (now * 100 / song.length) as u8, ink: Ink::Text, over: None });
        }
    };
    let named = || [&song.title, &song.artist].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ");
    match size.step() {
        Step::Mini | Step::Word => {
            cover(p, [0.0, 0.0, w, h], round(size), named());
            buttons(p, song, [(w - BUTTON) / 2.0, (h - BUTTON) / 2.0, BUTTON], Ground::Dark);
        }
        Step::Low => {
            let side = (h - 24.0).min(w * 0.35);
            let (x, middle) = (12.0 + side + 12.0, h / 2.0);
            cover(p, [12.0, middle - side / 2.0, side, side], 10.0, String::new());
            let next = song.can[2] && w - 12.0 - x - 2.0 * BUTTON - 2.0 * GAP >= 72.0;
            let wide = if next { 2.0 * BUTTON + GAP } else { BUTTON };
            let only = Song { can: [false, song.can[1], next], ..(**song).clone() };
            buttons(p, &only, [w - 12.0 - wide, middle - BUTTON / 2.0, wide], Ground::None);
            words(p, [x, middle - 20.0, w - 12.0 - wide - GAP - x]);
        }
        Step::Small | Step::List if h < 240.0 => {
            cover(p, [PAD, PAD, 44.0, 44.0], 10.0, String::new());
            let only = Song { can: [false, song.can[1], song.can[2]], ..(**song).clone() };
            let wide = 2.0 * BUTTON;
            buttons(p, &only, [w - PAD - wide, 18.0, wide], Ground::None);
            words(p, [PAD, 76.0, w - 2.0 * PAD]);
            bar(p, [PAD, h - 22.0, w - 2.0 * PAD, 6.0]);
        }
        Step::Medium => {
            let side = (h - 2.0 * PAD).min(w * 0.45);
            let (x, right) = (PAD + side + PAD, w - PAD);
            cover(p, [PAD, PAD, side, side], 14.0, String::new());
            words(p, [x, PAD, right - x]);
            bar(p, [x, 66.0, right - x, 6.0]);
            if song.length > 0 {
                p.line([x, 74.0], right, (Font::Tiny, Ink::Soft, &clock(now / 1000 * 1000)), (Font::Tiny, Ink::Soft, &clock(song.length / 1000 * 1000)));
            }
            buttons(p, song, [x, h - PAD - BUTTON, right - x], Ground::Full);
        }
        _ => {
            let pad = if w < 96.0 { 8.0 } else if w < 156.0 { 12.0 } else { PAD };
            let room = w - 2.0 * pad;
            let (text, line) = (w >= 112.0, w >= 156.0 && song.length > 0);
            let below = BUTTON + GAP + if text { 48.0 } else { 0.0 } + if line { 18.0 } else { 0.0 };
            let side = room.min(h - 2.0 * pad - below);
            cover(p, [(w - side) / 2.0, pad, side, side], 14.0, String::new());
            if text {
                words(p, [pad, pad + side + GAP, room]);
            }
            if line {
                bar(p, [pad, h - pad - BUTTON - 16.0, room, 6.0]);
            }
            buttons(p, song, [pad, h - pad - BUTTON, room], Ground::None);
        }
    }
}

/// "5 minutes", or "1:30" when it is not on the minute.
fn long(ms: u64, unit: [&str; 2]) -> String {
    match ms.div_ceil(1000) {
        60 => format!("1 {}", unit[0]),
        s if s % 60 == 0 => format!("{} {}", s / 60, unit[1]),
        _ => clock(ms),
    }
}

fn word(p: &mut Pieces, name: &str, at: [f32; 4], press: Press, ground: Ground) {
    p.0.push(Piece::Button { sign: None, name: name.into(), at, press, ground });
}

fn timer(size: Size, news: &News, small: bool, p: &mut Pieces) {
    let [w, h] = size.points();
    let told = news.timer.map(|t| (t, left(&t, news.tick)));
    if small {
        let (brief, press) = match told {
            None => {
                let mut b = brief(Sign::Timer, ["Timer", "Click to start"], &format!("{} min", TIMES[0]));
                b.rows[0].names = vec!["Start".into()];
                (b, Press::Start(TIMES[0] * 60))
            }
            Some((_, 0)) => {
                let mut b = brief(Sign::Timer, ["Time is up", "Click to end"], "0:00");
                b.rows[0].names = vec!["Time is up".into(), "Time up".into()];
                b.rows[0].ink = Ink::Zone(1);
                (b, Press::End)
            }
            Some((t, ms)) => {
                let state = if t.paused.is_some() { "Paused".into() } else { format!("of {}", long(t.whole, ["min"; 2])) };
                let mut b = brief(Sign::Timer, ["Timer", &state], &clock(ms));
                b.side = Side::Bar(share(ms, t.whole), Ink::Zone(0), String::new());
                b.rows[0].tail = if t.paused.is_some() && size.step() == Step::Mini { "paused" } else { "left" };
                (b, Press::Pause)
            }
        };
        p.brief(size, &brief);
        return word(p, "", [0.0, 0.0, w, h], press, Ground::None);
    }
    let (room, wide) = (w - 2.0 * PAD, matches!(size.step(), Step::Medium | Step::Large));
    let title = [PAD, PAD, room];
    let Some((t, ms)) = told else {
        p.left(Font::Strong, Ink::Text, "Timer", title);
        let columns = if w >= 250.0 { 3 } else { 2 };
        let rows = if columns == 3 || h < 222.0 { 2 } else { 3 };
        let [x, y] = [(room - GAP * (columns as f32 - 1.0)) / columns as f32, ((h - PAD - 40.0 - GAP * (rows as f32 - 1.0)) / rows as f32).min(64.0)];
        for (n, minutes) in TIMES.into_iter().take(columns * rows).enumerate() {
            let at = [PAD + (n % columns) as f32 * (x + GAP), 40.0 + (n / columns) as f32 * (y + GAP), x, y];
            word(p, &format!("{minutes} min"), at, Press::Start(minutes * 60), Ground::Soft);
        }
        return;
    };
    // A low card has no line between the number and the buttons: its title says what is not as always.
    let low = !wide && h < 168.0;
    let (name, colour) = match (ms, t.paused) {
        (0, _) if low => ("Time is up", Ink::Zone(1)),
        (_, Some(_)) if low => ("Paused", Ink::Text),
        _ => ("Timer", Ink::Text),
    };
    p.left(Font::Strong, colour, name, title);
    let number = if ms == 0 { clock(ms) } else { format!("{} left", clock(ms)) };
    let most = if wide { room * 0.64 } else { room + 2.0 };
    let font = Font::big(&number, most);
    let y = 36.0 + (look::NUMBER[1] - font.size()[1]) / 2.0;
    p.left(font, if ms == 0 { Ink::Zone(1) } else { Ink::Text }, number, [PAD - 2.0, y, most]);
    let (font, ink, state) = match (ms, t.paused) {
        (0, _) => (Font::Strong, Ink::Zone(1), "Time is up".to_string()),
        (_, Some(_)) => (Font::Plain, Ink::Soft, "Paused".into()),
        _ => (Font::Plain, Ink::Soft, format!("of {}", long(t.whole, ["minute", "minutes"]))),
    };
    if wide {
        let ends = ms > 0 && t.paused.is_none();
        p.text((font, ink, &state), [w - PAD, if ends { 42.0 } else { 52.0 }, room * 0.36], true);
        if ends {
            p.text((Font::Plain, Ink::Soft, &format!("Ends at {}", hour(t.end, news.long))), [w - PAD, 62.0, room * 0.36], true);
        }
        p.0.push(Piece::Bar { at: [PAD, h - 66.0, room, 6.0], full: share(ms, t.whole), ink: Ink::Zone(0), over: None });
    } else if !low {
        p.left(font, ink, state, [PAD, 88.0, room]);
    }
    let half = if wide { 96.0 } else { (room - GAP) / 2.0 };
    let all = match (ms, t.paused) {
        (0, _) => [("Again", Press::Start((t.whole / 1000) as u32)), ("Done", Press::End)],
        (_, Some(_)) => [("Go on", Press::Pause), ("End", Press::End)],
        _ => [("Pause", Press::Pause), ("End", Press::End)],
    };
    for (n, (name, press)) in all.into_iter().enumerate() {
        word(p, name, [PAD + n as f32 * (half + GAP), h - PAD - HIGH, half, HIGH], press, if n == 0 { Ground::Full } else { Ground::Soft });
    }
}

/// How much is left, in percent.
fn share(ms: u64, whole: u64) -> u8 {
    (ms * 100).div_ceil(whole.max(1)).min(100) as u8
}

fn ink(power: &Power) -> Ink {
    if power.percent <= LOW && !power.plugged { Ink::Zone(2) } else { Ink::Text }
}

/// What the number of the battery means.
pub(super) fn meant(power: &Power) -> &'static str {
    if power.plugged { "full" } else { "left" }
}

/// "3 h" or "25 min".
fn lasts(minutes: u32) -> String {
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h", minutes / 60) }
}

fn battery(size: Size, news: &News, p: &mut Pieces) {
    let small = matches!(size.step(), Step::Mini | Step::Low | Step::Thin | Step::Word);
    let [w, h] = size.points();
    let Some(power) = news.power else {
        return match small {
            true => p.brief(size, &brief(Sign::Battery, ["Battery", "No battery"], "–")),
            false => empty(size, Sign::Battery, ["No battery", ""], ["This computer", "has none"], p),
        };
    };
    let (ink, number) = (ink(&power), format!("{}%", power.percent));
    let full = if ink == Ink::Text { Ink::Zone(0) } else { ink };
    // The longest that has room is taken.
    let states: Vec<String> = match (ink, power.plugged, power.left) {
        (Ink::Zone(_), ..) => vec!["Low, plug it in".into(), "Plug it in".into()],
        (_, true, _) => vec!["Plugged in".into()],
        (_, _, Some(left)) => vec![format!("About {} left", lasts(left)), format!("{} left", lasts(left))],
        _ => vec!["Not plugged in".into(), "On battery".into()],
    };
    let about = (if ink == Ink::Text { Ink::Soft } else { ink }, states);
    if small {
        let mut b = brief(Sign::Battery, ["Battery", &about.1[0]], &number);
        (b.rows[0].ink, b.rows[0].tail) = (ink, meant(&power));
        b.side = Side::Bar(power.percent, full, String::new());
        b.foot = (about.0, about.1.last().cloned().unwrap_or_default());
        (b.low[1].1, b.word) = (about.0, about);
        return p.brief(size, &b);
    }
    let room = w - 2.0 * PAD;
    p.left(Font::Strong, Ink::Text, "Battery", [PAD, PAD, room - 24.0]);
    if power.plugged {
        p.0.push(Piece::Sign { sign: Sign::Bolt, name: String::new(), at: [w - PAD - 16.0, PAD + 1.0], ink: Ink::Soft });
    }
    let wide = matches!(size.step(), Step::Medium | Step::Large);
    let column = if wide { 128.0 } else { room };
    let number = format!("{number} {}", meant(&power));
    p.left(Font::big(&number, column + 2.0), ink, &number, [PAD - 2.0, 36.0, column + 2.0]);
    p.0.push(Piece::Bar { at: [PAD, h - 22.0, room, 6.0], full: power.percent, ink: full, over: None });
    if !wide {
        let font = if about.0 == Ink::Soft { Font::Plain } else { Font::Strong };
        let text = about.1.iter().find(|text| font.wide(text) <= room).unwrap_or(&about.1[0]);
        return p.left(font, about.0, text, [PAD, 88.0, room]);
    }
    let time = power.left.map(|left| ("Time left", format!("About {}", lasts(left))));
    let rows = [time, Some(("Charger", if power.plugged { "Plugged in" } else { "Unplugged" }.into())), Some(("Battery saver", if power.saver { "On" } else { "Off" }.into()))];
    for (n, (name, says)) in rows.into_iter().flatten().enumerate() {
        p.line([PAD + column + PAD, 42.0 + 28.0 * n as f32], w - PAD, (Font::Plain, Ink::Soft, name), (Font::Plain, Ink::Text, &says));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(kind: Kind, size: Size, news: &News) -> String {
        let mut p = Pieces::default();
        pieces(kind, size, news, &mut p);
        super::super::piece::key(&p.0).0
    }

    #[test]
    fn a_clock_shows_the_last_second_until_it_is_over() {
        assert_eq!([0, 1, 1000, 59_001, 252_000, 3_852_000].map(clock), ["0:00", "0:01", "0:01", "1:00", "4:12", "1:04:12"]);
        assert_eq!([60_000, 300_000, 90_000].map(|ms| long(ms, ["minute", "minutes"])), ["1 minute", "5 minutes", "1:30"]);
    }

    #[test]
    fn a_song_goes_on_between_two_answers() {
        let news = News::sample(true);
        let song = (**news.music.as_ref().unwrap()).clone();
        assert_eq!(position(&song, song.told + 6000), 90_000);
        assert_eq!(position(&song, 0), 84_000, "a clock that was set back");
        assert_eq!(position(&song, song.told + 999_999), song.length, "never longer than it is");
        assert_eq!(position(&Song { rate: 2.0, ..song.clone() }, song.told + 3000), 90_000);
        assert_eq!(position(&Song { playing: false, ..song.clone() }, song.told + 6000), 84_000);
        assert!(runs(Kind::Music, &news) && !runs(Kind::Battery, &news));
        let still = |song: Song| !runs(Kind::Music, &News { music: Some(song.into()), ..news.clone() });
        assert!(still(Song { playing: false, ..song.clone() }) && still(Song { length: 0, ..song }), "nothing moves, so nothing is drawn");
    }

    #[test]
    fn the_timer_says_what_it_does_and_what_a_click_does() {
        let sample = News::sample(true);
        let (now, t) = (sample.tick, sample.timer.unwrap());
        let with = |timer| News { timer, ..sample.clone() };
        let words = |timer| said(Kind::Timer, Size::SMALL, &with(timer));
        assert_eq!(words(Some(t)), "Timer, 4:12 left, Pause, End");
        assert_eq!(words(Some(Running { paused: Some(61_000), ..t })), "Paused, 1:01 left, Go on, End");
        assert_eq!(words(Some(Running { end: now, ..t })), "Time is up, 0:00, Again, Done");
        assert_eq!(words(None), "Timer, 5 min, 10 min, 15 min, 25 min");
        let whole = |timer| {
            let mut p = Pieces::default();
            pieces(Kind::Timer, Size::MINI, &with(timer), &mut p);
            match p.0.pop() {
                Some(Piece::Button { press, .. }) => press,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!([whole(None), whole(Some(t)), whole(Some(Running { end: now, ..t }))], [Press::Start(300), Press::Pause, Press::End]);
        assert!(runs(Kind::Timer, &sample) && !runs(Kind::Timer, &with(Some(Running { paused: Some(1), ..t }))) && !runs(Kind::Timer, &with(Some(Running { end: now - 5000, ..t }))));
        let pin = |ms| pin(Kind::Timer, &with(Some(Running { end: now + ms, ..t }))).0;
        assert_eq!([pin(0), pin(252_000), pin(3_852_000)], ["0:00", "4:12", "65 min"]);
    }

    #[test]
    fn the_battery_says_when_it_matters() {
        let sample = News::sample(true);
        let words = |percent, plugged, left| {
            let power = Some(Power { percent, plugged, left, saver: false });
            said(Kind::Battery, Size::SMALL, &News { power, ..sample.clone() })
        };
        assert_eq!(words(80, false, Some(180)), "Battery, 80% left, About 3 h left");
        assert_eq!(words(80, false, None), "Battery, 80% left, Not plugged in");
        assert_eq!(words(15, false, Some(25)), "Battery, 15% left, Low, plug it in");
        assert_eq!(words(15, true, None), "Battery, 15% full, Plugged in");
    }

    #[test]
    fn only_what_the_app_offers_can_be_pressed() {
        let sample = News::sample(true);
        let song = (**sample.music.as_ref().unwrap()).clone();
        for (can, count) in [([true; 3], 3), ([false, true, false], 1), ([false; 3], 0), ([false, true, true], 2)] {
            let news = News { music: Some(Song { can, ..song.clone() }.into()), ..sample.clone() };
            let mut p = Pieces::default();
            pieces(Kind::Music, Size::MEDIUM, &news, &mut p);
            assert_eq!(p.0.iter().filter(|p| matches!(p, Piece::Button { .. })).count(), count, "{can:?}");
        }
    }
}
