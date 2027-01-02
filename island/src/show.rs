//! What is shown when. Only rules and no Windows in here, so that small tests can check them.

/// What runs for a while, the most important one first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Thing {
    Call,
    /// The way back to the window that was in front before a click led to an agent.
    #[serde(skip)]
    Back,
    /// An agent waits for the person, who has not looked at it yet.
    #[serde(skip)]
    Needs,
    Meeting,
    Timer,
    /// Never shows by itself, only when the mouse is on the line.
    Music,
    /// The microphone or the camera is in use.
    Privacy,
    /// Messages wait in programs the person chose.
    Messages,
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
    /// Nothing runs: a short line at the edge of the screen, with a piece for each agent.
    Line,
    /// 8 px high at the edge of the screen.
    Tiny(Thing),
    /// Over a title bar: one thing in words, and the sign of a second one.
    Brief(Thing, Option<Thing>),
    /// A pill, and what comes second in a small round piece beside it.
    Small(Thing, Option<Thing>),
    /// Something short, like the volume. It has the size of a pill.
    News,
    Large(Thing),
    /// The quick tools, when the mouse rests on the line or after a click. Music gets the round piece beside them.
    Tools,
    /// Who is working, from a button of the tools.
    Chart,
}

/// ms the mouse rests on it before it opens, so that it stays small when the mouse only passes.
const RESTS: u64 = crate::look::ISLAND_WAIT.as_millis() as u64;
/// ms on the line over a title bar. Longer, because the mouse often crosses it on its way to a tab.
const RESTS_LINE: u64 = 400;
/// From there the pill is there and takes its own time, so that a card over a title bar opens after RESTS_LINE in all.
const RESTS_BAR: u64 = RESTS_LINE - RESTS;
/// Pixels.
const STILL: i32 = 4;
/// ms until it closes after the mouse left.
const LEAVES: u64 = crate::look::ISLAND_STAYS.as_millis() as u64;

/// Two show at a time. After a call an agent that waits gets the second place, because a call says itself that the microphone is in use. Otherwise whoever is heard or seen gets it. Everything else waits in its order.
fn beside(running: &[Thing]) -> Option<Thing> {
    let others = running.get(1..)?;
    let waits = others.first().filter(|t| running[0] == Thing::Call && matches!(t, Thing::Back | Thing::Needs));
    waits.or(others.iter().find(|t| **t == Thing::Privacy)).or(others.first()).copied()
}

/// One order for everybody: nobody has to think about it.
pub fn sort(running: &mut [Thing]) {
    running.sort_by_key(|t| match t {
        Thing::Call => 0,
        Thing::Back => 1,
        Thing::Needs => 2,
        Thing::Meeting => 3,
        Thing::Timer => 4,
        Thing::Privacy => 5,
        Thing::Messages => 6,
        Thing::Music => 7,
    });
}

/// ms a call is told in words: when it begins, and when the microphone goes off or on. Then the line says it alone.
const CALL: u64 = 5000;
/// ms a question is told in words, and how long it stays after the mouse left it. The line stays amber until it has its answer.
const ASKS: u64 = 6000;
const ASKS_LEFT: u64 = 1500;

/// The longest a pill with a cross waits for the mouse.
const HELD: u64 = 30_000;

