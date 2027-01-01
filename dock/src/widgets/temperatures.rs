//! What the panel above the chip shows: for every part of the computer a ring for its temperature and one for its use. Opened with "Show more" it also has
//! a line for the last hour and the other numbers. A pin in the upper left corner keeps it open. A List in glass.rs is the window around it.
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Move, Screen},
    heat::{zone, Heat, HOUR, NONE, PARTS, ZONES},
    signs::Signs,
    widgets::{fields, Area, Entry, Event, Want, Widget},
};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    sync::Arc,
    time::{Duration, Instant},
};

// All sizes for a screen at 100 %.
const SIDE: f32 = 16.0;
const TOP: f32 = 10.0;
const HEAD: f32 = 20.0; // the names of the columns
const ROW: f32 = 43.0;
const RING: f32 = 38.0;
const WIDE: f32 = 3.5; // the line of a ring
const NAME: f32 = 98.0;
const COLUMN: f32 = 56.0; // of a ring
const LINE: f32 = 140.0;
const LOW: f32 = 28.0; // how high the line of the last hour can go
const GAP: f32 = 14.0;
const MORE: f32 = 20.0; // one row of the numbers below
/// How high the row at the lower end is that shows more or less.
const BUTTON: f32 = 30.0;
/// What the small panel says instead of NONE, which has no room there.
const SHORT: &str = "No temperatures from HWiNFO";
/// A ring starts at the lower left and ends at the lower right, as on a car.
const TURN: [f32; 2] = [135.0, 270.0];
/// Left, top, width, height of the pin.
const PIN: [f32; 4] = [8.0, 5.0, 26.0, 26.0];
/// The sign of the pin: an outline, and filled when pinned. Both fonts for signs have them.
const PINS: [&str; 2] = ["\u{e718}", "\u{e842}"];
/// How long the panel takes to grow or shrink, and a ring to its new number.
const GLIDE: Duration = Duration::from_millis(250);
/// The areas. REST is everything else: only with it does a press beside the buttons reach the widget, so that the release on a button after it is no click.
const MORE_ROW: u32 = 0;
const PIN_BUTTON: u32 = 1;
const REST: u32 = 2;

pub const ENTRY: Entry = Entry { id: "temperatures", name: "Temperatures and use", make };

fn make(config: &Value) -> Result<Box<dyn Widget>, String> {
    let fields = fields(config, &["open", "pinned"])?;
    let yes = |name: &str| fields.get(name).map_or(Ok(false), |v| v.as_bool().ok_or(format!("{name} is true or false")));
    let (open, pinned) = (yes("open")?, yes("pinned")?);
    let openness = Way::new(open as u8 as f32);
    Ok(Box::new(Temperatures { heat: None, open, pinned, hover: None, down: None, moves: true, openness, rings: Default::default(), added: Default::default() }))
}

struct Temperatures {
    heat: Option<Arc<Heat>>,
    /// With everything.
    open: bool,
    pinned: bool,
    /// The area under the mouse, and the one the button went down on.
    hover: Option<u32>,
    down: Option<u32>,
    /// What the last tick said about animations.
    moves: bool,
    /// From the small panel (0) to the big one (1).
    openness: Way,
    /// How full each ring is, 0 to 100, for every part and kind.
    rings: [[Way; 2]; PARTS.len()],
    added: Added,
}

/// What only the big panel has, drawn once at its big size, with the scale and the colours it was drawn for: the same for every step of a
/// glide, and its words take long to make. Emptied when the numbers change.
type Added = RefCell<Option<(f32, *const Colours, Picture)>>;

/// A value the widget shows on its way. It is moved on by `look` only, so that size and picture agree between two ticks.
#[derive(Default)]
struct Way {
    at: f32,
    to: f32,
    /// With the time of the last look.
    going: Option<(Move, Instant)>,
}

impl Way {
    fn new(value: f32) -> Way {
        Way { at: value, to: value, going: None }
    }

    fn go(&mut self, to: f32, now: Instant, moves: bool) {
        if !moves {
            *self = Way::new(to);
        } else if to != self.to {
            self.to = to;
            // From what was drawn last: by now it would be a bit further, perhaps already beyond the new number.
            let (going, seen) = self.going.get_or_insert_with(|| (Move::new_at(self.at, now), now));
            going.go_at(to, GLIDE + now.saturating_duration_since(*seen), *seen);
        }
    }

