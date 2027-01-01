//! What a free widget looks like: the first chosen value big, the others in rows beside it. It is solid, because a wallpaper can have any colour.
use crate::draw::{over, Picture, Words};
use crate::heat::{self, Heat};
use serde_json::Value;

/// The medium size, in points.
pub const SIZE: [f32; 2] = [352.0, 168.0];
const ROUND: f32 = 24.0;
const PAD: f32 = 16.0;
/// How wide the two sides are, and where the right one begins.
const LEFT: f32 = 136.0;
const RIGHT: f32 = 176.0;
const WIDE: f32 = 160.0;

/// What stands in the file for each of heat::PARTS.
const KEYS: [&str; heat::PARTS.len()] = ["cpu", "gpu", "ssd", "mem", "board"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Degrees,
    Use,
    Both,
}

/// One chosen value: the index in heat::PARTS, and what to tell of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chosen(pub usize, pub Mode);

impl Chosen {
    /// None for a value that this program cannot show. It stays in the file.
    pub fn read(v: &Value) -> Option<Chosen> {
        // shortcut: the hot spots and the free space are missing here, they come with the panel in which a person chooses the values
        let part = KEYS.iter().position(|key| v["k"] == *key)?;
        let mode = [("t", Mode::Degrees), ("u", Mode::Use), ("b", Mode::Both)].into_iter().find(|(name, _)| v["m"] == *name)?.1;
        Some(Chosen(part, mode))
    }
}

struct Look {
    solid: u32,
    line: u32,
    text: u32,
    /// For what is less important.
    soft: u32,
    track: u32,
    /// Cool, warm and too hot.
    zones: [u32; 3],
}

const DARK: Look = Look { solid: 0xff1c_1d22, line: 0x29f4_f5f7, text: 0xfff4_f5f7, soft: 0xffa5_a8b1, track: 0xff68_6c78, zones: [0xff5a_a9ff, 0xffff_b340, 0xffff_6961] };
const LIGHT: Look = Look { solid: 0xffff_ffff, line: 0x3317_181c, text: 0xff17_181c, soft: 0xff5f_636c, track: 0xffa9_aeb9, zones: [0xff17_69d6, 0xffa8_5a00, 0xffc9_281e] };

/// The picture and its scale. Everything is told in points.
struct Page {
    p: Picture,
    scale: f32,
}

impl Page {
    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    /// Words in the middle of a line that begins at `y` and is `high`. Gives back where they end.
    fn put(&mut self, w: &Words, x: i32, [y, high]: [f32; 2], colour: u32) -> i32 {
        let y = self.px(y) + (self.px(high) - w.h) / 2;
        w.draw(&mut self.p, x, y, colour);
        x + w.w
    }

    fn plain(&self, text: &str, most: i32) -> Words {
        Words::new(text, 13.0 * self.scale, most)
    }

    fn strong(&self, text: &str, most: i32) -> Words {
        Words::strong(text, 13.0 * self.scale, most, false)
    }

    fn bar(&mut self, share: f32, look: &Look, colour: u32) {
        let [x, y, w, h] = [PAD, 146.0, LEFT, 6.0].map(|v| self.px(v));
        self.p.round_box([x, y, w, h], h as f32 / 2.0, |_| look.track);
        let full = (w as f32 * share.clamp(0.0, 1.0)).round() as i32;
        if full > 0 {
            self.p.round_box([x, y, full.max(h), h], h as f32 / 2.0, |_| colour);
        }
    }
}

