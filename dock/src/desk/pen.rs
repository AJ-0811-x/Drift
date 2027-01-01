//! What the gallery and the editor are drawn with. Everything is told in points from the corner of the panel; the host paints the glass below it.
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Screen},
};

pub struct Pen<'a> {
    pub s: &'a Screen,
    pub c: &'a Colours,
    pub p: &'a mut Picture,
    pub at: [i32; 2],
}

/// The sign for a chosen value.
const CHECK: &str = "\u{e73e}";

/// Left, top, width and height in pixels.
pub fn rect(s: &Screen, r: [f32; 4]) -> [i32; 4] {
    r.map(|v| s.px(v))
}

impl Pen<'_> {
    pub fn light(&self) -> bool {
        self.c.panel[0] & 0xff < 0x80
    }

    pub fn soft(&self) -> u32 {
        self.c.panel[1]
    }

    /// The ground of a button that is on, and what stands on it.
    fn on(&self) -> [u32; 2] {
        [self.c.zones[0], if self.light() { 0xffff_ffff } else { 0xff12_1317 }]
    }

    pub fn ground(&mut self, r: [f32; 4], round: f32, colour: u32) {
        let [x, y, w, h] = rect(self.s, r);
        self.p.round_box([self.at[0] + x, self.at[1] + y, w, h], round * self.s.scale, |_| colour);
    }

    /// One line in the middle of this box: at its left end (0), in its middle (0.5) or at its right end (1).
    fn words(&mut self, w: &Words, r: [f32; 4], along: f32, colour: u32) {
        let [x, y, wide, high] = rect(self.s, r);
        w.draw(self.p, self.at[0] + x + ((wide - w.w) as f32 * along) as i32, self.at[1] + y + (high - w.h) / 2, colour);
    }

    pub fn plain(&mut self, text: &str, r: [f32; 4], along: f32, colour: u32) {
        self.words(&Words::new(text, 13.0 * self.s.scale, self.s.px(r[2])), r, along, colour);
    }

    pub fn strong(&mut self, text: &str, size: f32, r: [f32; 4], along: f32, colour: u32) {
        self.words(&Words::strong(text, size * self.s.scale, self.s.px(r[2]), false), r, along, colour);
    }

    /// Under the mouse a little lighter, and pressed a little more.
    pub fn lit(&mut self, r: [f32; 4], round: f32, [hover, pressed]: [bool; 2]) {
        for _ in 0..hover as u8 + pressed as u8 {
            self.ground(r, round, self.c.track);
        }
    }

    pub fn button(&mut self, text: &str, r: [f32; 4], state: [bool; 2]) {
        self.ground(r, r[3] / 2.0, self.c.track);
        self.lit(r, r[3] / 2.0, state);
        self.strong(text, 13.0, r, 0.5, self.c.panel[0]);
    }

    /// Some words beside each other, one of them chosen. `cells` are their boxes, without space between them.
    pub fn cells(&mut self, cells: &[([f32; 4], &str)], chosen: usize, state: impl Fn(usize) -> [bool; 2]) {
        let ([x, y, _, h], last) = (cells[0].0, cells[cells.len() - 1].0);
        self.ground([x, y, last[0] + last[2] - x, h], h / 2.0, self.c.track);
        for (n, (r, text)) in cells.iter().enumerate() {
            let inside = [r[0] + 2.0, r[1] + 2.0, r[2] - 4.0, r[3] - 4.0];
            if n == chosen {
                let [ground, ink] = self.on();
                self.ground(inside, inside[3] / 2.0, ground);
                self.strong(text, 13.0, *r, 0.5, ink);
            } else {
                self.lit(inside, inside[3] / 2.0, state(n));
                self.plain(text, *r, 0.5, self.c.panel[0]);
            }
        }
    }

    /// A circle, 18 points wide: with a check when it is on, or with a dot when only one of them can be on.
    pub fn check(&mut self, [x, y]: [f32; 2], on: bool, only: bool) {
        let r = [x, y, 18.0, 18.0];
        let [ground, ink] = self.on();
        if !on {
            let [cx, cy] = [self.at[0] + self.s.px(x), self.at[1] + self.s.px(y)].map(|v| v as f32 + 9.0 * self.s.scale);
            return self.p.arc([cx, cy], [8.25 * self.s.scale, 1.5 * self.s.scale], [0.0, 360.0], self.soft());
        }
        self.ground(r, 9.0, ground);
        if only {
            self.ground([x + 5.0, y + 5.0, 8.0, 8.0], 4.0, ink);
        } else {
            self.words(&Words::sign(CHECK, 11.0 * self.s.scale, self.s.px(18.0)), r, 0.5, ink);
        }
    }

    /// 40 points wide and 24 high.
    pub fn switch(&mut self, [x, y]: [f32; 2], on: bool) {
        let [ground, ink] = self.on();
        self.ground([x, y, 40.0, 24.0], 12.0, if on { ground } else { self.c.track });
        self.ground([if on { x + 19.0 } else { x + 3.0 }, y + 3.0, 18.0, 18.0], 9.0, if on { ink } else { self.soft() });
    }

    /// Two short lines: take it here to move it.
    pub fn grip(&mut self, [x, y, w, h]: [f32; 4]) {
        for up in [-3.0, 1.5] {
            self.ground([x + w / 2.0 - 7.0, y + h / 2.0 + up, 14.0, 1.5], 0.75, self.soft());
        }
    }
}
