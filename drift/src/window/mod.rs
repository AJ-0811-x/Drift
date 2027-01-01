//! The window of Drift. It shows the `View` of the background program and sends questions to it: this file is what it knows and what every
//! message does, the pages are in the other files. Nothing in here waits for the disk or the internet.
mod browse;
mod card;
mod map;
mod open;
mod screens;
mod settings;
mod side;
#[cfg(test)]
mod tests;
pub mod thumbs;

use crate::{
    store::{Item, Widgets, DEFAULT},
    talk::{Ask, Card, Kind as Sort, Line, Question, Tell, View, TOPICS},
};
use browse::Part;
use drift_kit::{self as kit, *};
use open::Open;
pub use settings::Form;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};

/// The list on the left, and what is left of it in a small window.
const SIDE: f32 = 232.0;
const SLIM: f32 = 56.0;
/// An upright card is at least this wide.
const TALL: f32 = 160.0;
/// The upper edge, where the buttons of Windows are and where the window can be moved.
const TOP: f32 = 44.0;
const SORTS: [&str; 3] = ["All", "Live", "Still"];
const VIDEOS: [&str; 3] = ["mp4", "webm", "mov"];

/// The page that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    Screens,
    Live,
    Still,
    Topic(usize),
    /// What a search found.
    Words,
    Settings,
}

#[derive(Clone)]
pub enum Msg {
    Tell(Box<Tell>),
    /// The background is gone.
    Gone,
    Go(At),
    /// Ctrl+F.
    Search,
    Type(String),
    /// Nobody typed for a moment. The number says after which letter.
    Rest(u64),
    Enter,
    Fresh,
    Again,
    More,
    /// A search takes too long.
    Late(u64),
    Mine(usize),
    Sorts(usize),
    Tall(bool),
    Open(String),
    Step(isize),
    Back,
    /// Opens the menu of the thing with this key. Empty: closes it.
    Menu(String),
    Use(String, Option<String>),
    Keep(String),
    Cancel(String),
    /// Every 5 seconds while something is downloaded.
    Check,
    Remove(String),
    /// The Delete key: the wallpaper that has the keyboard.
    Delete,
    Undo,
    /// What needs nothing else than the question.
    Ask(Ask),
    /// The slider still moves, so it is asked for a little later.
    Later(Widgets),
    Due(u64),
    Form(Option<Form>),
    /// The main button of the question.
    Send,
    Add,
    GoogleFile,
    Fade(u64),
}

/// The short line at the lower edge.
pub struct Message {
    text: String,
    press: Option<(&'static str, Msg)>,
    number: u64,
}

pub struct Window {
    ask: Box<dyn Fn(Question) + Send + Sync>,
    pub view: View,
    /// The first state is here. Until then it shows nothing rather than something wrong.
    ready: bool,
    pub at: At,
    /// Where an empty search field goes back to.
    before: At,
    /// What stands in the search field, and what the results are for.
    pub words: String,
    pub sought: String,
    /// "All", "Live" or "Still" for the own wallpapers and for results.
    pub mine: usize,
    pub sorts: usize,
    /// None: the shape of the main screen decides.
    tall: Option<bool>,
    pub found: Vec<Vec<Part>>,
    /// The results of the pages that were open before, so that going back takes no time.
    kept: BTreeMap<(At, usize), (u64, Vec<Vec<Part>>)>,
    /// Another one for each new search. It belongs to the key of the scroll place.
    search: u64,
    /// The own wallpapers in their order. It stays while the page is open, so nothing jumps away under the mouse.
    order: Vec<String>,
    pub asked: BTreeMap<u64, Ask>,
    /// How many bytes of each download are here, and how far that is, 0 to 1. None: not known.
    pub progress: BTreeMap<String, (u64, Option<f32>)>,
    /// How many bytes there were at the last look, and at how many looks it stood still. None: nobody looks.
    looks: Option<HashMap<String, (u64, u32)>>,
    /// Downloads that the person ended. What still comes for them means nothing.
    stopped: HashSet<String>,
    /// The download that was begun or ended last, and when.
    just: (String, Instant),
    /// The one that was removed last, until the screens show something else.
    gone: Option<Card>,
    pub open: Option<Open>,
    menu: String,
    form: Option<Form>,
    /// The place to search that was cancelled while it was tried out, and those that were there before. Another one waits until this answer is here.
    unwanted: Option<(u64, Vec<String>)>,
    pub message: Option<Message>,
    later: Option<Widgets>,
    /// The last number that was given to a question, a letter or a message.
    number: u64,
    typed: u64,
}

impl Window {
    pub fn new(ask: Box<dyn Fn(Question) + Send + Sync>) -> Window {
        Window {
            ask, view: View::default(), ready: false, at: At::Screens, before: At::Screens, words: String::new(), sought: String::new(), mine: 0, sorts: 0, tall: None, found: vec![],
            kept: BTreeMap::new(), search: 0, order: vec![], asked: BTreeMap::new(), progress: BTreeMap::new(), looks: None, stopped: HashSet::new(), just: (String::new(), Instant::now()), gone: None, open: None, menu: String::new(),
            form: None, unwanted: None, message: None, later: None, number: 0, typed: 0,
        }
    }

