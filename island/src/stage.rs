//! How the island moves. It is one black drop: two shapes that touch flow into each other, and it comes out of the edge of the screen.
//! Only numbers and pictures in here. Times are seconds, and exact also after a month. The same frames are drawn into files by the tests.
use crate::{
    draw::*,
    face::{Bars, Face, BARS, ROUND, SMALL, TINY},
    show::{Form, On},
};
use std::f32::consts::TAU;

/// The whole room at 100 %: the widest pill with its second piece, and the highest large one with what it swings over.
const ROOM: [f32; 2] = [440.0, 268.0];
/// From the edge of the screen to the pill, and from the pill to its second piece.
const GAP: f32 = 8.0;
/// The tiny piece hangs out of the edge. So much of it is above the screen.
const ABOVE: f32 = 4.0;
/// How long the contents fade.
const FADE: f64 = 0.12;
/// The new content waits until the old one is half gone.
const WAIT: f64 = 0.05;
/// After so long the bars look the same again.
pub const LOOP: f64 = 3.0;

/// A weight on a spring. When its goal changes on the way it keeps its speed, so nothing ever jumps.
#[derive(Clone, Copy, Default)]
struct Spring {
    goal: f32,
    from: f32,
    speed: f32,
    start: f64,
}

impl Spring {
    /// Seconds for one swing, and how much it is braked (1 is without a swing).
    const SWING: f32 = 0.38;
    const BRAKE: f32 = 0.78;

    fn now(&self, time: f64) -> [f32; 2] {
        let (t, w) = ((time - self.start) as f32, TAU / Self::SWING);
        let (down, side) = (Self::BRAKE * w, w * (1.0 - Self::BRAKE * Self::BRAKE).sqrt());
        let (a, b) = (self.from - self.goal, (self.speed + down * (self.from - self.goal)) / side);
        let (sin, cos) = (side * t).sin_cos();
        let e = (-down * t).exp();
        [self.goal + e * (a * cos + b * sin), e * ((b * side - down * a) * cos - (a * side + down * b) * sin)]
    }

    fn to(&mut self, time: f64, goal: f32) {
        if goal != self.goal {
            let [from, speed] = self.now(time);
            *self = Spring { goal, from, speed, start: time };
        }
    }

    fn jump(&mut self, goal: f32) {
        *self = Spring { goal, from: goal, speed: 0.0, start: 0.0 };
    }

    /// Less than a quarter of a pixel is left, also of its swing.
    fn rests(&self, time: f64) -> bool {
        let far = (self.from - self.goal).abs() + self.speed.abs() * Self::SWING / TAU;
        far * (-Self::BRAKE * TAU / Self::SWING * (time - self.start) as f32).exp() < 0.25
    }
}

/// The two become one where they are nearer to each other than `soft`.
fn melt(a: f32, b: f32, soft: f32) -> f32 {
    let near = (soft - (a - b).abs()).max(0.0);
    a.min(b) - if soft > 0.0 { near * near / (4.0 * soft) } else { 0.0 }
}

/// How high (0 to 1) one of the bars is. All of them are the same again after LOOP.
pub fn bar(i: usize, time: f64) -> f32 {
    const WAVES: [[f32; 4]; 5] = [[3.0, 7.0, 0.0, 1.9], [4.0, 6.0, 2.1, 0.4], [3.0, 8.0, 4.0, 5.2], [5.0, 7.0, 1.2, 3.3], [4.0, 9.0, 5.1, 2.6]];
    let [slow, fast, a, b] = WAVES[i];
    let t = (time % LOOP / LOOP) as f32 * TAU;
    (0.58 + 0.27 * (slow * t + a).sin() + 0.15 * (fast * t + b).sin()).clamp(0.12, 1.0)
}

/// A content and how much of it is seen.
#[derive(Default)]
struct Layer {
    face: Face,
    /// The height of the drop for which it was made.
    high: f32,
    seen: [f32; 2],
    start: f64,
}

