//! How everything looks: colours, corners, spaces, sizes of text, springs and times. Nobody writes own numbers.
//! The island takes this same file. Lengths are for a screen at 100 %, colours are 0xAARRGGBB and not multiplied with their alpha.
#![allow(dead_code)] // the dock and the island take only what they need
use std::{f32::consts::TAU, time::Duration};

/// Corners: glass that is large (dock, library, window pictures, widgets), glass that is small (island, status, menus), and the name of an icon.
pub const BIG: f32 = 24.0;
pub const SMALL: f32 = 16.0;
pub const NAME: f32 = 10.0;
/// The same inside of it: what is outside without the space between. A row in large glass, one in small glass, and the picture of a window.
pub const ROW_BIG: f32 = 16.0;
pub const ROW_SMALL: f32 = 10.0;
pub const PICTURE: f32 = 14.0;

/// The only spaces there are, and the one around each of the three above.
pub const SPACES: [f32; 5] = [4.0, 8.0, 12.0, 16.0, 24.0];
pub const AROUND_BIG: f32 = 8.0;
pub const AROUND_SMALL: f32 = 6.0;
pub const AROUND_PICTURE: f32 = 10.0;

/// How wide the picture of a window is, for one, two, three or four, and more of them. Its height is this part of it, and the sign of its app on it is so large.
pub const PICTURE_WIDE: [f32; 4] = [240.0, 216.0, 176.0, 136.0];
pub const PICTURE_FORM: f32 = 0.625;
pub const SIGN_ON_PICTURE: f32 = 24.0;
/// The glass of the pictures starts so far down, and at this part of its width and height. It leaves at this part of its height.
pub const PICTURES_DOWN: f32 = 10.0;
pub const PICTURES_FROM: [f32; 2] = [0.92, 0.8];
pub const PICTURES_LEAVE: f32 = 0.9;

/// How high a row is in the island and in menus, and in settings and the calendar.
pub const ROW: f32 = 32.0;
pub const ROW_HIGH: f32 = 44.0;
/// The most lines of a menu and of a list.
pub const MENU: usize = 3;
pub const LIST: usize = 6;

/// Text: its size and the height of its line. One large line in a glass, all else, a running timer, and the number of a widget.
pub const LARGE: [f32; 2] = [22.0, 28.0];
pub const TEXT: [f32; 2] = [14.0, 20.0];
pub const TIMER: [f32; 2] = [12.0, 16.0];
pub const NUMBER: [f32; 2] = [44.0, 52.0];
/// 600 is only for the one thing that matters.
pub const NORMAL: i32 = 400;
pub const STRONG: i32 = 600;

/// A sign, and how wide its line is. The line of a cross is the same.
pub const SIGN: f32 = 20.0;
pub const STROKE: f32 = 1.5;
/// The cross, the plate under it while the mouse is on it, and its space to the edge.
pub const CROSS: f32 = 10.0;
pub const CROSS_PLATE: f32 = 32.0;
pub const CROSS_EDGE: f32 = 6.0;
/// On a widget it stands so far outside of the corner.
pub const CROSS_OUTSIDE: f32 = 8.0;
/// On a picture it has a ground of its own.
pub const CROSS_ON_PICTURE: (f32, u32) = (24.0, 0xb814_1418);
/// The thin line around the picture of a window.
pub const RIM: u32 = 0x4dff_ffff;

/// How much of the line of light inside a glass is left at its bottom: light comes from above.
pub const EDGE_BELOW: f32 = 0.25;

/// The one shadow: its colour, how far down and how soft.
pub const SHADOW: (u32, f32, f32) = (0x3300_0000, 4.0, 15.0);

