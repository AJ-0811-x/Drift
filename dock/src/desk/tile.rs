//! What a free widget looks like: the first chosen value big, the others quiet beside or below it. It is solid, because a wallpaper can have any colour.
use super::{
    piece::{self, Brief, Font, Ink, Pieces, Row, Side},
    sign::Sign,
    size::Step,
};
pub use super::size::{Size, SIZES};
use crate::draw::{over, Picture, Words};
use crate::heat::{self, Heat};
use crate::look;
use serde_json::{json, Value};

pub(super) const PAD: f32 = 16.0;
/// How wide the left side of the medium one is, and where the right one begins. The same for the narrow list.
const LEFT: f32 = 126.0;
const RIGHT: f32 = 150.0;
const LIST: [f32; 2] = [88.0, 120.0];
/// Where the bars of the large one begin. Its numbers end this far from the right edge of the card.
const BARS: f32 = 152.0;
const NUMBERS: f32 = 62.0;
/// Right of a chart, for the highest and the lowest number of the hour.
const ENDS: f32 = 32.0;

/// What stands in the file for each value: heat::PARTS, then SPOTS, then DRIVES.
const KEYS: [&str; 10] = ["cpu", "gpu", "ssd", "mem", "board", "gspot", "gmem", "sspot", "c", "d"];
/// The order of heat::Heat::spots, and from how many degrees on each is warm and too hot.
const SPOTS: [(&str, [i32; 2]); 3] = [("Graphics hot spot", [90, 100]), ("Graphics memory", [90, 100]), ("SSD hottest spot", [70, 80])];
const DRIVES: [char; 2] = ['C', 'D'];
/// With less free GB than this a drive is almost full.
const TIGHT: u64 = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Degrees,
    Use,
    Both,
}

const MODES: [(&str, Mode); 3] = [("t", Mode::Degrees), ("u", Mode::Use), ("b", Mode::Both)];

/// One chosen value: the index in KEYS, and what to tell of it. Only some parts have a use, all others are Degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chosen(pub usize, pub Mode);

/// What a value is now.
#[derive(Clone, Copy, PartialEq)]
enum Now {
    /// With the zone.
    Degrees(i32, usize),
    Use(i32),
    /// The free GB, and whether that is little.
    Free(u64, bool),
    Nothing,
}

impl Chosen {
    /// None for a value that this program cannot show. It stays in the file.
    pub fn read(v: &Value) -> Option<Chosen> {
        let n = KEYS.iter().position(|key| v["k"] == *key)?;
        let mode = MODES.into_iter().find(|(name, _)| v["m"] == *name)?.1;
        Some(Chosen(n, if has_use(n) { mode } else { Mode::Degrees }))
    }

    fn json(self) -> Value {
        let mode = MODES.iter().find(|(_, mode)| *mode == self.1).map_or("t", |m| m.0);
        json!({"k": KEYS[self.0], "m": mode})
    }

    pub fn name(self) -> String {
        match self.0 {
            n @ 0..5 => heat::PARTS[n].0.into(),
            n @ 5..8 => SPOTS[n - 5].0.into(),
            n => format!("Free on {}", DRIVES[n - 8]),
        }
    }

    /// Its names, the longest first, for where there is little room.
    fn names(self) -> Vec<String> {
        let short: &[&str] = match self.0 {
            0 => &["CPU"],
            1 => &["Graphics", "GPU"],
            3 => &["RAM"],
            4 => &["Board"],
            5 => &["Hot spot"],
            6 => &["GPU RAM"],
            7 => &["SSD max", "SSD"],
            8 => &["Drive C", "C:"],
            9 => &["Drive D", "D:"],
            _ => &[],
        };
        [self.name()].into_iter().chain(short.iter().map(|name| name.to_string())).collect()
    }

    /// The longest of its names that has this much room, in points.
    fn called(self, font: Font, most: f32) -> String {
        let mut names = self.names();
        let n = names.iter().position(|name| font.wide(name) <= most).unwrap_or(names.len() - 1);
        names.swap_remove(n)
    }

    /// Its number in the small layouts, and a word about it.
    fn short(self, heat: &Heat) -> (String, Ink, String) {
        let ink = |zone: usize| if zone > 0 { Ink::Zone(zone) } else { Ink::Text };
        match self.now(heat) {
            Now::Degrees(d, zone) => (format!("{d}°"), ink(zone), heat::ZONES[zone].into()),
            Now::Use(u) => (format!("{u}%"), Ink::Text, self.word().into()),
            Now::Free(gb, tight) => (room(gb).join(" "), ink(tight as usize), if tight { "Almost full" } else { "Free" }.into()),
            Now::Nothing if !heat.told() && self.needs_degrees() => ("–°".into(), Ink::Soft, "HWiNFO is off".into()),
            Now::Nothing => ("–".into(), Ink::Soft, "No reading".into()),
        }
    }

    /// The word for its use: "used" or "busy".
    fn word(self) -> &'static str {
        heat::PARTS.get(self.0).map_or("", |part| part.1)
    }

    fn limits(self) -> [i32; 2] {
        heat::PARTS.get(self.0).map_or_else(|| SPOTS[(self.0 - 5).min(2)].1, |part| part.2)
    }

    fn is_drive(self) -> bool {
        self.0 >= 8
    }

    /// Whether only HWiNFO can tell it.
    fn needs_degrees(self) -> bool {
        !self.is_drive() && self.1 != Mode::Use
    }

    fn used(self, heat: &Heat) -> Option<i32> {
        heat.now.get(self.0)?[1]
    }

    fn now(self, heat: &Heat) -> Now {
        if self.is_drive() {
            let free = heat.free.iter().find(|(drive, _)| *drive == DRIVES[self.0 - 8]);
            return free.map_or(Now::Nothing, |(_, gb)| Now::Free(*gb, *gb < TIGHT));
        }
        if self.1 == Mode::Use {
            return self.used(heat).map_or(Now::Nothing, Now::Use);
        }
        let degrees = heat.now.get(self.0).map_or_else(|| heat.spots[self.0 - 5], |part| part[0]);
        degrees.map_or(Now::Nothing, |d| Now::Degrees(d, self.limits().iter().filter(|limit| d >= **limit).count()))
    }

    /// The minutes of the last hour. None for what is not kept, and when nobody read any.
    fn hour(self, heat: &Heat) -> Option<Vec<Option<i32>>> {
        let all: Vec<Option<i32>> = (self.0 < 5).then(|| heat.hour.iter().map(|m| m[self.0][(self.1 == Mode::Use) as usize]).collect())?;
        all.iter().any(Option::is_some).then_some(all)
    }

    /// "Processor 62 °C, cool, 11% used", for a screen reader.
    fn words(self, heat: &Heat) -> String {
        let name = self.name();
        match self.now(heat) {
            Now::Degrees(d, zone) => {
                let used = self.used(heat).filter(|_| self.1 == Mode::Both).map_or(String::new(), |u| format!(", {u}% {}", self.word()));
                format!("{name} {d} °C, {}{used}", heat::ZONES[zone].to_lowercase())
            }
            Now::Use(u) => format!("{name} {u}% {}", self.word()),
            Now::Free(gb, tight) => format!("{name} {}{}", room(gb).join(" "), if tight { ", almost full" } else { "" }),
            Now::Nothing => match self.used(heat) {
                Some(u) => format!("{name} {u}% {}", self.word()),
                None => format!("{name} no reading"),
            },
        }
    }
}

