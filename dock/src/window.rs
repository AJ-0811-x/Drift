//! What the window of Drift Taskbar shows: the look of the taskbar, the island, and the rest. This file is only the page. link.rs opens it, reads what is
//! true, and passes on what the person wants.
use crate::{
    glass::size,
    settings::{missing, Word, EVERYWHERE, PARTS},
};
use drift_common::{changes::What, Parts, Wish, LOOKS, TRY_MINUTES};
use drift_island::{
    own::{Own, What as Does},
    Reach, Settings as Shows, Source,
};
use drift_kit::*;
use std::{sync::Arc, thread};

pub mod buttons;
mod messages;
pub mod widgets;

const SIDE: f32 = 200.0;
const SLIM: f32 = 56.0;
/// The upper edge, where the buttons of Windows are and where the window can be moved.
const TOP: f32 = 44.0;

const NAMES: [(&str, &str); 4] = [
    ("Standard", "The normal Windows taskbar"),
    ("Rounded", "One floating bar with round corners"),
    ("Split", "Two rounded pieces: one for your apps, one for the clock"),
    ("Glass", "A dock with big icons. Rest the mouse on the bottom edge to see it"),
];

const KINDS: &str = "Standard, Rounded and Split keep the Windows taskbar. Glass is our own dock.";

/// What the island can show: the name, more about it, and its switch.
type Thing = (&'static str, &'static str, fn(&mut Shows) -> &mut bool);
const THINGS: [Thing; 3] = [
    ("Claude in T3 Code", "Who works and who needs you. Your week shows from 20 % left", |s| &mut s.claude),
    ("Music and videos", "Song, artist and the buttons when you point at the line", |s| &mut s.music),
    ("Calls", "Its time and a mute button. It looks for the tab of the call", |s| &mut s.call),
];

/// What is always on and has no switch. Somebody can still have it off: from an older version, or with "Don't show this again".
const ALWAYS: [(&str, fn(&mut Shows) -> &mut bool); 5] = [
    ("Low battery", |s| &mut s.battery),
    ("Microphone and camera", |s| &mut s.privacy),
    ("Timer", |s| &mut s.timer),
    ("Small pieces over windows", |s| &mut s.details),
    (MEETING, |s| &mut s.meeting),
];
const MEETING: &str = "Next meeting";

const HIDES: &str = "Hide from screenshots and shared screens";
const HIDDEN: &str = "Leaves out the island and widgets that show names";
const EXPOSED: &str = "Windows did not allow this, so others can see the island and widgets. They show no names now";

const MINUTES: [u32; 7] = [1, 5, 10, 15, 25, 45, 60];

/// Where people find the private link of their calendar.
const CALENDARS: [(&str, &str); 3] = [
    ("Google", "In Google Calendar on the web: Settings, your calendar, \"Integrate calendar\". Copy the \"Secret address in iCal format\""),
    ("Outlook", "In Outlook on the web: Settings, Calendar, \"Shared calendars\". Publish your calendar and copy the ICS link"),
    ("Other", "Any calendar with a private link in iCal format"),
];

/// What is true now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub wish: Wish,
    /// The time on the clock when a trial ends, if there is one.
    pub until: Option<String>,
    pub startup: bool,
    /// What is changed in Windows.
    pub changed: Vec<What>,
    pub shows: Shows,
    /// Windows does not hide the island, although the person wants that.
    pub exposed: bool,
    /// Names, never the links.
    pub calendars: Vec<String>,
    /// The own buttons for the island, and whether their file could not be read.
    pub buttons: Vec<Own>,
    pub lost: Option<drift_island::own::Lost>,
    /// Where their icons are. None: no icons.
    pub dir: Option<std::path::PathBuf>,
    /// The programs that send notifications, and whether Windows lets us read them. Only asked while messages are on.
    pub senders: Option<Vec<Source>>,
    pub reach: Reach,
    /// More than one screen.
    pub screens: bool,
    /// None: this Windows has no small taskbar. False: the person made it small there, so it is theirs.
    pub sizes: Option<bool>,
    /// The dock has too many apps for icons of the size that was chosen.
    pub squeezed: bool,
    /// On the desktop and in the bar.
    pub widgets: Vec<widgets::Row>,
}

/// What the person wants from the dock.
#[derive(Clone, Debug, PartialEq)]
pub enum Tell {
    /// The minutes are those of a Request.
    Look(Wish, Option<f64>),
    Startup(bool),
    Shows(Shows),
    /// Seconds.
    Timer(u32),
    AddCalendar { name: String, link: String },
    RemoveCalendar(String),
    /// All own buttons, and the place of the one that is new or changed.
    Buttons(Vec<Own>, Option<usize>),
    Try(Does),
    /// Opens the library.
    AddWidgets,
    RemoveWidget(u64),
    RemoveWidgets,
    Steps,
    /// Opens this page of the Windows settings.
    Windows(&'static str),
    Quit,
}

/// Does it, waits for the answer, and looks again at what is true.
pub type Link = Arc<dyn Fn(Tell) -> (Result<(), String>, Now) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Taskbar,
    Widgets,
    Island,
    General,
}

#[derive(Clone)]
pub enum Msg {
    Now(Box<Now>),
    /// The dock has ended.
    Gone,
    /// The photo of the desktop is there.
    Desktop(String),
    /// Something chosen in the menu near the clock did not work.
    Say(String),
    Done(Result<(), String>, Box<Now>),
    Go(At),
    Want(Wish),
    Tell(Tell),
    Startup(bool),
    /// Moves for the dock and for the island: nobody wants one that moves beside one that does not.
    Moves(bool),
    /// Yes for good, yes for some minutes, or no.
    Answer(Option<Option<f64>>),
    Minutes(usize),
    /// Shows or hides what is on the dock.
    Parts,
    Form(Option<Form>),
    Send,
    Own(buttons::Do),
    Fade(u64),
}

/// A question that is open: what still has to be agreed to, and for what.
struct Asking {
    left: Vec<What>,
    then: Tell,
}

/// A new calendar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub kind: usize,
    pub link: String,
    pub problem: String,
}

pub struct Window {
    link: Link,
    words: Vec<Word>,
    /// A picture of the person's own desktop, for the small drawings. Empty: none.
    desktop: String,
    now: Now,
    pub at: At,
    /// What has no answer yet. The first one is on its way, the others wait: the dock does one thing at a time.
    asked: Vec<Tell>,
    asking: Option<Asking>,
    pub form: Option<Form>,
    /// The calendar that is being checked right now was cancelled. That cannot be stopped, so it goes again when it comes.
    unwanted: bool,
    /// An own button that is being made, and all apps to choose from.
    draft: Option<buttons::Draft>,
    apps: Option<Vec<(String, String)>>,
    minutes: usize,
    /// What is on the dock is open.
    parts: bool,
    /// "Always animate" was on when the window opened. Who never had it is not asked about it.
    moves: bool,
    message: Option<String>,
    number: u64,
}

