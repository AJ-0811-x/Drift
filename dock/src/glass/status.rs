//! The status piece: the second piece of glass, in the right corner. It has a chip with the temperature of the processor, the arrow for the small icons
//! of Windows, the signs of the connection, the sound and the battery, and the date and the time. It comes, slides and goes with the dock of its screen.
use super::{colours, label, label_from, still::Behind, window, Colours, Layer, Screen, LIFT};
use crate::{
    draw::{frame, Picture, Words},
    desk::sign::Sign,
    signs::{Pin, Signs},
};
use drift_common::Parts;
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use windows_sys::Win32::UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TRANSPARENT};

// All sizes for a screen at 100 %.
const HIGH: f32 = 44.0;
pub const OVER: f32 = 96.0; // room above it in the picture, for the name of a part, also when that comes above a dock with the largest icons
const ROUND: f32 = 16.0;
pub const AWAY: f32 = 12.0; // from the right edge of the screen, and from the dock
const NAMES: f32 = 42.0; // more room above a dock that has the piece above it: there come the names of its icons
const GAP: f32 = 14.0; // at both ends, and between two parts
const BETWEEN: f32 = 10.0; // between two signs
const WIDEST: f32 = 880.0; // the glass window, with room for the shadow at the left
const SHADOW: f32 = 30.0; // how far it can be seen
const LABEL: f32 = 400.0; // enough for the longest words of the signs, and with its ends it just fits into the picture
const RING: f32 = 18.0; // the small ring of the chip
const NEXT: f32 = 6.0; // between it and its number
/// The chip when the processor is too hot: the plate below it, and what stands on it. The same on light and on dark glass.
const HOT: [u32; 2] = [0xfff0_795a, 0xff1c_1c1e];

/// What the mouse can point at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Heat,
    /// Another number that the person put into the bar.
    Pin(Sign),
    Arrow,
    Signs,
    Clock,
}

/// Where the piece and its parts are, in pixels of the screen.
#[derive(PartialEq)]
struct Spots {
    left: i32,
    top: i32,
    /// Above this line are the parts. What is below it is only the way to the dock.
    foot: i32,
    /// The right and the lower end of everything that counts as the piece.
    end: [i32; 2],
    /// The left side and the width of each part.
    parts: Vec<(Part, [i32; 2])>,
}

impl Spots {
    /// `dock` is its left, its upper and its right side. The piece stands beside it, or above it when there is no room.
    fn new(s: &Screen, widths: &[(Part, i32)], dock: [i32; 3]) -> Spots {
        let (gap, away, [_, _, right, bottom]) = (s.px(GAP), s.px(AWAY), s.area);
        let left = right - away - gap - widths.iter().map(|(_, w)| w + gap).sum::<i32>();
        let (edge, foot, end) = if left - dock[2] >= away {
            (bottom - s.px(LIFT), bottom, bottom) // down to the edge of the screen, so the last pixel in the corner is the clock
        } else {
            let edge = dock[1] - away - s.px(NAMES);
            (edge, edge, dock[1])
        };
        let (mut x, mut parts) = (left + gap, vec![]);
        for (part, w) in widths {
            parts.push((*part, [x, *w]));
            x += w + gap;
        }
        Spots { left, top: edge - s.px(HIGH), foot, end: [right, end], parts }
    }

    fn contains(&self, [x, y]: [i32; 2]) -> bool {
        x >= self.left && x < self.end[0] && y >= self.top && y < self.end[1]
    }

    /// The part at this place. Half of each gap belongs to the part beside it, and both ends to the one next to them.
    fn at(&self, at: [i32; 2], gap: i32) -> Option<Part> {
        let (part, _) = self.parts.iter().rev().find(|(_, [x, _])| at[0] >= x - gap / 2).or(self.parts.first())?;
        (self.contains(at) && at[1] < self.foot).then_some(*part)
    }
}

/// The left side of both windows on the screen. They keep it while the clock changes its width, and never leave the screen.
pub(super) fn from(s: &Screen) -> i32 {
    (s.area[2] - s.px(AWAY) - s.px(WIDEST)).max(s.area[0])
}

/// The signs and the words of each part that is on. The clock gets the room that the others leave, or its glass would be too narrow.
fn words(s: &Screen, on: Parts, signs: &Signs) -> Vec<(Part, Vec<Words>)> {
    let sign = |glyph: &str| Words::sign(glyph, 16.0 * s.scale, s.px(32.0));
    let mut all = vec![];
    if let (true, Some((text, ..))) = (on.heat, signs.chip()) {
        all.push((Part::Heat, vec![Words::new(&text, 13.0 * s.scale, s.px(60.0))]));
    }
    for pin in signs.others() {
        let text = (!pin.text.is_empty()).then(|| Words::new(&pin.text, 13.0 * s.scale, text_wide(s, widest(pin.sign))));
        all.push((Part::Pin(pin.sign), text.into_iter().collect()));
    }
    if on.arrow {
        all.push((Part::Arrow, vec![sign("\u{e70e}")]));
    }
    if on.signs {
        all.push((Part::Signs, signs.glyphs().into_iter().map(sign).collect()));
    }
    if on.clock {
        let others: i32 = widths(s, &all).iter().map(|(_, w)| w + s.px(GAP)).sum();
        let room = s.area[2] - s.px(AWAY) - from(s) - s.px(SHADOW) - 2 * s.px(GAP);
        all.push((Part::Clock, vec![Words::new(&signs.clock, 13.0 * s.scale, room - others)]));
    }
    all
}

