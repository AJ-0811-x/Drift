//! A view as a flat list. Nothing after this file knows the type of the messages, so all of it is compiled only once for all pages.
use crate::{lay::Rect, node::*};
use std::{
    cell::Cell,
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
};

/// What an item shows: `Kind` without its messages.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum What {
    Row,
    Column,
    Wrap,
    Grid(f32),
    Pile,
    Scroll,
    Text { text: String, style: Style, ink: Ink, lines: u32, centre: bool },
    Icon { glyph: char, size: f32, ink: Ink },
    Picture(Picture),
    Button { text: String, icon: Option<char>, how: How },
    Switch(bool),
    Slider(f32),
    Select { all: Vec<String>, at: usize },
    Choice { all: Vec<String>, at: usize },
    Field { text: String, hint: String, icon: Option<char>, secret: bool },
    Bar(Option<f32>),
    Ring(Option<f32>),
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    /// The same in the next view when it is the same thing.
    pub id: u64,
    pub key: String,
    pub what: What,
    pub lay: Lay,
    pub look: Look,
    pub name: String,
    pub tip: String,
    pub press: bool,
    pub menu: bool,
    pub on: bool,
    pub disabled: bool,
    pub shy: bool,
    /// The number of its parent. The first item of a layer is its own parent.
    pub parent: usize,
    /// How many items are below it. They come right after it, each one followed by its own kids.
    pub below: usize,
    /// Its place in the window before anything is scrolled.
    pub rect: Rect,
    /// Remembered while measuring: how wide it wants to be, and how high it is at a width.
    pub wide: Cell<Option<f32>>,
    pub tall: Cell<Option<(f32, f32)>>,
}

/// The messages of an item. They stay with the page, in the same order as the items.
pub(crate) struct Voice<M> {
    pub press: Option<M>,
    pub menu: Option<M>,
    pub change: Change<M>,
}

pub(crate) enum Change<M> {
    None,
    End(M),
    Bool(On<bool, M>),
    Part(On<f32, M>),
    Which(On<usize, M>),
    Text(On<String, M>, Option<M>),
}

pub(crate) fn mix(a: u64, b: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    (a, b).hash(&mut h);
    h.finish()
}

/// Adds a node and everything below it. `layer` keeps the keys of an opened picture apart from those of its card.
pub(crate) fn flat<M>(node: Node<M>, layer: u64, items: &mut Vec<Item>, voices: &mut Vec<Voice<M>>) {
    let at = items.len();
    let id = if node.key.is_empty() { layer } else { mix(layer, &node.key) };
    add(node, at, id, layer, items, voices);
    let mut seen = HashSet::new();
    for (n, item) in items.iter_mut().enumerate().skip(at) {
        if !seen.insert(item.id) {
            item.id = mix(item.id, n); // two things with one key would share their state
        }
    }
}

fn add<M>(node: Node<M>, parent: usize, id: u64, layer: u64, items: &mut Vec<Item>, voices: &mut Vec<Voice<M>>) {
    let at = items.len();
    let (what, change) = match node.kind {
        Kind::Row => (What::Row, Change::None),
        Kind::Column => (What::Column, Change::None),
        Kind::Wrap => (What::Wrap, Change::None),
        Kind::Grid(min) => (What::Grid(min), Change::None),
        Kind::Pile => (What::Pile, Change::None),
        Kind::Scroll { end } => (What::Scroll, end.map_or(Change::None, Change::End)),
        Kind::Text { text, style, ink, lines, centre } => (What::Text { text, style, ink, lines, centre }, Change::None),
        Kind::Icon { glyph, size, ink } => (What::Icon { glyph, size, ink }, Change::None),
        Kind::Picture(p) => (What::Picture(p), Change::None),
        Kind::Button { text, icon, how } => (What::Button { text, icon, how }, Change::None),
        Kind::Switch { on, change } => (What::Switch(on), Change::Bool(change)),
        Kind::Slider { at, change } => (What::Slider(if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.0 }), Change::Part(change)),
        Kind::Select { all, at, change } => (What::Select { all, at }, Change::Which(change)),
        Kind::Choice { all, at, change } => (What::Choice { all, at }, Change::Which(change)),
        Kind::Field { text, hint, icon, secret, change, enter } => (What::Field { text, hint, icon, secret }, Change::Text(change, enter)),
        Kind::Bar(at) => (What::Bar(at.map(|v| v.clamp(0.0, 1.0))), Change::None),
        Kind::Ring(at) => (What::Ring(at.map(|v| v.clamp(0.0, 1.0))), Change::None),
    };
    items.push(Item {
        id, key: node.key, what, lay: node.lay, look: node.look, name: node.name, tip: node.tip, press: node.press.is_some(), menu: node.menu.is_some(), on: node.on,
        disabled: node.disabled || at != parent && items[parent].disabled, shy: node.shy, parent, below: 0, rect: Rect::default(), wide: Cell::new(None), tall: Cell::new(None),
    });
    voices.push(Voice { press: node.press, menu: node.menu, change });
    for (n, kid) in node.kids.into_iter().enumerate() {
        let id = if kid.key.is_empty() { mix(id, n) } else { mix(layer, &kid.key) };
        add(kid, at, id, layer, items, voices);
    }
    items[at].below = items.len() - at - 1;
}

impl Item {
    /// The keyboard can stand on it, and a click does something.
    pub fn active(&self) -> bool {
        !self.disabled && (self.press || self.control())
    }

    /// It takes the mouse by itself.
    pub fn control(&self) -> bool {
        matches!(self.what, What::Switch(_) | What::Slider(_) | What::Select { .. } | What::Choice { .. } | What::Field { .. })
    }
}

/// The kids of an item, in their order.
pub(crate) fn kids(items: &[Item], i: usize) -> impl Iterator<Item = usize> + '_ {
    let end = i + items[i].below;
    std::iter::successors((i < end).then_some(i + 1), move |k| Some(k + items[*k].below + 1).filter(|n| *n <= end))
}