/// Whether value `n` has a use beside its degrees.
pub fn has_use(n: usize) -> bool {
    heat::PARTS.get(n).is_some_and(|part| !part.1.is_empty())
}

/// The values this computer can tell now, and those that are chosen already.
pub fn offered(heat: &Heat, chosen: &[Chosen]) -> Vec<usize> {
    let known = |n: usize| Chosen(n, Mode::Degrees).now(heat) != Now::Nothing || Chosen(n, Mode::Use).used(heat).is_some();
    (0..KEYS.len()).filter(|n| known(*n) || chosen.iter().any(|c| c.0 == *n)).collect()
}

/// Never more than three digits, so that it has room as the big number.
fn room(gb: u64) -> [String; 2] {
    let tb = gb as f64 / 1024.0;
    match gb {
        0..1000 => [gb.to_string(), "GB".into()],
        1000..10189 => [format!("{tb:.1}"), "TB".into()],
        _ => [format!("{tb:.0}"), "TB".into()],
    }
}

/// What a widget shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub size: Size,
    pub values: Vec<Chosen>,
    /// With the last hour of the first value.
    pub hour: bool,
}

pub(super) use look::{Solid as Look, SOLID_DARK as DARK, SOLID_LIGHT as LIGHT};

impl Look {
    fn of(&self, zone: usize) -> u32 {
        if zone > 0 { self.zones[zone] } else { self.text }
    }
}

/// How round the corners are. Small cards are less round, or their words would have no room.
pub fn round(size: Size) -> f32 {
    match size.step() {
        Step::Mini | Step::Low | Step::Thin => look::SMALL,
        _ => look::BIG,
    }
}

/// The picture and its scale. Everything is told in points.
pub(super) struct Page {
    pub p: Picture,
    pub scale: f32,
}

impl Page {
    /// The empty card.
    pub fn blank(size: Size, light: bool, scale: f32) -> (Page, &'static Look) {
        let look = if light { &LIGHT } else { &DARK };
        let [w, h] = size.points().map(|v| (v * scale).round() as i32);
        let mut page = Page { p: Picture::new(w, h), scale };
        let (thin, round) = ((scale.round() as i32).max(1), round(size) * scale);
        page.p.round_box([0, 0, w, h], round, |_| over(look.solid, look.line, 1.0));
        page.p.round_box([thin, thin, w - 2 * thin, h - 2 * thin], round - thin as f32, |_| look.solid);
        (page, look)
    }

    pub fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    /// Words in the middle of a line that begins at `y` and is `high`. Gives back where they end.
    pub fn put(&mut self, w: &Words, x: i32, [y, high]: [f32; 2], colour: u32) -> i32 {
        let y = self.px(y) + (self.px(high) - w.h) / 2;
        w.draw(&mut self.p, x, y, colour);
        x + w.w
    }

    /// The same, but they end at `right`. Gives back where they begin.
    fn end(&mut self, w: &Words, right: i32, line: [f32; 2], colour: u32) -> i32 {
        self.put(w, right - w.w, line, colour);
        right - w.w
    }

    fn plain(&self, text: &str, most: i32) -> Words {
        Words::new(text, look::TEXT[0] * self.scale, most)
    }

    fn strong(&self, text: &str, most: i32) -> Words {
        Words::strong(text, look::TEXT[0] * self.scale, most, false)
    }

    pub fn bar(&mut self, at: [f32; 4], share: f32, look: &Look, colour: u32) {
        let [x, y, w, h] = at.map(|v| self.px(v));
        self.p.round_box([x, y, w, h], h as f32 / 2.0, |_| look.track);
        let full = (w as f32 * share.clamp(0.0, 1.0)).round() as i32;
        if full > 0 {
            self.p.round_box([x, y, full.max(h), h], h as f32 / 2.0, |_| colour);
        }
    }

    /// A sign too, for people who do not see the colour: a triangle that ends 4 points before `right`.
    fn warn(&mut self, right: i32, [top, high]: [f32; 2], colour: u32) -> i32 {
        let start = right - self.px(16.0);
        let (x, y) = (start as f32, self.px(top + high / 2.0 - 6.0) as f32);
        let [a, b, c, mid] = [[6.0, 1.9], [10.5, 9.7], [1.5, 9.7], [6.0, 7.1]].map(|[dx, dy]| [x + dx * self.scale, y + dy * self.scale]);
        self.p.line(&[a, b, c, a, mid, b, mid, c], 3.0 * self.scale, colour);
        start
    }
}

/// How full the bar of these degrees is: empty at 20, full where it is too hot.
fn share(c: Chosen, degrees: i32) -> f32 {
    (degrees - 20) as f32 / (c.limits()[1] - 20) as f32
}

impl Tile {
    /// What a new one shows: what this computer can tell without HWiNFO, when that is off.
    pub fn fresh(size: Size, heat: &Heat) -> Tile {
        let all: Vec<Chosen> = (0..KEYS.len()).map(|n| Chosen(n, if !has_use(n) { Mode::Degrees } else if heat.told() { Mode::Both } else { Mode::Use })).collect();
        let mut values: Vec<Chosen> = all.into_iter().filter(|c| c.now(heat) != Now::Nothing).collect();
        values.truncate(if matches!(size, Size::MINI | Size::SMALL) { 1 } else { 5 });
        if values.is_empty() {
            values.push(Chosen(0, Mode::Both));
        }
        Tile { size, values, hour: size != Size::MEDIUM }
    }

    /// None when this program knows none of its values: an empty card helps nobody.
    pub fn read(entry: &Value) -> Option<Tile> {
        let values: Vec<Chosen> = entry["values"].as_array()?.iter().filter_map(Chosen::read).collect();
        (!values.is_empty()).then_some(Tile { size: Size::read(&entry["size"])?, values, hour: entry["hour"] == true })
    }

