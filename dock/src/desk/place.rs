//! Where the free widgets may lie on a screen: in its free part, one gap from each other, never over each other. All in pixels: left, top, width, height.
use super::{
    area,
    size::{Size, LEAST, MOST, SIZES},
    Home,
};
use crate::glass::Screen;

pub type Rect = [i32; 4];

/// Points between two widgets.
const GAP: f32 = 16.0;
/// From how far an edge pulls a widget to itself, and the steps where no edge is near.
const PULL: f32 = 36.0;
const STEP: f32 = 43.0;
/// From how far a pulled edge catches a ready size or the line of another widget.
const CATCH: u16 = 10;
/// What it costs to move one, in points of way: rather one far than two near.
const MOVE: f32 = 40.0;

/// The free part of one screen.
pub struct Ground {
    /// Left, top, right, bottom.
    area: [i32; 4],
    scale: f32,
    gap: i32,
    pull: i32,
    step: f32,
    cost: f32,
}

fn far(a: Rect, b: Rect) -> f32 {
    ((a[0] - b[0]) as f32).hypot((a[1] - b[1]) as f32)
}

impl Ground {
    pub fn of(s: &Screen) -> Ground {
        Ground { area: area(s), scale: s.scale, gap: s.px(GAP), pull: s.px(PULL), step: STEP * s.scale, cost: MOVE * s.scale }
    }

    fn holds(&self, [x, y, w, h]: Rect) -> bool {
        let [left, top, right, bottom] = self.area;
        x >= left && y >= top && x + w <= right && y + h <= bottom
    }

    /// Over each other, or nearer than the gap.
    fn hit(&self, a: Rect, b: Rect) -> bool {
        (0..2).all(|n| a[n] < b[n] + b[n + 2] + self.gap && b[n] < a[n] + a[n + 2] + self.gap)
    }

    /// The nearest place for it where nothing is. None when there is no room for one of this size.
    pub fn free_spot(&self, r: Rect, taken: &[Rect]) -> Option<Rect> {
        let sides = |n: usize| {
            let (least, most) = (self.area[n], self.area[n + 2] - r[n + 2]);
            let beside = taken.iter().flat_map(move |o| [o[n], o[n] + o[n + 2] - r[n + 2], o[n] + o[n + 2] + self.gap, o[n] - r[n + 2] - self.gap]);
            [r[n].min(most).max(least), least, most].into_iter().chain(beside).collect::<Vec<_>>()
        };
        let (xs, ys) = (sides(0), sides(1));
        let all = xs.iter().flat_map(|x| ys.iter().map(|y| [*x, *y, r[2], r[3]]));
        all.filter(|at| self.holds(*at) && !taken.iter().any(|o| self.hit(*at, *o))).min_by(|a, b| far(*a, r).total_cmp(&far(*b, r)))
    }

    /// The others step aside for `r`: which ones, and where to. Empty when nothing is in the way. None when that does not work, or when a bigger one
    /// would have to go for a smaller one.
    fn make_room(&self, r: Rect, others: &[Rect]) -> Option<Vec<(usize, Rect)>> {
        if !self.holds(r) {
            return None;
        }
        if !others.iter().any(|o| self.hit(r, *o)) {
            return Some(vec![]);
        }
        let sides = [(0, 1), (0, -1), (1, 1), (1, -1)].into_iter().filter_map(|(axis, way)| self.push(r, others, axis, way));
        let fair = |moved: &Vec<(usize, Rect)>| moved.iter().all(|(_, o)| o[2] * o[3] <= r[2] * r[3]);
        let cost = |moved: &Vec<(usize, Rect)>| moved.iter().map(|(n, to)| self.cost + far(others[*n], *to)).sum::<f32>();
        sides.chain(self.scatter(r, others)).filter(fair).min_by(|a, b| cost(a).total_cmp(&cost(b)))
    }

