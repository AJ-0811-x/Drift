//! "Edit": what one widget shows, its size, and whether it stays on top. "Shows" and "Size" open their own list, one at a time. Every change is told
//! to the host at once, so the widget itself is the preview and nothing has to be saved.
use super::{
    pen::{corner, rect, Pen},
    sheet::{Kind, Sheet},
    sign::Sign,
    size::Step,
    tile::{has_use, offered, Chosen, Mode, Size, Tile, SIZES},
    Card,
};
use crate::{
    draw::Picture,
    glass::{Colours, Screen},
    heat::Heat,
    look,
    news::News,
    signs::Signs,
    widgets::{Area, Event, Want, Widget},
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Instant};

const WIDE: f32 = 256.0;
const LEFT: f32 = 16.0;
/// Around every row.
const PAD: f32 = look::AROUND_SMALL;
/// Title and cross, with the space below them.
const HEAD: f32 = look::CROSS_PLATE + look::SPACES[0];
const ROW: f32 = look::ROW;
/// The most that the words at the right of a row take.
const VALUE_WIDE: f32 = 130.0;
/// Where the words of a list begin: behind the sign of what is chosen.
const INDENT: f32 = 40.0;
/// Between two parts of a list there is only space.
const RULE: f32 = look::SPACES[1];
/// The most lines of a list at once. With more, the last line says how many follow, and the wheel or a click on it brings them.
const LINES: usize = 6;
/// shortcut: with more projects than this the rest shows by itself and cannot be switched off; areas further apart then.
const MOST: usize = 20;

/// The areas. A value has two: its line, and its grip after it.
const CLOSE: u32 = 0;
const SHOWS: u32 = 1;
const SIZE: u32 = 2;
const ON_TOP: u32 = 3;
const MORE: u32 = 4;
const SIZE_IS: u32 = 10;
const IN_USE: u32 = 20;
const LAST_HOUR: u32 = 21;
/// The two choices of `Sheet::on` as hooks, and the first one as "this or that".
const HOOK: u32 = 22;
const EITHER: u32 = 24;
const PROJECT: u32 = 30;
const VALUE: u32 = 50;

/// What is edited. The names of the projects are those with an agent now, and those that were switched off.
enum What {
    Temps { heat: Arc<Heat>, tile: Tile, tried: Option<usize> },
    Other { sheet: Sheet, projects: Vec<String>, calendar: bool },
}
use What::*;

pub struct Edit {
    what: What,
    top: bool,
    /// Others would see it while the screen is shared, so it names no project.
    bare: bool,
    /// The list that is open: SHOWS, SIZE or none.
    open: Option<u32>,
    /// How many of its lines are above the first one that shows.
    from: usize,
    /// The wheel since the last whole line.
    turned: i32,
    /// The value that was chosen when the list opened. It stays the first line of a small one, so nothing jumps.
    first: usize,
    hover: Option<u32>,
    down: Option<u32>,
    /// A value was moved since the button went down.
    moved: bool,
}

enum Line {
    /// Its area, its words, whether it is on, and whether only one of them can be.
    Hook(u32, String, bool),
    /// A value, and whether there is room for it in this size.
    Value(usize, bool),
    Rule,
    Note(&'static str),
    /// How many follow below.
    More(usize),
}

/// Small ones show one thing, so there one takes the place of the other.
fn one(size: Size) -> bool {
    matches!(size.step(), Step::Mini | Step::Low | Step::Word | Step::Small)
}

fn known(heat: &Heat, c: &Chosen) -> bool {
    has_use(c.0) && heat.now.get(c.0).is_some_and(|now| now[0].is_some())
}

/// Whether "How busy, in %" is on. None when that changes nothing.
fn busy(heat: &Heat, tile: &Tile) -> Option<bool> {
    let most = if one(tile.size) { 1 } else { usize::MAX };
    let mut all = tile.values.iter().take(most).filter(|c| known(heat, c)).peekable();
    all.peek()?;
    Some(all.any(|c| c.1 != Mode::Degrees))
}

/// A click on a value.
fn choose(heat: &Heat, tile: &mut Tile, tried: &mut Option<usize>, n: usize) {
    let degrees = !has_use(n) || busy(heat, tile) == Some(false) && known(heat, &Chosen(n, Mode::Both));
    let (new, small) = (Chosen(n, if degrees { Mode::Degrees } else { Mode::Both }), one(tile.size));
    let values = &mut tile.values;
    match values.iter().position(|c| c.0 == n) {
        Some(0) if small => {}
        at if small => {
            // One that was only looked at goes again, and those chosen for a bigger size stay.
            let kept = at.map(|at| values.remove(at));
            if values.len() == 1 && kept.is_none() || tried.is_some_and(|t| t == values[0].0) {
                values.remove(0);
            }
            *tried = kept.is_none().then_some(n);
            values.insert(0, kept.unwrap_or(new));
        }
        Some(_) if values.len() == 1 => {} // one stays, or there would be nothing to see
        Some(at) => drop(values.remove(at)),
        None => values.push(new),
    }
}

impl Edit {
    pub fn new(card: Card, top: bool, heat: Arc<Heat>, news: &News, bare: bool) -> Edit {
        let what = match card {
            Card::Heat(tile) => Temps { heat, tile, tried: None },
            Card::News(sheet) => Other { projects: sheet.skip.iter().filter(|_| !bare).take(MOST).cloned().collect(), calendar: news.calendar, sheet },
        };
        let mut new = Edit { what, top, bare, open: None, from: 0, turned: 0, first: 0, hover: None, down: None, moved: false };
        new.take(news);
        if let Other { projects, sheet, .. } = &mut new.what {
            projects.sort_by_key(|p| (sheet.skip.contains(p), p.to_lowercase()));
        }
        new
    }