    fn next(&mut self) -> u64 {
        self.number += 1;
        self.number
    }

    fn ask(&mut self, ask: Ask) -> u64 {
        let number = self.next();
        self.asked.insert(number, ask.clone());
        (self.ask)(Question { number, ask });
        number
    }

    /// Asks, and shows it as done at once.
    fn do_it(&mut self, ask: Ask) {
        self.expect(&ask);
        self.ask(ask);
    }

    /// The place to search that is tried out just now.
    fn trying(&self) -> Option<(u64, Ask)> {
        self.asked.iter().find(|(_, a)| matches!(a, Ask::AddSource { .. })).map(|(n, a)| (*n, a.clone()))
    }

    /// Drift undoes its changes and closes. Nothing can stop that.
    fn leaving(&self) -> bool {
        self.asked.values().any(|a| matches!(a, Ask::RemoveAll { .. }))
    }

    /// What the state will be when this has been done.
    fn expect(&mut self, ask: &Ask) {
        let v = &mut self.view;
        match ask {
            Ask::Pause { on } => {
                v.paused = *on;
                v.screens.iter_mut().for_each(|s| s.playing = !on);
            }
            Ask::BatteryPause { on } => v.battery_pause = *on,
            Ask::Autostart { on } => v.autostart = *on,
            Ask::LockScreen { on } => (v.lock.on, v.lock.problem) = (*on, String::new()),
            Ask::Widgets { widgets } => v.widgets = widgets.clone(),
            Ask::RemoveSource { id } => v.sources.retain(|s| s.id != *id),
            Ask::Remove { id } => v.cards.retain(|c| c.item.id != *id),
            Ask::Use { item, screen } if v.cards.iter().any(|c| c.item.id == item.id && card::here(c)) => {
                v.screens.iter_mut().filter(|s| screen.as_ref().is_none_or(|key| *key == s.key)).for_each(|s| s.shows = item.id.clone());
            }
            _ => {}
        }
    }

    /// The own wallpaper with this id.
    pub fn mine(&self, id: &str) -> Option<&Card> {
        self.view.cards.iter().find(|c| c.item.id == id)
    }

    /// Any wallpaper that the window knows.
    pub fn card(&self, id: &str) -> Option<&Card> {
        let found = || self.found.iter().flatten().flat_map(|p| p.cards.iter().flatten()).find(|c| c.item.id == id);
        self.mine(id).or_else(found).or(self.gone.as_ref().filter(|c| c.item.id == id)).or(self.open.as_ref().map(|o| &o.card).filter(|c| c.item.id == id))
    }

    /// The wallpaper behind the key of a card or a screen: "mine:pixabay-1", "screen:DISPLAY1".
    fn behind(&self, key: &str) -> Option<&Card> {
        let (place, id) = key.trim_start_matches("more ").split_once(':')?;
        self.card(if place == "screen" { &self.view.screens.iter().find(|s| s.key == id)?.shows } else { id })
    }

    pub fn library(&self) -> impl Iterator<Item = &Card> {
        self.view.cards.iter().filter(|c| self.mine == 0 || card::live(&c.item) == (self.mine == 1))
    }

    /// What the search has found. None: an empty place for what is on its way.
    pub fn results(&self) -> Vec<Option<&Card>> {
        let all = self.found.iter().enumerate().flat_map(|(n, round)| browse::mix(round, n == 0));
        // The own one knows more: its file, and how sharp it is.
        all.map(|c| c.map(|c| self.mine(&c.item.id).unwrap_or(c))).collect()
    }

    /// The wallpapers beside the opened one.
    fn row_of(&self, o: &Open) -> Vec<&Card> {
        if o.from.starts_with("found:") { self.results().into_iter().flatten().collect() } else { self.library().collect() }
    }

    /// The place of the opened one among them, and how many there are.
    pub fn beside(&self, o: &Open) -> (usize, usize) {
        let row = self.row_of(o);
        row.iter().position(|c| c.item.id == o.card.item.id).map_or((0, 0), |at| (at, row.len()))
    }

    pub fn busy(&self, id: &str) -> bool {
        self.progress.contains_key(id)
    }

