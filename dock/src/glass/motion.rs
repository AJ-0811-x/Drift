//! The small movements of the icons: one hops while its app starts, dots come and go softly, a pressed icon gets darker, and the icon of an app
//! that has ended goes away. Nothing waits for them, and at rest there is nothing to draw.
use super::*;
use crate::look::{FADES, HOPS, HOPS_MOST, HOP_AGAIN, HOP_TIME};

/// The part of a hop that the first, higher jump takes.
const FIRST: f32 = 0.7;
const DOTS: Duration = Duration::from_millis(200);
const PRESS: Duration = Duration::from_millis(80);
const FREE: Duration = Duration::from_millis(150);

type Key = (Kind, Who);

fn key(item: &Item) -> Key {
    (item.kind, item.who.clone())
}

struct Hop {
    who: Key,
    start: Instant,
    end: Instant,
}

/// The icon of an app that has ended, where it was seen last.
struct Ghost {
    tile: Arc<Tile>,
    at: [f32; 2],
    left: Move,
}

#[derive(Default)]
pub(super) struct Motion {
    hops: Vec<Hop>,
    dots: Vec<(Key, Move)>,
    dark: Vec<(Key, Move)>,
    ghosts: Vec<Ghost>,
    moves: bool,
    runs: bool,
}

fn value(all: &[(Key, Move)], item: &Item) -> Option<f32> {
    all.iter().find(|(k, _)| (k.0, &k.1) == (item.kind, &item.who)).map(|(_, m)| m.now())
}

/// Sends the value of `who` to `to` from where it is seen now.
fn send(all: &mut Vec<(Key, Move)>, who: Key, from: f32, to: f32, time: Duration) {
    let i = all.iter().position(|(k, _)| *k == who).unwrap_or_else(|| {
        all.push((who, Move::new_at(from, stage::now())));
        all.len() - 1
    });
    all[i].1.go(to, time);
}

impl Motion {
    /// The app of this icon starts now.
    pub(super) fn starts(&mut self, item: &Item) {
        let (who, start) = (key(item), stage::now());
        if !self.hops.iter().any(|h| h.who == who) {
            self.hops.push(Hop { who, start, end: start + HOP_AGAIN * (HOPS_MOST - 1) + HOP_TIME }); // some apps never show a window here
            self.runs = true;
        }
    }

    /// The windows were looked at again. `seen` is where the old icons are on the screen.
    pub(super) fn changed(&mut self, old: &[Item], new: &[Item], seen: &[[f32; 2]], moves: bool) {
        let now = stage::now();
        let time = if moves { DOTS } else { FADES };
        for (item, at) in old.iter().zip(seen) {
            match new.iter().find(|n| (n.kind, &n.who) == (item.kind, &item.who)) {
                Some(n) if n.windows.is_empty() != item.windows.is_empty() => {
                    let has = |i: &Item| !i.windows.is_empty() as u8 as f32;
                    send(&mut self.dots, key(item), has(item), has(n), time);
                }
                None if moves && item.kind == Kind::App => self.ghosts.push(Ghost { tile: item.tile.clone(), at: *at, left: Move::down(SETTLE) }),
                _ => {}
            }
        }
        for hop in &mut self.hops {
            if new.iter().any(|n| (n.kind, &n.who) == (hop.who.0, &hop.who.1) && !n.windows.is_empty()) {
                // It comes down first.
                let round = HOP_AGAIN * ((now - hop.start).as_secs_f32() / HOP_AGAIN.as_secs_f32()) as u32;
                hop.end = hop.end.min(if moves { hop.start + round + HOP_TIME } else { now + FADES });
            }
        }
        self.runs = true;
    }

    /// True while something moves, and once after that for the picture at rest.
    pub(super) fn step(&mut self, down: Option<&Item>, moves: bool) -> bool {
        self.moves = moves;
        let now = stage::now();
        let down = down.map(key);
        for (who, dark) in &mut self.dark {
            if Some(&*who) != down.as_ref() {
                dark.go(0.0, FREE);
            }
        }
        if let Some(who) = down {
            send(&mut self.dark, who, 0.0, 1.0, PRESS);
        }
        self.hops.retain(|h| now < h.end);
        self.dots.retain(|d| d.1.runs());
        self.dark.retain(|d| d.1.runs() || d.1.now() > 0.0);
        if !self.ghosts.iter().any(|g| g.left.runs()) {
            self.ghosts.clear(); // all at once, because their pictures are counted
        }
        let runs = !self.hops.is_empty() || !self.dots.is_empty() || !self.ghosts.is_empty() || self.dark.iter().any(|d| d.1.runs());
        std::mem::replace(&mut self.runs, runs) || runs
    }

