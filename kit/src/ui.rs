//! What a person does with a page, and what they see of it: mouse, keys, focus, scrolling, layers. There is no window and no clock in here: the time
//! is given in, so all of it can be tested.
use crate::{
    field::Edit,
    lay::*,
    moves::{Moves, Of, GROW, QUICK, RISE},
    node::*,
    text::{line, Fonts},
    tree::{flat, kids, mix, Item, Voice, What},
};
use std::{collections::HashMap, rc::Rc};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// How long the mouse rests before a tip comes, and how long a scroll bar stays after the last move.
const TIP: f64 = 500.0;
const BAR: f64 = 900.0;
/// The place at the right edge where the mouse takes the scroll bar.
const GRIP: f32 = 14.0;

/// The page itself, or something above it.
pub(crate) struct Sheet {
    pub key: u64,
    /// Its items: the first one, and the first one that is not part of it any more.
    pub items: (usize, usize),
    pub place: Place,
    /// The key of the node it grows out of.
    pub from: String,
    pub close: bool,
    pub modal: bool,
}

impl Sheet {
    /// It catches the keyboard, and a click beside it closes it.
    fn catches(&self) -> bool {
        self.modal || self.close
    }
    fn menu(&self) -> bool {
        matches!(self.place, Place::Under(_))
    }
}

/// A layer that is on its way out. Only a picture of it is left.
pub(crate) struct Ghost {
    pub items: Rc<Vec<Item>>,
    pub sheet: Sheet,
    /// How many layers were below it, the page counted too.
    pub place: usize,
}

/// What the page has to be told. The number is the one of the item, the layer or the key.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Say {
    Press(usize),
    Menu(usize),
    End(usize),
    Bool(usize, bool),
    Part(usize, f32),
    Which(usize, usize),
    Text(usize, String),
    Enter(usize),
    Close(usize),
    Key(usize),
}

/// What only the window can do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    Copy(String),
    Paste,
}

/// When it has to be looked at again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Next {
    Now,
    At(f64),
    #[default]
    Never,
}

/// What the button of the mouse holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Press(u64),
    Slider(u64),
    /// Of a scroll, and how far below the upper end of its thumb.
    Thumb(u64, f32),
    /// Choosing letters in a field.
    Letters,
}

pub(crate) struct Slide {
    pub at: f32,
    to: f32,
    /// How softly it follows, in ms.
    soft: f64,
    /// When it moved last.
    used: f64,
    /// The height for which the page was told that the end is near.
    said: f32,
}

/// A list that the kit opens by itself: of a `Select`, or for the right mouse button in a field.
struct Own {
    of: u64,
    rows: Vec<(&'static str, String, bool)>,
    chosen: Option<usize>,
}

pub(crate) struct Ui {
    pub items: Vec<Item>,
    /// From bottom to top. The first one is the page.
    pub sheets: Vec<Sheet>,
    pub ghosts: Vec<Ghost>,
    pub size: (f32, f32),
    pub scale: f32,
    pub now: f64,
    pub moves: Moves,
    pub fonts: Rc<Fonts>,
    /// Something looks different since the last picture.
    pub fresh: bool,
    /// For the page, in their order.
    pub says: Vec<Say>,
    pub asks: Vec<Ask>,
    pub mouse: Option<(f32, f32)>,
    /// The item under the mouse.
    pub under: Option<usize>,
    pub focus: Option<u64>,
    /// Only people who use the keyboard see where it is.
    pub seen: bool,
    pub edit: Option<Edit>,
    /// The page's keys, in their order.
    pub keys: Vec<Key>,
    /// How the look was before it changed, while it changes.
    pub looks: HashMap<u64, (Look, Option<Ink>)>,
    /// A short explanation, and the box it belongs to.
    pub tip: Option<(String, Rect)>,
    /// Half of the time in which a caret blinks. 0: it does not.
    pub blink: f64,
    /// Which of the buttons of Windows the mouse is over, and whether it is held.
    pub corner: Option<(usize, bool)>,
    /// The window fills the screen; it is the one in front.
    pub large: bool,
    pub front: bool,
    places: HashMap<u64, usize>,
    grab: Option<Grab>,
    /// What the first one of some quick clicks hit, and how many layers there were.
    first: (Option<u64>, usize),
    over: Vec<u64>,
    held: Vec<u64>,
    pub slides: HashMap<u64, Slide>,
    own: Option<Own>,
    /// The number of the first item that is not from the page.
    pages: usize,
    /// Where the right mouse button was pressed, until its menu is there, and where the menus that are open came from.
    click: Option<(f32, f32)>,
    points: HashMap<u64, (f32, f32)>,
    /// For each layer that catches the keyboard: where it was before.
    back: Vec<(u64, Option<u64>, bool)>,
    /// The place of the focus among all stops, for when its item goes away.
    spot: usize,
    rest: f64,
    /// When the caret began to blink, and whether it could be seen in the last picture.
    caret: f64,
    lit: bool,
    last: f64,
    /// What the page asked for in `update`. It counts for the next view.
    pub wish_focus: Option<String>,
    pub wish_reveal: Option<String>,
}

/// A scene as flat lists: its items and layers, their messages in the same order, what closes a layer, and the keys.
pub(crate) type Unfolded<M> = (Vec<Item>, Vec<Sheet>, Vec<Voice<M>>, Vec<Option<M>>, Vec<(Key, M)>);

pub(crate) fn unfold<M>(scene: Scene<M>) -> Unfolded<M> {
    let (mut items, mut voices, mut closes) = (vec![], vec![], vec![None]);
    flat(scene.body, 0, &mut items, &mut voices);
    let mut sheets = vec![Sheet { key: 0, items: (0, items.len()), place: Place::Fill, from: String::new(), close: false, modal: false }];
    for (n, l) in scene.layers.into_iter().enumerate() {
        let (key, at) = (if l.key.is_empty() { mix(1, n) } else { mix(1, &l.key) }, items.len());
        flat(l.node, key, &mut items, &mut voices);
        sheets.push(Sheet { key, items: (at, items.len()), place: l.place, from: l.from, close: l.close.is_some(), modal: l.modal });
        closes.push(l.close);
    }
    (items, sheets, voices, closes, scene.keys)
}

fn ink(what: &What) -> Option<Ink> {
    if let What::Text { ink, .. } | What::Icon { ink, .. } = what { Some(*ink) } else { None }
}

/// The number that a control shows, for its move to the next one.
fn value(what: &What) -> Option<f32> {
    match what {
        What::Switch(on) => Some(*on as u8 as f32),
        What::Slider(v) | What::Bar(Some(v)) | What::Ring(Some(v)) => Some(*v),
        What::Choice { at, .. } => Some(*at as f32),
        _ => None,
    }
}

impl Ui {
    pub fn new(fonts: Rc<Fonts>, scale: f32) -> Ui {
        Ui {
            items: vec![], sheets: vec![], ghosts: vec![], size: (0.0, 0.0), scale, now: 0.0, moves: Moves::default(), fonts, fresh: true, says: vec![], asks: vec![], mouse: None, under: None,
            focus: None, seen: false, edit: None, keys: vec![], looks: HashMap::new(), tip: None, blink: 530.0, corner: None, large: false, front: true, places: HashMap::new(), grab: None, first: (None, 0), over: vec![], held: vec![],
            slides: HashMap::new(), own: None, pages: 0, click: None, points: HashMap::new(), back: vec![], spot: 0, rest: 0.0, caret: 0.0, lit: true, last: 0.0, wish_focus: None, wish_reveal: None,
        }
    }

    pub fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn whole(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.0, self.size.1)
    }

    /// The buttons of Windows: make small, make large, close.
    pub fn corner_box(&self, n: usize) -> Rect {
        let w = self.px(46.0);
        Rect::new(self.size.0 - w * (3 - n) as f32, 0.0, w, self.px(32.0))
    }

    // --- a new view ---

    pub fn show(&mut self, items: Vec<Item>, sheets: Vec<Sheet>, size: (f32, f32)) {
        self.fonts.tidy();
        let same = !self.items.is_empty() && self.size == size;
        let old = std::mem::replace(&mut self.items, items);
        let old_sheets = std::mem::replace(&mut self.sheets, sheets);
        let old_places = std::mem::take(&mut self.places);
        (self.size, self.pages, self.fresh) = (size, self.items.len(), true);
        self.add_own();
        self.places = self.items.iter().enumerate().map(|(n, i)| (i.id, n)).collect();
        if let Some(p) = self.click.take() {
            if let Some(s) = self.sheets.iter().find(|s| s.menu() && !old_sheets.iter().any(|o| o.key == s.key)) {
                self.points.insert(s.key, p);
            }
        }
        self.arrange();
        if same {
            self.compare(&old, &old_places);
        }
        self.layers(old, old_sheets, same);
        self.keep_focus();
        let there = &self.places;
        self.slides.retain(|id, _| there.contains_key(id));
        for i in 0..self.items.len() {
            self.limit(i);
        }
        if let Some(key) = self.wish_focus.take() {
            if let Some(i) = self.find(&key).map(|i| self.first_active(i).unwrap_or(i)) {
                self.set_focus(Some(self.items[i].id), self.seen);
                self.reveal(i);
            }
        }
        if let Some(i) = self.wish_reveal.take().and_then(|key| self.find(&key)) {
            self.reveal(i);
        }
        self.near_end();
        self.light();
    }

    /// Puts everything into its place. Also after the scaling has changed.
    fn arrange(&mut self) {
        for n in 0..self.sheets.len() {
            let r = self.box_of(n);
            let at = self.sheets[n].items.0;
            Lays { items: &mut self.items, fonts: &self.fonts, scale: self.scale }.place(at, r);
        }
    }