    /// There are wide screens, and there are upright ones.
    pub fn shapes(&self) -> (bool, bool) {
        let tall = |s: &&crate::talk::Monitor| s.at[3] > s.at[2];
        let n = self.view.screens.iter().filter(tall).count();
        (n < self.view.screens.len() || n == 0, n > 0)
    }

    /// It looks for upright ones.
    pub fn tall(&self) -> bool {
        match self.shapes() {
            (true, true) => self.tall.unwrap_or_else(|| self.view.screens.iter().any(|s| s.at[..2] == [0, 0] && s.at[3] > s.at[2])),
            (_, tall) => tall,
        }
    }

    /// A new state. What was asked for and not answered yet is shown as done, so that nothing jumps back for a moment.
    fn show(&mut self, mut view: View, win: &mut dyn Win<Msg>) {
        if !view.cards.iter().any(|c| c.item.id == DEFAULT) {
            let item = Item { id: DEFAULT.into(), title: "Ridgeline".into(), ..Item::default() };
            view.cards.push(Card { item, name: "Ridgeline".into(), still: view.ridgeline.clone(), ..Card::default() });
        }
        let (tall, sources) = (self.tall(), std::mem::take(&mut self.view.sources));
        self.view = view;
        for ask in self.asked.values().cloned().collect::<Vec<_>>() {
            self.expect(&ask);
        }
        if let Some(widgets) = &self.later {
            self.view.widgets = widgets.clone();
        }
        let here = |id: &String| self.view.cards.iter().any(|c| c.item.id == *id && c.file.is_some());
        self.progress.retain(|id, _| !here(id));
        self.sort(!self.ready);
        if self.ready && (tall != self.tall() || sources != self.view.sources) {
            self.fresh(win);
        }
        self.ready = true;
    }

    /// Last used first. `again`: puts all in order, otherwise only new ones get a place, in front.
    fn sort(&mut self, again: bool) {
        let mut used: HashMap<&str, u64> = HashMap::new();
        for p in &self.view.history {
            let last = used.entry(&p.id).or_default();
            *last = p.at.max(*last);
        }
        let old: HashMap<&str, usize> = if again { HashMap::new() } else { self.order.iter().enumerate().map(|(n, id)| (id.as_str(), n + 1)).collect() };
        self.view.cards.sort_by_cached_key(|c| {
            let id = c.item.id.as_str();
            (old.get(id).copied().unwrap_or(0), std::cmp::Reverse(used.get(id).copied().unwrap_or(c.item.updated)))
        });
        // Removed ones keep their place, for Undo.
        let mut order: Vec<String> = self.view.cards.iter().map(|c| c.item.id.clone()).collect();
        if !again {
            let there: HashSet<&String> = order.iter().collect();
            let away: Vec<(usize, String)> = self.order.iter().enumerate().filter(|(_, id)| !there.contains(id)).map(|(n, id)| (n, id.clone())).collect();
            let new = order.len() + away.len() - self.order.len();
            away.into_iter().for_each(|(n, id)| order.insert((n + new).min(order.len()), id));
        }
        self.order = order;
    }

    /// Asks for the next page of everything that has one, or for the first.
    fn look(&mut self, win: &mut dyn Win<Msg>) {
        let (words, topic) = match self.at {
            At::Live | At::Still => ("", ""),
            At::Topic(n) => ("", TOPICS[n]),
            At::Words => (self.sought.as_str(), ""),
            _ => return,
        };
        let sorts = match (self.at, self.sorts) {
            (At::Live, _) => vec![Sort::Live],
            (At::Still, _) => vec![Sort::Still],
            (_, 1) => vec![Sort::Live],
            (_, 2) => vec![Sort::Still],
            _ => vec![Sort::Live, Sort::Still],
        };
        let page = self.found.len() as u32 + 1;
        let goes_on = |sort: &Sort| self.found.last().is_none_or(|round| round.iter().any(|p| p.sort == *sort && p.more));
        let asks: Vec<(Sort, Ask)> = sorts
            .into_iter()
            .filter(goes_on)
            .map(|kind| (kind, Ask::Search { kind, words: words.into(), topic: topic.into(), page, tall: self.tall() }))
            .collect();
        let mut round = vec![];
        for (sort, ask) in asks {
            let number = self.ask(ask);
            win.after(20_000, Msg::Late(number));
            round.push(Part { number, sort, cards: None, problem: String::new(), more: false });
        }
        if !round.is_empty() {
            self.found.push(round);
        }
    }

    /// The same search from its start.
    fn fresh(&mut self, win: &mut dyn Win<Msg>) {
        self.kept.clear();
        self.found.clear();
        self.search = self.next();
        self.look(win);
    }