    /// True when it was on its way, also for the step that ends it.
    fn look(&mut self, now: Instant, moves: bool) -> bool {
        let Some((going, seen)) = &mut self.going else { return false };
        if moves && going.runs_at(now) {
            (self.at, *seen) = (going.look_at(now)[0], now);
        } else {
            *self = Way::new(self.to);
        }
        true
    }
}

impl Temperatures {
    fn heat(&self) -> Result<&Heat, String> {
        self.heat.as_deref().ok_or_else(|| "no numbers".into())
    }

    fn openness(&self) -> f32 {
        self.openness.at.clamp(0.0, 1.0)
    }
}

impl Widget for Temperatures {
    fn update(&mut self, signs: &Signs, now: Instant) -> Result<Want, String> {
        // Pinned, it waits with the last numbers, as after sleep. When they are switched off, the host takes it away.
        let Some(new) = &signs.heat else { return Ok(if self.pinned { Want::Nothing } else { Want::Close }) };
        if self.heat.as_ref().is_some_and(|old| Arc::ptr_eq(old, new)) {
            return Ok(Want::Nothing);
        }
        let plain = Screen { id: 0, area: [0; 4], scale: 1.0 };
        let resized = self.heat.as_ref().is_some_and(|old| size(&plain, old, self.openness()) != size(&plain, new, self.openness()));
        for (rings, values) in self.rings.iter_mut().zip(&new.now) {
            for (ring, value) in rings.iter_mut().zip(values) {
                match value {
                    Some(value) => ring.go((*value).clamp(0, 100) as f32, now, self.moves),
                    None => *ring = Way::default(),
                }
            }
        }
        self.heat = Some(new.clone());
        *self.added.get_mut() = None;
        Ok(if resized { Want::Resize } else { Want::Redraw })
    }

    fn tick(&mut self, now: Instant, moves: bool) -> Result<Want, String> {
        self.moves = moves;
        let resized = self.openness.look(now, moves);
        let filled = self.rings.iter_mut().flatten().fold(false, |any, ring| ring.look(now, moves) | any);
        Ok(if resized {
            Want::Resize
        } else if filled {
            Want::Redraw
        } else {
            Want::Nothing
        })
    }

    fn moving(&self) -> bool {
        self.openness.going.is_some() || self.rings.iter().flatten().any(|ring| ring.going.is_some())
    }

    fn event(&mut self, event: Event, now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => self.hover = area,
            Event::Press(id) => (self.down, self.hover) = (Some(id), Some(id)),
            // A release without a press counts too.
            Event::Release(area) => match (self.down.take(), area) {
                (down, Some(MORE_ROW)) if down.is_none_or(|d| d == MORE_ROW) => {
                    self.open = !self.open;
                    self.openness.go(self.open as u8 as f32, now, self.moves);
                    return Ok(Want::Resize);
                }
                (down, Some(PIN_BUTTON)) if down.is_none_or(|d| d == PIN_BUTTON) => self.pinned = !self.pinned,
                (None, _) => return Ok(Want::Nothing),
                _ => {}
            },
        }
        Ok(Want::Redraw)
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok(size(s, self.heat()?, self.openness()))
    }

    fn goal(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok(size(s, self.heat()?, self.open as u8 as f32))
    }

    fn state(&self) -> Value {
        let mut state = json!({ "open": self.open });
        if self.pinned {
            state["pinned"] = true.into();
        }
        state
    }

    /// The row at the lower end, the pin, and the rest.
    fn areas(&self, s: &Screen) -> Vec<Area> {
        let Ok([w, h]) = Widget::size(self, s) else { return vec![] };
        let pin = if self.pinned { "Unpin" } else { "Pin: keep this open" };
        vec![
            Area { id: MORE_ROW, rect: [0, h - s.px(BUTTON), w, s.px(BUTTON)], name: button(self.open).into() },
            Area { id: PIN_BUTTON, rect: PIN.map(|v| s.px(v)), name: pin.into() },
            Area { id: REST, rect: [0, 0, w, h], name: self.words() },
        ]
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let pressed = |id| self.down == Some(id) && self.hover == Some(id);
        let fills = self.rings.each_ref().map(|part| part.each_ref().map(|ring| ring.at.clamp(0.0, 100.0)));
        let row = [self.hover == Some(MORE_ROW), pressed(MORE_ROW)];
        draw_kept(s, self.heat()?, c, p, at, self.openness(), self.open, row, &fills, &self.added);

        let [x, y, w, h] = PIN.map(|v| s.px(v));
        let ground = [at[0] + x, at[1] + y, w, h];
        for _ in 0..(self.hover == Some(PIN_BUTTON)) as u8 + pressed(PIN_BUTTON) as u8 {
            p.round_box(ground, 8.0 * s.scale, |_| c.track);
        }
        let sign = Words::sign(PINS[self.pinned as usize], 14.0 * s.scale, w);
        sign.draw(p, ground[0] + (w - sign.w) / 2, ground[1] + (h - sign.h) / 2, c.panel[0]);
        Ok(())
    }

    fn words(&self) -> String {
        format!("Temperatures and use. {}", self.heat.as_ref().map_or_else(String::new, |heat| heat.words()))
    }
}

