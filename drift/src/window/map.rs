//! The person's screens in their real arrangement: small on a card, larger on the opened picture, largest on the first page.
use super::*;
use crate::talk::Monitor;

pub struct Map {
    pub width: f32,
    pub height: f32,
    /// Left, top, right, bottom of each screen, in the units of `width` and `height`.
    pub at: Vec<[f32; 4]>,
}

/// As large as the room allows, but no screen gets more than `most` on its shorter side. `words`: free height below each screen for a text.
pub fn arrange(screens: &[Monitor], room: (f32, f32), most: f32, words: f32) -> Map {
    let real: Vec<[f32; 4]> = screens.iter().map(|s| s.at.map(|v| v as f32)).map(|[x, y, w, h]| [x, y, x + w.max(1.0), y + h.max(1.0)]).collect();
    if real.is_empty() {
        return Map { width: 0.0, height: 0.0, at: vec![] };
    }
    let edge = |n: usize, pick: fn(f32, f32) -> f32| real.iter().map(|r| r[n]).reduce(pick).unwrap();
    let (left, top, right, bottom) = (edge(0, f32::min), edge(1, f32::min), edge(2, f32::max), edge(3, f32::max));
    let short = real.iter().map(|r| (r[2] - r[0]).min(r[3] - r[1])).reduce(f32::min).unwrap();
    let texts: Vec<f32> = (0..real.len()).map(|n| above(&real, n) as f32 * words).collect();
    let all_texts = texts.iter().copied().fold(0.0, f32::max) + words;
    let k = (room.0 / (right - left)).min((room.1 - all_texts).max(1.0) / (bottom - top)).min(most / short);
    let at = real.iter().zip(texts).map(|(r, t)| [(r[0] - left) * k, (r[1] - top) * k + t, (r[2] - left) * k, (r[3] - top) * k + t]).collect();
    Map { width: (right - left) * k, height: (bottom - top) * k + all_texts, at }
}

/// How many screens stand above this one. Each of them has its text there, so this one moves down.
fn above(real: &[[f32; 4]], n: usize) -> usize {
    let me = real[n];
    (0..real.len()).filter(|o| real[*o][3] <= me[1] && real[*o][0] < me[2] && real[*o][2] > me[0]).map(|o| above(real, o) + 1).max().unwrap_or(0)
}

impl Map {
    /// The place of a part of the box, for `Node::at`.
    pub fn part(&self, [left, top, right, bottom]: [f32; 4]) -> [f32; 4] {
        [left / self.width, top / self.height, right / self.width, bottom / self.height]
    }
    /// The place of screen `n`, smaller by `gap` on each side, so that neighbours do not touch.
    pub fn screen(&self, n: usize, gap: f32) -> [f32; 4] {
        let [left, top, right, bottom] = self.at[n];
        self.part([left + gap, top + gap, right - gap, bottom - gap])
    }
}

fn place<M>(mut node: Node<M>, at: [f32; 4]) -> Node<M> {
    node.lay.at = Some(at);
    node
}

/// One screen that takes this wallpaper with a click.
fn target(w: &Window, card: &Card, s: &Monitor, key: &str, kids: Vec<Node<Msg>>) -> Node<Msg> {
    let on = s.shows == card.item.id;
    let name = if on { format!("{} shows it now", s.name) } else { format!("Show on {}", s.name) };
    pile(kids).on(on).name(name.clone()).tip(name).press(Msg::Use(card.item.id.clone(), Some(s.key.clone()))).key(format!("{key} {}", s.key)).disabled(w.busy(&card.item.id))
}