impl Window {
    pub fn new(link: Link, words: Vec<Word>, now: Now) -> Window {
        let moves = now.wish.motion || now.shows.motion;
        Window { link, words, desktop: String::new(), now, parts: false, moves, at: At::Taskbar, asked: vec![], asking: None, form: None, unwanted: false, draft: None, apps: None, minutes: 2, message: None, number: 0 }
    }

    /// What is true, and what was asked for as if it were done already. So a switch never jumps back while the dock works.
    fn seen(&self) -> Now {
        let mut now = self.now.clone();
        for tell in &self.asked {
            match tell {
                Tell::Look(wish, _) => now.wish = wish.clone(),
                Tell::Startup(on) => now.startup = *on,
                Tell::Shows(shows) => now.shows = shows.clone(),
                Tell::RemoveCalendar(name) => now.calendars.retain(|c| c != name),
                Tell::Buttons(all, None) => now.buttons = all.clone(),
                Tell::RemoveWidget(n) => now.widgets.retain(|w| w.n != *n),
                Tell::RemoveWidgets => now.widgets.clear(),
                _ => {}
            }
        }
        now
    }

    fn tell(&mut self, tell: Tell, win: &mut dyn Win<Msg>) {
        // Many looks picked quickly: only the last one counts. The one that is on its way already cannot be stopped.
        if self.asked.len() > 1 && matches!((&tell, self.asked.last()), (Tell::Look(..), Some(Tell::Look(..))) | (Tell::Shows(_), Some(Tell::Shows(_)))) {
            self.asked.pop();
        }
        self.asked.push(tell);
        if self.asked.len() == 1 {
            self.send(win);
        }
    }

    fn send(&self, win: &mut dyn Win<Msg>) {
        if let Some(tell) = self.asked.first().cloned() {
            let (link, sender) = (self.link.clone(), win.sender());
            thread::spawn(move || {
                let (result, now) = link(tell);
                sender.send(Msg::Done(result, Box::new(now)));
            });
        }
    }

    /// Asks first when it changes something in Windows that is not changed yet.
    fn first_ask(&mut self, left: Vec<What>, then: Tell, win: &mut dyn Win<Msg>) {
        if left.is_empty() {
            self.tell(then, win);
        } else {
            self.asking = Some(Asking { left, then });
        }
    }

    fn say(&mut self, text: String, win: &mut dyn Win<Msg>) {
        self.number += 1;
        win.say(&text);
        win.after(8_000, Msg::Fade(self.number));
        self.message = Some(text);
    }

    /// The place of the calendar that somebody still waits for.
    fn adding(&self) -> Option<usize> {
        self.asked.iter().enumerate().skip(self.unwanted as usize).find(|(_, t)| matches!(t, Tell::AddCalendar { .. })).map(|(n, _)| n)
    }

    fn busy(&self) -> bool {
        self.adding().is_some()
    }
}

impl Page for Window {
    type Msg = Msg;

    fn update(&mut self, msg: Msg, win: &mut dyn Win<Msg>) {
        match msg {
            Msg::Now(now) => self.now = *now,
            Msg::Gone => win.close(),
            Msg::Desktop(file) => self.desktop = file,
            Msg::Say(problem) => self.say(problem, win),
            Msg::Done(result, now) => {
                let done = (!self.asked.is_empty()).then(|| self.asked.remove(0));
                self.now = *now;
                let unwanted = std::mem::take(&mut self.unwanted);
                if let (true, Ok(()), Some(Tell::AddCalendar { name, .. })) = (unwanted, &result, &done) {
                    self.asked.insert(0, Tell::RemoveCalendar(name.clone())); // before all others: the next calendar can have the same name
                }
                self.send(win); // the next one that waits. Before anything new comes in below, or that one would go out twice
                if self.own_done(done.as_ref(), &result, win) {
                    return;
                }
                match (result, done) {
                    _ if unwanted => {}
                    (Ok(()), Some(Tell::AddCalendar { .. })) => {
                        self.form = None;
                        // Who adds a calendar wants to see the meetings.
                        if !self.now.shows.meeting {
                            self.tell(Tell::Shows(Shows { meeting: true, ..self.seen().shows }), win);
                        }
                    }
                    (Err(problem), Some(Tell::AddCalendar { .. })) if self.form.is_some() => {
                        win.say(&problem);
                        self.form.as_mut().unwrap().problem = problem;
                    }
                    (Ok(()), Some(Tell::RemoveCalendar(_))) if self.now.calendars.is_empty() && self.now.shows.meeting => {
                        self.tell(Tell::Shows(Shows { meeting: false, ..self.seen().shows }), win);
                    }
                    (Err(problem), _) => self.say(problem, win),
                    _ => {}
                }
            }
            Msg::Go(at) => (self.at, self.message) = (at, None),
            Msg::Want(wish) => {
                if wish != self.seen().wish {
                    self.first_ask(missing(&self.now.changed, &wish), Tell::Look(wish, None), win);
                }
            }
            Msg::Startup(on) => self.first_ask(if on { vec![What::Startup] } else { vec![] }, Tell::Startup(on), win),
            Msg::Moves(on) => {
                let now = self.seen();
                self.tell(Tell::Shows(Shows { motion: on, ..now.shows }), win);
                self.update(Msg::Want(Wish { motion: on, ..now.wish }), win);
            }
            Msg::Tell(tell) => self.tell(tell, win),
            Msg::Answer(None) => self.asking = None,
            Msg::Answer(Some(minutes)) => {
                if let Some(mut asking) = self.asking.take() {
                    asking.left.remove(0);
                    if let Tell::Look(_, so_far) = &mut asking.then {
                        *so_far = minutes.or(*so_far);
                    }
                    self.first_ask(asking.left, asking.then, win);
                }
            }
            Msg::Minutes(n) => self.minutes = n,
            Msg::Parts => self.parts = !self.parts,
            Msg::Form(form) => {
                match self.adding().filter(|_| form.is_none()) {
                    Some(0) => self.unwanted = true,
                    Some(n) => drop(self.asked.remove(n)),
                    None => {}
                }
                if form.is_some() && self.form.is_none() {
                    win.after(0, Msg::Fade(0)); // the field is there after the next view
                }
                self.form = form;
            }
            Msg::Send => {
                if let Some(form) = self.form.as_mut().filter(|f| !f.link.trim().is_empty()) {
                    form.problem.clear();
                    let (link, first) = (form.link.trim().to_string(), CALENDARS[form.kind].0);
                    let first = if form.kind == 2 { "Calendar" } else { first };
                    let taken = |name: &String| self.now.calendars.contains(name);
                    let name = (1..).map(|n| if n == 1 { first.to_string() } else { format!("{first} {n}") }).find(|name| !taken(name)).unwrap();
                    if !self.busy() {
                        self.tell(Tell::AddCalendar { name, link }, win);
                    }
                }
            }
            Msg::Own(what) => self.own(what, win),
            Msg::Fade(0) => win.focus("link"),
            Msg::Fade(n) if n == self.number => self.message = None,
            Msg::Fade(_) => {}
        }
    }