/// What the row at the lower end says.
fn button(open: bool) -> &'static str {
    ["Show more", "Show less"][open as usize]
}

/// 0 for the temperatures, 1 for the use: what the rings can show. The temperatures are left out when nobody knows one.
fn kinds(heat: &Heat) -> impl Iterator<Item = usize> + Clone {
    let told = heat.told();
    (0..2).filter(move |kind| *kind == 1 || told)
}

/// The parts somebody knows something about.
fn parts(heat: &Heat) -> Vec<usize> {
    (0..PARTS.len()).filter(|n| heat.now[*n] != [None; 2]).collect()
}

/// The height of the numbers below the rings, in rows of two.
fn extra(heat: &Heat) -> usize {
    heat.more().len().div_ceil(2)
}

/// How wide and how high it is, in pixels, from the small panel (openness 0) to the big one (1).
fn size(s: &Screen, heat: &Heat, openness: f32) -> [i32; 2] {
    let at_rest = |open: bool| {
        let more = if open { extra(heat) as f32 } else { 0.0 };
        let below = if more > 0.0 { 2.0 * 8.0 + more * MORE } else { 0.0 } + if heat.told() { 0.0 } else { MORE };
        let wide = 2.0 * SIDE + NAME + 2.0 * COLUMN + if open { GAP + LINE } else { 0.0 };
        [s.px(wide), s.px(TOP + HEAD + parts(heat).len() as f32 * ROW + below + 4.0 + BUTTON)]
    };
    let (small, big) = (at_rest(false), at_rest(true));
    std::array::from_fn(|n| between(small[n], big[n], openness))
}

fn between(from: i32, to: i32, part: f32) -> i32 {
    from + ((to - from) as f32 * part).round() as i32
}

/// `draw_kept` with nothing kept from before.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn draw(s: &Screen, heat: &Heat, c: &Colours, p: &mut Picture, at: [i32; 2], openness: f32, open: bool, row: [bool; 2], fills: &[[f32; 2]; PARTS.len()]) {
    draw_kept(s, heat, c, p, at, openness, open, row, fills, &Default::default());
}

