//! What one widget shows, and how: its size, its place, its values and their order. Every change is told to the host at once, so the widget on the
//! wallpaper is the preview.
use super::{
    pen::{rect, Pen},
    tile::{has_use, offered, Chosen, Mode, Size, Tile, SIZES},
};
use crate::{
    draw::Picture,
    glass::{Colours, Screen},
    heat::Heat,
    signs::Signs,
    widgets::{Area, Event, Want, Widget},
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Instant};

const WIDE: f32 = 360.0;
const PAD: f32 = 16.0;
const INNER: f32 = WIDE - 2.0 * PAD;
/// Where the cells for size and place begin.
const CELLS: f32 = 84.0;
const ROWS: f32 = 168.0;
/// The line with the switch, and the buttons with the air around them.
const HOUR: f32 = 36.0;
const FOOT: f32 = 60.0;

/// The areas: 0 to 2 are the sizes, then these, then ten for each value: its name, its three modes, and its grip.
const PLACES: u32 = 3;
const LAST_HOUR: u32 = 5;
const REMOVE: u32 = 6;
const DONE: u32 = 7;
const VALUES: u32 = 10;
const GRIP: u32 = 4;

const MODES: [(Mode, &str, &str, f32); 3] = [(Mode::Degrees, "°C", "degrees", 36.0), (Mode::Use, "%", "use", 34.0), (Mode::Both, "Both", "degrees and use", 46.0)];
const WHERE: [[&str; 2]; 2] = [["On the wallpaper", "Lies behind your windows"], ["Always on top", "Stays in front of your windows"]];

pub struct Editor {
    heat: Arc<Heat>,
    tile: Tile,
    top: bool,
    hover: Option<u32>,
    down: Option<u32>,
    /// A value was moved since the button went down.
    moved: bool,
    /// Chosen for the small size a moment ago: the next choice takes its place.
    tried: Option<usize>,
}

impl Editor {
    pub fn new(tile: Tile, top: bool, heat: Arc<Heat>) -> Editor {
        Editor { heat, tile, top, hover: None, down: None, moved: false, tried: None }
    }

    fn small(&self) -> bool {
        self.tile.size == Size::Small
    }

    /// The values in their lines: the chosen ones first, in their order. For a small one nothing moves, because only one is chosen.
    fn rows(&self) -> Vec<usize> {
        let all = offered(&self.heat, &self.tile.values);
        if self.small() {
            return all;
        }
        let chosen = || self.tile.values.iter().map(|c| c.0);
        chosen().chain(all.into_iter().filter(|n| !chosen().any(|c| c == *n))).collect()
    }

    /// Where it stands among the chosen ones that this size shows.
    fn place(&self, n: usize) -> Option<usize> {
        self.tile.values.iter().position(|c| c.0 == n).filter(|at| !self.small() || *at == 0)
    }

    /// Whether the last hour changes anything here.
    fn has_hour(&self) -> bool {
        self.tile.size != Size::Medium && self.tile.values.first().is_some_and(|c| c.0 < 5)
    }

    /// Lower lines where the screen is not high.
    /// shortcut: below 490 points of free height (768 pixels at 150 %) ten values do not fit; scroll then.
    fn step(&self, s: &Screen) -> f32 {
        let free = (s.area[3] - s.area[1]) as f32 / s.scale - super::EDGE - super::foot() - ROWS - HOUR - FOOT;
        (free / self.rows().len().max(1) as f32).clamp(24.0, 32.0)
    }

    fn high(&self, s: &Screen) -> f32 {
        ROWS + self.step(s) * self.rows().len() as f32 + if self.has_hour() { HOUR } else { 0.0 } + FOOT
    }

    fn sizes() -> [[f32; 4]; 3] {
        let w = (WIDE - PAD - CELLS) / 3.0;
        std::array::from_fn(|n| [CELLS + w * n as f32, 48.0, w, 28.0])
    }

    fn places() -> [[f32; 4]; 2] {
        let w = (WIDE - PAD - CELLS) / 2.0;
        std::array::from_fn(|n| [CELLS + w * n as f32, 86.0, w, 28.0])
    }