    fn go(&mut self, at: At, win: &mut dyn Win<Msg>) {
        self.open = None;
        if at == self.at && at != At::Words {
            return;
        }
        // A page that had nothing, or no connection, is asked again when somebody comes back.
        if !self.results().is_empty() && self.at != At::Words {
            self.kept.insert((self.at, self.sorts), (self.search, std::mem::take(&mut self.found)));
        }
        if at != At::Words {
            (self.before, self.words) = (at, String::new());
        }
        self.at = at;
        match self.kept.remove(&(at, self.sorts)) {
            Some((search, found)) => (self.search, self.found) = (search, found),
            None => {
                self.found.clear();
                self.search = self.next();
                self.look(win);
            }
        }
        if at == At::Screens {
            self.sort(true);
        }
    }

    /// Searches for what stands in the field.
    fn find(&mut self, win: &mut dyn Win<Msg>) {
        let words = self.words.trim();
        if words.is_empty() || (self.at == At::Words && self.sought == words) {
            return;
        }
        self.sought = words.into();
        self.kept.retain(|(at, _), _| *at != At::Words); // those are for the words before
        self.go(At::Words, win);
    }

    /// The list with the place for this answer: the open one, or one that was left while it waited.
    fn waits(&mut self, number: u64) -> Option<&mut Vec<Vec<Part>>> {
        std::iter::once(&mut self.found).chain(self.kept.values_mut().map(|k| &mut k.1)).find(|f| f.iter().flatten().any(|p| p.number == number))
    }

    /// The answer to a search. Without the question any more, or after a first answer, it means nothing.
    fn found(&mut self, number: u64, cards: Vec<Card>, problem: String, more: bool, win: &mut dyn Win<Msg>) {
        if self.asked.remove(&number).is_none() {
            return;
        }
        let shown = self.found.iter().flatten().any(|p| p.number == number);
        let Some(all) = self.waits(number) else { return };
        let mut seen: HashSet<String> = all.iter().flatten().flat_map(|p| p.cards.iter().flatten()).map(|c| c.item.id.clone()).collect();
        let cards: Vec<Card> = cards.into_iter().filter(|c| seen.insert(c.item.id.clone())).collect();
        let Some(part) = all.iter_mut().flatten().find(|p| p.number == number) else { return };
        // A source that only repeats itself has nothing more.
        part.more = more && !cards.is_empty();
        (part.cards, part.problem) = (Some(cards), problem);
        if shown && self.found.len() == 1 && self.found[0].iter().all(|p| p.cards.is_some()) {
            win.say(&match self.results().len() {
                0 => "Nothing found".into(),
                n => format!("{n} wallpapers found"),
            });
        }
    }

    fn answer(&mut self, number: u64, ok: bool, text: String, win: &mut dyn Win<Msg>) {
        if matches!(self.asked.get(&number), Some(Ask::Search { .. })) {
            return self.found(number, vec![], text, false, win);
        }
        if self.unwanted.as_ref().is_some_and(|u| u.0 == number) {
            let before = self.unwanted.take().unwrap().1;
            let new: Vec<String> = self.view.sources.iter().map(|s| s.id.clone()).filter(|id| ok && !before.contains(id)).collect();
            new.into_iter().for_each(|id| self.do_it(Ask::RemoveSource { id }));
            if let Some((number, ask)) = self.trying() {
                (self.ask)(Question { number, ask });
            }
            return;
        }
        let Some(ask) = self.asked.remove(&number) else { return };
        if let Ask::Use { item, .. } | Ask::Keep { item } = &ask {
            self.progress.remove(&item.id);
            if self.stopped.remove(&item.id) {
                return;
            }
        }
        match (ask, &mut self.form) {
            (Ask::AddSource { .. }, Some(Form::Source { problem, .. })) if !ok => {
                *problem = text;
                win.say(&problem.clone());
                win.focus("key");
            }
            (Ask::AddSource { .. }, form) if ok => {
                *form = None;
                self.tell(if text.is_empty() { "Added".into() } else { text }, None, win);
            }
            (ask, _) if !ok => {
                if matches!(ask, Ask::RemoveAll { .. }) {
                    self.form = None;
                }
                self.tell(text, None, win);
                // What was already shown as done is not: the background knows how it is.
                self.ask(Ask::View);
            }
            (Ask::Keep { item }, _) => {
                let name = self.card(&item.id).map_or(item.title.clone(), |c| c.name.clone());
                self.tell(format!("Added {name}"), None, win);
            }
            (Ask::Import { .. }, _) => {
                // The person chooses its screen right away.
                let new = self.view.cards.iter().filter(|c| c.item.id.starts_with("file-")).max_by_key(|c| c.item.updated);
                if let Some(id) = new.map(|c| c.item.id.clone()) {
                    self.open(&format!("mine:{id}"), win);
                }
            }
            (Ask::Use { .. }, _) => win.say(&text),
            _ => {}
        }
    }