/// What the readable piece says first, and what gets only a sign. Messages come last.
fn brief(running: &[Thing]) -> Option<(Thing, Option<Thing>)> {
    let call = running.contains(&Thing::Call);
    // In a call the microphone is in use anyway, and its sign beside a crossed one would only confuse.
    let mut all: Vec<Thing> = running.iter().filter(|t| !(call && **t == Thing::Privacy)).copied().collect();
    all.sort_by_key(|t| *t == Thing::Messages);
    Some((*all.first()?, beside(&all)))
}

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
    /// Over a title bar the readable piece says these news.
    short: bool,
    /// What the mouse is on, and since when.
    on: On,
    since: u64,
    /// Where it was when it stood still last.
    at: [i32; 2],
    open: Option<Thing>,
    /// The mouse touched the tiny piece. So it is a pill until the mouse is gone.
    called: bool,
    /// What was open ended under the mouse. Nothing else opens there before the mouse was away.
    spent: bool,
    tools: bool,
    /// Instead of the tools.
    chart: bool,
    /// The microphone was muted from here.
    pub muted: bool,
    /// A window with its title bar is below, where the mouse often only passes on its way to a tab.
    bar: bool,
    /// The person switched the island off.
    pub off: bool,
    /// Over a title bar it says what runs, and is not only a line.
    pub details: bool,
    /// Music plays, or was paused a moment ago.
    pub music: bool,
    /// Which call and which question is told, and until when.
    told: [(Option<String>, u64); 2],
}

impl Show {
    /// Nothing changes while the person has it open, so news are left out then.
    pub fn news(&mut self, now: u64, time: u64, about: Option<Thing>) {
        if self.open.is_none() && !self.tools {
            (self.news, self.about, self.holds, self.short, self.held_to) = (now + time, about, false, false, now + HELD);
        }
    }

    /// The call and the question there are now, each with a name that changes when it has to be told again. Without a name it is always told.
    pub fn tell(&mut self, now: u64, names: [Option<String>; 2]) {
        for (told, (name, time)) in self.told.iter_mut().zip(names.into_iter().zip([CALL, ASKS])) {
            if told.0 != name {
                *told = (name, now + time);
            }
        }
    }

    /// Until when the call and the question are told. None: no end yet. A question never goes away under the mouse.
    fn ends(&self) -> [Option<u64>; 2] {
        let [call, asks] = &self.told;
        let asked = matches!(self.form, Form::Small(Thing::Needs, _));
        let left = if asked { self.since + ASKS_LEFT } else { 0 };
        [call.0.as_ref().map(|_| call.1), asks.0.as_ref().filter(|_| !asked || self.on == On::Nothing).map(|_| asks.1.max(left))]
    }

    /// What is still told in words. The line says the rest.
    fn words(&self, now: u64, running: &[Thing]) -> Vec<Thing> {
        let [call, asks] = self.ends().map(|end| end.is_none_or(|t| now < t));
        let calls = running.contains(&Thing::Call);
        let told = |t: &Thing| match t {
            // A call says itself that the microphone is in use.
            Thing::Call | Thing::Privacy => !calls || call,
            Thing::Needs => asks,
            _ => true,
        };
        running.iter().filter(|t| told(t)).copied().collect()
    }

    /// The news just told have a cross.
    pub fn hold(&mut self) {
        self.holds = true;
    }

    /// The news just told are for the readable piece, where there is one.
    pub fn short(&mut self) {
        self.short = true;
    }