    /// The boxes of the three modes in the line at `y`.
    fn modes(y: f32, step: f32) -> [[f32; 4]; 3] {
        let mut x = WIDE - PAD - 32.0 - MODES.iter().map(|m| m.3).sum::<f32>();
        MODES.map(|m| {
            let at = [x, y + (step - 24.0) / 2.0, m.3, 24.0];
            x += m.3;
            at
        })
    }

    fn grip(y: f32, step: f32) -> [f32; 4] {
        [WIDE - PAD - 28.0, y, 28.0, step]
    }

    fn remove(&self, s: &Screen) -> [f32; 4] {
        [PAD, self.high(s) - 48.0, 128.0, 32.0]
    }

    fn done(&self, s: &Screen) -> [f32; 4] {
        [WIDE - PAD - 80.0, self.high(s) - 48.0, 80.0, 32.0]
    }

    /// Where the switch for the last hour begins.
    fn hour(&self, s: &Screen) -> f32 {
        ROWS + self.step(s) * self.rows().len() as f32
    }

    /// Only when the size shows fewer values than are chosen.
    fn note(&self) -> Option<String> {
        let (seen, name) = (self.tile.seen(&self.heat, false).len(), SIZES[self.tile.size as usize].2);
        if self.small() {
            return Some("Small shows one".into());
        }
        (seen < self.tile.values.len()).then(|| format!("{name} shows the first {seen}"))
    }

    fn told(&self) -> Want {
        let mut data = json!({"top": self.top});
        self.tile.write(&mut data);
        Want::Message { name: "set", data }
    }

    /// A click on the name of a value.
    fn choose(&mut self, n: usize) {
        let new = Chosen(n, if has_use(n) { Mode::Both } else { Mode::Degrees });
        let values = &mut self.tile.values;
        match values.iter().position(|c| c.0 == n) {
            Some(0) if self.tile.size == Size::Small => {}
            at if self.tile.size == Size::Small => {
                // One that was only looked at goes again, and those chosen for a bigger size stay.
                let kept = at.map(|at| values.remove(at));
                if values.len() == 1 && kept.is_none() || self.tried.is_some_and(|t| t == values[0].0) {
                    values.remove(0);
                }
                self.tried = kept.is_none().then_some(n);
                values.insert(0, kept.unwrap_or(new));
            }
            Some(_) if values.len() == 1 => {} // one stays, or there would be nothing to see
            Some(at) => drop(values.remove(at)),
            None => values.push(new),
        }
    }

    fn click(&mut self, id: u32) -> Want {
        match id {
            0..PLACES => (self.tile.size, self.tried) = (SIZES[id as usize].0, None),
            PLACES..LAST_HOUR => self.top = id > PLACES,
            LAST_HOUR => self.tile.hour = !self.tile.hour,
            REMOVE => return Want::Message { name: "remove", data: Value::Null },
            DONE => return Want::Close,
            _ => {
                let (n, what) = (((id - VALUES) / 10) as usize, (id - VALUES) % 10);
                match (what, self.tile.values.iter().position(|c| c.0 == n)) {
                    (0, _) => self.choose(n),
                    // For those who cannot drag: a click moves it up, and the first one down.
                    (GRIP, Some(at)) if self.tile.values.len() > 1 => self.tile.values.swap(at, if at > 0 { at - 1 } else { 1 }),
                    (1..GRIP, Some(at)) => self.tile.values[at].1 = MODES[what as usize - 1].0,
                    _ => return Want::Redraw,
                }
            }
        }
        self.told()
    }
}

impl Widget for Editor {
    fn update(&mut self, signs: &Signs, _now: Instant) -> Result<Want, String> {
        let Some(new) = signs.heat.as_ref().filter(|new| !Arc::ptr_eq(new, &self.heat)) else { return Ok(Want::Nothing) };
        let before = self.rows().len();
        self.heat = new.clone();
        Ok(if self.rows().len() == before { Want::Redraw } else { Want::Resize })
    }

    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => {
                self.hover = area;
                // With a grip in the hand, the value goes to the line under the mouse.
                let held = self.down.filter(|id| *id >= VALUES && (*id - VALUES) % 10 == GRIP).and_then(|id| self.place(((id - VALUES) / 10) as usize));
                let over = area.filter(|id| *id >= VALUES).and_then(|id| self.place(((id - VALUES) / 10) as usize));
                if let (Some(from), Some(to)) = (held, over.filter(|to| Some(*to) != held)) {
                    let value = self.tile.values.remove(from);
                    self.tile.values.insert(to, value);
                    self.moved = true;
                }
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

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok([WIDE, self.high(s)].map(|v| s.px(v)))
    }