/// Draws all but the pin with its corner at `x`, `y`. The contents stand at the upper left corner and are cut off where the panel is not that big
/// yet. `row` is whether the mouse is on the row at the lower end, and whether it is pressed.
#[allow(clippy::too_many_arguments)]
fn draw_kept(s: &Screen, heat: &Heat, c: &Colours, p: &mut Picture, [x, y]: [i32; 2], openness: f32, open: bool, row: [bool; 2], fills: &[[f32; 2]; PARTS.len()], cache: &Added) {
    let (scale, [wide, high]) = (s.scale, size(s, heat, openness));
    let px = |v: f32| s.px(v);
    let [ink, second] = c.panel;
    let word = |text: &str, size: f32| Words::new(text, size * scale, wide - 2 * px(SIDE));
    let middle = |kind: usize| x + px(SIDE + NAME + (kind as f32 + 0.5) * COLUMN);

    let head = y + px(TOP);
    for kind in kinds(heat) {
        let text = word(["Temperature", "Use"][kind], 11.0);
        text.draw(p, middle(kind) - text.w / 2, head, second);
    }

    let mut top = head + px(HEAD);
    for part in parts(heat) {
        let centre = top + px(ROW) / 2;
        let warm = heat.now[part][0].map(|d| zone(part, d));
        let name = word(PARTS[part].0, 13.0);
        match warm {
            Some(zone) => {
                let (state, dot) = (word(ZONES[zone], 12.0), px(8.0));
                let up = centre - (name.h + px(2.0) + state.h) / 2;
                name.draw(p, x + px(SIDE), up, ink);
                let low = up + name.h + px(2.0);
                p.round_box([x + px(SIDE), low + (state.h - dot) / 2 + px(0.5), dot, dot], dot as f32 / 2.0, |_| c.zones[zone]);
                state.draw(p, x + px(SIDE) + dot + px(6.0), low, second);
            }
            None if heat.told() => {
                let state = word("No temperature", 12.0);
                let up = centre - (name.h + px(2.0) + state.h) / 2;
                name.draw(p, x + px(SIDE), up, ink);
                state.draw(p, x + px(SIDE), up + name.h + px(2.0), second);
            }
            None => name.draw(p, x + px(SIDE), centre - name.h / 2, ink),
        }
        for kind in kinds(heat) {
            let value = heat.now[part][kind];
            if value.is_some() || kind == 0 || !PARTS[part].1.is_empty() {
                let (marks, colour) = if kind == 0 { (&PARTS[part].2[..], c.zones[value.map_or(0, |v| zone(part, v))]) } else { (&[][..], c.zones[0]) };
                ring(s, c, p, [middle(kind), centre], value, fills[part][kind], ["°", "%"][kind], marks, colour);
            }
        }
        top += px(ROW);
    }

    // "No temperatures" stands directly above the row at the lower end, as far from it as at rest.
    let below = |open: bool| {
        let more = if open && extra(heat) > 0 { 2 * px(8.0) + extra(heat) as i32 * px(MORE) } else { 0 };
        size(s, heat, open as u8 as f32)[1] - (px(TOP) + px(HEAD) + parts(heat).len() as i32 * px(ROW) + more)
    };
    let none = y + high - between(below(false), below(true), openness);

    if openness > 0.0 {
        let mut cache = cache.borrow_mut();
        if !cache.as_ref().is_some_and(|(at, colours, _)| *at == scale && std::ptr::eq(*colours, c)) {
            let [big, tall] = size(s, heat, 1.0);
            let mut own = Picture::new(big, tall);
            added(s, heat, c, &mut own, [0, 0]);
            *cache = Some((scale, c, own));
        }
        let own = &cache.as_ref().expect("just made").2;
        // Until it is all there, it is cut off where the small panel has something else.
        let part = if openness >= 1.0 { [wide, high] } else { [wide - px(SIDE), if heat.told() { high - px(BUTTON) } else { none - y }] };
        p.put_faded(own, x, y, part, openness);
    }

    if !heat.told() {
        let long = Words::new(NONE, 12.0 * scale, i32::MAX);
        let text = if long.w <= wide - 2 * px(SIDE) { long } else { word(SHORT, 12.0) };
        text.draw(p, x + px(SIDE), none, second);
    }

    let [left, up, w, h] = [x + px(6.0), y + high - px(BUTTON), wide - 2 * px(6.0), px(BUTTON) - px(6.0)];
    for _ in 0..row[0] as u8 + row[1] as u8 {
        p.round_box([left, up, w, h], 8.0 * scale, |_| c.track);
    }
    let (text, centre) = (word(button(open), 12.0), up + h / 2);
    text.draw(p, x + px(SIDE), centre - text.h / 2, ink);
    // An arrow up, because the panel grows upwards, and down to make it small again.
    let (tip, half, tall) = ((x + wide - px(SIDE + 5.0)) as f32, 4.5 * scale, if open { 2.25 * scale } else { -2.25 * scale });
    p.line(&[[tip - half, centre as f32 - tall], [tip, centre as f32 + tall], [tip + half, centre as f32 - tall]], 1.6 * scale, ink);
}