/// The island: its ground, and its quiet words.
pub const ISLAND: u32 = 0xff00_0000;
pub const ISLAND_SOFT: u32 = 0xc2ff_ffff;
/// Words that say that something needs the person, and the piece of that agent. Only on the black of the island: on light glass nobody could read them.
pub const NEEDS: u32 = 0xffff_b340;
pub const NEEDS_PIECE: u32 = 0xffff_9f0a;
/// The pieces of the agents that work and that are done.
pub const WORKS: u32 = 0xff40_9cff;
pub const DONE: u32 = 0xb8ff_ffff;
/// The whole line in a call, and with a microphone that is off. Green means nothing else.
pub const CALL: u32 = 0xff30_d158;
pub const OFF: u32 = 0xffff_453a;
/// The ground of "muted", with white words on it.
pub const MUTED: u32 = 0xffde_3228;

/// A spring: seconds for one swing, and how much it is braked (1 is without a swing).
pub type Kind = [f32; 2];
/// Glass grows, goes back, follows the mouse along the dock, and a widget is let go.
pub const GROWS: Kind = [0.38, 0.85];
pub const GOES: Kind = [0.26, 1.0];
pub const FOLLOWS: Kind = [0.22, 1.0];
pub const LET_GO: Kind = [0.40, 0.80];

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Words and signs: the old ones go, and the new ones come a bit later and from so far below, each line after the one above it.
pub const WORDS_GO: Duration = ms(80);
pub const WORDS_WAIT: Duration = ms(50);
pub const WORDS_COME: Duration = ms(120);
pub const WORDS_RISE: f32 = 6.0;
pub const WORDS_NEXT: Duration = ms(18);
/// All there is of movement with "Animation effects" off.
pub const FADES: Duration = ms(120);

/// A window out of its icon and into it, with its curve. It fades only in the last fifth.
/// Out is short: the window has the keyboard within 250 ms of the click, measured on two screens.
pub const WINDOW_OUT: Duration = ms(160);
pub const WINDOW_IN: Duration = ms(260);
pub const WINDOW_CURVE: [f32; 4] = [0.3, 0.3, 0.1, 1.0];
/// An icon under the mouse: how high, how long, and its curve.
pub const LIFTS: f32 = 3.0;
pub const LIFT_TIME: Duration = ms(180);
pub const LIFT_CURVE: [f32; 4] = [0.2, 0.8, 0.2, 1.0];
/// The icon of a program that starts: twice up, how long both take, how often that comes again, and at most how many times.
pub const HOPS: [f32; 2] = [16.0, 4.0];
pub const HOP_TIME: Duration = ms(500);
pub const HOP_AGAIN: Duration = ms(1000);
pub const HOPS_MOST: u32 = 5;
/// The size of what is pressed, at once.
pub const PRESSED: f32 = 0.94;

/// How long the mouse rests before pictures of windows and the island open, and how long after it left glass and the island go back.
pub const PICTURES_WAIT: Duration = ms(220);
/// A click this soon after the pictures came by themselves keeps them, a later one closes them.
pub const PICTURES_YES: Duration = ms(800);
/// An icon that the mouse crosses on its way up to the pictures waits this long after the last step up.
pub const WAY_UP: Duration = ms(160);
pub const ISLAND_WAIT: Duration = ms(80);
pub const GLASS_STAYS: Duration = ms(180);
pub const ISLAND_STAYS: Duration = ms(400);

/// The sides of a widget on the desktop: Mini, Small, and the long ones of Medium and Large.
pub const WIDGET: [u16; 3] = [64, 156, 328];
/// A widget is solid, because a wallpaper can have any colour.
pub struct Solid {
    pub solid: u32,
    /// Its edge.
    pub line: u32,
    pub text: u32,
    /// For what is less important.
    pub soft: u32,
    pub track: u32,
    /// Cool, which is also the blue of a widget, warm and too hot.
    pub zones: [u32; 3],
}

