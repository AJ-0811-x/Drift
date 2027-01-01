//! From nodes to boxes. The width comes first and goes from the parent to its kids, then the height follows from the width.
//! Every length is scaled and rounded before anything is added up, so equal gaps stay equal and lines are sharp at every scaling.
use crate::{
    node::*,
    text::{line, Fonts},
    tree::{kids, Item, What},
};

/// A box in whole pixels of the real screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn has(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn moved(self, x: f32, y: f32) -> Rect {
        Rect { x: self.x + x, y: self.y + y, ..self }
    }
    /// Smaller on each side, or larger when it is below 0.
    pub fn inset(self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, (self.w - 2.0 * by).max(0.0), (self.h - 2.0 * by).max(0.0))
    }
    /// What is in both. Without width or height when there is nothing.
    pub fn cut(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    pub fn empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    /// A box of this size in the middle of it, on whole pixels.
    pub fn centred(&self, w: f32, h: f32) -> Rect {
        Rect::new(self.x + ((self.w - w) / 2.0).round(), self.y + ((self.h - h) / 2.0).round(), w, h)
    }
}

/// Sizes of the controls, for a screen at 100 %.
pub(crate) const HIGH: f32 = 32.0;
/// Left and right of the words on a button.
pub(crate) const SIDE: f32 = 14.0;
pub(crate) const SIGN: f32 = 16.0;
/// The icon beside words.
pub(crate) const SMALL_SIGN: f32 = 14.0;
pub(crate) const GAP: f32 = 8.0;
pub(crate) const SWITCH: (f32, f32) = (40.0, 24.0);
pub(crate) const CHEVRON: f32 = 10.0;
/// Around the words in a list or a field.
pub(crate) const INSET: f32 = 10.0;

pub(crate) struct Lays<'a> {
    pub items: &'a mut [Item],
    pub fonts: &'a Fonts,
    pub scale: f32,
}

/// A part of a row or a column while the space is shared.
struct Part {
    size: f32,
    /// Its part of the free space. 0: it keeps its size.
    share: f32,
    min: f32,
    max: f32,
    /// It becomes smaller when there is not enough room.
    gives: bool,
}

/// Gives each part its size, in whole pixels that add up exactly.
fn split(parts: &mut [Part], space: f32) {
    let kept: f32 = parts.iter().filter(|p| p.share == 0.0).map(|p| p.size).sum();
    if kept > space {
        // The widest gives first: a short word beside a long title stays whole.
        for p in parts.iter_mut().filter(|p| p.share == 0.0 && p.gives) {
            (p.share, p.max) = (1.0, p.size);
        }
    }
    let mut free = space - parts.iter().filter(|p| p.share == 0.0).map(|p| p.size).sum::<f32>();
    let mut unit;
    loop {
        unit = free.max(0.0) / parts.iter().map(|p| p.share).sum::<f32>().max(0.001);
        // Whoever would leave its limits gets the limit, and the others share again what is left.
        let over = parts.iter().position(|p| p.share > 0.0 && p.share * unit > p.max);
        let Some(n) = over.or_else(|| parts.iter().position(|p| p.share > 0.0 && p.share * unit < p.min)) else { break };
        let p = &mut parts[n];
        (p.size, p.share) = (if over.is_some() { p.max } else { p.min }, 0.0);
        free -= p.size;
    }
    let (mut at, mut given) = (0.0, 0.0);
    for p in parts.iter_mut().filter(|p| p.share > 0.0) {
        at += p.share * unit;
        p.size = f32::round(at - given);
        given += p.size;
    }
}