    /// The same as it tells the host.
    fn state(&self) -> Value {
        match self.told() {
            Want::Message { data, .. } => data,
            _ => Value::Null,
        }
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        let on = |on: bool| if on { ", chosen" } else { "" };
        let area = |id: u32, r: [f32; 4], name: String| Area { id, rect: rect(s, r), name };
        let mut all = vec![area(DONE, self.done(s), "Done".into()), area(REMOVE, self.remove(s), "Remove widget".into())];
        for (n, r) in Self::sizes().into_iter().enumerate() {
            all.push(area(n as u32, r, format!("Size {}{}", SIZES[n].2.to_lowercase(), on(self.tile.size == SIZES[n].0))));
        }
        for (n, r) in Self::places().into_iter().enumerate() {
            all.push(area(PLACES + n as u32, r, format!("{}{}", WHERE[n][0], on(self.top == (n == 1)))));
        }
        let step = self.step(s);
        for (line, n) in self.rows().into_iter().enumerate() {
            let (y, place, id) = (ROWS + step * line as f32, self.place(n), VALUES + 10 * n as u32);
            let name = Chosen(n, Mode::Degrees).name();
            if let Some(at) = place {
                if !self.small() && self.tile.values.len() > 1 {
                    all.push(area(id + GRIP, Self::grip(y, step), format!("Move {name} {}", if at > 0 { "up" } else { "down" })));
                }
                for (k, r) in Self::modes(y, step).into_iter().enumerate().filter(|_| has_use(n)) {
                    all.push(area(id + 1 + k as u32, r, format!("{name}: {}{}", MODES[k].2, on(self.tile.values[at].1 == MODES[k].0))));
                }
            }
            all.push(area(id, [PAD, y, INNER, step], format!("{name}{}", on(place.is_some()))));
        }
        if self.has_hour() {
            all.push(area(LAST_HOUR, [PAD, self.hour(s), INNER, HOUR], format!("Last hour, {}", if self.tile.hour { "on" } else { "off" })));
        }
        all
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let state = |id: u32| [self.hover, self.down].map(|now| now == Some(id));
        let mut pen = Pen { s, c, p, at };
        let (ink, soft) = (c.panel[0], pen.soft());
        pen.strong("Temperatures", 17.0, [PAD, 14.0, INNER, 22.0], 0.0, ink);
        pen.plain("Size", [PAD, 48.0, 60.0, 28.0], 0.0, ink);
        let sizes = Self::sizes();
        pen.cells(&std::array::from_fn::<_, 3, _>(|n| (sizes[n], SIZES[n].2)), self.tile.size as usize, |n| state(n as u32));
        pen.plain("Place", [PAD, 86.0, 60.0, 28.0], 0.0, ink);
        let places = Self::places();
        pen.cells(&std::array::from_fn::<_, 2, _>(|n| (places[n], WHERE[n][0])), self.top as usize, |n| state(PLACES + n as u32));
        pen.plain(WHERE[self.top as usize][1], [CELLS + 10.0, 116.0, INNER, 18.0], 0.0, soft);
        pen.strong("Values", 13.0, [PAD, 144.0, 100.0, 20.0], 0.0, ink);
        if let Some(note) = self.note() {
            pen.plain(&note, [PAD + 100.0, 144.0, INNER - 100.0, 20.0], 1.0, soft);
        }

        let (step, seen) = (self.step(s), self.tile.seen(&self.heat, false).len());
        for (line, n) in self.rows().into_iter().enumerate() {
            let (y, place, id) = (ROWS + step * line as f32, self.place(n), VALUES + 10 * n as u32);
            let held = self.down == Some(id + GRIP);
            pen.lit([PAD - 8.0, y + 1.0, INNER + 16.0, step - 2.0], 8.0, [state(id)[0] || held, state(id)[1] || held]);
            pen.check([PAD, y + (step - 18.0) / 2.0], place.is_some(), self.small());
            let modes = place.is_some() && has_use(n);
            let most = if modes { Self::modes(y, step)[0][0] - PAD - 36.0 } else { INNER - 60.0 };
            pen.plain(&Chosen(n, Mode::Degrees).name(), [PAD + 28.0, y, most, step], 0.0, if place.is_none_or(|at| at < seen) { ink } else { soft });
            let Some(at) = place else { continue };
            if modes {
                let (boxes, now) = (Self::modes(y, step), self.tile.values[at].1);
                let now = MODES.iter().position(|m| m.0 == now).unwrap_or(0);
                pen.cells(&std::array::from_fn::<_, 3, _>(|k| (boxes[k], MODES[k].1)), now, |k| state(id + 1 + k as u32));
            }
            if !self.small() && self.tile.values.len() > 1 {
                pen.lit([WIDE - PAD - 26.0, y + 2.0, 26.0, step - 4.0], 6.0, state(id + GRIP));
                pen.grip(Self::grip(y, step));
            }
        }
        if self.has_hour() {
            let y = self.hour(s);
            pen.lit([PAD - 8.0, y + 3.0, INNER + 16.0, HOUR - 6.0], 8.0, state(LAST_HOUR));
            pen.plain("Last hour", [PAD, y, INNER - 60.0, HOUR], 0.0, ink);
            pen.switch([WIDE - PAD - 40.0, y + 6.0], self.tile.hour);
        }
        pen.button("Remove widget", self.remove(s), state(REMOVE));
        pen.button("Done", self.done(s), state(DONE));
        Ok(())
    }

