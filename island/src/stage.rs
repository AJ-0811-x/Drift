//! How the island moves. It is one black piece that grows out of the line and goes back to it, and the pieces of the agents walk with it.
//! Only numbers and pictures in here. Times are seconds, and exact also after a month. The same frames are drawn into files by the tests.
use crate::{
    draw::*,
    face::{Face, SMALL},
    look::{self, Kind, Spring, FOLLOWS, GOES, GROWS, WORDS_COME, WORDS_GO, WORDS_RISE, WORDS_WAIT},
    show::On,
};

/// The whole room at 100 %: the widest piece with its second one on both sides, and the highest one with what it swings over.
const ROOM: [f32; 2] = [464.0, 268.0];
/// From the edge of the screen to the island, and from the island to its second piece.
pub const GAP: f32 = 8.0;
/// The hairline around it: seen on a dark tab bar, too.
const LINE: u32 = 0x29ff_ffff;
/// Without movement one picture fades into the next one.
const FADE: f64 = 0.12;

/// A content and how much of it is seen.
#[derive(Default)]
struct Layer {
    face: Face,
    /// The height of the island for which it was made.
    high: f32,
    seen: [f32; 2],
    start: f64,
}

impl Layer {
    /// What goes is gone before what comes can be read.
    fn takes(&self) -> f64 {
        if self.seen[1] == 0.0 { WORDS_GO } else { WORDS_COME }.as_secs_f64()
    }

    fn part(&self, time: f64) -> f32 {
        let t = ((time - self.start) / self.takes()).clamp(0.0, 1.0) as f32;
        self.seen[0] + (self.seen[1] - self.seen[0]) * t * t * (3.0 - 2.0 * t)
    }

    /// Shows this now. The same thing with other numbers in it takes its place at once, and anything else fades.
    fn change(&mut self, before: &mut Layer, time: f64, face: Option<Face>, high: f32) {
        match face {
            Some(face) if self.seen[1] == 1.0 && self.face.what == face.what && self.high == high => self.face = face,
            None if self.seen[1] == 0.0 => {}
            face => {
                // On the way back it goes on with as much as was seen of it.
                let back = if face.as_ref().is_some_and(|f| before.high == high && before.face.what == f.what) { before.part(time) } else { 0.0 };
                *before = Layer { seen: [self.part(time), 0.0], start: time, ..std::mem::take(self) };
                if let Some(face) = face {
                    *self = Layer { face, high, seen: [back, 1.0], start: if back > 0.0 { time } else { time + WORDS_WAIT.as_secs_f64() } };
                }
            }
        }
    }
}

/// The piece of one agent. It keeps its speed when its place changes, so it walks from the line into the list and back.
struct Piece {
    /// From the middle of the island, from its top, wide, high, and how much of it is seen (256 is all).
    at: [Spring; 5],
    colour: u32,
}

#[derive(Default)]
pub struct Stage {
    pub w: i32,
    pub h: i32,
    scale: f32,
    wide: Spring,
    high: Spring,
    top: Spring,
    /// From the main piece to the second one. Below 0 it is inside of it.
    gap: Spring,
    pieces: Vec<Piece>,
    /// What is there, and what goes.
    now: Layer,
    before: Layer,
    second: Layer,
    second_before: Layer,
    /// Without movement the former picture fades away under the new one.
    last: Option<(Picture, f64)>,
}