/// What only the big panel has: the last hour and the other numbers, laid out from its upper left corner `x`, `y`.
fn added(s: &Screen, heat: &Heat, c: &Colours, p: &mut Picture, [x, y]: [i32; 2]) {
    let (scale, [wide, _]) = (s.scale, size(s, heat, 1.0));
    let px = |v: f32| s.px(v);
    let [ink, second] = c.panel;
    let word = |text: &str, size: f32| Words::new(text, size * scale, wide - 2 * px(SIDE));
    let first = kinds(heat).next().unwrap_or(1); // the lines are for the temperatures, or for the use when nobody knows one
    let line = x + wide - px(SIDE + LINE);
    word("Last hour", 11.0).draw(p, line, y + px(TOP), second);

    let mut top = y + px(TOP) + px(HEAD);
    for part in parts(heat) {
        let points: Vec<Option<i32>> = heat.hour.iter().map(|minute| minute[part][first]).collect();
        if points.iter().any(Option::is_some) {
            let place = [line, top + px(ROW) / 2 - px(LOW) / 2, px(LINE), px(LOW)];
            let warm = heat.now[part][0].map_or(0, |d| zone(part, d));
            hour(s, c, p, place, &points, [30, 0][first], c.zones[if first == 0 { warm } else { 0 }]);
        }
        top += px(ROW);
    }

    let more = heat.more();
    if !more.is_empty() {
        top += px(8.0);
        p.round_box([x + px(SIDE), top, wide - 2 * px(SIDE), px(1.0)], 0.0, |_| c.track);
        top += px(8.0);
    }
    // Two columns, the first one is filled first.
    let (rows, half) = (more.len().div_ceil(2).max(1), (wide - 2 * px(SIDE) - px(28.0)) / 2);
    for (n, (name, value)) in more.iter().enumerate() {
        let (left, at) = (x + px(SIDE) + (n / rows) as i32 * (half + px(28.0)), top + (n % rows) as i32 * px(MORE));
        let (name, value) = (word(name, 12.0), word(value, 12.0));
        name.draw(p, left, at, second);
        value.draw(p, left + half - value.w, at, ink);
    }
}

/// One ring with its number and the sign of that in the middle. The marks are the degrees from which on it is warm and too hot.
/// Without a number it is empty, with a dash. `fill` is how far round it is by now.
#[allow(clippy::too_many_arguments)]
fn ring(s: &Screen, c: &Colours, p: &mut Picture, [x, y]: [i32; 2], value: Option<i32>, fill: f32, sign: &str, marks: &[i32], colour: u32) {
    let (middle, wide) = ([x as f32, y as f32 + 2.0 * s.scale], WIDE * s.scale); // the opening is at the bottom, so its middle is a bit lower
    let radius = (RING * s.scale - wide) / 2.0;
    let at = |value: i32| TURN[0] + TURN[1] * value.clamp(0, 100) as f32 / 100.0;
    p.arc(middle, [radius, wide], [at(0), at(100)], c.track);
    let Some(value) = value else {
        let dash = Words::new("–", 12.0 * s.scale, s.px(RING));
        return dash.draw(p, x - dash.w / 2, y - dash.h / 2 + s.px(1.0), c.panel[1]);
    };
    if fill > 0.0 {
        p.arc(middle, [radius, wide], [at(0), TURN[0] + TURN[1] * fill / 100.0], colour);
    }
    for (mark, colour) in marks.iter().zip(&c.zones[1..]) {
        let (sin, cos) = at(*mark).to_radians().sin_cos();
        let ends = [radius - 0.9 * wide, radius + 0.9 * wide].map(|r| [middle[0] + r * cos, middle[1] + r * sin]);
        p.line(&ends, 2.0 * s.scale, *colour);
    }
    let number = Words::new(&format!("{value}{sign}"), 12.0 * s.scale, s.px(RING));
    let more = if sign == "°" { s.px(1.5) } else { 0 }; // the small sign hangs at the number, which stands in the middle
    number.draw(p, x - number.w / 2 + more, y - number.h / 2 + s.px(1.0), c.panel[0]);
}