/// The medium widget. The first value is the big one, and there is room for four more.
pub fn draw(values: &[Chosen], heat: &Heat, light: bool, scale: f32) -> Picture {
    let look = if light { &LIGHT } else { &DARK };
    let [w, h] = SIZE.map(|v| (v * scale).round() as i32);
    let mut page = Page { p: Picture::new(w, h), scale };
    let (thin, round) = ((scale.round() as i32).max(1), ROUND * scale);
    page.p.round_box([0, 0, w, h], round, |_| over(look.solid, look.line, 1.0));
    page.p.round_box([thin, thin, w - 2 * thin, h - 2 * thin], round - thin as f32, |_| look.solid);
    // Without HWiNFO nobody knows any degrees. That is said once and big, and all values move to the right.
    let off = !heat.told() && values.first().is_some_and(|c| c.1 != Mode::Use);
    let (lead, rest) = if off { (None, values) } else { (values.first(), values.get(1..).unwrap_or_default()) };
    match lead {
        Some(c) => big(&mut page, *c, heat, look),
        None if off => {
            let (x, most) = (page.px(PAD), page.px(LEFT));
            page.put(&Words::strong("HWiNFO is off", 17.0 * scale, most, false), x, [16.0, 22.0], look.text);
            for (n, line) in ["Start it to see", "temperatures"].into_iter().enumerate() {
                page.put(&page.plain(line, most), x, [42.0 + 18.0 * n as f32, 18.0], look.soft);
            }
        }
        None => {}
    }
    rows(&mut page, &rest[..rest.len().min(4)], heat, look);
    page.p
}

/// The left side: name, big number, a line about it, and a bar.
fn big(page: &mut Page, Chosen(part, mode): Chosen, heat: &Heat, look: &Look) {
    let ((name, word, [_, hot]), [degrees, used], x, most) = (heat::PARTS[part], heat.now[part], page.px(PAD), page.px(LEFT));
    page.put(&page.strong(name, most), x, [16.0, 18.0], look.text);
    let (number, sign) = if mode == Mode::Use { (used, "%") } else { (degrees, "°") };
    let Some(number) = number else {
        page.put(&Words::strong("No reading", 17.0 * page.scale, most, false), x, [42.0, 22.0], look.text);
        let why = if mode == Mode::Use { ["Windows does not", "tell its use"] } else { ["HWiNFO does not", "send this value"] };
        for (n, line) in why.into_iter().enumerate() {
            page.put(&page.plain(line, most), x, [68.0 + 18.0 * n as f32, 18.0], look.soft);
        }
        return;
    };
    let zone = if mode == Mode::Use { 0 } else { heat::zone(part, number) };
    let (colour, soft) = if zone > 0 { (look.zones[zone], look.zones[zone]) } else { (look.text, look.soft) };
    let line = [38.0, 56.0];
    // Two points to the left: the big numbers have more air at their side than the small letters have.
    let end = page.put(&Words::strong(&number.to_string(), 56.0 * page.scale, most, true), page.px(PAD - 2.0), line, colour);
    // The small sign stands on the same line as the number: 0.41 of a size is from the middle of the letters down to there.
    let (size, down) = if mode == Mode::Use { (22.0, 0.41 * (56.0 - 22.0)) } else { (56.0, 0.0) };
    page.put(&Words::new(sign, size * page.scale, most), end, [line[0] + down, line[1]], soft);

    let line = [94.0, 18.0];
    if mode == Mode::Use {
        page.put(&page.plain(word, most), x, line, look.soft);
        return page.bar(number as f32 / 100.0, look, look.zones[0]);
    }
    let end = page.put(&page.strong(heat::ZONES[zone], most), x, line, look.zones[zone]);
    if let (Mode::Both, Some(used)) = (mode, used) {
        page.put(&page.plain(&format!(", {used}% {word}"), x + most - end), end, line, look.soft);
    }
    page.bar((number - 20) as f32 / (hot - 20) as f32, look, look.zones[zone]);
}

