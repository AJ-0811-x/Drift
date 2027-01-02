//! What the library and the editor are drawn with. Everything is told in points from the corner of the panel; the host paints the glass below it.
use super::sign::Sign;
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Screen},
    look,
};

pub struct Pen<'a> {
    pub s: &'a Screen,
    pub c: &'a Colours,
    pub p: &'a mut Picture,
    pub at: [i32; 2],
}

/// Where the cross lies in a panel that is this wide.
pub fn corner(wide: f32) -> [f32; 4] {
    [wide - look::CROSS_EDGE - look::CROSS_PLATE, look::CROSS_EDGE, look::CROSS_PLATE, look::CROSS_PLATE]
}

/// Left, top, width and height in pixels.
pub fn rect(s: &Screen, r: [f32; 4]) -> [i32; 4] {
    r.map(|v| s.px(v))
}

impl Pen<'_> {
    pub fn soft(&self) -> u32 {
        self.c.panel[1]
    }

    /// The ground of what is on, and what stands on it: the ink turned round.
    fn on(&self) -> [u32; 2] {
        [self.c.panel[0], self.c.opposite]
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

    pub fn text(&mut self, text: &str, size: f32, r: [f32; 4], along: f32, colour: u32) {
        self.words(&Words::new(text, size * self.s.scale, self.s.px(r[2])), r, along, colour);
    }

    pub fn plain(&mut self, text: &str, r: [f32; 4], along: f32, colour: u32) {
        self.text(text, look::TEXT[0], r, along, colour);
    }

    /// One of the signs of Windows.
    pub fn glyph(&mut self, glyph: &str, size: f32, r: [f32; 4], colour: u32) {
        self.words(&Words::sign(glyph, size * self.s.scale, self.s.px(r[2] * 2.0)), r, 0.5, colour);
    }

    pub fn sign(&mut self, sign: Sign, [x, y]: [f32; 2], size: f32, colour: u32) {
        let at = [self.at[0] + self.s.px(x), self.at[1] + self.s.px(y)].map(|v| v as f32);
        sign.draw(self.p, at, size * self.s.scale, colour);
    }

    pub fn strong(&mut self, text: &str, r: [f32; 4], along: f32, colour: u32) {
        self.words(&Words::strong(text, look::TEXT[0] * self.s.scale, self.s.px(r[2]), false), r, along, colour);
    }

    /// The plate under the mouse, and the one while it is pressed.
    pub fn lit(&mut self, r: [f32; 4], round: f32, [hover, pressed]: [bool; 2]) {
        if hover || pressed {
            self.ground(r, round, self.c.plate[pressed as usize]);
        }
    }

    pub fn button(&mut self, text: &str, r: [f32; 4], state: [bool; 2]) {
        self.lit(r, look::ROW_SMALL, state);
        self.strong(text, r, 0.5, self.c.panel[0]);
    }

    /// The one button that counts, once in a glass.
    pub fn main(&mut self, text: &str, r: [f32; 4], state: [bool; 2]) {
        let [ground, ink] = self.on();
        self.ground(r, look::ROW_SMALL, ground);
        // The ink is nearly white or nearly black: what lies on it has to be the other way round.
        if state[0] || state[1] {
            self.ground(r, look::ROW_SMALL, ink & 0xff_ffff | if state[1] { 0x3800_0000 } else { 0x1f00_0000 });
        }
        self.strong(text, r, 0.5, ink);
    }

    /// The cross at the upper right corner of a panel that is this wide.
    pub fn cross(&mut self, r: [f32; 4], state: [bool; 2]) {
        self.lit(r, r[3] / 2.0, state);
        let side = look::CROSS;
        self.sign(Sign::Cross, [r[0] + (r[2] - side) / 2.0, r[1] + (r[3] - side) / 2.0], side, self.soft());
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