    /// Everything in the way goes in one direction, each one just past what it would hit.
    fn push(&self, r: Rect, others: &[Rect], axis: usize, way: i32) -> Option<Vec<(usize, Rect)>> {
        let mut order: Vec<usize> = (0..others.len()).collect();
        order.sort_by_key(|n| if way > 0 { others[*n][axis] } else { -others[*n][axis] - others[*n][axis + 2] });
        let (mut there, mut moved) = (vec![r], vec![]);
        for n in order {
            let mut at = others[n];
            // Each step goes past one that it will not meet again, so there are never more steps than widgets.
            while let Some(o) = there.iter().find(|o| self.hit(at, **o)) {
                at[axis] = if way > 0 { o[axis] + o[axis + 2] + self.gap } else { o[axis] - at[axis + 2] - self.gap };
            }
            if at != others[n] {
                moved.push((n, at));
            }
            if !self.holds(at) {
                return None;
            }
            there.push(at);
        }
        Some(moved)
    }

    /// Everything in the way goes to the free place that is nearest to it.
    fn scatter(&self, r: Rect, others: &[Rect]) -> Option<Vec<(usize, Rect)>> {
        let mut taken: Vec<Rect> = others.iter().copied().filter(|o| !self.hit(r, *o)).collect();
        taken.push(r);
        let mut moved = vec![];
        for (n, o) in others.iter().enumerate().filter(|(_, o)| self.hit(r, **o)) {
            let at = self.free_spot(*o, &taken)?;
            taken.push(at);
            moved.push((n, at));
        }
        Some(moved)
    }

    /// To the nearest edge, of the screen or of another widget, or else to the next step of the grid.
    pub fn snap(&self, r: Rect, others: &[Rect]) -> Rect {
        let side = |n: usize| {
            let (long, least) = (r[n + 2], self.area[n]);
            let most = (self.area[n + 2] - long).max(least);
            let at = r[n].clamp(least, most);
            let beside = others.iter().flat_map(|o| [o[n], o[n] + o[n + 2] - long, o[n] + o[n + 2] + self.gap, o[n] - long - self.gap]);
            let edge = [least, most].into_iter().chain(beside.filter(|v| (least..=most).contains(v))).min_by_key(|v| (v - at).abs());
            edge.filter(|v| (v - at).abs() <= self.pull).unwrap_or_else(|| {
                let grid = ((at - least) as f32 / self.step).round() * self.step;
                (least + grid.round() as i32).min(most)
            })
        };
        [side(0), side(1), r[2], r[3]]
    }

    /// The most whole points that fit into these pixels.
    fn points(&self, v: i32) -> u16 {
        let p = (v as f32 / self.scale).round().clamp(0.0, 9999.0);
        (if self.px(p as u16) > v { p - 1.0 } else { p }).max(0.0) as u16
    }

    fn px(&self, p: u16) -> i32 {
        (p as f32 * self.scale).round() as i32
    }

    /// Pulled larger or smaller. `edges` go with the mouse, which went `by`: -1 is the left or the upper one, 1 the right or the lower one. The edges opposite
    /// stay. It ends one gap before another widget and before the edge of the screen, and it catches ready sizes and the lines of others, unless it is `free`.
    /// It never gets larger than `largest`.
    pub fn pull(&self, mut r: Rect, size: Size, edges: [i32; 2], by: [i32; 2], largest: Size, others: &[Rect], free: bool) -> (Rect, Size) {
        let mut size = [size.0, size.1];
        for (n, way) in edges.into_iter().enumerate().filter(|e| e.1 != 0) {
            let (across, stays) = (1 - n, if way > 0 { r[n] } else { r[n] + r[n + 2] });
            let long = |edge: i32| (edge - stays) * way;
            let sides = |o: &Rect| if way > 0 { [o[n], o[n] + o[n + 2]] } else { [o[n] + o[n + 2], o[n]] };
            let ahead = |o: &&Rect| r[across] < o[across] + o[across + 2] + self.gap && o[across] < r[across] + r[across + 2] + self.gap;
            let stops = others.iter().filter(ahead).map(|o| long(sides(o)[0]) - self.gap).filter(|v| *v >= r[n + 2]);
            let most = stops.chain([long(self.area[if way > 0 { n + 2 } else { n }])]).min().map_or(MOST, |v| self.points(v)).clamp(LEAST, [largest.0, largest.1][n]);
            let at = self.points(r[n + 2] + by[n] * way).clamp(LEAST, most);
            let lines = others.iter().flat_map(|o| sides(o).map(|v| self.points(long(v))));
            let ready = SIZES.iter().map(|(s, ..)| [s.0, s.1][n]).chain([most]).chain(lines).filter(|v| (LEAST..=most).contains(v));
            size[n] = ready.filter(|v| !free && v.abs_diff(at) <= CATCH).min_by_key(|v| v.abs_diff(at)).unwrap_or(at);
            r[n + 2] = self.px(size[n]);
            r[n] = if way > 0 { stays } else { stays - r[n + 2] };
        }
        (r, Size(size[0], size[1]))
    }

