//! Values on their way. Only what moves now is in here: the place where something ends is always the state itself.
use std::collections::HashMap;

/// 120 ms for hover and press, 180 ms for menus and messages, 320 ms for a picture that grows out of its card.
pub(crate) const QUICK: f32 = 120.0;
pub(crate) const RISE: f32 = 180.0;
pub(crate) const GROW: f32 = 320.0;

/// What of an item moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Of {
    /// The mouse is over it, 0 to 1.
    Over,
    /// The keyboard is in it.
    Held,
    Down,
    /// See-through to there.
    Shown,
    /// The same for a whole layer, in and out.
    Sheet,
    /// From the look in the view before to the new one.
    Look,
    /// A switch, a bar, the chosen word of a choice, a slider.
    Value,
    /// How far it still is from its new place.
    X,
    Y,
}

struct Move {
    from: f32,
    to: f32,
    start: f64,
    time: f32,
}

#[derive(Default)]
pub(crate) struct Moves {
    all: HashMap<(u64, Of), Move>,
    /// "Animation effects" is off in Windows: places change at once, and what fades takes 100 ms.
    pub calm: bool,
}

/// cubic-bezier(0.22, 1, 0.36, 1): fast at first, then it settles.
pub(crate) fn curve(x: f32) -> f32 {
    let bezier = |t: f32, a: f32, b: f32| 3.0 * a * t * (1.0 - t).powi(2) + 3.0 * b * t * t * (1.0 - t) + t.powi(3);
    if x >= 1.0 {
        return 1.0;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..18 {
        let t = (low + high) / 2.0;
        if bezier(t, 0.22, 0.36) < x { low = t } else { high = t }
    }
    bezier(low, 1.0, 1.0)
}

impl Moves {
    /// Its value now. `end`: where it is when nothing moves.
    pub fn now(&self, id: u64, of: Of, end: f32, now: f64) -> f32 {
        self.all.get(&(id, of)).map_or(end, |m| m.from + (m.to - m.from) * curve(((now - m.start) as f32 / m.time).max(0.0)))
    }

    /// Sends it from here to there. When it is already on its way, it goes on from where it is.
    pub fn go(&mut self, id: u64, of: Of, from: f32, to: f32, time: f32, now: f64) {
        let from = self.now(id, of, from, now);
        self.all.remove(&(id, of));
        if from == to || self.calm && matches!(of, Of::X | Of::Y | Of::Value) {
            return;
        }
        let time = if self.calm { 100.0 } else { time };
        self.all.insert((id, of), Move { from, to, start: now, time });
    }

    pub fn has(&self, id: u64, of: Of) -> bool {
        self.all.contains_key(&(id, of))
    }

    /// Forgets what has arrived. True while something still moves.
    pub fn busy(&mut self, now: f64) -> bool {
        self.all.retain(|_, m| now - m.start < m.time as f64);
        !self.all.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_the_one_from_the_design() {
        // worked out separately, in Python
        for (x, y) in [(0.0, 0.0), (0.1, 0.4011), (0.25, 0.7649), (0.5, 0.9614), (0.75, 0.9969), (1.0, 1.0)] {
            assert!((curve(x) - y).abs() < 0.001, "at {x}: {} and not {y}", curve(x));
        }
    }

    #[test]
    fn a_move_that_turns_around_starts_where_it_is() {
        let mut m = Moves::default();
        m.go(1, Of::Over, 0.0, 1.0, 100.0, 0.0);
        let half = m.now(1, Of::Over, 1.0, 20.0);
        assert!(half > 0.0 && half < 1.0);
        m.go(1, Of::Over, 1.0, 0.0, 100.0, 20.0);
        assert_eq!(m.now(1, Of::Over, 0.0, 20.0), half, "no jump");
        assert!(m.busy(100.0) && !m.busy(121.0), "and it ends");
        assert_eq!(m.now(1, Of::Over, 0.0, 200.0), 0.0);
    }

    #[test]
    fn without_animations_nothing_changes_its_place_slowly_but_it_still_fades() {
        let mut m = Moves { calm: true, ..Moves::default() };
        m.go(1, Of::Y, 50.0, 0.0, GROW, 0.0);
        m.go(1, Of::Shown, 0.0, 1.0, GROW, 0.0);
        assert_eq!(m.now(1, Of::Y, 0.0, 1.0), 0.0);
        assert!(m.now(1, Of::Shown, 1.0, 1.0) < 1.0 && !m.busy(100.0));
    }
}
