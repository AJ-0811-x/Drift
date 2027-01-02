//! The small cross at the corner of a widget. It comes when the mouse rests on the widget, and a click on it takes the widget away.
use super::{
    free::{buried, hide, Slot},
    *,
};
use crate::{
    desk::{place::Rect, sign::Sign},
    look,
};

/// Its round ground, and how far that stands out of the widget, above and at the right.
const WIDE: f32 = look::CROSS_ON_PICTURE.0;
const OUT: f32 = look::SPACES[1];
/// So long the mouse has to lie on the widget before it comes: nobody wants one who only passes.
const RESTS: Duration = Duration::from_millis(150);

/// A widget that can be taken away: its window, and where that is now.
pub(super) struct Of {
    pub n: u64,
    pub window: HWND,
    pub at: Rect,
    pub screen: Screen,
    pub high: bool,
    pub private: bool,
    pub name: &'static str,
}

/// The widget under the mouse, since when, and the cross on it.
pub(super) struct Cross {
    n: u64,
    since: Instant,
    shown: Option<(Slot, Rect, bool)>,
}

/// Whether the mouse lies on this window and nothing lies over it there.
fn on(window: HWND, [x, y, w, h]: Rect, [mx, my]: [i32; 2]) -> bool {
    // The invented mouse of a test lies on no real window.
    let bare = || if cfg!(test) { !buried(window, [mx, my, 1, 1]) } else { unsafe { WindowFromPoint(POINT { x: mx, y: my }) == window } };
    (x..x + w).contains(&mx) && (y..y + h).contains(&my) && bare()
}

impl Of {
    fn place(&self) -> Rect {
        let (s, [x, y, w, _]) = (self.screen, self.at);
        [x + w - s.px(WIDE - OUT), y - s.px(OUT), s.px(WIDE), s.px(WIDE)]
    }
}

impl Cross {
    /// The mouse is at `m`. None when it lies on no widget.
    pub(super) fn step(old: Option<Cross>, mut all: impl Iterator<Item = Of>, m: [i32; 2], now: Instant) -> Option<Cross> {
        let held = |of: &Of| old.as_ref().is_some_and(|c| c.n == of.n && c.shown.as_ref().is_some_and(|(slot, at, _)| on(slot.0, *at, m)));
        let of = all.find(|of| held(of) || on(of.window, of.at, m))?;
        let mut c = old.filter(|c| c.n == of.n).unwrap_or(Cross { n: of.n, since: now, shown: None });
        let (at, high) = (of.place(), of.high);
        if now.saturating_duration_since(c.since) >= RESTS && !c.shown.as_ref().is_some_and(|s| (s.1, s.2) == (at, high)) {
            c.shown = draw(&of.screen, at, &format!("Remove {}", of.name)).map(|slot| (slot, at, high));
            if let Some((slot, ..)) = &c.shown {
                hide(slot.0, of.private);
                // Right above its widget, so what lies over the widget lies over the cross too.
                unsafe { SetWindowPos(slot.0, GetWindow(of.window, GW_HWNDPREV), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE) };
            }
        }
        Some(c)
    }

    /// The widget that this click takes away. Who lets go beside the cross changed their mind.
    pub(super) fn hit(&self, message: u32, window: isize, [x, y]: [i32; 2]) -> Option<u64> {
        let &(ref slot, [left, top, w, h], _) = self.shown.as_ref()?;
        (message == WM_LBUTTONUP && window == slot.0 as isize && (left..left + w).contains(&x) && (top..top + h).contains(&y)).then_some(self.n)
    }

    #[cfg(test)]
    pub(super) fn window(&self) -> Option<(HWND, Rect)> {
        self.shown.as_ref().map(|s| (s.0 .0, s.1))
    }
}

/// Dark with a white sign, light or dark: it stands on any wallpaper.
fn draw(s: &Screen, [x, y, w, h]: Rect, name: &str) -> Option<Slot> {
    let mut p = Picture::new(w, h);
    p.round_box([0, 0, w, h], h as f32 / 2.0, |_| look::CROSS_ON_PICTURE.1);
    let side = look::CROSS * s.scale;
    Sign::Cross.draw(&mut p, [(w as f32 - side) / 2.0, (h as f32 - side) / 2.0], side, 0xffff_ffff);
    Slot::named(&p, [x, y], name)
}