    fn view(&self, width: f32, _: f32) -> Scene<Msg> {
        let (now, slim) = (self.seen(), width < 640.0);
        let page = match self.at {
            At::Taskbar => self.taskbar(&now, width - if slim { SLIM } else { SIDE } - 56.0),
            At::Widgets => widgets::page(&now),
            At::Island => self.island(&now),
            At::General => self.general(&now),
        };
        let page = column([column(page).gap(24.0).max_width(680.0)]).pad_each(28.0, 0.0, 28.0, 28.0);
        let page = column([row([]).height(TOP), scroll(page, None).key(format!("{:?}", self.at))]).wide();
        let body = row([self.side(slim), page]).across(Align::Spread).fill(Fill::Page);

        let mut layers = vec![];
        layers.extend(self.asking.as_ref().and_then(|a| self.question(a)));
        layers.extend(self.form.as_ref().map(|f| self.calendar(f)));
        layers.extend(self.draft.as_ref().map(|d| self.own_sheet(d)));
        if let Some(text_) = &self.message {
            let node = row([text(text_).lines(3).max_width(480.0)]).pads(16.0, 8.0).min_height(44.0).fill(Fill::Raised).radius(12.0).line().shadow().key("message");
            layers.push(Layer { key: "message".into(), node, place: Place::Bottom, from: String::new(), close: None, modal: false });
        }
        Scene { body, layers, keys: vec![(Key::Ctrl(','), Msg::Go(At::General))] }
    }
}

impl Window {
    fn side(&self, slim: bool) -> Node<Msg> {
        let pages = [(At::Taskbar, '\u{E90E}', "Taskbar"), (At::Widgets, '\u{F246}', "Widgets"), (At::Island, '\u{EC12}', "Island"), (At::General, '\u{E713}', "General")];
        let entry = |(at, sign, name): (At, char, &'static str)| {
            let on = self.at == at;
            let ink = if on { Ink::Main } else { Ink::Second };
            let word = (!slim).then(|| text(name).ink(ink).wide());
            let node = row([icon(sign).ink(ink)].into_iter().chain(word)).gap(12.0).pads(if slim { 12.0 } else { 10.0 }, 0.0).height(32.0).radius(8.0);
            let node = node.fill(if on { Fill::Veil } else { Fill::None }).hover(Fill::Veil).on(on).name(name).press(Msg::Go(at)).key(name);
            if slim { node.tip(name) } else { node }
        };
        let list = column(pages.map(entry)).gap(2.0).pad_each(8.0, TOP, 8.0, 12.0).wide();
        row([list, hair().width(1.0)]).across(Align::Spread).width(if slim { SLIM } else { SIDE }).fill(Fill::Side)
    }

