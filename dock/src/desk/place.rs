//! Where the free widgets may lie on a screen: in its free part, one gap from each other, never over each other. All in pixels: left, top, width, height.
use super::{area, Home};
use crate::glass::Screen;

pub type Rect = [i32; 4];

/// Points between two widgets.
const GAP: f32 = 16.0;
/// From how far an edge pulls a widget to itself, and the steps where no edge is near.
const PULL: f32 = 36.0;
const STEP: f32 = 46.0;
/// What it costs to move one, in points of way: rather one far than two near.
const MOVE: f32 = 40.0;

/// The free part of one screen.
pub struct Ground {
    /// Left, top, right, bottom.
    area: [i32; 4],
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
        Ground { area: area(s), gap: s.px(GAP), pull: s.px(PULL), step: STEP * s.scale, cost: MOVE * s.scale }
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
                let size = [Size::Small, Size::Medium, Size::Large][next(3) as usize];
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
    fn near_an_edge_it_goes_there_and_gaps_are_equal() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let ground = Ground::of(&s);
        let first = ground.snap(sized(&s, Size::Medium, [30, 3]), &[]);
        assert_eq!(first, [16, 16, 352, 168], "the corner");
        assert_eq!(ground.snap(sized(&s, Size::Small, [400, 30]), &[first]), [384, 16, 168, 168], "beside it");
        assert_eq!(ground.snap(sized(&s, Size::Small, [190, 210]), &[first]), [200, 200, 168, 168], "below it, with the same right edge");
        assert_eq!(ground.snap(sized(&s, Size::Medium, [1800, 1000]), &[first]), [1552, 824, 352, 168], "above the dock");
        let free = ground.snap(sized(&s, Size::Small, [900, 500]), &[first]);
        assert!((free[0] - 16) % 46 == 0 && (free[1] - 16) % 46 == 0, "on the grid: {free:?}");
        assert_eq!(ground.snap(free, &[first]), free, "and there it stays");
    }

    #[test]
    fn a_small_one_does_not_push_a_bigger_one_away() {
        let s = screen([0, 0, 1920, 1080], 1.0);
        let ground = Ground::of(&s);
        let big = sized(&s, Size::Large, [16, 16]);
        let (at, moved) = ground.put(sized(&s, Size::Small, [100, 100]), &[big]).unwrap();
        assert!(moved.is_empty() && !ground.hit(at, big));
        let (at, moved) = ground.put(big, &[sized(&s, Size::Small, [16, 16]), sized(&s, Size::Small, [200, 16])]).unwrap();
        assert_eq!((at, moved.len()), (big, 2), "both small ones go");
    }

    #[test]
    fn a_full_screen_has_no_room_and_says_so() {
        let s = screen([0, 0, 400, 480], 1.0);
        let big = sized(&s, Size::Large, [16, 16]);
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
            (home("one", [false, false], [16.0, 16.0]), Size::Medium.points()),
            (home("two", [true, true], [16.0, 88.0]), Size::Large.points()),
            (home("two", [true, false], [16.0, 16.0]), Size::Small.points()),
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
        let all: Vec<(Home, [f32; 2])> = (0..8).map(|n| (home("one", [false, false], [16.0 + 184.0 * n as f32, 16.0]), Size::Small.points())).collect();
        let s = screen([0, 0, 1000, 700], 1.0);
        let at = layout(&all, &[("one".to_string(), s)]);
        let there: Vec<Rect> = at.iter().filter_map(|a| if let At::On(0, r) = a { Some(*r) } else { None }).collect();
        assert_eq!(there.len(), 8, "{at:?}");
        sound(&s, &there, "small screen");
        assert_eq!((there[0], there[4]), ([16, 16, 168, 168], [752, 16, 168, 168]), "the first five are where they were");
        let tiny = layout(&all, &[("one".to_string(), screen([0, 0, 420, 300], 1.0))]);
        assert_eq!(tiny.iter().filter(|a| **a == At::Full).count(), 6, "two have room, the others wait: {tiny:?}");
    }
}