impl Stage {
    pub fn new(scale: f32) -> Stage {
        let px = |v: f32| (v * scale).round();
        let small = px(SMALL);
        let [wide, high, top, gap] = [small, small, -small - 1.0, -small].map(Spring::at);
        Stage { w: px(ROOM[0]) as i32, h: px(ROOM[1]) as i32, scale, wide, high, top, gap, ..Stage::default() }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// What it becomes.
    pub fn show(&mut self, time: f64, main: Option<Face>, second: Option<Face>, motion: bool) {
        if self.rests(time) {
            (self.before, self.second_before, self.last) = (Layer::default(), Layer::default(), None);
            self.pieces.retain(|p| p.at[4].goal > 0.0);
        }
        let small = self.px(SMALL);
        let [wide, high, top] = match &main {
            None => [small, small, -small - 1.0],
            Some(f) => [f.picture.w as f32, f.picture.h as f32, self.px(GAP)],
        };
        let gap = if second.is_some() { self.px(GAP) } else { -small };
        let is = |l: &Layer, f: &Option<Face>| f.as_ref().map_or(l.seen[1] == 0.0, |f| l.seen[1] == 1.0 && l.face.what == f.what);
        if !motion && !(self.high.goal == high && is(&self.now, &main) && is(&self.second, &second)) {
            let mut p = Picture::new(self.w, self.h);
            self.draw(time, &mut p);
            self.last = Some((p, time));
        }
        let kind = if wide * high < self.wide.goal * self.high.goal { GOES } else { GROWS };
        let to = |spring: &mut Spring, goal: f32, kind: Kind| if motion { spring.to(time, goal, kind) } else { *spring = Spring::at(goal) };
        for (spring, goal) in [(&mut self.wide, wide), (&mut self.high, high), (&mut self.top, top), (&mut self.gap, gap)] {
            to(spring, goal, kind);
        }
        if let Some(f) = &main {
            for (i, ([x, y, w, h], colour)) in f.pieces.iter().enumerate() {
                let goal = [*x as f32 - wide / 2.0, *y as f32, *w as f32, *h as f32, 256.0];
                match self.pieces.get_mut(i) {
                    Some(p) => {
                        p.colour = *colour;
                        // One that was gone comes at its new place.
                        let gone = p.at[4].now(time)[0] < 1.0;
                        (0..5).for_each(|n| if gone && n < 4 { p.at[n] = Spring::at(goal[n]) } else { to(&mut p.at[n], goal[n], if n < 4 { kind } else { FOLLOWS }) });
                    }
                    None => {
                        let mut at = goal.map(Spring::at);
                        at[4] = Spring::at(0.0);
                        to(&mut at[4], 256.0, FOLLOWS);
                        self.pieces.push(Piece { at, colour: *colour });
                    }
                }
            }
            self.pieces.iter_mut().skip(f.pieces.len()).for_each(|p| to(&mut p.at[4], 0.0, FOLLOWS));
        }
        self.now.change(&mut self.before, time, main, high);
        self.second.change(&mut self.second_before, time, second, small);
        if !motion {
            (self.now.start, self.second.start) = (time - FADE, time - FADE);
            (self.before, self.second_before) = (Layer::default(), Layer::default());
        }
    }

    pub fn rests(&self, time: f64) -> bool {
        [&self.wide, &self.high, &self.top, &self.gap].into_iter().chain(self.pieces.iter().flat_map(|p| &p.at)).all(|s| s.rests(time))
            && [&self.now, &self.before, &self.second, &self.second_before].iter().all(|l| time >= l.start + l.takes())
            && self.last.as_ref().is_none_or(|(_, start)| time >= start + FADE)
    }

    /// The main piece at this time: left, top, width and height.
    fn main(&self, time: f64) -> [f32; 4] {
        let (w, h) = (at(&self.wide, time).max(1.0), at(&self.high, time).max(1.0));
        let left = (self.w as f32 - w) / 2.0;
        [if self.wide.rests(time) { left.floor() } else { left }, at(&self.top, time), w, h]
    }

    /// Low ones are round at their ends. The corner gets a little smaller where rows come into it.
    fn round(&self, h: f32) -> f32 {
        (h / 2.0).min((18.0 - 2.0 * ((h / self.scale - 36.0) / 8.0).clamp(0.0, 1.0)) * self.scale)
    }

    fn beside(&self, time: f64, main: [f32; 4]) -> [f32; 4] {
        let (gap, small) = (at(&self.gap, time), self.px(SMALL));
        [main[0] + main[2] + gap, main[1] + ((main[3] - small) / 2.0).min(0.0).round(), small, small]
    }

    /// What a point of the window is on, and where the main piece begins, for its buttons.
    pub fn hit(&self, time: f64, x: f32, y: f32) -> (On, [f32; 2]) {
        let main = self.main(time);
        let on = match () {
            _ if distance(x, y, main, self.round(main[3])) < 0.5 => On::Main,
            _ if self.second.seen[1] == 1.0 && distance(x, y, self.beside(time, main), self.px(SMALL) / 2.0) < 0.5 => On::Beside,
            _ => On::Nothing,
        };
        (on, [main[0], main[1]])
    }

    pub fn face(&self) -> &Face {
        &self.now.face
    }

    /// Draws one frame.
    pub fn draw(&self, time: f64, to: &mut Picture) {
        let (main, second, small) = (self.main(time), self.beside(time, self.main(time)), self.px(SMALL));
        let (round, two) = (self.round(main[3]), at(&self.gap, time) > 0.5 - small);
        let shape = |x: f32, y: f32| {
            let d = distance(x, y, main, round);
            if two { d.min(distance(x, y, second, small / 2.0)) } else { d }
        };
        // The black ground. A distance also says how many pixels can be skipped, so only its edge costs time.
        let (mut edge, mut inside, mut i) = (Vec::with_capacity(4096), Vec::with_capacity(1024), 0);
        to.px.fill(0);
        while main[1] + main[3] > 0.0 && i < to.px.len() {
            let (x, y) = (i as i32 % self.w, i as i32 / self.w);
            let (d, row) = (shape(x as f32 + 0.5, y as f32 + 0.5), (self.w - x) as usize);
            let far = if d >= 0.5 { d - 0.5 } else if d <= -2.5 { -d - 1.5 } else { 1.0 };
            let end = i + (far as usize).clamp(1, row);
            if d < 0.5 {
                to.px[i..end].fill(0xff00_0000);
                inside.push([i, end]);
            }
            if d < 0.5 && d > -2.5 {
                edge.push((i, d));
            }
            i = end;
        }
        self.contents(time, main, to);
        for p in &self.pieces {
            let [x, y, w, h, part] = [0, 1, 2, 3, 4].map(|i| at(&p.at[i], time));
            let colour = ((p.colour >> 24) as f32 * (part / 256.0).clamp(0.0, 1.0)) as u32;
            to.round_box([main[0] + main[2] / 2.0 + x, main[1] + y, w, h], w.min(h) / 2.0, colour << 24 | p.colour & 0xff_ffff);
        }
        for layer in [&self.second_before, &self.second] {
            if let (Some((badge, [x, y])), true) = (&layer.face.badge, layer.part(time) > 0.0) {
                to.lay_in(badge, [second[0] + *x as f32, second[1] + *y as f32, badge.w as f32, badge.h as f32], layer.part(time));
            }
        }
        // Nothing stands outside of the island, and a hairline goes around it.
        let mut last = 0;
        for [start, end] in inside {
            to.px[last..start].fill(0);
            last = end;
        }
        to.px[last..].fill(0);
        for (i, d) in edge {
            // The light comes from above: at the bottom the line is a quarter as strong.
            let light = 1.0 - (1.0 - look::EDGE_BELOW) * (((i as i32 / self.w) as f32 - main[1]) / main[3].max(1.0)).clamp(0.0, 1.0);
            to.px[i] = lay(0, over(to.px[i], LINE, (1.5 - (d + 1.0).abs()).clamp(0.0, 1.0) * light), ((0.5 - d).clamp(0.0, 1.0) * 256.0) as u32);
        }
        // The name of the tool under the mouse is the only thing beside it.
        if let Some((name, [x, y])) = &self.now.face.name {
            // Under an outer tool a long one would leave the window.
            let air = (8.0 * self.scale) as i32;
            to.lay(name, (main[0] as i32 + x).min(self.w - air - name.w).max(air), main[1] as i32 + y, self.now.part(time));
        }
        if let Some((last, start)) = self.last.as_ref().filter(|(_, start)| time < start + FADE) {
            let part = ((time - start) / FADE * 256.0) as u32;
            to.px.iter_mut().zip(&last.px).for_each(|(c, l)| *c = lay(0, *c, part) + lay(0, *l, 256 - part));
        }
    }

    fn contents(&self, time: f64, [left, top, w, h]: [f32; 4], to: &mut Picture) {
        let (old, new) = (&self.before, &self.now);
        // The same thing in another size: its sign does not fade, it goes to its new place.
        let stays = |here: bool| here && old.face.what == new.face.what && old.high != new.high && !self.rests(time);
        let way = ((h - old.high) / (new.high - old.high)).clamp(0.0, 1.0);
        let between = |a: [f32; 4], b: [f32; 4]| [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * way);
        let badge = |f: &Face| f.badge.as_ref().map(|(b, [x, y])| [*x as f32, *y as f32, b.w as f32, b.h as f32]);
        let one_badge = stays(badge(&old.face).is_some() && badge(&new.face).is_some());

        for (layer, here) in [(old, false), (new, true)] {
            let (f, part) = (&layer.face, layer.part(time));
            if part == 0.0 && !here {
                continue;
            }
            let own = badge(f);
            let at = if one_badge { between(badge(&old.face).unwrap_or_default(), badge(&new.face).unwrap_or_default()) } else { own.unwrap_or_default() };
            // New words rise to their place. The list comes as a whole: shortcut: not line by line, until somebody misses it.
            let rise = if here && old.face.what != new.face.what { ((1.0 - part) * WORDS_RISE * self.scale).round() } else { 0.0 };
            let top = top + rise;
            let (pw, ph) = (f.picture.w as f32, f.picture.h as f32);
            let size = (w / pw).min(h / layer.high);
            if size < 0.97 {
                // It grows with the drop, so nothing is cut off.
                to.lay_in(&f.picture, [left + (w - pw * size) / 2.0, top + (h - ph * size) / 2.0, pw * size, ph * size], part);
            } else {
                // It stands beside its sign, or in the middle.
                let [x, y] = own.map_or([(w - pw) / 2.0, (h - layer.high) / 2.0 + layer.high - ph], |own| {
                    [at[0] + at[2] - own[0] - own[2], at[1] + at[3] / 2.0 - own[1] - own[3] / 2.0]
                });
                to.lay(&f.picture, (left + x).round() as i32, (top + y).round() as i32, part);
            }
            if let (Some((sign, _)), Some(_)) = (&f.badge, own) {
                if one_badge && here {
                    // The larger one of the two pictures has all its details.
                    let sign = old.face.badge.as_ref().map(|(b, _)| b).filter(|b| b.w > sign.w).unwrap_or(sign);
                    to.lay_in(sign, [left + at[0], top + at[1], at[2], at[3]], 1.0);
                } else if !one_badge && left.fract() == 0.0 && top.fract() == 0.0 {
                    to.lay(sign, (left + at[0]) as i32, (top + at[1]) as i32, part);
                } else if !one_badge {
                    to.lay_in(sign, [left + at[0], top + at[1], at[2], at[3]], part);
                }
            }
        }
    }
}

fn at(spring: &Spring, time: f64) -> f32 {
    if spring.rests(time) { spring.goal } else { spring.now(time)[0] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(w: i32, h: i32, pieces: &[[i32; 4]]) -> Option<Face> {
        Some(Face { picture: Picture::new(w, h), pieces: pieces.iter().map(|p| (*p, 0xffff_9f0a)).collect(), ..Face::default() })
    }

    #[test]
    fn every_size_keeps_its_place_below_the_edge() {
        for (w, h) in [(44, 11), (200, 36), (360, 44), (320, 204)] {
            let mut s = Stage::new(1.0);
            s.show(0.0, face(w, h, &[]), None, false);
            assert_eq!(s.main(1.0), [(464 - w) as f32 / 2.0, 8.0, w as f32, h as f32]);
            assert_eq!(s.hit(1.0, 232.0, 9.0), (On::Main, [(464 - w) as f32 / 2.0, 8.0]), "its buttons count from its corner");
            assert_eq!(s.hit(1.0, 232.0, 7.0).0, On::Nothing);
        }
        assert_eq!([11.0, 36.0, 44.0, 204.0].map(|h| Stage::new(1.0).round(h)), [5.5, 18.0, 16.0, 16.0]);
    }

    #[test]
    fn the_name_of_a_tool_never_leaves_the_window() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let px = |v: f32| (v * scale) as i32;
            for x in [-120.0, 0.0, 200.0] {
                let mut name = Picture::new(px(284.0), px(32.0)); // the longest: 260 and its edges
                name.px.fill(0xffff_ffff);
                let mut s = Stage::new(scale);
                s.show(0.0, Some(Face { name: Some((name, [px(x), px(52.0)])), ..face(px(360.0), px(44.0), &[]).unwrap() }), None, false);
                let mut to = Picture::new(s.w, s.h);
                s.draw(1.0, &mut to);
                let y = (s.main(1.0)[1] as i32 + px(52.0) + px(16.0)) * to.w;
                let row = &to.px[y as usize..(y + to.w) as usize];
                let seen: Vec<usize> = (0..row.len()).filter(|i| row[*i] == 0xffff_ffff).collect();
                assert_eq!(seen.len(), px(284.0) as usize, "{x} at {scale}: nothing of it is cut");
                assert!(seen[0] >= px(8.0) as usize && seen[seen.len() - 1] + px(8.0) as usize <= row.len(), "{x} at {scale}");
            }
        }
    }