    fn taskbar(&self, now: &Now, room: f32) -> Vec<Node<Msg>> {
        let at = LOOKS.iter().position(|l| *l == now.wish.look).unwrap_or(0);
        // All four beside each other, or two and two. Never three and one.
        let (least, size) = if room >= 576.0 { (132.0, (room.min(680.0) - 48.0) / 4.0) } else { (room / 2.0 - 10.0, (room - 16.0) / 2.0) };
        let cards = grid(least, (0..LOOKS.len()).map(|n| self.look(now, n, n == at, size))).gap(16.0);
        let mut all = vec![head("Taskbar"), column([cards, text(NAMES[at].1).ink(Ink::Second).lines(0), text(KINDS).style(Style::Small).ink(Ink::Muted).lines(0)]).gap(16.0)];
        if let Some(until) = &now.until {
            let words = format!("You are trying this until {until}. Then your taskbar goes back to how it was");
            let keep = button("Keep it", How::Main, Msg::Tell(Tell::Look(now.wish.clone(), Some(0.0)))).key("keep");
            all.insert(1, row([text(words).lines(0).wide(), keep]).gap(16.0).pads(16.0, 10.0).fill(Fill::Card).radius(12.0));
        }
        if LOOKS[at] == "glass" {
            let part = |(n, (name, about, part)): (usize, &(&'static str, &str, fn(&mut Parts) -> &mut bool))| {
                let wish = now.wish.clone();
                let on = *part(&mut wish.clone().parts);
                line(name, about, [switch(on, *name, move |on| {
                    let mut wish = wish.clone();
                    *PARTS[n].2(&mut wish.parts) = on;
                    Msg::Want(wish)
                })
                .key(*name)])
            };
            let (wide, deep): (Vec<_>, Vec<_>) = PARTS.iter().enumerate().partition(|(_, p)| p.0 == EVERYWHERE);
            let mut lines = vec![icon_size(now)];
            lines.extend(wide.into_iter().filter(|_| now.screens).map(part));
            lines.push(line("What is on the dock", "", [small(if self.parts { "Done" } else { "Change" }, Msg::Parts).name("Change what is on the dock").on(self.parts).key("parts")]));
            lines.extend(deep.into_iter().filter(|_| self.parts).map(part));
            all.push(group("On the dock", lines));
        } else {
            let wish = now.wish.clone();
            let hide = switch(wish.autohide, "Hide until you point at the edge", move |on| Msg::Want(Wish { autohide: on, ..wish.clone() })).key("hide");
            all.push(group("Behaviour", bar_size(now).into_iter().chain([line("Hide until you point at the edge", "The taskbar comes when the mouse touches the bottom of the screen", [hide])]).collect()));
        }
        all
    }

    /// One look: the person's own desktop with a small taskbar on it, and the name. `width` is that of the drawing.
    fn look(&self, now: &Now, n: usize, on: bool, width: f32) -> Node<Msg> {
        let dots = |many: usize, part: f32, gap: f32| {
            let (size, gap) = ((width * part).round(), (width * gap).round());
            let dot = |_| Node::new(Kind::Icon { glyph: '\u{E73B}', size, ink: Ink::White });
            row((0..many).map(dot)).gap(gap).along(Align::Centre)
        };
        let bar = |place: [f32; 4], fill: Fill, radius: f32, kid: Node<Msg>| {
            let node = row([kid.wide()]).fill(fill).at(place[0], place[1], place[2], place[3]);
            if radius > 0.0 { node.radius(radius) } else { node }
        };
        // Below the dark veil a light one: on a black picture nobody would see the dark one alone.
        let dark = |place, radius, marks| [bar(place, Fill::Light, radius, dots(0, 0.0, 0.0)), bar(place, Fill::Dark, radius, marks)];
        let few = |many| dots(many, 0.034, 0.027);
        let bars: Vec<_> = match n {
            0 => dark([0.0, 0.87, 1.0, 1.0], 0.0, few(5)).into(),
            1 => dark([0.03, 0.82, 0.97, 0.95], 4.0, few(5)).into(),
            2 => [dark([0.24, 0.82, 0.68, 0.95], 4.0, few(5)), dark([0.76, 0.82, 0.97, 0.95], 4.0, few(2))].into_iter().flatten().collect(),
            _ => {
                let [below, above] = dark([0.16, 0.68, 0.84, 0.93], 7.0, dots(5, 0.083, 0.036));
                vec![below, above.line()]
            }
        };
        let (name, more) = NAMES[n];
        let kids = [picture(self.desktop.clone())].into_iter().chain(bars);
        let screen = pile(kids).ratio(1.6).radius(8.0).line().ring(on);
        let label = text(name).ink(if on { Ink::Main } else { Ink::Second }).centred();
        column([screen, label]).gap(10.0).press(Msg::Want(now.wish.clone().with(LOOKS[n]))).on(on).name(name).tip(if on { "" } else { more }).key(name)
    }

    fn island(&self, now: &Now) -> Vec<Node<Msg>> {
        let set = |change: Box<dyn Fn(&mut Shows, bool)>| {
            let shows = now.shows.clone();
            move |on: bool| {
                let mut shows = shows.clone();
                change(&mut shows, on);
                Msg::Tell(Tell::Shows(shows))
            }
        };
        let first = line(
            "Show the island",
            "A thin line at the top of your main screen that opens into a black pill. Never over a game or a film",
            [switch(now.shows.on, "Show the island", set(Box::new(|s, on| s.on = on))).key("island")],
        );
        // For the widgets too, so it can be used while the island is off.
        let hides = line(HIDES, if now.exposed { EXPOSED } else { HIDDEN }, [switch(now.shows.hidden, HIDES, set(Box::new(|s, on| s.hidden = on))).key(HIDES)]);
        // The first is Claude. Who has no T3 Code is not asked about it.
        let mut things: Vec<_> = THINGS.iter().skip(usize::from(!drift_island::has_t3() && !cfg!(test))).map(|(name, more, part)| {
            let (on, part) = (*part(&mut now.shows.clone()), *part);
            line(name, more, [switch(on, *name, set(Box::new(move |s, on| *part(s) = on))).key(*name)])
        }).collect();
        let off: Vec<_> = ALWAYS.iter().filter(|(name, part)| !*part(&mut now.shows.clone()) && (*name != MEETING || !now.calendars.is_empty())).collect();
        if !off.is_empty() {
            let mut shows = now.shows.clone();
            off.iter().for_each(|(_, part)| *part(&mut shows) = true);
            let names = off.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
            things.push(line("Switched off", &names, [small("Show again", Msg::Tell(Tell::Shows(shows))).name(format!("Show again: {names}")).key("again")]));
        }
        let words = |m: &u32| if *m == 1 { "1 minute".into() } else { format!("{m} minutes") };
        let timer = [
            select(MINUTES.iter().map(words).collect(), self.minutes, "Timer: minutes", Msg::Minutes).height(28.0).key("minutes"),
            small("Start", Msg::Tell(Tell::Timer(MINUTES[self.minutes] * 60))).name("Start the timer").key("timer"),
        ];
        let mut meetings: Vec<_> = now.calendars.iter().map(|name| {
            line(name, "", [small("Remove", Msg::Tell(Tell::RemoveCalendar(name.clone()))).name(format!("Remove {name}")).key(format!("remove {name}"))])
        }).collect();
        let more = if now.calendars.is_empty() { "Then your next meeting shows 10 minutes before, with a button to join" } else { "" };
        meetings.push(line("Add a calendar", more, [small("Add", Msg::Form(Some(Form::default()))).name("Add a calendar").key("add")]));
        let rest = [group("What it shows", things), self.own_list(now), group("Messages", messages::lines(now)), group("Meetings", meetings), group("Timer", vec![line("Count down on the island", "", timer)])];
        vec![head("Island"), group("", vec![first, hides]), column(rest).gap(24.0).disabled(!now.shows.on)]
    }

    fn general(&self, now: &Now) -> Vec<Node<Msg>> {
        let names: Vec<&str> = self.words.iter().filter(|w| now.changed.contains(&w.what)).map(|w| w.name.as_str()).collect();
        let changes = if names.is_empty() { "Nothing right now".into() } else { names.join(", ") };
        let how = if now.wish.look == "glass" { "the dock stays on. To come back here, open Drift Taskbar from the Start menu" } else { "Drift Taskbar keeps running. Its icon near the clock opens it again" };
        let shows = now.shows.clone();
        // Who has it on from before can switch it off. Everybody else gets what Windows says.
        let moves = self.moves.then(|| line("Always animate", "Also while \"Animation effects\" are off in Windows", [switch(now.wish.motion, "Always animate", Msg::Moves).key("motion")]));
        let versions = move |on| Msg::Tell(Tell::Shows(Shows { versions: on, ..shows.clone() }));
        vec![
            head("General"),
            group("", [
                line("Start with Windows", "", [switch(now.startup, "Start with Windows", Msg::Startup).key("startup")]),
                line("Tell me about new versions", concat!("You have ", env!("CARGO_PKG_VERSION"), ". The island asks GitHub once a day and installs nothing"), [switch(now.shows.versions, "Tell me about new versions", versions).key("versions")]).disabled(!now.shows.on),
            ].into_iter().chain(moves).collect()),
            group("Windows", vec![
                line("What Drift Taskbar changed", &changes, []),
                line("If something does not go back", "How to put everything back by hand", [small("Open", Msg::Tell(Tell::Steps)).name("Open the steps for putting everything back").key("steps")]),
                line("Quit Drift Taskbar", "The normal Windows taskbar comes back", [small("Quit", Msg::Tell(Tell::Quit)).name("Quit Drift Taskbar").key("quit")]),
            ]),
            text(format!("Drift Taskbar {}. When you close this window, {how}", env!("CARGO_PKG_VERSION"))).style(Style::Small).ink(Ink::Muted).lines(0),
        ]
    }

    fn question(&self, asking: &Asking) -> Option<Layer<Msg>> {
        let q = &self.words.iter().find(|w| Some(&w.what) == asking.left.first())?.question;
        let mut foot = vec![button("Cancel", How::Normal, Msg::Answer(None)).key("cancel")];
        if q.can_try {
            foot.push(button(format!("Try for {TRY_MINUTES} minutes"), How::Normal, Msg::Answer(Some(Some(TRY_MINUTES as f64)))).key("try"));
        }
        foot.push(button(q.yes.clone(), How::Main, Msg::Answer(Some(None))).key("yes"));
        let lines = q.text.split("\n\n").map(|p| text(p).ink(Ink::Second).lines(0));
        Some(panel(&q.title, lines.collect(), foot, Msg::Answer(None)))
    }

    fn calendar(&self, form: &Form) -> Layer<Msg> {
        let (now, waits) = (form.clone(), self.busy());
        let kinds = choice(CALENDARS.map(|c| c.0.to_string()).into(), form.kind, "Which calendar", move |kind| Msg::Form(Some(Form { kind, problem: String::new(), ..now.clone() })));
        let now = form.clone();
        let mut link = field(form.link.as_str(), "Paste the private link", move |link| Msg::Form(Some(Form { link, problem: String::new(), ..now.clone() })));
        if let Kind::Field { secret, enter, .. } = &mut link.kind {
            (*secret, *enter) = (true, Some(Msg::Send));
        }
        let mut lines = vec![row([kinds.key("kinds")]), text(CALENDARS[form.kind].1).ink(Ink::Second).lines(0), link.key("link")];
        if form.problem.is_empty() {
            lines.push(text("Windows keeps the link in its password store. Drift Taskbar only reads the calendar, every 10 minutes").style(Style::Small).ink(Ink::Second).lines(0));
        } else {
            lines.push(text(form.problem.as_str()).ink(Ink::Bad).lines(0));
        }
        let add = button(if waits { "Checking" } else { "Add" }, How::Main, Msg::Send).disabled(waits || form.link.trim().is_empty()).key("send");
        panel("Add a calendar", lines, vec![button("Cancel", How::Normal, Msg::Form(None)).key("cancel"), add], Msg::Form(None))
    }
}

fn head(title: &str) -> Node<Msg> {
    row([text(title).style(Style::Large).wide()]).min_height(40.0)
}

fn hair() -> Node<Msg> {
    row([]).fill(Fill::Veil)
}

fn small(words: &str, msg: Msg) -> Node<Msg> {
    button(words, How::Normal, msg).height(28.0)
}

fn line(title: &str, more: &str, controls: impl IntoIterator<Item = Node<Msg>>) -> Node<Msg> {
    let more = (!more.is_empty()).then(|| text(more).style(Style::Small).ink(Ink::Muted).lines(0));
    row([column([text(title)].into_iter().chain(more)).wide()].into_iter().chain(controls)).gap(12.0).pads(16.0, 8.0).min_height(48.0)
}

/// A small and a large sign, and the slider between them.
fn icon_size(now: &Now) -> Node<Msg> {
    let (wish, at) = (now.wish.clone(), size::place(now.wish.parts.icon));
    let change = move |to: f32| Msg::Want(Wish { parts: Parts { icon: size::at(to), ..wish.parts }, ..wish.clone() });
    let sign = |size| Node::new(Kind::Icon { glyph: '\u{ECAA}', size, ink: Ink::Second });
    let more = if now.squeezed { "Icons are smaller right now, so everything fits" } else { "" };
    line("Icon size", more, [sign(12.0), slider(at, "Icon size", change).width(160.0).key("icon size"), sign(20.0)])
}

/// The same row for the taskbar of Windows, which knows two sizes. Where that is not ours to change, the page of Windows, and nothing where Windows
/// does not know it.
fn bar_size(now: &Now) -> Option<Node<Msg>> {
    let ours = now.sizes?;
    let wish = now.wish.clone();
    let control = if ours {
        choice(vec!["Small".into(), "Normal".into()], !wish.small as usize, "Icon size", move |n| Msg::Want(Wish { small: n == 0, ..wish.clone() }))
    } else {
        small("Open settings", Msg::Tell(Tell::Windows("ms-settings:taskbar"))).name("Open the taskbar settings of Windows")
    };
    Some(line("Icon size", if ours { "" } else { "You made the taskbar small in Windows" }, [control.key("bar size")]))
}

fn group(title: &str, lines: Vec<Node<Msg>>) -> Node<Msg> {
    let mut all = vec![];
    for line in lines {
        if !all.is_empty() {
            all.push(row([hair().height(1.0).wide()]).pad_each(16.0, 0.0, 0.0, 0.0));
        }
        all.push(line);
    }
    let title = (!title.is_empty()).then(|| text(title).style(Style::Strong));
    column(title.into_iter().chain([column(all).fill(Fill::Card).radius(12.0)])).gap(8.0)
}

/// A small question in the middle of the window.
fn panel(title: &str, mut lines: Vec<Node<Msg>>, foot: Vec<Node<Msg>>, close: Msg) -> Layer<Msg> {
    lines.push(row([space()].into_iter().chain(foot)).gap(8.0).pad_each(0.0, 8.0, 0.0, 0.0));
    sheet(title, lines, close)
}

fn sheet(title: &str, lines: Vec<Node<Msg>>, close: Msg) -> Layer<Msg> {
    let kids = [text(title).style(Style::Title).lines(0)].into_iter().chain(lines);
    let node = column(kids).gap(12.0).pad(20.0).width(440.0).fill(Fill::Raised).radius(14.0).line().shadow();
    Layer { key: "question".into(), node, place: Place::Centre, from: String::new(), close: Some(close), modal: true }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drift_common::changes::{Changes, ALL};
    use std::{
        path::{Path, PathBuf},
        sync::mpsc::{channel, Receiver},
    };

    mod buttons;

    /// A window that is not there, for the page. It hears what the page tells itself later.
    pub(super) struct Nowhere(std::sync::mpsc::Sender<Msg>);
    impl Win<Msg> for Nowhere {
        fn sender(&self) -> Sender<Msg> {
            let out = std::sync::Mutex::new(self.0.clone());
            Sender(Arc::new(move |msg| drop(out.lock().unwrap().send(msg))))
        }
        fn after(&mut self, _: u32, _: Msg) {}
        fn focus(&mut self, _: &str) {}
        fn reveal(&mut self, _: &str) {}
        fn pick_file(&mut self, _: &str, _: &[&str]) -> Option<PathBuf> {
            None
        }
        fn focused(&self) -> String {
            String::new()
        }
        fn hovers(&self, _: &str) -> bool {
            false
        }
        fn say(&mut self, _: &str) {}
        fn front(&mut self) {}
        fn close(&mut self) {}
    }

    fn words() -> Vec<Word> {
        crate::settings::words(&Changes::open(std::env::temp_dir().join("drift-window-words.json"), true, &ALL, "Drift Taskbar", || true))
    }

    fn now(look: &str) -> Now {
        let changed = if look == "glass" { vec![What::Glass, What::Startup] } else { vec![What::Taskbar] };
        Now { wish: Wish::default().with(look), startup: look == "glass", changed, ..Now::default() }
    }

    /// A page with a dock that does everything it is told, and remembers it. It says no to "rounded" and to calendars called "Other".
    pub(super) fn page(start: Now) -> (Window, Nowhere, Receiver<Msg>, Arc<std::sync::Mutex<Vec<Tell>>>) {
        let ((out, heard), told) = (channel(), Arc::new(std::sync::Mutex::new(vec![])));
        let (truth, list) = (std::sync::Mutex::new(start.clone()), told.clone());
        let link = move |tell: Tell| {
            let mut now = truth.lock().unwrap();
            list.lock().unwrap().push(tell.clone());
            match tell {
                Tell::Look(wish, _) if wish.look == "rounded" => return (Err("Windows says no".into()), now.clone()),
                Tell::Look(wish, _) => now.wish = wish,
                Tell::Startup(on) => now.startup = on,
                Tell::Shows(shows) => now.shows = shows,
                Tell::AddCalendar { name, .. } if name == "Calendar" => return (Err("There is no calendar behind this link".into()), now.clone()),
                Tell::AddCalendar { name, .. } => now.calendars.push(name),
                Tell::RemoveCalendar(name) => now.calendars.retain(|c| *c != name),
                Tell::Buttons(all, Some(_)) if all.iter().any(|b| b.name.starts_with("gone")) => return (Err("Not found. Was it moved or deleted?".into()), now.clone()),
                Tell::Buttons(all, _) => now.buttons = all,
                Tell::RemoveWidget(n) => now.widgets.retain(|w| w.n != n),
                Tell::RemoveWidgets => now.widgets.clear(),
                _ => {}
            }
            (Ok(()), now.clone())
        };
        (Window::new(Arc::new(link), words(), start), Nowhere(out), heard, told)
    }

    /// Until the dock has answered everything.
    pub(super) fn settle(w: &mut Window, win: &mut Nowhere, heard: &Receiver<Msg>) {
        while !w.asked.is_empty() {
            let msg = heard.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            w.update(msg, win);
        }
    }

    fn some_widgets() -> Vec<widgets::Row> {
        let entry = |n: u64, kind: &str, size: serde_json::Value, top: bool, bar: bool| serde_json::json!({"n": n, "kind": kind, "size": size, "top": top, "bar": bar, "values": [{"k": "cpu", "m": "t"}], "home": {"screen": "a", "name": "Screen 2", "x": ["left", 16.0], "y": ["top", 16.0]}});
        let all = [entry(1, "temperatures", "S".into(), false, false), entry(2, "limit", "S".into(), false, true), entry(4, "today", "XS".into(), true, false), entry(5, "agents", serde_json::json!([240, 120]), false, false)];
        all.iter().filter_map(|e| widgets::Row::read(e, e["n"] == 5)).collect()
    }

    #[test]
    fn every_widget_has_its_line_and_goes_at_once() {
        let mut start = now("glass");
        start.widgets = some_widgets();
        let places: Vec<_> = start.widgets.iter().map(|w| (w.name, w.place.as_str())).collect();
        assert_eq!(places, [("Temperatures", "Small, on the desktop"), ("Claude limit", "In the bar"), ("Today", "Mini, always on top"), ("Your agents", "Own size, 240 by 120, on the desktop, Screen 2")]);
        assert_eq!(widgets::Row::read(&serde_json::json!({"n": 9, "kind": "of a later version"}), false), None);
        let (mut w, mut win, heard, told) = page(start);
        w.at = At::Widgets;
        assert!(says(&w, "Your widgets") && says(&w, "Remove all widgets"));
        w.update(Msg::Tell(Tell::RemoveWidget(2)), &mut win);
        assert!(!says(&w, "In the bar") && says(&w, "Mini, always on top"), "it does not wait for the dock");
        w.update(Msg::Tell(Tell::RemoveWidgets), &mut win);
        assert!(!says(&w, "Your widgets") && says(&w, "Add widgets"));
        settle(&mut w, &mut win, &heard);
        assert!(w.seen().widgets.is_empty());
        assert_eq!(*told.lock().unwrap(), [Tell::RemoveWidget(2), Tell::RemoveWidgets]);
        // Without the dock there are none.
        w.now.wish.look = "standard".into();
        assert!(says(&w, "Widgets come with Glass") && !says(&w, "Add widgets"));
    }

    #[test]
    fn a_look_asks_first_and_then_it_is_there_at_once() {
        let (mut w, mut win, heard, told) = page(now("standard"));
        w.now.changed.clear();
        w.update(Msg::Want(Wish::default().with("glass")), &mut win);
        assert!(w.asking.is_some() && told.lock().unwrap().is_empty(), "nothing before the yes");
        w.update(Msg::Answer(None), &mut win);
        assert!(w.asking.is_none() && w.asked.is_empty() && w.seen().wish.look == "standard", "no");
        w.update(Msg::Want(Wish::default().with("glass")), &mut win);
        w.update(Msg::Answer(Some(Some(10.0))), &mut win);
        assert_eq!(w.seen().wish.look, "glass", "it does not wait for the dock");
        settle(&mut w, &mut win, &heard);
        assert_eq!(*told.lock().unwrap(), [Tell::Look(Wish::default().with("glass"), Some(10.0))]);
        assert_eq!(w.now.wish.look, "glass");
    }

    fn find<'a>(n: &'a Node<Msg>, yes: &dyn Fn(&Node<Msg>) -> bool) -> Option<&'a Node<Msg>> {
        if yes(n) { Some(n) } else { n.kids.iter().find_map(|k| find(k, yes)) }
    }

    fn says(w: &Window, text: &str) -> bool {
        find(&w.view(880.0, 660.0).body, &|n| matches!(&n.kind, Kind::Text { text: t, .. } if t.contains(text))).is_some()
    }

    #[test]
    fn the_settings_say_when_windows_does_not_hide_the_island() {
        let (mut w, ..) = page(now("glass"));
        w.at = At::Island;
        assert!(says(&w, HIDES) && says(&w, HIDDEN) && !says(&w, EXPOSED));
        w.now.exposed = true;
        assert!(says(&w, HIDES) && !says(&w, HIDDEN) && says(&w, EXPOSED));
    }

    #[test]
    fn the_icon_size_is_the_first_line_of_the_glass_dock_and_keeps_everything_else() {
        let (mut w, mut win, heard, told) = page(now("glass"));
        w.now.wish.parts.clock = false;
        let view = w.view(880.0, 660.0).body;
        let Kind::Slider { at, change } = &find(&view, &|n| n.key == "icon size").expect("the slider").kind else { panic!("no slider") };
        assert_eq!(*at, 0.5, "today's size is in the middle");
        let msg = change(1.0);
        let Msg::Want(wish) = &msg else { panic!("no wish") };
        assert!(wish.parts.icon == 72 && !wish.parts.clock && wish.look == "glass");
        assert!(!says(&w, "Icons are smaller"));
        w.update(msg, &mut win);
        settle(&mut w, &mut win, &heard);
        assert_eq!(told.lock().unwrap().len(), 1, "no question, and told once");
        w.now.squeezed = true;
        assert!(says(&w, "Icons are smaller"));
        for look in ["dock", "standard"] {
            assert!(find(&page(now(look)).0.view(880.0, 660.0).body, &|n| n.key == "icon size").is_none(), "{look}");
        }
    }

    #[test]
    fn the_taskbar_of_windows_has_two_sizes_or_the_way_to_its_own_page() {
        for look in ["standard", "rounded", "dock"] {
            let (mut w, ..) = page(now(look));
            let button = |n: &Node<Msg>| n.key == "bar size" && matches!(n.kind, Kind::Button { .. });
            w.now.sizes = None;
            assert!(find(&w.view(880.0, 660.0).body, &|n| n.key == "bar size").is_none(), "{look}: this Windows has no small taskbar");
            w.now.sizes = Some(false);
            assert!(find(&w.view(880.0, 660.0).body, &button).is_some(), "{look}: the person's own");
            w.now.sizes = Some(true);
            let view = w.view(880.0, 660.0);
            let Kind::Choice { at, change, .. } = &find(&view.body, &|n| n.key == "bar size").expect("the row").kind else { panic!("no choice") };
            let Msg::Want(wish) = change(0) else { panic!("no wish") };
            assert!(*at == 1 && wish.small && wish.look == look && crate::settings::missing(&w.now.changed, &wish) == crate::settings::missing(&w.now.changed, &w.now.wish), "no question for it");
        }
        assert!(find(&page(now("glass")).0.view(880.0, 660.0).body, &|n| n.key == "bar size").is_none(), "glass has its slider");
    }

    #[test]
    fn two_changes_to_windows_are_two_questions_and_one_wish() {
        let (mut w, mut win, heard, told) = page(now("standard"));
        w.now.changed.clear();
        let wish = Wish { autohide: true, ..Wish::default().with("dock") };
        w.update(Msg::Want(wish.clone()), &mut win);
        w.update(Msg::Answer(Some(Some(10.0))), &mut win);
        assert_eq!(w.asking.as_ref().unwrap().left, [What::AutoHide]);
        w.update(Msg::Answer(Some(None)), &mut win);
        settle(&mut w, &mut win, &heard);
        assert_eq!(*told.lock().unwrap(), [Tell::Look(wish, Some(10.0))], "a trial stays a trial");
    }

    #[test]
    fn many_looks_picked_quickly_end_with_the_last_one() {
        let (mut w, mut win, heard, told) = page(now("dock"));
        w.now.changed = ALL.to_vec();
        for look in ["glass", "standard", "dock", "standard", "glass"] {
            let wish = w.seen().wish.with(look);
            w.update(Msg::Want(wish), &mut win);
        }
        settle(&mut w, &mut win, &heard);
        let looks: Vec<String> = told.lock().unwrap().iter().map(|t| if let Tell::Look(w, _) = t { w.look.clone() } else { String::new() }).collect();
        assert_eq!((looks.first().unwrap().as_str(), looks.last().unwrap().as_str(), looks.len() <= 3), ("glass", "glass", true), "{looks:?}");
        assert_eq!(w.now.wish.look, "glass");
    }

    #[test]
    fn a_problem_is_told_and_everything_is_as_before() {
        let (mut w, mut win, heard, _) = page(now("dock"));
        w.update(Msg::Want(Wish::default().with("rounded")), &mut win);
        settle(&mut w, &mut win, &heard);
        assert_eq!((w.seen().wish.look.as_str(), w.message.as_deref()), ("dock", Some("Windows says no")));
    }

    #[test]
    fn a_calendar_gets_a_name_of_its_own_and_switches_the_meetings_on() {
        let (mut w, mut win, heard, told) = page(now("glass"));
        for n in 0..2 {
            w.update(Msg::Form(Some(Form { link: format!(" https://calendar.example/{n} "), ..Form::default() })), &mut win);
            w.update(Msg::Send, &mut win);
            w.update(Msg::Send, &mut win); // twice, too quickly
            settle(&mut w, &mut win, &heard);
            assert!(w.form.is_none() && w.now.shows.meeting);
        }
        assert_eq!(w.now.calendars, ["Google", "Google 2"]);
        assert!(told.lock().unwrap().contains(&Tell::AddCalendar { name: "Google".into(), link: "https://calendar.example/0".into() }), "without the spaces around it");
        w.update(Msg::Form(Some(Form { kind: 2, link: "https://nothing.example".into(), ..Form::default() })), &mut win);
        w.update(Msg::Send, &mut win);
        settle(&mut w, &mut win, &heard);
        assert_eq!(w.form.as_ref().unwrap().problem, "There is no calendar behind this link", "and what was typed is still there");
        w.update(Msg::Form(None), &mut win);
        w.update(Msg::Tell(Tell::RemoveCalendar("Google".into())), &mut win);
        settle(&mut w, &mut win, &heard);
        assert_eq!(w.now.calendars, ["Google 2"]);
        assert!(w.now.shows.meeting);
        w.update(Msg::Tell(Tell::RemoveCalendar("Google 2".into())), &mut win);
        settle(&mut w, &mut win, &heard);
        assert!(!w.now.shows.meeting, "without a calendar there is no meeting");
    }

    #[test]
    fn a_calendar_that_was_cancelled_does_not_stay() {
        let (mut w, mut win, heard, _) = page(now("glass"));
        let fill = |w: &mut Window, win: &mut Nowhere, n| {
            w.update(Msg::Form(Some(Form { link: format!("https://calendar.example/{n}"), ..Form::default() })), win);
            w.update(Msg::Send, win);
        };
        fill(&mut w, &mut win, 0);
        assert!(w.busy());
        w.update(Msg::Form(None), &mut win);
        assert!(!w.busy() && w.form.is_none(), "it can be tried again at once");
        fill(&mut w, &mut win, 1); // the same name, while the first one is still on its way
        w.update(Msg::Form(Some(Form { link: "typed meanwhile".into(), ..Form::default() })), &mut win);
        let msg = heard.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        w.update(msg, &mut win);
        assert_eq!(w.form.as_ref().unwrap().link, "typed meanwhile", "the answer to the first one does not close the second");
        assert_eq!(w.asked, [Tell::RemoveCalendar("Google".into()), Tell::AddCalendar { name: "Google".into(), link: "https://calendar.example/1".into() }]);
        w.update(Msg::Form(None), &mut win); // also cancelled, before it went out
        settle(&mut w, &mut win, &heard);
        assert!(w.now.calendars.is_empty() && !w.now.shows.meeting && w.message.is_none(), "{:?}", w.now.calendars);
    }

    #[test]
    fn always_animate_counts_for_the_dock_and_for_the_island() {
        let (mut w, mut win, heard, _) = page(now("glass"));
        w.update(Msg::Moves(true), &mut win);
        settle(&mut w, &mut win, &heard);
        assert!(w.now.wish.motion && w.now.shows.motion);
        w.at = At::General;
        assert!(!says(&w, "Always animate"), "who never had it is not asked");
        let mut old = now("glass");
        old.wish.motion = true;
        (w, ..) = page(old);
        w.at = At::General;
        assert!(says(&w, "Always animate"));
        w.now.wish.motion = false;
        assert!(says(&w, "Always animate"), "a switch stays under the mouse");
    }

    #[test]
    fn what_was_switched_off_has_one_line_that_brings_it_all_back() {
        let (mut w, mut win, heard, _) = page(now("glass"));
        w.at = At::Island;
        assert!(!says(&w, "Switched off") && !w.now.shows.meeting, "no calendar, so no meeting is missed");
        (w.now.shows.battery, w.now.shows.details) = (false, false);
        assert!(says(&w, "Switched off") && says(&w, "Low battery, Small pieces over windows"));
        w.now.calendars = vec!["Google".into()];
        assert!(says(&w, "Small pieces over windows, Next meeting"));
        let again = find(&w.view(880.0, 660.0).body, &|n| n.key == "again").and_then(|n| n.press.clone()).expect("the button");
        w.update(again, &mut win);
        settle(&mut w, &mut win, &heard);
        assert!(!says(&w, "Switched off") && w.now.shows.battery && w.now.shows.details && w.now.shows.meeting);
    }

    #[test]
    fn what_is_on_the_dock_is_one_step_deeper_and_only_what_matters_here_shows() {
        let (mut w, mut win, ..) = page(now("glass"));
        assert!(says(&w, KINDS) && says(&w, "What is on the dock") && !says(&w, "Recycle Bin") && !says(&w, EVERYWHERE));
        w.now.screens = true;
        assert!(says(&w, EVERYWHERE));
        w.update(Msg::Parts, &mut win);
        assert!(says(&w, "Recycle Bin"));
        assert!(says(&page(now("standard")).0, KINDS));
    }

    fn messages_of(w: &mut Window, chosen: &[(&str, &str)], reach: Reach) {
        let source = |(name, words): &(&str, &str)| Source { id: (*name).into(), name: (*name).into(), words: (*words).into() };
        (w.at, w.now.reach, w.now.senders) = (At::Island, reach, Some([("Team", ""), ("Letters", ""), ("Browser", "")].iter().map(source).collect()));
        (w.now.shows.messages, w.now.shows.sources) = (true, chosen.iter().map(source).collect());
    }

    /// Pictures of every state, to look at: `design\out\dock\window`.
    #[test]
    fn every_state_can_be_drawn() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let out = root.join(r"design\out\dock\window");
        std::fs::create_dir_all(&out).unwrap();
        type Make = fn(&mut Window, &mut Nowhere);
        let states: [(&str, &str, Make); 19] = [
            ("glass", "glass", |_, _| ()),
            ("squeezed", "glass", |w, _| (w.now.squeezed, w.now.wish.parts.icon) = (true, 72)),
            ("parts", "glass", |w, _| (w.now.screens, w.parts) = (true, true)),
            ("off", "glass", |w, _| (w.at, w.now.shows.battery, w.now.shows.privacy, w.now.shows.timer, w.now.shows.details) = (At::Island, false, false, false, false)),
            ("dock", "dock", |w, _| (w.now.until, w.now.sizes) = (Some("14:32".into()), Some(true))),
            ("question", "dock", |w, win| w.update(Msg::Want(Wish::default().with("glass")), win)),
            ("problem", "dock", |w, win| w.say("The dock could not start, so nothing changed. Restart the computer, then choose Glass again.".into(), win)),
            ("island", "glass", |w, _| w.at = At::Island),
            ("exposed", "glass", |w, _| (w.at, w.now.exposed) = (At::Island, true)),
            ("meetings", "glass", |w, _| (w.at, w.now.shows.meeting, w.now.calendars) = (At::Island, true, vec!["Google".into(), "Outlook".into()])),
            ("calendar", "glass", |w, _| (w.at, w.form) = (At::Island, Some(Form { link: "https://x".into(), ..Form::default() }))),
            ("wrong", "glass", |w, _| (w.at, w.form) = (At::Island, Some(Form { kind: 1, link: "https://x".into(), problem: "There is no calendar behind this link. Copy it again".into() }))),
            ("widgets", "glass", |w, _| (w.at, w.now.widgets) = (At::Widgets, some_widgets())),
            ("no widgets", "glass", |w, _| w.at = At::Widgets),
            ("widgets elsewhere", "standard", |w, _| w.at = At::Widgets),
            ("general", "glass", |w, _| w.at = At::General),
            ("messages", "glass", |w, _| messages_of(w, &[("Team", "harbour, office"), ("Letters", "")], Reach::Open)),
            ("messages-none", "glass", |w, _| messages_of(w, &[], Reach::Off)),
            ("messages-worst", "glass", |w, _| {
                let words = "a very long list of words, that goes on and on, and does not fit into the field at all, harbour, office";
                messages_of(w, &[("The long name of a program that never ends and goes on", words), ("\u{65e5}\u{672c}\u{8a9e}", "")], Reach::Denied)
            }),
        ];
        for (name, look, change) in states {
            let (mut w, mut win, ..) = page(now(look));
            w.desktop = root.join(r"design\img\sky.jpg").display().to_string();
            change(&mut w, &mut win);
            for (width, height, scale, colours) in [(880.0, 660.0, 1.0, Colours::Dark), (880.0, 1040.0, 1.0, Colours::Light), (560.0, 480.0, 1.5, Colours::Dark), (880.0, 660.0, 1.0, Colours::Contrast)] {
                let file = out.join(format!("{name}-{width}-{}-{colours:?}.png", (scale * 100.0) as u32));
                // The messages are further down on the page.
                let height = if name.starts_with("messages") { 1_500.0 } else { height };
                shoot(&w, &file, width, height, scale, colours, None).unwrap();
            }
        }
    }
}