/// Where the parts start, for the space that is left.
fn starts(sizes: impl ExactSizeIterator<Item = f32> + Clone, space: f32, gap: f32, along: Align) -> Vec<f32> {
    let n = sizes.len();
    let free = space - sizes.clone().sum::<f32>() - gap * n.saturating_sub(1) as f32;
    let mut at = match along {
        Align::Centre => (free.max(0.0) / 2.0).round(),
        Align::End => free.max(0.0),
        _ => 0.0,
    };
    let mut all = Vec::with_capacity(n);
    for (k, size) in sizes.enumerate() {
        let more = if along == Align::Spread && n > 1 { (free.max(0.0) * k as f32 / (n - 1) as f32).round() } else { 0.0 };
        all.push(at + more);
        at += size + gap;
    }
    all
}

impl Lays<'_> {
    pub fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Left, top, right, bottom.
    fn pads(&self, i: usize) -> [f32; 4] {
        self.items[i].lay.pad.map(|p| self.px(p))
    }

    fn limit(&self, v: f32, min: f32, max: f32) -> f32 {
        v.min(if max > 0.0 { self.px(max) } else { f32::INFINITY }).max(self.px(min))
    }

    fn list(&self, i: usize) -> Vec<usize> {
        kids(self.items, i).collect()
    }

    /// How wide it wants to be when nothing stops it.
    pub fn wide(&self, i: usize) -> f32 {
        if let Some(w) = self.items[i].wide.get() {
            return w;
        }
        let lay = self.items[i].lay;
        let w = match (lay.width, lay.height) {
            (Len::Fix(w), _) => self.px(w),
            (_, Len::Fix(h)) if lay.ratio > 0.0 => (self.px(h) * lay.ratio).round(),
            _ => self.natural(i),
        };
        let w = self.limit(w, lay.min_width, lay.max_width);
        self.items[i].wide.set(Some(w));
        w
    }

    fn natural(&self, i: usize) -> f32 {
        let (all, pad, gap) = (self.list(i), self.pads(i), self.px(self.items[i].lay.gap));
        let sides = pad[0] + pad[2];
        let words = |s: &str, style| self.fonts.words(s, style, self.scale, f32::INFINITY, 1, false).w;
        let widest = |all: &[String]| all.iter().map(|s| words(s, Style::Body)).fold(0.0, f32::max);
        sides
            + match &self.items[i].what {
                What::Row | What::Wrap => all.iter().map(|k| self.wide(*k)).sum::<f32>() + gap * all.len().saturating_sub(1) as f32,
                What::Text { text, style, .. } if text.contains('\n') => text.lines().map(|l| words(l, *style)).fold(0.0, f32::max),
                What::Text { text, style, .. } => words(text, *style),
                What::Icon { size, .. } => self.px(*size),
                What::Button { text, icon, .. } if text.is_empty() && icon.is_some() => self.px(HIGH),
                What::Button { text, icon, how } => {
                    let sign = if icon.is_some() { self.px(SMALL_SIGN) + self.px(GAP) } else { 0.0 };
                    2.0 * self.px(SIDE) + sign + words(text, if *how == How::Main { Style::Strong } else { Style::Body })
                }
                What::Switch(_) => self.px(SWITCH.0),
                What::Slider(_) | What::Bar(_) => self.px(160.0),
                What::Select { all, .. } => widest(all) + 2.0 * self.px(INSET) + self.px(GAP) + self.px(CHEVRON),
                What::Choice { all, .. } => (widest(all) + 2.0 * self.px(SIDE)) * all.len() as f32 + 2.0 * self.px(2.0),
                What::Field { .. } => self.px(200.0),
                What::Ring(_) => self.px(20.0),
                What::Grid(min) => self.px(*min).max(all.iter().map(|k| self.wide(*k)).fold(0.0, f32::max)),
                What::Column | What::Pile | What::Scroll | What::Picture(_) => {
                    all.iter().filter(|k| self.items[**k].lay.at.is_none()).map(|k| self.wide(*k)).fold(0.0, f32::max)
                }
            }
    }

    /// How high it is at this width.
    pub fn tall(&self, i: usize, w: f32) -> f32 {
        match self.items[i].tall.get() {
            Some((at, h)) if at == w => return h,
            _ => {}
        }
        let lay = self.items[i].lay;
        let h = match lay.height {
            Len::Fix(h) => self.px(h),
            _ if lay.ratio > 0.0 => (w / lay.ratio).round(),
            _ => self.high(i, w),
        };
        let h = self.limit(h, lay.min_height, lay.max_height);
        self.items[i].tall.set(Some((w, h)));
        h
    }

    fn high(&self, i: usize, w: f32) -> f32 {
        let (all, pad, gap) = (self.list(i), self.pads(i), self.px(self.items[i].lay.gap));
        let w = (w - pad[0] - pad[2]).max(0.0);
        let highest = |sizes: &[(usize, f32)]| sizes.iter().map(|(k, w)| self.tall(*k, *w)).fold(0.0, f32::max);
        pad[1]
            + pad[3]
            + match &self.items[i].what {
                What::Row => highest(&self.widths(i, w)),
                What::Column => all.iter().map(|k| self.tall(*k, self.across(i, *k, w))).sum::<f32>() + gap * all.len().saturating_sub(1) as f32,
                What::Wrap => self.lines(i, w).iter().map(|l| highest(l) + gap).sum::<f32>() - gap.min(if all.is_empty() { 0.0 } else { gap }),
                What::Grid(min) => {
                    let (n, wide) = self.columns(*min, w, gap);
                    let rows: f32 = all.chunks(n).map(|r| highest(&r.iter().map(|k| (*k, wide)).collect::<Vec<_>>()) + gap).sum();
                    (rows - gap).max(0.0)
                }
                What::Text { text, style, lines, .. } => {
                    let set = self.fonts.words(text, *style, self.scale, w, *lines, false);
                    line(*style, self.scale) * if *lines > 0 { set.lines.min(*lines) } else { set.lines } as f32
                }
                What::Icon { size, .. } => self.px(*size),
                What::Button { .. } | What::Slider(_) | What::Select { .. } | What::Choice { .. } | What::Field { .. } => self.px(HIGH),
                What::Switch(_) => self.px(SWITCH.1),
                What::Bar(_) => self.px(4.0),
                What::Ring(_) => w.min(self.px(20.0)),
                What::Pile | What::Scroll | What::Picture(_) => {
                    let sizes: Vec<_> = all.iter().filter(|k| self.items[**k].lay.at.is_none()).map(|k| (*k, w)).collect();
                    highest(&sizes)
                }
            }
    }

    /// How wide the kids of a row are when it has this much room inside.
    fn widths(&self, i: usize, space: f32) -> Vec<(usize, f32)> {
        let (all, gap) = (self.list(i), self.px(self.items[i].lay.gap));
        let mut parts: Vec<Part> = all.iter().map(|k| {
            let lay = self.items[*k].lay;
            let share = if let Len::Rest(n) = lay.width { n.max(0.001) } else { 0.0 };
            let gives = lay.width == Len::Auto && !matches!(self.items[*k].what, What::Icon { .. } | What::Button { .. } | What::Switch(_) | What::Choice { .. } | What::Ring(_));
            Part { size: self.wide(*k), share, min: self.limit(0.0, lay.min_width, 0.0), max: self.limit(f32::INFINITY, 0.0, lay.max_width), gives }
        }).collect();
        split(&mut parts, space - gap * all.len().saturating_sub(1) as f32);
        all.into_iter().zip(parts.iter().map(|p| p.size)).collect()
    }

    /// How wide a kid of a column is.
    fn across(&self, i: usize, kid: usize, space: f32) -> f32 {
        let lay = self.items[kid].lay;
        let full = matches!(lay.width, Len::Rest(_)) || lay.width == Len::Auto && self.items[i].lay.across == Align::Spread;
        if full { self.limit(space, lay.min_width, lay.max_width) } else if let Len::Fix(_) = lay.width { self.wide(kid) } else { self.wide(kid).min(space) }
    }

    /// The kids of a `Wrap` on their lines.
    fn lines(&self, i: usize, space: f32) -> Vec<Vec<(usize, f32)>> {
        let gap = self.px(self.items[i].lay.gap);
        let (mut lines, mut at) = (vec![vec![]], 0.0);
        for k in self.list(i) {
            let w = self.wide(k).min(space);
            if at > 0.0 && at + w > space {
                lines.push(vec![]);
                at = 0.0;
            }
            lines.last_mut().unwrap().push((k, w));
            at += w + gap;
        }
        lines
    }

    /// How many columns of a grid fit, and how wide each is.
    fn columns(&self, min: f32, w: f32, gap: f32) -> (usize, f32) {
        let n = ((w + gap) / (self.px(min) + gap).max(1.0)).floor().clamp(1.0, 1000.0);
        (n as usize, ((w - gap * (n - 1.0)) / n).floor().max(0.0))
    }

    /// Puts it into this box, and its kids into their places.
    pub fn place(&mut self, i: usize, r: Rect) {
        self.items[i].rect = r;
        let (lay, all, pad) = (self.items[i].lay, self.list(i), self.pads(i));
        let gap = self.px(lay.gap);
        let inner = Rect::new(r.x + pad[0], r.y + pad[1], (r.w - pad[0] - pad[2]).max(0.0), (r.h - pad[1] - pad[3]).max(0.0));
        let beside = |me: &mut Self, sizes: &[(usize, f32)], line: Rect| {
            let xs = starts(sizes.iter().map(|s| s.1), line.w, gap, lay.along);
            for ((k, w), x) in sizes.iter().zip(xs) {
                let (y, h) = me.stand(*k, *w, line.h, lay.across);
                me.place(*k, Rect::new(line.x + x, line.y + y, *w, h));
            }
        };
        match self.items[i].what {
            What::Row => {
                let sizes = self.widths(i, inner.w);
                beside(self, &sizes, inner);
            }
            What::Column => {
                let sizes: Vec<_> = all.iter().map(|k| (*k, self.across(i, *k, inner.w))).collect();
                let mut parts: Vec<Part> = sizes.iter().map(|(k, w)| {
                    let l = self.items[*k].lay;
                    let share = if let Len::Rest(n) = l.height { n.max(0.001) } else { 0.0 };
                    Part { size: self.tall(*k, *w), share, min: self.limit(0.0, l.min_height, 0.0), max: self.limit(f32::INFINITY, 0.0, l.max_height), gives: false }
                }).collect();
                split(&mut parts, inner.h - gap * all.len().saturating_sub(1) as f32);
                let ys = starts(parts.iter().map(|p| p.size), inner.h, gap, lay.along);
                for (((k, w), p), y) in sizes.iter().zip(&parts).zip(ys) {
                    let x = match lay.across {
                        Align::Centre => ((inner.w - w) / 2.0).round().max(0.0),
                        Align::End => (inner.w - w).max(0.0),
                        _ => 0.0,
                    };
                    self.place(*k, Rect::new(inner.x + x, inner.y + y, *w, p.size));
                }
            }
            What::Wrap => {
                let mut y = inner.y;
                for l in self.lines(i, inner.w) {
                    let h = l.iter().map(|(k, w)| self.tall(*k, *w)).fold(0.0, f32::max);
                    beside(self, &l, Rect::new(inner.x, y, inner.w, h));
                    y += h + gap;
                }
            }
            What::Grid(min) => {
                let (n, w) = self.columns(min, inner.w, gap);
                // The last column ends exactly at the right edge: what is left over goes into the gaps, one pixel here and there.
                let step = if n > 1 { (inner.w - w) / (n - 1) as f32 } else { 0.0 };
                let mut y = inner.y;
                for row in all.chunks(n) {
                    let h = row.iter().map(|k| self.tall(*k, w)).fold(0.0, f32::max);
                    for (c, k) in row.iter().enumerate() {
                        self.place(*k, Rect::new(inner.x + (c as f32 * step).round(), y, w, h));
                    }
                    y += h + gap;
                }
            }
            What::Scroll => {
                for k in all {
                    let h = self.tall(k, inner.w).max(inner.h);
                    self.place(k, Rect::new(inner.x, inner.y, inner.w, h));
                }
            }
            // On top of each other. Anything else that has kids does the same.
            _ => {
                for k in all {
                    let l = self.items[k].lay;
                    let b = l.at.map_or(inner, |[left, top, right, bottom]| {
                        let (x, y) = ((left * inner.w).round(), (top * inner.h).round());
                        Rect::new(inner.x + x, inner.y + y, ((right * inner.w).round() - x).max(0.0), ((bottom * inner.h).round() - y).max(0.0))
                    });
                    let w = if let Len::Fix(_) = l.width { self.wide(k) } else { self.limit(b.w, l.min_width, l.max_width) };
                    let h = if matches!(l.height, Len::Fix(_)) || l.ratio > 0.0 { self.tall(k, w) } else { self.limit(b.h, l.min_height, l.max_height) };
                    let put = |space: f32, size: f32, how| match how {
                        Align::Centre => ((space - size) / 2.0).round(),
                        Align::End => space - size,
                        _ => 0.0,
                    };
                    self.place(k, Rect::new(b.x + put(b.w, w, lay.along), b.y + put(b.h, h, lay.across), w, h));
                }
            }
        }
    }

    /// Where a kid of a row starts below the upper edge of its line, and how high it is.
    fn stand(&self, kid: usize, w: f32, line: f32, across: Align) -> (f32, f32) {
        let lay = self.items[kid].lay;
        if matches!(lay.height, Len::Rest(_)) || lay.height == Len::Auto && lay.ratio == 0.0 && across == Align::Spread {
            return (0.0, self.limit(line, lay.min_height, lay.max_height));
        }
        let h = self.tall(kid, w);
        match across {
            Align::Centre => (((line - h) / 2.0).round(), h),
            Align::End => (line - h, h),
            _ => (0.0, h),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::flat;

    /// The boxes of all nodes that have a key.
    fn boxes(node: Node<()>, w: f32, h: f32, scale: f32) -> impl Fn(&str) -> Rect {
        let (mut items, fonts) = (vec![], Fonts::new().unwrap());
        flat(node, 0, &mut items, &mut vec![]);
        Lays { items: &mut items, fonts: &fonts, scale }.place(0, Rect::new(0.0, 0.0, (w * scale).round(), (h * scale).round()));
        move |key| items.iter().find(|i| i.key == key).unwrap_or_else(|| panic!("no {key}")).rect
    }
    fn thing(key: &str) -> Node<()> {
        row([]).key(key)
    }

    #[test]
    fn a_row_gives_the_rest_to_who_wants_it_and_loses_no_pixel() {
        let b = boxes(row([thing("a").width(100.0), thing("b").wide(), thing("c").wide(), thing("d").wide()]).gap(8.0).pads(16.0, 0.0), 500.0, 48.0, 1.25);
        // 625 wide, 20 at each side, three gaps of 10, "a" has 125: 430 are left for three
        assert_eq!([b("b").w, b("c").w, b("d").w], [143.0, 144.0, 143.0]);
        assert_eq!((b("a").x, b("d").right()), (20.0, 605.0));
        assert!(b("b").x == b("a").right() + 10.0 && b("c").x == b("b").right() + 10.0);
    }

    #[test]
    fn a_long_text_gives_way_and_a_button_keeps_its_words() {
        let b = boxes(row([text("A very long name of a wallpaper that never ends, and then some more").key("name"), button("Set as wallpaper", How::Main, ()).key("do")]).gap(8.0), 300.0, 32.0, 1.0);
        assert_eq!(b("do").right(), 300.0);
        assert!(b("do").w > 120.0 && b("name").w == 300.0 - 8.0 - b("do").w);
        let b = boxes(row([text("Short").key("a"), text("A very long name of a wallpaper that never ends").key("b")]).gap(8.0), 200.0, 32.0, 1.0);
        assert!(b("a").w > 30.0 && b("a").w < 40.0, "the short word stays whole: {:?}", b("a"));
        assert_eq!(b("b").right(), 200.0);
    }

    #[test]
    fn cards_of_a_grid_are_equal_and_end_at_the_right_edge() {
        for (w, scale) in [(1000.0, 1.0), (1013.0, 1.25), (777.0, 1.5), (333.0, 2.0)] {
            let b = boxes(grid(260.0, (0..9).map(|n| thing(&n.to_string()).ratio(1.6))).gap(16.0), w, 900.0, scale);
            let n = ((w + 16.0) / 276.0_f32).floor() as usize;
            assert_eq!(b(&(n - 1).to_string()).right(), (w * scale).round(), "at {w} and {scale}");
            assert!((1..9).all(|k| (b(&k.to_string()).w, b(&k.to_string()).h) == (b("0").w, b("0").h)));
            assert_eq!(b(&n.to_string()).y, b("0").h + (16.0 * scale).round(), "the next row starts one gap below");
        }
    }

    #[test]
    fn limits_count_for_what_shares_the_rest() {
        let b = boxes(row([thing("a").wide().max_width(100.0), thing("b").wide()]), 500.0, 10.0, 1.0);
        assert_eq!((b("a").w, b("b").w), (100.0, 400.0));
        let b = boxes(column([thing("a").high().min_height(300.0), thing("b").high()]), 10.0, 400.0, 1.0);
        assert_eq!((b("a").h, b("b").h), (300.0, 100.0));
        let b = boxes(column([thing("a").wide().max_width(720.0).height(10.0)]).across(Align::Centre), 1000.0, 400.0, 1.0);
        assert_eq!((b("a").x, b("a").w), (140.0, 720.0));
    }

    #[test]
    fn a_pile_puts_each_kid_where_it_belongs() {
        let b = boxes(pile([thing("all"), thing("part").at(0.5, 0.0, 1.0, 0.25), column([thing("corner").size(32.0, 32.0)]).along(Align::End).across(Align::End).pad(8.0)]), 400.0, 200.0, 1.0);
        assert_eq!(b("all"), Rect::new(0.0, 0.0, 400.0, 200.0));
        assert_eq!(b("part"), Rect::new(200.0, 0.0, 200.0, 50.0));
        assert_eq!(b("corner"), Rect::new(360.0, 160.0, 32.0, 32.0));
    }

    #[test]
    fn a_wrap_starts_a_new_line_where_the_width_ends() {
        let b = boxes(wrap((0..5).map(|n| thing(&n.to_string()).size(90.0, 20.0))).gap(10.0), 290.0, 100.0, 1.0);
        assert_eq!((b("2").x, b("2").y), (200.0, 0.0), "three fit exactly");
        assert_eq!((b("3").x, b("3").y), (0.0, 30.0));
    }

    #[test]
    fn no_room_at_all_is_no_reason_to_crash() {
        for (w, h) in [(0.0, 0.0), (1.0, 1.0), (30.0, 5.0)] {
            let b = boxes(
                column([row([text("Words").key("t"), space(), button("Do it", How::Main, ())]).pad(16.0).gap(8.0), scroll(grid(260.0, [thing("c").ratio(1.6)]).pad(24.0), None), wrap([thing("w").width(100.0)])]),
                w, h, 1.5,
            );
            for r in [b("t"), b("c"), b("w")] {
                assert!(r.w >= 0.0 && r.h >= 0.0 && r.x.is_finite() && r.y.is_finite(), "{r:?}");
            }
        }
    }
}