    #[test]
    fn the_pieces_walk_to_their_new_place_and_the_others_go() {
        let mut s = Stage::new(1.0);
        s.show(0.0, face(54, 11, &[[7, 4, 18, 3], [29, 4, 18, 3]]), None, false);
        s.show(1.0, face(320, 44, &[[18, 14, 4, 16]]), None, true);
        let x = |s: &Stage, time| at(&s.pieces[0].at[0], time);
        assert_eq!((x(&s, 1.0), x(&s, 3.0)), (-20.0, -142.0), "from where it was, to where it belongs");
        assert!(x(&s, 1.05) < -20.0 && x(&s, 1.05) > -142.0);
        assert!(!s.rests(1.1) && s.rests(3.0));
        assert_eq!(at(&s.pieces[1].at[4], 3.0), 0.0, "nobody needs this one any more");
        s.show(4.0, face(54, 11, &[[7, 4, 18, 3]]), None, true);
        assert_eq!(s.pieces.len(), 1);
    }

    #[test]
    fn without_movement_all_is_there_at_once() {
        let mut s = Stage::new(1.0);
        s.show(0.0, face(54, 11, &[[7, 4, 18, 3]]), None, true);
        s.show(0.1, face(320, 44, &[[18, 14, 4, 16]]), None, false);
        assert_eq!((s.main(0.1)[2], at(&s.pieces[0].at[2], 0.1), s.rests(0.1 + FADE)), (320.0, 4.0, true));
    }
}
