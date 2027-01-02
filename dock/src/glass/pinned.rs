//! Pin and movement of a widget panel: it fades, its size glides, and the one that is pinned or on its way out lives in `Glass::aside`.
//! The dock on the same screen borrows that slot for a step; without one `alone` serves it.
use super::*;

// At 100 %: so far below its place it comes from.
const RISE: f32 = 8.0;
const OPENS: Duration = SLIDE;
const CLOSES: Duration = GROW;
/// The same as the widget's own glide, so that the upper and the lower edge arrive together.
const GLIDES: Duration = Duration::from_millis(250);

/// What it takes to place a panel, also when the dock is not there.
#[derive(Clone, Copy)]
pub(super) struct Stand {
    screen: Screen,
    /// The upper edge of the status piece, or of the dock.
    below: i32,
    /// The upper edge and the right end of the dock.
    top: i32,
    right: i32,
    near: Near,
}

/// Where a panel belongs.
#[derive(Clone, Copy)]
pub(super) enum Near {
    /// Above the status piece, at the right side.
    Corner,
    /// In the middle of the screen's width, above the dock.
    Middle,
    /// In the middle of the screen.
    Centre,
    /// Beside a free widget.
    Beside([i32; 4]),
    /// In the middle of this place: a line about the widget that stood there.
    On([i32; 4]),
    /// A menu, where the mouse was clicked.
    At([i32; 2]),
    /// The menu of a number in the bar: it ends above the bar, so that a second click never meets one of its rows.
    Above([i32; 2]),
}

impl Stand {
    /// For a panel that no dock looks after. It stays above the strip where one may come.
    pub(super) fn free(screen: Screen, near: Near) -> Stand {
        let top = screen.area[3] - screen.px(crate::desk::foot());
        Stand { screen, below: top + screen.px(10.0), top, right: screen.area[0], near }
    }

    /// For a short line: above this panel when that one lies where the line would be.
    pub(super) fn line(screen: Screen, panel: Option<&List>) -> Stand {
        let mut stand = Stand::free(screen, Near::Middle);
        let (middle, half) = ((screen.area[0] + screen.area[2]) / 2, screen.px(280.0));
        if let Some([x, y, w, h]) = panel.filter(|l| l.screen.id == screen.id && !l.leaving()).map(|l| l.area) {
            if x < middle + half && x + w > middle - half && y + h > stand.below - screen.px(70.0) {
                stand.below = stand.below.min(y);
            }
        }
        stand
    }
}

/// What a widget panel has beyond the other lists.
pub(super) struct Panel {
    stand: Stand,
    /// False when animations are off.
    moves: bool,
    pub(super) pinned: bool,
    /// On its way out: it takes nothing from the mouse any more.
    pub(super) leaving: bool,
    /// From gone (0) to there (1).
    fade: Move,
    /// The lower edge, on its way when the place at rest changes. Beside a free widget the upper one, as lists open downwards there.
    lift: Move,
    /// The right edge, in the same way beside a free widget.
    side: Move,
    /// The last one that was drawn, so that it can fade without its widget.
    pub(super) picture: Picture,
    drawn: bool,
    /// The widget wants to be drawn again. That happens once, at the end of the step.
    stale: bool,
    /// Drawn in this step when it opened.
    fresh: bool,
    /// Where it was shown, how strong, and how big. None before it was seen.
    shown: Option<([i32; 2], u8, [i32; 2])>,
    /// When it was last checked whether it may stay.
    looked: Instant,
    transparent: bool,
}

pub(super) fn aim(value: &mut Move, to: f32, time: Duration, moves: bool, now: Instant) {
    if moves {
        value.go_at(to, time, now);
    } else {
        *value = Move::new_at(to, now);
    }
}

impl Panel {
    pub(super) fn keep(&mut self, picture: Picture) {
        (self.picture, self.drawn) = (picture, true);
    }
}

/// A smaller frame from a bigger one: each quarter from its own corner, so that nothing is computed again.
/// shortcut: the line of light has a tiny step in the middle while the panel glides; compute the frame per step when somebody sees it.
pub(super) fn cut(big: &Picture, [w, h]: [i32; 2]) -> Picture {
    if [big.w, big.h] == [w, h] {
        return big.clone();
    }
    let mut p = Picture::new(w, h);
    let (w, h, wide, high, half) = (w as usize, h as usize, big.w as usize, big.h as usize, w as usize / 2);
    for (row, to) in p.px.chunks_mut(w).enumerate() {
        let from = &big.px[(if row < h / 2 { row } else { row + high - h }) * wide..][..wide];
        to[..half].copy_from_slice(&from[..half]);
        to[half..].copy_from_slice(&from[wide - (w - half)..]);
    }
    p
}

impl Dock {
    pub(super) fn stand(&self) -> Stand {
        let top = self.top();
        // The menu leads here too where the chip has no room.
        Stand { screen: self.screen, below: self.status.as_ref().map_or(top, |status| status.top()), top, right: self.widest()[2], near: Near::Corner }
    }

    /// Closes the open list. A widget panel fades away in `aside`.
    pub(super) fn close_list(&mut self) {
        if let Some(fading) = self.list.take().and_then(List::dismiss) {
            self.aside = Some(fading);
        }
        self.close_cards();
    }

    /// Takes a panel that is not pinned back as the open one.
    pub(super) fn adopt(&mut self, mut list: List) {
        list.front = stage::front();
        list.renew(self.stand(), self.moves);
        self.list = Some(list);
    }

    /// A message for the pinned panel. Unpinned, it is the open panel of the dock again, or goes when the dock is away.
    pub(super) fn press_aside(&mut self, message: u32, at: [i32; 2]) {
        press(&mut self.aside, message, at);
        if let Some(list) = self.aside.take_if(|l| l.unpinned()) {
            if self.shows.on {
                self.adopt(list);
            } else {
                self.aside = list.dismiss();
            }
        }
    }
}

impl List {
    /// A widget, above the status piece, with its right side where that ends. Where it reaches over the dock it stands above that too.
    /// This is its place at rest.
    fn rest(stand: &Stand, widget: &Instance) -> Option<[i32; 4]> {
        let s = stand.screen;
        let goal = widget.goal(&s).ok()?;
        let mut area = match stand.near {
            Near::Corner => List::area(&s, [s.area[2], 0, stand.below], goal),
            Near::Middle => List::area(&s, [s.area[0], s.area[2] - s.area[0], stand.below], goal),
            Near::Centre => {
                let [x, y, w, h] = List::area(&s, [s.area[0], s.area[2] - s.area[0], stand.below], goal);
                [x, y.min((s.area[1] + s.area[3] - h) / 2), w, h]
            }
            Near::Beside(at) => return Some(free::beside(&s, at, goal)),
            Near::On([x, y, w, h]) => {
                let ([left, top, wide, high], edge) = (s.area, s.px(8.0));
                let within = |at: i32, from: i32, room: i32| at.min(from + room - edge).max(from + edge);
                return Some([within(x + (w - goal[0]) / 2, left, wide - goal[0]), within(y + (h - goal[1]) / 2, top, high - goal[1]), goal[0], goal[1]]);
            }
            Near::At(at) => return Some(free::under(&s, at, goal)),
            Near::Above(at) => {
                let [x, _, w, h] = free::under(&s, at, goal);
                return Some([x, (at[1] - s.px(8.0) - h).max(s.area[1]), w, h]);
            }
        };
        if area[0] < stand.right {
            area[1] = area[1].min(stand.top - s.px(10.0) - area[3]);
        }
        area[1] = area[1].max(s.area[1]); // on a very low screen its lower end is behind the dock
        Some(area)
    }