    /// Takes new projects. One that ends keeps its line until this closes, so nothing jumps. True when there is something new.
    fn take(&mut self, news: &News) -> bool {
        let Other { projects, calendar, .. } = &mut self.what else { return false };
        let before = (projects.len(), *calendar);
        *calendar = news.calendar;
        for a in news.agents.iter().flatten() {
            if !self.bare && projects.len() < MOST && !projects.contains(&a.name) {
                projects.push(a.name.clone());
            }
        }
        before != (projects.len(), *calendar)
    }

    fn size_now(&self) -> Size {
        match &self.what {
            Temps { tile, .. } => tile.size,
            Other { sheet, .. } => sheet.size,
        }
    }

    fn title(&self) -> &'static str {
        match &self.what {
            Temps { .. } => "Temperatures",
            Other { sheet, .. } => sheet.names().1,
        }
    }

    /// One that says too little for the large size.
    fn small(&self) -> bool {
        matches!(&self.what, Other { sheet, .. } if matches!(sheet.kind, Kind::Music | Kind::Timer | Kind::Battery))
    }

    /// What stands at the right of "Shows".
    fn shows(&self) -> Option<String> {
        match &self.what {
            Temps { tile, .. } => Some(match &tile.values[..] {
                [first, rest @ ..] if rest.is_empty() || one(tile.size) => Chosen(first.0, Mode::Degrees).name(),
                all => format!("{} values", all.len()),
            }),
            Other { sheet, .. } => match sheet.kind {
                Kind::Agents => Some(if sheet.skip.is_empty() { "All projects" } else { "Some projects" }.into()),
                Kind::Limit => one(sheet.size).then(|| ["5 hours", "Week"][sheet.on[0] as usize].into()),
                Kind::Today => Some(["12 hours", "24 hours"][sheet.on[0] as usize].into()),
                _ => None,
            },
        }
    }

    /// The lines of the list that is open.
    fn lines(&self) -> Vec<Line> {
        let size = self.size_now();
        if self.open == Some(SIZE) {
            return SIZES.iter().enumerate().filter(|(_, s)| s.0 != Size::LARGE || !self.small()).map(|(n, s)| Line::Hook(SIZE_IS + n as u32, s.2.into(), s.0 == size)).collect();
        }
        if self.open.is_none() {
            return vec![];
        }
        let mut all = vec![];
        match &self.what {
            Temps { heat, tile, .. } => {
                // The chosen ones first, in their order.
                let (mut every, seen) = (offered(heat, &tile.values), tile.seen(heat, false).len());
                let place = |n: usize| tile.values.iter().position(|c| c.0 == n);
                if one(size) {
                    every.sort_by_key(|n| *n != self.first);
                    all.extend(every.into_iter().map(|n| Line::Value(n, true)));
                } else {
                    all.extend(tile.values.iter().enumerate().map(|(at, c)| Line::Value(c.0, at < seen)));
                    all.extend(every.into_iter().filter(|n| place(*n).is_none()).map(|n| Line::Value(n, true)));
                }
                if !one(size) && seen < tile.values.len() {
                    all.push(Line::Note("There is no room for the grey ones"));
                }
                let (busy, hour) = (busy(heat, tile), size.step() == Step::Large && tile.values.first().is_some_and(|c| c.0 < 5));
                if busy.is_some() || hour {
                    all.push(Line::Rule);
                }
                all.extend(busy.map(|on| Line::Hook(IN_USE, "How busy, in %".into(), on)));
                if hour {
                    all.push(Line::Hook(LAST_HOUR, "Last hour".into(), tile.hour));
                }
            }
            Other { sheet, projects, calendar } => match sheet.kind {
                Kind::Agents => {
                    all.extend(projects.iter().enumerate().map(|(n, name)| Line::Hook(PROJECT + n as u32, name.clone(), !sheet.skip.contains(name))));
                    if !projects.is_empty() {
                        all.push(Line::Rule);
                    }
                    all.push(Line::Hook(HOOK, "Finished agents".into(), sheet.on[0]));
                    if size.step() == Step::Large {
                        all.push(Line::Hook(HOOK + 1, "What each one works on".into(), sheet.on[1]));
                    }
                }
                Kind::Limit => all.extend(["5 hours", "Week"].iter().enumerate().map(|(n, text)| Line::Hook(EITHER + n as u32, (*text).into(), sheet.on[0] == (n == 1)))),
                Kind::Today => {
                    all.extend(["12 hours", "24 hours"].iter().enumerate().map(|(n, text)| Line::Hook(EITHER + n as u32, (*text).into(), sheet.on[0] == (n == 1))));
                    all.push(Line::Rule);
                    all.push(if *calendar { Line::Hook(HOOK + 1, "Names of meetings".into(), sheet.on[1]) } else { Line::Note("For meetings, add a calendar") });
                }
                _ => {}
            },
        }
        all
    }

