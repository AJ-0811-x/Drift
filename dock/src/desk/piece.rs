//! The words, numbers and bars of a widget, laid out in points before they are painted. So what a screen reader says and what makes a new picture is
//! always what stands there.
use super::{
    live::Press,
    sign::Sign,
    size::{Size, Step},
    tile::{Look, Page, PAD},
};
use crate::{
    draw::{distance, over as lay, Picture, Words},
    look,
};
use drift_island::{Song, COVER};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Font {
    Plain,
    Strong,
    Tiny,
    Head,
    Big,
    Clock,
    /// A number of any size, for where a big one has no room.
    Num(u8),
}

impl Font {
    /// The size of the letters and the height of their line.
    pub fn size(self) -> [f32; 2] {
        match self {
            Font::Plain | Font::Strong => look::TEXT,
            Font::Tiny => look::TIMER,
            Font::Head => look::LARGE,
            Font::Big | Font::Clock => look::NUMBER,
            Font::Num(n) => [n.into(), n as f32 * 1.2],
        }
    }

    pub fn words(self, text: &str, scale: f32, most: i32) -> Words {
        let size = self.size()[0] * scale;
        match self {
            Font::Plain | Font::Tiny => Words::new(text, size, most),
            _ => Words::strong(text, size, most, !matches!(self, Font::Strong | Font::Head)),
        }
    }

    /// How large the unit behind a number is, and the gap between them. A degree has its size, a percent and letters are small.
    fn unit(self, unit: &str) -> [f32; 2] {
        let size = self.size()[0];
        match unit {
            "°" => [size, 0.0],
            _ if unit.starts_with('%') => [(size * 0.4).max(12.0), 0.0],
            _ => [(size * 0.4).max(12.0), 3.0],
        }
    }

    /// The number, and the unit that is drawn smaller behind it. Words have none.
    fn split(self, text: &str) -> (&str, &str) {
        let end = text.find(|c: char| !c.is_ascii_digit() && !".:–".contains(c)).filter(|_| matches!(self, Font::Big | Font::Num(_))).unwrap_or(text.len());
        (&text[..end], text[end..].trim_start())
    }

    /// In points.
    pub fn wide(self, text: &str) -> f32 {
        let (number, unit) = self.split(text);
        let wide = self.words(number, 1.0, 9999).w as f32;
        if unit.is_empty() {
            return wide;
        }
        let [size, gap] = self.unit(unit);
        wide + gap + Words::new(unit, size, 9999).w as f32
    }

    /// The large one of a widget, or a smaller one where it has no room.
    pub fn big(text: &str, room: f32) -> Font {
        if Font::Big.wide(text) <= room { Font::Big } else { Font::fit(text, look::NUMBER[0], room) }
    }