/// On a card. With one screen there is nothing to choose, so it is a button.
pub fn small(w: &Window, card: &Card, key: &str, tall: bool) -> Node<Msg> {
    let screens = &w.view.screens;
    if screens.len() < 2 {
        let on = screens.iter().any(|s| s.shows == card.item.id);
        return button(if on { "In use" } else { "Use" }, How::OnPicture, Msg::Use(card.item.id.clone(), None)).key(format!("{key} use"));
    }
    // An upright card can be 160 wide, and the menu button stands beside the map.
    let map = arrange(screens, (if tall { 92.0 } else { 112.0 }, 52.0), 22.0, 0.0);
    let kids = screens.iter().enumerate().map(|(n, s)| {
        let node = target(w, card, s, key, vec![]).radius(4.0);
        let node = if s.shows == card.item.id { node.fill(Fill::Accent) } else { node.frame().hover(Fill::Light) };
        place(node, map.screen(n, 1.0))
    });
    row([pile(kids).size(map.width, map.height)]).pad(8.0).fill(Fill::Dark).radius(12.0)
}

/// On the opened picture: each screen shows what it shows now, and under the mouse the opened picture. In a narrow window the name of the picture gives way.
pub fn big(w: &Window, card: &Card) -> Node<Msg> {
    let screens = &w.view.screens;
    let map = arrange(screens, (300.0, 96.0), f32::INFINITY, 0.0);
    let all = pile(screens.iter().enumerate().map(|(n, s)| {
        let on = s.shows == card.item.id;
        let now = picture(w.card(&s.shows).map(card::still).unwrap_or_default());
        let kids = if on { vec![now] } else { vec![now, picture(card::still(card)).radius(6.0).frame().shy()] };
        place(target(w, card, s, "open", kids).fill(Fill::Card).radius(6.0).line().ring(on), map.screen(n, 3.0))
    }))
    .size(map.width, map.height);
    row([text("Show on").style(Style::Small).ink(Ink::WhiteSoft), all]).gap(16.0).width(map.width + 66.0)
}

/// On the first page: large, with the name of the wallpaper below.
pub fn stage(w: &Window, width: f32, height: f32) -> Node<Msg> {
    const WORDS: f32 = 52.0;
    let screens = &w.view.screens;
    let mut map = arrange(screens, (width, height), f32::INFINITY, WORDS);
    // The box is as wide as the page: the text below a narrow screen may be wider than the screen.
    let left = (width - map.width) / 2.0;
    map.at.iter_mut().for_each(|r| (r[0], r[2]) = (r[0] + left, r[2] + left));
    map.width = width;
    let kids = screens.iter().enumerate().flat_map(|(n, s)| {
        let card = w.card(&s.shows);
        let name = card.map(|c| c.name.as_str()).unwrap_or_default();
        let live = card.is_some_and(|c| card::live(&c.item));
        let state = match (w.view.paused, s.playing) {
            _ if !live => None,
            (true, _) => Some(("Paused", "Resume it with the button at the top")),
            (_, false) if w.view.battery_pause => Some(("Resting", "It rests while a game or video fills the screen, and on battery")),
            (_, false) => Some(("Resting", "It rests while a game or video fills the screen")),
            _ => None,
        };
        let below = if screens.len() > 1 { s.name.clone() } else { card.map(|c| card::line(c, false)).unwrap_or_default() };
        let key = format!("screen:{}", s.key);
        let shown = pile(card.map(|c| film(card::still(c), card::moving(c), Play::Hover)))
            .fill(Fill::Card)
            .radius(10.0)
            .line()
            .name(format!("{}: {name}", s.name))
            .press(Msg::Open(key.clone()))
            .menu(Msg::Menu(key.clone()))
            .key(key);
        let second = match state {
            Some((word, why)) => text(format!("{below} · {word}")).tip(why),
            None => text(below),
        };
        let [left, _, right, bottom] = map.at[n];
        let next = map.at.iter().map(|o| o[0]).filter(|x| *x >= right).reduce(f32::min).unwrap_or(width);
        let right = right.max((left + 220.0).min(next));
        let words = column([text(name), second.style(Style::Small).ink(Ink::Muted)]).gap(2.0);
        [place(shown, map.screen(n, 5.0)), place(words, map.part([left + 5.0, bottom + 5.0, right - 5.0, bottom + WORDS - 5.0]))]
    });
    pile(kids).height(map.height)
}