    /// How many lines can be above the first one that shows.
    fn last(&self) -> usize {
        let all = self.lines().iter().filter(|l| !matches!(l, Line::Rule)).count();
        if all > LINES { all + 1 - LINES } else { 0 }
    }

    /// The lines that show now.
    fn seen(&self) -> Vec<Line> {
        let (mut all, last, mut at) = (self.lines(), self.last(), 0);
        if last > 0 {
            let from = self.from.min(last);
            let to = from + LINES - 1;
            all.retain(|l| {
                let rule = matches!(l, Line::Rule);
                at += !rule as usize;
                if rule { at > from && at < to } else { at > from && at <= to }
            });
            all.push(Line::More(last - from));
        }
        all
    }

    /// Goes through the list, and stops at its ends.
    fn scroll(&mut self, by: i32) {
        self.from = self.from.min(self.last()).saturating_add_signed(by as isize).min(self.last());
    }

    /// A value that was just chosen goes up to the others, and the list goes with it.
    fn show(&mut self, n: usize) {
        if self.place(n).1.is_some() {
            if let Some(at) = self.lines().iter().position(|l| matches!(l, Line::Value(v, _) if *v == n)) {
                self.from = self.from.min(at).max((at + 2).saturating_sub(LINES));
            }
        }
    }

    /// Lower lines where the screen is not high.
    fn step(&self, s: &Screen) -> f32 {
        let rest = 2.0 * PAD + HEAD + 3.0 * ROW + 2.0 * RULE;
        let free = (s.area[3] - s.area[1]) as f32 / s.scale - super::EDGE - super::foot() - rest;
        // A long list counts its thin space always, so that the lines stay as high while it turns.
        let lines = if self.last() > 0 { LINES + 1 } else { self.seen().len().max(1) };
        (free / lines as f32).clamp(24.0, ROW)
    }

    /// The rows with where they begin, and the same for the lines of the open list. And how high all of it is.
    fn plan(&self, s: &Screen) -> (Vec<(f32, u32)>, Vec<(f32, f32, Line)>, f32) {
        let (mut y, mut rows, mut lines, step) = (PAD + HEAD, vec![], vec![], self.step(s));
        for id in [SHOWS, SIZE, ON_TOP].into_iter().filter(|id| *id != SHOWS || self.shows().is_some()) {
            rows.push((y, id));
            y += ROW;
            if self.open == Some(id) {
                let begin = y;
                for line in self.seen() {
                    let high = if matches!(line, Line::Rule) { RULE } else { step };
                    if matches!(line, Line::More(_)) {
                        y = begin + (LINES - 1) as f32 * step + RULE; // always here, so the panel keeps its height
                    }
                    lines.push((y, high, line));
                    y += high;
                }
                y += RULE;
            }
        }
        (rows, lines, y + PAD)
    }

    fn told(&self) -> Want {
        let mut data = json!({"top": self.top});
        match &self.what {
            Temps { tile, .. } => tile.write(&mut data),
            Other { sheet, .. } => sheet.write(&mut data),
        }
        Want::Message { name: "set", data }
    }

    fn click(&mut self, id: u32) -> Want {
        match (id, &mut self.what) {
            (CLOSE, _) => return Want::Close,
            (SHOWS | SIZE, _) => {
                self.open = if self.open == Some(id) { None } else { Some(id) };
                (self.from, self.turned) = (0, 0);
                if let Temps { tile, .. } = &self.what {
                    self.first = tile.values.first().map_or(0, |c| c.0);
                }
                return Want::Resize;
            }
            (ON_TOP, _) => self.top = !self.top,
            (MORE, _) => {
                let end = self.from >= self.last();
                self.scroll(if end { i32::MIN } else { LINES as i32 - 1 });
                return Want::Redraw;
            }
            (SIZE_IS..IN_USE, what) => {
                let Some((size, ..)) = SIZES.get((id - SIZE_IS) as usize) else { return Want::Redraw };
                self.open = None;
                match what {
                    Temps { tile, tried, .. } => (tile.size, *tried) = (*size, None),
                    Other { sheet, .. } => sheet.size = *size,
                }
            }
            (IN_USE, Temps { heat, tile, .. }) => {
                let on = busy(heat, tile) != Some(true);
                tile.values.iter_mut().filter(|c| known(heat, c)).for_each(|c| c.1 = if on { Mode::Both } else { Mode::Degrees });
            }
            (LAST_HOUR, Temps { tile, .. }) => tile.hour = !tile.hour,
            (VALUE.., Temps { heat, tile, tried }) => {
                let n = ((id - VALUE) / 2) as usize;
                match tile.values.iter().position(|c| c.0 == n) {
                    _ if id % 2 == VALUE % 2 => choose(heat, tile, tried, n),
                    // For those who cannot drag: a click moves it up, and the first one down.
                    Some(at) if tile.values.len() > 1 => tile.values.swap(at, if at > 0 { at - 1 } else { 1 }),
                    _ => return Want::Redraw,
                }
            }
            (HOOK..EITHER, Other { sheet, .. }) => sheet.on[(id - HOOK) as usize] ^= true,
            (EITHER..PROJECT, Other { sheet, .. }) => sheet.on[0] = id > EITHER,
            (PROJECT..VALUE, Other { sheet, projects, .. }) => {
                let Some(name) = projects.get((id - PROJECT) as usize) else { return Want::Redraw };
                match sheet.skip.iter().position(|s| s == name) {
                    Some(at) => drop(sheet.skip.remove(at)),
                    None => sheet.skip.push(name.clone()),
                }
            }
            _ => return Want::Redraw,
        }
        if id >= VALUE {
            self.show(((id - VALUE) / 2) as usize);
        }
        self.told()
    }