    /// Into the entry of the file. Values that this program does not know stay there, behind the others.
    pub fn write(&self, entry: &mut Value) {
        let strange = entry["values"].as_array().into_iter().flatten().filter(|v| Chosen::read(v).is_none()).cloned();
        let values: Vec<Value> = self.values.iter().map(|c| c.json()).chain(strange).collect();
        (entry["kind"], entry["size"], entry["values"], entry["hour"]) = ("temperatures".into(), self.size.key(), values.into(), self.hour.into());
    }

    /// The first value wants degrees, and nobody tells any.
    pub fn off(&self, heat: &Heat) -> bool {
        !heat.told() && self.values.first().is_some_and(|c| c.needs_degrees())
    }

    /// Everything in the picture that changes with the numbers.
    pub fn key(&self, heat: &Heat, quiet: bool) -> (String, Option<Vec<Option<i32>>>) {
        (self.words(heat, quiet), self.chart(heat))
    }

    /// The hour that is drawn as a line: in the large one, and in the medium one when it has nothing else beside the big number.
    fn chart(&self, heat: &Heat) -> Option<Vec<Option<i32>>> {
        let wanted = match self.size.step() {
            Step::List | Step::Medium => self.values.len() == 1,
            Step::Large => self.hour,
            _ => false,
        };
        self.values.first().filter(|_| wanted && !self.off(heat))?.hour(heat)
    }

    /// The values there is room for. The words about HWiNFO take the room of one.
    pub fn seen(&self, heat: &Heat, quiet: bool) -> &[Chosen] {
        let most = match self.size.step() {
            Step::Mini | Step::Low | Step::Word | Step::Small => 1,
            Step::Thin => piece::thin_rows(self.size),
            Step::List if self.off(heat) && !quiet => 1,
            Step::Medium if self.off(heat) && !quiet => self.lines(),
            Step::List | Step::Medium => 1 + self.lines(),
            Step::Large if self.chart(heat).is_some() => 5,
            Step::Large => 10,
        };
        &self.values[..self.values.len().min(most)]
    }

    /// How many lines the right side has room for.
    fn lines(&self) -> usize {
        ((self.size.points()[1] - 2.0 * PAD + 8.0) / 32.0) as usize
    }

    /// Everything it shows, for a screen reader. `quiet`: another widget says already that HWiNFO is off.
    pub fn words(&self, heat: &Heat, quiet: bool) -> String {
        let off = (self.off(heat) && !quiet).then(|| "HWiNFO is off. Start it to see temperatures".to_string());
        let ends = self.chart(heat).or_else(|| self.low(heat)).and_then(|hour| ends(&hour));
        let sign = if self.values.first().is_some_and(|c| c.1 == Mode::Use) { "%" } else { " °C" };
        let hour = ends.map(|[low, high]| format!("Last hour {low} to {high}{sign}"));
        let values: Vec<String> = self.seen(heat, quiet).iter().map(|c| c.words(heat)).collect();
        off.into_iter().chain(values).chain(hour).collect::<Vec<_>>().join(". ")
    }

    /// The hour of a small or a low one, which has only room for its ends.
    fn low(&self, heat: &Heat) -> Option<Vec<Option<i32>>> {
        self.values.first().filter(|c| matches!(self.size.step(), Step::Small | Step::Low) && self.hour && c.now(heat) != Now::Nothing)?.hour(heat)
    }

    /// "50–66° last hour".
    fn low_words(&self, heat: &Heat) -> Option<String> {
        let [low, high] = ends(&self.low(heat)?)?;
        let sign = if self.values.first()?.1 == Mode::Use { "%" } else { "°" };
        Some(if low == high { format!("{low}{sign} last hour") } else { format!("{low}–{high}{sign} last hour") })
    }

    /// For the four small layouts.
    fn brief(&self, heat: &Heat, quiet: bool) -> Option<Brief> {
        let seen = self.seen(heat, quiet);
        let lead = *seen.first()?;
        let (_, ink, word) = lead.short(heat);
        let alone = matches!(self.size.step(), Step::Mini | Step::Thin);
        let rows = seen.iter().map(|c| {
            let (number, ink, _) = c.short(heat);
            // Where no line says it: the number of a processor can be its use or its heat.
            let tail = match c.now(heat) {
                Now::Use(_) if alone => c.word(),
                Now::Free(..) if alone => "free",
                _ => "",
            };
            Row { names: c.names(), number, tail, ink }
        });
        let word_ink = match lead.now(heat) {
            Now::Degrees(_, zone) => Ink::Zone(zone),
            _ if matches!(ink, Ink::Zone(_)) => ink,
            _ => Ink::Soft,
        };
        // The narrow one ends with the word of its warmest number.
        let worst = seen.iter().filter_map(|c| if let Now::Degrees(_, zone) = c.now(heat) { Some(zone) } else { None }).max();
        let side = match lead.now(heat) {
            Now::Degrees(d, zone) => Side::Bar((share(lead, d).clamp(0.0, 1.0) * 100.0) as u8, Ink::Zone(zone), self.low_words(heat).unwrap_or_default()),
            Now::Use(u) => Side::Bar(u.clamp(0, 100) as u8, Ink::Zone(0), self.low_words(heat).unwrap_or_default()),
            _ => Side::None,
        };
        Some(Brief {
            sign: Sign::Temperatures,
            title: lead.names(),
            rows: rows.collect(),
            low: [(Font::Strong, Ink::Text, lead.called(Font::Strong, self.size.points()[0] * 0.5 - PAD)), (if word_ink == Ink::Soft { Font::Plain } else { Font::Strong }, word_ink, word.clone())],
            mark: false,
            side,
            foot: worst.map_or((word_ink, word.clone()), |zone| (Ink::Zone(zone), heat::ZONES[zone].into())),
            word: (word_ink, vec![word]),
        })
    }

    pub(super) fn pin(&self, heat: &Heat) -> (String, Ink) {
        self.brief(heat, true).map_or_else(|| (String::new(), Ink::Soft), |mut b| {
            let row = b.rows.swap_remove(0);
            (row.number, row.ink)
        })
    }

    /// Its first number for the bar, the value of its ring, its zone, and the words for it. There is no room for a drive, so then it is the processor.
    pub(super) fn bar(&self, heat: &Heat) -> (String, i32, usize, String) {
        let one = self.values.iter().copied().find(|v| !v.is_drive()).unwrap_or(Chosen(0, Mode::Degrees));
        let (text, value, zone) = match (one.now(heat), one.used(heat)) {
            (Now::Degrees(d, zone), _) => (format!("{d}°"), d, zone),
            (_, Some(used)) => (format!("{used}%"), used, 0), // nobody knows the degrees, or they are not wanted
            _ => ("–".into(), 0, 0),
        };
        let words = (one.0 < heat::PARTS.len()).then(|| heat.part(one.0)).flatten();
        let words = words.unwrap_or_else(|| format!("{} {}", one.name(), if text == "–" { "has no reading" } else { &text }));
        (text, value, zone, words)
    }