    /// The news are still told.
    pub fn tells(&self, now: u64) -> bool {
        now < self.news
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

    /// Over a title bar the time counts from when the mouse stands still. A hand that rests moves it a little too.
    pub fn moved(&mut self, now: u64, at: [i32; 2]) {
        if (0..2).any(|i| (at[i] - self.at[i]).abs() > STILL) {
            self.at = at;
            if self.on != On::Nothing && (self.bar && self.form == Form::News || matches!(self.form, Form::Line | Form::Tiny(_) | Form::Brief(..))) {
                self.since = now;
            }
        }
    }

    /// Opens it at once. What shows the time, and what opens out of it, opens the tools.
    pub fn click(&mut self) {
        (self.since, self.spent) = (0, false);
        match self.form {
            Form::Tiny(thing) | Form::Brief(thing, _) => (self.called, self.open) = (true, Some(thing)),
            Form::Tools if self.on == On::Beside && self.music => self.open(Thing::Music),
            _ => {}
        }
        self.tools |= match self.form {
            Form::Line => true,
            Form::Small(Thing::Privacy, _) => self.on != On::Beside,
            Form::Large(Thing::Music | Thing::Privacy) => true,
            // Muted: these pills carry the sign, and the tools give the microphone back.
            Form::Small(Thing::Call | Thing::Music, _) | Form::Large(Thing::Call) => false,
            Form::Small(..) => self.muted && self.on == On::Main,
            Form::Large(_) => self.muted,
            _ => false,
        };
    }

    pub fn chart(&mut self) {
        self.chart = self.tools;
    }

    /// A button of the tools leads to what it started.
    pub fn open(&mut self, thing: Thing) {
        (self.tools, self.open) = (false, Some(thing));
    }

    /// A button of the tools opened something else, so they get out of its way and stay away until the mouse was gone.
    pub fn leave(&mut self) {
        (self.tools, self.open, self.spent) = (false, None, true);
    }

    /// The gap above it belongs to it now, so that the way from the edge of the screen to the pill does not close it.
    pub fn catches(&self) -> bool {
        self.called || self.open.is_some() || self.tools
    }

    pub fn step(&mut self, now: u64, running: &[Thing], below: Below) -> Form {
        let rested = now.saturating_sub(self.since);
        self.bar = below == Below::Bar;
        match (self.on, self.form) {
            (On::Nothing, _) if rested >= LEAVES => (self.open, self.called, self.spent, self.tools) = (None, false, false, false),
            (On::Nothing, _) => {}
            (_, Form::Line) => self.tools |= rested >= self.rests() && !self.spent,
            (On::Beside, Form::Tools) if rested >= RESTS && self.music => self.open(Thing::Music),
            // These two say everything already, and a click on them leads away.
            (On::Main, Form::Small(Thing::Needs | Thing::Back, _)) => {}
            (_, Form::Tiny(_) | Form::Brief(..)) if rested >= RESTS_BAR => (self.called, self.since) = (true, now),
            (on, Form::Small(main, second)) if rested >= RESTS && !self.spent => {
                self.open = second.filter(|_| on == On::Beside).or(Some(main));
            }
            (_, Form::News) if rested >= self.rests() && self.about.is_some() => (self.open, self.news) = (self.about, 0),
            _ => {}
        }
        if self.open.is_some_and(|t| if t == Thing::Music { !self.music } else { !running.contains(&t) }) {
            (self.open, self.spent) = (None, true);
        }
        if below == Below::Full {
            (self.open, self.called, self.tools) = (None, false, false);
        }
        self.tools &= !self.off;
        self.chart &= self.tools;
        if self.holds && self.form == Form::News && self.on != On::Nothing && self.news > 0 {
            self.news = self.news.max((now + LEAVES).min(self.held_to));
        }
        let words = self.words(now, running);
        let running = &words[..];
        let brief = if below == Below::Bar && self.details && !self.called { brief(running) } else { None };
        self.form = match running {
            _ if below == Below::Full || self.off => Form::Away,
            _ if self.chart => Form::Chart,
            _ if self.tools => Form::Tools,
            _ if self.open.is_some() => self.open.map(Form::Large).unwrap_or_default(),
            _ if now < self.news && !(self.short && brief.is_some()) => Form::News,
            // What waits for the person has its whole size, also over a title bar: one look and one click are enough.
            [first @ (Thing::Needs | Thing::Back), ..] if brief.is_some() => Form::Small(*first, beside(running)),
            _ if brief.is_some() => brief.map(|(first, second)| Form::Brief(first, second)).unwrap_or_default(),
            [] => Form::Line,
            [first, ..] if below == Below::Bar && !self.called => Form::Tiny(*first),
            [first, ..] => Form::Small(*first, beside(running)),
        };
        self.form
    }

    /// How long the mouse rests on news or on the line until they open.
    fn rests(&self) -> u64 {
        if self.bar { RESTS_LINE } else { RESTS }
    }

    /// When step() has something to do again, also if nothing happens until then.
    pub fn next(&self, now: u64) -> Option<u64> {
        let mouse = match (self.on, self.form) {
            (On::Nothing, _) => (self.open.is_some() || self.called || self.spent || self.tools).then_some(self.since + LEAVES),
            (_, Form::Line) => (!self.spent).then_some(self.since + self.rests()),
            (_, Form::Tiny(_) | Form::Brief(..)) => Some(self.since + RESTS_BAR),
            (On::Main, Form::Small(Thing::Needs | Thing::Back, _)) => None,
            (On::Beside, Form::Tools) => self.music.then_some(self.since + RESTS),
            (_, Form::Small(..)) => (!self.spent).then_some(self.since + RESTS),
            (_, Form::News) => self.about.map(|_| self.since + self.rests()),
            _ => None,
        };
        let told = self.ends().into_iter().flatten().filter(|t| *t > now);
        mouse.into_iter().chain((now < self.news).then_some(self.news)).chain(told).min()
    }
}

#[cfg(test)]
mod tests {
    use super::{Below::*, Thing::*, *};