    /// With a grip in the hand, the value goes to the line under the mouse.
    fn drag(&mut self, area: Option<u32>) {
        let Temps { tile, .. } = &mut self.what else { return };
        let place = |id: Option<u32>| id.filter(|id| *id >= VALUE).and_then(|id| tile.values.iter().position(|c| c.0 == ((id - VALUE) / 2) as usize));
        let (held, over) = (place(self.down.filter(|id| id % 2 != VALUE % 2)), place(area));
        if let (Some(from), Some(to)) = (held, over.filter(|to| Some(*to) != held)) {
            let value = tile.values.remove(from);
            tile.values.insert(to, value);
            self.moved = true;
        }
    }

    /// Whether the line of this value has a grip, and its place among the chosen ones.
    fn place(&self, n: usize) -> (bool, Option<usize>) {
        let Temps { tile, .. } = &self.what else { return (false, None) };
        let (one, at) = (one(tile.size), tile.values.iter().position(|c| c.0 == n));
        (!one && at.is_some() && tile.values.len() > 1, at.filter(|at| !one || *at == 0))
    }
}

/// All of a row can be clicked.
fn line(y: f32, high: f32) -> [f32; 4] {
    [PAD, y, WIDE - 2.0 * PAD, high]
}

fn more(n: usize) -> String {
    if n > 0 { format!("{n} more") } else { "Back to the top".into() }
}

fn grip(y: f32, high: f32) -> [f32; 4] {
    [WIDE - PAD - 28.0, y, 28.0, high]
}