pub const SOLID_DARK: Solid = Solid { solid: 0xff1c_1d22, line: 0x29f4_f5f7, text: 0xfff4_f5f7, soft: 0xffa5_a8b1, track: 0xff68_6c78, zones: [0xff5a_a9ff, 0xffff_b340, 0xffff_6961] };
pub const SOLID_LIGHT: Solid = Solid { solid: 0xffff_ffff, line: 0x3317_181c, text: 0xff17_181c, soft: 0xff5f_636c, track: 0xffa9_aeb9, zones: [0xff17_69d6, 0xffa0_4f00, 0xffc9_281e] };

pub struct Colours {
    /// The colour of the glass, over what is blurred behind it. Strong enough that its words can be read over every page.
    pub tint: u32,
    /// Instead of glass, when there is no transparency.
    pub plain: u32,
    /// How strong the dark line outside of it is, and the line of light inside. Each is 1 wide, and the light gets weaker down to `EDGE_BELOW`.
    pub edge: [f32; 2],
    /// The thin line, and what is beside it.
    pub line: [u32; 2],
    /// Below an open app.
    pub dot: u32,
    /// The words and signs of the status piece, and what is below the one under the mouse: only there, and pressed.
    pub ink: u32,
    pub plate: [u32; 2],
    /// How much lighter the icon under the mouse gets while icons do not grow.
    pub lit: f32,
    /// The name above an icon: its edge, its ground and its text.
    pub label: [u32; 3],
    /// A temperature that is cool, warm and too hot.
    pub zones: [u32; 3],
    /// Cool and warm on the glass of the dock, where a page behind it can make a light one much darker than the panel. Too hot has a plate there.
    pub chip: [u32; 2],
    /// The empty part of a ring, and the thin lines of the panel with the temperatures.
    pub track: u32,
    /// Words on glass: the main ones, and the quiet ones. At least 4.5 to 1, also with white or black behind the glass.
    pub panel: [u32; 2],
    /// The text on a ground of the colour of the ink: the one main button, a switch that is on, today.
    pub opposite: u32,
}

/// For a dark and for a light taskbar.
pub const DARK: Colours = Colours {
    tint: 0xbf26_272e,
    plain: 0xff2a_2c33,
    edge: [0.30, 0.42],
    line: [0x59ff_ffff, 0x7300_0000],
    dot: 0xffff_ffff,
    ink: 0xffff_ffff,
    plate: [0x21ff_ffff, 0x3300_0000],
    lit: 0.10,
    label: [0x40ff_ffff, 0xff1e_1f26, 0xffff_ffff],
    zones: [0xff6e_a3dc, 0xffe0_b050, 0xfff0_795a],
    chip: [0xff6e_a3dc, 0xffe0_b050],
    track: 0x33ff_ffff,
    panel: [0xffff_ffff, 0xc2ff_ffff],
    opposite: 0xff1c_1c1e,
};
pub const LIGHT: Colours = Colours {
    tint: 0xa6ff_ffff,
    plain: 0xffd6_d7dc,
    edge: [0.12, 0.95],
    line: [0x7300_0000, 0],
    dot: 0xff3c_3c43,
    ink: 0xff1c_1c1e,
    plate: [0x1400_0000, 0x2100_0000],
    lit: -0.12,
    label: [0x2600_0000, 0xfff2_f2f5, 0xff1c_1c1e],
    zones: [0xff2f_74bc, 0xffa8_6b00, 0xffcc_4a2b],
    chip: [0xff17_508c, 0xff6b_4300],
    track: 0x2400_0000,
    panel: [0xff1c_1c1e, 0xc41c_1c1e],
    opposite: 0xffff_ffff,
};

/// A weight on a spring. With a new goal on the way it keeps its place and its speed, so nothing ever jumps. Times are seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub goal: f32,
    from: f32,
    speed: f32,
    start: f64,
    kind: Kind,
}

impl Spring {
    pub fn at(goal: f32) -> Spring {
        Spring { goal, from: goal, kind: GROWS, ..Spring::default() }
    }