    #[test]
    fn a_large_pill_gives_a_muted_microphone_back() {
        for thing in [Timer, Meeting, Messages] {
            let mut show = Show { muted: true, ..Show::default() };
            show.open(thing);
            assert_eq!(show.step(0, &[thing], Free), Form::Large(thing));
            show.click();
            assert_eq!(show.step(1, &[thing], Free), Form::Tools);
        }
    }

    #[test]
    fn a_pill_gives_a_muted_microphone_back_also_while_somebody_waits() {
        for thing in [Needs, Back, Timer, Meeting, Messages] {
            let opens = |muted| {
                let mut show = Show { muted, ..Show::default() };
                show.step(0, &[thing], Free);
                show.mouse(1, On::Main);
                show.click();
                show.step(1, &[thing], Free)
            };
            assert_eq!(opens(true), Form::Tools, "{thing:?}");
            assert_ne!(opens(false), Form::Tools, "{thing:?}");
        }
    }

    #[test]
    fn a_call_is_told_for_a_moment_and_again_when_the_microphone_changes() {
        for below in [Free, Bar] {
            let mut s = Show { details: true, ..Show::default() };
            let mut at = |now, name: &str| {
                s.tell(now, [Some(name.into()), None]);
                (s.step(now, &[Call, Privacy], below) == Form::Line, s.next(now))
            };
            assert_eq!((at(0, "on"), at(4999, "on")), ((false, Some(5000)), (false, Some(5000))));
            assert_eq!(at(5000, "on"), (true, None), "then the line alone, and nothing about the microphone");
            assert_eq!((at(9000, "off"), at(14_000, "off")), ((false, Some(14_000)), (true, None)));
        }
        let mut s = Show::default();
        s.tell(0, [Some("on".into()), None]);
        s.step(0, &[Call, Timer], Free);
        assert_eq!(s.step(5000, &[Call, Timer], Free), Form::Small(Timer, None), "the next one gets the place");
        s.step(6000, &[Call], Free);
        s.mouse(6000, On::Main);
        assert_eq!(s.step(6080, &[Call], Free), Form::Tools, "the line leads to the microphone");
    }