    fn tell(&mut self, text: String, press: Option<(&'static str, Msg)>, win: &mut dyn Win<Msg>) {
        if text.is_empty() {
            return;
        }
        let number = self.next();
        win.say(&text);
        win.after(6000, Msg::Fade(number));
        self.message = Some(Message { text, press, number });
    }

    fn open(&mut self, key: &str, win: &mut dyn Win<Msg>) {
        if let Some(card) = self.behind(key).cloned() {
            self.open = Some(Open { card, from: key.into() });
            win.reveal(key);
        }
    }

    fn step(&mut self, by: isize, win: &mut dyn Win<Msg>) {
        let Some(o) = &self.open else { return };
        let row = self.row_of(o);
        let to = row.iter().position(|c| c.item.id == o.card.item.id).and_then(|at| at.checked_add_signed(by)).filter(|to| *to < row.len());
        let Some(to) = to else { return };
        let (place, near) = (if o.from.starts_with("found:") { "found" } else { "mine" }, to + 6 > row.len());
        let card = row[to].clone();
        win.say(&card.name);
        let from = format!("{place}:{}", card.item.id);
        win.reveal(&from);
        self.open = Some(Open { card, from });
        if near {
            self.more(win);
        }
    }

    /// The next page, when the last one is complete.
    fn more(&mut self, win: &mut dyn Win<Msg>) {
        if self.found.last().is_some_and(|round| round.iter().all(|p| p.cards.is_some() && p.problem.is_empty())) {
            self.look(win);
        }
    }

    /// Something is downloaded, so from now on it looks every 5 seconds how far that is.
    fn watch(&mut self, win: &mut dyn Win<Msg>) {
        if self.looks.is_none() {
            self.looks = Some(HashMap::new());
            win.after(5_000, Msg::Check);
        }
    }

    fn check(&mut self, win: &mut dyn Win<Msg>) {
        let old = self.looks.take().unwrap_or_default();
        let look = |(id, (bytes, _)): (&String, &(u64, Option<f32>))| (id.clone(), (*bytes, old.get(id).filter(|o| o.0 == *bytes).map_or(0, |o| o.1 + 1)));
        let now: HashMap<_, _> = self.progress.iter().map(look).collect();
        // One that another window began may be over without a word.
        let mine: HashSet<&str> = self.asked.values().filter_map(|a| if let Ask::Use { item, .. } | Ask::Keep { item } = a { Some(item.id.as_str()) } else { None }).collect();
        self.progress.retain(|id, _| mine.contains(id.as_str()) || now[id].1 < 3);
        if !self.progress.is_empty() {
            self.watch(win);
            self.looks = Some(now);
        }
    }

    /// Nothing has come for some seconds, and there is more to come.
    pub fn stuck(&self, id: &str) -> bool {
        let look = self.looks.as_ref().and_then(|l| l.get(id));
        self.progress.get(id).is_some_and(|(bytes, part)| *part != Some(1.0) && look.is_some_and(|l| l.0 == *bytes && l.1 > 0))
    }

    fn use_it(&mut self, id: &str, screen: Option<String>, win: &mut dyn Win<Msg>) {
        let Some(card) = self.card(id).cloned() else { return };
        let mut there = self.view.screens.iter().filter(|s| screen.as_ref().is_none_or(|key| *key == s.key)).peekable();
        if self.busy(id) || there.peek().is_some() && there.all(|s| s.shows == id) {
            return;
        }
        if !card::here(&card) {
            if self.quick(id) {
                return;
            }
            self.progress.insert(id.into(), (0, None));
            self.watch(win);
        }
        self.stopped.remove(id);
        self.do_it(Ask::Use { item: card.item, screen });
    }

    /// The button that begins a download is also the one that ends it. The second one of two quick clicks does not mean the opposite.
    fn quick(&mut self, id: &str) -> bool {
        let quick = self.just.0 == id && self.just.1.elapsed() < Duration::from_millis(600);
        if !quick {
            self.just = (id.into(), Instant::now());
        }
        quick
    }

    fn cancel(&mut self, id: &str) {
        if self.progress.remove(id).is_some() {
            self.stopped.insert(id.into());
            self.ask(Ask::Cancel { id: id.into() });
        }
    }

    fn remove(&mut self, id: &str, win: &mut dyn Win<Msg>) {
        let Some(card) = self.mine(id).filter(|_| id != DEFAULT).cloned() else { return };
        self.cancel(id);
        if self.open.as_ref().is_some_and(|o| o.card.item.id == id) {
            self.open = None;
        }
        let text = format!("Removed {}", card.name);
        self.gone = Some(card);
        self.do_it(Ask::Remove { id: id.into() });
        self.tell(text, Some(("Undo", Msg::Undo)), win);
    }

    fn hear(&mut self, tell: Tell, win: &mut dyn Win<Msg>) {
        match tell {
            Tell::State { view } => self.show(*view, win),
            Tell::Progress { id, .. } if self.stopped.contains(&id) => {}
            Tell::Progress { id, done, total } => {
                let part = (total > 0).then(|| (done as f32 / total as f32).min(1.0));
                self.progress.insert(id, (done, part));
                self.watch(win);
            }
            Tell::Answer { number, ok, text } => self.answer(number, ok, quiet(&text), win),
            Tell::Found { number, cards, problem, more } => self.found(number, cards, quiet(&problem), more, win),
            Tell::Show { page } => {
                win.front();
                let at = match page.as_str() {
                    "screens" => Some(At::Screens),
                    "live" => Some(At::Live),
                    "still" => Some(At::Still),
                    "settings" => Some(At::Settings),
                    topic => TOPICS.iter().position(|t| *t == topic).map(At::Topic),
                };
                if let Some(at) = at {
                    if self.trying().is_none() && !self.leaving() {
                        self.form = None;
                    }
                    self.go(at, win);
                }
            }
            Tell::Bye => win.close(),
        }
    }
}

impl kit::Page for Window {
    type Msg = Msg;

