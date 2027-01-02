//! "Add widgets": the kinds on the left, and on the right the chosen one as it will look, in the bar and in every size. Temperatures have the numbers
//! of now, the others invented words. A click on a picture adds it, and one can be dragged out.
use super::{
    pen::{rect, Pen},
    sign::Sign,
    tile::{Size, DARK, LIGHT, SIZES},
    Card,
};
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Screen},
    heat::Heat,
    look,
    news::{long, power, News},
    signs::Signs,
    widgets::{Area, Event, Want, Widget},
};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// What the person has: the kind, and its size as in the file, or IN_BAR for a number in the bar. The host keeps it true.
pub type There = Rc<RefCell<Vec<(&'static str, Value)>>>;
pub const IN_BAR: &str = "bar";

/// The areas: 0 is the picture in the bar, 1 to 4 are the sizes.
const BAR: u32 = 0;
const LARGE: u32 = 4;
const DONE: u32 = 5;
const HINT: u32 = 7;
/// "Remove" below the picture with this number.
const TAKE: u32 = 10;
const KIND: u32 = 20;

/// So long "Added" stands below a picture. Until then a click on it does nothing: a double click adds one.
const ADDED: Duration = Duration::from_secs(2);
/// Where the right side begins, and its empty edge.
const MAIN: f32 = 192.0;
const EDGE: f32 = look::SPACES[4];
const GAP: f32 = look::SPACES[3];
/// The line below a picture, with the space above it.
const LINE: f32 = look::SPACES[1] + look::TEXT[1];
/// What the dock and the line about what happened need below and above it.
const KEPT: f32 = 164.0;
/// Below this width the short one.
const SHORT: f32 = 600.0;
const TOLD: [&str; 2] = ["Temperatures are no longer in the bar. To get them back, click “In the bar”", "Temperatures left the bar. “In the bar” brings them back"];

/// The name in the file, the one for people, its sign, and what it tells.
type Kind = (&'static str, &'static str, Sign, &'static str);
const KINDS: [Kind; 7] = [
    ("temperatures", "Temperatures", Sign::Temperatures, "How warm your computer is, and how busy"),
    ("agents", "Your agents", Sign::Agents, "Who needs you, who is working and who is done"),
    ("limit", "Claude limit", Sign::Limit, "How much of the 5 hours and of the week is left"),
    ("today", "Today", Sign::Today, "The clock, the date and your next meeting"),
    ("music", "Music", Sign::Music, "What plays in any app, with play and next"),
    ("timer", "Timer", Sign::Timer, "Starts a timer, the same one as in the island"),
    ("battery", "Battery", Sign::Battery, "How full it is, and about how long it lasts"),
];

#[derive(Default)]
pub struct Library {
    heat: Arc<Heat>,
    sample: News,
    /// Whether it has those of Claude.
    claude: bool,
    battery: bool,
    there: There,
    knew: Vec<(&'static str, Value)>,
    kind: usize,
    /// The line about the temperatures, once after the update.
    hint: bool,
    added: Option<(u32, Instant)>,
    hover: Option<u32>,
    down: Option<u32>,
}

/// Where everything is, in points.
struct Plan {
    /// How big the pictures are: smaller on a screen where they would fill everything.
    part: f32,
    pictures: [[f32; 4]; 5],
    /// How wide the line below each picture is.
    wide: [f32; 5],
    size: [f32; 2],
}

fn plan(s: &Screen, hint: bool) -> Plan {
    let [w, h] = [s.area[2] - s.area[0], s.area[3] - s.area[1]].map(|v| v as f32 / s.scale);
    let (more, x) = (if hint { 36.0 } else { 0.0 }, MAIN);
    let p = ((h - KEPT - 192.0 - more) / 312.0).min((w - 88.0 - MAIN - GAP - EDGE) / 656.0).clamp(0.5, 1.0);
    let (first, second, [wide, high]) = ((156.0 * p).max(148.0), (156.0 * p).max(112.0), Size::MEDIUM.points().map(|v| v * p));
    let (left, top) = ((first + GAP + second).max(wide), 56.0 + more);
    let low = top + high.max(108.0 * p + LINE + GAP);
    let (mini, under, far) = (Size::MINI.points()[0] * p, low + LINE + GAP, x + left + GAP);
    Plan {
        part: p,
        pictures: [[x, top, first, 44.0 * p], [x, low - mini, mini, mini], [x + first + GAP, low - high, high, high], [x, under, wide, high], [far, top, wide, wide]],
        wide: [first, first, second, wide, wide],
        size: [far + wide + EDGE, under + high + LINE + GAP + look::ROW + GAP],
    }
}

impl Plan {
    /// The picture with the line below it. All of it can be clicked.
    fn cell(&self, n: usize) -> [f32; 4] {
        let [x, y, _, h] = self.pictures[n];
        [x, y, self.wide[n], h + LINE]
    }

    /// "Remove", right beside the name of the size.
    fn take(&self, s: &Screen, n: usize) -> [f32; 4] {
        let ([x, y, _, h], wide) = (self.cell(n), |text: &str, strong: fn(&str, f32, i32) -> Words| strong(text, look::TEXT[0] * s.scale, 9999).w as f32 / s.scale);
        [x + wide(name(n as u32), Words::new) + 4.0, y + h - 24.0, wide("Remove", |t, size, most| Words::strong(t, size, most, false)) + 16.0, 28.0]
    }

    fn done(&self) -> [f32; 4] {
        [self.size[0] - EDGE - 80.0, self.size[1] - GAP - look::ROW, 80.0, look::ROW]
    }

    fn hint(&self) -> [f32; 4] {
        [MAIN, 44.0, self.size[0] - EDGE - MAIN, look::ROW]
    }

    fn hint_off(&self) -> [f32; 4] {
        let [x, y, w, _] = self.hint();
        [x + w - look::ROW, y, look::ROW, look::ROW]
    }
}

fn kind_row(n: usize) -> [f32; 4] {
    [look::AROUND_BIG, look::AROUND_BIG + look::ROW_HIGH * n as f32, 160.0, look::ROW_HIGH]
}

/// The last three say so little that a large one would be empty, and the dock of Windows has a battery already.
fn offers(kind: &str, id: u32) -> bool {
    match kind {
        "music" | "timer" => id != LARGE,
        "battery" => id != LARGE && id != BAR,
        _ => true,
    }
}

/// The size as it stands in the file, or IN_BAR.
fn key(id: u32) -> Value {
    if id == BAR { IN_BAR.into() } else { SIZES[id as usize - 1].0.key() }
}

fn name(id: u32) -> &'static str {
    if id == BAR { "In the bar" } else { SIZES[id as usize - 1].2 }
}

impl Library {
    /// Begins with this kind, or with the first one.
    pub fn new(heat: Arc<Heat>, there: There, kind: &str, hint: bool) -> Library {
        let knew = there.borrow().clone();
        let mut l = Library { heat, sample: News::sample(long()), claude: cfg!(test) || drift_island::has_t3(), battery: cfg!(test) || power().is_some(), there, knew, hint, ..Library::default() };
        l.kind = l.kinds().iter().position(|k| k.0 == kind).unwrap_or(0);
        l
    }

    /// Without T3 Code there is nothing to tell about Claude, and not every computer has a battery.
    fn kinds(&self) -> Vec<Kind> {
        KINDS.into_iter().filter(|k| match k.0 {
            "agents" | "limit" => self.claude,
            "battery" => self.battery,
            _ => true,
        }).collect()
    }

    fn count(&self, all: &[(&'static str, Value)], id: u32) -> usize {
        let (kind, key) = (self.kinds()[self.kind].0, key(id));
        all.iter().filter(|(k, size)| *k == kind && *size == key).count()
    }

    fn has(&self, id: u32) -> bool {
        self.count(&self.knew, id) > 0
    }

    fn just(&self, id: u32) -> bool {
        self.added.is_some_and(|(n, _)| n == id)
    }

    fn told(&self, name: &'static str, size: Value) -> Want {
        Want::Message { name, data: json!({"kind": self.kinds()[self.kind].0, "size": size}) }
    }

    fn click(&mut self, id: u32) -> Want {
        match id {
            DONE => return Want::Message { name: "done", data: Value::Null },
            HINT => {
                self.hint = false;
                return Want::Message { name: "hint", data: Value::Null };
            }
            id if id >= KIND => (self.kind, self.added) = ((id - KIND) as usize, None),
            id if id >= TAKE => return self.told("take", key(id - TAKE)),
            id if self.just(id) => {}
            // One number of a kind is enough in the bar.
            BAR if !self.has(BAR) => return self.told("pin", "S".into()),
            BAR => {}
            id => return self.told("add", key(id)),
        }
        Want::Redraw
    }
}

impl Widget for Library {
    fn update(&mut self, signs: &Signs, now: Instant) -> Result<Want, String> {
        let mut new = false;
        if let Some(heat) = signs.heat.as_ref().filter(|heat| !Arc::ptr_eq(heat, &self.heat)) {
            (self.heat, new) = (heat.clone(), true);
        }
        if *self.there.borrow() != self.knew {
            let there = self.there.borrow().clone();
            if let Some(id) = (BAR..DONE).find(|id| self.count(&there, *id) > self.count(&self.knew, *id)) {
                self.added = Some((id, now + ADDED));
            } else {
                self.added = None;
            }
            (self.knew, new) = (there, true);
        }
        new |= self.added.take_if(|(_, end)| now >= *end).is_some();
        Ok(if new { Want::Redraw } else { Want::Nothing })
    }

    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => {
                self.hover = area;
                // Pressed and then away from its picture: from here on the window of the new widget follows the mouse.
                if let Some(id) = self.down.take_if(|id| (BAR + 1..DONE).contains(&*id) && area != Some(*id)) {
                    return Ok(self.told("drag", key(id)));
                }
            }
            Event::Press(id) => (self.down, self.hover) = (Some(id), Some(id)),
            Event::Wheel(_) => return Ok(Want::Nothing),
            Event::Release(area) => {
                let down = self.down.take();
                // A release without a press comes from a screen reader.
                if let Some(id) = area.filter(|id| down.is_none_or(|d| d == *id)) {
                    return Ok(self.click(id));
                }
            }
        }
        Ok(Want::Redraw)
    }

    fn round(&self) -> f32 {
        look::BIG
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok(plan(s, self.hint).size.map(|v| s.px(v)))
    }

    /// "Remove" stands before its picture, which lies below it: the first one under the mouse counts.
    fn areas(&self, s: &Screen) -> Vec<Area> {
        let (plan, kinds) = (plan(s, self.hint), self.kinds());
        let area = |id: u32, r: [f32; 4], name: String| Area { id, rect: rect(s, r), name };
        let mut all: Vec<Area> = kinds.iter().enumerate().map(|(n, k)| area(KIND + n as u32, kind_row(n), format!("{}{}", k.1, if n == self.kind { ", chosen" } else { "" }))).collect();
        if self.hint {
            all.push(area(HINT, plan.hint_off(), "Close this line".into()));
        }
        let kind = kinds[self.kind].1;
        for id in (BAR..DONE).filter(|id| offers(kinds[self.kind].0, *id)) {
            let size = name(id).to_lowercase();
            if self.has(id) && !self.just(id) {
                all.push(area(TAKE + id, plan.take(s, id as usize), if id == BAR { format!("Remove {kind} from the bar") } else { format!("Remove {kind}, {size}") }));
            }
            let name = match id {
                BAR if self.has(BAR) => format!("{kind}, in the bar already"),
                BAR => format!("Add {kind} to the bar"),
                _ => format!("Add {kind}, {size}"),
            };
            all.push(area(id, plan.cell(id as usize), name));
        }
        all.push(area(DONE, plan.done(), "Done".into()));
        all
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let (plan, kinds) = (plan(s, self.hint), self.kinds());
        let (wide, part, light) = (plan.size[0], plan.part, c.panel[0] & 0xff < 0x80);
        let mut pen = Pen { s, c, p, at };
        let (ink, soft) = (c.panel[0], pen.soft());
        let state = |id: u32| [self.hover, self.down].map(|now| now == Some(id));

        for (n, (_, name, ..)) in kinds.iter().enumerate() {
            let [x, y, w, h] = kind_row(n);
            let line = [x + look::SPACES[3], y, w - 20.0, h];
            pen.lit([x, y, w, h], look::ROW_BIG, state(KIND + n as u32));
            if n == self.kind {
                pen.strong(name, line, 0.0, ink);
            } else {
                pen.plain(name, line, 0.0, soft);
            }
        }

        let (_, _, sign, about) = kinds[self.kind];
        pen.plain(about, [MAIN, 20.0, wide - MAIN - EDGE, look::TEXT[1]], 0.0, soft);
        if self.hint {
            let r = plan.hint();
            pen.plain(TOLD[(r[2] < SHORT) as usize], [r[0], r[1], r[2] - 40.0, r[3]], 0.0, ink);
            pen.cross(plan.hint_off(), state(HINT));
        }

        for id in (BAR..DONE).filter(|id| offers(kinds[self.kind].0, *id)) {
            let (n, r) = (id as usize, plan.pictures[id as usize]);
            let size = if id == BAR { Size::SMALL } else { SIZES[n - 1].0 };
            let Some(card) = Card::fresh(&json!({"kind": kinds[self.kind].0, "size": size.key()}), &self.heat, self.sample.long) else { continue };
            let (has, just) = (self.has(id), self.just(id));
            let (over, takes) = (state(id)[0], !just && !(id == BAR && has));
            if over && takes {
                let ([x, y, w, h], out) = (plan.cell(n), look::SPACES[1]);
                pen.lit([x - out, y - out, w + 2.0 * out, h + 2.0 * out], look::BIG, state(id));
            }
            if id == BAR {
                // A piece of the bar: the number, and beside it what else stands there.
                let look = if light { &LIGHT } else { &DARK };
                pen.ground(r, look::SMALL * part, look.solid);
                let (number, colour) = card.pin(&self.heat, &self.sample);
                let sign = if sign == Sign::Music { Sign::Pause } else { sign };
                pen.sign(sign, [r[0] + 12.0 * part, r[1] + 13.0 * part], 18.0 * part, look.text);
                pen.text(&number, look::TEXT[0] * part, [r[0] + 36.0 * part, r[1], r[2] - 100.0 * part, r[3]], 0.0, colour.of(look));
                for (n, glyph) in ["\u{e70e}", "\u{e701}", "\u{e995}"].into_iter().enumerate() {
                    pen.glyph(glyph, 14.0 * part, [r[0] + r[2] - (64.0 - 20.0 * n as f32) * part, r[1], 16.0 * part, r[3]], look.soft);
                }
            } else {
                // Only the large one has the room to say that HWiNFO is off.
                let card = card.draw(&self.heat, &self.sample, light, s.scale * part, size != Size::LARGE);
                let [x, y, ..] = rect(s, r);
                pen.p.put(&card, at[0] + x, at[1] + y);
            }
            let (line, take) = ([r[0], r[1] + r[3] + look::SPACES[1], plan.wide[n], look::TEXT[1]], plan.take(s, n));
            let beside = [take[0] + 8.0, line[1], take[2], line[3]];
            pen.plain(name(id), line, 0.0, ink);
            if just {
                pen.sign(Sign::Check, [beside[0], beside[1] + 3.0], 14.0, ink);
                pen.strong("Added", [beside[0] + 18.0, beside[1], beside[2], beside[3]], 0.0, ink);
            } else if has {
                pen.button("Remove", take, state(TAKE + id));
            } else if over {
                pen.strong("Add", beside, 0.0, ink);
            }
        }

        let done = plan.done();
        pen.plain("Click a picture to add it, or drag it to where you want it", [MAIN, done[1], done[0] - MAIN - 16.0, done[3]], 0.0, soft);
        pen.main("Done", done, state(DONE));
        Ok(())
    }

    fn words(&self) -> String {
        "Add widgets. Choose a kind, then click a picture to add it".into()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::heat::tests::invented;

    fn heat() -> Arc<Heat> {
        invented([[Some(62), Some(11)], [Some(49), Some(3)], [Some(44), Some(2)], [Some(47), Some(58)], [Some(51), None]]).into()
    }

    fn click(l: &mut Library, id: u32) -> Want {
        l.event(Event::Press(id), Instant::now()).unwrap();
        l.event(Event::Release(Some(id)), Instant::now()).unwrap()
    }

    fn said(name: &'static str, kind: &str, size: &str) -> Want {
        Want::Message { name, data: json!({"kind": kind, "size": size}) }
    }

    fn names(l: &Library) -> Vec<String> {
        l.areas(&Screen { id: 1, area: [0, 0, 1920, 1080], scale: 1.0 }).into_iter().map(|a| a.name).collect()
    }

    #[test]
    fn a_picture_can_be_clicked_or_dragged_out() {
        let (mut l, now) = (Library::new(heat(), There::default(), "", false), Instant::now());
        assert_eq!(click(&mut l, 4), said("add", "temperatures", "L"));
        assert_eq!(click(&mut l, BAR), said("pin", "temperatures", "S"));
        l.event(Event::Press(2), now).unwrap();
        assert_eq!(l.event(Event::Hover(None), now), Ok(said("drag", "temperatures", "S")));
        assert_eq!(l.event(Event::Release(None), now), Ok(Want::Redraw), "only once");
        assert_eq!(l.event(Event::Hover(Some(1)), now), Ok(Want::Redraw), "the mouse alone takes nothing");
        l.event(Event::Press(BAR), now).unwrap();
        assert_eq!(l.event(Event::Hover(None), now), Ok(Want::Redraw), "nothing is dragged into the bar");
        l.event(Event::Release(None), now).unwrap();
        assert_eq!(click(&mut l, KIND + 1), Want::Redraw);
        assert_eq!(click(&mut l, 3), said("add", "agents", "M"), "another kind");
        assert_eq!(l.event(Event::Release(Some(1)), now), Ok(said("add", "agents", "XS")), "a screen reader only lets go");
        assert!(!names(&l).contains(&"Close".into()), "one way out is enough: Done");
        assert!(matches!(click(&mut l, DONE), Want::Message { name: "done", .. }));
        assert_eq!(Library::new(heat(), There::default(), "limit", false).kind, 2);
    }

    #[test]
    fn what_was_added_says_so_and_can_be_removed() {
        let (there, now) = (There::default(), Instant::now());
        there.borrow_mut().push(("temperatures", "M".into()));
        let mut l = Library::new(heat(), there.clone(), "", false);
        assert!(names(&l).contains(&"Remove Temperatures, medium".into()), "one from before");
        assert!(l.added.is_none());
        let signs = Signs { heat: Some(l.heat.clone()), ..Signs::default() };
        assert_eq!(l.update(&signs, now), Ok(Want::Nothing));
        there.borrow_mut().extend([("temperatures", "S".into()), ("agents", "L".into())]);
        assert_eq!(l.update(&signs, now), Ok(Want::Redraw));
        assert_eq!(click(&mut l, 2), Want::Redraw, "a double click adds one");
        assert!(!names(&l).contains(&"Remove Temperatures, small".into()));
        assert_eq!(l.update(&signs, now + ADDED / 2), Ok(Want::Nothing));
        assert_eq!(l.update(&signs, now + ADDED), Ok(Want::Redraw));
        assert_eq!(click(&mut l, 2), said("add", "temperatures", "S"), "and then a second one");
        assert_eq!(click(&mut l, TAKE + 2), said("take", "temperatures", "S"));
        assert!(!names(&l).contains(&"Remove Temperatures, large".into()), "that is another kind");
        there.borrow_mut().push(("temperatures", IN_BAR.into()));
        l.update(&signs, now).unwrap();
        l.update(&signs, now + ADDED).unwrap();
        assert_eq!(click(&mut l, BAR), Want::Redraw, "one number is enough in the bar");
        assert_eq!(click(&mut l, TAKE), said("take", "temperatures", IN_BAR));
        there.borrow_mut().retain(|t| t.0 == "agents");
        assert_eq!(l.update(&signs, now), Ok(Want::Redraw));
        assert!(l.added.is_none() && !l.has(2) && !l.has(3));
    }

    #[test]
    fn the_names_are_the_ones_of_the_widgets() {
        for (key, name, ..) in KINDS {
            assert_eq!(Card::fresh(&json!({"kind": key, "size": "S"}), &heat(), true).map(|c| c.kind()), Some([key, name]));
        }
    }

    #[test]
    fn every_text_has_its_room() {
        for (area, scale) in [([0, 0, 1920, 1080], 1.0), ([0, 0, 1920, 1080], 1.5), ([0, 0, 1366, 768], 1.25), ([0, 0, 3840, 2160], 2.0)] {
            let s = Screen { id: 1, area, scale };
            let plan = plan(&s, true);
            let fits = |text: &str, size: f32, strong: bool, most: f32| {
                let w = if strong { crate::draw::Words::strong(text, size * scale, 9999, false) } else { crate::draw::Words::new(text, size * scale, 9999) };
                assert!(w.w <= s.px(most), "{text} on {area:?} at {scale}: {} of {}", w.w, s.px(most));
            };
            for (_, name, _, about) in KINDS {
                fits(name, 14.0, true, 140.0);
                fits(about, 14.0, false, plan.size[0] - MAIN - EDGE);
            }
            (BAR..DONE).for_each(|id| {
                let ([x, .., w], [left, _, wide, _]) = ([plan.pictures[id as usize][0], 0.0, plan.wide[id as usize]], plan.take(&s, id as usize));
                assert!(left + wide <= x + w + 8.0, "{} on {area:?} at {scale}", name(id));
            });
            fits(TOLD[(plan.hint()[2] < SHORT) as usize], 14.0, false, plan.hint()[2] - 40.0);
            fits("Click a picture to add it, or drag it to where you want it", 14.0, false, plan.done()[0] - MAIN - 16.0);
        }
    }

    /// For the pictures of the panels: one that has something, and the mouse on a picture.
    pub fn sample(heat: Arc<Heat>) -> Library {
        let there: There = Rc::new(RefCell::new(vec![("temperatures", "S".into()), ("temperatures", IN_BAR.into())]));
        let mut l = Library::new(heat, there, "", true);
        l.hover = Some(3);
        l
    }
}