/// The longest text that a number in the bar can have. It always has room for it, so nothing moves when it gets longer.
fn widest(sign: Sign) -> &'static str {
    match sign {
        Sign::Today => "in 59 min",
        Sign::Timer => "100 min",
        Sign::Agents => "99",
        Sign::Limit => "100% left",
        _ => "100%",
    }
}

/// How wide such a text is. Measured once for each scale, because the dock asks for it again and again.
fn text_wide(s: &Screen, text: &'static str) -> i32 {
    thread_local!(static KNOWN: RefCell<Vec<(f32, &'static str, i32)>> = const { RefCell::new(vec![]) });
    KNOWN.with_borrow_mut(|known| {
        if let Some((.., w)) = known.iter().find(|k| (k.0, k.1) == (s.scale, text)) {
            return *w;
        }
        let w = Words::new(text, 13.0 * s.scale, s.px(200.0)).w;
        known.push((s.scale, text, w));
        w
    })
}

/// How wide a number in the bar is with its sign.
fn pin_wide(s: &Screen, sign: Sign) -> i32 {
    s.px(RING) + s.px(NEXT) + text_wide(s, widest(sign))
}

/// How wide each part is.
fn widths(s: &Screen, words: &[(Part, Vec<Words>)]) -> Vec<(Part, i32)> {
    let between = s.px(BETWEEN);
    let wide = |part: Part, all: &[Words]| match part {
        Part::Pin(_) if all.is_empty() => s.px(RING),
        Part::Heat => pin_wide(s, Sign::Temperatures),
        Part::Pin(sign) => pin_wide(s, sign),
        _ => all.iter().map(|w| w.w + between).sum::<i32>() - between,
    };
    words.iter().map(|(part, all)| (*part, wide(*part, all))).collect()
}

/// The edge, the shadow and the ground of the piece, at its place in the picture. The picture goes to the right edge of the screen.
fn ground(s: &Screen, spots: &Spots, layer: &Layer, colours: &Colours) -> Picture {
    let (x, above, high, away) = (spots.left - from(s), s.px(OVER), s.px(HIGH), s.px(AWAY));
    let wide = s.area[2] - away - spots.left;
    let way = spots.end[1] - spots.top - high;
    let below = s.px(SHADOW).max(way).min(s.area[3] - spots.top - high); // a screen below this one gets no shadow
    let (plain, at) = (layer.ground(colours.plain), [from(s), spots.top - above]);
    let glass = layer.still.as_ref().map(|b| b.glass([spots.top, high], colours.tint));
    let ground = |x, y| glass.as_ref().map_or(plain, |g| g.colour([at[0] + x, at[1] + y]));
    let mut p = frame(x + wide + away, above + high + below, [x, above, wide, high], ROUND * s.scale, s.scale, ground, colours.edge);
    // The gaps beside it and below it count as the piece, so they have to catch the mouse.
    p.round_box([x + wide, above, away, high], 0.0, |_| 0x0100_0000);
    p.round_box([x, above + high, wide + away, way], 0.0, |_| 0x0100_0000);
    p
}

/// Everything the picture depends on besides the signs, so that it is only drawn when something changed.
#[derive(PartialEq)]
struct Seen {
    spots: Spots,
    hover: Option<Part>,
    /// The left, the upper and the right side of the dock, while the name of a part has to keep clear of it.
    dock: [i32; 3],
    /// The part under the mouse is the one that is held.
    pressed: bool,
}

/// Where the name of a part comes: its left side on the screen, and how much higher than usual. A dock beside the piece is higher, and it lies in front. So
/// the name stays to the right of it, or it comes above it when it is too long for that, in line with the names of the icons.
fn clear(s: &Screen, seen: &Seen, wide: i32, middle: i32) -> (i32, i32) {
    let ([_, top, right], after) = (seen.dock, |side: i32| label_from(s, wide, middle, [side.max(from(s)), s.area[2]]));
    let (up, beside) = (seen.spots.top - top, after(right));
    if up > 0 && beside + wide + s.px(3.0) <= s.area[2] { (beside, 0) } else { (after(0), up.max(0)) }
}

pub struct Status {
    screen: Screen,
    /// Which parts are on.
    parts: Parts,
    pub(super) signs: Signs,
    /// What stands in each part.
    words: Vec<(Part, Vec<Words>)>,
    pub(super) layer: Layer,
    /// Worked out again only when the width or the place changes.
    frame: Picture,
    colours: &'static Colours,
    seen: Seen,
    /// Where both windows are: its upper edge at rest, and how far below that. None before it shows for the first time.
    placed: Option<[i32; 2]>,
}

/// The left side of the piece without the chip and the other numbers, before there is one. None when no part is on.
pub fn left(screen: &Screen, parts: Parts, signs: &Signs) -> Option<i32> {
    let words = words(screen, Parts { heat: false, ..parts }, &Signs { pins: vec![], ..signs.clone() });
    let left = Spots::new(screen, &widths(screen, &words), screen.area[..3].try_into().unwrap()).left;
    (!words.is_empty() || !rooms(screen, parts, signs).is_empty()).then_some(left)
}

/// The room that the first number takes, the first two together, and so on. Empty when there is none.
pub fn rooms(screen: &Screen, parts: Parts, signs: &Signs) -> Vec<i32> {
    let chip = (parts.heat && signs.chip().is_some()).then(|| pin_wide(screen, Sign::Temperatures));
    let others = signs.others().map(|p| if p.text.is_empty() { screen.px(RING) } else { pin_wide(screen, p.sign) });
    let mut sum = 0;
    chip.into_iter().chain(others).map(|w| { sum += w + screen.px(GAP); sum }).collect()
}

/// What of them is shown in this room. The last ones go first.
pub fn fit<'a>(screen: &Screen, parts: Parts, signs: &'a Signs, room: i32) -> (Parts, Cow<'a, Signs>) {
    let rooms = rooms(screen, parts, signs);
    let has = rooms.iter().filter(|r| **r <= room).count();
    if has == rooms.len() {
        return (parts, Cow::Borrowed(signs));
    }
    let mut signs = signs.clone();
    let mut left = has - (parts.heat && signs.chip().is_some() && has > 0) as usize;
    signs.pins.retain(|p| p.sign == Sign::Temperatures || left > 0 && { left -= 1; true });
    (Parts { heat: parts.heat && has > 0, ..parts }, Cow::Owned(signs))
}

impl Status {
    /// `dock` is its left, its upper and its right side on the screen, as wide as it can get. None when no part is on, or when nothing
    /// can be drawn.
    pub fn new(screen: Screen, parts: Parts, signs: &Signs, dock: [i32; 3], still: Option<Rc<Behind>>) -> Option<Status> {
        let (words, colours, x) = (words(&screen, parts, signs), colours(), from(&screen));
        if words.is_empty() {
            return None;
        }
        let spots = Spots::new(&screen, &widths(&screen, &words), dock);
        let area = [x, spots.top, screen.area[2] - screen.px(AWAY) - x, screen.px(HIGH)];
        let layer = Layer::new(window(WS_EX_LAYERED | WS_EX_TRANSPARENT, area, "Drift status"), area, ROUND * screen.scale, colours.tint, still);
        let frame = ground(&screen, &spots, &layer, colours);
        let (signs, seen) = (signs.clone(), Seen { spots, hover: None, dock: [0; 3], pressed: false });
        let status = Status { screen, parts, signs, words, layer, frame, colours, seen, placed: None };
        status.paint().then_some(status)
    }

    /// What the person put there.
    pub(super) fn pin(&self, part: Part) -> Option<&Pin> {
        match part {
            Part::Heat => self.signs.warm(),
            Part::Pin(sign) => self.signs.others().find(|p| p.sign == sign),
            _ => None,
        }
    }

    /// The label of a part.
    pub(super) fn says(&self, part: Part) -> String {
        match part {
            Part::Heat | Part::Pin(_) => self.pin(part).map(|p| p.name.clone()).or_else(|| self.signs.heat.as_ref()?.part(0)).unwrap_or_default(),
            Part::Arrow => "Show hidden icons".to_string(),
            Part::Signs => self.signs.words(),
            Part::Clock => self.signs.day.clone(),
        }
    }

    /// One look at the mouse, at most every 10 ms. `parts` are those with room. `mouse` is in pixels of the screen, None when it is somewhere else.
    /// While it is not `ready`, no part shows that the mouse is there. `down` is the part that is pressed now.
    pub fn step(&mut self, signs: &Signs, parts: Parts, dock: [i32; 3], mouse: Option<[i32; 2]>, ready: bool, down: Option<Part>) {
        let told = self.signs != *signs || self.parts != parts;
        if told {
            (self.words, self.signs, self.parts) = (words(&self.screen, parts, signs), signs.clone(), parts);
        }
        let spots = Spots::new(&self.screen, &widths(&self.screen, &self.words), dock);
        let hover = mouse.filter(|_| ready).and_then(|m| spots.at(m, self.screen.px(GAP)));
        let seen = Seen { spots, hover, dock: if hover.is_some() { dock } else { [0; 3] }, pressed: hover.is_some() && down == hover };
        if seen.spots != self.seen.spots {
            self.frame = ground(&self.screen, &seen.spots, &self.layer, self.colours);
        }
        if told || seen != self.seen {
            if told || seen.hover != self.seen.hover {
                self.layer.name(&seen.hover.map_or("Drift status".into(), |part| format!("Drift status: {}", self.says(part))));
            }
            self.seen = seen;
            self.paint();
        }
        if let Some([_, low]) = self.placed {
            self.place(low); // a dock that got wider can send it to another place
        }
        self.layer.catch(down.is_some() || mouse.is_some_and(|m| self.contains(m))); // also below an open list: a click there must not reach the window behind
    }

    /// Shows it so many pixels below its place, both windows in one step. Called often, so it does something only when the place changed.
    pub fn place(&mut self, low: i32) {
        let new = [self.seen.spots.top, low];
        if self.placed != Some(new) {
            self.placed = Some(new);
            let (x, y) = (from(&self.screen), new[0] + low);
            self.layer.place([x, y - self.screen.px(OVER)], [x, y]);
        }
    }

    /// Windows makes its glass from now on, see Dock::wake. It lies below the picture until woke().
    pub fn wake(&mut self) -> bool {
        let (s, [top, low]) = (self.screen, self.placed.unwrap_or([self.seen.spots.top, 0]));
        let area = [from(&s), top + low, s.area[2] - s.px(AWAY) - from(&s), s.px(HIGH)];
        let woke = self.layer.wake(area, ROUND * s.scale, self.colours.tint);
        if let Some(g) = &self.layer.glass {
            let _ = g.clip.SetLeft((self.seen.spots.left - from(&s)) as f32);
            self.layer.place([area[0], area[1] - s.px(OVER)], [area[0], area[1]]);
        }
        woke
    }

    pub fn woke(&mut self) {
        self.layer.still = None;
        self.frame = ground(&self.screen, &self.seen.spots, &self.layer, self.colours);
        self.paint();
    }

    /// Its upper edge at rest.
    pub fn top(&self) -> i32 {
        self.seen.spots.top
    }

    pub fn left(&self) -> i32 {
        self.seen.spots.left
    }

    /// The left side and the width of a part, and the upper edge of the piece.
    pub fn spot(&self, part: Part) -> Option<([i32; 2], i32)> {
        let spots = &self.seen.spots;
        spots.parts.iter().find(|(p, _)| *p == part).map(|(_, place)| (*place, spots.top))
    }

    /// The first part from the left.
    pub fn first(&self) -> Option<([i32; 2], i32)> {
        self.seen.spots.parts.first().map(|(_, place)| (*place, self.seen.spots.top))
    }

    /// The room that the chip and the other numbers take in it now.
    pub fn room(&self) -> i32 {
        let numbers = self.seen.spots.parts.iter().filter(|(part, _)| matches!(part, Part::Heat | Part::Pin(_)));
        numbers.map(|(_, [_, w])| w + self.screen.px(GAP)).sum()
    }

    /// The gaps up to the edge of the screen belong to it, and the one to a dock below it.
    pub fn contains(&self, at: [i32; 2]) -> bool {
        self.seen.spots.contains(at)
    }

    /// None also outside of it.
    pub fn part(&self, at: [i32; 2]) -> Option<Part> {
        self.seen.spots.at(at, self.screen.px(GAP))
    }

    /// The window that gets the mouse.
    pub fn window(&self) -> isize {
        self.layer.over as isize
    }

    pub(super) fn draw(&self) -> Picture {
        let (s, seen, mut p) = (&self.screen, &self.seen, self.frame.clone());
        let px = |v: f32| s.px(v);
        let (top, high) = (px(OVER), px(HIGH));
        for ((part, words), (_, [x, w])) in self.words.iter().zip(&seen.spots.parts) {
            let (mut x, w) = (x - from(s), *w);
            if seen.hover == Some(*part) {
                let more = px(GAP) / 2; // never more than half of the gap, or the plates of two parts would overlap at 150 %
                p.round_box([x - more, top + px(6.0), w + 2 * more, high - 2 * px(6.0)], 9.0 * s.scale, |_| self.colours.plate[seen.pressed as usize]);
                let name = label(s, &self.says(*part), LABEL, self.colours.label);
                let (left, up) = clear(s, seen, name.w, from(s) + x + w / 2);
                p.put(&name, left - from(s), top - px(crate::look::SPACES[1]) - name.h - up);
            }
            if matches!(part, Part::Heat | Part::Pin(_)) {
                self.chip(&mut p, *part, [x, w], words.first());
                continue;
            }
            for word in words {
                word.draw(&mut p, x, top + (high - word.h) / 2, self.colours.ink);
                x += word.w + px(BETWEEN);
            }
        }
        p
    }

    /// A small ring or a sign, and its number, in the middle of their room. When it is too hot they stand on a plate, so it is not only a ring of another colour.
    fn chip(&self, p: &mut Picture, part: Part, [x, w]: [i32; 2], number: Option<&Words>) {
        let sign = if let Part::Pin(sign) = part { Some(sign) } else { None };
        let Some((value, zone)) = self.pin(part).map(|p| (p.value, p.zone)).or_else(|| self.signs.chip().map(|c| (c.1, c.2))) else { return };
        let (s, colours) = (&self.screen, self.colours);
        let px = |v: f32| s.px(v);
        let (top, high, wide) = (px(OVER), px(HIGH), px(RING) + number.map_or(0, |n| px(NEXT) + n.w));
        let x = x + (w - wide) / 2;
        let [ink, ring, track] = if zone == 2 {
            let (more, up) = (px(8.0), px(8.0));
            p.round_box([x - more, top + up, wide + 2 * more, high - 2 * up], (high - 2 * up) as f32 / 2.0, |_| HOT[0]);
            [HOT[1], HOT[1], 0x4000_0000]
        } else {
            [colours.ink, colours.chip[zone], colours.track]
        };
        if let Some(sign) = sign {
            let colour = if zone == 1 { ring } else { ink };
            // The sign says what a click does.
            let sign = match (sign, value) {
                (Sign::Music, 1) => Sign::Pause,
                (Sign::Music, 2) => Sign::Play,
                _ => sign,
            };
            sign.draw(p, [x as f32, (top + (high - px(RING)) / 2) as f32], px(RING) as f32, colour);
            return number.into_iter().for_each(|n| n.draw(p, x + px(RING) + px(NEXT), top + (high - n.h) / 2, ink));
        }
        let line = 3.0 * s.scale;
        let (middle, radius) = ([(x + px(RING) / 2) as f32, (top + high / 2) as f32 + s.scale], (RING * s.scale - line) / 2.0);
        p.arc(middle, [radius, line], [135.0, 405.0], track);
        p.arc(middle, [radius, line], [135.0, 135.0 + 2.7 * value.clamp(0, 100) as f32], ring);
        number.into_iter().for_each(|n| n.draw(p, x + px(RING) + px(NEXT), top + (high - n.h) / 2, ink));
    }

    /// Draws it where both windows are now. Only place() moves them, so that the picture never leaves its glass.
    fn paint(&self) -> bool {
        let (s, spots) = (&self.screen, &self.seen.spots);
        let [top, low] = self.placed.unwrap_or([spots.top, 0]);
        let shown = self.draw().show(self.layer.over, from(s), top + low - s.px(OVER), [s.area[0], s.area[2]]);
        if let Some(g) = &self.layer.glass {
            let _ = g.clip.SetLeft((spots.left - from(s)) as f32); // its right side is the one of the window, and stays
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::{behind, kind, save}, FEET, ICON, PAD, SMALLEST};
    use super::*;
    use crate::{heat::tests::invented, signs::Net};

    const WIDTHS: [(Part, i32); 3] = [(Part::Arrow, 16), (Part::Signs, 68), (Part::Clock, 110)]; // 250 px with the gaps
    const WIDE: [i32; 3] = [880, 1354, 1680]; // a dock on a screen of 2560 x 1440
    const UPRIGHT: [i32; 3] = [140, 1834, 940]; // and one on a screen of 1080 x 1920

    fn screen(w: i32, h: i32) -> Screen {
        Screen { id: 0, area: [0, 0, w, h], scale: 1.0 }
    }

    fn signs() -> Signs {
        let (clock, day) = ("26/12/2026  12:04".to_string(), "Saturday, 26 December 2026".to_string());
        Signs { net: Net::Wifi(3), sound: Some((40, false)), battery: Some((80, false)), clock, day, heat: None, news: None, pins: vec![] }
    }

    #[test]
    fn it_stands_beside_the_dock_or_above_it_when_there_is_no_room() {
        let wide = screen(2560, 1440);
        let beside = Spots::new(&wide, &WIDTHS, WIDE);
        assert_eq!((beside.left, beside.top), (2298, 1386), "12 px from the right edge, and its lower edge in line with the dock");
        let top = |right: i32| Spots::new(&wide, &WIDTHS, [880, 1354, right]).top;
        assert_eq!((top(2286), top(2287)), (1386, 1256), "12 px have to stay free");
        let above = Spots::new(&screen(1080, 1920), &WIDTHS, UPRIGHT);
        assert_eq!((above.left, above.top), (818, 1736), "its lower edge is 54 px above the dock, with room for the names of the icons");
    }

    #[test]
    fn every_pixel_up_to_the_corner_of_the_screen_belongs_to_a_part() {
        let (arrow, signs, clock) = (Some(Part::Arrow), Some(Part::Signs), Some(Part::Clock));
        let beside = Spots::new(&screen(2560, 1440), &WIDTHS, WIDE);
        let row = [2297, 2298, 2334, 2335, 2416, 2417, 2559, 2560].map(|x| beside.at([x, 1386], 14));
        assert_eq!(row, [None, arrow, arrow, signs, signs, clock, clock, None]);
        let column = [1385, 1439, 1440].map(|y| beside.at([2559, y], 14));
        assert_eq!(column, [None, clock, None], "the last pixel in the corner is the clock");

        let above = Spots::new(&screen(1080, 1920), &WIDTHS, UPRIGHT);
        let column = [1779, 1780, 1833, 1834].map(|y| (above.at([1079, y], 14), above.contains([1079, y])));
        assert_eq!(column, [(clock, true), (None, true), (None, true), (None, false)], "the way down to the dock is no part");
    }

    #[test]
    fn a_part_that_is_off_leaves_no_gap() {
        let (s, signs) = (screen(2560, 1440), signs());
        let spots = |on: Parts| Spots::new(&s, &widths(&s, &words(&s, on, &signs)), WIDE);
        let (all, fewer) = (spots(Parts::default()), spots(Parts { signs: false, ..Parts::default() }));
        assert_eq!(fewer.left, all.left + all.parts[1].1[1] + 14, "the signs and one gap are gone");
        assert_eq!(fewer.parts[1], all.parts[2], "the clock stays where it is");
        let corner = spots(Parts { clock: false, ..Parts::default() }).at([2559, 1439], 14);
        assert_eq!(corner, Some(Part::Signs), "without the clock the corner goes to the signs");
        assert!(words(&s, Parts { arrow: false, signs: false, clock: false, ..Parts::default() }, &signs).is_empty());
    }

    /// The numbers that a person put into the bar, with these texts.
    fn pinned(all: [(Sign, &str); 4]) -> Signs {
        let pins = all.iter().zip(1..).map(|((sign, text), n)| Pin { n, sign: *sign, text: text.to_string(), value: 0, zone: 0, name: format!("{sign:?} {text}") }).collect();
        Signs { pins, ..signs() }
    }

    #[test]
    fn numbers_in_the_bar_keep_their_room_and_the_last_one_goes_first() {
        let on = Parts::default();
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let s = Screen { scale, ..screen(2560, 1440) };
            let short = pinned([(Sign::Temperatures, "7°"), (Sign::Limit, "1% left"), (Sign::Agents, "1"), (Sign::Today, "now")]);
            let long = pinned([(Sign::Temperatures, "100%"), (Sign::Limit, "100% left"), (Sign::Agents, "99"), (Sign::Today, "in 59 min")]);
            let all = rooms(&s, on, &short);
            assert_eq!(all, rooms(&s, on, &long), "nothing moves at {scale}");
            assert!(all.len() == 4 && all.windows(2).all(|two| two[0] < two[1]));
            let calm = pinned([(Sign::Temperatures, "62°"), (Sign::Limit, "54% left"), (Sign::Agents, ""), (Sign::Today, "")]);
            assert!(rooms(&s, on, &calm)[3] < all[3], "only a sign takes less");
            for (n, room) in all.iter().enumerate() {
                for (room, has) in [(*room, n + 1), (room - 1, n)] {
                    let (on, shown) = fit(&s, on, &long, room);
                    let parts: Vec<Part> = words(&s, on, &shown).into_iter().map(|(part, _)| part).filter(|p| matches!(p, Part::Heat | Part::Pin(_))).collect();
                    let whole = [Part::Heat, Part::Pin(Sign::Limit), Part::Pin(Sign::Agents), Part::Pin(Sign::Today)];
                    assert_eq!(parts, whole[..has], "in {room} at {scale}");
                }
            }
            for (part, text) in words(&s, on, &long) {
                let text = text.iter().map(|w| w.w).max().unwrap_or(0);
                let room = widths(&s, &words(&s, on, &long)).iter().find(|w| w.0 == part).unwrap().1;
                assert!(!matches!(part, Part::Heat | Part::Pin(_)) || s.px(RING) + s.px(NEXT) + text <= room, "{part:?} at {scale}");
            }
        }
    }

    #[test]
    fn a_long_clock_ends_before_its_glass_does() {
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let s = Screen { scale, ..screen(2560, 1440) };
            let words = words(&s, Parts::default(), &Signs { clock: "0".repeat(200), ..signs() });
            let spots = Spots::new(&s, &widths(&s, &words), WIDE);
            assert_eq!(spots.left, from(&s) + s.px(SHADOW), "at {scale}");
        }
    }

    /// The signs with a processor of so many degrees, or with one that is so busy.
    fn warm(degrees: Option<i32>, used: i32) -> Signs {
        let heat = invented([[degrees, Some(used)], [Some(47), Some(1)], [None; 2], [None, Some(61)], [None; 2]]);
        Signs { heat: Some(heat.into()), ..signs() }
    }

    #[test]
    fn the_chip_has_room_for_every_number_and_nothing_moves() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let s = Screen { scale, ..screen(2560, 1440) };
            let spots = |signs: &Signs| Spots::new(&s, &widths(&s, &words(&s, Parts::default(), signs)), WIDE);
            // Also from degrees to a percent and back, when HWiNFO ends and starts.
            let numbers = [[5, 7, 62, 99, 100, 104].map(|d| warm(Some(d), 14)).to_vec(), [0, 7, 14, 100].map(|u| warm(None, u)).to_vec()].concat();
            let all: Vec<Spots> = numbers.iter().map(spots).collect();
            assert!(all.iter().all(|one| *one == all[0]), "at {scale} it moves");
            for signs in &numbers {
                let text = &words(&s, Parts::default(), signs)[0].1[0];
                assert!(text.w + s.px(RING) + s.px(NEXT) <= all[0].parts[0].1[1], "at {scale} a number of {} px is too long", text.w);
            }
            let without = spots(&signs());
            assert_eq!(all[0].left + rooms(&s, Parts::default(), &numbers[0])[0], without.left, "the room that it takes");
            assert_eq!((all[0].parts[0].0, &all[0].parts[1..]), (Part::Heat, &without.parts[..]), "it stands in front, and the others stay where they are");
        }
    }

    /// The dock lies in front of the piece. Where it is, the picture with a name may not be different from the one without.
    #[test]
    fn the_name_of_a_part_is_whole_and_never_behind_the_dock() {
        let day = "Wednesday, 30 September 2026".to_string();
        let longest = Signs { net: Net::Mobile(4), sound: Some((100, false)), battery: Some((100, true)), day, ..warm(Some(100), 100) };
        let (mut right_of_it, mut above_it) = (0, 0);
        for (scale, signs) in [1.0, 1.25, 1.5, 1.75, 2.0].into_iter().flat_map(|scale| [(scale, longest.clone()), (scale, warm(Some(62), 28))]) {
            for (s, icon) in [(2560, 1440), (1080, 1920)].into_iter().flat_map(|(w, h)| [72.0, ICON, SMALLEST].map(|icon| (Screen { scale, ..screen(w, h) }, icon))) {
                let top = s.area[3] - s.px(LIFT) - s.px(PAD) - s.px(icon) - s.px(FEET);
                let left = Spots::new(&s, &widths(&s, &words(&s, Parts::default(), &signs)), [0, top, 0]).left;
                // As near as the dock can come to the piece, and one pixel nearer: then the piece stands above it.
                for dock in [left - s.px(AWAY), left - s.px(AWAY) + 1].map(|right| [0, top, right]) {
                    let mut status = Status::new(s, Parts::default(), &signs, dock, None).expect("a status piece");
                    let without = status.draw();
                    for part in [Part::Heat, Part::Arrow, Part::Signs, Part::Clock] {
                        let ([x, w], high) = status.spot(part).expect("the part");
                        status.step(&signs, Parts::default(), dock, Some([x + w / 2, high + 5]), true, None);
                        let with = status.draw();
                        let up = high - s.px(OVER); // where the picture starts
                        let new: Vec<[i32; 2]> = (0..with.px.len() as i32).filter(|n| with.px[*n as usize] != without.px[*n as usize]).map(|n| [from(&s) + n % with.w, up + n / with.w]).collect();
                        let what = format!("{part:?} at {scale}, dock up to {}, icons of {icon}", dock[2]);
                        assert!(!new.iter().any(|[x, y]| *x < dock[2] && *y >= dock[1]), "{what}: a part of the name is behind the dock");
                        let name: Vec<[i32; 2]> = new.into_iter().filter(|[_, y]| *y < high).collect();
                        let ends = |n: usize| (name.iter().map(|at| at[n]).min().expect("a name"), name.iter().map(|at| at[n]).max().expect("a name") + 1);
                        let ((left, right), (first, last)) = (ends(0), ends(1));
                        assert!(left > from(&s) && right < s.area[2] && first >= up && last - first == s.px(crate::look::ROW), "{what}: it is cut, {left}..{right}, {first}..{last}");
                        assert_eq!(right - left, label(&s, &status.says(part), LABEL, status.colours.label).w, "{what}: it is cut");
                        if high > dock[1] && label_from(&s, right - left, x + w / 2, [from(&s), s.area[2]]) < dock[2] {
                            *(if last <= dock[1] { &mut above_it } else { &mut right_of_it }) += 1; // it would have been behind the dock
                        }
                    }
                }
            }
        }
        assert!(right_of_it > 0 && above_it > 0, "{right_of_it} names stand right of the dock now, and {above_it} above it");
    }

    #[test]
    fn the_chip_can_be_off_or_alone() {
        let (s, off) = (screen(2560, 1440), Parts { heat: false, ..Parts::default() });
        let first = |on: Parts, signs: &Signs| words(&s, on, signs).first().map(|w| w.0);
        assert_eq!((first(Parts::default(), &warm(Some(62), 14)), first(off, &warm(Some(62), 14))), (Some(Part::Heat), Some(Part::Arrow)));
        assert_eq!((first(Parts::default(), &signs()), rooms(&s, Parts::default(), &signs())), (Some(Part::Arrow), vec![]), "nobody read a number yet");
        let alone = Parts { arrow: false, signs: false, clock: false, ..Parts::default() };
        assert!(left(&s, alone, &warm(Some(62), 14)).is_some() && left(&s, alone, &signs()).is_none());
        assert!(Status::new(s, alone, &warm(Some(62), 14), WIDE, None).is_some_and(|status| status.spot(Part::Heat).is_some()));
    }

    #[test]
    fn the_chip_says_what_it_shows() {
        let says = |signs: &Signs| Status::new(screen(2560, 1440), Parts::default(), signs, WIDE, None).expect("a status piece").says(Part::Heat);
        assert_eq!(says(&warm(Some(62), 14)), "Processor 62 °C, cool, 14% used");
        assert_eq!(says(&warm(Some(96), 100)), "Processor 96 °C, too hot, 100% used");
        assert_eq!(says(&warm(None, 14)), "Processor no temperature, 14% used");
    }

    /// How well one colour can be read on another, as WCAG counts it.
    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let light = |c: [f32; 3]| {
            let [r, g, b] = c.map(|v| if v <= 10.31 { v / 3294.6 } else { ((v / 255.0 + 0.055) / 1.055).powf(2.4) });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        (light(a) / light(b)).max(light(b) / light(a))
    }

    #[test]
    fn the_words_can_be_read_over_every_page() {
        let on = |c: [f32; 3], colour: u32| {
            let [a, over @ ..] = colour.to_be_bytes().map(f32::from);
            std::array::from_fn(|n| c[n] + (over[n] - c[n]) * a / 255.0)
        };
        for c in [&super::super::DARK, &super::super::LIGHT] {
            // Over a black and over a white page. Over everything else the glass is between those two.
            for glass in [on([0.0; 3], c.tint), on([255.0; 3], c.tint), on([0.0; 3], c.plain)] {
                for plate in [0, c.plate[0], c.plate[1]] {
                    let ground = on(glass, plate);
                    let good = contrast(on(ground, c.ink), ground);
                    assert!(good >= 4.5, "{good:.2} to 1 for {:x} on {ground:.0?}", c.ink);
                }
                let dot = contrast(on(glass, c.dot), glass);
                assert!(dot >= 3.0, "the dot below an open app: {dot:.2} to 1 on {glass:.0?}");
            }
        }
        let plate = on([0.0; 3], HOT[0]);
        assert!(contrast(on(plate, HOT[1]), plate) >= 4.5, "the number of a processor that is too hot");
        // The panel with the temperatures has the glass of the lists.
        for (c, tint, plain) in [(&super::super::DARK, 0xcc1e_1f26, 0xff26_272e), (&super::super::LIGHT, 0xd9ff_ffff, 0xfff2_f2f5)] {
            for glass in [on([0.0; 3], tint), on([255.0; 3], tint), on([0.0; 3], plain)] {
                for ink in c.panel {
                    let good = contrast(on(glass, ink), glass);
                    assert!(good >= 4.5, "{good:.2} to 1 for {ink:x} on {glass:.0?}");
                }
                for zone in c.zones {
                    let good = contrast(on(glass, zone), glass);
                    assert!(good >= 3.0, "a ring: {good:.2} to 1 for {zone:x} on {glass:.0?}");
                }
            }
            // The ring of the chip. Its number stands beside it, so on dark glass over a white page a bit less is enough for the chosen colours.
            for (glass, least) in [(on([0.0; 3], c.tint), 3.0), (on([255.0; 3], c.tint), 2.4), (on([0.0; 3], c.plain), 3.0)] {
                for zone in c.chip {
                    let good = contrast(on(glass, zone), glass);
                    assert!(good >= least, "the ring of the chip: {good:.2} to 1 for {zone:x} on {glass:.0?}");
                }
            }
        }
    }

    /// Draws what a person sees, into files and not on the screen, as the test "pictures" in glass.rs does.
    #[test]
    #[ignore]
    fn pictures_of_the_status_piece() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let (s, signs) = (screen(2560, 1440), signs());
        let mut status = Status::new(s, Parts::default(), &signs, WIDE, None).expect("a status piece");
        let [x, w] = status.seen.spots.parts[1].1;
        status.step(&signs, Parts::default(), WIDE, Some([x + w / 2, status.top()]), true, None);
        assert_eq!(status.seen.hover, Some(Part::Signs));
        let (glass, kind) = (status.layer.glass.is_some(), kind());
        let [x, y, w, h] = [status.left() - from(&s), s.px(OVER), s.area[2] - s.px(AWAY) - status.left(), s.px(HIGH)];
        for page in ["dark", "bright", "white"] {
            let all = behind(&status.draw(), page, if glass { [x, y, w, h] } else { [0; 4] }, ROUND * s.scale, status.colours.tint);
            save(&folder.join(format!("{kind}status-{page}.bmp")), &all);
        }
    }
}