    fn update(&mut self, msg: Msg, win: &mut dyn Win<Msg>) {
        // Whatever a person does next, a menu is done. What comes by itself leaves it alone, and typing happens inside one.
        if !matches!(msg, Msg::Tell(_) | Msg::Type(_) | Msg::Rest(_) | Msg::Late(_) | Msg::Check | Msg::Due(_) | Msg::Fade(_) | Msg::More) {
            self.menu.clear();
        }
        match msg {
            Msg::Tell(tell) => self.hear(*tell, win),
            Msg::Gone => win.close(),
            Msg::Go(at) => self.go(at, win),
            Msg::Search => {
                self.menu = "Search".into(); // only a small window shows it
                self.open = None;
                win.focus("field");
            }
            Msg::Type(words) => {
                self.typed = self.next();
                let empty = words.trim().is_empty();
                self.words = words;
                if empty && self.at == At::Words {
                    self.go(self.before, win);
                } else if self.words.trim().chars().count() > 1 {
                    win.after(500, Msg::Rest(self.typed));
                }
            }
            Msg::Rest(letter) if letter == self.typed => self.find(win),
            Msg::Enter => self.find(win),
            Msg::Fresh => self.fresh(win),
            Msg::Again => {
                // Only what failed, so that a long list keeps its place.
                let good = self.found.iter().take_while(|round| round.iter().all(|p| p.problem.is_empty())).count();
                self.found.truncate(good);
                self.look(win);
            }
            Msg::More => self.more(win),
            Msg::Late(number) if self.asked.contains_key(&number) => {
                if let Some(p) = self.waits(number).and_then(|all| all.iter_mut().flatten().find(|p| p.number == number)) {
                    (p.cards, p.problem) = (Some(vec![]), "This takes too long. Check your connection, then try again".into());
                }
            }
            Msg::Mine(n) => self.mine = n,
            Msg::Sorts(n) => {
                let at = self.at;
                self.kept.insert((at, self.sorts), (self.search, std::mem::take(&mut self.found)));
                self.sorts = n;
                match self.kept.remove(&(at, n)) {
                    Some((search, found)) => (self.search, self.found) = (search, found),
                    None => {
                        self.search = self.next();
                        self.look(win);
                    }
                }
            }
            Msg::Tall(tall) => {
                self.tall = Some(tall);
                self.fresh(win);
            }
            Msg::Open(key) => self.open(&key, win),
            Msg::Step(by) => self.step(by, win),
            Msg::Back => {
                if let Some(o) = self.open.take() {
                    win.focus(&o.from);
                }
            }
            Msg::Menu(key) => self.menu = key,
            Msg::Use(id, screen) => self.use_it(&id, screen, win),
            Msg::Keep(id) => {
                if let Some(card) = self.card(&id).filter(|_| !self.busy(&id)).cloned() {
                    self.stopped.remove(&id);
                    self.progress.insert(id, (0, None));
                    self.watch(win);
                    self.ask(Ask::Keep { item: card.item });
                }
            }
            Msg::Cancel(id) if self.quick(&id) => {}
            Msg::Cancel(id) => self.cancel(&id),
            Msg::Check => self.check(win),
            Msg::Remove(id) => self.remove(&id, win),
            Msg::Delete => {
                let key = win.focused();
                let id = key.strip_prefix("mine:").unwrap_or_default();
                // The keyboard goes to the next one, or to the one before when it was the last.
                let all: Vec<&str> = self.library().map(|c| c.item.id.as_str()).collect();
                let at = all.iter().position(|i| *i == id);
                let next = at.and_then(|n| all.get(n + 1).or(all.get(n.wrapping_sub(1)))).map(|i| format!("mine:{i}"));
                if id != DEFAULT {
                    next.inspect(|key| win.focus(key));
                }
                self.remove(id, win);
            }
            Msg::Undo => {
                self.message = None;
                self.ask(Ask::Undo);
            }
            Msg::Ask(ask) => self.do_it(ask),
            Msg::Later(widgets) => {
                self.view.widgets = widgets.clone();
                self.later = Some(widgets);
                self.typed = self.next();
                win.after(250, Msg::Due(self.typed));
            }
            Msg::Due(number) if number == self.typed => {
                if let Some(widgets) = self.later.take() {
                    self.do_it(Ask::Widgets { widgets });
                }
            }
            Msg::Form(None) if self.leaving() => {}
            Msg::Form(form) => {
                if let (None, Some((number, _))) = (&form, self.trying()) {
                    self.asked.remove(&number);
                    // If there is an unwanted one already, this one has not even gone out.
                    if self.unwanted.is_none() {
                        self.unwanted = Some((number, self.view.sources.iter().map(|s| s.id.clone()).collect()));
                    }
                }
                if let (None, Some(Form::Source { id, .. })) = (&self.form, &form) {
                    win.focus(if id == "own" { "address" } else { "key" });
                }
                self.form = form;
            }
            Msg::Send => {
                if let Some(ask) = self.form.as_ref().and_then(Form::ask).filter(|_| self.trying().is_none() && !self.leaving()) {
                    if matches!(ask, Ask::RemoveSource { .. }) {
                        self.form = None;
                    }
                    if self.unwanted.is_some() && matches!(ask, Ask::AddSource { .. }) {
                        let number = self.next();
                        self.asked.insert(number, ask);
                    } else {
                        self.do_it(ask);
                    }
                }
            }
            Msg::Add => {
                let kinds: Vec<&str> = VIDEOS.into_iter().chain(["jpg", "jpeg", "png", "webp"]).collect();
                if let Some(file) = win.pick_file("Videos and pictures", &kinds) {
                    self.ask(Ask::Import { file });
                }
            }
            Msg::GoogleFile => {
                if let Some(file) = win.pick_file("Client file from Google Cloud", &["json"]) {
                    self.ask(Ask::GoogleClient { file });
                }
            }
            Msg::Fade(number) if self.message.as_ref().is_some_and(|m| m.number == number) => {
                if win.hovers("message") {
                    win.after(1000, Msg::Fade(number));
                } else {
                    self.message = None;
                }
            }
            Msg::Rest(_) | Msg::Late(_) | Msg::Due(_) | Msg::Fade(_) => {}
        }
    }

