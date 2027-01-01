//! What is shown when. Only rules and no Windows in here, so that small tests can check them.

/// What runs for a while, the most important one first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Thing {
    Call,
    Meeting,
    Timer,
    Copying,
    Music,
    /// The microphone or the camera is in use.
    Privacy,
}

/// What is below the island.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Below {
    #[default]
    Free,
    /// A title bar, or the tabs of a browser.
    Bar,
    /// An app or a game that fills the screen.
    Full,
}

/// What the mouse is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum On {
    #[default]
    Nothing,
    Main,
    Beside,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Form {
    #[default]
    Away,
    /// Nothing runs: a short line at the edge of the screen.
    Line,
    /// The line, opened by the mouse: the time and one number.
    Clock,
    /// 8 px high at the edge of the screen.
    Tiny(Thing),
    /// A pill, and what comes second in a small round piece beside it.
    Small(Thing, Option<Thing>),
    /// Something short, like the volume. It has the size of a pill.
    News,
    Large(Thing),
    /// The quick tools, after a click.
    Tools,
}

/// ms the mouse rests on it before it opens, so that it stays small when the mouse only passes.
const RESTS: u64 = 120;
/// ms on the line. Longer, because the mouse often crosses the top edge.
const RESTS_LINE: u64 = 400;
/// ms until it closes after the mouse left.
const LEAVES: u64 = 350;

/// Two show at a time. Whoever is heard or seen always gets the second place, everything else waits in its order.
fn beside(running: &[Thing]) -> Option<Thing> {
    let others = running.get(1..)?;
    others.iter().find(|t| **t == Thing::Privacy).or(others.first()).copied()
}

/// The longest a pill with a cross waits for the mouse.
const HELD: u64 = 30_000;

#[derive(Default)]
pub struct Show {
    form: Form,
    /// Until when the news stays, and what opens when the mouse goes to it.
    news: u64,
    about: Option<Thing>,
    /// These news have a cross, and wait while the mouse is on them.
    holds: bool,
    /// Not longer than until then, also with a mouse that was left there.
    held_to: u64,
    /// What the mouse is on, and since when.
    on: On,
    since: u64,
    open: Option<Thing>,
    /// The mouse touched the tiny piece. So it is a pill until the mouse is gone.
    called: bool,
    /// What was open ended under the mouse. Nothing else opens there before the mouse was away.
    spent: bool,
    clock: bool,
    tools: bool,
    /// The microphone was muted from here.
    pub muted: bool,
    /// The person switched the island off.
    pub off: bool,
}

impl Show {
    /// Nothing changes while the person has it open, so news are left out then.
    pub fn news(&mut self, now: u64, time: u64, about: Option<Thing>) {
        if self.open.is_none() && !self.tools {
            (self.news, self.about, self.holds, self.held_to) = (now + time, about, false, now + HELD);
        }
    }

    /// The news just told have a cross.
    pub fn hold(&mut self) {
        self.holds = true;
    }

    /// The person pressed the cross.
    pub fn close(&mut self) {
        (self.news, self.holds) = (0, false);
    }

    pub fn mouse(&mut self, now: u64, on: On) {
        if on != self.on {
            (self.on, self.since) = (on, now);
        }
    }

    /// Opens it at once. What shows the time, and what opens out of it, opens the tools.
    pub fn click(&mut self) {
        (self.since, self.spent) = (0, false);
        use Thing::{Music, Privacy};
        self.tools |= match self.form {
            Form::Line | Form::Clock => true,
            Form::Small(Music | Privacy, _) => self.on == On::Main,
            Form::Large(Music | Privacy) => true,
            // Muted: these pills carry the sign, and the tools give the microphone back.
            Form::Small(Thing::Timer | Thing::Meeting | Thing::Copying, _) => self.muted && self.on == On::Main,
            Form::Large(Thing::Timer | Thing::Meeting | Thing::Copying) => self.muted,
            _ => false,
        };
    }

    /// A button of the tools leads to what it started.
    pub fn open(&mut self, thing: Thing) {
        (self.tools, self.open) = (false, Some(thing));
    }

    /// The gap above it belongs to it now, so that the way from the edge of the screen to the pill does not close it.
    pub fn catches(&self) -> bool {
        self.called || self.open.is_some() || self.tools
    }