    /// Put down here: where it goes, and which others step aside. Without that it takes the nearest free place. None when there is no room at all.
    pub fn put(&self, r: Rect, others: &[Rect]) -> Option<(Rect, Vec<(usize, Rect)>)> {
        let moved = self.make_room(r, others);
        moved.map(|moved| (r, moved)).or_else(|| Some((self.free_spot(r, others)?, vec![])))
    }
}

/// Where a widget is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// The index of the screen, and the place on it.
    On(usize, Rect),
    /// Its screen is not there. It waits, and comes back with the screen.
    Waits,
    /// The screen is too full now, for example while it is a small one for an evening.
    Full,
}

/// All widgets on the screens of now. Those that fit where their home is stay there, and only the others look for a place. No home changes by this.
pub fn layout(all: &[(Home, [f32; 2])], screens: &[(String, Screen)]) -> Vec<At> {
    let mut at: Vec<At> = all.iter().map(|(home, _)| if screens.iter().any(|s| s.0 == home.screen) { At::Full } else { At::Waits }).collect();
    for (n, (key, s)) in screens.iter().enumerate() {
        let (ground, mut taken, mut late) = (Ground::of(s), vec![], vec![]);
        for (i, (home, size)) in all.iter().enumerate().filter(|(_, (home, _))| home.screen == *key) {
            let r = home.on(s, *size);
            if ground.holds(r) && !taken.iter().any(|o| ground.hit(r, *o)) {
                taken.push(r);
                at[i] = At::On(n, r);
            } else {
                late.push((i, r));
            }
        }
        for (i, r) in late {
            if let Some(r) = ground.free_spot(r, &taken) {
                taken.push(r);
                at[i] = At::On(n, r);
            }
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::tile::Size;

    fn screen(area: [i32; 4], scale: f32) -> Screen {
        Screen { id: 1, area, scale }
    }

    fn sized(s: &Screen, size: Size, [x, y]: [i32; 2]) -> Rect {
        let [w, h] = size.points().map(|v| s.px(v));
        [x, y, w, h]
    }

    fn sound(s: &Screen, all: &[Rect], what: &str) {
        let ground = Ground::of(s);
        for (n, a) in all.iter().enumerate() {
            assert!(ground.holds(*a), "{what}: {a:?} leaves {:?}", ground.area);
            assert!(!all[..n].iter().any(|b| ground.hit(*a, *b)), "{what}: {a:?} is too near to one of {:?}", &all[..n]);
        }
    }

    #[test]
    fn after_1600_drops_nothing_lies_over_another_or_off_the_screen() {
        let kinds = [([0, 0, 1920, 1080], 1.0), ([0, 0, 2560, 1600], 1.5), ([-3840, -200, 0, 1960], 2.0), ([0, 0, 1366, 768], 1.25)];
        let mut seed = 7u32;
        let mut next = |most: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as i32 % most
        };
        for (area, scale) in kinds {
            let (s, mut all) = (screen(area, scale), vec![]);
            let (ground, mut aside, mut none) = (Ground::of(&s), 0, 0);
            for n in 0..400 {
                if all.len() > 7 || (!all.is_empty() && next(3) > 0) {
                    all.remove(next(all.len() as i32) as usize); // taken up, and put down again
                }
                let size = [Size::SMALL, Size::MEDIUM, Size::LARGE][next(3) as usize];
                let at = [area[0] - 200 + next(area[2] - area[0] + 400), area[1] - 200 + next(area[3] - area[1] + 400)];
                let r = ground.snap(sized(&s, size, at), &all);
                assert!(ground.holds(r), "the edge of the screen holds it");
                match ground.put(r, &all) {
                    Some((r, moved)) => {
                        aside += moved.len();
                        moved.into_iter().for_each(|(n, to)| all[n] = to);
                        all.push(r);
                    }
                    None => none += 1,
                }
                sound(&s, &all, &format!("drop {n} at {scale}"));
            }
            assert!(aside > 20, "the others step aside: {aside} at {scale}, no room {none}");
        }
    }

    #[test]
    fn pulled_it_catches_ready_sizes_and_stops_before_others() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let (ground, small) = (Ground::of(&s), [188, 200, 156, 156]);
        let pull = |edges, by, others: &[Rect], free| ground.pull(small, Size::SMALL, edges, by, Size(MOST, MOST), others, free);
        assert_eq!(pull([1, 0], [168, 50], &[], false), ([188, 200, 328, 156], Size::MEDIUM), "the height stays, the width catches");
        assert_eq!(pull([1, 0], [168, 50], &[], true), ([188, 200, 324, 156], Size(324, 156)), "with Alt it is exact");
        assert_eq!(pull([-1, -1], [-40, -60], &[], false), ([148, 140, 196, 216], Size(196, 216)), "the lower right corner stays");
        assert_eq!(pull([-1, 1], [400, -400], &[], true), ([280, 200, 64, 64], Size(64, 64)), "never smaller than that");
        assert_eq!(pull([-1, 0], [-900, 0], &[], false).0, [16, 200, 328, 156], "the edge of the screen");
        let other = [500, 300, 168, 168];
        assert_eq!(pull([1, 0], [900, 0], &[other], false).0, [188, 200, 296, 156], "one gap before the other one");
        assert_eq!(pull([0, 1], [0, 107], &[other], false).0, [188, 200, 156, 268], "the same lower edge as the other one");
        let (low, by) = (Size(MOST, Size::MEDIUM.1), [300, 300]);
        assert_eq!(ground.pull(small, Size::SMALL, [1, 1], by, low, &[], true), ([188, 200, 456, 156], Size(456, 156)), "one that says little gets only wider");
        assert_eq!(ground.pull(small, Size::SMALL, [0, -1], [0, -90], low, &[], false).0, small, "and its lower edge stays");
    }

    #[test]
    fn a_pulled_one_never_lies_over_another_at_any_scale() {
        let mut seed = 11u32;
        let mut next = |most: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as i32 % most
        };
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25] {
            let s = screen([-300, 100, 2900, 2100], scale);
            let ground = Ground::of(&s);
            let mut all: Vec<(Rect, Size)> = vec![];
            for _ in 0..5 {
                let taken: Vec<_> = all.iter().map(|w| w.0).collect();
                let at = sized(&s, Size::MINI, [next(3000), next(2000)]);
                all.extend(ground.free_spot(at, &taken).map(|r| (r, Size::MINI)));
            }
            for n in 0..400 {
                let i = next(all.len() as i32) as usize;
                let others: Vec<_> = all.iter().enumerate().filter(|o| o.0 != i).map(|o| o.1 .0).collect();
                let edges = [next(3) - 1, next(3) - 1];
                let (r, size) = ground.pull(all[i].0, all[i].1, edges, [next(1200) - 600, next(1200) - 600], Size(MOST, MOST), &others, n % 3 == 0);
                assert_eq!([r[2], r[3]], size.points().map(|v| s.px(v)), "the file says the same as the screen");
                all[i] = (r, size);
                sound(&s, &all.iter().map(|w| w.0).collect::<Vec<_>>(), &format!("pull {n} at {scale}"));
            }
        }
    }

    #[test]
    fn near_an_edge_it_goes_there_and_gaps_are_equal() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let ground = Ground::of(&s);
        let first = ground.snap(sized(&s, Size::MEDIUM, [30, 3]), &[]);
        assert_eq!(first, [16, 16, 328, 156], "the corner");
        assert_eq!(ground.snap(sized(&s, Size::SMALL, [376, 30]), &[first]), [360, 16, 156, 156], "beside it");
        assert_eq!(ground.snap(sized(&s, Size::SMALL, [178, 198]), &[first]), [188, 188, 156, 156], "below it, with the same right edge");
        assert_eq!(ground.snap(sized(&s, Size::MEDIUM, [1800, 1000]), &[first]), [1576, 836, 328, 156], "above the dock");
        let free = ground.snap(sized(&s, Size::SMALL, [900, 500]), &[first]);
        assert!((free[0] - 16) % 43 == 0 && (free[1] - 16) % 43 == 0, "on the grid: {free:?}");
        assert_eq!(ground.snap(free, &[first]), free, "and there it stays");
    }

    #[test]
    fn a_small_one_does_not_push_a_bigger_one_away() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let ground = Ground::of(&s);
        let big = sized(&s, Size::LARGE, [16, 16]);
        let (at, moved) = ground.put(sized(&s, Size::SMALL, [100, 100]), &[big]).unwrap();
        assert!(moved.is_empty() && !ground.hit(at, big));
        let (at, moved) = ground.put(big, &[sized(&s, Size::SMALL, [16, 16]), sized(&s, Size::SMALL, [200, 16])]).unwrap();
        assert_eq!((at, moved.len()), (big, 2), "both small ones go");
    }

    #[test]
    fn a_full_screen_has_no_room_and_says_so() {
        let s = screen([0, 0, 400, 480], 1.0);
        let big = sized(&s, Size::LARGE, [16, 16]);
        assert_eq!(Ground::of(&s).put(big, &[big]), None);
        assert_eq!(Ground::of(&screen([0, 0, 300, 200], 1.0)).put(big, &[]), None, "too small for any");
        let here = Ground::of(&screen([0, 0, 300, 200], 1.0)).snap(big, &[]);
        assert_eq!(here, big, "no crash when the widget is bigger than the screen");
    }

    fn home(screen: &str, far: [bool; 2], by: [f32; 2]) -> Home {
        Home { screen: screen.into(), name: "Screen".into(), far, by }
    }

    #[test]
    fn a_screen_taken_away_and_back_changes_nothing() {
        let (one, two) = (("one".to_string(), screen([0, 0, 1920, 1080], 1.0)), ("two".to_string(), screen([1920, 0, 4480, 1440], 1.5)));
        let all = [
            (home("one", [false, false], [16.0, 16.0]), Size::MEDIUM.points()),
            (home("two", [true, true], [16.0, 88.0]), Size::LARGE.points()),
            (home("two", [true, false], [16.0, 16.0]), Size::SMALL.points()),
        ];
        let both = [one.clone(), two.clone()];
        let before = layout(&all, &both);
        assert!(before.iter().all(|at| matches!(at, At::On(..))), "{before:?}");
        let alone = layout(&all, std::slice::from_ref(&one));
        assert_eq!(alone, [before[0], At::Waits, At::Waits], "they do not go to another screen");
        assert_eq!(layout(&all, &[]), [At::Waits; 3]);
        let small = [one, ("two".to_string(), screen([1920, 0, 2720, 600], 1.0))];
        let squeezed = layout(&all, &small);
        assert!(matches!(squeezed[1], At::On(1, _)) && squeezed[2] != At::Waits, "{squeezed:?}");
        assert_eq!(layout(&all, &both), before, "back again, each at its place");
    }

    #[test]
    fn on_a_smaller_screen_what_fits_stays_and_the_rest_looks_for_a_place() {
        let all: Vec<(Home, [f32; 2])> = (0..8).map(|n| (home("one", [false, false], [16.0 + 184.0 * n as f32, 16.0]), Size::SMALL.points())).collect();
        let s = screen([0, 0, 1000, 700], 1.0);
        let at = layout(&all, &[("one".to_string(), s)]);
        let there: Vec<Rect> = at.iter().filter_map(|a| if let At::On(0, r) = a { Some(*r) } else { None }).collect();
        assert_eq!(there.len(), 8, "{at:?}");
        sound(&s, &there, "small screen");
        assert_eq!((there[0], there[4]), ([16, 16, 156, 156], [752, 16, 156, 156]), "the first five are where they were");
        let tiny = layout(&all, &[("one".to_string(), screen([0, 0, 420, 300], 1.0))]);
        assert_eq!(tiny.iter().filter(|a| **a == At::Full).count(), 6, "two have room, the others wait: {tiny:?}");
    }
}