    /// Where a layer lies. The page and an opened picture fill the window.
    fn box_of(&self, n: usize) -> Rect {
        let (sheet, all, edge) = (&self.sheets[n], self.whole(), self.px(8.0));
        if let Place::Fill = sheet.place {
            return all;
        }
        let mut items = self.items[sheet.items.0..sheet.items.1].to_vec();
        for i in &mut items {
            i.parent -= sheet.items.0;
        }
        let lays = Lays { items: &mut items, fonts: &self.fonts, scale: self.scale };
        let w = lays.wide(0).min(all.w - 2.0 * edge);
        let h = lays.tall(0, w);
        let anchor = match (&sheet.place, self.points.get(&sheet.key)) {
            (Place::Under(_), Some((x, y))) => Some((Rect::new(*x, *y, 0.0, 0.0), 0.0)),
            (Place::Under(key), None) => self.own.as_ref().filter(|_| key.is_empty()).and_then(|o| self.place_of(o.of)).or_else(|| self.find(key)).map(|i| (self.shown(i), self.px(4.0))),
            _ => None,
        };
        match (&sheet.place, anchor) {
            (Place::Bottom, _) => {
                let up = self.px(24.0);
                Rect::new(((all.w - w) / 2.0).round(), all.h - up - h, w, h)
            }
            (_, Some((a, gap))) => {
                let (above, below) = (a.y - gap - edge, all.h - edge - a.bottom() - gap);
                let down = h <= below || below >= above;
                let h = h.min(if down { below } else { above }.max(0.0));
                Rect::new(a.x.min(all.w - edge - w).max(edge).round(), if down { a.bottom() + gap } else { a.y - gap - h }.round(), w, h)
            }
            _ => all.centred(w, h.min(all.h - 2.0 * edge)),
        }
    }

    /// What is different from the view before goes there softly.
    fn compare(&mut self, old: &[Item], places: &HashMap<u64, usize>) {
        let beside = |all: &[Item], i: usize| { let (r, p) = (all[i].rect, all[all[i].parent].rect); (r.x - p.x, r.y - p.y) };
        for (i, item) in self.items.iter().enumerate() {
            let Some(was) = places.get(&item.id).map(|n| &old[*n]) else {
                if item.parent != i && places.contains_key(&self.items[item.parent].id) {
                    self.moves.go(item.id, Of::Shown, 0.0, 1.0, QUICK, self.now);
                }
                continue;
            };
            if !item.key.is_empty() && (was.rect.w, was.rect.h) == (item.rect.w, item.rect.h) && old[was.parent].id == self.items[item.parent].id {
                let (from, to) = (beside(old, places[&item.id]), beside(&self.items, i));
                if from != to && item.parent != i {
                    self.moves.go(item.id, Of::X, from.0 - to.0, 0.0, RISE, self.now);
                    self.moves.go(item.id, Of::Y, from.1 - to.1, 0.0, RISE, self.now);
                }
            }
            if let (Some(from), Some(to)) = (value(&was.what), value(&item.what)) {
                if from != to && !matches!(self.grab, Some(Grab::Slider(id)) if id == item.id) {
                    self.moves.go(item.id, Of::Value, from, to, RISE, self.now);
                }
            }
            if was.look != item.look || ink(&was.what) != ink(&item.what) {
                self.looks.insert(item.id, (was.look, ink(&was.what)));
                self.moves.go(item.id, Of::Look, 0.0, 1.0, QUICK, self.now);
            }
        }
    }

    /// Layers that came and layers that went.
    fn layers(&mut self, old: Vec<Item>, old_sheets: Vec<Sheet>, moving: bool) {
        for s in self.sheets.iter().skip(1) {
            if old_sheets.iter().any(|o| o.key == s.key) {
                continue;
            }
            self.ghosts.retain(|g| g.sheet.key != s.key);
            if moving {
                self.moves.go(s.key, Of::Sheet, 0.0, 1.0, if s.from.is_empty() { RISE } else { GROW }, self.now);
            }
            if s.catches() {
                self.back.push((s.key, self.focus, self.seen));
                // An answer to a question, or the place to type. The keyboard starts there.
                let all = s.items.0..s.items.1;
                let find = |test: &dyn Fn(&Item) -> bool| all.clone().find(|i| self.items[*i].active() && test(&self.items[*i]));
                let first = find(&|i| matches!(i.what, What::Field { .. }))
                    .or_else(|| find(&|i| matches!(i.what, What::Button { how: How::Main, .. })))
                    .or_else(|| find(&|i| i.on))
                    .or_else(|| find(&|i| !matches!(i.what, What::Button { how: How::Danger, .. })));
                let (id, seen) = (first.map(|i| self.items[i].id), self.seen && !(s.menu() && self.points.contains_key(&s.key)));
                self.focus = id;
                self.seen = seen;
                self.edit = first.and_then(|i| self.edit_of(i));
            }
        }
        let old = Rc::new(old);
        for (place, s) in old_sheets.into_iter().enumerate().skip(1) {
            if self.sheets.iter().any(|n| n.key == s.key) {
                continue;
            }
            self.points.remove(&s.key);
            if let Some(n) = self.back.iter().position(|b| b.0 == s.key) {
                let (_, id, seen) = self.back.remove(n);
                // Another layer that came at the same time already has the keyboard.
                if n == self.back.len() {
                    (self.focus, self.seen) = (id, seen || self.seen);
                    self.edit = self.focus_at().and_then(|i| self.edit_of(i));
                }
            }
            if moving {
                self.moves.go(s.key, Of::Sheet, 1.0, 0.0, if s.from.is_empty() { QUICK } else { GROW }, self.now);
                self.ghosts.push(Ghost { items: old.clone(), sheet: s, place });
            }
        }
    }

    // --- places ---

    pub fn find(&self, key: &str) -> Option<usize> {
        self.items.iter().position(|i| i.key == key)
    }

    pub fn place_of(&self, id: u64) -> Option<usize> {
        self.places.get(&id).copied()
    }

    pub fn focus_at(&self) -> Option<usize> {
        self.focus.and_then(|f| self.place_of(f))
    }

    fn within(&self, i: usize, around: usize) -> bool {
        i >= around && i <= around + self.items[around].below
    }