impl Widget for Edit {
    fn update(&mut self, signs: &Signs, _now: Instant) -> Result<Want, String> {
        if let Some(news) = &signs.news {
            if self.take(news) {
                return Ok(Want::Resize);
            }
        }
        let before = self.lines().len();
        let (Temps { heat, .. }, Some(new)) = (&mut self.what, &signs.heat) else { return Ok(Want::Nothing) };
        if Arc::ptr_eq(new, heat) {
            return Ok(Want::Nothing);
        }
        *heat = new.clone();
        Ok(if self.lines().len() == before { Want::Nothing } else { Want::Resize })
    }

    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => {
                self.hover = area;
                self.drag(area);
            }
            Event::Wheel(by) => {
                // Three lines for a notch, and a touchpad sends less than a notch at once.
                self.turned -= by;
                self.scroll(self.turned / 40);
                self.turned %= 40;
            }
            Event::Press(id) => (self.down, self.hover, self.moved) = (Some(id), Some(id), false),
            Event::Release(area) => {
                let down = self.down.take();
                if std::mem::take(&mut self.moved) {
                    return Ok(self.told());
                }
                // A release without a press comes from a screen reader.
                if let Some(id) = area.filter(|id| down.is_none_or(|d| d == *id)) {
                    return Ok(self.click(id));
                }
            }
        }
        Ok(Want::Redraw)
    }

    fn round(&self) -> f32 {
        look::SMALL
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok([WIDE, self.plan(s).2].map(|v| s.px(v)))
    }

    /// The same as it tells the host.
    fn state(&self) -> Value {
        match self.told() {
            Want::Message { data, .. } => data,
            _ => Value::Null,
        }
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        let area = |id: u32, r: [f32; 4], name: String| Area { id, rect: rect(s, r), name };
        let on = |on: bool| if on { ", chosen" } else { "" };
        let (rows, lines, _) = self.plan(s);
        let mut all = vec![area(CLOSE, corner(WIDE), "Close".into())];
        for (y, id) in rows {
            let list = if self.open == Some(id) { ", list open" } else { ", opens a list" };
            all.push(match id {
                SHOWS => area(id, line(y, ROW), format!("Shows: {}{list}", self.shows().unwrap_or_default())),
                SIZE => area(id, line(y, ROW), format!("Size: {}{list}", self.size_now().name())),
                _ => area(id, line(y, ROW), format!("Always on top, {}", if self.top { "on" } else { "off" })),
            });
        }
        for (y, high, l) in lines {
            match l {
                Line::Hook(id, name, is) => all.push(area(id, line(y, high), format!("{name}{}", on(is)))),
                Line::Value(n, _) => {
                    let (id, name, (grips, at)) = (VALUE + 2 * n as u32, Chosen(n, Mode::Degrees).name(), self.place(n));
                    if grips {
                        all.push(area(id + 1, grip(y, high), format!("Move {name} {}", if at > Some(0) { "up" } else { "down" })));
                    }
                    all.push(area(id, line(y, high), format!("{name}{}", on(at.is_some()))));
                }
                Line::More(n) => all.push(area(MORE, line(y, high), more(n))),
                Line::Rule | Line::Note(_) => {}
            }
        }
        all
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let state = |id: u32| [self.hover, self.down].map(|now| now == Some(id));
        let mut pen = Pen { s, c, p, at };
        let (ink, soft) = (c.panel[0], pen.soft());
        let (rows, lines, _) = self.plan(s);
        pen.strong(self.title(), [LEFT, PAD, WIDE - LEFT - 48.0, look::CROSS_PLATE], 0.0, ink);
        pen.cross(corner(WIDE), state(CLOSE));
        for (y, id) in rows {
            pen.lit(line(y, ROW), look::ROW_SMALL, state(id));
            let (text, now) = match id {
                SHOWS => ("Shows", self.shows().unwrap_or_default()),
                SIZE => ("Size", SIZES.iter().find(|z| z.0 == self.size_now()).map_or("Own size", |z| z.2).into()),
                _ => {
                    pen.plain("Always on top", [LEFT, y, 160.0, ROW], 0.0, ink);
                    pen.switch([WIDE - LEFT - 40.0, y + 4.0], self.top);
                    continue;
                }
            };
            pen.plain(text, [LEFT, y, 76.0, ROW], 0.0, ink);
            pen.plain(&now, [WIDE - LEFT - 16.0 - VALUE_WIDE, y, VALUE_WIDE, ROW], 1.0, soft);
            pen.sign(Sign::Down, [WIDE - LEFT - 12.0, y + 10.0], 12.0, soft);
        }
        for (y, high, l) in lines {
            let (id, name, on, room, grips) = match l {
                Line::Rule => continue,
                Line::Note(text) => {
                    pen.text(text, look::TIMER[0], [LEFT, y, WIDE - 2.0 * LEFT, high], 0.0, soft);
                    continue;
                }
                Line::More(n) => (MORE, more(n), false, false, false),
                Line::Hook(id, name, on) => (id, name, on, true, false),
                Line::Value(n, room) => {
                    let (grips, at) = self.place(n);
                    (VALUE + 2 * n as u32, Chosen(n, Mode::Degrees).name(), at.is_some(), room, grips)
                }
            };
            let held = grips && self.down == Some(id + 1);
            pen.lit(line(y, high), look::ROW_SMALL, state(id).map(|now| now || held));
            if on {
                pen.sign(Sign::Check, [LEFT, y + (high - 14.0) / 2.0], 14.0, ink);
            }
            pen.plain(&name, [INDENT, y, WIDE - INDENT - if grips { 38.0 } else { LEFT }, high], 0.0, if room { ink } else { soft });
            if grips {
                pen.lit(grip(y, high), look::ROW_SMALL, state(id + 1));
                pen.grip(grip(y, high));
            }
        }
        Ok(())
    }

    fn words(&self) -> String {
        let shows = self.shows().map(|s| format!("It shows {s}. ")).unwrap_or_default();
        format!("{}. {shows}Size {}. {}", self.title(), self.size_now().name().to_lowercase(), if self.top { "Always on top" } else { "Behind your windows" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desk::{library::tests::sample, sheet::KINDS},
        draw::{over, Words},
        glass::{DARK, LIGHT},
        heat::tests::invented,
    };

    const S: Screen = Screen { id: 1, area: [0, 0, 1920, 1080], scale: 1.0 };
    const SCREENS: [([i32; 4], f32); 4] = [([0, 0, 1920, 1080], 1.0), ([0, 0, 1920, 1080], 1.5), ([0, 0, 1366, 768], 1.25), ([0, 0, 3840, 2160], 2.0)];

    fn heat() -> Arc<crate::heat::Heat> {
        invented([[Some(62), Some(11)], [Some(49), Some(3)], [Some(44), Some(2)], [Some(47), Some(58)], [Some(51), None]]).into()
    }

    fn temps(size: Size, values: &[usize]) -> Edit {
        let values = values.iter().map(|n| Chosen(*n, Mode::Degrees)).collect();
        let mut e = Edit::new(Card::Heat(Tile { size, values, hour: true }), false, heat(), &crate::news::News::default(), false);
        e.open = Some(SHOWS);
        e
    }

    fn sheet(kind: Kind, size: Size, bare: bool) -> Edit {
        Edit::new(Card::News(Sheet::fresh(kind, size, true)), false, heat(), &crate::news::News::sample(true), bare)
    }

    fn tile(e: &Edit) -> &Tile {
        let Temps { tile, .. } = &e.what else { panic!("temperatures") };
        tile
    }

    fn keys(e: &Edit) -> Vec<usize> {
        tile(e).values.iter().map(|c| c.0).collect()
    }

    fn click(w: &mut dyn Widget, id: u32) -> Want {
        w.event(Event::Press(id), Instant::now()).unwrap();
        w.event(Event::Release(Some(id)), Instant::now()).unwrap()
    }

    fn value(n: usize) -> u32 {
        VALUE + 2 * n as u32
    }

    /// As a person reads them.
    fn names(e: &Edit) -> Vec<String> {
        e.areas(&S).into_iter().map(|a| a.name).collect()
    }

    #[test]
    fn it_begins_short_and_opens_one_list_at_a_time() {
        let mut e = sheet(Kind::Today, Size::SMALL, false);
        assert_eq!(names(&e), ["Close", "Shows: 24 hours, opens a list", "Size: Small, opens a list", "Always on top, off"]);
        let short = e.size(&S).unwrap()[1];
        assert_eq!(click(&mut e, SHOWS), Want::Resize);
        assert_eq!(names(&e)[4..], ["12 hours", "24 hours, chosen", "Names of meetings, chosen"]);
        click(&mut e, SIZE);
        assert_eq!(names(&e)[4..], ["Mini", "Small, chosen", "Medium", "Large"]);
        assert!(matches!(click(&mut e, SIZE_IS + 2), Want::Message { name: "set", .. }));
        assert_eq!((e.open, e.size_now(), e.size(&S).unwrap()[1]), (None, Size::MEDIUM, short), "chosen, so the list goes");
        click(&mut e, SHOWS);
        click(&mut e, SHOWS);
        assert_eq!(e.open, None);
        assert_eq!(click(&mut e, CLOSE), Want::Close);
        assert!(!names(&sheet(Kind::Limit, Size::LARGE, false)).iter().any(|n| n.starts_with("Shows")), "nothing to choose, so no line");
    }

    #[test]
    fn values_are_chosen_moved_and_taken_away() {
        let mut e = temps(Size::MEDIUM, &[0, 1]);
        let Want::Message { name: "set", data } = click(&mut e, value(8)) else { panic!("no message") };
        assert_eq!(Tile::read(&data).as_ref(), Some(tile(&e)), "the host gets all of it");
        assert_eq!(keys(&e), [0, 1, 8]);
        click(&mut e, value(8) + 1);
        assert_eq!(keys(&e), [0, 8, 1], "one up");
        click(&mut e, value(0) + 1);
        assert_eq!(keys(&e), [8, 0, 1], "the first one down");
        click(&mut e, value(0) + 1);
        let now = Instant::now();
        e.event(Event::Press(value(1) + 1), now).unwrap();
        e.event(Event::Hover(Some(value(0))), now).unwrap();
        assert_eq!(keys(&e), [1, 0, 8], "dragged to the top");
        e.event(Event::Hover(Some(value(4))), now).unwrap();
        assert_eq!(keys(&e), [1, 0, 8], "not among those that are not chosen");
        assert!(matches!(e.event(Event::Release(None), now), Ok(Want::Message { name: "set", .. })), "told when it is let go");
        for n in [0, 1, 8] {
            click(&mut e, value(n));
        }
        assert_eq!(keys(&e), [8], "the last one stays");
    }

    #[test]
    fn a_small_one_has_one_value_and_keeps_the_others_for_later() {
        let mut e = temps(Size::MEDIUM, &[0, 1, 2]);
        click(&mut e, SIZE);
        click(&mut e, SIZE_IS + 1);
        click(&mut e, SHOWS);
        let order: Vec<_> = e.lines().iter().filter_map(|l| if let Line::Value(n, _) = l { Some(*n) } else { None }).collect();
        assert_eq!(order, (0..10).collect::<Vec<_>>(), "the chosen one first");
        for (n, then, why) in [(2, &[2, 0, 1][..], "first"), (9, &[9, 2, 0, 1], "nothing is lost"), (8, &[8, 2, 0, 1], "only looked at"), (9, &[9, 2, 0, 1], "back"), (9, &[9, 2, 0, 1], "it stays chosen")] {
            click(&mut e, value(n));
            assert_eq!(keys(&e), then, "{why}");
        }
        assert!(matches!(e.lines()[0], Line::Value(0, _)), "nothing jumps when another one is chosen");
        click(&mut e, SHOWS);
        click(&mut e, SHOWS);
        assert!(matches!(e.lines()[0], Line::Value(9, _)), "the chosen one first, the next time it opens");
        let mut one = temps(Size::MINI, &[0]);
        click(&mut one, value(1));
        assert_eq!(keys(&one), [1], "one for one");
    }

    #[test]
    fn a_long_list_shows_six_lines_and_the_wheel_brings_the_rest() {
        let (mut e, now) = (temps(Size::LARGE, &[3, 1]), Instant::now());
        let list = |e: &Edit| names(e)[4..].iter().filter(|n| !n.starts_with("Move")).cloned().collect::<Vec<_>>();
        let name = |n: usize| Chosen(n, Mode::Degrees).name();
        let low = Screen { area: [0, 0, 1366, 768], scale: 1.75, ..S };
        let (first, high) = (list(&e), [&S, &low].map(|s| e.size(s).unwrap()));
        assert_eq!((first.len(), &first[..2], first[5].as_str()), (LINES, &[name(3) + ", chosen", name(1) + ", chosen"][..], "7 more"), "ten values and two hooks");
        e.event(Event::Wheel(-30), now).unwrap();
        assert_eq!(list(&e), first, "less than a line");
        e.event(Event::Wheel(-10), now).unwrap();
        assert_eq!((&list(&e)[..4], list(&e)[5].as_str()), (&first[1..5], "6 more"));
        let mut met = first.clone();
        for _ in 0..3 {
            e.event(Event::Wheel(-120), now).unwrap();
            met.extend(list(&e));
            assert_eq!([&S, &low].map(|s| e.size(s).unwrap()), high, "the panel stays as high");
        }
        assert!((0..10).all(|n| met.iter().any(|m| m.starts_with(&name(n)))) && met.iter().any(|m| m == "Last hour, chosen"), "every line comes");
        assert_eq!(list(&e)[5], "Back to the top");
        e.event(Event::Wheel(-1200), now).unwrap();
        e.event(Event::Wheel(40), now).unwrap();
        assert_eq!(list(&e)[5], "1 more", "nothing is left over from beyond the end");
        e.event(Event::Wheel(i16::MAX as i32), now).unwrap();
        assert_eq!(list(&e), first);
        // Without a wheel: clicks on the last line.
        (0..2).for_each(|_| assert_eq!(click(&mut e, MORE), Want::Redraw));
        assert_eq!(list(&e)[5], "Back to the top");
        click(&mut e, MORE);
        assert_eq!(list(&e), first);
        click(&mut e, MORE);
        click(&mut e, value(9));
        assert!(list(&e).contains(&(name(9) + ", chosen")), "the list goes with what was chosen");
        click(&mut e, SHOWS);
        click(&mut e, SHOWS);
        assert_eq!(e.from, 0);
    }

    #[test]
    fn how_busy_and_the_last_hour_are_hooks_for_all_values() {
        let mut e = temps(Size::LARGE, &[0, 1, 4, 8]);
        click(&mut e, IN_USE);
        let modes = |e: &Edit| tile(e).values.iter().map(|c| c.1).collect::<Vec<_>>();
        assert_eq!(modes(&e), [Mode::Both, Mode::Both, Mode::Degrees, Mode::Degrees], "the mainboard is never busy");
        click(&mut e, value(2));
        assert_eq!(tile(&e).values[4].1, Mode::Both, "a new one is like the others");
        click(&mut e, IN_USE);
        click(&mut e, value(3));
        assert!(modes(&e).iter().all(|m| *m == Mode::Degrees));
        click(&mut e, LAST_HOUR);
        assert!(!tile(&e).hour);
        e.scroll(99);
        assert!(names(&e).contains(&"Last hour".to_string()) && !names(&temps(Size::MEDIUM, &[0])).iter().any(|n| n.starts_with("Last hour")));
        // Without HWiNFO there are no degrees: taking the % away would leave nothing.
        let off = crate::heat::Heat { now: [[None, Some(11)], [None; 2], [None, Some(2)], [None, Some(58)], [None; 2]], ..Default::default() };
        assert_eq!(busy(&off, tile(&e)), None);
    }

    #[test]
    fn every_choice_reaches_the_file_and_comes_back() {
        for (kind, ..) in KINDS {
            for (size, ..) in SIZES {
                for list in [SHOWS, SIZE] {
                    let all: Vec<u32> = { let mut e = sheet(kind, size, false); e.open = Some(list); e.areas(&S).iter().map(|a| a.id).collect() };
                    for id in all {
                        let mut e = sheet(kind, size, false);
                        e.open = Some(list);
                        if let Want::Message { name: "set", data } = click(&mut e, id) {
                            let Other { sheet, .. } = &e.what else { panic!() };
                            assert_eq!(Card::read(&data), Some(Card::News(sheet.clone())), "{kind:?} {id}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_project_goes_and_comes_back() {
        let mut e = sheet(Kind::Agents, Size::LARGE, false);
        click(&mut e, SHOWS);
        assert_eq!(names(&e)[4..8], ["Bakery website, chosen", "Garden planner, chosen", "Photo archive, chosen", "Recipe book, chosen"]);
        click(&mut e, PROJECT + 1);
        assert_eq!(e.shows().as_deref(), Some("Some projects"));
        let Other { sheet: now, .. } = &e.what else { panic!() };
        let (now, news) = (now.clone(), crate::news::News { agents: Some(vec![]), ..crate::news::News::sample(true) });
        assert_eq!(now.skip, ["Garden planner"]);
        let mut later = Edit::new(Card::News(now), false, heat(), &news, false);
        click(&mut later, SHOWS);
        assert_eq!(names(&later)[4], "Garden planner", "no agent there now: it can still come back");
        assert!(!e.take(&news), "and its line stays while this is open");
        click(&mut e, PROJECT + 1);
        assert_eq!(e.shows().as_deref(), Some("All projects"));
        let mut others = sheet(Kind::Agents, Size::LARGE, true);
        click(&mut others, SHOWS);
        assert!(!names(&others).iter().any(|n| n.contains("Garden")), "others would see it");
    }

    #[test]
    fn a_click_that_ends_beside_it_does_nothing() {
        let (mut e, now) = (temps(Size::LARGE, &[0]), Instant::now());
        e.event(Event::Press(ON_TOP), now).unwrap();
        assert_eq!(e.event(Event::Release(Some(CLOSE)), now), Ok(Want::Redraw));
        assert!(!e.top);
        assert_eq!(e.event(Event::Release(Some(ON_TOP)), now).map(|w| matches!(w, Want::Message { .. })), Ok(true), "a screen reader only lets go");
        assert!(e.top);
    }

    #[test]
    fn all_of_it_fits_on_the_screen_and_every_text_in_its_box() {
        for (area, scale) in SCREENS {
            let s = Screen { id: 1, area, scale };
            let mut all: Vec<Box<dyn Widget>> = vec![Box::new(sample(heat()))];
            for (size, ..) in SIZES {
                all.push(Box::new(temps(size, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9])));
                for (kind, ..) in KINDS {
                    for calendar in [true, false] {
                        let mut e = sheet(kind, size, false);
                        if let Other { projects, calendar: has, .. } = &mut e.what {
                            projects.resize(MOST, "A project with a very long name that nobody can read in one line".into());
                            *has = calendar;
                        }
                        e.open = Some(SHOWS);
                        all.push(Box::new(e));
                    }
                }
            }
            for w in all {
                let [wide, high] = w.size(&s).unwrap();
                assert!(wide <= area[2] && high <= area[3] - s.px(88.0), "{}: {wide} x {high} on {area:?} at {scale}", w.words());
                for a in w.areas(&s) {
                    let [x, y, w, h] = a.rect;
                    assert!(x >= 0 && y >= 0 && x + w <= wide && y + h <= high, "{} leaves the panel", a.name);
                    assert!(w.min(h) >= s.px(24.0) - 1, "{} is too small to hit: {w} x {h}", a.name);
                }
            }
            let fits = |text: &str, size: f32, most: f32| {
                let w = Words::new(text, size * scale, 9999).w;
                assert!(w <= s.px(most), "{text} at {scale}: {w} of {}", s.px(most));
            };
            (0..10).for_each(|n| fits(&Chosen(n, Mode::Degrees).name(), 14.0, 178.0));
            ["What each one works on", "Names of meetings", "How busy, in %"].iter().for_each(|t| fits(t, 14.0, 200.0));
            ["There is no room for the grey ones", "For meetings, add a calendar"].iter().for_each(|t| fits(t, 12.0, 224.0));
            ["Some projects", "Graphics card", "Own size", "10 values"].iter().for_each(|t| fits(t, 14.0, VALUE_WIDE));
        }
    }

    /// PICS=folder. The library and this panel, dark and light, at 100 and 150 %, and without see-through effects.
    #[test]
    #[ignore]
    fn pictures_of_the_panels() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        for (name, c, scale, plain) in [("dark", &DARK, 1.5, false), ("light", &LIGHT, 1.5, false), ("dark-plain-100", &DARK, 1.0, true), ("light-plain-100", &LIGHT, 1.0, true)] {
            let (s, gap) = (Screen { scale, area: [0, 0, 2880, 1800], ..S }, 24);
            let mut reordered = temps(Size::LARGE, &[1, 0, 3, 8]);
            (reordered.hover, reordered.down, reordered.top) = (Some(value(0) + 1), Some(value(0) + 1), true);
            let (mut closed, mut sizes, mut agents) = (temps(Size::SMALL, &[2, 0]), sheet(Kind::Limit, Size::SMALL, false), sheet(Kind::Agents, Size::LARGE, false));
            (closed.open, sizes.open, agents.open) = (None, Some(SIZE), Some(SHOWS));
            let all: [Box<dyn Widget>; 6] = [Box::new(temps(Size::MEDIUM, &[0, 1, 2, 3, 4, 8])), Box::new(reordered), Box::new(closed), Box::new(sizes), Box::new(agents), Box::new(sample(heat()))];
            let sizes: Vec<[i32; 2]> = all.iter().map(|w| w.size(&s).unwrap()).collect();
            let top = sizes[..5].iter().map(|z| z[1]).max().unwrap() + 2 * gap;
            let mut sheet = Picture::new((5 * (sizes[0][0] + gap) + gap).max(sizes[5][0] + 2 * gap), top + sizes[5][1] + gap);
            let (w, h) = (sheet.w, sheet.h);
            sheet.px.iter_mut().enumerate().for_each(|(n, c)| *c = 0xff00_0000 | (90 + n as i32 % w * 120 / w) as u32 * 0x1_0000 | (130 - n as i32 / w * 60 / h) as u32 * 0x101);
            for (n, widget) in all.iter().enumerate() {
                let ([w, h], [x, y]) = (sizes[n], if n < 5 { [gap + n as i32 * (sizes[0][0] + gap), gap] } else { [gap, top] });
                let glass = sheet.px[(y * sheet.w + x) as usize];
                sheet.round_box([x, y, w, h], widget.round() * scale, |_| if plain { c.plain } else { over(glass, c.tint, 1.0) });
                widget.draw(&s, c, &mut sheet, [x, y]).unwrap();
            }
            crate::glass::tests::save(&folder.join(format!("panels-{name}.bmp")), &sheet);
        }
    }
}