    /// Its size now, in the lower right corner of its place at rest.
    pub(super) fn place(stand: &Stand, widget: &Instance) -> Option<[i32; 4]> {
        let (area, [w, h]) = (List::rest(stand, widget)?, widget.size(&stand.screen).ok()?);
        Some([area[0] + area[2] - w, area[1] + area[3] - h, w, h])
    }

    pub(super) fn panel(dock: &Dock, widget: Instance) -> Option<List> {
        List::panel_at(dock.stand(), dock.moves, widget, false)
    }

    /// `private`: others do not see it while the screen is shared. None when Windows refuses that.
    pub(super) fn panel_at(stand: Stand, moves: bool, widget: Instance, private: bool) -> Option<List> {
        let now = stage::now();
        let area = List::place(&stand, &widget)?;
        let mut fade = Move::new_at(0.0, now);
        aim(&mut fade, 1.0, OPENS, moves, now);
        let list = List::empty(stand.screen, area, theme("SystemUsesLightTheme"), widget.round());
        // Before anything is drawn in it.
        for w in list.layer.glass.iter().map(|g| g.window).chain([list.layer.over]).filter(|_| private) {
            if !super::free::hide(w, true) {
                return None;
            }
        }
        let panel = Panel {
            stand,
            moves,
            pinned: false,
            leaving: false,
            fade,
            lift: Move::new_at((area[1] + if matches!(stand.near, Near::Beside(_)) { 0 } else { area[3] }) as f32, now),
            side: Move::new_at((area[0] + area[2]) as f32, now),
            picture: Picture::new(0, 0),
            drawn: false,
            stale: false,
            fresh: false,
            shown: None,
            looked: now,
            transparent: theme("EnableTransparency"),
        };
        let mut list = List { widget: Some(widget), panel: Some(panel), ..list };
        list.say();
        if !list.refit(now, true) {
            return None;
        }
        list.panel.iter_mut().for_each(|p| p.fresh = true);
        Some(list)
    }

    pub(super) fn leaving(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.leaving)
    }

    /// Pinned, and not on its way out.
    pub(super) fn stays(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.pinned && !p.leaving)
    }

    /// A panel in `aside` that has lost its pin.
    fn unpinned(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| !p.pinned && !p.leaving)
    }

    pub(super) fn renew(&mut self, stand: Stand, moves: bool) {
        if let Some(p) = self.panel.as_mut().filter(|p| !matches!(p.stand.near, Near::On(_))) {
            (p.stand, p.moves) = (stand, moves);
        }
    }

    /// A panel beside a free widget goes where that goes.
    pub(super) fn follow(&mut self, at: [i32; 4], moves: bool) {
        if let Some(p) = self.panel.as_mut().filter(|p| matches!(p.stand.near, Near::Beside(_))) {
            (p.stand, p.moves) = (Stand::free(p.stand.screen, Near::Beside(at)), moves);
        }
    }

    pub(super) fn read_pin(&mut self) {
        if let (Some(p), Some(widget)) = (&mut self.panel, &self.widget) {
            p.pinned = widget.state()["pinned"] == true;
        }
    }

    /// How far below its place it is now.
    pub(super) fn low(&self) -> i32 {
        self.panel.as_ref().map_or(0, |p| self.screen.px(RISE * (1.0 - p.fade.look_at(stage::now())[0].clamp(0.0, 1.0))))
    }

    /// Fades it out. None when it has to go at once: another list, or animations are off.
    pub(super) fn dismiss(mut self) -> Option<List> {
        self.fade_out().then_some(self)
    }

    /// Starts the way out. False when it has to go at once.
    fn fade_out(&mut self) -> bool {
        let Some(p) = self.panel.as_mut().filter(|p| p.moves) else { return false };
        p.leaving = true;
        p.fade.go_at(0.0, CLOSES, stage::now());
        self.layer.catch(false);
        true
    }

    /// Turns round on the way out.
    pub(super) fn back(&mut self) {
        if let Some(p) = &mut self.panel {
            p.leaving = false;
            aim(&mut p.fade, 1.0, OPENS, p.moves, stage::now());
        }
    }

    /// What a widget wants after the mouse, the new signs and the time. An end is the last one, and then what came before it may not be done
    /// either: it would ask the widget.
    pub(super) fn listen(&mut self, hover: Option<Result<Want, String>>, signs: &Signs, now: Instant, moves: bool) -> Vec<Result<Want, String>> {
        let Some(widget) = &mut self.widget else { return vec![] };
        let new = (!hover.as_ref().is_some_and(ends)).then(|| widget.update(signs, now));
        let told = new.as_ref().is_some_and(|new| !ends(new)).then(|| widget.tick(now, moves));
        let mut wants: Vec<_> = [hover, new, told].into_iter().flatten().collect();
        if let Some(end) = wants.iter().position(ends) {
            wants.drain(..end);
        }
        wants
    }

    /// Notes what the widget wants, `tidy` draws it at the end of the step. A new size counts at once, for the mouse in the same step.
    /// False when the panel has to go at once. After `Close` the widget is gone and only its picture is left.
    pub(super) fn obey(&mut self, want: Result<Want, String>) -> bool {
        if self.widget.is_none() {
            return true;
        }
        match want {
            Ok(Want::Nothing) => true,
            Ok(Want::Close) => {
                // What fades is the last picture, so it has the size of that one.
                if let Some(p) = &self.panel {
                    let around = 2 * self.screen.px(30.0);
                    let [x, y, w, h] = self.area;
                    let [wide, high] = [p.picture.w - around, p.picture.h - around];
                    self.area = [x + w - wide, y + h - high, wide, high];
                }
                self.widget = None;
                true
            }
            Err(_) => false,
            Ok(Want::Message { name, data }) => {
                free::told(name, data);
                self.obey(Ok(Want::Redraw))
            }
            Ok(want) => {
                let fine = want != Want::Resize || self.measure(stage::now()).is_some();
                self.panel.iter_mut().for_each(|p| p.stale = true);
                self.say();
                fine
            }
        }
    }

    /// Takes the size and place of now. Gives that size and the place at rest. None when the widget cannot tell.
    fn measure(&mut self, now: Instant) -> Option<([i32; 2], [i32; 4])> {
        let s = self.screen;
        let (p, widget) = (self.panel.as_mut()?, self.widget.as_ref()?);
        let (rest, size) = (List::rest(&p.stand, widget)?, widget.size(&s).ok()?);
        let beside = matches!(p.stand.near, Near::Beside(_));
        aim(&mut p.lift, (rest[1] + if beside { 0 } else { rest[3] }) as f32, GLIDES, p.moves, now);
        aim(&mut p.side, (rest[0] + rest[2]) as f32, GLIDES, p.moves && beside, now);
        let [edge, right] = [&p.lift, &p.side].map(|m| m.look_at(now)[0].round() as i32);
        self.area = [right - size[0], (edge - if beside { 0 } else { size[1] }).max(s.area[1]), size[0], size[1]];
        Some((size, rest))
    }

    /// Takes the size and place of now, draws when asked, when the widget wants it or when the size changed, and shows what is new. False when
    /// that does not work.
    pub(super) fn refit(&mut self, now: Instant, mut draw: bool) -> bool {
        let (s, light) = (self.screen, self.light);
        if self.widget.is_none() || self.panel.is_none() {
            return self.present(now);
        }
        let Some((size, rest)) = self.measure(now) else { return false };
        let Some(p) = &mut self.panel else { return true };
        let around = 2 * s.px(30.0);
        let other = [p.picture.w, p.picture.h] != [size[0] + around, size[1] + around];
        // The step that opened it has drawn it already, what came after that waits for the next one.
        draw |= other || p.shown.is_none() || p.stale && !p.fresh;
        // While it glides the frame and the glass of the bigger size stay, at rest the frame is the one of this size.
        let goal = [rest[2], rest[3]];
        let need = [size[0].max(goal[0]), size[1].max(goal[1])];
        let has = [self.frame.w - around, self.frame.h - around];
        let mut old = None;
        if has[0] < need[0] || has[1] < need[1] || size == goal && has != size {
            let want = if size == goal { size } else { need };
            let round = self.widget.as_ref().map_or(14.0, Instance::round);
            if self.layer.glass.as_ref().is_none_or(|g| g.size[0] < want[0] || g.size[1] < want[1]) {
                let new = List::glass(&s, [self.area[0], self.area[1], want[0], want[1]], light, round);
                // New glass is a new window, and others must not see that one either.
                if super::previews::hides(self.layer.over as isize) {
                    let _ = new.as_ref().map(|g| super::free::hide(g.window, true));
                }
                old = std::mem::replace(&mut self.layer.glass, new);
                p.drawn = true;
            }
            self.frame = List::shadow(&s, want, light, self.layer.glass.is_some(), round);
            draw = true;
        }
        if draw {
            p.stale = false;
        }
        p.fresh = false;
        let fine = (!draw || self.paint()) && self.present(now);
        old.into_iter().for_each(Piece::gone);
        fine
    }

    /// Puts the windows where they belong now, when something of that changed. It raises them only the first time, so that lists opened
    /// later stay above.
    fn present(&mut self, now: Instant) -> bool {
        let Some(p) = &mut self.panel else { return true };
        let (s, [x, y, w, h]) = (self.screen, self.area);
        let fade = p.fade.look_at(now)[0].clamp(0.0, 1.0);
        let (around, low) = (s.px(30.0), s.px(RISE * (1.0 - fade)));
        let new = ([x - around, y - around + low], (fade * 255.0).round() as u8, [w, h]);
        if !p.drawn && p.shown == Some(new) {
            return true;
        }
        if !p.picture.show_faded(self.layer.over, new.0[0], new.0[1], [s.area[0], s.area[2]], new.1) {
            return false;
        }
        let glass = match &self.layer.glass {
            Some(g) => {
                let [wide, high] = g.size;
                let _ = (g.clip.SetLeft((wide - w) as f32), g.clip.SetTop((high - h) as f32));
                g.sprites.iter().for_each(|v| drop(v.SetOpacity(fade)));
                [x + w - wide, y + h - high + low]
            }
            None => [x, y + low],
        };
        if p.shown.is_none() {
            self.layer.place([new.0[0].max(s.area[0]), new.0[1]], glass);
        } else {
            self.layer.follow(glass);
        }
        (p.shown, p.drawn) = (Some(new), false);
        true
    }

    /// The end of a step for a panel. False when it can go. `busy` while something moves.
    pub(super) fn tidy(&mut self, now: Instant, busy: &mut bool) -> bool {
        if self.panel.is_none() {
            return true;
        }
        if !self.refit(now, false) {
            return false;
        }
        let Some(p) = &self.panel else { return true };
        let fading = p.fade.runs_at(now);
        *busy |= fading || p.stale || p.lift.runs_at(now) || p.side.runs_at(now) || p.moves && self.widget.as_ref().is_some_and(Instance::moving);
        fading || !p.leaving
    }

    /// Looks now and then whether it may stay where no dock looks after it, and whether light or dark, or the transparency, changed.
    fn look_around(&mut self, now: Instant) -> bool {
        let Some(p) = &mut self.panel else { return true };
        if now.saturating_duration_since(p.looked) < Duration::from_millis(LOOKS) {
            return true;
        }
        p.looked = now;
        if screen(self.screen.id) != Some(self.screen) {
            return false;
        }
        if !p.leaving && stage::full_screen(self.screen.area) {
            return self.fade_out();
        }
        let (light, transparent) = (theme("SystemUsesLightTheme"), theme("EnableTransparency"));
        // Without its widget it keeps the old look for the rest of its fade.
        if (light, transparent) == (self.light, p.transparent) || self.widget.is_none() {
            return true;
        }
        (self.light, p.transparent, p.drawn) = (light, transparent, true);
        self.layer.glass.take().into_iter().for_each(Piece::gone);
        self.frame = Picture::new(0, 0);
        self.refit(now, true)
    }
}