    fn words(&self) -> String {
        let values: Vec<String> = self.tile.seen(&self.heat, false).iter().map(|c| c.name()).collect();
        format!("Temperatures widget. Size {}. {}. It shows {}", SIZES[self.tile.size as usize].2.to_lowercase(), WHERE[self.top as usize][0], values.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desk::gallery::Gallery,
        draw::over,
        glass::{DARK, LIGHT},
        heat::tests::invented,
    };

    const S: Screen = Screen { id: 1, area: [0, 0, 1920, 1080], scale: 1.0 };

    fn heat() -> Arc<Heat> {
        invented([[Some(62), Some(11)], [Some(49), Some(3)], [Some(44), Some(2)], [Some(47), Some(58)], [Some(51), None]]).into()
    }

    fn editor(size: Size, values: &[usize]) -> Editor {
        let values = values.iter().map(|n| Chosen(*n, Mode::Degrees)).collect();
        Editor::new(Tile { size, values, hour: true }, false, heat())
    }

    fn click(w: &mut dyn Widget, id: u32) -> Want {
        w.event(Event::Press(id), Instant::now()).unwrap();
        w.event(Event::Release(Some(id)), Instant::now()).unwrap()
    }

    fn keys(e: &Editor) -> Vec<usize> {
        e.tile.values.iter().map(|c| c.0).collect()
    }

    fn of(n: usize, what: u32) -> u32 {
        VALUES + 10 * n as u32 + what
    }

    #[test]
    fn values_are_chosen_moved_and_taken_away() {
        let mut e = editor(Size::Medium, &[0, 1]);
        let Want::Message { name: "set", data } = click(&mut e, of(8, 0)) else { panic!("no message") };
        assert_eq!(Tile::read(&data).as_ref(), Some(&e.tile), "the host gets all of it");
        assert_eq!(keys(&e), [0, 1, 8]);
        click(&mut e, of(0, 2));
        assert_eq!(e.tile.values[0].1, Mode::Use);
        click(&mut e, of(8, GRIP));
        assert_eq!(keys(&e), [0, 8, 1], "one up");
        click(&mut e, of(0, GRIP));
        assert_eq!(keys(&e), [8, 0, 1], "the first one down");
        click(&mut e, of(0, GRIP));
        let now = Instant::now();
        e.event(Event::Press(of(1, GRIP)), now).unwrap();
        e.event(Event::Hover(Some(of(0, 0))), now).unwrap();
        assert_eq!(keys(&e), [1, 0, 8], "dragged to the top");
        e.event(Event::Hover(Some(of(4, 0))), now).unwrap();
        assert_eq!(keys(&e), [1, 0, 8], "not among those that are not chosen");
        assert!(matches!(e.event(Event::Release(None), now), Ok(Want::Message { name: "set", .. })), "told when it is let go");
        for n in [0, 1, 8] {
            click(&mut e, of(n, 0));
        }
        assert_eq!(keys(&e), [8], "the last one stays");
    }

    #[test]
    fn a_small_one_has_one_value_and_keeps_the_others_for_later() {
        let mut e = editor(Size::Medium, &[0, 1, 2]);
        click(&mut e, 0);
        assert_eq!(e.rows(), (0..10).collect::<Vec<_>>(), "nothing jumps when another one is chosen");
        click(&mut e, of(2, 0));
        assert_eq!(keys(&e), [2, 0, 1]);
        click(&mut e, of(9, 0));
        assert_eq!(keys(&e), [9, 2, 0, 1], "nothing is lost");
        click(&mut e, of(8, 0));
        assert_eq!(keys(&e), [8, 2, 0, 1], "only looked at");
        click(&mut e, of(9, 0));
        click(&mut e, of(9, 0));
        assert_eq!(keys(&e), [9, 2, 0, 1], "it stays chosen");
        let mut one = editor(Size::Small, &[0]);
        click(&mut one, of(1, 0));
        assert_eq!(keys(&one), [1], "one for one");
        assert!(!e.has_hour(), "nobody keeps an hour of that");
    }

    #[test]
    fn a_click_that_ends_beside_it_does_nothing() {
        let (mut e, now) = (editor(Size::Large, &[0]), Instant::now());
        e.event(Event::Press(REMOVE), now).unwrap();
        assert_eq!(e.event(Event::Release(Some(DONE)), now), Ok(Want::Redraw));
        assert!(matches!(click(&mut e, REMOVE), Want::Message { name: "remove", .. }));
        assert_eq!(click(&mut e, DONE), Want::Close);
        assert_eq!(e.event(Event::Release(Some(4)), now).map(|w| matches!(w, Want::Message { .. })), Ok(true), "a screen reader only lets go");
        assert!(e.top);
    }

    #[test]
    fn a_picture_can_be_clicked_or_dragged_out() {
        let (mut g, now) = (Gallery::new(heat()), Instant::now());
        assert_eq!(click(&mut g, 2), Want::Message { name: "add", data: json!({"size": "L"}) });
        g.event(Event::Press(0), now).unwrap();
        assert_eq!(g.event(Event::Hover(None), now), Ok(Want::Message { name: "drag", data: json!({"size": "S"}) }));
        assert_eq!(g.event(Event::Release(None), now), Ok(Want::Redraw), "only once");
        assert_eq!(g.event(Event::Hover(Some(1)), now), Ok(Want::Redraw), "the mouse alone takes nothing");
    }

    #[test]
    fn all_of_it_fits_on_the_screen_and_every_text_in_its_box() {
        for (area, scale) in [([0, 0, 1920, 1080], 1.0), ([0, 0, 1920, 1080], 1.5), ([0, 0, 1366, 768], 1.25), ([0, 0, 3840, 2160], 2.0)] {
            let s = Screen { id: 1, area, scale };
            for (size, _, name) in SIZES {
                let e = editor(size, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
                let all: [&dyn Widget; 2] = [&e, &Gallery::new(heat())];
                for w in all {
                    let [wide, high] = w.size(&s).unwrap();
                    assert!(wide <= area[2] && high <= area[3] - s.px(88.0), "{name}: {wide} x {high} on {area:?} at {scale}");
                    for a in w.areas(&s) {
                        let [x, y, w, h] = a.rect;
                        assert!(x >= 0 && y >= 0 && x + w <= wide && y + h <= high, "{} leaves the panel", a.name);
                        assert!(w.min(h) >= s.px(24.0) - 1, "{} is too small to hit: {w} x {h}", a.name);
                    }
                }
            }
            let fits = |text: &str, strong: bool, most: f32| {
                let size = 13.0 * scale;
                let w = if strong { crate::draw::Words::strong(text, size, 9999, false) } else { crate::draw::Words::new(text, size, 9999) };
                assert!(w.w <= s.px(most), "{text} at {scale}: {} of {}", w.w, s.px(most));
            };
            SIZES.iter().for_each(|size| fits(size.2, true, Editor::sizes()[0][2] - 12.0));
            WHERE.iter().for_each(|place| fits(place[0], true, Editor::places()[0][2] - 12.0));
            MODES.iter().for_each(|m| fits(m.1, true, m.3 - 8.0));
            (0..10).for_each(|n| fits(&Chosen(n, Mode::Degrees).name(), false, if has_use(n) { Editor::modes(0.0, 24.0)[0][0] - PAD - 36.0 } else { INNER - 60.0 }));
            fits("Medium shows the first 5", false, INNER - 100.0);
            fits("Remove widget", true, 112.0);
        }
    }

    /// PICS=folder. The gallery and the editor, dark and light, at 100 and 150 %, and without see-through effects.
    #[test]
    #[ignore]
    fn pictures_of_the_panels() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        for (name, c, scale, plain) in [("dark", &DARK, 1.5, false), ("light", &LIGHT, 1.5, false), ("dark-plain-100", &DARK, 1.0, true), ("light-plain-100", &LIGHT, 1.0, true)] {
            let (s, gap) = (Screen { scale, area: [0, 0, 2880, 1800], ..S }, 24);
            let mut reordered = editor(Size::Large, &[1, 0, 3, 8]);
            reordered.tile.values[0].1 = Mode::Both;
            (reordered.hover, reordered.down, reordered.top) = (Some(of(0, GRIP)), Some(of(0, GRIP)), true);
            let mut small = editor(Size::Small, &[2, 0]);
            small.hover = Some(of(5, 0));
            let off = Arc::new(Heat { now: [[None, Some(11)], [None; 2], [None, Some(2)], [None, Some(58)], [None; 2]], free: vec![('C', 212)], ..Heat::default() });
            let gallery = |heat: &Arc<Heat>| {
                let mut g = Gallery::new(heat.clone());
                g.event(Event::Hover(Some(1)), Instant::now()).unwrap();
                g
            };
            let all: [Box<dyn Widget>; 5] = [Box::new(editor(Size::Medium, &[0, 1, 2, 3, 4, 8])), Box::new(reordered), Box::new(small), Box::new(gallery(&heat())), Box::new(gallery(&off))];
            let sizes: Vec<[i32; 2]> = all.iter().map(|w| w.size(&s).unwrap()).collect();
            let top = sizes[..3].iter().map(|z| z[1]).max().unwrap() + 2 * gap;
            let mut sheet = Picture::new((3 * sizes[0][0] + 4 * gap).max(2 * sizes[3][0] + 3 * gap), top + sizes[3][1] + gap);
            let (w, h) = (sheet.w, sheet.h);
            sheet.px.iter_mut().enumerate().for_each(|(n, c)| *c = 0xff00_0000 | (90 + n as i32 % w * 120 / w) as u32 * 0x1_0000 | (130 - n as i32 / w * 60 / h) as u32 * 0x101);
            let mut x = gap;
            for (n, widget) in all.iter().enumerate() {
                if n == 3 {
                    x = gap;
                }
                let ([w, h], y) = (sizes[n], if n < 3 { gap } else { top });
                let glass = sheet.px[(y * sheet.w + x) as usize];
                sheet.round_box([x, y, w, h], 18.0 * scale, |_| if plain { c.plain } else { over(glass, c.tint, 1.0) });
                widget.draw(&s, c, &mut sheet, [x, y]).unwrap();
                x += w + gap;
            }
            crate::glass::tests::save(&folder.join(format!("panels-{name}.bmp")), &sheet);
        }
    }
}