    fn view(&self, width: f32, height: f32) -> Scene<Msg> {
        let slim = width < 900.0;
        let room = width - if slim { SLIM } else { SIDE } - 56.0;
        let (page, end) = match self.at {
            _ if !self.ready => (space(), None),
            At::Screens => (screens::page(self, room, height), None),
            At::Settings => (settings::page(self), None),
            _ => (browse::page(self, room), Some(Msg::More)),
        };
        let place = format!("{:?} {}", self.at, self.search);
        let page = column([row([]).height(TOP), scroll(page.pad_each(28.0, 0.0, 28.0, 28.0), end).key(place)]).wide();
        let body = row([side::list(self, slim), page]).across(Align::Spread).fill(Fill::Page);

        let mut layers = vec![];
        if let Some(o) = &self.open {
            layers.push(open::layer(self, o, width, height));
        }
        layers.extend(self.menu(slim));
        layers.extend(self.form.as_ref().map(|f| settings::question(self, f)));
        // The opened picture has its own place for it, above the panel.
        if let Some(m) = self.message.as_ref().filter(|_| self.open.is_none()) {
            layers.push(Layer { key: "message".into(), node: message(m), place: Place::Bottom, from: String::new(), close: None, modal: false });
        }
        Scene { body, layers, keys: self.keys() }
    }
}

impl Window {
    fn keys(&self) -> Vec<(Key, Msg)> {
        if self.form.is_some() {
            return vec![];
        }
        let mut keys = vec![(Key::Ctrl('f'), Msg::Search), (Key::Ctrl(','), Msg::Go(At::Settings)), (Key::F(5), Msg::Fresh), (Key::Ctrl('z'), Msg::Undo)];
        match &self.open {
            Some(o) => keys.extend([(Key::Left, Msg::Step(-1)), (Key::Right, Msg::Step(1)), (Key::Delete, Msg::Remove(o.card.item.id.clone()))]),
            None => keys.push((Key::Delete, Msg::Delete)),
        }
        keys
    }