/// A message for the panel in `aside`.
pub(super) fn press(aside: &mut Option<List>, message: u32, at: [i32; 2]) {
    let Some(list) = aside.as_mut().filter(|l| !l.leaving()) else { return };
    let local = list.local(at);
    let Some(widget) = &mut list.widget else { return };
    if !matches!(message, WM_LBUTTONDOWN | WM_LBUTTONUP) {
        return;
    }
    let want = widget.button(&list.screen, message == WM_LBUTTONDOWN, local, stage::now());
    if !list.obey(want) {
        *aside = None;
        return;
    }
    list.read_pin();
    if list.widget.is_none() {
        *aside = aside.take().and_then(List::dismiss);
    }
}

/// The wheel over the panel in `aside`.
pub(super) fn wheel(aside: &mut Option<List>, (window, by): (isize, i32)) {
    let Some(list) = aside.as_mut().filter(|l| !l.leaving() && l.layer.over as isize == window) else { return };
    let Some(want) = list.widget.as_mut().map(|w| w.wheel(by, stage::now())) else { return };
    if !list.obey(want) {
        *aside = None;
    }
}

/// One step of the panel in `aside`.
pub(super) fn turn(aside: &mut Option<List>, mouse: Option<[i32; 2]>, signs: &Signs, now: Instant, moves: bool, busy: &mut bool) {
    let Some(list) = aside else { return };
    if let Some(p) = &mut list.panel {
        p.moves = moves;
    }
    if !moves && list.leaving() || !list.look_around(now) {
        *aside = None;
        return;
    }
    let hover = if list.leaving() { None } else { list.step(mouse, now) };
    for want in list.listen(hover, signs, now, moves) {
        if !list.obey(want) {
            *aside = None;
            return;
        }
    }
    if list.widget.is_none() && !list.leaving() {
        match aside.take().and_then(List::dismiss) {
            Some(fading) => *aside = Some(fading),
            None => return,
        }
    }
    if aside.as_mut().is_some_and(|l| !l.tidy(now, busy)) {
        *aside = None;
    }
}