    pub fn step(&mut self, now: u64, running: &[Thing], below: Below) -> Form {
        let rested = now.saturating_sub(self.since);
        match (self.on, self.form) {
            (On::Nothing, _) if rested >= LEAVES => (self.open, self.called, self.spent, self.clock, self.tools) = (None, false, false, false, false),
            (On::Nothing, _) => {}
            (_, Form::Line) if rested >= RESTS_LINE && !self.spent => self.clock = true,
            (_, Form::Tiny(_)) if rested >= RESTS => (self.called, self.since) = (true, now),
            (on, Form::Small(main, second)) if rested >= RESTS && !self.spent => {
                self.open = second.filter(|_| on == On::Beside).or(Some(main));
            }
            (_, Form::News) if rested >= RESTS && self.about.is_some() => (self.open, self.news) = (self.about, 0),
            _ => {}
        }
        if self.open.is_some_and(|t| !running.contains(&t)) {
            (self.open, self.spent) = (None, true);
        }
        if below == Below::Full {
            (self.open, self.called, self.tools) = (None, false, false);
        }
        self.tools &= !self.off;
        self.clock &= below != Below::Full && running.is_empty();
        if self.holds && self.form == Form::News && self.on != On::Nothing && self.news > 0 {
            self.news = self.news.max((now + LEAVES).min(self.held_to));
        }
        self.form = match running {
            _ if below == Below::Full || self.off => Form::Away,
            _ if self.tools => Form::Tools,
            _ if self.open.is_some() => self.open.map(Form::Large).unwrap_or_default(),
            _ if now < self.news => Form::News,
            [] if self.clock => Form::Clock,
            [] => Form::Line,
            [first, ..] if below == Below::Bar && !self.called => Form::Tiny(*first),
            [first, ..] => Form::Small(*first, beside(running)),
        };
        self.form
    }

    /// When step() has something to do again, also if nothing happens until then.
    pub fn next(&self, now: u64) -> Option<u64> {
        let mouse = match (self.on, self.form) {
            (On::Nothing, _) => (self.open.is_some() || self.called || self.spent || self.clock || self.tools).then_some(self.since + LEAVES),
            (_, Form::Line) => (!self.spent).then_some(self.since + RESTS_LINE),
            (_, Form::Tiny(_)) => Some(self.since + RESTS),
            (_, Form::Small(..)) => (!self.spent).then_some(self.since + RESTS),
            (_, Form::News) => self.about.map(|_| self.since + RESTS),
            _ => None,
        };
        mouse.into_iter().chain((now < self.news).then_some(self.news)).min()
    }
}

#[cfg(test)]
mod tests {
    use super::{Below::*, Thing::*, *};

    #[test]
    fn a_large_pill_gives_a_muted_microphone_back() {
        let mut show = Show { muted: true, ..Show::default() };
        show.open(Timer);
        assert_eq!(show.step(0, &[Timer], Free), Form::Large(Timer));
        show.click();
        assert_eq!(show.step(1, &[Timer], Free), Form::Tools);
    }

    #[test]
    fn a_mouse_left_on_a_pill_with_a_cross_does_not_hold_it_for_ever() {
        let mut show = Show::default();
        show.news(0, 5000, None);
        show.hold();
        show.step(0, &[], Free);
        show.mouse(0, On::Main);
        assert_eq!(show.step(20_000, &[], Free), Form::News);
        assert_ne!(show.step(HELD + 1, &[], Free), Form::News);
    }

    #[test]
    fn the_most_important_thing_is_in_the_pill_and_the_second_beside_it() {
        let form = |running: &[Thing]| Show::default().step(0, running, Free);
        assert_eq!(form(&[]), Form::Line, "nothing runs");
        assert_eq!(form(&[Music]), Form::Small(Music, None));
        assert_eq!(form(&[Call, Meeting, Timer, Copying, Music]), Form::Small(Call, Some(Meeting)));
        assert_eq!(form(&[Timer, Copying, Music, Privacy]), Form::Small(Timer, Some(Privacy)), "who listens is never hidden");
        assert_eq!(form(&[Privacy]), Form::Small(Privacy, None));
    }