    fn menu(&self, slim: bool) -> Option<Layer<Msg>> {
        let node = match self.menu.as_str() {
            "" => return None,
            "Topics" if slim => side::topics(self),
            "Search" if slim => side::finder(self),
            "Topics" | "Search" => return None, // a large window shows both
            "more" => card::menu(self, self.card(&self.open.as_ref()?.card.item.id)?, true)?,
            key => card::menu(self, self.behind(key)?, false)?,
        };
        let node = node.pad(6.0).fill(Fill::Raised).radius(10.0).line().shadow();
        Some(Layer { key: "menu".into(), node, place: Place::Under(self.menu.clone()), from: String::new(), close: Some(Msg::Menu(String::new())), modal: false })
    }
}

fn message(m: &Message) -> Node<Msg> {
    let press = m.press.iter().map(|(word, msg)| button(*word, How::Normal, msg.clone()).height(28.0));
    let right = if m.press.is_some() { 8.0 } else { 16.0 };
    row([text(&m.text).lines(3).max_width(480.0)].into_iter().chain(press)).gap(16.0).pad_each(16.0, 8.0, right, 8.0).min_height(44.0).fill(Fill::Raised).radius(12.0).line().shadow().key("message")
}

/// The title of a page and what belongs to all of it.
fn head(title: &str, controls: impl IntoIterator<Item = Node<Msg>>) -> Node<Msg> {
    row([text(title).style(Style::Large).wide()].into_iter().chain(controls)).gap(8.0).min_height(40.0)
}

fn hair() -> Node<Msg> {
    row([]).fill(Fill::Veil)
}

/// How wide a card is at least. A wide window gets larger cards, not only more of them. The smallest one still has three beside each other.
fn least(width: f32) -> f32 {
    match width {
        1400.0.. => 280.0,
        800.0.. => 236.0,
        _ => 216.0,
    }
}

/// The window writes no full stop after the last sentence, the background does.
fn quiet(text: &str) -> String {
    text.trim_end_matches(['.', ' ']).into()
}

/// A page with nothing on it says why, and what helps. The first sentence is the headline.
fn nothing(words: &str, press: Option<Node<Msg>>) -> Node<Msg> {
    let (first, rest) = words.split_once(". ").unwrap_or((words, ""));
    let mut kids = vec![text(first).style(Style::Title).lines(2).centred()];
    if !rest.is_empty() {
        kids.push(text(rest).ink(Ink::Second).lines(3).centred());
    }
    kids.extend(press.map(|p| row([p]).pad_each(0.0, 12.0, 0.0, 0.0)));
    column([column(kids).gap(8.0).across(Align::Centre).max_width(440.0)]).along(Align::Centre).across(Align::Centre).high()
}

/// The engine's film as the kit wants it.
struct Moving(drift_engine::Film);

impl Film for Moving {
    fn frame(&mut self, device: &windows::Win32::Graphics::Direct3D11::ID3D11Device) -> Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D> {
        self.0.frame(device)
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.0.size()
    }
    fn play(&mut self, on: bool) {
        self.0.play(on)
    }
}

/// Opens the window and stays until it is closed.
pub fn open(line: Line) -> i32 {
    let Line { ask, hear } = line;
    let mut window = Window::new(ask);
    window.ask(Ask::View);
    let options = Options {
        title: "Drift".into(),
        size: (1200.0, 800.0),
        min: (820.0, 560.0),
        icon: 1,
        remember: drift_common::data_dir().map(|dir| dir.join("window.json")),
        taskbar: true,
        film: Some(|file, longest| Ok(Box::new(Moving(drift_engine::Film::open(file, longest)?)))),
        fetch: Some(thumbs::fetch),
    };
    let start = move |win: &mut dyn Win<Msg>| {
        // The state is only a moment away. Waiting for it is better than a first look at an empty window.
        if let Ok(tell) = hear.recv_timeout(Duration::from_millis(400)) {
            window.hear(tell, win);
        }
        let to = win.sender();
        std::thread::spawn(move || {
            hear.iter().for_each(|tell| to.send(Msg::Tell(Box::new(tell))));
            to.send(Msg::Gone);
        });
        window
    };
    kit::run(options, start).is_err() as i32
}