/// The panel in `aside` when no dock is on its screen.
pub(super) fn alone(aside: &mut Option<List>, clicks: &[Click], mouse: Option<[i32; 2]>, signs: &Signs, moves: bool, busy: &mut bool) {
    // Read every time: the key also tells of a press since it was last asked, and an old one would cut a later fade.
    if stage::key(VK_ESCAPE) && aside.as_ref().is_some_and(List::leaving) {
        *aside = None;
    }
    for &(message, window, at) in clicks {
        if let Some(list) = aside.as_mut().filter(|l| l.layer.over as isize == window) {
            if let Some(p) = &mut list.panel {
                p.moves = moves;
            }
            press(aside, message, at);
            if let Some(list) = aside.take_if(|l| l.unpinned()) {
                *aside = list.dismiss();
            }
        }
    }
    turn(aside, mouse, signs, stage::now(), moves, busy);
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::acceptance::{title, visible, windows};
    use super::super::stage::{Script, SCRIPT};
    use super::*;
    use crate::apps::invented;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS};

    pub(in crate::glass) fn warm(windows: bool) -> Signs {
        let all = [[Some(62), Some(14)], [Some(47), Some(1)], [Some(42), Some(88)], [Some(44), Some(61)], [Some(51), None]];
        let few = [[None, Some(14)], [None; 2], [None; 2], [None, Some(61)], [None; 2]];
        Signs { heat: Some(heat::tests::invented(if windows { few } else { all }).into()), clock: "27/12/2026  11:04 PM".into(), ..Signs::default() }
    }

    pub(in crate::glass) fn script(change: impl FnOnce(&mut Script)) {
        SCRIPT.with_borrow_mut(change);
    }

    /// A Glass on two invented screens, the second one upright, with scripted time, mouse, keys and signs.
    pub(in crate::glass) struct Rig {
        pub(in crate::glass) glass: Glass,
        start: Instant,
        at: u64,
        pub(in crate::glass) s: [Screen; 2],
    }

    impl Rig {
        pub(in crate::glass) fn new(scale: f32, moves: bool) -> Rig {
            static HELD: OnceLock<bool> = OnceLock::new();
            HELD.get_or_init(|| unsafe {
                // On a busy computer a test does not ask for news for 5 seconds. Windows would put a picture of its own in front of its windows,
                // and bring them back later, also those that were minimized.
                windows_sys::Win32::UI::WindowsAndMessaging::DisableProcessWindowsGhosting();
                windows::Win32::System::Com::CoIncrementMTAUsage().is_ok()
            });
            let s = [([20000, 20000, 22560, 21440], 1), ([22560, 19696, 23640, 21616], 2)].map(|(area, id)| Screen { id, area, scale });
            let start = Instant::now();
            script(|script| {
                *script = Script { now: Some(start), mouse: Some([0, 0]), keys: Some(vec![]), front: Some(1), captured: Some(0), screens: Some(s.to_vec()), full: Some(vec![]), cover: Some(vec![]), game: None, filling: None, titled: None, games: None, animations: Some(moves), signs: Some(warm(false)) };
            });
            invented::open(&[("App", 101, 1)]);
            let glass = Glass { apps: invented::apps(&["App"]), docks: vec![], aside: None, ear: window(0, [0; 4], "Drift ear"), beat: Beat::default(), start, later: 0, pressed: None, always: false, parts: Parts::default(), reader: Reader::new(), heat: None, visit: None, panel: tray::Forgotten::default(), free: free::Free::new(None), trying: Default::default() };
            Rig { glass, start, at: 0, s }
        }

        /// Time goes on by `ms`, then one look with the mouse there.
        pub(in crate::glass) fn step(&mut self, ms: u64, mouse: [i32; 2]) -> bool {
            self.at += ms;
            let now = self.start + Duration::from_millis(self.at);
            script(|script| (script.now, script.mouse) = (Some(now), Some(mouse)));
            self.glass.step()
        }

        pub(in crate::glass) fn run(&mut self, ms: u64, mouse: [i32; 2]) {
            (0..ms / 10).for_each(|_| _ = self.step(10, mouse));
        }

        /// The middle of a screen, away from everything.
        pub(in crate::glass) fn away(&self, n: usize) -> [i32; 2] {
            [self.s[n].area[0] + 40, self.s[n].area[1] + 40]
        }

        /// Brings the dock of this screen and gives the status window and the place of the chip.
        fn chip(&mut self, n: usize) -> (HWND, [i32; 2]) {
            let edge = [self.s[n].area[0] + 500, self.s[n].area[3] - 1];
            self.run(1000, edge);
            let dock = self.glass.docks.iter().find(|d| d.screen.id == self.s[n].id).expect("a dock");
            let status = dock.status.as_ref().expect("a status piece");
            let ([x, w], top) = status.spot(Part::Heat).expect("the chip");
            (status.window() as HWND, [x + w / 2, top + 20])
        }

        /// The mouse goes there, and Windows would give a click to this window.
        pub(in crate::glass) fn point(&mut self, w: HWND, at: [i32; 2]) {
            self.step(0, at);
            crate::glass::hits::lands(w, at);
        }

        pub(in crate::glass) fn click(&mut self, w: HWND, at: [i32; 2]) {
            self.point(w, at);
            self.late(w, at);
        }

        /// A press that Windows gave to this window before it changed, or one that ends beside it.
        pub(in crate::glass) fn late(&mut self, w: HWND, at: [i32; 2]) {
            self.step(0, at);
            unsafe { (SendMessageW(w, WM_LBUTTONDOWN, 0, 0), SendMessageW(w, WM_LBUTTONUP, 0, 0)) };
            self.step(0, at);
        }

        pub(in crate::glass) fn right_click(&mut self, w: HWND, at: [i32; 2]) {
            self.point(w, at);
            unsafe { (SendMessageW(w, WM_RBUTTONDOWN, 0, 0), SendMessageW(w, WM_RBUTTONUP, 0, 0)) };
            self.step(0, at);
        }

        /// The menu of the status piece.
        fn menu(&self) -> Option<&List> {
            self.glass.docks.iter().find_map(|d| d.list.as_ref().filter(|l| l.of_widgets()))
        }

        fn press_chip(&mut self, n: usize) {
            let (w, at) = self.chip(n);
            self.click(w, at);
        }

        fn open(&mut self, n: usize) -> HWND {
            self.press_chip(n);
            let at = self.away(n);
            self.run(300, at);
            self.panel().layer.over
        }

        /// The one panel there is.
        fn panel(&self) -> &List {
            let all = self.all();
            assert_eq!(all.len(), 1, "one panel");
            all[0]
        }

        fn all(&self) -> Vec<&List> {
            self.glass.docks.iter().filter_map(|d| d.list.as_ref().filter(|l| l.panel.is_some())).chain(&self.glass.aside).collect()
        }

        fn pin_at(&self) -> [i32; 2] {
            let l = self.panel();
            [l.area[0] + l.area[2] - l.screen.px(22.0), l.area[1] + l.area[3] - l.screen.px(22.0) + l.low()]
        }

        fn more_at(&self) -> [i32; 2] {
            let l = self.panel();
            [l.area[0] + l.area[2] - l.screen.px(60.0), l.area[1] + l.area[3] - l.screen.px(22.0) + l.low()]
        }

        /// The pin or the button for more.
        fn button(&mut self, pin: bool) {
            let (w, at) = (self.panel().layer.over, if pin { self.pin_at() } else { self.more_at() });
            self.click(w, at);
        }

        /// The mouse goes, and the dock with it.
        fn leave(&mut self) {
            let at = self.away(0);
            self.run(1500, at);
            assert!(self.glass.docks.is_empty(), "the dock went");
        }

        fn keys(&mut self, down: &[u16]) {
            script(|script| script.keys = Some(down.to_vec()));
            let at = self.away(0);
            self.step(10, at);
            script(|script| script.keys = Some(vec![]));
        }

        /// The fade, and what is shown.
        fn fade(&self) -> f32 {
            self.panel().panel.as_ref().unwrap().fade.look_at(stage::now())[0]
        }

        fn shown(&self) -> Option<([i32; 2], u8, [i32; 2])> {
            self.panel().panel.as_ref().unwrap().shown
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            SCRIPT.take();
        }
    }

    fn there(w: HWND) -> bool {
        unsafe { IsWindow(w) != 0 }
    }

    fn through(w: HWND) -> bool {
        unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) & WS_EX_TRANSPARENT as isize != 0 }
    }

    /// The dock's own menu.
    const OWN: [&str; 2] = ["Add widgets", "Settings"];

    fn pinned(moves: bool) -> (Rig, HWND) {
        let mut rig = Rig::new(1.0, moves);
        let w = rig.open(0);
        rig.button(true);
        assert!(rig.glass.aside.as_ref().is_some_and(List::stays) && rig.glass.docks[0].list.is_none(), "pinned");
        (rig, w)
    }

    #[test]
    fn a_pinned_panel_stays_and_does_not_hold_the_dock() {
        let (mut rig, w) = pinned(true);
        let area = rig.panel().area;
        script(|s| s.front = Some(2));
        rig.keys(&[]);
        rig.keys(&[VK_LBUTTON]);
        rig.keys(&[VK_ESCAPE]);
        assert!(rig.panel().layer.over == w && visible(w));
        rig.leave();
        assert!(rig.panel().area == area && visible(w));
        assert!(!rig.step(10, rig.away(0)), "nothing moves");
        let shown = rig.shown();
        rig.run(700, rig.away(0));
        assert_eq!(rig.shown(), shown);
        rig.chip(0);
        rig.glass.parts.bin = false; // the dock is built again
        rig.chip(0);
        assert_eq!((rig.panel().layer.over, rig.panel().area), (w, area));
    }

    #[test]
    fn unpin_with_the_dock_makes_it_the_open_panel_again() {
        let (mut rig, w) = pinned(true);
        rig.chip(0);
        let area = rig.panel().area;
        rig.button(true);
        assert!(rig.glass.aside.is_none() && rig.glass.docks[0].list.as_ref().is_some_and(|l| l.layer.over == w && l.area == area));
        rig.run(200, rig.away(0));
        assert!(rig.glass.docks[0].list.is_some(), "it stays open");
        rig.keys(&[VK_LBUTTON]);
        rig.run(200, rig.away(0));
        assert!(rig.all().is_empty() && !there(w), "a press outside closes it");
    }

    #[test]
    fn unpin_without_the_dock_fades_it_away() {
        let (mut rig, w) = pinned(true);
        rig.leave();
        rig.button(true);
        assert!(through(w), "the mouse goes through from the first step");
        rig.run(70, rig.away(0));
        assert!(there(w) && rig.fade() > 0.0 && rig.fade() < 1.0);
        rig.run(100, rig.away(0));
        assert!(rig.all().is_empty() && !there(w));
    }

    #[test]
    fn the_chip_closes_a_pinned_panel_and_opens_no_other() {
        let (mut rig, w) = pinned(true);
        rig.press_chip(0);
        assert!(rig.panel().leaving());
        rig.run(300, rig.away(0));
        assert!(rig.all().is_empty() && !there(w));
    }

    #[test]
    fn a_second_click_on_the_chip_turns_the_fading_panel_round_without_a_jump() {
        for pin in [false, true] {
            let mut rig = Rig::new(1.0, true);
            let w = rig.open(0);
            if pin {
                rig.button(true);
            }
            let (status, at) = rig.chip(0);
            rig.click(status, at);
            rig.step(70, at);
            let (before, fade) = (rig.shown(), rig.fade());
            assert!(fade > 0.0 && fade < 1.0 && through(w));
            rig.click(status, at);
            assert_eq!((rig.shown(), rig.panel().layer.over), (before, w), "pinned: {pin}");
            rig.run(300, at);
            assert!(!rig.panel().leaving() && rig.panel().stays() == pin && rig.glass.aside.is_some() == pin && rig.fade() == 1.0);
        }
    }

    #[test]
    fn it_opens_in_200_ms_from_8_px_below_and_closes_in_150() {
        let mut rig = Rig::new(1.0, true);
        rig.press_chip(0);
        let (_, alpha, _) = rig.shown().unwrap();
        assert_eq!((alpha, rig.panel().low()), (0, 8));
        let at = rig.away(0);
        rig.run(100, at);
        let (_, alpha, _) = rig.shown().unwrap();
        assert!(alpha > 0 && alpha < 255 && rig.panel().low() < 8);
        rig.step(100, at);
        assert_eq!((rig.shown().unwrap().1, rig.panel().low()), (255, 0), "there after 200 ms");
        rig.run(100, at); // the rings take a little longer
        assert!(!rig.step(10, at), "at rest");
        assert_eq!((rig.shown().unwrap().1, rig.panel().low()), (255, 0));
        let w = rig.panel().layer.over;
        rig.keys(&[VK_LBUTTON]);
        assert!(rig.panel().leaving() && through(w));
        rig.run(140, at);
        assert!(there(w) && rig.panel().low() > 4);
        rig.run(20, at);
        assert!(!there(w));
    }

    #[test]
    fn esc_and_animations_off_need_one_step() {
        let mut rig = Rig::new(1.0, true);
        let w = rig.open(0);
        rig.keys(&[VK_ESCAPE]);
        assert!(rig.all().is_empty() && !there(w));
        let w = rig.open(0);
        rig.keys(&[VK_LBUTTON]);
        rig.keys(&[VK_ESCAPE]);
        assert!(rig.all().is_empty() && !there(w), "also the fading one");

        let mut rig = Rig::new(1.0, false);
        rig.press_chip(0);
        assert_eq!((rig.shown().unwrap().1, rig.panel().low()), (255, 0));
        let small = rig.panel().area;
        rig.button(false);
        assert!(rig.panel().area[3] > small[3] && !rig.step(10, rig.away(0)));
        let w = rig.panel().layer.over;
        rig.keys(&[VK_LBUTTON]);
        assert!(rig.all().is_empty() && !there(w));
    }

    #[test]
    fn the_menu_leaves_a_pinned_panel_as_it_is_and_moves_a_normal_one() {
        let (mut rig, w) = pinned(true);
        rig.leave();
        super::super::show_heat();
        rig.step(10, rig.away(0));
        assert!(rig.glass.docks.is_empty() && rig.panel().layer.over == w);

        let mut rig = Rig::new(1.0, false);
        let w = rig.open(0);
        super::super::show_heat();
        rig.step(10, rig.away(0));
        assert_eq!(rig.panel().layer.over, w);
        super::super::show_heat();
        rig.step(10, rig.away(1));
        assert!(rig.panel().layer.over != w && !there(w) && rig.panel().screen.id == 2);
    }

    #[test]
    fn the_menu_keeps_a_normal_panel_that_it_was_in_front_of() {
        let mut rig = Rig::new(1.0, false);
        let w = rig.open(0);
        super::super::show_heat();
        script(|s| s.front = Some(2)); // the menu
        rig.step(10, rig.away(0));
        rig.step(10, rig.away(0));
        assert_eq!(rig.panel().layer.over, w);
    }

    fn crowd(n: usize) -> Apps {
        let names: Vec<String> = (1..=n).map(|n| format!("App number {n}")).collect();
        invented::apps(&names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    #[test]
    fn a_dock_that_comes_back_wider_has_the_pinned_panel_above_it() {
        let mut rig = Rig::new(1.0, true);
        rig.open(1);
        rig.button(true);
        rig.button(false);
        rig.leave();
        let before = rig.panel().area;
        rig.glass.apps = crowd(14);
        rig.chip(1);
        rig.run(500, [rig.s[1].area[0] + 500, rig.s[1].area[3] - 1]);
        let (dock, [x, y, w, h], s) = (&rig.glass.docks[0], rig.panel().area, rig.s[1]);
        assert!(x < dock.widest()[2], "the dock reaches under it");
        assert!(y + h <= dock.top(), "{:?} and the dock from {}", rig.panel().area, dock.top());
        let now = List::place(&dock.stand(), rig.panel().widget.as_ref().unwrap());
        assert_eq!(Some(rig.panel().area), now, "where one opened now would stand, not {before:?}");
        assert!(x >= s.area[0] && x + w <= s.area[2] && y >= s.area[1]);
    }

    #[test]
    fn a_fading_panel_finishes_when_its_dock_is_built_again() {
        let mut rig = Rig::new(1.0, true);
        let w = rig.open(0);
        let (status, at) = rig.chip(0);
        rig.click(status, at);
        rig.glass.parts.bin = false;
        rig.step(40, at);
        assert!(there(w) && rig.panel().leaving());
        rig.run(200, at);
        assert!(!there(w) && rig.all().is_empty());
    }

    #[test]
    fn the_windows_of_an_app_are_above_the_pinned_panel_and_keep_the_mouse() {
        for cards in [true, false] {
            above_the_pinned_panel(cards);
        }
    }

    /// Live pictures of the windows, or the list of their names.
    fn above_the_pinned_panel(cards: bool) {
        let mut rig = Rig::new(1.0, false);
        rig.glass.apps = crowd(18);
        // Every app has six windows: a click on one brings a list that is high enough to reach down to the panel.
        let names: Vec<String> = (1..=18).map(|n| format!("App number {n}")).collect();
        invented::open(&(0..108).map(|n| (names[n / 6].as_str(), 100 + n as isize, 2)).collect::<Vec<_>>());
        // From above: on this full, narrow dock an icon that has grown under the mouse reaches up over the chip.
        let (chip, at) = rig.chip(1);
        let away = rig.away(1);
        rig.run(300, away);
        rig.click(chip, at);
        rig.run(300, away);
        let panel = rig.panel().layer.over;
        rig.button(true);
        rig.chip(1);
        let dock = &rig.glass.docks[0];
        let i = dock.items.len() - 3;
        let ([left, wide], over, y) = (dock.seen.spots.items[i].map(|v| v as i32), dock.base.layer.over, dock.top() + rig.s[1].px(30.0));
        script(|s| s.mouse = Some([left + wide / 2, y]));
        if cards {
            unsafe { (SendMessageW(over, WM_LBUTTONDOWN, 1, 0), SendMessageW(over, WM_LBUTTONUP, 0, 0)) };
        } else {
            let rows = dock.items[i].list();
            rig.glass.docks[0].show_list(Some(i), rows);
        }
        rig.step(10, [left + wide / 2, y]);
        let above = |menu: HWND| std::iter::successors(Some(panel), |w| Some(unsafe { GetWindow(*w, GW_HWNDPREV) }).filter(|w| !w.is_null())).any(|w| w == menu);
        let open = |rig: &Rig| {
            let d = &rig.glass.docks[0];
            let card = d.cards_shown();
            card.or(d.list.as_ref().map(|l| (l.layer.over, l.area)))
        };
        let (menu, area) = open(&rig).expect("the windows");
        assert_eq!(rig.glass.docks[0].cards_open(), cards);
        assert!(above(menu), "as it opens");
        // On the list and on the lower row of the panel beneath.
        let ([mx, my, mw, mh], [x, y, w, h]) = (area, rig.panel().area);
        let both = [mx.max(x + 10) + 1, y + h - 15];
        assert!(both[0] < (mx + mw).min(x + w) && both[1] >= my && both[1] < my + mh, "they overlap: {:?} and {:?}", [mx, my, mw, mh], [x, y, w, h]);
        let picture = |rig: &Rig| rig.panel().panel.as_ref().unwrap().picture.px.clone();
        let plain = picture(&rig);
        rig.run(100, both);
        assert!(picture(&rig) == plain, "the mouse on the list is not on the panel");
        // Drawn anew, smaller and with a gliding size.
        script(|s| s.signs = Some(warm(true)));
        rig.run(500, both);
        assert!(rig.panel().area[3] < h && above(menu), "fewer rows");
        script(|s| (s.signs, s.animations) = (Some(warm(false)), Some(true)));
        rig.run(500, both);
        // Sent by hand: the button lies under the list, and Windows gives a click there to the list.
        let (under, more) = (rig.panel().layer.over, rig.more_at());
        rig.late(under, more);
        rig.run(400, both);
        assert!(rig.panel().area[3] > h && above(menu), "glided");
        rig.keys(&[VK_ESCAPE]);
        assert!(open(&rig).is_none(), "the list is gone");
        // There and away again: the button was pressed under the list, and only a look at the mouse takes that light back.
        let [x, y, _, h] = rig.panel().area;
        let row = [x + 20, y + h - 15];
        rig.step(10, row);
        rig.run(100, rig.away(1));
        let plain = picture(&rig);
        rig.step(10, row);
        assert!(picture(&rig) != plain, "without the list the row lights up there");
    }

    #[test]
    fn the_chip_of_another_screen_leaves_one_panel() {
        for pin in [false, true] {
            let mut rig = Rig::new(1.0, true);
            let w = rig.open(0);
            if pin {
                rig.button(true);
            }
            rig.press_chip(1);
            assert!(rig.panel().screen.id == 2 && !there(w), "pinned: {pin}");
        }
    }

    /// Where the mouse is with the dock away, and where it holds the dock.
    fn rests(rig: &Rig, away: bool) -> [i32; 2] {
        if away { rig.away(0) } else { [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1] }
    }

    #[test]
    fn full_screen_a_changed_screen_and_no_temperatures_take_the_pinned_panel() {
        // And whether it fades.
        let changes: [(fn(&mut Rig), bool); 4] = [
            (|rig| {
                let area = rig.s[0].area;
                script(|s| s.full = Some(vec![area]));
            }, true),
            (|rig| {
                let s = rig.s;
                script(|script| script.screens = Some(vec![Screen { scale: 1.5, ..s[0] }, s[1]]));
            }, false),
            (|rig| {
                let s = rig.s;
                script(|script| script.screens = Some(vec![s[1]]));
            }, false),
            (|rig| {
                rig.glass.chip(false);
                script(|s| s.signs.as_mut().unwrap().heat = None);
            }, true),
        ];
        for (n, (change, fades)) in changes.into_iter().enumerate() {
            for away in [true, false] {
                let (mut rig, w) = pinned(true);
                if away {
                    rig.leave();
                }
                let at = rests(&rig, away);
                change(&mut rig);
                if fades {
                    for _ in 0..=LOOKS / 10 + 2 {
                        if !rig.panel().leaving() {
                            rig.step(10, at);
                        }
                    }
                    assert!(rig.panel().leaving() && through(w), "change {n}, away: {away}");
                    rig.run(70, at);
                    assert!(there(w) && rig.fade() > 0.0 && rig.fade() < 1.0, "half-way, change {n}, away: {away}");
                    rig.run(100, at);
                } else {
                    rig.run(LOOKS + 20, at);
                }
                assert!(rig.all().is_empty() && !there(w), "change {n}, away: {away}");
            }
        }
    }

    #[test]
    fn a_dock_that_goes_for_a_full_screen_app_lets_the_panel_finish_its_fade() {
        let (mut rig, w) = pinned(true);
        let (at, area) = (rests(&rig, false), rig.s[0].area);
        rig.chip(0);
        // The panel looks first, the dock 50 ms later.
        rig.glass.aside.as_mut().unwrap().panel.as_mut().unwrap().looked = rig.start;
        rig.glass.docks[0].looked = rig.at + 50 - LOOKS;
        script(|s| s.full = Some(vec![area]));
        rig.step(10, at);
        assert!(rig.panel().leaving() && !rig.glass.docks.is_empty());
        rig.run(70, at);
        assert!(rig.glass.docks.is_empty() && there(w) && rig.fade() > 0.0 && rig.fade() < 1.0);
        rig.run(100, at);
        assert!(rig.all().is_empty() && !there(w));
    }

    #[test]
    fn a_pinned_panel_survives_a_gap_in_the_numbers_until_they_are_switched_off() {
        for away in [true, false] {
            let gap = || {
                let (mut rig, w) = pinned(true);
                if away {
                    rig.leave();
                }
                let (at, high) = (rests(&rig, away), rig.panel().area[3]);
                script(|s| s.signs.as_mut().unwrap().heat = None);
                rig.run(1000, at);
                assert!(rig.panel().layer.over == w && rig.panel().stays() && visible(w), "away: {away}");
                assert_eq!(rig.glass.docks.is_empty(), away);
                (rig, w, at, high)
            };
            let (mut rig, w, at, high) = gap();
            script(|s| s.signs = Some(warm(true)));
            rig.run(500, at);
            assert!(rig.panel().layer.over == w && rig.panel().area[3] < high, "the new numbers are shown, away: {away}");
            rig.glass.chip(false);
            script(|s| s.signs.as_mut().unwrap().heat = None);
            rig.run(300, at);
            assert!(rig.all().is_empty() && !there(w), "switched off, away: {away}");
            drop(rig);

            let (mut rig, w, at, _) = gap();
            rig.button(true);
            rig.run(70, at);
            assert!(through(w) && there(w) && rig.fade() > 0.0 && rig.fade() < 1.0, "unpinned in the gap, away: {away}");
            rig.run(200, at);
            assert!(rig.all().is_empty() && !there(w));
        }
    }

    #[test]
    fn a_pin_during_the_opening_and_no_more_during_the_closing() {
        let mut rig = Rig::new(1.0, true);
        rig.press_chip(0);
        rig.run(50, rig.away(0));
        rig.button(true);
        rig.run(300, rig.away(0));
        assert!(rig.panel().stays() && rig.fade() == 1.0);

        let mut rig = Rig::new(1.0, true);
        let w = rig.open(0);
        let (area, more) = (rig.panel().area, rig.more_at());
        rig.keys(&[VK_LBUTTON]);
        rig.late(w, more);
        assert_eq!(rig.panel().area[2..], area[2..]);
        assert_eq!(rig.panel().widget.as_ref().unwrap().state()["open"], false);
    }

    #[test]
    fn a_click_for_a_closed_window_does_nothing() {
        let mut rig = Rig::new(1.0, false);
        let w = rig.open(0);
        rig.keys(&[VK_ESCAPE]);
        CLICKS.with_borrow_mut(|all| all.push((WM_LBUTTONDOWN, w as isize, [0, 0])));
        rig.step(10, rig.away(0));
        assert!(rig.all().is_empty());
    }

    /// Also while pinned, and on the upright screen, where the big panel has to stand above the dock.
    #[test]
    fn the_size_glides_from_the_lower_right_corner_and_stays_on_the_screen() {
        for (scale, n, pin) in [1.0, 1.25, 1.5, 1.75, 2.0].into_iter().flat_map(|s| [(s, 0, false), (s, 1, false), (s, 1, true)]) {
            let mut rig = Rig::new(scale, true);
            rig.open(n);
            if pin {
                rig.button(true);
                rig.leave(); // or the dock would still be on its way
            }
            let small = rig.panel().area;
            for turn in 0..2 {
                rig.button(false);
                let (mut last, mut between) = (rig.panel().area, false);
                for _ in 0..40 {
                    rig.step(10, rig.away(n));
                    let [x, y, w, h] = rig.panel().area;
                    let (s, at) = (rig.panel().screen, format!("{scale} on {n}, pinned {pin}, turn {turn}: {last:?} to {:?}", rig.panel().area));
                    assert!(x + w == small[0] + small[2] && x >= s.area[0] && y >= s.area[1], "{at}");
                    // The lower edge never jumps: where it has to move it glides.
                    assert!((y + h - last[1] - last[3]).abs() <= s.px(20.0), "{at}");
                    between |= w != last[2] || h != last[3];
                    last = [x, y, w, h];
                }
                let at = format!("{scale} on {n}, pinned {pin}, turn {turn}");
                assert!(between, "{at}: it moved");
                assert!(!rig.step(10, rig.away(n)), "{at}: it came to rest");
                let l = rig.panel();
                let around = 2 * l.screen.px(30.0);
                let exact = List::shadow(&l.screen, [l.area[2], l.area[3]], l.light, l.layer.glass.is_some(), l.widget.as_ref().unwrap().round());
                let used = cut(&l.frame, [l.area[2] + around, l.area[3] + around]);
                assert!(used.w == exact.w && used.px == exact.px, "at rest the frame of this size");
            }
            assert_eq!(rig.panel().area, small);
        }
    }

    #[test]
    fn a_pinned_panel_takes_light_or_dark_and_fewer_rows() {
        let (mut rig, w) = pinned(true);
        rig.leave();
        let (area, light) = (rig.panel().area, rig.panel().light);
        std::env::set_var("SystemUsesLightTheme", if light { "0" } else { "1" });
        rig.run(LOOKS + 20, rig.away(0));
        std::env::set_var("SystemUsesLightTheme", if light { "1" } else { "0" });
        assert!(rig.panel().light != light && rig.panel().area == area && rig.panel().layer.over == w);
        script(|s| s.signs = Some(warm(true)));
        rig.run(500, rig.away(0));
        let [x, y, width, high] = rig.panel().area;
        assert!(high < area[3] && x + width == area[0] + area[2] && y + high == area[1] + area[3], "{area:?} and then {:?}", rig.panel().area);
        assert!(!rig.step(10, rig.away(0)));
    }

    #[test]
    fn a_fading_panel_without_its_widget_keeps_its_ground() {
        for name in ["SystemUsesLightTheme", "EnableTransparency"] {
            let (mut rig, _) = pinned(true);
            rig.leave();
            script(|s| s.signs.as_mut().unwrap().heat = None);
            rig.run(500, rig.away(0));
            let (light, glass) = (rig.panel().light, rig.panel().layer.glass.is_some());
            rig.button(true);
            rig.run(30, rig.away(0));
            assert!(rig.panel().leaving() && rig.panel().widget.is_none());
            rig.glass.aside.as_mut().unwrap().panel.as_mut().unwrap().looked = rig.start;
            let was = theme(name);
            std::env::set_var(name, if was { "0" } else { "1" });
            rig.step(10, rig.away(0));
            std::env::set_var(name, if was { "1" } else { "0" });
            assert!(rig.panel().leaving() && rig.panel().light == light && rig.panel().layer.glass.is_some() == glass && glass, "{name}");
            assert!(rig.panel().frame.w > 0, "{name}");
            rig.run(200, rig.away(0));
            assert!(rig.all().is_empty());
        }
    }

    #[test]
    fn a_hundred_rounds_leave_nothing_behind() {
        let mut rig = Rig::new(1.0, true);
        let round = |rig: &mut Rig| {
            rig.press_chip(0);
            rig.run(250, rig.away(0));
            rig.button(true);
            rig.run(50, rig.away(0));
            rig.button(true);
            rig.run(50, rig.away(0));
            rig.press_chip(0);
            rig.run(200, rig.away(0));
            assert!(rig.all().is_empty());
        };
        let held = || unsafe { [GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS), windows().len() as u32] };
        (0..3).for_each(|_| round(&mut rig));
        // Windows counts for the whole program, and the tests beside this one draw too. What a round leaves behind is there every time.
        let quiet = (0..5).any(|_| {
            let before = held();
            (0..100).for_each(|_| round(&mut rig));
            let after = held();
            println!("{before:?} and then {after:?}");
            before.iter().zip(after).all(|(b, a)| a < b + 15)
        });
        assert!(quiet, "every hundred rounds leave something behind");
        assert!(!windows().into_iter().any(|w| visible(w) && title(w).starts_with("Temperatures")));
    }

    /// The time of one step of the size glide at 200 %, drawing and showing. For the report, not a limit.
    #[test]
    #[ignore = "measure"]
    fn how_long_a_step_of_the_glide_takes() {
        for n in [0, 1] {
            let mut rig = Rig::new(2.0, true);
            rig.open(n);
            for turn in ["more", "less"] {
                let from = std::time::Instant::now();
                rig.button(false);
                let click = from.elapsed().as_secs_f32() * 1000.0;
                let (mut times, mut draw, mut show, mut cuts) = (vec![], 0.0f32, 0.0f32, 0.0f32);
                for i in 0..30 {
                    let at = rig.away(n);
                    let from = std::time::Instant::now();
                    rig.step(10, at);
                    times.push(from.elapsed().as_secs_f32() * 1000.0);
                    if i == 10 {
                        let l = rig.panel();
                        let around = 2 * l.screen.px(30.0);
                        let from = std::time::Instant::now();
                        let picture = l.draw().unwrap();
                        draw = from.elapsed().as_secs_f32() * 1000.0;
                        let from = std::time::Instant::now();
                        picture.show_faded(l.layer.over, l.area[0] - around / 2, l.area[1] - around / 2, [l.screen.area[0], l.screen.area[2]], 255);
                        show = from.elapsed().as_secs_f32() * 1000.0;
                        let from = std::time::Instant::now();
                        std::hint::black_box(cut(&l.frame, [l.area[2] + around, l.area[3] + around]));
                        cuts = from.elapsed().as_secs_f32() * 1000.0;
                    }
                }
                let most = times.iter().fold(0.0, |a: f32, b| a.max(*b));
                println!("screen {n}, {turn}: click {click:.1} ms, steps middle {:.1} ms, most {most:.1} ms; draw {draw:.1} (of it cut {cuts:.1}), show {show:.1}", times[10]);
            }
        }
        // New numbers while the big panel is pinned: only the rings glide.
        let mut rig = Rig::new(2.0, true);
        rig.open(0);
        rig.button(true);
        rig.button(false);
        rig.leave();
        for (turn, ssd) in [(1, 90), (2, 20), (3, 70)] {
            let now = [[Some(ssd), Some(100 - ssd)], [Some(ssd), Some(ssd)], [Some(ssd), Some(100 - ssd)], [Some(ssd), Some(ssd)], [Some(ssd), None]];
            script(|s| s.signs = Some(Signs { heat: Some(heat::tests::invented(now).into()), ..warm(false) }));
            let times: Vec<f32> = (0..24).map(|_| {
                let at = rig.away(0);
                let from = std::time::Instant::now();
                rig.step(10, at);
                from.elapsed().as_secs_f32() * 1000.0
            }).collect();
            let most = times.iter().fold(0.0, |a: f32, b| a.max(*b));
            println!("rings, pinned and open, {turn}: steps middle {:.1} ms, most {most:.1} ms", times[10]);
            rig.run(300, rig.away(0));
        }
    }

    #[test]
    fn the_menu_has_two_rows_and_leaves_a_pinned_panel_alone() {
        for moves in [true, false] {
            let mut rig = Rig::new(1.0, moves);
            let (w, at) = rig.chip(0);
            rig.right_click(w, at);
            assert_eq!(rig.menu().expect("the menu").texts, OWN);
            rig.right_click(w, at);
            assert!(rig.menu().is_none(), "a second click only closes it");
            let (mut rig, _) = pinned(moves);
            let (w, at) = rig.chip(0);
            rig.right_click(w, at);
            assert!(rig.menu().is_some() && rig.panel().stays());
        }
    }

    #[test]
    fn a_left_click_beside_the_open_menu_opens_that_part() {
        let mut rig = Rig::new(1.0, true);
        let (w, at) = rig.chip(0);
        rig.right_click(w, at);
        rig.click(w, at);
        assert!(rig.menu().is_none() && !rig.panel().stays(), "the panel of the chip, not pinned");
        rig.right_click(w, at);
        assert!(rig.menu().is_some(), "the menu instead of the panel");
        rig.run(600, at);
        assert!(rig.all().is_empty());
    }

    #[test]
    fn the_menu_has_a_place_without_the_arrow() {
        let mut rig = Rig::new(1.0, true);
        rig.glass.parts.arrow = false;
        let (w, at) = rig.chip(0);
        rig.right_click(w, at);
        let l = rig.menu().expect("the menu");
        assert!(l.area[0] >= rig.s[0].area[0] && l.area[0] + l.area[2] <= rig.s[0].area[2], "{:?}", l.area);
    }

    /// The way in that is always there: Start, the bin and both ends, also when every part of the status piece is off.
    #[test]
    fn the_dock_itself_has_the_menu_too() {
        for bare in [false, true] {
            let mut rig = Rig::new(1.0, true);
            if bare {
                rig.glass.parts = Parts { arrow: false, heat: true, signs: false, clock: false, ..rig.glass.parts };
            }
            let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
            rig.run(1000, edge);
            let dock = &mut rig.glass.docks[0];
            if bare {
                dock.status = None; // as when the chip has no room
            }
            let (w, spots, y) = (dock.base.layer.over, &dock.seen.spots, dock.top() + dock.base.size / 2);
            let middle = |[left, wide]: [f32; 2]| (left + wide / 2.0) as i32;
            let places = [middle(spots.items[0]), middle(*spots.items.last().unwrap()), spots.left + 2, spots.right - 3];
            for x in places {
                rig.right_click(w, [x, y]);
                let l = rig.menu().unwrap_or_else(|| panic!("the menu at {x}, bare {bare}"));
                assert_eq!(l.texts, OWN);
                assert!(l.area[0] >= rig.s[0].area[0] && l.area[0] <= x && l.area[1] + l.area[3] <= y, "above that place: {:?}", l.area);
                rig.right_click(w, [x, y]);
                assert!(rig.menu().is_none(), "a second click only closes it");
            }
            rig.right_click(w, [places[0], y]);
            rig.right_click(w, [places[1], y]);
            assert!(rig.menu().is_some_and(|l| l.item != Some(0)), "at the other place at once");
        }
    }
}