/// The right side: one line for each value, the name at the left and the number at the right.
fn rows(page: &mut Page, values: &[Chosen], heat: &Heat, look: &Look) {
    let (high, n) = (24.0, values.len() as f32);
    let room = SIZE[1] - 2.0 * PAD;
    // Four fill the height. Fewer stay together in the middle.
    let step = if values.len() == 4 { (room - high) / 3.0 } else { high + 8.0 };
    let top = PAD + (room - high - step * (n - 1.0)) / 2.0;
    let (left, right) = (page.px(RIGHT), page.px(RIGHT + WIDE));
    for (n, Chosen(part, mode)) in values.iter().copied().enumerate() {
        let (line, (name, word, _), [degrees, used]) = ([top + step * n as f32, high], heat::PARTS[part], heat.now[part]);
        // Without HWiNFO the use is all that anybody knows.
        let used = used.filter(|_| mode == Mode::Use || !heat.told());
        let (value, zone) = match (degrees.filter(|_| mode != Mode::Use), used) {
            (Some(d), _) => (page.strong(&format!("{d}°"), right - left), heat::zone(part, d)),
            (None, Some(u)) => (page.strong(&format!("{u}% {word}"), right - left), 0),
            (None, None) => (page.plain("No reading", right - left), 3),
        };
        let mut start = right - value.w;
        page.put(&value, start, line, match zone { 0 => look.text, 3 => look.soft, z => look.zones[z] });
        if let 1 | 2 = zone {
            // A sign too, for people who do not see the colour.
            start -= page.px(16.0);
            let (x, y) = (start as f32, page.px(line[0] + 6.0) as f32);
            let [a, b, c, mid] = [[6.0, 1.9], [10.5, 9.7], [1.5, 9.7], [6.0, 7.1]].map(|[dx, dy]| [x + dx * page.scale, y + dy * page.scale]);
            page.p.line(&[a, b, c, a, mid, b, mid, c], 3.0 * page.scale, look.zones[zone]);
        }
        page.put(&page.plain(name, start - left - page.px(8.0)), left, line, look.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heat::{tests::invented, Numbers};
    use serde_json::json;

    const ALL: [Chosen; 5] = [Chosen(0, Mode::Both), Chosen(1, Mode::Both), Chosen(2, Mode::Both), Chosen(3, Mode::Both), Chosen(4, Mode::Degrees)];
    const COOL: Numbers = [[Some(62), Some(11)], [Some(49), Some(3)], [Some(44), Some(2)], [Some(47), Some(58)], [Some(51), None]];
    const OFF: Numbers = [[None, Some(11)], [None; 2], [None, Some(2)], [None, Some(58)], [None; 2]];
    const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

    /// How well a colour can be read on another one, from 1 to 21 (WCAG).
    fn contrast(a: u32, b: u32) -> f32 {
        let bright = |c: u32| {
            [(16, 0.2126), (8, 0.7152), (0, 0.0722)].into_iter().fold(0.05, |sum, (s, part)| {
                let v = (c >> s & 255) as f32 / 255.0;
                sum + part * if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            })
        };
        let (a, b) = (bright(a), bright(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_text_can_be_read_in_dark_and_in_light() {
        for look in [&DARK, &LIGHT] {
            for colour in look.zones.into_iter().chain([look.text, look.soft]) {
                assert!(contrast(colour, look.solid) >= 4.5, "{colour:x} on {:x}: {}", look.solid, contrast(colour, look.solid));
            }
            assert!(contrast(look.track, look.solid) >= 2.0);
        }
    }

    #[test]
    fn only_known_values_are_read() {
        let read = |k: &str, m: &str| Chosen::read(&json!({"k": k, "m": m}));
        assert_eq!([read("cpu", "b"), read("ssd", "t"), read("mem", "u")], [Some(Chosen(0, Mode::Both)), Some(Chosen(2, Mode::Degrees)), Some(Chosen(3, Mode::Use))]);
        assert_eq!([read("fan", "t"), read("cpu", "x"), Chosen::read(&json!(7))], [None; 3]);
    }

    /// The columns (or, with `across` false, the rows) of a piece in which something stands on the ground colour.
    fn ink(p: &Picture, look: &Look, [x, y, w, h]: [i32; 4]) -> Option<[i32; 4]> {
        let on = |col: i32, row: i32| p.px[(row * p.w + col) as usize] != look.solid;
        let all = || (y..y + h).flat_map(|row| (x..x + w).map(move |col| (col, row))).filter(|(col, row)| on(*col, *row));
        Some([all().map(|a| a.0).min()?, all().map(|a| a.1).min()?, all().map(|a| a.0).max()?, all().map(|a| a.1).max()?])
    }

    #[test]
    fn nothing_leaves_its_side_or_touches_the_edge() {
        let most: Numbers = [[Some(150), Some(100)], [Some(150), Some(100)], [Some(150), Some(100)], [Some(150), Some(100)], [Some(150), None]];
        for (scale, light) in SCALES.into_iter().flat_map(|s| [(s, false), (s, true)]) {
            let look = if light { &LIGHT } else { &DARK };
            let px = |v: f32| (v * scale).round() as i32;
            for (now, first) in [COOL, OFF, most, [[None; 2]; 5]].into_iter().flat_map(|now| (0..5).map(move |n| (now, n))) {
                for mode in [Mode::Both, Mode::Use] {
                    let values: Vec<Chosen> = (0..5).map(|n| Chosen((n + first) % 5, mode)).collect();
                    let p = draw(&values, &invented(now), light, scale);
                    assert_eq!([p.w, p.h], [px(352.0), px(168.0)]);
                    let edge = px(4.0);
                    let [left, top, right, bottom] = ink(&p, look, [px(24.0), edge, p.w - px(48.0), p.h - 2 * edge]).expect("something to see");
                    assert!(top >= px(14.0) && bottom <= p.h - px(14.0), "{now:?} {first} {mode:?} at {scale}: {top} to {bottom}");
                    assert!(left >= px(12.0) && right <= p.w - px(15.0));
                    assert_eq!(ink(&p, look, [px(153.0), edge, px(22.0), p.h - 2 * edge]), None, "{now:?} {first} {mode:?} at {scale}: between the two sides");
                }
            }
        }
    }

    #[test]
    fn no_text_is_cut_off() {
        // A text that is cut ends with three dots. So with more room it would be wider.
        for scale in SCALES {
            let px = |v: f32| (v * scale).round() as i32;
            let (plain, strong) = (|t: &str| Words::new(t, 13.0 * scale, 9999).w, |t: &str| Words::strong(t, 13.0 * scale, 9999, false).w);
            for ((name, word, _), zone) in heat::PARTS.into_iter().flat_map(|part| heat::ZONES.map(|zone| (part, zone))) {
                assert!(plain(name) + px(8.0) + strong(&format!("100% {word}")).max(px(16.0) + strong("150°")) <= px(WIDE), "{name} at {scale}");
                assert!(strong(name) <= px(LEFT) && strong(zone) + plain(&format!(", 100% {word}")) <= px(LEFT), "{name}, {zone} at {scale}");
            }
            assert!(Words::strong("150", 56.0 * scale, 9999, true).w + Words::new("°", 56.0 * scale, 9999).w <= px(LEFT + 2.0), "three digits at {scale}");
            assert!(["HWiNFO is off", "No reading"].iter().all(|t| Words::strong(t, 17.0 * scale, 9999, false).w <= px(LEFT)));
        }
    }

    #[test]
    fn warm_is_told_by_more_than_the_colour() {
        let (cool, warm) = (invented(COOL), invented([COOL[0], [Some(78), Some(3)], COOL[2], COOL[3], COOL[4]]));
        for scale in SCALES {
            let row = [176.0, 16.0, 160.0, 24.0].map(|v: f32| (v * scale).round() as i32);
            let width = |heat: &Heat| {
                let p = draw(&ALL, heat, false, scale);
                (row[0]..row[0] + row[2]).filter(|x| ink(&p, &DARK, [*x, row[1], 1, row[3]]).is_some()).count()
            };
            assert!(width(&warm) >= width(&cool) + (8.0 * scale) as usize, "the triangle before the number, at {scale}");
            let p = draw(&ALL, &warm, false, scale);
            // Between two full pixels of a row nothing may shine through.
            let left = row[0] + row[2] - Words::strong("78°", 13.0 * scale, 999, false).w - (16.0 * scale).round() as i32;
            let full = |x: i32, y: i32| p.px[(y * p.w + x) as usize] >> 8 & 255 >= (DARK.zones[1] >> 8 & 255) - 16; // green: 29 on the ground, 179 when full
            let holes = (row[1]..row[1] + row[3]).filter(|y| {
                let on: Vec<i32> = (left..left + (13.0 * scale) as i32).filter(|x| full(*x, *y)).collect();
                on.last().is_some_and(|last| last - on[0] + 1 != on.len() as i32)
            });
            assert!((left..left + (13.0 * scale) as i32).any(|x| full(x, row[1] + row[3] / 2)), "this is where it is, at {scale}");
            assert_eq!(holes.count(), 0, "the triangle is full, at {scale}");
        }
    }

    #[test]
    fn the_corners_are_open_and_an_empty_choice_is_no_crash() {
        for values in [&[][..], &ALL[..1], &ALL[..3]] {
            let p = draw(values, &Heat::default(), true, 1.5);
            assert_eq!([p.px[0], p.px[p.w as usize - 1], p.px[p.px.len() - 1]], [0; 3], "the wallpaper is seen there");
            assert_eq!(p.px[(p.h / 2 * p.w + p.w - 4) as usize], LIGHT.solid);
        }
    }

    /// PICS=folder, and SystemUsesLightTheme=1 for the light ones. One picture for each scale, all cases below each other, on the colours of a wallpaper.
    #[test]
    #[ignore]
    fn pictures_of_the_tile() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let light = std::env::var("SystemUsesLightTheme").is_ok_and(|v| v == "1");
        let hot: Numbers = [[Some(82), Some(64)], [Some(86), Some(97)], COOL[2], [Some(72), Some(58)], COOL[4]];
        let most: Numbers = [[Some(104), Some(100)], [Some(100), Some(100)], [Some(71), Some(100)], [Some(80), Some(99)], [Some(100), None]];
        let missing: Numbers = [[None, Some(14)], [Some(47), None], [None; 2], COOL[3], [None; 2]];
        let board = [ALL[4], ALL[0], ALL[1]];
        let busy = [Chosen(0, Mode::Use), Chosen(3, Mode::Use), ALL[2]];
        let cases: [(&[Chosen], Numbers); 8] = [(&ALL, COOL), (&ALL, hot), (&ALL, most), (&ALL, OFF), (&ALL, missing), (&board, COOL), (&busy, COOL), (&ALL[..1], COOL)];
        for scale in [1.0, 1.5, 2.0] {
            let [w, h, gap] = [SIZE[0], SIZE[1], 16.0].map(|v| (v * scale) as i32);
            let mut all = Picture::new(2 * w + 3 * gap, 4 * h + 5 * gap);
            let (wide, high) = (all.w, all.h);
            all.px.iter_mut().enumerate().for_each(|(n, c)| *c = 0xff00_0000 | (90 + n as i32 % wide * 120 / wide) as u32 * 0x1_0000 | (130 - n as i32 / wide * 60 / high) as u32 * 0x101);
            for (n, (values, now)) in cases.iter().enumerate() {
                all.put(&draw(values, &invented(*now), light, scale), gap + n as i32 % 2 * (w + gap), gap + n as i32 / 2 * (h + gap));
            }
            crate::glass::tests::save(&folder.join(format!("tile-{}.bmp", (scale * 100.0) as i32)), &all);
        }
    }
}