    pub fn draw(&self, heat: &Heat, light: bool, scale: f32, quiet: bool) -> Picture {
        let (mut page, look) = Page::blank(self.size, light, scale);
        let ([w, h], step) = (self.size.points(), self.size.step());
        if let (Step::Mini | Step::Low | Step::Thin | Step::Word, Some(brief)) = (step, self.brief(heat, quiet)) {
            let mut pieces = Pieces::default();
            pieces.brief(self.size, &brief);
            piece::paint(&mut page, look, &pieces.0);
            return page.p;
        }
        let seen = self.seen(heat, quiet);
        let Some(lead) = seen.first().copied() else { return page.p };
        // Without HWiNFO nobody knows any degrees. That is said once and big, and all values move beside it.
        let message = self.off(heat) && !quiet;
        if message {
            let (title, lines): (&[&str], &[&str]) = if step == Step::Large { (&["HWiNFO is off"], &["Start it to see temperatures"]) } else { (&["HWiNFO", "is off"], &["Start it to see", "temperatures"]) };
            say(&mut page, 16.0, title, lines, look);
        }
        let rest = if message { seen } else { &seen[1..] };
        match step {
            Step::Medium | Step::List => {
                let (chart, list) = (self.chart(heat), step == Step::List);
                let [side, right] = if list { LIST } else { [LEFT, RIGHT] };
                if message && list {
                    return page.p;
                }
                if !message {
                    let side = if rest.is_empty() && chart.is_none() { w - 2.0 * PAD } else { side };
                    big(&mut page, lead, heat, look, Some([h - 22.0, side]), if rest.is_empty() && chart.is_none() && !list { LEFT } else { side });
                }
                match chart {
                    Some(hour) => line(&mut page, [right + 2.0, 24.0, w - right - PAD - 2.0, h - 66.0], &hour, lead, heat, look),
                    None => rows(&mut page, rest, heat, look, [right, w - right - PAD, h], self.lines()),
                }
            }
            Step::Large => {
                let chart = self.chart(heat);
                if !message {
                    big(&mut page, lead, heat, look, chart.is_none().then_some([112.0, w - 2.0 * PAD]), LEFT);
                }
                let top = match chart {
                    Some(hour) => {
                        // All that it is taller than the ready one goes to the line.
                        let high = if rest.is_empty() { h - 158.0 } else { h - 258.0 };
                        line(&mut page, [PAD, 116.0, w - 2.0 * PAD, high], &hour, lead, heat, look);
                        h - 96.0
                    }
                    None if message => 96.0,
                    None => 140.0,
                };
                table(&mut page, top, rest, heat, look, [w, h]);
            }
            _ if message => {}
            _ => {
                let low = match lead.now(heat) {
                    Now::Degrees(..) if self.low(heat).is_none() => Some(format!("Warm from {}°", lead.limits()[0])),
                    _ => self.low_words(heat),
                };
                let most = w - 2.0 * PAD;
                big(&mut page, lead, heat, look, Some([if low.is_some() { h - 44.0 } else { h - 22.0 }, most]), most);
                if let Some(low) = low {
                    let (words, x) = (page.plain(&low, page.px(most)), page.px(PAD));
                    page.put(&words, x, [h - 36.0, look::TEXT[1]], look.soft);
                }
            }
        }
        page.p
    }
}

/// A message at the left: large lines, and soft ones below them.
fn say(page: &mut Page, mut top: f32, title: &[&str], lines: &[&str], look: &Look) {
    let (x, most) = (page.px(PAD), page.p.w - 2 * page.px(PAD));
    let [size, high] = look::LARGE;
    for text in title {
        page.put(&Words::strong(text, size * page.scale, most, false), x, [top, high], look.text);
        top += high;
    }
    for text in lines {
        page.put(&page.plain(text, most), x, [top + 4.0, look::TEXT[1]], look.soft);
        top += look::TEXT[1];
    }
}

/// The name, the big number and a line about it. `bar` is where the bar stands and how wide it is, `room_wide` how wide the words may be.
fn big(page: &mut Page, c: Chosen, heat: &Heat, look: &Look, bar: Option<[f32; 2]>, room_wide: f32) {
    let (x, most, now) = (page.px(PAD), page.px(room_wide), c.now(heat));
    let narrow = room_wide < LEFT;
    let [size, high] = look::NUMBER;
    let line = [36.0, high];
    page.put(&page.strong(&c.called(Font::Strong, room_wide), most), x, [PAD, look::TEXT[1]], look.text);
    let state = [88.0, look::TEXT[1]];
    let (number, sign, zone) = match now {
        Now::Degrees(d, zone) => (d.to_string(), "°".to_string(), zone),
        Now::Use(u) => (u.to_string(), "%".to_string(), 0),
        Now::Free(gb, tight) => {
            let [number, unit] = room(gb);
            (number, unit, tight as usize)
        }
        Now::Nothing if !heat.told() && c.needs_degrees() => {
            // Another widget says already why there is none.
            page.put(&Words::strong("–°", size * page.scale, most, true), x, line, look.soft);
            let text = c.used(heat).map_or("No reading".to_string(), |u| format!("{u}% {}", c.word()));
            page.put(&page.plain(&text, most), x, state, look.soft);
            return;
        }
        Now::Nothing => {
            let drive: &str = &format!("drive {}", DRIVES[(c.0.max(8)) - 8]);
            let why = if c.is_drive() { ["Windows finds no", drive] } else if c.1 == Mode::Use { ["Windows does not", "tell its use"] } else { ["HWiNFO does not", "send this value"] };
            if narrow {
                page.put(&Words::strong("–", size * page.scale, most, true), x, line, look.soft);
                page.put(&page.plain("No reading", most), x, state, look.soft);
                return;
            }
            return say(page, 36.0, &["No reading"], &why, look);
        }
    };
    let (colour, soft) = if zone > 0 { (look.zones[zone], look.zones[zone]) } else { (look.text, look.soft) };
    // Two points to the left: the big numbers have more air at their side than the small letters have.
    let mut end = page.put(&Words::strong(&number, size * page.scale, most, true), page.px(PAD - 2.0), line, colour);
    // The small sign stands on the same line as the number: 0.41 of a size is from the middle of the letters down to there.
    let (size, down) = if sign == "°" { (size, 0.0) } else { (size * 0.4, 0.41 * 0.6 * size) };
    if let Now::Free(..) = now {
        end += page.px(3.0);
    }
    page.put(&Words::new(&sign, size * page.scale, most), end, [line[0] + down, line[1]], soft);

    let (share, zone) = match now {
        Now::Degrees(d, zone) => {
            let end = page.put(&page.strong(heat::ZONES[zone], most), x, state, look.zones[zone]);
            if let (Mode::Both, Some(used), false) = (c.1, c.used(heat), narrow) {
                page.put(&page.plain(&format!(", {used}% {}", c.word()), x + most - end), end, state, look.soft);
            }
            (share(c, d), zone)
        }
        Now::Use(u) => {
            page.put(&page.plain(c.word(), most), x, state, look.soft);
            (u as f32 / 100.0, 0)
        }
        _ => {
            if zone > 0 {
                page.put(&page.strong("Almost full", most), x, state, look.zones[zone]);
            }
            return;
        }
    };
    if let Some([y, wide]) = bar {
        page.bar([PAD, y, wide, 6.0], share, look, look.zones[zone]);
    }
}