    /// Its place and its speed.
    pub fn now(&self, time: f64) -> [f32; 2] {
        let (far, t) = (self.from - self.goal, (time - self.start).max(0.0) as f32);
        if far == 0.0 && self.speed == 0.0 {
            return [self.goal, 0.0];
        }
        let w = TAU / self.kind[0];
        let (down, side) = (self.kind[1] * w, w * (1.0 - self.kind[1] * self.kind[1]).max(0.0).sqrt());
        let (push, e) = (self.speed + down * far, (-down * t).exp());
        if side < 0.01 {
            return [self.goal + e * (far + push * t), e * (push - down * (far + push * t))];
        }
        let (b, (sin, cos)) = (push / side, (side * t).sin_cos());
        [self.goal + e * (far * cos + b * sin), e * ((b * side - down * far) * cos - (far * side + down * b) * sin)]
    }

    pub fn to(&mut self, time: f64, goal: f32, kind: Kind) {
        if goal != self.goal {
            let [from, speed] = self.now(time);
            *self = Spring { goal, from, speed, start: time, kind };
        }
    }

    /// Less than a quarter of a pixel is left, also of its swing.
    pub fn rests(&self, time: f64) -> bool {
        let [at, speed] = self.now(time);
        (at - self.goal).abs() + speed.abs() * self.kind[0] / TAU < 0.25
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: u32) -> [f32; 3] {
        [16, 8, 0].map(|s| (c >> s & 255) as f32)
    }

    fn on(ground: [f32; 3], c: u32) -> [f32; 3] {
        let a = (c >> 24) as f32 / 255.0;
        let new = rgb(c);
        [0, 1, 2].map(|i| ground[i] * (1.0 - a) + new[i] * a)
    }

    /// As WCAG counts it.
    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let light = |c: [f32; 3]| {
            let [r, g, b] = c.map(|v| if v <= 10.3 { v / 255.0 / 12.92 } else { ((v / 255.0 + 0.055) / 1.055).powf(2.4) });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn all_words_can_be_read_over_every_page() {
        for (name, c) in [("dark", &DARK), ("light", &LIGHT)] {
            for page in [0xff00_0000, 0xffff_ffff] {
                for ground in [on(rgb(page), c.tint), rgb(c.plain)] {
                    for ink in c.panel {
                        let good = contrast(on(ground, ink), ground);
                        assert!(good >= 4.5, "{name}, {ink:x} over {page:x}: {good}");
                    }
                }
            }
            assert!(contrast(rgb(c.ink), rgb(c.opposite)) >= 4.5, "{name}, the main button");
        }
        for (ink, ground) in [(0xffff_ffff, ISLAND), (ISLAND_SOFT, ISLAND), (NEEDS, ISLAND), (0xffff_ffff, MUTED)] {
            let good = contrast(on(rgb(ground), ink), rgb(ground));
            assert!(good >= 4.5, "{ink:x} on {ground:x}: {good}");
        }
    }

    #[test]
    fn a_spring_gets_there_and_never_jumps_when_it_turns_round() {
        for kind in [GROWS, GOES, FOLLOWS, LET_GO] {
            let mut s = Spring::at(0.0);
            assert!(s.rests(9.0));
            s.to(10.0, 100.0, kind);
            let way: Vec<f32> = (0..=200).map(|n| s.now(10.0 + n as f64 * 0.01)[0]).collect();
            assert!(way[0] == 0.0 && s.rests(12.0) && !s.rests(10.05), "{kind:?}");
            let most = way.iter().fold(0.0f32, |a, b| a.max(*b));
            assert!(if kind[1] == 1.0 { most <= 100.01 } else { (100.1..103.0).contains(&most) }, "{kind:?} goes up to {most}");
            let before = s.now(10.1);
            s.to(10.1, 0.0, GOES);
            let after = s.now(10.1);
            assert!((before[0] - after[0]).abs() < 0.01 && (before[1] - after[1]).abs() < 0.5, "{before:?} {after:?}");
        }
    }
}