    /// The largest number that has room, from `most` points down. Never smaller than 16.
    pub fn fit(text: &str, most: f32, room: f32) -> Font {
        let sizes = (16..=most.clamp(16.0, look::NUMBER[0]) as u8).rev().step_by(2);
        sizes.map(Font::Num).find(|font| font.wide(text) <= room).unwrap_or(Font::Num(16))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ink {
    Text,
    Soft,
    /// Blue, orange and red.
    Zone(usize),
}

impl Ink {
    pub fn of(self, look: &Look) -> u32 {
        match self {
            Ink::Text => look.text,
            Ink::Soft => look.soft,
            Ink::Zone(n) => look.zones[n],
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Piece {
    /// At `x`, or up to `x` from the left. `most` is the room that it has.
    Text { font: Font, ink: Ink, text: String, x: f32, y: f32, most: f32, ends: bool },
    /// Percent, and a line at so much of it: for the time.
    Bar { at: [f32; 4], full: u8, ink: Ink, over: Option<u8> },
    /// The mark beside the next meeting.
    Mark([f32; 4]),
    /// Instead of a name that has no room. A screen reader still gets the name.
    Sign { sign: Sign, name: String, at: [f32; 2], ink: Ink },
    /// The picture of a song. The name is for a screen reader, where the song stands nowhere else.
    Cover { at: [f32; 4], round: f32, song: Arc<Song>, name: String },
    /// With a sign, or with its name. Without both it is a part of the card that can be clicked.
    Button { sign: Option<Sign>, name: String, at: [f32; 4], press: Press, ground: Ground },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ground {
    None,
    Soft,
    Full,
    /// On a picture.
    Dark,
}

#[derive(Default)]
pub(super) struct Pieces(pub Vec<Piece>);

impl Pieces {
    pub fn text(&mut self, (font, ink, text): (Font, Ink, &str), [x, y, most]: [f32; 3], ends: bool) {
        if !text.is_empty() {
            self.0.push(Piece::Text { font, ink, text: text.into(), x, y, most, ends });
        }
    }

    pub fn left(&mut self, font: Font, ink: Ink, text: impl AsRef<str>, at: [f32; 3]) {
        self.text((font, ink, text.as_ref()), at, false);
    }

    /// Two texts in one line that ends at `to`. The right one has its full room before the left one, which gets dots.
    pub fn line(&mut self, [x, y]: [f32; 2], to: f32, left: (Font, Ink, &str), right: (Font, Ink, &str)) {
        const LEAST: f32 = 60.0;
        let (room, air) = (to - x, if right.2.is_empty() { 0.0 } else { 10.0 });
        self.text(left, [x, y, (room - right.0.wide(right.2) - air).max(LEAST)], false);
        self.text(right, [to, y, room - LEAST - air], true);
    }

    /// A strong line and soft ones below it, for when there is nothing to show.
    pub fn nothing(&mut self, size: Size, text: [&str; 2], about: [&str; 2]) {
        let most = size.points()[0] - 2.0 * PAD;
        let mut y = 40.0;
        let small = matches!(size.step(), Step::Small | Step::List);
        let joined = |two: [&str; 2]| two.iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let lines = |two: [&str; 2]| if small { two.iter().filter(|t| !t.is_empty()).map(|t| t.to_string()).collect() } else { vec![joined(two)] };
        for text in lines(text) {
            self.left(Font::Head, Ink::Text, text, [PAD, y, most]);
            y += look::LARGE[1];
        }
        for text in lines(about) {
            self.left(Font::Plain, Ink::Soft, text, [PAD, y + 4.0, most]);
            y += look::TEXT[1];
        }
    }
}

/// What a name sign takes, where the name itself has no room.
const SIGN: f32 = 16.0;

/// One number with the names it can have, the longest first.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub names: Vec<String>,
    pub number: String,
    /// What the number means, where nothing else says it: "left".
    pub tail: &'static str,
    pub ink: Ink,
}

/// The word below a small number takes so much of its height.
const BELOW: f32 = 12.4;

impl Row {
    /// "50% left".
    pub fn whole(&self) -> String {
        format!("{} {}", self.number, self.tail).trim_end().into()
    }

    /// Its letters in this height, and whether its word goes below it: it does where the number would get smaller beside it.
    fn fit(&self, high: f32, low: f32, most: f32) -> (Font, bool) {
        let font = Font::fit(&self.number, high / 1.2, most);
        if font.wide(&self.whole()) <= most { (font, false) } else { (Font::fit(&self.number, (low - BELOW) / 1.2, most), true) }
    }
}

/// The right end of the wide line.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Side {
    None,
    /// How full, and a tiny line below it.
    Bar(u8, Ink, String),
    Lines([String; 2]),
}

/// What a kind tells in the four small layouts. All kinds fill in the same, so they all look alike.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Brief {
    pub sign: Sign,
    /// Above the number and its word, the longest first.
    pub title: Vec<String>,
    /// The smallest one shows only the first, the narrow one as many as have room.
    pub rows: Vec<Row>,
    pub word: (Ink, Vec<String>),
    /// The two lines beside the number in the wide one.
    pub low: [(Font, Ink, String); 2],
    /// With the mark of the next meeting before them.
    pub mark: bool,
    pub side: Side,
    pub foot: (Ink, String),
}

/// How many numbers the narrow layout has room for, above its last line.
pub(super) fn thin_rows(size: Size) -> usize {
    (((size.points()[1] - 16.0 - 20.0 + 6.0) / 62.0) as usize).max(1)
}

impl Pieces {
    /// The first of these names that has room, or the sign.
    fn name(&mut self, font: Font, ink: Ink, names: &[String], sign: Sign, [x, y, most]: [f32; 3]) {
        match names.iter().find(|name| font.wide(name) <= most) {
            Some(name) => self.left(font, ink, name, [x, y, most]),
            None => self.0.push(Piece::Sign { sign, name: names.first().cloned().unwrap_or_default(), at: [x, y], ink }),
        }
    }

    fn number(&mut self, row: &Row, (font, below): (Font, bool), [x, y, most]: [f32; 3]) {
        self.left(font, row.ink, if below { row.number.clone() } else { row.whole() }, [x, y, most]);
        if below {
            self.left(Font::Tiny, Ink::Soft, row.tail, [x, y + font.size()[1] + BELOW - 16.0, most]);
        }
    }

    pub fn brief(&mut self, size: Size, b: &Brief) {
        let [w, h] = size.points();
        let Some(first) = b.rows.first() else { return };
        match size.step() {
            Step::Mini => {
                let most = w - 16.0;
                self.name(Font::Plain, Ink::Soft, &first.names, b.sign, [8.0, 8.0, most]);
                let fit = first.fit(h - 32.0, h - 32.0, most);
                self.number(first, fit, [8.0, h - 8.0 - fit.0.size()[1] - if fit.1 { BELOW } else { 0.0 }, most]);
            }
            Step::Thin => {
                let (side, most) = if w < 96.0 { (8.0, w - 16.0) } else { (12.0, w - 24.0) };
                let mut y = 8.0;
                for row in b.rows.iter().take(thin_rows(size)) {
                    self.name(Font::Plain, Ink::Soft, &row.names, b.sign, [side, y, most]);
                    // "3:00 PM" is only "3:00" where it is too narrow.
                    let number = if Font::Num(16).wide(&row.number) <= most { &row.number } else { row.number.split(' ').next().unwrap_or_default() };
                    let row = Row { number: number.into(), ..row.clone() };
                    let fit = row.fit(36.0, 41.0, most);
                    let high = fit.0.size()[1];
                    self.number(&row, fit, [side, y + if fit.1 { 58.0 - BELOW - high } else { 36.0 - high / 2.0 }, most]);
                    y += 62.0;
                }
                if Font::Plain.wide(&b.foot.1) <= most {
                    self.left(Font::Plain, b.foot.0, &b.foot.1, [side, h - 28.0, most]);
                }
            }
            Step::Low => {
                let (number, mut most) = (first.whole(), w * 0.4);
                if !first.tail.is_empty() {
                    // The words beside it need no dots.
                    most = b.low.iter().map(|(font, _, text)| w - 2.0 * PAD - look::SPACES[2] - font.wide(text).ceil()).fold(most, f32::min);
                }
                let font = Font::fit(&number, h - 36.0, most);
                let middle = h / 2.0;
                self.left(font, first.ink, &number, [PAD, middle - font.size()[1] / 2.0, most]);
                let mut x = PAD + font.wide(&number) + look::SPACES[2];
                if b.mark {
                    self.0.push(Piece::Mark([x, middle - 18.0, 3.0, 36.0]));
                    x += 13.0;
                }
                let room = w - PAD - x;
                let wide = b.low.iter().map(|(font, _, text)| font.wide(text)).fold(0.0, f32::max).min(room);
                for (n, (font, ink, text)) in b.low.iter().enumerate() {
                    self.left(*font, *ink, text, [x, middle - 20.0 + 20.0 * n as f32, wide.ceil() + 1.0]);
                }
                let (from, right) = (x + wide + 16.0, w - PAD);
                match &b.side {
                    Side::Bar(full, ink, note) if right - from >= 60.0 => {
                        let small = Font::Plain.wide(note) <= right - from && !note.is_empty();
                        let y = if small { middle - 14.0 } else { middle - 3.0 };
                        self.0.push(Piece::Bar { at: [from, y, right - from, 6.0], full: *full, ink: *ink, over: None });
                        if small {
                            self.left(Font::Plain, Ink::Soft, note, [from, y + 12.0, right - from]);
                        }
                    }
                    Side::Lines(lines) if lines.iter().all(|line| Font::Plain.wide(line) <= right - from) => {
                        let many = lines.iter().filter(|line| !line.is_empty()).count() as f32;
                        for (n, line) in lines.iter().filter(|line| !line.is_empty()).enumerate() {
                            self.text((Font::Plain, Ink::Soft, line), [right, middle - 10.0 * many + 20.0 * n as f32, right - from], true);
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                let most = w - 24.0;
                self.name(Font::Strong, Ink::Text, &b.title, b.sign, [12.0, 12.0, most]);
                let number = first.whole();
                let font = Font::fit(&number, (h - 64.0) / 1.25, most);
                self.left(font, first.ink, number, [12.0, h / 2.0 - font.size()[1] / 2.0, most]);
                let (ink, words) = &b.word;
                let font = if matches!(ink, Ink::Zone(_)) { Font::Strong } else { Font::Plain };
                let fits = words.iter().find(|word| font.wide(word) <= most);
                if let Some(word) = fits {
                    self.left(font, *ink, word, [12.0, h - 32.0, most]);
                }
            }
        }
    }
}

/// Everything in the picture that changes: its words, and how much of the time is over.
pub(super) fn key(pieces: &[Piece]) -> (String, Option<Vec<Option<i32>>>) {
    let (mut words, mut over, mut gap) = (String::new(), vec![], "");
    for piece in pieces {
        match piece {
            Piece::Sign { name, .. } | Piece::Button { name, .. } | Piece::Cover { name, .. } if name.is_empty() => {}
            Piece::Text { text, .. } | Piece::Sign { name: text, .. } | Piece::Button { name: text, .. } | Piece::Cover { name: text, .. } => {
                let before = if matches!(piece, Piece::Button { .. }) && !words.is_empty() { ", " } else { gap };
                words = words + before + text.trim_end_matches([',', ' ']);
                let number = matches!(piece, Piece::Text { font: Font::Big | Font::Num(_), .. }) && text.ends_with(|c: char| c.is_ascii_digit());
                gap = if number { " " } else { ", " };
            }
            Piece::Bar { full, over: None, .. } => over.push(Some(*full as i32)),
            Piece::Bar { over: Some(n), .. } => over.push(Some(*n as i32)),
            Piece::Mark(_) => {}
        }
        if let Piece::Cover { song, .. } = piece {
            over.push(Some(song.cover.iter().fold(0u32, |sum, px| sum.rotate_left(5) ^ px) as i32));
        }
    }
    (words, (!over.is_empty()).then_some(over))
}

pub(super) fn paint(page: &mut Page, look: &Look, pieces: &[Piece]) {
    let scale = page.scale;
    for piece in pieces {
        match piece {
            Piece::Text { font, ink, text, x, y, most, ends } => {
                let (line, colour, [size, high]) = (page.px(*most), ink.of(look), font.size());
                let (number, unit) = font.split(text);
                let words = font.words(number, scale, line);
                if unit.is_empty() {
                    let x = page.px(*x);
                    page.put(&words, if *ends { x - words.w } else { x }, [*y, high], colour);
                    continue;
                }
                let [small, gap] = font.unit(unit);
                let unit = Words::new(unit, small * scale, line);
                let x = page.px(*x) - if *ends { words.w + page.px(gap) + unit.w } else { 0 };
                let end = page.put(&words, x, [*y, high], colour) + page.px(gap);
                // The small unit stands on the same line as the number: 0.41 of a size is from the middle of the letters down to there.
                page.put(&unit, end, [y + 0.41 * (size - small), high], if *ink == Ink::Text { look.soft } else { colour });
            }
            Piece::Bar { at, full, ink, over } => {
                page.bar(*at, *full as f32 / 100.0, look, ink.of(look));
                if let Some(over) = over {
                    let [x, y, w, h] = *at;
                    let (wide, high) = (page.px(2.0).max(2), page.px(h + 6.0));
                    let x = page.px(x) + (page.px(w) * (*over).min(100) as i32 / 100 - wide / 2).clamp(0, page.px(w) - wide);
                    // A thin edge of the card keeps it apart from the bar.
                    let (y, gap) = (page.px(y - 3.0), page.px(1.0).max(1));
                    page.p.round_box([x - gap, y, wide + 2 * gap, high], 0.0, |_| look.solid);
                    page.p.round_box([x, y, wide, high], 0.0, |_| look.text);
                }
            }
            Piece::Mark(at) => {
                let [x, y, w, h] = at.map(|v| page.px(v));
                page.p.round_box([x, y, w, h], w as f32 / 2.0, |_| look.zones[0]);
            }
            Piece::Sign { sign, at, ink, .. } => {
                let at = at.map(|v| page.px(v) as f32);
                sign.draw(&mut page.p, at, SIGN * scale, ink.of(look));
            }
            Piece::Cover { at, round, song, .. } => cover(page, look, *at, *round, song),
            Piece::Button { sign, name, at, ground, .. } => {
                let [x, y, w, h] = at.map(|v| page.px(v));
                let (plate, ink) = match ground {
                    Ground::None => (0, look.text),
                    Ground::Soft => (look.track, look.text),
                    Ground::Full => (look.text, look.solid),
                    Ground::Dark => (look::CROSS_ON_PICTURE.1, 0xffff_ffff),
                };
                if plate != 0 {
                    page.p.round_box([x, y, w, h], if sign.is_some() { h as f32 / 2.0 } else { look::ROW_SMALL * scale }, |_| plate);
                }
                if let Some(sign) = sign {
                    let size = at[3] * 0.5 * scale;
                    sign.draw(&mut page.p, [x as f32 + (w as f32 - size) / 2.0, y as f32 + (h as f32 - size) / 2.0], size, ink);
                } else if !name.is_empty() {
                    let words = Font::Strong.words(name, scale, w);
                    page.put(&words, x + (w - words.w) / 2, [at[1], at[3]], ink);
                }
            }
        }
    }
}

/// It fills its place and loses what is too much at two sides. Without a picture there is a plate with the sign.
fn cover(page: &mut Page, look: &Look, at: [f32; 4], round: f32, song: &Song) {
    let ([x, y, w, h], round) = (at.map(|v| page.px(v)), round * page.scale);
    if song.cover.len() != (COVER * COVER) as usize {
        page.p.round_box([x, y, w, h], round, |_| look.track);
        // On a whole card the button stands in the middle.
        if at[0] > 0.0 {
            let size = (w.min(h) as f32 * 0.4).min(48.0 * page.scale);
            Sign::Music.draw(&mut page.p, [x as f32 + (w as f32 - size) / 2.0, y as f32 + (h as f32 - size) / 2.0], size, look.soft);
        }
        return;
    }
    let side = w.max(h);
    let picture = Picture { w: COVER, h: COVER, px: song.cover.clone() };
    let shrinks = side < COVER;
    let picture = if shrinks { picture.sized([side; 2]) } else { picture };
    let step = picture.w as f32 / side as f32;
    let [left, top] = [(side - w) as f32 / 2.0, (side - h) as f32 / 2.0];
    for row in 0..h {
        for col in 0..w {
            let part = 0.5 - distance(col as f32 + 0.5, row as f32 + 0.5, w as f32, h as f32, round);
            if part > 0.0 {
                let colour = picture.between((col as f32 + left + 0.5) * step - 0.5, (row as f32 + top + 0.5) * step - 0.5) | 0xff00_0000;
                let to = &mut page.p.px[((y + row) * page.p.w + x + col) as usize];
                *to = lay(*to, colour, part);
            }
        }
    }
}