/// The right side of the medium one and of the list: a line for each value, the name at the left and the number at the right. It begins at `x`, is
/// `wide`, and has room for `most` lines in the height of the card.
fn rows(page: &mut Page, values: &[Chosen], heat: &Heat, look: &Look, [x, wide, card]: [f32; 3], most: usize) {
    let (high, n) = (24.0, values.len() as f32);
    let room = card - 2.0 * PAD;
    // So many as have room fill the height. Fewer stay together in the middle.
    let step = if values.len() == most && most > 1 { (room - high) / (n - 1.0) } else { high + 8.0 };
    let top = PAD + (room - high - step * (n - 1.0)) / 2.0;
    let (left, right) = (page.px(x), page.px(x + wide));
    for (n, c) in values.iter().enumerate() {
        let line = [top + step * n as f32, high];
        let start = number(page, *c, heat, look, right, line, true);
        // Some scales have wider letters, so a name needs a little more than its room at 100 %.
        let name = c.called(Font::Plain, (start - left) as f32 / page.scale - 12.0);
        page.put(&page.plain(&name, start - left - page.px(8.0)), left, line, look.text);
    }
}

/// The number of a row, and a triangle before it when it is warm. Gives back where it begins.
/// `use_too`: there is no column for the use, so that it stands here when nobody knows degrees.
fn number(page: &mut Page, c: Chosen, heat: &Heat, look: &Look, right: i32, line: [f32; 2], use_too: bool) -> i32 {
    let most = page.px(160.0);
    let (words, zone) = match (c.now(heat), c.used(heat).filter(|_| !heat.told())) {
        (Now::Degrees(d, zone), _) => (page.strong(&format!("{d}°"), most), zone),
        (Now::Free(gb, tight), _) => (page.strong(&room(gb).join(" "), most), tight as usize),
        (Now::Use(u), _) | (Now::Nothing, Some(u)) if use_too => (page.strong(&format!("{u}% {}", c.word()), most), 0),
        (Now::Use(_), _) | (Now::Nothing, Some(_)) => return right,
        (Now::Nothing, None) => {
            let words = page.plain("No reading", most);
            return page.end(&words, right, line, look.soft);
        }
    };
    let start = page.end(&words, right, line, look.of(zone));
    if zone > 0 { page.warn(start, line, look.zones[zone]) } else { start }
}

/// The rows of the large one: name, bar, number, and a column for the use.
fn table(page: &mut Page, top: f32, values: &[Chosen], heat: &Heat, look: &Look, [w, h]: [f32; 2]) {
    if values.is_empty() {
        return;
    }
    // Where the use ends. A wider card has longer bars.
    let (full, long) = (w - PAD, w - 280.0);
    let step = ((h - PAD - top) / values.len() as f32).clamp(19.0, 30.0);
    // Without HWiNFO the use is all that anybody knows, whatever was chosen.
    let used = |c: &Chosen| c.used(heat).filter(|_| c.1 != Mode::Degrees);
    if values.iter().any(|c| used(c).is_some()) {
        let (words, right) = (page.plain("Used", page.px(60.0)), page.px(full));
        page.end(&words, right, [top - 20.0, look::TEXT[1]], look.soft);
    }
    for (n, c) in values.iter().enumerate() {
        let line = [top + step * n as f32, step];
        page.put(&page.plain(&c.name(), page.px(BARS - PAD - 8.0)), page.px(PAD), line, look.text);
        number(page, *c, heat, look, page.px(w - NUMBERS), line, false);
        let bar = match c.now(heat) {
            Now::Degrees(d, zone) => Some((share(*c, d), zone)),
            _ => used(c).map(|u| (u as f32 / 100.0, 0)),
        };
        if let Some((share, zone)) = bar {
            page.bar([BARS, line[0] + step / 2.0 - 2.0, long, 4.0], share, look, look.zones[zone]);
        }
        if let Some(u) = used(c) {
            let (words, right) = (page.plain(&format!("{u}%"), page.px(60.0)), page.px(full));
            page.end(&words, right, line, look.soft);
        }
    }
}

/// The lowest and the highest number of an hour.
fn ends(hour: &[Option<i32>]) -> Option<[i32; 2]> {
    let all = || hour.iter().flatten().copied();
    Some([all().min()?, all().max()?])
}