    /// From the item up to the first one of its layer.
    pub fn up(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(i), |i| Some(self.items[*i].parent).filter(|p| p != i))
    }

    pub fn sheet_of(&self, i: usize) -> usize {
        self.sheets.iter().position(|s| i >= s.items.0 && i < s.items.1).unwrap_or(0)
    }

    /// Its box as a person sees it now, with everything around it scrolled.
    pub fn shown(&self, i: usize) -> Rect {
        let up: f32 = self.up(i).skip(1).filter(|a| self.items[*a].what == What::Scroll).map(|a| self.scroll(self.items[a].id)).sum();
        self.items[i].rect.moved(0.0, -up)
    }

    /// The part of the window in which it can be seen.
    pub fn visible(&self, i: usize) -> Rect {
        self.up(i).skip(1).filter(|a| self.items[*a].what == What::Scroll).fold(self.shown(i).cut(self.whole()), |r, a| r.cut(self.shown(a)))
    }

    fn first_active(&self, i: usize) -> Option<usize> {
        (i..=i + self.items[i].below).find(|n| self.items[*n].active())
    }

    // --- scrolling ---

    pub fn scroll(&self, id: u64) -> f32 {
        self.slides.get(&id).map_or(0.0, |s| s.at.round())
    }

    /// How far it can be scrolled.
    pub fn room(&self, i: usize) -> f32 {
        let item = &self.items[i];
        kids(&self.items, i).map(|k| self.items[k].rect.bottom() + self.px(item.lay.pad[3]) - item.rect.bottom()).fold(0.0, f32::max)
    }

    fn slide(&mut self, id: u64) -> &mut Slide {
        self.slides.entry(id).or_insert(Slide { at: 0.0, to: 0.0, soft: 0.0, used: f64::MIN, said: -1.0 })
    }

    fn limit(&mut self, i: usize) {
        if self.items[i].what == What::Scroll && self.slides.contains_key(&self.items[i].id) {
            let room = self.room(i);
            let s = self.slide(self.items[i].id);
            (s.at, s.to) = (s.at.clamp(0.0, room), s.to.clamp(0.0, room));
        }
    }

    /// Scrolls by this many pixels. False: it is at its end already.
    pub fn scroll_by(&mut self, i: usize, by: f32, soft: f64) -> bool {
        let (room, now) = (self.room(i), self.now);
        let s = self.slide(self.items[i].id);
        let to = (s.to + by).clamp(0.0, room);
        if to == s.to {
            return false;
        }
        (s.to, s.soft, s.used) = (to, soft, now);
        self.tip = None;
        self.fresh = true;
        true
    }

    /// `by`: pixels, down is above 0. `soft`: a wheel with steps goes softly, a touchpad is already soft. Also without the animations of Windows:
    /// the eye follows the text here, and loses it when it jumps.
    pub fn wheel(&mut self, p: (f32, f32), by: f32, soft: bool) {
        let soft = if soft { 55.0 } else { 12.0 };
        let Some(i) = self.hit(p) else { return };
        for a in self.up(i).collect::<Vec<_>>() {
            if self.items[a].what == What::Scroll && self.scroll_by(a, by, soft) {
                return;
            }
        }
    }

    /// Scrolls so far that all of it can be seen.
    pub fn reveal(&mut self, i: usize) {
        let mut r = self.items[i].rect;
        let margin = self.px(12.0);
        for a in self.up(i).skip(1).collect::<Vec<_>>() {
            if self.items[a].what != What::Scroll {
                continue;
            }
            let (view, room) = (self.items[a].rect, self.room(a));
            let (up, down) = (r.y - margin - view.y, r.bottom() + margin - view.bottom());
            let (now, s) = (self.now, self.slide(self.items[a].id));
            let to = if s.to > up { up } else if s.to < down { down.min(up) } else { s.to };
            if to != s.to {
                (s.to, s.soft, s.used) = (to.clamp(0.0, room), 55.0, now);
            }
            r.y -= s.to;
            self.fresh = true;
        }
    }

    /// Tells the page when less than one height is left.
    fn near_end(&mut self) {
        for i in 0..self.pages {
            if self.items[i].what != What::Scroll {
                continue;
            }
            let (room, view) = (self.room(i), self.items[i].rect.h);
            let s = self.slide(self.items[i].id);
            if room - s.to < view && s.said != room {
                s.said = room;
                self.says.push(Say::End(i));
            }
        }
    }

    /// The thumb of a scroll bar, when there is something to scroll.
    pub fn thumb(&self, i: usize) -> Option<Rect> {
        let (view, room) = (self.shown(i), self.room(i));
        if room < 1.0 {
            return None;
        }
        let edge = self.px(3.0);
        let track = view.h - 2.0 * edge;
        let h = (track * view.h / (view.h + room)).max(self.px(32.0)).min(track);
        let y = view.y + edge + (track - h) * (self.slides.get(&self.items[i].id).map_or(0.0, |s| s.at) / room);
        let w = self.px(6.0);
        Some(Rect::new(view.right() - edge - w, y.round(), w, h.round()))
    }

    /// The mouse is at the right edge of a scroll, or holds its bar.
    pub fn at_bar(&self, i: usize) -> bool {
        let id = self.items[i].id;
        match self.grab {
            Some(Grab::Thumb(g, _)) => g == id,
            Some(_) => false,
            None => self.mouse.is_some_and(|p| self.bar_under(p) == Some(i)),
        }
    }

    /// How strong the bar of a scroll is: it comes while something moves, and goes again.
    pub fn bar(&self, i: usize) -> f32 {
        if self.at_bar(i) {
            return 1.0;
        }
        let gone = self.now - self.slides.get(&self.items[i].id).map_or(f64::MIN, |s| s.used) - BAR;
        (1.0 - gone / 200.0).clamp(0.0, 1.0) as f32
    }

    fn bar_under(&self, p: (f32, f32)) -> Option<usize> {
        let hit = self.hit(p)?;
        let found = self.up(hit).find(|a| self.items[*a].what == What::Scroll)?;
        let r = self.shown(found);
        (p.0 >= r.right() - self.px(GRIP) && self.room(found) >= 1.0 && self.slides.get(&self.items[found].id).is_some_and(|s| self.now - s.used < BAR + 200.0)).then_some(found)
    }

    // --- the mouse ---

    /// Nothing at this point wants the mouse, so it can move the window.
    pub fn title(&self, p: (f32, f32)) -> bool {
        let wants = |i: usize| { let i = &self.items[i]; i.press || i.menu || i.control() || !i.tip.is_empty() };
        // A click beside a menu closes it, also here.
        !self.sheets.iter().any(|s| s.close && !matches!(s.place, Place::Fill)) && !self.hit(p).is_some_and(|i| self.up(i).any(wants))
    }

    /// The topmost item at a point. What has nothing to press lets the mouse through to what is behind it.
    pub fn hit(&self, p: (f32, f32)) -> Option<usize> {
        for s in self.sheets.iter().rev() {
            if let Some((i, _)) = self.deepest(s.items.0, p) {
                return Some(i);
            }
            if s.catches() {
                return None;
            }
        }
        None
    }

    fn deepest(&self, i: usize, p: (f32, f32)) -> Option<(usize, bool)> {
        let item = &self.items[i];
        if !item.rect.has(p) {
            return None;
        }
        let inside = if item.what == What::Scroll { (p.0, p.1 + self.scroll(item.id)) } else { p };
        let mut first = None;
        for k in kids(&self.items, i).collect::<Vec<_>>().into_iter().rev() {
            match self.deepest(k, inside) {
                Some((n, true)) => return Some((n, true)),
                other => first = first.or(other),
            }
        }
        Some((first.map_or(i, |(n, _)| n), item.press || item.menu || item.control() || !item.tip.is_empty()))
    }

    /// What a click at this place presses. Nothing, when the first thing there is switched off.
    fn target(&self, p: (f32, f32)) -> Option<usize> {
        let hit = self.hit(p)?;
        self.up(hit).find(|a| self.items[*a].press || self.items[*a].control()).filter(|a| self.items[*a].active())
    }

    /// Finds out again what is under the mouse and where the keyboard is. Both come and go softly.
    fn light(&mut self) {
        if !self.sliding() {
            self.under = self.mouse.and_then(|p| self.hit(p));
        }
        self.under = self.under.filter(|u| *u < self.items.len());
        let path = |i: Option<usize>| -> Vec<u64> { i.map_or(vec![], |i| self.up(i).map(|a| self.items[a].id).collect()) };
        let (over, held) = (path(self.under), path(self.focus_at().filter(|_| self.seen)));
        let tip = |all: &[u64]| all.iter().filter_map(|id| self.place_of(*id)).find(|i| !self.items[*i].tip.is_empty()).map(|i| self.items[i].id);
        if tip(&over) != tip(&self.over) {
            self.rest = if self.tip.is_some() { self.now - TIP + 100.0 } else { self.now }; // the next one comes sooner
            self.tip = None;
            self.fresh = true;
        }
        for (of, old, new) in [(Of::Over, std::mem::replace(&mut self.over, over.clone()), over), (Of::Held, std::mem::replace(&mut self.held, held.clone()), held)] {
            for id in old.iter().filter(|i| !new.contains(i)) {
                self.moves.go(*id, of, 1.0, 0.0, QUICK, self.now);
                self.fresh = true;
            }
            for id in new.iter().filter(|i| !old.contains(i)) {
                self.moves.go(*id, of, 0.0, 1.0, QUICK, self.now);
                self.fresh = true;
            }
        }
    }

    /// How much the mouse is over it, 0 to 1.
    pub fn over(&self, id: u64) -> f32 {
        self.moves.now(id, Of::Over, self.over.contains(&id) as u8 as f32, self.now)
    }

    pub fn is_over(&self, id: u64) -> bool {
        self.over.contains(&id)
    }

    /// How much the keyboard is in it.
    pub fn held(&self, id: u64) -> f32 {
        self.moves.now(id, Of::Held, self.held.contains(&id) as u8 as f32, self.now)
    }

    /// How much it is pressed.
    pub fn down(&self, id: u64) -> f32 {
        let down = matches!(self.grab, Some(Grab::Press(g) | Grab::Slider(g)) if g == id) && self.over.contains(&id);
        self.moves.now(id, Of::Down, down as u8 as f32, self.now)
    }

    /// The mouse is over the node with this key. For the page.
    pub fn hovers(&self, key: &str) -> bool {
        self.find(key).is_some_and(|i| self.mouse.is_some_and(|p| self.visible(i).has(p)))
    }

    /// The key of the node with the keyboard, or of the nearest one around it.
    pub fn focused(&self) -> String {
        self.focus_at().and_then(|i| self.up(i).find(|a| !self.items[*a].key.is_empty())).map(|i| self.items[i].key.clone()).unwrap_or_default()
    }

    /// The mouse would write here, not point.
    pub fn letters(&self) -> bool {
        self.grab == Some(Grab::Letters) || self.under.is_some_and(|u| self.up(u).any(|a| matches!(self.items[a].what, What::Field { .. }) && !self.items[a].disabled))
    }

    pub fn moved(&mut self, p: Option<(f32, f32)>) {
        if self.mouse == p {
            return;
        }
        let was = self.mouse.and_then(|p| self.bar_under(p));
        self.mouse = p;
        match (self.grab, p) {
            (Some(Grab::Slider(id)), Some(p)) => self.slider_to(id, p.0),
            (Some(Grab::Letters), Some(p)) => {
                if let (Some(i), Some(at)) = (self.focus_at(), self.letter_at(p.0)) {
                    if let Some(e) = &mut self.edit {
                        e.go(at, true);
                    }
                    self.caret_moved(i);
                }
            }
            (Some(Grab::Thumb(id, below)), Some(p)) => {
                if let Some(i) = self.place_of(id) {
                    let (view, room, h) = (self.shown(i), self.room(i), self.thumb(i).map_or(1.0, |t| t.h));
                    let edge = self.px(3.0);
                    let to = ((p.1 - below - view.y - edge) / (view.h - 2.0 * edge - h).max(1.0) * room).clamp(0.0, room);
                    let now = self.now;
                    let s = self.slide(id);
                    (s.at, s.to, s.used) = (to, to, now);
                    self.fresh = true;
                    self.near_end();
                }
            }
            _ => {}
        }
        self.light();
        if was != self.mouse.and_then(|p| self.bar_under(p)) {
            if let Some(id) = was.map(|i| self.items[i].id) {
                let now = self.now;
                self.slide(id).used = now;
            }
            self.fresh = true;
        }
    }

    /// The left button goes down. `clicks`: 2 for a double click. `more`: with the shift key.
    pub fn pressed(&mut self, p: (f32, f32), clicks: u32, more: bool) {
        self.mouse = Some(p);
        self.hide_tip();
        self.show_focus(false);
        // The second one of two quick clicks is meant for what the first one hit. When that has opened or closed something, it has done its work.
        let hit = (self.bar_under(p).or_else(|| self.target(p)).map(|i| self.items[i].id), self.sheets.len());
        if clicks > 1 && self.first != hit {
            return;
        }
        self.first = hit;
        if let Some(n) = self.sheets.iter().rposition(|s| s.catches()) {
            if n > 0 && !self.items[self.sheets[n].items.0].rect.has(p) && !self.sheets[n + 1..].iter().any(|s| self.items[s.items.0].rect.has(p)) {
                if self.sheets[n].close {
                    self.close(n);
                }
                return;
            }
        }
        if let Some(i) = self.bar_under(p) {
            let (id, t) = (self.items[i].id, self.thumb(i).unwrap_or_default());
            if p.1 < t.y || p.1 >= t.bottom() {
                let page = self.items[i].rect.h * 0.9;
                self.scroll_by(i, if p.1 < t.y { -page } else { page }, 55.0);
            } else {
                self.grab = Some(Grab::Thumb(id, p.1 - t.y));
            }
            return;
        }
        let Some(i) = self.target(p) else {
            self.set_focus(None, false);
            return;
        };
        let id = self.items[i].id;
        match self.items[i].what {
            What::Field { .. } => {
                let fresh = self.focus != Some(id);
                self.set_focus(Some(id), false);
                let at = self.letter_at(p.0).unwrap_or(0);
                if let Some(e) = &mut self.edit {
                    match clicks {
                        1 => e.go(at, more && !fresh),
                        2 => { let w = e.word(at); (e.anchor, e.caret) = (w.start, w.end) }
                        _ => (e.anchor, e.caret) = (0, e.text.len()),
                    }
                }
                if clicks == 1 {
                    self.grab = Some(Grab::Letters);
                }
                self.caret_moved(i);
            }
            What::Slider(_) => {
                self.set_focus(Some(id), false);
                self.grab = Some(Grab::Slider(id));
                self.slider_to(id, p.0);
            }
            What::Select { .. } => {
                self.set_focus(Some(id), false);
                self.open(i, None);
            }
            _ => {
                self.set_focus(Some(id), false);
                self.grab = Some(Grab::Press(id));
                self.moves.go(id, Of::Down, 0.0, 1.0, QUICK, self.now);
            }
        }
        self.light();
        self.fresh = true;
    }

    /// The left button goes up. None: the mouse was taken away meanwhile.
    pub fn released(&mut self, p: Option<(f32, f32)>) {
        let Some(grab) = self.grab.take() else { return };
        self.fresh = true;
        if let Grab::Press(id) | Grab::Slider(id) = grab {
            self.moves.go(id, Of::Down, 1.0, 0.0, QUICK, self.now);
        }
        if let (Grab::Press(id), Some(p)) = (grab, p) {
            self.mouse = Some(p);
            if let Some(i) = self.target(p).filter(|i| self.items[*i].id == id) {
                if let What::Choice { all, .. } = &self.items[i].what {
                    let (r, n) = (self.shown(i), all.len().max(1));
                    let at = ((p.0 - r.x) / r.w * n as f32) as usize;
                    self.says.push(Say::Which(i, at.min(n - 1)));
                } else {
                    self.act(i);
                }
            }
        }
        self.light();
    }

    pub fn right(&mut self, p: (f32, f32)) {
        self.mouse = Some(p);
        self.hide_tip();
        if self.grab.is_some() {
            return;
        }
        if self.sheets.last().is_some_and(|s| s.menu() && !self.items[s.items.0].rect.has(p)) {
            return self.close(self.sheets.len() - 1);
        }
        let Some(hit) = self.hit(p) else { return };
        let field = self.up(hit).find(|a| matches!(self.items[*a].what, What::Field { .. }) && self.items[*a].active());
        if let Some(i) = field {
            if self.focus != Some(self.items[i].id) {
                self.set_focus(Some(self.items[i].id), false);
            }
            return self.open(i, Some(p));
        }
        let menu = self.up(hit).find(|a| self.items[*a].menu && !self.items[*a].disabled);
        if let Some(i) = menu {
            if let Some(t) = self.target(p) {
                self.set_focus(Some(self.items[t].id), false);
            }
            self.click = Some(p);
            self.says.push(Say::Menu(i));
        }
    }

    fn slider_to(&mut self, id: u64, x: f32) {
        if let Some(i) = self.place_of(id) {
            let (r, knob) = (self.shown(i), self.px(16.0));
            self.says.push(Say::Part(i, ((x - r.x - knob / 2.0) / (r.w - knob).max(1.0)).clamp(0.0, 1.0)));
        }
    }

    // --- what is pressed ---

    /// What a click, Enter or Space does with it.
    pub fn act(&mut self, i: usize) {
        if !self.items[i].active() {
            return;
        }
        if i >= self.pages {
            return self.choose(i);
        }
        match self.items[i].what {
            What::Switch(on) => self.says.push(Say::Bool(i, !on)),
            What::Select { .. } => self.open(i, None),
            _ if self.items[i].press => self.says.push(Say::Press(i)),
            _ => {}
        }
    }

    /// The thing whose list the kit has opened.
    pub fn opened(&self) -> Option<u64> {
        self.own.as_ref().map(|o| o.of)
    }

    fn close(&mut self, n: usize) {
        if self.own.is_some() && n == self.sheets.len() - 1 {
            self.own = None;
            self.again();
        } else {
            self.says.push(Say::Close(n));
        }
    }

    /// The same page once more, with or without a list of the kit's own.
    fn again(&mut self) {
        let mut items = self.items.clone();
        items.truncate(self.pages);
        let mut sheets = vec![];
        for s in &self.sheets {
            if s.items.1 <= self.pages {
                let place = match &s.place { Place::Fill => Place::Fill, Place::Centre => Place::Centre, Place::Bottom => Place::Bottom, Place::Under(k) => Place::Under(k.clone()) };
                sheets.push(Sheet { key: s.key, items: s.items, place, from: s.from.clone(), close: s.close, modal: s.modal });
            }
        }
        self.show(items, sheets, self.size);
    }

    /// Opens the list of a `Select`, or the menu of a field.
    fn open(&mut self, i: usize, at: Option<(f32, f32)>) {
        let own = match &self.items[i].what {
            What::Select { all, at } => Own { of: self.items[i].id, rows: all.iter().map(|t| ("", t.clone(), true)).collect(), chosen: Some(*at) },
            What::Field { secret, .. } => {
                let some = self.edit.as_ref().is_some_and(|e| !e.chosen().is_empty());
                let rows = [("\u{e8c6}", "Cut", some && !secret), ("\u{e8c8}", "Copy", some && !secret), ("\u{e77f}", "Paste", true), ("\u{e8b3}", "Select all", self.edit.as_ref().is_some_and(|e| !e.text.is_empty()))];
                Own { of: self.items[i].id, rows: rows.map(|(g, t, on)| (g, t.to_string(), on)).into(), chosen: None }
            }
            _ => return,
        };
        self.own = Some(own);
        self.click = at;
        self.again();
    }

    /// Adds the open list as a layer.
    fn add_own(&mut self) {
        let Some(own) = &self.own else { return };
        let Some(i) = self.items.iter().position(|i| i.id == own.of) else {
            self.own = None;
            return;
        };
        let rows = own.rows.iter().enumerate().map(|(n, (glyph, words, on))| {
            let here = own.chosen == Some(n);
            let sign = icon(glyph.chars().next().unwrap_or(if here { '\u{e73e}' } else { ' ' })).ink(if here { Ink::Main } else { Ink::Second });
            row([sign, text(words.clone()).wide()]).gap(10.0).pads(8.0, 0.0).height(32.0).radius(6.0).hover(Fill::Veil).press(n).on(here).disabled(!on)
        });
        let mut list = column([scroll(column(rows), None)]).pad(4.0).fill(Fill::Raised).radius(10.0).line().shadow();
        list.lay.min_width = if own.chosen.is_some() { self.items[i].rect.w / self.scale } else { 160.0 };
        let (key, at) = (mix(2, own.of), self.items.len());
        flat::<usize>(list, key, &mut self.items, &mut vec![]);
        self.sheets.push(Sheet { key, items: (at, self.items.len()), place: Place::Under(String::new()), from: String::new(), close: true, modal: false });
    }

    /// A row of the kit's own list was pressed.
    fn choose(&mut self, i: usize) {
        let Some(own) = &self.own else { return };
        let Some(n) = kids(&self.items, self.items[i].parent).position(|k| k == i) else { return };
        let (of, select) = (own.of, own.chosen.is_some());
        self.own = None;
        self.again();
        let Some(i) = self.place_of(of) else { return };
        if select {
            self.says.push(Say::Which(i, n));
        } else {
            self.edit_key([VK_X, VK_C, VK_V, VK_A][n], true, false);
        }
    }

    // --- the keyboard ---

    /// The lowest layer that the keyboard can reach.
    pub fn base(&self) -> usize {
        self.sheets.iter().rposition(|s| s.catches()).unwrap_or(0)
    }

    /// What the arrow keys go through: the things in a grid, or kids that can be pressed and are not buttons, when there are at least two of them.
    pub fn members(&self, i: usize) -> Vec<usize> {
        let grid = matches!(self.items[i].what, What::Grid(_));
        let test = |k: usize| {
            let item = &self.items[k];
            if grid { self.first_active(k) } else { (item.press && !item.disabled && !item.control() && !matches!(item.what, What::Button { .. })).then_some(k) }
        };
        let all: Vec<usize> = kids(&self.items, i).filter_map(test).collect();
        if all.len() > 1 { all } else { vec![] }
    }

    /// Where the Tab key stops, in the order of reading. A group is one stop: the arrow keys go through it.
    pub fn stops(&self) -> Vec<usize> {
        let mut out = vec![];
        for s in &self.sheets[self.base()..] {
            self.walk(s.items.0, &mut out);
        }
        out
    }

    fn walk(&self, i: usize, out: &mut Vec<usize>) {
        if self.items[i].active() {
            out.push(i);
        }
        let (members, focus) = (self.members(i), self.focus_at());
        let one = members.iter().find(|m| focus.is_some_and(|f| kids(&self.items, i).any(|k| self.within(f, k) && self.within(**m, k))))
            .or_else(|| members.iter().find(|m| self.items[**m].on)).or(members.first());
        for k in kids(&self.items, i).collect::<Vec<_>>() {
            if !members.iter().any(|m| self.within(*m, k) && Some(m) != one) {
                self.walk(k, out);
            }
        }
    }

    pub fn set_focus(&mut self, id: Option<u64>, seen: bool) {
        self.show_focus(seen);
        if self.focus != id {
            self.focus = id;
            self.edit = self.focus_at().and_then(|i| self.edit_of(i));
            self.caret = self.now;
            self.fresh = true;
        }
        if let Some(i) = self.focus_at() {
            self.spot = self.stops().iter().position(|s| *s == i).unwrap_or(0);
        }
        self.light();
    }

    fn show_focus(&mut self, seen: bool) {
        self.fresh |= self.seen != seen;
        self.seen = seen;
    }

    fn edit_of(&self, i: usize) -> Option<Edit> {
        if let What::Field { text, .. } = &self.items[i].what { Some(Edit::new(text, &self.fonts)) } else { None }
    }

    /// After a new view: the text of the page counts, and when the item is gone the keyboard goes to what is in its place.
    fn keep_focus(&mut self) {
        if let (Some(i), Some(e)) = (self.focus_at(), &mut self.edit) {
            if let What::Field { text, .. } = &self.items[i].what {
                if *text != e.string() {
                    e.replace(text, &self.fonts);
                }
            }
        }
        let lost = self.focus.is_some() && self.focus_at().map_or(true, |i| !self.items[i].active() || self.sheet_of(i) < self.base());
        if lost {
            let stops = self.stops();
            let next = stops.get(self.spot).or(stops.last()).filter(|_| self.seen).map(|i| self.items[*i].id);
            self.focus = None;
            self.edit = None;
            if next.is_some() {
                self.set_focus(next, true);
            }
        }
    }

    /// A key goes down. False: Windows may do something with it.
    pub fn key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool, again: bool) -> bool {
        self.hide_tip();
        if alt {
            return false;
        }
        if key == VK_ESCAPE {
            if self.grab.take().is_some() {
                self.fresh = true;
            } else if let Some(n) = self.sheets.iter().rposition(|s| s.close) {
                self.close(n);
            } else if self.focus.is_some() {
                self.set_focus(None, false);
            }
            return true;
        }
        if key == VK_TAB {
            let stops = self.stops();
            let at = self.focus_at().and_then(|f| stops.iter().position(|s| *s == f));
            let n = stops.len();
            if n > 0 {
                let to = match (at, shift) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(at), false) => (at + 1) % n,
                    (Some(at), true) => (at + n - 1) % n,
                };
                self.go_to(stops[to]);
            }
            return true;
        }
        if self.edit.is_some() && self.edit_key(key, ctrl, shift) {
            return true;
        }
        if !ctrl && self.control_key(key) {
            return true;
        }
        if matches!(key, VK_RETURN | VK_SPACE) && !ctrl && self.edit.is_none() {
            if let Some(i) = self.focus_at().filter(|i| self.items[*i].active()) {
                if !again {
                    self.act(i);
                }
                return true;
            }
        }
        if key == VK_APPS || key == VK_F10 && shift {
            if let Some(i) = self.focus_at() {
                let menu = self.up(i).find(|a| self.items[*a].menu);
                if self.edit.is_some() {
                    self.open(i, None);
                } else if let Some(m) = menu {
                    self.show_focus(true);
                    self.says.push(Say::Menu(m));
                }
            }
            return true;
        }
        let page = |k: &Key| match *k {
            Key::Left => key == VK_LEFT && !ctrl,
            Key::Right => key == VK_RIGHT && !ctrl,
            Key::Delete => key == VK_DELETE && !ctrl,
            Key::Space => key == VK_SPACE && !ctrl,
            Key::Ctrl(c) => ctrl && !shift && key == sign_key(c),
            Key::F(n) => key.0 == VK_F1.0 + n.max(1) as u16 - 1 && !ctrl,
        };
        if let Some(n) = self.keys.iter().position(page).filter(|_| self.edit.is_none() || ctrl || key.0 >= VK_F1.0) {
            if !again || matches!(self.keys[n], Key::Left | Key::Right) {
                self.says.push(Say::Key(n));
            }
            return true;
        }
        self.edit.is_none() && !ctrl && self.scroll_key(key)
    }

    fn go_to(&mut self, i: usize) {
        self.set_focus(Some(self.items[i].id), true);
        self.reveal(i);
    }

    /// Arrow keys and the like for a slider, a choice, a closed list, and for going through a group.
    fn control_key(&mut self, key: VIRTUAL_KEY) -> bool {
        let Some(i) = self.focus_at() else { return false };
        let by = match key {
            VK_LEFT | VK_UP => -1.0,
            VK_RIGHT | VK_DOWN => 1.0,
            _ => 0.0,
        };
        match &self.items[i].what {
            _ if !self.items[i].active() => {}
            What::Slider(v) if by != 0.0 || matches!(key, VK_HOME | VK_END) => {
                let by = if matches!(key, VK_UP | VK_DOWN) { -by } else { by }; // up is more
                let to = match key { VK_HOME => 0.0, VK_END => 1.0, _ => (v + 0.05 * by).clamp(0.0, 1.0) };
                self.says.push(Say::Part(i, to));
                self.show_focus(true);
                return true;
            }
            What::Choice { all, at } if by != 0.0 => {
                let to = (*at as f32 + by).clamp(0.0, all.len().saturating_sub(1) as f32) as usize;
                if to != *at {
                    self.says.push(Say::Which(i, to));
                }
                self.show_focus(true);
                return true;
            }
            What::Select { .. } if matches!(key, VK_UP | VK_DOWN) => {
                self.show_focus(true);
                self.open(i, None);
                return true;
            }
            _ => {}
        }
        if by == 0.0 && !matches!(key, VK_HOME | VK_END) {
            return false;
        }
        for group in self.up(i).skip(1).collect::<Vec<_>>() {
            let all = self.members(group);
            let Some(n) = all.iter().position(|m| kids(&self.items, group).any(|k| self.within(*m, k) && self.within(i, k))) else { continue };
            // A person who never touched the arrow keys may want them for the page: the next picture, for example.
            let page = self.keys.iter().any(|k| matches!((k, key), (Key::Left, VK_LEFT) | (Key::Right, VK_RIGHT)));
            if page && !self.seen {
                return false;
            }
            if let Some(to) = self.toward(group, &all, n, key) {
                self.go_to(to);
                return true;
            }
            if matches!(key, VK_UP | VK_DOWN) && matches!(self.items[group].what, What::Column | What::Grid(_)) {
                return true; // at the end of a list nothing happens, also no scrolling
            }
        }
        false
    }

    /// The next one of a group in this direction.
    fn toward(&self, group: usize, all: &[usize], n: usize, key: VIRTUAL_KEY) -> Option<usize> {
        let lines = matches!(self.items[group].what, What::Grid(_) | What::Wrap);
        match key {
            VK_HOME => return all.first().copied(),
            VK_END => return all.last().copied(),
            VK_LEFT if lines => return n.checked_sub(1).map(|n| all[n]),
            VK_RIGHT if lines => return all.get(n + 1).copied(),
            _ => {}
        }
        let me = self.items[all[n]].rect;
        let far = |i: usize| {
            let r = self.items[i].rect;
            let ((x, y), (mx, my)) = (r.middle(), me.middle());
            let (along, aside, past) = match key {
                VK_LEFT => (mx - x, y - my, r.right() <= mx),
                VK_RIGHT => (x - mx, y - my, r.x >= mx),
                VK_UP => (my - y, x - mx, r.bottom() <= my),
                _ => (y - my, x - mx, r.y >= my),
            };
            (past && along > 0.0).then_some(along + 2.0 * aside.abs())
        };
        all.iter().filter_map(|i| far(*i).map(|d| (d, *i))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i)
    }

    fn scroll_key(&mut self, key: VIRTUAL_KEY) -> bool {
        let around = self.focus_at().and_then(|f| self.up(f).find(|a| self.items[*a].what == What::Scroll && self.room(*a) >= 1.0));
        let first = self.sheets[self.base()].items;
        let Some(i) = around.or_else(|| (first.0..first.1).find(|a| self.items[*a].what == What::Scroll && self.room(*a) >= 1.0)) else { return false };
        let page = self.items[i].rect.h * 0.9;
        let by = match key {
            VK_UP => -self.px(64.0),
            VK_DOWN => self.px(64.0),
            VK_PRIOR => -page,
            VK_NEXT => page,
            VK_HOME => f32::MIN / 2.0,
            VK_END => f32::MAX / 2.0,
            _ => return false,
        };
        self.scroll_by(i, by, 55.0);
        self.near_end();
        true
    }

    // --- a field ---

    /// What a key does while somebody types. False: it is not for the field.
    fn edit_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let (Some(i), Some(mut e)) = (self.focus_at(), self.edit.take()) else { return false };
        let secret = matches!(self.items[i].what, What::Field { secret: true, .. });
        let word = ctrl && !secret; // where the words end would say something about the secret
        let fonts = self.fonts.clone();
        let mut changed = false;
        let copy = (ctrl && key == VK_C || ctrl && key == VK_INSERT) && !secret;
        let cut = (ctrl && key == VK_X || shift && key == VK_DELETE) && !secret;
        let mut mine = true;
        match key {
            _ if copy || cut => {
                if !e.chosen().is_empty() {
                    self.asks.push(Ask::Copy(e.chosen_text()));
                    changed = cut && e.insert("", false, &fonts);
                }
            }
            VK_V if ctrl => self.asks.push(Ask::Paste),
            VK_INSERT if shift => self.asks.push(Ask::Paste),
            VK_A if ctrl => (e.anchor, e.caret) = (0, e.text.len()),
            VK_Z if ctrl => changed = e.undo(!shift, &fonts),
            VK_Y if ctrl => changed = e.undo(false, &fonts),
            VK_LEFT | VK_RIGHT => {
                let right = key == VK_RIGHT;
                let to = if !e.chosen().is_empty() && !shift && !word { if right { e.chosen().end } else { e.chosen().start } } else { e.next(right, word) };
                e.go(to, shift);
            }
            VK_HOME => e.go(0, shift),
            VK_END => e.go(usize::MAX, shift),
            VK_BACK => changed = e.erase(e.next(false, word), &fonts),
            VK_DELETE => changed = e.erase(e.next(true, word), &fonts),
            VK_RETURN => self.says.push(Say::Enter(i)),
            // These are letters: they come again as text.
            _ => mine = !ctrl && (key == VK_SPACE || key.0 >= VK_0.0 && key.0 <= VK_Z.0),
        }
        let text = changed.then(|| e.string());
        self.edit = Some(e);
        if let Some(text) = text {
            self.says.push(Say::Text(i, text));
        }
        if mine {
            self.caret_moved(i);
        }
        mine
    }

    /// Letters from the keyboard, from an input method, or from the clipboard.
    pub fn typed(&mut self, text: &str, typing: bool) {
        let fonts = self.fonts.clone();
        if let (Some(i), Some(e)) = (self.focus_at(), &mut self.edit) {
            if e.insert(text, typing, &fonts) {
                let text = e.string();
                self.says.push(Say::Text(i, text));
                self.caret_moved(i);
            }
        }
    }

    /// The box for the letters of a field.
    pub fn letters_box(&self, item: &Item, r: Rect) -> Rect {
        let sign = matches!(item.what, What::Field { icon: Some(_), .. });
        let left = self.px(INSET) + if sign { self.px(SMALL_SIGN) + self.px(GAP) } else { 0.0 };
        let high = line(Style::Body, self.scale);
        Rect::new(r.x + left, r.y + ((r.h - high) / 2.0).round(), (r.w - left - self.px(INSET)).max(1.0), high)
    }

    /// The letters of a field as they are drawn.
    pub fn letters_of(&self, item: &Item, e: &Edit) -> Option<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout> {
        let secret = matches!(item.what, What::Field { secret: true, .. });
        self.fonts.layout(&if secret { "●".repeat(e.text.len()) } else { e.string() }, Style::Body, self.scale, 1e6).ok()
    }

    fn letter_at(&self, x: f32) -> Option<usize> {
        let (i, e) = (self.focus_at()?, self.edit.as_ref()?);
        let item = &self.items[i];
        Some(crate::text::place(&self.letters_of(item, e)?, x - self.letters_box(item, self.shown(i)).x + e.x))
    }

    /// Where the caret stands, from the start of the text.
    fn caret_x(&self, i: usize, e: &Edit, at: usize) -> f32 {
        self.letters_of(&self.items[i], e).map_or(0.0, |l| crate::text::at(&l, at).round())
    }

    /// The box of the caret in the window: for painting it, and for the window of an input method.
    pub fn caret_box(&self) -> Option<Rect> {
        let (i, e) = (self.focus_at()?, self.edit.as_ref()?);
        let r = self.letters_box(&self.items[i], self.shown(i));
        Some(Rect { x: r.x + self.caret_x(i, e, e.caret) - e.x, w: self.px(1.0).max(1.0), ..r })
    }

    /// It can be seen now, and does not stand still any more.
    pub fn caret_on(&self) -> bool {
        // Windows also stops the blinking after a while.
        self.blink <= 0.0 || self.now - self.caret > 5000.0 || (self.now - self.caret) / self.blink % 2.0 < 1.0
    }

    /// Keeps the caret inside the field, and lets it blink from the start.
    fn caret_moved(&mut self, i: usize) {
        let Some(e) = &self.edit else { return };
        let (caret, end, w) = (self.caret_x(i, e, e.caret), self.caret_x(i, e, e.text.len()), self.letters_box(&self.items[i], self.shown(i)).w - 1.0);
        let x = e.x.min(caret).max(caret - w).min((end - w).max(0.0)).max(0.0);
        if let Some(e) = &mut self.edit {
            e.x = x;
        }
        self.caret = self.now;
        self.fresh = true;
    }

    // --- time ---

    fn sliding(&self) -> bool {
        self.slides.values().any(|s| s.at != s.to)
    }

    fn hide_tip(&mut self) {
        self.fresh |= self.tip.take().is_some();
        self.rest = f64::INFINITY; // it comes back when the mouse goes to something else
    }

    /// Time goes on: what moves goes a step further.
    pub fn tick(&mut self, now: f64) -> Next {
        let step = (now - std::mem::replace(&mut self.last, now)).clamp(0.0, 50.0);
        self.now = now;
        let on = self.caret_on();
        self.fresh |= std::mem::replace(&mut self.lit, on) != on && self.edit.is_some();
        let sliding = self.sliding();
        for s in self.slides.values_mut().filter(|s| s.at != s.to) {
            let left = (s.to - s.at) * if s.soft > 0.0 { (-step / s.soft).exp() as f32 } else { 0.0 };
            s.at = if left.abs() < 0.5 { s.to } else { s.to - left };
            s.used = now;
        }
        if sliding {
            self.near_end();
            self.light();
        }
        let moving = self.moves.busy(now);
        let moves = &self.moves;
        self.looks.retain(|id, _| moves.has(*id, Of::Look));
        self.ghosts.retain(|g| moves.has(g.sheet.key, Of::Sheet));
        if sliding || moving {
            self.fresh = true;
            return Next::Now;
        }
        let mut next = f64::INFINITY;
        let tip = self.over.iter().filter_map(|id| self.place_of(*id)).find(|i| !self.items[*i].tip.is_empty());
        if let (Some(i), None, None) = (tip, &self.tip, self.grab) {
            if now >= self.rest + TIP {
                self.tip = Some((self.items[i].tip.clone(), self.shown(i)));
                self.moves.go(1, Of::Sheet, 0.0, 1.0, QUICK, now);
                self.fresh = true;
                return Next::Now;
            }
            next = next.min(self.rest + TIP);
        }
        for s in self.slides.values() {
            let gone = now - s.used;
            if gone < BAR + 200.0 {
                self.fresh |= gone >= BAR;
                next = next.min(if gone < BAR { s.used + BAR } else { now });
            }
        }
        if self.edit.is_some() && self.blink > 0.0 && now - self.caret <= 5000.0 {
            let half = (((now - self.caret) / self.blink).floor() + 1.0) * self.blink;
            next = next.min(self.caret + half.min(5001.0)); // once more after the last one, so that it does not end unseen
        }
        if self.items.iter().any(|i| matches!(i.what, What::Bar(None) | What::Ring(None))) && !self.moves.calm {
            (next, self.fresh) = (next.min(now + 33.0), true);
        }
        match next {
            n if n <= now => Next::Now,
            f64::INFINITY => Next::Never,
            n => Next::At(n),
        }
    }
}