    #[test]
    fn an_open_call_does_not_close_when_its_words_are_over() {
        let mut s = Show::default();
        s.tell(0, [Some("on".into()), None]);
        s.step(0, &[Call], Free);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1080, &[Call], Free), s.step(8000, &[Call], Free)), (Form::Large(Call), Form::Large(Call)));
        s.mouse(8000, On::Nothing);
        assert_eq!(s.step(8400, &[Call], Free), Form::Line);
    }

    #[test]
    fn a_question_folds_but_never_under_the_mouse() {
        let mut s = Show::default();
        s.tell(0, [None, Some("a".into())]);
        let pill = Form::Small(Needs, None);
        assert_eq!((s.step(0, &[Needs], Free), s.next(0), s.step(5999, &[Needs], Free)), (pill, Some(6000), pill));
        s.mouse(5999, On::Main);
        assert_eq!((s.step(6000, &[Needs], Free), s.step(60_000, &[Needs], Free), s.next(60_000)), (pill, pill, None));
        s.mouse(60_000, On::Nothing);
        assert_eq!((s.step(60_001, &[Needs], Free), s.step(61_499, &[Needs], Free), s.next(61_499)), (pill, pill, Some(61_500)));
        assert_eq!((s.step(61_500, &[Needs], Free), s.next(61_500)), (Form::Line, None));
        s.tell(70_000, [None, Some("b".into())]);
        assert_eq!(s.step(70_000, &[Needs], Free), pill, "the next question is told");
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
        assert_eq!(form(&[Meeting]), Form::Small(Meeting, None));
        assert_eq!(form(&[Call, Meeting, Timer, Messages]), Form::Small(Call, Some(Meeting)));
        assert_eq!(form(&[Timer, Messages, Privacy]), Form::Small(Timer, Some(Privacy)), "who listens is never hidden");
        assert_eq!(form(&[Privacy]), Form::Small(Privacy, None));
        assert_eq!(form(&[Call, Needs, Privacy]), Form::Small(Call, Some(Needs)), "a call shows the microphone itself");
        assert_eq!(form(&[Back, Needs, Privacy]), Form::Small(Back, Some(Privacy)), "without a call nothing else says who listens");
        assert_eq!((form(&[Needs, Privacy]), form(&[Back, Needs, Timer])), (Form::Small(Needs, Some(Privacy)), Form::Small(Back, Some(Needs))));
        let sorted = |mut running: Vec<Thing>| {
            sort(&mut running);
            running
        };
        assert_eq!(sorted(vec![Messages, Timer, Privacy, Meeting, Needs, Back, Call]), [Call, Back, Needs, Meeting, Timer, Privacy, Messages]);
    }

    #[test]
    fn news_take_over_for_a_moment_and_then_the_former_comes_back() {
        let mut s = Show::default();
        s.step(0, &[Meeting], Free);
        s.news(100, 1600, None);
        assert_eq!((s.step(100, &[Meeting], Free), s.next(100)), (Form::News, Some(1700)));
        s.news(900, 1600, None);
        assert_eq!(s.step(1700, &[Meeting], Free), Form::News, "news again, so the time starts again");
        assert_eq!((s.step(2500, &[Meeting], Free), s.next(2500)), (Form::Small(Meeting, None), None));
        s.news(3000, 1600, None);
        assert_eq!((s.step(3000, &[], Bar), s.step(4600, &[], Bar)), (Form::News, Form::Line), "also alone, and over a title bar");
    }

    #[test]
    fn over_a_title_bar_a_message_stays_in_the_readable_piece() {
        let told = |details, below| {
            let mut s = Show { details, ..Show::default() };
            s.news(0, 5000, Some(Messages));
            s.short();
            (s.step(0, &[Messages], below), s.next(0), s.tells(4999), s.tells(5000))
        };
        assert_eq!(told(true, Bar), (Form::Brief(Messages, None), Some(5000), true, false));
        assert_eq!((told(true, Free).0, told(false, Bar).0), (Form::News, Form::News));
    }

    #[test]
    fn it_opens_under_a_resting_mouse_and_closes_after_it_left() {
        let (mut s, all) = (Show::default(), [Meeting, Privacy]);
        s.step(0, &all, Free);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1000, &all, Free), s.next(1000)), (Form::Small(Meeting, Some(Privacy)), Some(1080)), "only passing by");
        assert_eq!(s.step(1080, &all, Free), Form::Large(Meeting));
        s.news(1200, 1600, None);
        assert_eq!(s.step(1200, &all, Free), Form::Large(Meeting), "nothing changes under the mouse");
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2399, &all, Free), s.next(2399)), (Form::Large(Meeting), Some(2400)));
        assert_eq!((s.step(2400, &all, Free), s.next(2400)), (Form::Small(Meeting, Some(Privacy)), None));
        s.mouse(3000, On::Beside);
        assert_eq!(s.step(3080, &all, Free), Form::Large(Privacy), "the round piece opens what it shows");
        s.mouse(4000, On::Nothing);
        s.step(4400, &all, Free);
        s.mouse(5000, On::Main);
        s.click();
        assert_eq!(s.step(5001, &all, Free), Form::Large(Meeting), "a click does not wait");
        s.mouse(6000, On::Nothing);
        assert_eq!((s.step(6400, &all, Free), s.next(6400)), (Form::Small(Meeting, Some(Privacy)), None));
    }

    #[test]
    fn over_a_title_bar_it_is_tiny_until_the_mouse_touches_it() {
        let (mut s, all) = (Show::default(), [Timer, Meeting]);
        assert_eq!(s.step(0, &all, Bar), Form::Tiny(Timer));
        s.mouse(1000, On::Main);
        assert_eq!(s.step(1319, &all, Bar), Form::Tiny(Timer));
        assert_eq!((s.step(1320, &all, Bar), s.catches()), (Form::Small(Timer, Some(Meeting)), true), "first the pill, so both can be reached");
        s.mouse(1360, On::Beside);
        assert_eq!(s.step(1600, &all, Bar), Form::Large(Meeting));
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2400, &all, Bar), s.catches()), (Form::Tiny(Timer), false));
    }

    #[test]
    fn over_a_title_bar_it_says_what_runs_and_the_mouse_opens_it_as_before() {
        let show = || Show { details: true, ..Show::default() };
        let form = |running: &[Thing]| show().step(0, running, Bar);
        for thing in [Call, Meeting, Timer, Privacy, Messages] {
            assert_eq!(form(&[thing]), Form::Brief(thing, None));
            assert_eq!(show().step(0, &[thing], Full), Form::Away, "never over a full screen");
            assert!(matches!(show().step(0, &[thing], Free), Form::Small(..)), "and a pill where nothing is below");
        }
        assert_eq!(form(&[]), Form::Line);
        assert_eq!(form(&[Timer, Meeting, Privacy]), Form::Brief(Timer, Some(Privacy)), "who listens is never hidden");
        assert_eq!((form(&[Needs, Timer, Privacy]), form(&[Back])), (Form::Small(Needs, Some(Privacy)), Form::Small(Back, None)), "what waits is a pill here too");
        assert_eq!(Show::default().step(0, &[Needs], Bar), Form::Tiny(Needs), "the person wants only a line over windows");
        assert_eq!(form(&[Call, Timer, Privacy]), Form::Brief(Call, Some(Timer)), "a call says already that the microphone is in use");
        assert_eq!(form(&[Call, Needs, Timer, Privacy]), Form::Brief(Call, Some(Needs)));
        assert_eq!(form(&[Messages, Timer]), Form::Brief(Timer, Some(Messages)), "messages are always last");

        let (mut s, all) = (show(), [Timer, Meeting]);
        let rest = s.step(0, &all, Bar);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1319, &all, Bar), s.next(1319)), (rest, Some(1320)), "the mouse only passes on its way to a tab");
        assert_eq!((s.step(1320, &all, Bar), s.step(1399, &all, Bar), s.step(1400, &all, Bar)), (Form::Small(Timer, Some(Meeting)), Form::Small(Timer, Some(Meeting)), Form::Large(Timer)));
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2400, &all, Bar), s.catches()), (rest, false));
        s.mouse(3000, On::Main);
        s.step(3000, &all, Bar);
        s.click();
        assert_eq!((s.step(3001, &all, Bar), s.step(9000, &all, Bar)), (Form::Large(Timer), Form::Large(Timer)), "a click does not wait");
        s.mouse(9100, On::Nothing);
        assert_eq!(s.step(9500, &all, Bar), rest);
        // A slow way over it is no rest, and a hand that shakes a little is one.
        s.mouse(9500, On::Main);
        for i in 0..20 {
            s.moved(9500 + 100 * i, [10 * i as i32, 0]);
            assert_eq!(s.step(9500 + 100 * i, &all, Bar), rest);
        }
        s.moved(11_500, [192, 1]);
        assert_eq!((s.step(11_719, &all, Bar), s.step(11_720, &all, Bar), s.step(11_800, &all, Bar)), (rest, Form::Small(Timer, Some(Meeting)), Form::Large(Timer)));
        s.mouse(12_000, On::Nothing);
        assert_eq!(s.step(12_400, &all, Bar), rest);
        // The end of a timer lies on the tabs too.
        s.news(13_000, 5000, Some(Timer));
        s.step(13_000, &all, Bar);
        s.mouse(13_100, On::Main);
        assert_eq!((s.step(13_499, &all, Bar), s.next(13_499), s.step(13_500, &all, Bar)), (Form::News, Some(13_500), Form::Large(Timer)));
        // An agent that waits: the pill says everything, and nothing larger opens.
        let mut s = show();
        s.step(0, &[Needs], Bar);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1320, &[Needs], Bar), s.step(9000, &[Needs], Bar), s.next(9000)), (Form::Small(Needs, None), Form::Small(Needs, None), None));
    }

    #[test]
    fn the_end_of_a_timer_opens_the_timer_and_other_news_open_nothing() {
        let (mut s, all) = (Show::default(), [Call, Timer]);
        s.news(0, 5000, Some(Timer));
        s.step(0, &all, Free);
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1000, &all, Free), s.next(1000)), (Form::News, Some(1080)));
        assert_eq!(s.step(1080, &all, Free), Form::Large(Timer), "not the call");
        s.mouse(2000, On::Nothing);
        assert_eq!(s.step(2400, &all, Free), Form::Small(Call, Some(Timer)), "it was seen");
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
        assert_eq!(s.next(9000), Some(9400));
        s.mouse(9100, On::Nothing);
        assert_eq!(s.step(9400, &[], Free), Form::Line, "soon after the mouse left");
        s.news(10_000, 5000, None);
        s.hold();
        s.step(10_000, &[Meeting], Free);
        s.close();
        assert_eq!(s.step(10_001, &[Meeting], Free), Form::Small(Meeting, None), "the cross");
        s.news(11_000, 1600, None);
        s.step(11_000, &[], Free);
        s.mouse(11_000, On::Main);
        assert_eq!(s.step(12_600, &[], Free), Form::Line, "without a cross they do not wait");
    }

    #[test]
    fn nothing_is_shown_over_a_full_screen_app() {
        let mut s = Show::default();
        s.news(0, 1600, None);
        assert_eq!(s.step(0, &[Call, Meeting], Full), Form::Away);
        assert_eq!(s.step(1, &[Call, Meeting], Free), Form::News, "the app was closed within that time");
        assert_eq!(s.step(1600, &[Call, Meeting], Free), Form::Small(Call, Some(Meeting)));
    }

    #[test]
    fn the_line_opens_the_tools_and_nothing_else_is_disturbed() {
        let mut s = Show::default();
        assert_eq!((s.step(0, &[], Bar), s.next(0)), (Form::Line, None), "also over a title bar, and no timer");
        s.mouse(1000, On::Main);
        assert_eq!((s.step(1399, &[], Bar), s.next(1399)), (Form::Line, Some(1400)), "the mouse only passes on its way to a tab");
        assert_eq!(s.step(1400, &[], Bar), Form::Tools);
        s.news(1500, 200, None);
        assert_eq!(s.step(1500, &[Meeting], Bar), Form::Tools, "nothing changes under the mouse");
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2399, &[], Bar), s.next(2399)), (Form::Tools, Some(2400)));
        assert_eq!((s.step(2400, &[], Bar), s.next(2400)), (Form::Line, None));
        s.step(2900, &[], Free);
        s.mouse(3000, On::Main);
        assert_eq!((s.step(3079, &[], Free), s.next(3079), s.step(3080, &[], Free)), (Form::Line, Some(3080), Form::Tools), "soon where nothing is below");
        s.mouse(3100, On::Nothing);
        assert_eq!(s.step(3500, &[Meeting], Free), Form::Small(Meeting, None));
        s.step(3600, &[], Free);
        s.mouse(3600, On::Main);
        s.click();
        assert_eq!(s.step(3601, &[], Free), Form::Tools, "a click does not wait");
        assert_eq!(s.step(3602, &[], Full), Form::Away);
        s.mouse(3602, On::Nothing);
        assert_eq!(s.step(3603, &[], Free), Form::Line, "it does not come back open");
        s.news(4000, 1600, None);
        assert_eq!((s.step(4000, &[], Full), s.step(4001, &[], Free)), (Form::Away, Form::News));
        s.off = true;
        assert_eq!(s.step(6000, &[], Free), Form::Away, "switched off");
    }

    #[test]
    fn music_shows_only_when_the_mouse_is_on_the_line() {
        let show = || {
            let mut s = Show { music: true, ..Show::default() };
            assert_eq!((s.step(0, &[], Free), s.next(0)), (Form::Line, None));
            s.mouse(1000, On::Main);
            assert_eq!(s.step(1080, &[], Free), Form::Tools);
            s.mouse(1500, On::Beside);
            s
        };
        let mut s = show();
        assert_eq!((s.next(1500), s.step(1579, &[], Free), s.step(1580, &[], Free)), (Some(1580), Form::Tools, Form::Large(Music)));
        s.music = false;
        assert_eq!(s.step(1700, &[], Free), Form::Line, "the player was closed");
        let mut s = show();
        s.click();
        assert_eq!(s.step(1501, &[], Free), Form::Large(Music), "a click does not wait");
        s.mouse(2000, On::Nothing);
        assert_eq!(s.step(2400, &[], Free), Form::Line);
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
        assert_eq!(at(&[Meeting, Privacy], On::Beside), Form::Large(Privacy), "the round piece keeps its own");
        let mut s = Show::default();
        s.step(0, &[], Free);
        s.mouse(1000, On::Main);
        s.click();
        s.step(1001, &[], Free);
        s.open(Timer);
        assert_eq!(s.step(1002, &[Timer], Free), Form::Large(Timer));
    }

    #[test]
    fn the_chart_opens_from_the_tools_and_closes_with_them() {
        let mut s = Show::default();
        s.chart();
        assert_eq!(s.step(0, &[], Free), Form::Line, "only from the tools");
        s.mouse(1000, On::Main);
        s.click();
        s.step(1001, &[], Free);
        s.chart();
        assert_eq!(s.step(1002, &[Timer], Free), Form::Chart);
        s.news(1003, 2000, None);
        assert_eq!(s.step(1004, &[], Free), Form::Chart, "news do not take it away");
        s.mouse(2000, On::Nothing);
        assert_eq!((s.step(2100, &[], Free), s.step(2400, &[], Free)), (Form::Chart, Form::Line));
        s.mouse(3000, On::Main);
        s.click();
        assert_eq!(s.step(3001, &[], Free), Form::Tools, "the next time the tools again");
    }

    #[test]
    fn what_ends_under_the_mouse_opens_nothing_else_there() {
        let mut s = Show::default();
        s.step(0, &[Timer, Meeting], Free);
        s.mouse(0, On::Main);
        assert_eq!(s.step(120, &[Timer, Meeting], Free), Form::Large(Timer));
        assert_eq!(s.step(500, &[Meeting], Free), Form::Small(Meeting, None), "the person pressed End");
        assert_eq!((s.step(9000, &[Meeting], Free), s.next(9000)), (Form::Small(Meeting, None), None), "the mouse is still there");
        s.mouse(9100, On::Nothing);
        s.step(9500, &[Meeting], Free);
        s.mouse(9500, On::Main);
        assert_eq!(s.step(9620, &[Meeting], Free), Form::Large(Meeting));
    }
}