    fn hop(&self, item: &Item) -> Option<&Hop> {
        self.hops.iter().find(|h| (h.who.0, &h.who.1) == (item.kind, &item.who))
    }

    /// The icon is in the air, and its name would be in the way.
    pub(super) fn hops(&self, item: &Item) -> bool {
        self.moves && self.hop(item).is_some()
    }

    /// How high the icon is, and how clear it is seen. Without movement an app that starts is a bit paler instead.
    pub(super) fn icon(&self, item: &Item, scale: f32) -> [f32; 2] {
        let now = stage::now();
        let Some(hop) = self.hop(item).filter(|h| now < h.end) else { return [0.0, 1.0] };
        if !self.moves {
            let near = (now - hop.start).min(hop.end - now).as_secs_f32() / FADES.as_secs_f32();
            return [0.0, 1.0 - 0.45 * near.min(1.0)];
        }
        let f = (now - hop.start).as_secs_f32() % HOP_AGAIN.as_secs_f32() / HOP_TIME.as_secs_f32();
        let (height, f) = if f < FIRST { (HOPS[0], f / FIRST) } else { (HOPS[1], ((f - FIRST) / (1.0 - FIRST)).min(1.0)) };
        [height * 4.0 * f * (1.0 - f) * scale, 1.0]
    }

    pub(super) fn dot(&self, item: &Item) -> f32 {
        value(&self.dots, item).unwrap_or(!item.windows.is_empty() as u8 as f32)
    }

    pub(super) fn dark(&self, item: &Item) -> f32 {
        value(&self.dark, item).unwrap_or(0.0)
    }

    pub(super) fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.ghosts.iter().map(|g| &*g.tile)
    }

    /// The icons that go: picture, left side, width and how clear, smaller around their middle.
    pub(super) fn leaving<'a>(&'a self, pics: &'a [[i32; 4]]) -> impl Iterator<Item = ([i32; 4], f32, f32, f32)> + 'a {
        self.ghosts.iter().zip(pics).map(|(g, pic)| {
            let (left, [x, w]) = (g.left.now(), g.at);
            (*pic, x + w * (1.0 - left) / 2.0, w * left, left)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{super::pinned::tests::Rig, *};
    use crate::apps::invented;

    fn edge(r: &Rig) -> [i32; 2] {
        [r.s[0].area[0] + 500, r.s[0].area[3] - 1]
    }

    fn first(r: &Rig) -> &Dock {
        &r.glass.docks[0]
    }

    fn app(r: &Rig) -> usize {
        first(r).items.iter().position(|i| i.name == "App").unwrap()
    }

    #[test]
    fn a_starting_app_hops_until_its_window_is_there() {
        for moves in [true, false] {
            let mut r = Rig::new(1.0, moves);
            invented::open(&[]);
            r.run(700, edge(&r));
            let i = app(&r);
            let item = first(&r).items[i].clone();
            r.glass.docks[0].motion.starts(&item);
            r.step(175, edge(&r));
            let [up, clear] = first(&r).motion.icon(&item, 1.0);
            assert_eq!((up > 15.0, clear < 0.6), (moves, !moves), "{up} {clear}");
            r.step(250, edge(&r));
            assert_eq!((3.0..4.1).contains(&first(&r).motion.icon(&item, 1.0)[0]), moves);
            r.step(300, edge(&r));
            assert_eq!(first(&r).motion.icon(&item, 1.0)[0], 0.0, "it rests before it hops again");
            invented::open(&[("App", 77, 1)]);
            r.run(900, edge(&r));
            assert_eq!(first(&r).motion.icon(&item, 1.0), [0.0, 1.0]);
            assert!(!first(&r).motion.runs && first(&r).motion.dot(&first(&r).items[i]) == 1.0);
        }
    }

    #[test]
    fn an_app_without_a_window_stops_after_a_few_hops() {
        let mut r = Rig::new(1.0, true);
        invented::open(&[]);
        r.run(700, edge(&r));
        let item = first(&r).items[app(&r)].clone();
        r.glass.docks[0].motion.starts(&item);
        r.run(4400, edge(&r));
        assert!(first(&r).motion.runs);
        r.run(300, edge(&r));
        assert!(!first(&r).motion.runs);
    }

    #[test]
    fn an_app_that_ends_leaves_softly_and_then_nothing_is_drawn() {
        let mut r = Rig::new(1.0, true);
        invented::open(&[("Notes", 5, 1)]);
        r.run(900, edge(&r));
        invented::open(&[]);
        // The windows are looked at every 300 ms.
        assert!((0..40).any(|_| {
            r.step(10, edge(&r));
            first(&r).motion.ghosts.len() == 1
        }));
        r.run(600, edge(&r));
        let m = &first(&r).motion;
        assert!(m.ghosts.is_empty() && !m.runs);
    }
}