/// The key for a letter or a sign together with Ctrl.
fn sign_key(c: char) -> VIRTUAL_KEY {
    match c.to_ascii_uppercase() {
        c @ ('A'..='Z' | '0'..='9') => VIRTUAL_KEY(c as u16),
        ',' => VK_OEM_COMMA,
        '.' => VK_OEM_PERIOD,
        '+' | '=' => VK_OEM_PLUS,
        '-' => VK_OEM_MINUS,
        _ => VIRTUAL_KEY(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window of 800 x 600 with this page and these layers.
    struct Stage {
        ui: Ui,
        now: f64,
    }

    impl Stage {
        fn new() -> Stage {
            Stage { ui: Ui::new(Rc::new(Fonts::new().unwrap()), 1.0), now: 0.0 }
        }
        fn show(&mut self, body: Node<u32>, layers: Vec<Layer<u32>>) {
            let (items, sheets, ..) = unfold(Scene { body, layers, keys: vec![] });
            self.ui.show(items, sheets, (800.0, 600.0));
        }
        /// Lets this much time go by, in steps of one picture. How often there was something to do.
        fn wait(&mut self, ms: f64) -> usize {
            let (end, mut n) = (self.now + ms, 0);
            loop {
                self.now += 16.0;
                match self.ui.tick(self.now) {
                    Next::Now => n += 1,
                    Next::At(t) if t < end => self.now = self.now.max(t - 16.0),
                    _ => self.now = end,
                }
                if self.now >= end {
                    self.ui.tick(self.now);
                    return n;
                }
            }
        }
        fn key(&mut self, key: VIRTUAL_KEY) {
            self.ui.key(key, false, false, false, false);
        }
        fn at(&self, key: &str) -> (f32, f32) {
            self.ui.shown(self.ui.find(key).unwrap()).middle()
        }
        fn click(&mut self, key: &str) {
            let p = self.at(key);
            self.ui.pressed(p, 1, false);
            self.ui.released(Some(p));
        }
        /// Two quick clicks at one place. After the first one the page has these layers. What was pressed.
        fn twice(&mut self, p: (f32, f32), layers: Vec<Layer<u32>>) -> Vec<String> {
            self.ui.pressed(p, 1, false);
            self.ui.released(Some(p));
            let mut all = self.pressed();
            self.show(page(), layers);
            self.ui.pressed(p, 2, false);
            self.ui.released(Some(p));
            all.extend(self.pressed());
            all
        }
        fn says(&mut self) -> Vec<Say> {
            std::mem::take(&mut self.ui.says)
        }
        /// The key of what was pressed.
        fn pressed(&mut self) -> Vec<String> {
            let ui = &mut self.ui;
            std::mem::take(&mut ui.says).into_iter().map(|s| match s { Say::Press(i) => ui.items[i].key.clone(), s => format!("{s:?}") }).collect()
        }
    }

    fn thing(key: &str) -> Node<u32> {
        row([]).key(key).height(40.0).press(1)
    }
    fn layer(key: &str, node: Node<u32>, place: Place, close: Option<u32>, modal: bool) -> Layer<u32> {
        Layer { key: key.into(), node, place, from: String::new(), close, modal }
    }
    /// A field, four cards in two columns with a button in each, and a button.
    fn page() -> Node<u32> {
        let card = |n: usize| pile([row([]), column([icon_button('\u{e712}', "More", How::OnPicture, 9).key(format!("more{n}"))]).along(Align::End)]).key(format!("card{n}")).height(100.0).press(1).menu(2);
        column([field("", "Search", |_| 3).key("search"), grid(300.0, (0..4).map(card)).key("grid").gap(10.0), button("Done", How::Main, 5).key("done")]).pad(20.0).gap(10.0)
    }

    #[test]
    fn tab_goes_in_the_order_of_reading_and_a_grid_is_one_stop() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        let mut seen = vec![];
        for _ in 0..5 {
            s.key(VK_TAB);
            seen.push(s.ui.focused());
        }
        assert_eq!(seen, ["search", "card0", "more0", "done", "search"]);
        assert!(s.ui.seen, "now the ring can be seen");
        s.ui.key(VK_TAB, false, true, false, false);
        assert_eq!(s.ui.focused(), "done", "and backwards");
    }

    #[test]
    fn arrow_keys_go_through_a_grid_and_the_tab_key_comes_back_to_the_same_card() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        s.key(VK_TAB);
        s.key(VK_TAB);
        let mut go = |key, to: &str| { s.key(key); assert_eq!(s.ui.focused(), to, "after {key:?}") };
        go(VK_RIGHT, "card1");
        go(VK_DOWN, "card3");
        go(VK_DOWN, "card3");
        go(VK_LEFT, "card2");
        go(VK_UP, "card0");
        go(VK_END, "card3");
        go(VK_HOME, "card0");
        go(VK_RIGHT, "card1");
        go(VK_TAB, "more1");
        go(VK_TAB, "done");
        s.key(VK_RETURN);
        assert_eq!(s.pressed(), ["done"]);
    }

    #[test]
    fn a_click_counts_only_when_the_button_is_let_go_on_the_same_thing() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        let (card, more) = (s.at("card0"), s.at("more0"));
        s.ui.pressed(card, 1, false);
        s.ui.released(Some(s.at("card1")));
        assert_eq!(s.pressed(), Vec::<String>::new());
        s.click("card1");
        assert_eq!(s.pressed(), ["card1"]);
        s.ui.pressed(more, 1, false);
        s.ui.released(Some(more));
        assert_eq!(s.pressed(), ["more0"], "the button on the card, not the card");
        assert!(!s.ui.seen, "with the mouse nobody needs a ring");
        s.ui.pressed(card, 1, false);
        s.ui.released(None);
        assert_eq!(s.pressed(), Vec::<String>::new(), "another window took the mouse away");
    }

    #[test]
    fn the_second_one_of_two_quick_clicks_never_hits_what_the_first_one_has_brought() {
        let mut s = Stage::new();
        let menu = || layer("menu", column([thing("remove")]).width(200.0), Place::Under("more0".into()), Some(8), false);
        s.show(page(), vec![]);
        let more = s.at("more0");
        assert_eq!(s.twice(more, vec![menu()]), ["more0"], "the menu stays open");
        let remove = s.at("remove");
        assert_eq!(s.twice(remove, vec![]), ["remove"], "the card behind the menu does not open");
        s.show(page(), vec![menu()]);
        let done = s.at("done");
        assert_eq!(s.twice(done, vec![]), ["Close(1)"], "beside the menu: it goes away, and nothing else happens");
        assert_eq!(s.twice(done, vec![]), ["done", "done"], "nothing has opened or closed");
    }

    #[test]
    fn every_turn_of_the_wheel_counts_also_when_the_page_changes_meanwhile() {
        let mut s = Stage::new();
        let list = || scroll(column((0..60).map(|n| thing(&format!("line{n}")))), Some(4)).key("list");
        s.show(list(), vec![]);
        let mut sum = 0.0;
        for n in 0..90 {
            let by = (40 - n / 3) as f32 * 0.5;
            s.ui.wheel((400.0, 300.0), by, false);
            sum += by;
            s.now += 8.0;
            s.ui.tick(s.now);
            if n % 7 == 0 {
                s.show(list(), vec![]);
            }
        }
        s.wait(1000.0);
        let id = s.ui.items[s.ui.find("list").unwrap()].id;
        assert_eq!(s.ui.scroll(id), f32::round(sum));
    }

    #[test]
    fn a_caret_blinks_and_after_five_seconds_it_stays() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        s.click("search");
        let begin = s.now;
        // Each painting: how long after the click, and whether the caret could be seen.
        let mut seen = vec![];
        loop {
            let next = s.ui.tick(s.now);
            if std::mem::take(&mut s.ui.fresh) {
                seen.push((s.now - begin, s.ui.caret_on()));
            }
            assert_eq!(seen.last().unwrap().1, s.ui.caret_on(), "what is painted is what is true, at {}", s.now);
            s.now = match next { Next::Now => s.now + 16.0, Next::At(t) => t, Next::Never => break };
        }
        seen.dedup_by_key(|p| p.1);
        assert_eq!(seen.len(), 11, "{seen:?}");
        assert!(seen[10].1 && (5000.0..5100.0).contains(&seen[10].0), "{seen:?}");
    }

    #[test]
    fn what_has_nothing_to_press_lets_a_click_through_to_the_thing_behind_it() {
        let mut s = Stage::new();
        let over = |k: Node<u32>| pile([picture("").key("back").press(1), row([k, space()]).fill(Fill::Shade)]);
        s.show(over(row([]).size(40.0, 40.0).key("front").press(1)), vec![]);
        s.click("back");
        assert_eq!(s.pressed(), ["back"]);
        s.click("front");
        assert_eq!(s.pressed(), ["front"]);
        s.show(over(row([]).size(40.0, 40.0).key("front").press(1).disabled(true)), vec![]);
        s.click("front");
        assert_eq!(s.pressed(), Vec::<String>::new(), "a thing that is switched off does not let it through");
    }

    #[test]
    fn a_menu_takes_the_keyboard_and_gives_it_back() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        s.key(VK_TAB);
        s.key(VK_TAB);
        s.key(VK_RIGHT);
        s.key(VK_APPS);
        let i = s.ui.find("card1").unwrap();
        assert_eq!(s.says(), [Say::Menu(i)]);
        let menu = || layer("menu", column([thing("one"), thing("two"), thing("three")]), Place::Under("card1".into()), Some(8), false);
        s.show(page(), vec![menu()]);
        assert_eq!(s.ui.focused(), "one");
        let (card, menu_box) = (s.ui.shown(s.ui.find("card1").unwrap()), s.ui.shown(s.ui.find("one").unwrap()));
        assert_eq!((menu_box.x, menu_box.y), (card.x, card.bottom() + 4.0), "by the keyboard it is below the card");
        s.key(VK_DOWN);
        s.key(VK_DOWN);
        assert_eq!(s.ui.focused(), "three");
        s.key(VK_TAB);
        assert_eq!(s.ui.focused(), "three", "the tab key stays inside");
        s.key(VK_ESCAPE);
        assert_eq!(s.says(), [Say::Close(1)]);
        s.show(page(), vec![]);
        assert_eq!(s.ui.focused(), "card1");
        assert_eq!(s.ui.ghosts.len(), 1, "it goes away softly");
        s.wait(500.0);
        assert!(s.ui.ghosts.is_empty());
    }

    #[test]
    fn a_menu_of_the_right_mouse_button_is_at_the_mouse_and_a_click_beside_it_only_closes_it() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        s.ui.right((100.0, 90.0));
        let menu = || layer("menu", column([thing("one").width(160.0)]), Place::Under("card0".into()), Some(8), false);
        assert_eq!(s.says().len(), 1);
        s.show(page(), vec![menu()]);
        let r = s.ui.shown(s.ui.find("one").unwrap());
        assert_eq!((r.x, r.y), (100.0, 90.0));
        s.show(page(), vec![menu()]);
        assert_eq!(s.ui.shown(s.ui.find("one").unwrap()), r, "it stays there in the next view");
        s.click("done");
        assert_eq!(s.says(), [Say::Close(1)], "and the button behind it was not pressed");
        s.show(page(), vec![]);
        s.show(page(), vec![menu()]);
        assert_ne!(s.ui.shown(s.ui.find("one").unwrap()), r, "the next one, from the button, is below it");
    }

    #[test]
    fn a_question_keeps_the_keyboard_and_a_message_never_takes_it() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        s.key(VK_TAB);
        let ask = || layer("ask", column([text("Really?"), row([button("Remove", How::Danger, 1).key("yes"), button("Keep", How::Normal, 2).key("no")])]), Place::Centre, Some(8), true);
        let note = || layer("note", row([text("Removed"), button("Undo", How::Quiet, 3).key("undo")]), Place::Bottom, None, false);
        s.show(page(), vec![note()]);
        assert_eq!(s.ui.focused(), "search", "the message is only there");
        s.click("done");
        assert_eq!(s.pressed(), ["done"], "and a click beside it does what it should");
        s.click("undo");
        assert_eq!(s.pressed(), ["undo"]);
        s.show(page(), vec![ask()]);
        assert_eq!(s.ui.focused(), "no", "never the button that deletes something");
        for want in ["yes", "no", "yes"] {
            s.key(VK_TAB);
            assert_eq!(s.ui.focused(), want);
        }
    }

    #[test]
    fn when_the_thing_with_the_keyboard_is_removed_its_neighbour_gets_it() {
        let mut s = Stage::new();
        let list = |keys: &[&str]| column(keys.iter().map(|k| button(*k, How::Normal, 1).key(*k)).collect::<Vec<_>>());
        s.show(list(&["a", "b", "c", "d"]), vec![]);
        s.key(VK_TAB);
        s.key(VK_TAB);
        assert_eq!(s.ui.focused(), "b");
        s.show(list(&["a", "c", "d"]), vec![]);
        assert_eq!(s.ui.focused(), "c");
        s.key(VK_TAB);
        s.show(list(&["a", "c"]), vec![]);
        assert_eq!(s.ui.focused(), "c", "the last one when there is none behind it");
        s.show(list(&[]), vec![]);
        assert_eq!(s.ui.focused(), "");
        s.key(VK_TAB);
        s.key(VK_RETURN);
        assert!(s.says().is_empty(), "nothing there is no crash");
    }

    #[test]
    fn scrolling_is_soft_and_says_once_that_the_end_is_near() {
        let mut s = Stage::new();
        let list = |n: usize| scroll(column((0..n).map(|n| thing(&n.to_string()))), Some(7)).key("list");
        s.show(list(100), vec![]); // 4000 high, 3400 to scroll
        let i = s.ui.find("list").unwrap();
        assert!(s.says().is_empty());
        s.ui.wheel((10.0, 10.0), 300.0, true);
        s.ui.tick(0.0);
        s.now = 16.0;
        s.ui.tick(16.0);
        let first = s.ui.scroll(s.ui.items[i].id);
        assert!(first > 20.0 && first < 150.0, "one picture later it is at {first}");
        s.wait(600.0);
        assert_eq!(s.ui.scroll(s.ui.items[i].id), 300.0);
        s.ui.wheel((10.0, 10.0), 2600.0, true);
        s.wait(600.0);
        assert_eq!(s.says(), [Say::End(i)], "500 px before the end");
        s.ui.wheel((10.0, 10.0), 99999.0, true);
        s.wait(600.0);
        assert_eq!((s.ui.scroll(s.ui.items[i].id), s.says()), (3400.0, vec![]), "it stops at the end and says nothing twice");
        s.show(list(200), vec![]);
        s.ui.wheel((10.0, 10.0), 99999.0, true);
        assert!(s.wait(3000.0) > 0);
        assert_eq!(s.says(), [Say::End(i)], "again, because there is more now");
        s.show(list(20), vec![]);
        assert_eq!(s.ui.scroll(s.ui.items[i].id), 200.0, "a shorter list is not scrolled beyond its end");
    }

    #[test]
    fn the_keyboard_brings_what_it_stands_on_into_the_view() {
        let mut s = Stage::new();
        s.show(scroll(column((0..100).map(|n| thing(&n.to_string()))), None).key("list"), vec![]);
        s.key(VK_TAB);
        for _ in 0..30 {
            s.key(VK_DOWN);
        }
        s.wait(600.0);
        assert_eq!(s.ui.focused(), "30");
        let r = s.ui.shown(s.ui.find("30").unwrap());
        assert!(r.y > 0.0 && r.bottom() <= 600.0, "{r:?}");
        s.key(VK_HOME);
        s.wait(600.0);
        assert_eq!(s.ui.shown(s.ui.find("0").unwrap()).y, 0.0);
    }

    #[test]
    fn the_scroll_bar_can_be_dragged_and_goes_away_by_itself() {
        let mut s = Stage::new();
        s.show(scroll(column((0..100).map(|n| thing(&n.to_string()))), None).key("list"), vec![]);
        s.wait(100.0);
        assert_eq!(s.ui.bar(0), 0.0);
        s.ui.wheel((10.0, 10.0), 100.0, true);
        s.wait(300.0);
        assert_eq!(s.ui.bar(0), 1.0);
        let t = s.ui.thumb(0).unwrap();
        s.ui.pressed((t.x + 1.0, t.y + 5.0), 1, false);
        s.ui.moved(Some((500.0, t.y + 5.0 + 9999.0)));
        assert_eq!(s.ui.scroll(s.ui.items[0].id), 3400.0, "also when the mouse is far away from it");
        s.ui.released(Some((500.0, 300.0)));
        assert_eq!(s.says(), [Say::End(0)], "the row below the bar was not pressed");
        s.wait(3000.0);
        assert_eq!(s.ui.bar(0), 0.0);
    }

    #[test]
    fn a_list_opens_below_its_button_and_says_what_was_chosen() {
        let mut s = Stage::new();
        let page = |at| column([select(vec!["Fill".into(), "Fit".into(), "Stretch".into()], at, "Size", |n| n as u32).key("size").width(200.0)]).across(Align::Start).pad(20.0);
        s.show(page(1), vec![]);
        s.click("size");
        assert_eq!((s.ui.sheets.len(), s.says()), (2, vec![]));
        let r = s.ui.items[s.ui.sheets[1].items.0].rect;
        assert_eq!((r.x, r.y, r.w), (20.0, 56.0, 200.0), "as wide as the button");
        s.key(VK_DOWN);
        s.key(VK_RETURN);
        let i = s.ui.find("size").unwrap();
        assert_eq!((s.ui.sheets.len(), s.says()), (1, vec![Say::Which(i, 2)]));
        assert_eq!(s.ui.focused(), "size");
        s.key(VK_DOWN);
        assert_eq!(s.ui.sheets.len(), 2);
        s.show(page(2), vec![]);
        assert_eq!(s.ui.sheets.len(), 2, "a new view does not close it");
        s.key(VK_ESCAPE);
        assert_eq!((s.ui.sheets.len(), s.says()), (1, vec![]), "the page is not asked");
        s.click("size");
        s.show(text("Something else"), vec![]);
        assert_eq!(s.ui.sheets.len(), 1, "without its button the list is gone too");
    }

    #[test]
    fn typing_says_every_change_and_the_answer_of_the_page_does_not_move_the_caret() {
        let mut s = Stage::new();
        let page = |t: &str| column([field(t, "Search", |_| 1).key("f")]).pad(20.0);
        s.show(page("lake"), vec![]);
        s.click("f");
        s.key(VK_HOME);
        s.ui.typed("b", true);
        let i = s.ui.find("f").unwrap();
        assert_eq!(s.says(), [Say::Text(i, "blake".into())]);
        s.show(page("blake"), vec![]);
        s.ui.typed("l", true);
        assert_eq!(s.says(), [Say::Text(i, "bllake".into())]);
        s.key(VK_RETURN);
        assert_eq!(s.says(), [Say::Enter(i)]);
        s.show(page(""), vec![]);
        s.ui.typed("x", true);
        assert_eq!(s.says(), [Say::Text(i, "x".into())], "the page has emptied it");
        assert!(s.ui.key(VK_SPACE, false, false, false, false), "a space is a letter here");
        assert!(s.says().is_empty());
    }

    #[test]
    fn the_secret_of_a_field_cannot_be_copied() {
        let mut s = Stage::new();
        for secret in [false, true] {
            let mut f = field("12345-abcdef", "Key", |_| 1).key("f");
            if let Kind::Field { secret: now, .. } = &mut f.kind {
                *now = secret;
            }
            s.show(f, vec![]);
            s.ui.set_focus(None, false);
            s.key(VK_TAB); // chooses all of it
            for key in [VK_C, VK_X] {
                s.ui.key(key, true, false, false, false);
            }
            let want = if secret { vec![] } else { vec![Ask::Copy("12345-abcdef".into()); 2] };
            assert_eq!(std::mem::take(&mut s.ui.asks), want);
            s.says();
        }
    }

    #[test]
    fn a_tip_comes_after_half_a_second_and_goes_with_the_mouse() {
        let mut s = Stage::new();
        s.show(column([icon_button('\u{e712}', "More", How::Quiet, 1).key("a"), icon_button('\u{e713}', "Settings", How::Quiet, 1).key("b")]).across(Align::Start), vec![]);
        s.wait(1000.0);
        s.ui.moved(Some(s.at("a")));
        s.wait(400.0);
        assert!(s.ui.tip.is_none());
        s.wait(150.0);
        assert_eq!(s.ui.tip.as_ref().unwrap().0, "More");
        s.ui.moved(Some(s.at("b")));
        assert!(s.ui.tip.is_none());
        s.wait(150.0);
        assert_eq!(s.ui.tip.as_ref().unwrap().0, "Settings", "the next one comes sooner");
        s.click("b");
        s.wait(2000.0);
        assert!(s.ui.tip.is_none(), "after a click nobody needs it");
    }

    #[test]
    fn nothing_happens_while_nothing_moves() {
        let mut s = Stage::new();
        s.show(page(), vec![]);
        s.ui.moved(Some(s.at("card2")));
        s.wait(3000.0);
        s.ui.fresh = false;
        assert_eq!((s.ui.tick(s.now + 60_000.0), s.ui.fresh), (Next::Never, false));
        s.show(page(), vec![]);
        s.ui.fresh = false;
        s.ui.tick(s.now + 60_016.0);
        assert!(!s.ui.fresh, "the same page again moves nothing");
    }

    #[test]
    fn arrow_keys_change_a_slider_and_a_choice_and_the_mouse_drags() {
        let mut s = Stage::new();
        s.show(column([slider(0.5, "Loud", |_| 1).key("s"), choice(vec!["A".into(), "B".into(), "C".into()], 1, "Which", |_| 1).key("c")]).pad(20.0), vec![]);
        let (a, b) = (s.ui.find("s").unwrap(), s.ui.find("c").unwrap());
        s.key(VK_TAB);
        s.key(VK_RIGHT);
        s.key(VK_UP);
        s.key(VK_HOME);
        assert_eq!(s.says(), [Say::Part(a, 0.55), Say::Part(a, 0.55), Say::Part(a, 0.0)]);
        s.key(VK_TAB);
        s.key(VK_LEFT);
        assert_eq!(s.says(), [Say::Which(b, 0)]);
        let (_, y) = s.at("s");
        s.ui.pressed((28.0, y), 1, false);
        s.ui.moved(Some((9999.0, y)));
        s.ui.released(Some((9999.0, y)));
        assert_eq!(s.says(), [Say::Part(a, 0.0), Say::Part(a, 1.0)]);
        let (_, y) = s.at("c");
        s.ui.pressed((700.0, y), 1, false);
        s.ui.released(Some((700.0, y)));
        assert_eq!(s.says(), [Say::Which(b, 2)]);
    }

    #[test]
    fn a_window_without_any_room_is_no_reason_to_crash() {
        let mut s = Stage::new();
        for (size, scale) in [((0.0, 0.0), 1.0), ((1.0, 1.0), 2.0), ((40.0, 30.0), 3.0), ((800.0, 600.0), 1.0)] {
            s.ui.scale = scale;
            let menu = layer("menu", column([thing("one"), thing("two")]), Place::Under("card0".into()), Some(8), false);
            let (items, sheets, ..) = unfold(Scene { body: scroll(page(), Some(1)), layers: vec![menu], keys: vec![] });
            s.ui.show(items, sheets, size);
            for key in [VK_TAB, VK_DOWN, VK_NEXT, VK_END, VK_APPS] {
                s.key(key);
            }
            s.ui.moved(Some((size.0 / 2.0, size.1 / 2.0)));
            s.ui.pressed((0.0, 0.0), 1, false);
            s.ui.wheel((0.0, 0.0), 500.0, true);
            s.ui.released(Some((0.0, 0.0)));
            s.ui.right((0.0, 0.0));
            s.wait(300.0);
        }
    }
}