/// The last hour as a line in this box, now at its right end. It has a gap where nobody read. At the right are its highest and its lowest number, and
/// 26 points more below it what the ends mean.
fn line(page: &mut Page, [x, y, w, h]: [f32; 4], hour: &[Option<i32>], c: Chosen, heat: &Heat, look: &Look) {
    let Some([low, high]) = ends(hour) else { return };
    // At least 20 from top to bottom, or a calm hour would look like a wild one.
    let span = (high - low).max(20) as f32;
    let least = (low + high) as f32 / 2.0 - span / 2.0;
    let (sign, zone) = match c.now(heat) {
        Now::Degrees(_, zone) => ("°", zone),
        _ => ("%", 0),
    };
    let wide = w - ENDS;
    let up = |v: f32| y + h - (v - least) / span * h;
    let place = |n: usize, v: i32| [x + (heat::HOUR - hour.len() + n) as f32 / (heat::HOUR - 1) as f32 * (wide - 4.0), up(v as f32)].map(|v| v * page.scale);
    let mut all: Vec<Vec<[f32; 2]>> = vec![vec![]];
    for (n, v) in hour.iter().enumerate() {
        match v {
            Some(v) => all.last_mut().expect("never empty").push(place(n, *v)),
            None => all.push(vec![]),
        }
    }
    let (now, colour) = (hour.last().copied().flatten().map(|v| place(hour.len() - 1, v)), look.zones[zone]);
    all.iter().filter(|part| !part.is_empty()).for_each(|part| page.p.line(part, 2.0 * page.scale, colour));
    if let Some([cx, cy]) = now {
        let r = 4.0 * page.scale;
        page.p.round_box([(cx - r).round() as i32, (cy - r).round() as i32, (2.0 * r).round() as i32, (2.0 * r).round() as i32], r, |_| colour);
    }
    let right = page.px(x + w);
    let first = up(high as f32) - 10.0;
    let second = (up(low as f32) - 10.0).max(first + 18.0);
    for (v, top) in [(high, first), (low, second)].into_iter().take(1 + (low != high) as usize) {
        let words = page.plain(&format!("{v}{sign}"), page.px(ENDS));
        page.end(&words, right, [top, look::TEXT[1]], look.soft);
    }
    let (left, now) = (page.plain("Last hour", page.px(wide)), page.plain("Now", page.px(wide)));
    let under = [y + h + 6.0, look::TEXT[1]];
    page.put(&left, page.px(x), under, look.soft);
    page.end(&now, page.px(x + wide), under, look.soft);
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::piece::Piece;
    use crate::heat::{tests::invented, Numbers};
    use serde_json::json;

    const ALL: [Chosen; 5] = [Chosen(0, Mode::Both), Chosen(1, Mode::Both), Chosen(2, Mode::Both), Chosen(3, Mode::Both), Chosen(4, Mode::Degrees)];
    const COOL: Numbers = [[Some(62), Some(11)], [Some(49), Some(3)], [Some(44), Some(2)], [Some(47), Some(58)], [Some(51), None]];
    const OFF: Numbers = [[None, Some(11)], [None; 2], [None, Some(2)], [None, Some(58)], [None; 2]];
    /// What is as long as it can get, in every value.
    fn fullest() -> Heat {
        let most = [[Some(150), Some(100)]; 5];
        Heat { now: most, hour: vec![most; heat::HOUR], spots: [Some(150); 3], free: vec![('C', 999), ('D', 9999)] }
    }

    fn medium(values: &[Chosen], heat: &Heat, light: bool, scale: f32) -> Picture {
        Tile { size: Size::MEDIUM, values: values.to_vec(), hour: false }.draw(heat, light, scale, false)
    }

    /// Every value, this one first.
    fn from(first: usize, mode: Mode) -> Vec<Chosen> {
        (0..10).map(|n| (n + first) % 10).map(|n| Chosen(n, if has_use(n) { mode } else { Mode::Degrees })).collect()
    }

    const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

    /// How well a colour can be read on another one, from 1 to 21 (WCAG).
    fn contrast(a: u32, b: u32) -> f32 {
        let bright = |c: u32| {
            [(16, 0.2126), (8, 0.7152), (0, 0.0722)].into_iter().fold(0.05, |sum, (s, part)| {
                let v = (c >> s & 255) as f32 / 255.0;
                sum + part * if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            })
        };
        let (a, b) = (bright(a), bright(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_text_can_be_read_in_dark_and_in_light() {
        for look in [&DARK, &LIGHT] {
            for colour in look.zones.into_iter().chain([look.text, look.soft]) {
                assert!(contrast(colour, look.solid) >= 4.5, "{colour:x} on {:x}: {}", look.solid, contrast(colour, look.solid));
            }
            assert!(contrast(look.track, look.solid) >= 2.0);
        }
    }

    #[test]
    fn only_known_values_are_read() {
        let read = |k: &str, m: &str| Chosen::read(&json!({"k": k, "m": m}));
        assert_eq!([read("cpu", "b"), read("ssd", "t"), read("mem", "u")], [Some(Chosen(0, Mode::Both)), Some(Chosen(2, Mode::Degrees)), Some(Chosen(3, Mode::Use))]);
        assert_eq!([read("fan", "t"), read("cpu", "x"), Chosen::read(&json!(7))], [None; 3]);
    }

    /// The columns (or, with `across` false, the rows) of a piece in which something stands on the ground colour.
    fn ink(p: &Picture, look: &Look, [x, y, w, h]: [i32; 4]) -> Option<[i32; 4]> {
        let on = |col: i32, row: i32| p.px[(row * p.w + col) as usize] != look.solid;
        let all = || (y..y + h).flat_map(|row| (x..x + w).map(move |col| (col, row))).filter(|(col, row)| on(*col, *row));
        Some([all().map(|a| a.0).min()?, all().map(|a| a.1).min()?, all().map(|a| a.0).max()?, all().map(|a| a.1).max()?])
    }

    #[test]
    fn nothing_leaves_its_side_or_touches_the_edge() {
        let heats = [invented(COOL), invented(OFF), fullest(), invented([[None; 2]; 5]), Heat::default()];
        let own = [Size(168, 300), Size(240, 200), Size(328, 240), Size(600, 328), Size(400, 700)];
        for (scale, size) in [1.0, 1.25, 1.5].into_iter().flat_map(|s| [Size::SMALL, Size::MEDIUM, Size::LARGE].into_iter().chain(own).map(move |size| (s, size))) {
            let px = |v: f32| (v * scale).round() as i32;
            let [w, h] = size.points().map(px);
            for (n, heat) in heats.iter().enumerate() {
                for (first, mode, light) in (0..10).map(|n| if n % 2 == 0 { (n, Mode::Both, false) } else { (n, Mode::Use, true) }) {
                    for (many, quiet, hour) in [(10, false, true), (10, true, false), (3, false, false), (1, n == 3, true)] {
                        let tile = Tile { size, values: from(first, mode)[..many].to_vec(), hour };
                        let what = format!("heat {n}, quiet {quiet}, {tile:?} at {scale}");
                        let p = tile.draw(heat, light, scale, quiet);
                        let look = if light { &LIGHT } else { &DARK };
                        assert_eq!([p.w, p.h], [w, h]);
                        let edge = px(4.0);
                        let [_, top, _, bottom] = ink(&p, look, [px(24.0), edge, w - px(48.0), h - 2 * edge]).expect("something to see");
                        assert!(top >= px(14.0) && bottom <= h - px(11.0), "{what}: {top} to {bottom}");
                        let [left, _, right, _] = ink(&p, look, [edge, px(24.0), w - 2 * edge, h - px(48.0)]).expect("something to see");
                        assert!(left >= px(12.0) && right <= w - px(14.0), "{what}: {left} to {right}");
                        if size.step() == Step::Medium && (many > 1 || tile.chart(heat).is_some()) {
                            assert_eq!(ink(&p, look, [px(LEFT + PAD + 1.0), edge, px(6.0), h - 2 * edge]), None, "{what}: between the two sides");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn no_text_is_cut_off() {
        // A text that is cut ends with three dots. So with more room it would be wider.
        for scale in SCALES {
            let px = |v: f32| (v * scale).round() as i32;
            let (plain, strong) = (|t: &str| Words::new(t, look::TEXT[0] * scale, 9999).w, |t: &str| Words::strong(t, look::TEXT[0] * scale, 9999, false).w);
            // A row at the right side takes the longest name that has room beside its number.
            let row = |c: Chosen, number: i32| {
                let room = px(162.0) - number;
                let name = c.called(Font::Plain, room as f32 / scale - 12.0);
                assert!(plain(&name) <= room - px(8.0), "{name} at {scale}");
            };
            for (n, (name, word, _), zone) in heat::PARTS.into_iter().enumerate().flat_map(|(n, part)| heat::ZONES.map(|zone| (n, part, zone))) {
                row(Chosen(n as _, Mode::Both), strong(&format!("100% {word}")).max(px(16.0) + strong("150°")));
                assert!(plain(name) <= px(BARS - PAD - 8.0), "{name} in the large one at {scale}");
                assert!(strong(name) <= px(LEFT) && strong(zone) + plain(&format!(", 100% {word}")) <= px(LEFT), "{name}, {zone} at {scale}");
            }
            assert!(Words::strong("150", look::NUMBER[0] * scale, 9999, true).w + Words::new("°", look::NUMBER[0] * scale, 9999).w <= px(LEFT + 2.0), "three digits at {scale}");
            for n in 5..10 {
                let (name, number) = (Chosen(n, Mode::Degrees).name(), if n < 8 { "150°" } else { "9.9 TB" });
                assert!(strong(&name) <= px(LEFT) && plain(&name) <= px(BARS - PAD - 8.0), "{name} at {scale}");
                row(Chosen(n, Mode::Degrees), px(16.0) + strong(number));
            }
            for text in ["Warm from 90°", "104–150° last hour", "100–100% last hour", "Start it to see", "Windows does not", "HWiNFO does not", "send this value"] {
                assert!(plain(text) <= px(LEFT), "{text} at {scale}");
            }
            for [number, unit] in [0, 999, 1000, 10188, 10189, 900_000].map(room) {
                assert!(Words::strong(&number, look::NUMBER[0] * scale, 9999, true).w + px(3.0) + Words::new(&unit, look::NUMBER[0] * 0.4 * scale, 9999).w <= px(LEFT + 2.0), "{number} {unit} at {scale}");
            }
            // The narrow left side of the list, and the shortest name of each value in the smallest card.
            for number in ["150", "100"] {
                assert!(Words::strong(number, look::NUMBER[0] * scale, 9999, true).w + Words::new("°", look::NUMBER[0] * scale, 9999).w <= px(LIST[0] + 2.0), "{number} in the list at {scale}");
            }
            assert!((0..KEYS.len()).all(|n| strong(&Chosen(n, Mode::Degrees).called(Font::Strong, LIST[0])) <= px(LIST[0]) + 1), "the names in the list at {scale}");
            for (title, most) in [("HWiNFO is off", Size::LARGE.points()[0] - 2.0 * PAD), ("HWiNFO", LEFT), ("is off", LEFT)] {
                assert!(Words::strong(title, look::LARGE[0] * scale, 9999, false).w <= px(most), "{title} at {scale}");
            }
        }
    }

    /// The four small layouts, with the longest numbers: every piece inside the card, none over another, none cut.
    #[test]
    fn the_small_layouts_have_room_for_everything() {
        let sides = [64, 72, 95, 96, 111, 112, 155, 156, 167, 199, 200, 240, 400, 900];
        for heat in [invented(COOL), invented(OFF), fullest(), Heat::default()] {
            for (size, first) in sides.iter().flat_map(|w| sides.map(|h| Size(*w, h))).flat_map(|size| (0..10).map(move |n| (size, n))) {
                if !matches!(size.step(), Step::Mini | Step::Low | Step::Thin | Step::Word) {
                    continue;
                }
                let tile = Tile { size, values: from(first, Mode::Both), hour: true };
                let mut pieces = Pieces::default();
                pieces.brief(size, &tile.brief(&heat, false).unwrap());
                let [w, h] = size.points();
                let mut before: Vec<[f32; 4]> = vec![];
                for piece in &pieces.0 {
                    let at = match piece {
                        Piece::Text { font, text, x, y, most, ends, .. } => {
                            let wide = font.wide(text);
                            assert!(wide <= most + 1.0, "{size:?}: {text} gets dots");
                            let x = if *ends { x - wide } else { *x };
                            [x, *y, x + wide, y + font.size()[1]]
                        }
                        Piece::Bar { at, .. } | Piece::Mark(at) | Piece::Cover { at, .. } | Piece::Button { at, .. } => [at[0], at[1], at[0] + at[2], at[1] + at[3]],
                        Piece::Sign { at, .. } => [at[0], at[1], at[0] + 16.0, at[1] + 16.0],
                    };
                    assert!(at[0] >= 7.0 && at[1] >= 7.0 && at[2] <= w - 7.0 && at[3] <= h - 7.0, "{size:?}: {piece:?} leaves the card");
                    assert!(before.iter().all(|b| at[2] <= b[0] || b[2] <= at[0] || at[3] <= b[1] + 4.0 || b[3] <= at[1] + 4.0), "{size:?}: {piece:?} covers another one");
                    before.push(at);
                }
            }
        }
    }

    #[test]
    fn warm_is_told_by_more_than_the_colour() {
        let (cool, warm) = (invented(COOL), invented([COOL[0], [Some(78), Some(3)], COOL[2], COOL[3], COOL[4]]));
        for scale in SCALES {
            let row = [RIGHT, 16.0, 162.0, 24.0].map(|v: f32| (v * scale).round() as i32);
            let width = |heat: &Heat| {
                let p = medium(&ALL, heat, false, scale);
                (row[0]..row[0] + row[2]).filter(|x| ink(&p, &DARK, [*x, row[1], 1, row[3]]).is_some()).count()
            };
            assert!(width(&warm) >= width(&cool) + (8.0 * scale) as usize, "the triangle before the number, at {scale}");
            let p = medium(&ALL, &warm, false, scale);
            // Between two full pixels of a row nothing may shine through.
            let left = row[0] + row[2] - Words::strong("78°", look::TEXT[0] * scale, 999, false).w - (16.0 * scale).round() as i32;
            let full = |x: i32, y: i32| p.px[(y * p.w + x) as usize] >> 8 & 255 >= (DARK.zones[1] >> 8 & 255) - 16; // green: 29 on the ground, 179 when full
            let holes = (row[1]..row[1] + row[3]).filter(|y| {
                let on: Vec<i32> = (left..left + (look::TEXT[0] * scale) as i32).filter(|x| full(*x, *y)).collect();
                on.last().is_some_and(|last| last - on[0] + 1 != on.len() as i32)
            });
            assert!((left..left + (look::TEXT[0] * scale) as i32).any(|x| full(x, row[1] + row[3] / 2)), "this is where it is, at {scale}");
            assert_eq!(holes.count(), 0, "the triangle is full, at {scale}");
        }
    }

    #[test]
    fn the_corners_are_open_and_an_empty_choice_is_no_crash() {
        for values in [&[][..], &ALL[..1], &ALL[..3]] {
            let p = medium(values, &Heat::default(), true, 1.5);
            assert_eq!([p.px[0], p.px[p.w as usize - 1], p.px[p.px.len() - 1]], [0; 3], "the wallpaper is seen there");
            assert_eq!(p.px[(p.h / 2 * p.w + p.w - 4) as usize], LIGHT.solid);
        }
    }

    #[test]
    fn the_names_and_limits_are_those_of_the_panel() {
        let more: Vec<String> = invented(COOL).more().into_iter().map(|m| m.0).collect();
        assert_eq!((5..10).map(|n| Chosen(n, Mode::Degrees).name()).collect::<Vec<_>>(), more);
        let heat = Heat { spots: [Some(89), Some(90), Some(80)], ..invented(COOL) };
        let zone = |n| if let Now::Degrees(_, zone) = Chosen(n, Mode::Degrees).now(&heat) { zone } else { 9 };
        assert_eq!([zone(5), zone(6), zone(7)], [0, 1, 2]);
    }

    #[test]
    fn in_words_it_says_all_that_it_shows() {
        let tile = |size, values: &[Chosen], hour| Tile { size, values: values.to_vec(), hour };
        let mut heat = invented(COOL);
        heat.free = vec![('C', 12), ('D', 1536)];
        let all = [ALL[0], Chosen(1, Mode::Degrees), Chosen(2, Mode::Use), Chosen(5, Mode::Degrees), Chosen(8, Mode::Degrees), Chosen(9, Mode::Degrees)];
        let words = "Processor 62 °C, cool, 11% used. Graphics card 49 °C, cool. SSD 2% busy. Graphics hot spot 52 °C, cool. Free on C 12 GB, almost full";
        assert_eq!(tile(Size::MEDIUM, &all, false).words(&heat, false), words, "the sixth has no room, so it is not told");
        assert_eq!(tile(Size::LARGE, &all, false).words(&heat, false), format!("{words}. Free on D 1.5 TB"));
        let [low, high] = ends(&ALL[0].hour(&heat).unwrap()).unwrap();
        assert_eq!(tile(Size::SMALL, &all, true).words(&heat, false), format!("Processor 62 °C, cool, 11% used. Last hour {low} to {high} °C"));
        assert_eq!(tile(Size::SMALL, &all, true).words(&invented(OFF), false), "HWiNFO is off. Start it to see temperatures. Processor 11% used");
        assert_eq!(tile(Size::SMALL, &all[1..], false).words(&invented(OFF), true), "Graphics card no reading");
    }

    #[test]
    fn a_new_one_shows_what_this_computer_can_tell() {
        let fresh = |size, heat: &Heat| Tile::fresh(size, heat).values;
        assert_eq!(fresh(Size::MEDIUM, &invented(COOL)), ALL);
        assert_eq!(fresh(Size::SMALL, &invented(COOL)), ALL[..1]);
        let off = fresh(Size::LARGE, &invented(OFF));
        assert_eq!(off, [Chosen(0, Mode::Use), Chosen(2, Mode::Use), Chosen(3, Mode::Use), Chosen(8, Mode::Degrees), Chosen(9, Mode::Degrees)], "nothing that says no reading");
        assert!(SIZES.iter().all(|s| !Tile::fresh(s.0, &invented(OFF)).off(&invented(OFF))), "so it does not ask for HWiNFO");
        assert_eq!(fresh(Size::SMALL, &Heat::default()), ALL[..1], "nobody knows anything: no crash");
        assert_eq!(offered(&invented(OFF), &[Chosen(5, Mode::Degrees)]), [0, 2, 3, 5, 8, 9], "what is chosen stays in the list");
    }

    /// PICS=folder, and SystemUsesLightTheme=1 for the light ones. One picture for each scale, all cases beside each other, on the colours of a wallpaper.
    #[test]
    #[ignore]
    fn pictures_of_the_tile() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let light = std::env::var("SystemUsesLightTheme").is_ok_and(|v| v == "1");
        let hot: Numbers = [[Some(82), Some(64)], [Some(86), Some(97)], COOL[2], [Some(72), Some(58)], COOL[4]];
        let missing: Numbers = [[None, Some(14)], [Some(47), None], [None; 2], COOL[3], [None; 2]];
        let full = Heat { free: vec![('C', 12), ('D', 1094)], ..invented(COOL) };
        let all = from(0, Mode::Both);
        // The values, the numbers, the last hour, and whether another one tells already that HWiNFO is off.
        let cases: [(&[Chosen], Heat, bool, bool); 10] = [
            (&all[..5], invented(COOL), true, false),
            (&all, invented(hot), false, false),
            (&all, fullest(), true, false),
            (&all, invented(OFF), true, false),
            (&all, invented(OFF), true, true),
            (&all, invented(missing), false, false),
            (&all[..1], invented(COOL), true, false),
            (&[Chosen(8, Mode::Degrees), Chosen(9, Mode::Degrees), Chosen(5, Mode::Degrees)], full, true, false),
            (&[Chosen(3, Mode::Use), Chosen(0, Mode::Use), ALL[2]], invented(COOL), true, false),
            (&all[..3], Heat::default(), false, false),
        ];
        for scale in [1.0, 1.5] {
            let gap = (16.0 * scale) as i32;
            let [_, s, m, l] = SIZES.map(|size| size.0.points().map(|v| (v * scale).round() as i32));
            // The small and the medium one stand above each other, left of the large one.
            let (wide, high) = (m[0] + l[0] + 3 * gap, l[1] + gap);
            let mut sheet = Picture::new(wide * 3, high * 4 + gap);
            let (w, h) = (sheet.w, sheet.h);
            sheet.px.iter_mut().enumerate().for_each(|(n, c)| *c = 0xff00_0000 | (90 + n as i32 % w * 120 / w) as u32 * 0x1_0000 | (130 - n as i32 / w * 60 / h) as u32 * 0x101);
            for (n, (values, heat, hour, quiet)) in cases.iter().enumerate() {
                let (x, y) = (gap + n as i32 % 3 * wide, gap + n as i32 / 3 * high);
                let tile = |size| Tile { size, values: values.to_vec(), hour: *hour }.draw(heat, light, scale, *quiet);
                sheet.put(&tile(Size::SMALL), x, y);
                sheet.put(&tile(Size::MEDIUM), x, y + s[1] + gap);
                sheet.put(&tile(Size::LARGE), x + m[0] + gap, y);
            }
            crate::glass::tests::save(&folder.join(format!("tile-{}{}.bmp", if light { "light-" } else { "" }, (scale * 100.0) as i32)), &sheet);
        }
    }
}