    #[test]
    fn news_take_over_for_a_moment_and_then_the_former_comes_back() {
        let mut s = Show::default();
        s.step(0, &[Music], Free);
        s.news(100, 1600, None);
        assert_eq!((s.step(100, &[Music], Free), s.next(100)), (Form::News, Some(1700)));
        s.news(900, 1600, None);
        assert_eq!(s.step(1700, &[Music], Free), Form::News, "the volume changed again, so the time starts again");
        assert_eq!((s.step(2500, &[Music], Free), s.next(2500)), (Form::Small(Music, None), None));
        s.news(3000, 1600, None);
        assert_eq!((s.step(3000, &[], Bar), s.step(4600, &[], Bar)), (Form::News, Form::Line), "also alone, and over a title bar");
    }

    #[test]
    fn it_opens_under_a_resting_mouse_and_closes_after_it_left() {
        let (mut s, all) = (Show::default(), [Music, Privacy]);
        s.step(0, &all, Free);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1000, &all, Free), s.next(1000)), (Form::Small(Music, Some(Privacy)), Some(1120)), "only passing by");
        assert_eq!(s.step(1120, &all, Free), Form::Large(Music));
        s.news(1200, 1600, None);
        assert_eq!(s.step(1200, &all, Free), Form::Large(Music), "nothing changes under the mouse");
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2349, &all, Free), s.next(2349)), (Form::Large(Music), Some(2350)));
        assert_eq!((s.step(2350, &all, Free), s.next(2350)), (Form::Small(Music, Some(Privacy)), None));
        s.mouse(3000, On::Beside);
        assert_eq!(s.step(3120, &all, Free), Form::Large(Privacy), "the round piece opens what it shows");
        s.mouse(4000, On::Nothing);
        s.step(4350, &all, Free);
        s.mouse(5000, On::Main);
        s.click();
        assert_eq!(s.step(5001, &all, Free), Form::Tools, "a click on the music does not wait");
        s.mouse(6000, On::Nothing);
        assert_eq!((s.step(6350, &all, Free), s.next(6350)), (Form::Small(Music, Some(Privacy)), None));
    }

    #[test]
    fn over_a_title_bar_it_is_tiny_until_the_mouse_touches_it() {
        let (mut s, all) = (Show::default(), [Copying, Music]);
        assert_eq!(s.step(0, &all, Bar), Form::Tiny(Copying));
        s.mouse(1000, On::Main);
        assert_eq!(s.step(1119, &all, Bar), Form::Tiny(Copying));
        assert_eq!((s.step(1120, &all, Bar), s.catches()), (Form::Small(Copying, Some(Music)), true), "first the pill, so both can be reached");
        s.mouse(1200, On::Beside);
        assert_eq!(s.step(1320, &all, Bar), Form::Large(Music));
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2350, &all, Bar), s.catches()), (Form::Tiny(Copying), false));
    }

    #[test]
    fn the_end_of_a_timer_opens_the_timer_and_the_volume_opens_nothing() {
        let (mut s, all) = (Show::default(), [Call, Timer]);
        s.news(0, 5000, Some(Timer));
        s.step(0, &all, Free);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1000, &all, Free), s.next(1000)), (Form::News, Some(1120)));
        assert_eq!(s.step(1120, &all, Free), Form::Large(Timer), "not the call");
        s.mouse(2000, On::Nothing);
        assert_eq!(s.step(2350, &all, Free), Form::Small(Call, Some(Timer)), "it was seen");
        s.news(3000, 1600, None);
        s.step(3000, &all, Free);
        s.mouse(3100, On::Main);
        assert_eq!((s.step(3500, &all, Free), s.next(3500)), (Form::News, Some(4600)));
        assert_eq!((s.step(4600, &all, Free), s.step(4601, &all, Free)), (Form::Small(Call, Some(Timer)), Form::Large(Call)));
    }

    #[test]
    fn news_with_a_cross_wait_under_the_mouse_and_go_when_it_is_pressed() {
        let mut s = Show::default();
        s.news(0, 5000, None);
        s.hold();
        s.step(0, &[], Free);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1000, &[], Free), s.step(5000, &[], Free), s.step(9000, &[], Free)), (Form::News, Form::News, Form::News));
        assert_eq!(s.next(9000), Some(9350));
        s.mouse(9100, On::Nothing);
        assert_eq!(s.step(9350, &[], Free), Form::Line, "soon after the mouse left");
        s.news(10_000, 5000, None);
        s.hold();
        s.step(10_000, &[Music], Free);
        s.close();
        assert_eq!(s.step(10_001, &[Music], Free), Form::Small(Music, None), "the cross");
        s.news(11_000, 1600, None);
        s.step(11_000, &[], Free);
        s.mouse(11_000, On::Main);
        assert_eq!(s.step(12_600, &[], Free), Form::Line, "the volume does not wait");
    }

    #[test]
    fn nothing_is_shown_over_a_full_screen_app() {
        let mut s = Show::default();
        s.news(0, 1600, None);
        assert_eq!(s.step(0, &[Call, Music], Full), Form::Away);
        assert_eq!(s.step(1, &[Call, Music], Free), Form::News, "the app was closed within that time");
        assert_eq!(s.step(1600, &[Call, Music], Free), Form::Small(Call, Some(Music)));
    }

    #[test]
    fn the_line_opens_the_clock_after_a_longer_rest_and_nothing_else_is_disturbed() {
        let mut s = Show::default();
        assert_eq!((s.step(0, &[], Bar), s.next(0)), (Form::Line, None), "also over a title bar, and no timer");
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1399, &[], Free), s.next(1399)), (Form::Line, Some(1400)), "the mouse only passes");
        assert_eq!(s.step(1400, &[], Free), Form::Clock);
        s.news(1500, 200, None);
        assert_eq!(s.step(1500, &[], Free), Form::News, "news comes over it");
        assert_eq!(s.step(1700, &[], Free), Form::Clock, "and gives way to it again");
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2349, &[], Free), s.next(2349)), (Form::Clock, Some(2350)));
        assert_eq!((s.step(2350, &[], Free), s.next(2350)), (Form::Line, None));
        s.mouse(3000, On::Main);
        s.click();
        assert_eq!(s.step(3001, &[], Free), Form::Tools, "a click does not wait");
        s.news(3001, 1600, None);
        assert_eq!(s.step(3002, &[Music], Free), Form::Tools, "nothing changes under the mouse");
        s.mouse(3002, On::Nothing);
        assert_eq!(s.step(3352, &[Music], Free), Form::Small(Music, None));
        assert_eq!(s.step(3003, &[], Full), Form::Away);
        assert_eq!(s.step(3004, &[], Free), Form::Line, "it does not come back open");
        s.news(4000, 1600, None);
        assert_eq!((s.step(4000, &[], Full), s.step(4001, &[], Free)), (Form::Away, Form::News));
        s.off = true;
        assert_eq!(s.step(6000, &[], Free), Form::Away, "switched off");
    }

    #[test]
    fn a_click_opens_the_tools_only_where_the_time_is() {
        let at = |running: &[Thing], on| {
            let mut s = Show::default();
            s.step(0, running, Free);
            s.mouse(1000, on);
            s.click();
            s.step(1001, running, Free)
        };
        assert_eq!(at(&[], On::Main), Form::Tools);
        assert_eq!(at(&[Privacy], On::Main), Form::Tools);
        assert_eq!(at(&[Call], On::Main), Form::Large(Call));
        assert_eq!(at(&[Timer], On::Main), Form::Large(Timer));
        let mut s = Show { muted: true, ..Show::default() };
        s.step(0, &[Timer], Free);
        s.mouse(1000, On::Main);
        s.click();
        assert_eq!(s.step(1001, &[Timer], Free), Form::Tools, "muted: the way back to the microphone");
        assert_eq!(at(&[Music, Privacy], On::Beside), Form::Large(Privacy), "the round piece keeps its own");
        let mut s = Show::default();
        s.step(0, &[], Free);
        s.mouse(1000, On::Main);
        s.click();
        s.step(1001, &[], Free);
        s.open(Timer);
        assert_eq!(s.step(1002, &[Timer], Free), Form::Large(Timer));
    }

    #[test]
    fn what_ends_under_the_mouse_opens_nothing_else_there() {
        let mut s = Show::default();
        s.step(0, &[Timer, Music], Free);
        s.mouse(0, On::Main);
        assert_eq!(s.step(120, &[Timer, Music], Free), Form::Large(Timer));
        assert_eq!(s.step(500, &[Music], Free), Form::Small(Music, None), "the person pressed End");
        assert_eq!((s.step(9000, &[Music], Free), s.next(9000)), (Form::Small(Music, None), None), "the mouse is still there");
        s.mouse(9100, On::Nothing);
        s.step(9450, &[Music], Free);
        s.mouse(9500, On::Main);
        assert_eq!(s.step(9620, &[Music], Free), Form::Large(Music));
    }
}