/// The line of the last hour in this box, the newest minute at its right end. It has a gap where nobody read.
fn hour(s: &Screen, c: &Colours, p: &mut Picture, [x, y, w, h]: [i32; 4], points: &[Option<i32>], least: i32, colour: u32) {
    let wide = 2.0 * s.scale;
    p.round_box([x, y + h, w, s.px(1.0)], 0.0, |_| c.track);
    let place = |n: usize, v: i32| {
        let part = (v.clamp(least, 100) - least) as f32 / (100 - least) as f32;
        let right = (HOUR - points.len() + n) as f32 / (HOUR - 1) as f32;
        [x as f32 + wide / 2.0 + right * (w as f32 - wide), (y + h) as f32 - wide - part * (h as f32 - 1.5 * wide)]
    };
    let mut all: Vec<Vec<[f32; 2]>> = vec![vec![]];
    for (n, v) in points.iter().enumerate() {
        match v {
            Some(v) => all.last_mut().expect("never empty").push(place(n, *v)),
            None => all.push(vec![]),
        }
    }
    all.iter().filter(|part| !part.is_empty()).for_each(|part| p.line(part, wide, colour));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        glass::{DARK, LIGHT},
        heat::{tests::invented, Numbers},
        widgets::{list, Instance},
    };

    const S: Screen = Screen { id: 1, area: [0, 0, 1920, 1080], scale: 1.0 };
    const WHOLE: Numbers = [[Some(62), Some(14)], [Some(47), Some(1)], [Some(42), Some(88)], [Some(44), Some(61)], [Some(51), None]];
    const WINDOWS: Numbers = [[None, Some(14)], [None; 2], [None; 2], [None, Some(61)], [None; 2]];

    fn signs(now: Numbers) -> Signs {
        Signs { heat: Some(invented(now).into()), ..Signs::default() }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn new(open: bool) -> Temperatures {
        let openness = Way::new(open as u8 as f32);
        Temperatures { heat: None, open, pinned: false, hover: None, down: None, moves: true, openness, rings: Default::default(), added: Default::default() }
    }

    /// A panel at rest, and the time then.
    fn rested(open: bool, numbers: Numbers) -> (Temperatures, Instant) {
        let (mut t, start) = (new(open), Instant::now());
        t.update(&signs(numbers), start).unwrap();
        t.tick(start + GLIDE, true).unwrap();
        (t, start + GLIDE)
    }

    fn picture(t: &Temperatures, s: &Screen, c: &Colours) -> Picture {
        let mut p = Picture::new(1000, 1000);
        t.draw(s, c, &mut p, [0, 0]).unwrap();
        p
    }

    fn click(t: &mut Temperatures, id: u32, now: Instant) -> Want {
        t.event(Event::Press(id), now).unwrap();
        t.event(Event::Release(Some(id)), now).unwrap()
    }

    #[test]
    fn the_pin_is_big_enough_in_the_corner_and_touches_no_word() {
        let none: Numbers = [[None; 2]; 5];
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let s = Screen { scale, ..S };
            for (numbers, open) in [WHOLE, WINDOWS, none].into_iter().flat_map(|n| [(n, false), (n, true)]) {
                let (t, _) = rested(open, numbers);
                let [x, y, w, h] = t.areas(&s)[1].rect;
                assert!(w >= s.px(24.0) && h >= s.px(24.0) && x >= 0 && x <= s.px(24.0) && y >= 0 && y <= s.px(20.0));
                let mut p = Picture::new(1000, 1000);
                draw(&s, t.heat().unwrap(), &DARK, &mut p, [0, 0], t.openness(), open, [false; 2], &[[0.0; 2]; 5]);
                let free = (y..y + h).all(|row| (x..x + w).all(|col| p.px[(row * p.w + col) as usize] == 0));
                assert!(free, "something is under the pin at {scale}, open {open}");
            }
        }
    }

    #[test]
    fn what_is_kept_of_the_big_panel_follows_the_numbers_the_scale_and_the_colours() {
        let (mut kept, now) = rested(true, WHOLE);
        let fresh = |numbers, s: &Screen, c| picture(&rested(true, numbers).0, s, c).px;
        assert!(picture(&kept, &S, &LIGHT).px == fresh(WHOLE, &S, &LIGHT));
        assert!(picture(&kept, &S, &DARK).px == fresh(WHOLE, &S, &DARK));
        let big = Screen { scale: 2.0, ..S };
        assert!(picture(&kept, &big, &DARK).px == fresh(WHOLE, &big, &DARK));
        let other = rested(true, WINDOWS).0.heat.expect("has numbers");
        kept.update(&Signs { heat: Some(other), ..Signs::default() }, now).unwrap();
        assert!(kept.added.borrow().is_none());
    }

    #[test]
    fn half_way_the_added_parts_are_faint_and_cut_off_above_the_lower_row() {
        let (mut t, _) = rested(true, WHOLE);
        let rest = picture(&t, &S, &DARK);
        let wide = size(&S, t.heat().unwrap(), 0.5)[0];
        let [big, high] = [size(&S, t.heat().unwrap(), 1.0)[0], size(&S, t.heat().unwrap(), 0.5)[1]];
        t.openness = Way::new(0.5);
        let half = picture(&t, &S, &DARK);
        *t.added.get_mut() = Some((S.scale, &DARK as *const _, Picture::new(1, 1))); // as if there were nothing to add
        let bare = picture(&t, &S, &DARK);
        let row = (high - BUTTON as i32) * 1000..high * 1000;
        assert!(half.px[row.start as usize..row.end as usize] == bare.px[row.start as usize..row.end as usize], "cut off at the row");
        // Where only the big panel has something: its column of the last hour.
        let most = |p: &Picture| {
            let columns = big - (SIDE + LINE) as i32..wide - SIDE as i32;
            (TOP as i32..(TOP + HEAD + ROW) as i32).flat_map(|y| columns.clone().map(move |x| (y * 1000 + x) as usize)).map(|n| p.px[n] >> 24).max().unwrap()
        };
        assert!(most(&bare) == 0 && most(&half) > 0 && most(&half) < most(&rest), "{} of {}", most(&half), most(&rest));
    }

    #[test]
    fn the_pin_has_its_names_shapes_and_state() {
        let (mut t, now) = rested(false, WHOLE);
        assert_eq!((t.areas(&S)[1].name.as_str(), t.state()), ("Pin: keep this open", json!({"open": false})));
        let off = picture(&t, &S, &LIGHT);
        t.pinned = true;
        let on = picture(&t, &S, &LIGHT);
        assert!(off != on, "off and on differ");
        let [x, y, w, h] = PIN.map(|v| v as i32);
        let inside = (y..y + h).flat_map(|row| (x..x + w).map(move |col| (row * 1000 + col) as usize));
        let covered = |p: &Picture| inside.clone().filter(|n| p.px[*n] >> 24 > 128).count();
        assert!(covered(&on) > covered(&off) * 5 / 4, "filled and not only another colour: {} and {}", covered(&off), covered(&on));
        t.pinned = false;
        assert_eq!(click(&mut t, PIN_BUTTON, now), Want::Redraw);
        assert_eq!((t.areas(&S)[1].name.as_str(), t.state()), ("Unpin", json!({"open": false, "pinned": true})));
        click(&mut t, PIN_BUTTON, now);
        assert_eq!(t.state(), json!({"open": false}));
    }

    #[test]
    fn a_press_shows_at_once_and_only_its_own_release_acts() {
        for c in [DARK, LIGHT] {
            for id in [MORE_ROW, PIN_BUTTON] {
                let (mut t, now) = rested(false, WHOLE);
                t.event(Event::Hover(Some(id)), now).unwrap();
                let hover = picture(&t, &S, &c);
                assert_eq!(t.event(Event::Press(id), now), Ok(Want::Redraw));
                assert!(picture(&t, &S, &c) != hover, "pressed looks different");
                t.event(Event::Hover(Some(REST)), now).unwrap();
                let away = picture(&t, &S, &c);
                t.event(Event::Release(Some(REST)), now).unwrap();
                assert!(picture(&t, &S, &c) == away, "the pressed look went when the mouse did");
                assert_eq!(t.state(), json!({"open": false}), "dragged away");
                click(&mut t, id, now);
                assert!(t.state() != json!({"open": false}));
            }
        }
    }

    /// Through the Instance, as the host drives it: the header, a gauge, and from one button to the other.
    #[test]
    fn a_press_beside_the_buttons_or_on_the_other_one_does_nothing() {
        let (mut one, now): (Instance, _) = (list::all().make("temperatures", &Value::Null).unwrap(), Instant::now());
        one.update(&signs(WHOLE), now).unwrap();
        let [w, h] = one.size(&S).unwrap();
        let (pin, row, header, gauge) = ([20, 18], [w - 20, h - 15], [80, 18], [140, 52]);
        for (from, to) in [(header, header), (gauge, gauge), (header, pin), (gauge, row), (pin, row), (row, pin)] {
            one.button(&S, true, Some(from), now).unwrap();
            one.button(&S, false, Some(to), now).unwrap();
            assert_eq!(one.state(), json!({"open": false}), "from {from:?} to {to:?}");
        }
    }

    #[test]
    fn a_ring_that_gets_a_number_just_ahead_stops_there() {
        let (start, ms) = (Instant::now(), Duration::from_millis);
        for after in [30, 60, 120, 200] {
            // The number comes some time after the last look, as in the dock.
            for late in [0, 8, 16, 40] {
                for ahead in [0.0, 0.5, 2.0, 5.0] {
                    let (mut ring, then) = (Way::default(), start + ms(after + late));
                    ring.go(60.0, start, true);
                    ring.look(start + ms(after), true);
                    let (to, mut was) = (ring.at + ahead, ring.at);
                    ring.go(to, then, true);
                    for step in 0..=60 {
                        ring.look(then + ms(step * 10), true);
                        assert!(ring.at >= was && ring.at <= to, "{ahead} ahead after {after} and {late} ms: {was}, then {} on the way to {to}", ring.at);
                        was = ring.at;
                    }
                    assert_eq!((ring.at, ring.going.is_none()), (to, true));
                }
            }
        }
    }

    #[test]
    fn rings_fill_and_glide_and_the_rest_is_quiet() {
        let (mut t, start) = (new(false), Instant::now());
        assert_eq!(t.update(&signs(WHOLE), start), Ok(Want::Redraw));
        assert_eq!((t.rings[0][0].at, t.moving()), (0.0, true));
        assert_eq!(t.tick(start + ms(100), true), Ok(Want::Redraw));
        assert!(t.rings[0][0].at > 0.0 && t.rings[0][0].at < 62.0);
        assert_eq!(t.tick(start + GLIDE, true), Ok(Want::Redraw), "once at its end");
        assert_eq!((t.rings[0][0].at, t.moving(), t.tick(start + ms(900), true)), (62.0, false, Ok(Want::Nothing)));

        let (later, mut hot) = (start + ms(1000), WHOLE);
        (hot[0][0], hot[1][0]) = (Some(90), None);
        t.update(&signs(hot), later).unwrap();
        assert_eq!((t.rings[0][0].at, t.rings[1][0].at), (62.0, 0.0), "from where it is; no number is empty at once");
        t.tick(later + ms(50), true).unwrap();
        assert!(t.rings[0][0].at > 62.0 && t.rings[0][0].at < 90.0);
        t.tick(later + GLIDE, true).unwrap();
        t.update(&signs(WHOLE), later + GLIDE).unwrap();
        assert_eq!(t.rings[1][0].at, 0.0, "a number that comes back fills from 0");
    }

    #[test]
    fn the_size_glides_turns_round_without_a_jump_and_is_cut_off() {
        let (mut t, start) = rested(false, WHOLE);
        let (small, big) = (t.size(&S).unwrap(), size(&S, t.heat().unwrap(), 1.0));
        assert_eq!(click(&mut t, MORE_ROW, start), Want::Resize);
        assert_eq!((t.size(&S), t.goal(&S), t.moving()), (Ok(small), Ok(big), true));
        let mut last = small;
        for n in 1..400 {
            if n == 100 {
                click(&mut t, MORE_ROW, start + ms(n));
            }
            let want = t.tick(start + ms(n), true).unwrap();
            let now = t.size(&S).unwrap();
            assert!((0..2).all(|i| (now[i] - last[i]).abs() <= 3 && now[i] >= small[i] && now[i] <= big[i]), "{n}: {last:?} then {now:?}");
            assert_eq!(want == Want::Resize, t.moving() || n == 350, "{n}");
            let p = picture(&t, &S, &DARK);
            assert!(p.px.iter().enumerate().all(|(i, c)| *c == 0 || ((i % 1000) as i32) < now[0] && ((i / 1000) as i32) < now[1]), "{n}: drawn outside");
            last = now;
        }
        assert_eq!(last, small);
        click(&mut t, MORE_ROW, start + ms(500));
        t.tick(start + ms(750), true).unwrap();
        assert_eq!((t.size(&S), t.moving()), (Ok(big), false));
    }

    #[test]
    fn without_animations_every_end_is_there_at_once() {
        let (mut t, start) = (new(false), Instant::now());
        t.update(&signs(WHOLE), start).unwrap();
        assert_eq!(t.tick(start, false), Ok(Want::Redraw));
        assert_eq!((t.rings[0][0].at, t.moving()), (62.0, false));
        click(&mut t, MORE_ROW, start);
        assert_eq!((t.size(&S), t.moving(), t.tick(start, false)), (t.goal(&S), false, Ok(Want::Nothing)));
    }

    #[test]
    fn other_rows_give_another_size() {
        let (mut t, now) = rested(false, WHOLE);
        assert_eq!(t.update(&signs(WINDOWS), now), Ok(Want::Resize));
    }
}