impl Layer {
    fn part(&self, time: f64) -> f32 {
        let t = ((time - self.start) / FADE).clamp(0.0, 1.0) as f32;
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
                    *self = Layer { face, high, seen: [back, 1.0], start: if back > 0.0 { time } else { time + WAIT } };
                }
            }
        }
    }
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
        let mut s = Stage { w: px(ROOM[0]) as i32, h: px(ROOM[1]) as i32, scale, ..Stage::default() };
        s.wide.jump(px(SMALL));
        s.high.jump(px(SMALL));
        s.top.jump(-px(SMALL) - 1.0);
        s.gap.jump(-px(SMALL));
        s
    }

    /// Makes room for a face that is larger than the others, or gives it back. Says whether the window changes.
    pub fn room(&mut self, face: Option<&Face>) -> bool {
        let [wide, high] = ROOM.map(|v| self.px(v) as i32);
        let (mut w, mut h) = (self.w.min(wide), self.h.min(high));
        if let Some(Face { picture: p, .. }) = face {
            // It stays as large as it is while something shrinks in it. The room beside is the same left and right, so nothing moves by half a pixel.
            (w, h) = (self.w.max(p.w + self.px(64.0) as i32), self.h.max(p.h + self.px(32.0) as i32));
            w += (w - wide) % 2;
        }
        let other = [w, h] != [self.w, self.h];
        if other {
            (self.w, self.h, self.last) = (w, h, None);
        }
        other
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// What it becomes.
    pub fn show(&mut self, time: f64, form: Form, main: Option<Face>, second: Option<Face>, motion: bool) {
        if self.rests(time) {
            (self.before, self.second_before, self.last) = (Layer::default(), Layer::default(), None);
        }
        let small = self.px(SMALL);
        let [wide, high, top] = match (&main, form) {
            (None, _) | (_, Form::Away) => [small, small, -small - 1.0],
            (Some(f), Form::Tiny(_)) => [f.picture.w as f32, self.px(TINY + ABOVE), -self.px(ABOVE)],
            // Everything else hangs on the edge of the screen and grows out of the line.
            (Some(f), _) => [f.picture.w as f32, f.picture.h as f32 + self.px(ABOVE), -self.px(ABOVE)],
        };
        let gap = if second.is_some() { self.px(GAP) } else { -small };
        let is = |l: &Layer, f: &Option<Face>| f.as_ref().map_or(l.seen[1] == 0.0, |f| l.seen[1] == 1.0 && l.face.what == f.what);
        if !motion && !(self.high.goal == high && is(&self.now, &main) && is(&self.second, &second)) {
            let mut p = Picture::new(self.w, self.h);
            self.draw(time, 0.0, true, &mut p);
            self.last = Some((p, time));
        }
        for (spring, goal) in [(&mut self.wide, wide), (&mut self.high, high), (&mut self.top, top), (&mut self.gap, gap)] {
            if motion { spring.to(time, goal) } else { spring.jump(goal) }
        }
        // The contents are as high as what is seen, without what is above the screen.
        let seen = if matches!(form, Form::Tiny(_) | Form::Line) { high } else { high - self.px(ABOVE) };
        self.now.change(&mut self.before, time, main, seen);
        self.second.change(&mut self.second_before, time, second, small);
        if !motion {
            (self.now.start, self.second.start) = (time - FADE, time - FADE);
            (self.before, self.second_before) = (Layer::default(), Layer::default());
        }
    }

    pub fn rests(&self, time: f64) -> bool {
        [&self.wide, &self.high, &self.top, &self.gap].iter().all(|s| s.rests(time))
            && [&self.now, &self.before, &self.second, &self.second_before].iter().all(|l| time >= l.start + FADE)
            && self.last.as_ref().is_none_or(|(_, start)| time >= start + FADE)
    }

    /// The main piece at this time: left, top, width and height.
    fn main(&self, time: f64) -> [f32; 4] {
        let at = |s: &Spring| if s.rests(time) { s.goal } else { s.now(time)[0] };
        let (w, h) = (at(&self.wide).max(1.0), at(&self.high).max(1.0));
        let left = (self.w as f32 - w) / 2.0;
        [if self.wide.rests(time) { left.floor() } else { left }, at(&self.top), w, h]
    }

    /// The part of the main piece that is on the screen and holds the contents. The tiny piece keeps its own.
    fn seen(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        if h <= self.px(TINY + ABOVE) { [x, y, w, h] } else { [x, y + self.px(ABOVE), w, h - self.px(ABOVE)] }
    }

    /// Its corners at the edge of the screen are square, so that it comes out of the edge with shoulders.
    fn drop(&self, [x, y, w, h]: [f32; 4]) -> ([f32; 4], f32) {
        let round = (h / 2.0).min(self.px(ROUND));
        let more = (y + h - self.px(8.0)).clamp(0.0, round);
        ([x, y - more, w, h + more], round)
    }

    fn beside(&self, time: f64, main: [f32; 4]) -> [f32; 4] {
        let (gap, small) = (if self.gap.rests(time) { self.gap.goal } else { self.gap.now(time)[0] }, self.px(SMALL));
        let seen = self.seen(main);
        [main[0] + main[2] + gap, seen[1] + (seen[3].min(small) - small) / 2.0, small, small]
    }

    /// What a point of the window is on, and where the main piece begins, for its buttons.
    pub fn hit(&self, time: f64, x: f32, y: f32) -> (On, [f32; 2]) {
        let main = self.main(time);
        let ((all, round), seen) = (self.drop(main), self.seen(main));
        let on = match () {
            _ if distance(x, y, all, round) < 0.5 => On::Main,
            _ if self.second.seen[1] == 1.0 && distance(x, y, self.drop(self.beside(time, main)).0, self.px(SMALL) / 2.0) < 0.5 => On::Beside,
            _ => On::Nothing,
        };
        (on, [seen[0], seen[1]])
    }

    /// Where the bars stand in the window when everything rests.
    pub fn bars(&self, time: f64) -> Option<Bars> {
        let (main, bars) = (self.seen(self.main(time)), self.now.face.bars?);
        let [x, y, w, h] = bars.area;
        Some(Bars { area: [main[0] as i32 + x, main[1] as i32 + y, w, h], ..bars })
    }

    pub fn face(&self) -> &Face {
        &self.now.face
    }

    /// Draws one frame. `beat` is the time of the bars, and without `bars` their place stays empty.
    pub fn draw(&self, time: f64, beat: f64, bars: bool, to: &mut Picture) {
        let (main, second, small) = (self.main(time), self.beside(time, self.main(time)), self.px(SMALL));
        let (all, round) = self.drop(main);
        let (gap, room) = (second[0] - main[0] - main[2], self.px(GAP));
        let two = gap > 0.5 - small;
        // The pieces flow together while they are near. At rest they do not, and also not when one is all inside of the other.
        let soft = 2.4 * (room - gap).clamp(0.0, room) * ((gap + small) / small).clamp(0.0, 1.0);
        // The line at rest has no shoulders, and a rim that is seen also on a dark tab bar.
        let thin = main[1] + main[3] < self.px(12.0);
        let soft_top = if thin { 0.0 } else { 1.7 * (room - main[1]).clamp(0.0, room) };
        let rim = if thin { 0x66ff_ffff } else { 0x1aff_ffff };
        let shape = |x: f32, y: f32| {
            let mut d = distance(x, y, all, round);
            if two {
                d = melt(d, distance(x, y, self.drop(second).0, small / 2.0), soft);
            }
            if soft_top > 0.0 { melt(d, y + 1.0, soft_top) } else { d }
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
        self.contents(time, self.seen(main), beat, bars, to);
        for layer in [&self.second_before, &self.second] {
            if let (Some((badge, [x, y])), true) = (&layer.face.badge, layer.part(time) > 0.0) {
                to.lay_in(badge, [second[0] + *x as f32, second[1] + *y as f32, badge.w as f32, badge.h as f32], layer.part(time));
            }
        }
        // Nothing stands outside of the drop, and a hairline goes around it.
        let mut last = 0;
        for [start, end] in inside {
            to.px[last..start].fill(0);
            last = end;
        }
        to.px[last..].fill(0);
        for (i, d) in edge {
            to.px[i] = lay(0, over(to.px[i], rim, 1.5 - (d + 1.0).abs()), ((0.5 - d).clamp(0.0, 1.0) * 256.0) as u32);
        }
        if let Some((last, start)) = self.last.as_ref().filter(|(_, start)| time < start + FADE) {
            let part = ((time - start) / FADE * 256.0) as u32;
            to.px.iter_mut().zip(&last.px).for_each(|(c, l)| *c = lay(0, *c, part) + lay(0, *l, 256 - part));
        }
    }

    fn contents(&self, time: f64, [left, top, w, h]: [f32; 4], beat: f64, bars: bool, to: &mut Picture) {
        let (old, new) = (&self.before, &self.now);
        // The same thing in another size: its sign and its bars do not fade, they go to their new places.
        let stays = |here: bool| here && old.face.what == new.face.what && old.high != new.high && !self.rests(time);
        let way = ((h - old.high) / (new.high - old.high)).clamp(0.0, 1.0);
        let between = |a: [f32; 4], b: [f32; 4]| [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * way);
        let badge = |f: &Face| f.badge.as_ref().map(|(b, [x, y])| [*x as f32, *y as f32, b.w as f32, b.h as f32]);
        // The bars belong to the right edge.
        let right = |f: &Face| f.bars.map(|b| [b.area[0] as f32 - f.picture.w as f32, b.area[1] as f32, b.area[2] as f32, b.area[3] as f32]);
        let (one_badge, one_bars) = (stays(badge(&old.face).is_some() && badge(&new.face).is_some()), stays(right(&old.face).is_some() && right(&new.face).is_some()));

        for (layer, here) in [(old, false), (new, true)] {
            let (f, part) = (&layer.face, layer.part(time));
            if part == 0.0 && !here {
                continue;
            }
            let own = badge(f);
            let at = if one_badge { between(badge(&old.face).unwrap_or_default(), badge(&new.face).unwrap_or_default()) } else { own.unwrap_or_default() };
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
            if let (Some(b), Some(own), true) = (f.bars, right(f), bars && (here || !one_bars)) {
                let [x, y, bw, bh] = if one_bars { between(right(&old.face).unwrap_or_default(), own) } else { own };
                let (one, part) = (bw / (2 * BARS - 1) as f32, if one_bars { 1.0 } else { part });
                for i in 0..BARS {
                    let high = if b.plays { (bh * bar(i, beat)).max(one) } else { one };
                    let faint = b.colour & 0x00ff_ffff | ((part * 255.0) as u32) << 24;
                    to.round_box([left + w + x + 2.0 * i as f32 * one, top + y + (bh - high) / 2.0, one, high], one / 2.0, faint);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_swings_a_little_and_never_jumps() {
        let mut s = Spring::default();
        s.to(0.0, 100.0);
        let most = (0..100).map(|i| s.now(i as f64 / 100.0)[0]).fold(0.0, f32::max);
        assert!((101.0..104.0).contains(&most), "it swings over by {most}");
        assert!(!s.rests(0.3) && s.rests(0.6), "it takes about half a second");
        let before = s.now(0.1);
        s.to(0.1, 0.0);
        let after = s.now(0.1);
        assert!((before[0] - after[0]).abs() < 0.01 && (before[1] - after[1]).abs() < 0.1, "it turns around with its speed: {before:?} {after:?}");
        let step = (s.now(0.1001)[0] - after[0]) / 0.0001;
        assert!((step - after[1]).abs() < 40.0, "the speed is the one with which it moves: {step} {}", after[1]);
    }

    #[test]
    fn the_bars_look_the_same_after_one_loop() {
        for i in 0..BARS {
            assert!((bar(i, 0.7) - bar(i, 0.7 + LOOP)).abs() < 0.001);
        }
    }

    #[test]
    fn what_shows_hangs_on_the_edge_and_its_buttons_start_below_it() {
        let face = |w, h| Face { picture: Picture::new(w, h), ..Face::default() };
        for form in [Form::News, Form::Tools, Form::Brief(crate::show::Bit::Needs, None), Form::Small(crate::show::Thing::Music, None)] {
            let mut s = Stage::new(1.0);
            s.show(0.0, form, Some(face(200, 60)), None, false);
            assert_eq!((s.main(1.0)[1], s.main(1.0)[3], s.hit(1.0, 220.0, 0.0)), (-4.0, 64.0, (On::Main, [120.0, 0.0])), "{form:?}");
            assert_eq!(s.hit(1.0, 120.5, 0.5).0, On::Main, "also its corner at the edge");
        }
    }

    #[test]
    fn the_line_keeps_all_of_its_colour_on_the_screen() {
        let mut s = Stage::new(1.0);
        s.show(0.0, Form::Line, Some(Face { picture: Picture::new(44, 8), ..Face::default() }), None, false);
        assert_eq!((s.main(1.0)[1], s.now.high), (-4.0, 12.0), "so its 8 px start at the edge");
    }

    #[test]
    fn two_shapes_melt_only_when_they_are_near() {
        assert_eq!((melt(4.0, 4.0, 0.0), melt(4.0, 40.0, 10.0)), (4.0, 4.0));
        assert!(melt(4.0, 4.0, 20.0) < 0.0, "there is a bridge between them");
    }
}
