//! A person in front of the window, with an invented background: they click what they see, and the background answers late, twice or not at all.
use super::*;
use crate::{
    app::lock::REFUSED,
    store::{now, Played},
    talk::{LockScreen, Monitor, Place as Source},
};
use kit::Page;
use std::{path::PathBuf, sync::mpsc};

/// What the window wants from Windows.
#[derive(Default)]
struct Hand {
    after: Vec<Msg>,
    said: Vec<String>,
    focus: String,
    file: Option<PathBuf>,
    /// Where the keyboard is, and what the mouse is over.
    at: String,
    over: String,
    closed: bool,
}

impl Win<Msg> for Hand {
    fn sender(&self) -> Sender<Msg> {
        Sender(std::sync::Arc::new(|_| {}))
    }
    fn after(&mut self, _: u32, msg: Msg) {
        self.after.push(msg);
    }
    fn focus(&mut self, key: &str) {
        self.focus = key.into();
    }
    fn reveal(&mut self, _: &str) {}
    fn focused(&self) -> String {
        self.at.clone()
    }
    fn hovers(&self, key: &str) -> bool {
        self.over == key
    }
    fn pick_file(&mut self, _: &str, _: &[&str]) -> Option<PathBuf> {
        self.file.clone()
    }
    fn say(&mut self, text: &str) {
        self.said.push(text.into());
    }
    fn front(&mut self) {}
    fn close(&mut self) {
        self.closed = true;
    }
}

struct Desk {
    w: Window,
    asked: mpsc::Receiver<Question>,
    hand: Hand,
}

impl Desk {
    fn new(view: View) -> Desk {
        let (ask, asked) = mpsc::channel();
        let mut desk = Desk { w: Window::new(Box::new(move |q| ask.send(q).unwrap())), asked, hand: Hand::default() };
        desk.state(view);
        desk
    }
    fn say(&mut self, msg: Msg) {
        self.w.update(msg, &mut self.hand);
        self.w.view(1200.0, 800.0);
        self.w.view(820.0, 560.0);
    }
    fn tell(&mut self, tell: Tell) {
        self.say(Msg::Tell(Box::new(tell)));
    }
    fn state(&mut self, view: View) {
        self.tell(Tell::State { view: Box::new(view) });
    }
    fn answer(&mut self, number: u64, ok: bool, text: &str) {
        self.tell(Tell::Answer { number, ok, text: text.into() });
    }
    fn found(&mut self, number: u64, cards: Vec<Card>, more: bool) {
        self.tell(Tell::Found { number, cards, problem: String::new(), more });
    }
    /// The questions since the last look.
    fn asks(&mut self) -> Vec<Question> {
        self.asked.try_iter().collect()
    }
    /// The only one.
    fn one(&mut self) -> Question {
        let mut all = self.asks();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }
    /// Clicks the button with these words, or what has this name or key. It must be on top and work.
    fn click(&mut self, name: &str) {
        let msg = self.see(name, |n| n.press.clone().filter(|_| !n.disabled)).unwrap_or_else(|| panic!("nothing to click with the name {name}"));
        self.say(msg);
    }
    fn there(&self, name: &str) -> bool {
        self.see(name, |_| Some(())).is_some()
    }
    fn see<T>(&self, name: &str, get: impl Fn(&Node<Msg>) -> Option<T>) -> Option<T> {
        fn walk<T>(node: &Node<Msg>, name: &str, get: &dyn Fn(&Node<Msg>) -> Option<T>) -> Option<T> {
            let words = match &node.kind {
                Kind::Button { text, .. } | Kind::Text { text, .. } => text,
                _ => "",
            };
            let me = [node.key.as_str(), &node.name, words].contains(&name);
            me.then(|| get(node)).flatten().or_else(|| node.kids.iter().find_map(|k| walk(k, name, get)))
        }
        let scene = self.w.view(1200.0, 800.0);
        for layer in scene.layers.iter().rev() {
            let hit = walk(&layer.node, name, &get);
            if hit.is_some() || layer.modal {
                return hit;
            }
        }
        walk(&scene.body, name, &get)
    }
    /// Presses a key that works everywhere.
    fn key(&mut self, key: Key) {
        let msg = self.w.view(1200.0, 800.0).keys.into_iter().find(|k| k.0 == key).map(|k| k.1);
        self.say(msg.unwrap_or_else(|| panic!("{key:?} does nothing here")));
    }
    /// A second goes by.
    fn later(&mut self) {
        self.w.just.1 -= Duration::from_secs(1);
    }
    fn mine(&self) -> Vec<&str> {
        self.w.library().map(|c| c.item.id.as_str()).collect()
    }
    fn results(&self) -> Vec<&str> {
        self.w.results().into_iter().map(|c| c.map_or("empty", |c| c.item.id.as_str())).collect()
    }
}

fn wall(id: &str, live: bool, updated: u64) -> Card {
    let item = Item { id: id.into(), ext: if live { "mp4" } else { "jpg" }.into(), width: 3840, height: 2160, url: "https://example.com/a".into(), updated, ..Item::default() };
    Card { item, name: format!("Name of {id}"), ..Card::default() }
}

fn own(id: &str, live: bool, updated: u64) -> Card {
    Card { file: Some(PathBuf::from("a")), ..wall(id, live, updated) }
}

fn screen(key: &str, at: [i32; 4], shows: &str) -> Monitor {
    Monitor { key: key.into(), name: format!("Screen {key}"), at, shows: shows.into(), playing: true }
}

/// Two screens, three wallpapers. The first two are in use.
fn home() -> View {
    View {
        cards: vec![own("commons-1", true, 1), own("commons-2", false, 2), own("commons-3", true, 3)],
        history: vec![Played { id: "commons-1".into(), at: 30 }, Played { id: "commons-2".into(), at: 20 }],
        screens: vec![screen("A", [0, 0, 2560, 1440], "commons-1"), screen("B", [2560, -304, 1080, 1920], "commons-2")],
        sources: vec![Source { id: "own-1".into(), name: "example.com".into() }],
        ..View::default()
    }
}

#[test]
fn a_switch_moves_at_once_and_goes_back_only_when_it_did_not_work() {
    let mut d = Desk::new(home());
    d.click("Settings");
    let flip = |d: &mut Desk| d.see("Start with Windows", |n| if let Kind::Switch { change, on } = &n.kind { Some(change(!on)) } else { None }).unwrap();
    let msg = flip(&mut d);
    d.say(msg);
    let q = d.one();
    assert_eq!(q.ask, Ask::Autostart { on: true });
    assert!(d.w.view.autostart);
    d.state(home()); // sent before the background read the question
    assert!(d.w.view.autostart, "it must not jump back while the answer is on its way");
    d.answer(q.number, false, "Windows did not allow it");
    assert!(d.there("Windows did not allow it"));
    assert_eq!(d.one().ask, Ask::View);
    d.state(home());
    assert!(!d.w.view.autostart);
}

#[test]
fn the_wallpaper_in_use_can_be_removed_and_comes_back_to_its_place() {
    let mut d = Desk::new(home());
    assert_eq!(d.mine(), ["commons-1", "commons-2", "commons-3", DEFAULT], "last used first, then the newest");
    d.hand.at = "mine:commons-1".into();
    d.key(Key::Delete);
    assert_eq!(d.one().ask, Ask::Remove { id: "commons-1".into() });
    assert_eq!(d.mine(), ["commons-2", "commons-3", DEFAULT]);
    assert_eq!(d.hand.focus, "mine:commons-2");
    assert!(d.there("Removed Name of commons-1"));
    assert!(d.w.card("commons-1").is_some(), "the screen shows it until the background has changed it");
    let mut without = home();
    without.cards.remove(0);
    without.screens[0].shows = "commons-2".into();
    d.state(without);
    d.click("Undo");
    assert_eq!(d.one().ask, Ask::Undo);
    assert!(!d.there("Undo"));
    // The answers come in the order of the questions.
    d.answer(1, true, "");
    d.state(home());
    assert_eq!(d.mine(), ["commons-1", "commons-2", "commons-3", DEFAULT]);
    d.key(Key::Ctrl('z'));
    assert_eq!(d.one().ask, Ask::Undo, "the background keeps a removed one longer than the message is seen");
}

#[test]
fn the_included_wallpaper_cannot_be_removed() {
    let mut d = Desk::new(View { screens: vec![screen("A", [0, 0, 1920, 1080], DEFAULT)], ..View::default() });
    d.hand.at = format!("mine:{DEFAULT}");
    d.key(Key::Delete);
    assert!(d.asks().is_empty() && d.mine() == [DEFAULT]);
    assert!(!d.there("More"), "there is nothing to do with it when it is on every screen");
    d.say(Msg::Menu(format!("mine:{DEFAULT}")));
    assert!(d.w.view(1200.0, 800.0).layers.is_empty());
}

#[test]
fn answers_that_come_twice_or_too_late_change_nothing() {
    let mut d = Desk::new(home());
    d.click("Live");
    let q = d.one();
    assert!(d.results().iter().all(|r| *r == "empty") && !d.results().is_empty());
    d.found(q.number, vec![wall("commons-7", true, 0), wall("commons-7", true, 0), wall("commons-8", true, 0)], true);
    d.found(q.number, vec![wall("commons-9", true, 0)], true);
    d.found(999, vec![wall("commons-9", true, 0)], true);
    d.answer(q.number, false, "Too late");
    d.answer(999, false, "Of nobody");
    assert_eq!(d.results(), ["commons-7", "commons-8"]);
    assert!(d.w.message.is_none() && d.asks().is_empty());
}

#[test]
fn a_search_that_takes_too_long_says_so_and_a_late_answer_still_helps() {
    let mut d = Desk::new(home());
    d.click("Live");
    let q = d.one();
    let late = d.hand.after.pop().unwrap();
    d.say(late);
    assert!(d.there("This takes too long"));
    d.found(q.number, vec![wall("commons-7", true, 0)], false);
    assert_eq!(d.results(), ["commons-7"]);
    assert!(!d.there("Try again"));
}

#[test]
fn a_new_search_replaces_the_old_one() {
    let mut d = Desk::new(home());
    d.say(Msg::Type("se".into()));
    d.say(Msg::Type("sea".into()));
    let rests: Vec<Msg> = d.hand.after.drain(..).collect();
    d.say(rests[0].clone());
    assert!(d.asks().is_empty(), "somebody still types");
    d.say(rests[1].clone());
    let old = d.asks();
    assert_eq!(old.len(), 2, "live and still");
    d.say(Msg::Enter);
    assert!(d.asks().is_empty(), "the same words are not searched twice");
    d.say(Msg::Type("stars".into()));
    assert!(d.there("“sea”"), "the title belongs to the results, not to the field");
    d.say(Msg::Enter);
    let new = d.asks();
    d.found(old[0].number, vec![wall("commons-7", true, 0)], true);
    d.found(new[0].number, vec![wall("commons-8", true, 0)], false);
    d.found(new[1].number, vec![], false);
    assert_eq!(d.results(), ["commons-8"]);
    d.say(Msg::Sorts(1));
    let live = d.one();
    d.found(live.number, vec![wall("commons-9", true, 0)], false);
    d.say(Msg::Type("moon".into()));
    d.say(Msg::Enter);
    assert_eq!(d.asks().len(), 1, "only live ones");
    d.say(Msg::Sorts(0));
    assert_eq!(d.asks().len(), 2, "All has nothing for the new words yet");
    d.say(Msg::Type(String::new()));
    assert_eq!(d.w.at, At::Screens, "an empty field goes back");
}

#[test]
fn nothing_found_and_no_connection_say_what_helps() {
    let mut d = Desk::new(View { sources: vec![], ..home() });
    d.say(Msg::Type("qwertz".into()));
    d.say(Msg::Enter);
    d.asks().into_iter().for_each(|q| d.found(q.number, vec![], false));
    assert!(d.there("Nothing found for “qwertz”") && d.there("Add a key"));
    d.say(Msg::Type("sea".into()));
    d.say(Msg::Enter);
    d.asks().into_iter().for_each(|q| d.answer(q.number, false, "No connection. Your own wallpapers still work."));
    assert!(d.there("No connection") && d.there("Your own wallpapers still work"));
    d.click("Try again");
    assert_eq!(d.asks().len(), 2);
}

#[test]
fn five_hundred_results_come_page_by_page_and_a_failed_page_keeps_the_others() {
    let mut d = Desk::new(home());
    d.click("Live");
    for page in 0..10 {
        let q = d.one();
        assert!(matches!(&q.ask, Ask::Search { page: n, .. } if *n == page + 1), "{q:?}");
        d.say(Msg::More); // said again while the answer is on its way
        assert!(d.asks().is_empty());
        // Each page repeats one from the page before.
        d.found(q.number, (0..51).map(|n| wall(&format!("commons-{}", 100 + page * 50 + n), true, 0)).collect(), true);
        d.say(Msg::More);
    }
    assert_eq!(d.results().iter().filter(|r| **r != "empty").count(), 501);
    let q = d.one();
    d.answer(q.number, false, "Wikimedia Commons did not answer");
    assert_eq!(d.results().len(), 501);
    d.click("Try again");
    assert!(matches!(d.one(), Question { ask: Ask::Search { page: 11, .. }, .. }));
    // A source that only repeats itself is at its end.
    let q = d.w.found.last().unwrap()[0].number;
    d.found(q, vec![wall("commons-100", true, 0)], true);
    d.say(Msg::More);
    assert!(d.asks().is_empty());
}

#[test]
fn a_download_shows_how_far_it_is_and_can_be_ended() {
    let mut d = Desk::new(home());
    d.click("Live");
    let q = d.one();
    d.found(q.number, vec![wall("commons-7", true, 0)], false);
    d.click("found:commons-7 B");
    let q = d.one();
    assert!(matches!(&q.ask, Ask::Use { item, screen: Some(key) } if item.id == "commons-7" && key == "B"));
    assert_eq!(d.w.view.screens[1].shows, "commons-2", "not before it is here");
    d.click("Cancel");
    assert!(d.asks().is_empty() && d.w.busy("commons-7"), "the second one of two quick clicks does not end what the first one began");
    d.tell(Tell::Progress { id: "commons-7".into(), done: 43, total: 100 });
    assert_eq!(d.w.progress["commons-7"].1, Some(0.43));
    d.later();
    d.click("Cancel");
    assert_eq!(d.one().ask, Ask::Cancel { id: "commons-7".into() });
    d.click("found:commons-7 B");
    assert!(d.asks().is_empty(), "and does not begin it again");
    d.tell(Tell::Progress { id: "commons-7".into(), done: 50, total: 100 });
    d.answer(q.number, false, "Cancelled");
    assert!(d.w.progress.is_empty() && d.w.message.is_none(), "the person knows that they ended it");
    // And once more, until it is there.
    d.later();
    d.click("found:commons-7 B");
    let q = d.one();
    let mut then = home();
    then.cards.push(own("commons-7", true, 9));
    d.state(then);
    assert!(d.w.progress.is_empty());
    assert_eq!(d.w.view.screens[1].shows, "commons-7");
    d.answer(q.number, true, "On screen B");
    assert!(d.w.asked.keys().all(|n| *n != q.number));
}

#[test]
fn a_download_of_another_window_ends_when_nothing_comes_any_more() {
    let mut d = Desk::new(home());
    d.tell(Tell::Progress { id: "commons-3".into(), done: 1, total: 10 });
    d.say(Msg::Check);
    d.tell(Tell::Progress { id: "commons-3".into(), done: 5, total: 10 });
    for _ in 0..3 {
        d.say(Msg::Check);
        assert!(d.w.busy("commons-3"), "it moved a moment ago");
    }
    d.say(Msg::Check);
    assert!(!d.w.busy("commons-3"));
}

#[test]
fn a_download_that_stands_still_says_whom_it_waits_for() {
    let mut d = Desk::new(home());
    d.click("Live");
    let q = d.one();
    d.found(q.number, vec![wall("commons-7", true, 0)], false);
    d.say(Msg::Open("found:commons-7".into()));
    d.click("all");
    d.hand.after.retain(|m| matches!(m, Msg::Check));
    assert_eq!(d.hand.after.len(), 1);
    d.tell(Tell::Progress { id: "commons-7".into(), done: 40, total: 100 });
    d.say(Msg::Check);
    assert!(d.there("Downloading, 40%"));
    d.say(Msg::Check);
    assert!(d.there("Waiting for Wikimedia Commons, 40%"));
    d.tell(Tell::Progress { id: "commons-7".into(), done: 41, total: 100 });
    assert!(d.there("Downloading, 41%"));
    for _ in 0..9 {
        d.say(Msg::Check);
    }
    assert!(d.w.busy("commons-7"), "the background says when it gives up, not the window");
    for done in 50..53 {
        d.tell(Tell::Progress { id: "commons-7".into(), done, total: 0 });
        d.say(Msg::Check);
    }
    assert!(d.there("Downloading"), "it moves, though its source does not say how large it is");
    assert_eq!(d.hand.after.len(), 15, "one look after the other, never two at the same time");
}

#[test]
fn a_screen_can_go_away_while_its_picture_is_open() {
    let mut d = Desk::new(home());
    d.click("screen:B");
    assert!(d.there("Name of commons-2") && d.there("Show on Screen A"));
    d.state(View { screens: vec![screen("A", [0, 0, 2560, 1440], "commons-1")], ..home() });
    assert!(d.there("Name of commons-2") && !d.there("Screen B"));
    d.click("Use");
    assert!(matches!(d.one().ask, Ask::Use { screen: None, .. }));
    d.click("Back");
    assert!(d.w.open.is_none());
}

#[test]
fn any_number_of_screens_in_any_place_has_room() {
    let odd = [screen("A", [0, 0, 2560, 1440], ""), screen("B", [-1080, -700, 1080, 1920], ""), screen("C", [900, -1080, 1920, 1080], ""), screen("D", [500, 1440, 800, 480], "")];
    for n in 0..=4 {
        let screens: Vec<Monitor> = odd[..n].to_vec();
        for room in [(900.0, 300.0), (112.0, 52.0), (300.0, 96.0), (60.0, 20.0)] {
            let map = map::arrange(&screens, room, f32::INFINITY, 10.0);
            assert!(map.width <= room.0 + 0.01 && map.at.len() == n);
            for (i, a) in map.at.iter().enumerate() {
                assert!(a[0] >= -0.01 && a[1] >= -0.01 && a[2] <= map.width + 0.01 && a[3] <= map.height + 0.01, "{a:?} is outside");
                assert!(a[2] > a[0] && a[3] > a[1]);
                for b in &map.at[i + 1..] {
                    let apart = a[2] <= b[0] + 0.01 || b[2] <= a[0] + 0.01 || a[3] <= b[1] + 0.01 || b[3] <= a[1] + 0.01;
                    assert!(apart, "{a:?} lies on {b:?}");
                }
            }
        }
        let mut d = Desk::new(View { screens, ..home() });
        d.click("mine:commons-3");
        d.click(if n > 1 { "All screens" } else { "Use" });
        assert!(matches!(d.one().ask, Ask::Use { screen: None, .. }), "{n} screens");
        assert!(d.w.view.screens.iter().all(|s| s.shows == "commons-3"), "its file is here, so it is shown at once");
    }
}

#[test]
fn every_screen_can_be_chosen_on_a_narrow_card() {
    let mut view = home();
    view.screens = vec![screen("A", [0, 0, 2560, 1440], ""), screen("B", [2560, -304, 1080, 1920], ""), screen("C", [-1920, 700, 1920, 1080], ""), screen("D", [0, -1080, 1920, 1080], "")];
    let d = Desk::new(view);
    let card = card::card(&d.w, &wall("commons-9", true, 0), "found", true, false);
    fn map(n: &Node<Msg>) -> Option<&Node<Msg>> {
        if n.kids.iter().any(|k| k.key == "found:commons-9 D") { Some(n) } else { n.kids.iter().find_map(map) }
    }
    let kit::Len::Fix(wide) = map(&card).unwrap().lay.width else { panic!() };
    assert!(wide + 16.0 + 32.0 + 16.0 <= 160.0, "beside the menu button on the narrowest card: {wide}");
}

#[test]
fn nothing_moves_away_under_the_mouse_when_a_wallpaper_is_used() {
    let mut d = Desk::new(home());
    let before: Vec<String> = d.mine().iter().map(|s| s.to_string()).collect();
    d.click("mine:commons-3 A");
    let q = d.one();
    let mut then = home();
    then.history.insert(0, Played { id: "commons-3".into(), at: 40 });
    then.screens[0].shows = "commons-3".into();
    then.cards.insert(0, own("commons-4", true, 4));
    d.state(then);
    d.answer(q.number, true, "");
    assert_eq!(d.mine()[0], "commons-4", "a new one is in front");
    assert_eq!(d.mine()[1..], before[..]);
    d.click("Still");
    d.click("My screens");
    assert_eq!(d.mine()[0], "commons-3", "the order is new when the page is opened again");
}

#[test]
fn a_page_that_was_open_before_is_there_at_once() {
    let mut d = Desk::new(home());
    d.click("Live");
    let live = d.one();
    d.click("Still"); // before the answer for Live is here
    let still = d.one();
    d.found(live.number, vec![wall("commons-7", true, 0)], false);
    d.found(still.number, vec![wall("commons-8", false, 0)], false);
    assert_eq!(d.results(), ["commons-8"]);
    d.click("Live");
    assert_eq!(d.results(), ["commons-7"]);
    assert!(d.asks().is_empty());
    d.key(Key::F(5));
    assert_eq!(d.asks().len(), 1);
    d.state(View { sources: vec![], ..home() });
    assert_eq!(d.asks().len(), 1, "other places to search have other results");
}

#[test]
fn a_page_that_was_left_without_an_answer_does_not_stay_empty() {
    let mut d = Desk::new(home());
    d.click("Live");
    let live = d.one();
    let late = d.hand.after.pop().unwrap();
    d.click("Still");
    d.say(late); // while another page is open
    d.click("Live");
    assert!(d.there("This takes too long"));
    d.found(live.number, vec![], false);
    d.asks();
    d.click("Still");
    d.click("Live");
    assert_eq!(d.asks().len(), 1, "it had nothing, so it is asked again");
}

#[test]
fn upright_screens_get_upright_pictures() {
    let mut d = Desk::new(home());
    let tall = |q: &Question| matches!(q.ask, Ask::Search { tall: true, .. });
    d.click("Live");
    assert!(!tall(&d.one()), "the main screen is wide");
    let msg = d.see("shape", |n| if let Kind::Choice { change, .. } = &n.kind { Some(change(1)) } else { None }).unwrap();
    d.say(msg);
    assert!(tall(&d.one()));
    d.state(View { screens: vec![screen("A", [0, 0, 2560, 1440], "commons-1")], ..home() });
    assert!(!tall(&d.one()), "without the upright screen nobody needs them");
    assert!(!d.there("shape"));
    let mut d = Desk::new(View { screens: vec![screen("A", [0, 0, 1080, 1920], "")], ..home() });
    d.click("Live");
    assert!(tall(&d.one()));
}

#[test]
fn the_arrow_keys_go_through_the_pictures_and_stop_at_the_ends() {
    let mut d = Desk::new(home());
    d.click("mine:commons-1");
    assert!(!d.there("Previous wallpaper"));
    d.key(Key::Left);
    d.key(Key::Right);
    assert_eq!(d.w.open.as_ref().unwrap().card.item.id, "commons-2");
    d.click("Next wallpaper");
    d.key(Key::Right);
    d.key(Key::Right);
    assert_eq!(d.w.open.as_ref().unwrap().card.item.id, DEFAULT);
    d.key(Key::Left);
    d.key(Key::Delete);
    assert_eq!(d.one().ask, Ask::Remove { id: "commons-3".into() });
    assert!(d.w.open.is_none() && d.there("Undo"));
    d.click("mine:commons-2");
    d.click("Back");
    assert_eq!(d.hand.focus, "mine:commons-2", "the keyboard is where it was");
}

#[test]
fn a_key_is_tried_before_the_question_closes() {
    let mut d = Desk::new(home());
    d.click("Settings");
    d.click("Add a Pixabay key");
    assert_eq!(d.hand.focus, "key");
    assert!(d.w.view(1200.0, 800.0).keys.is_empty(), "the page behind it does not hear the keyboard");
    d.say(Msg::Send);
    assert!(d.asks().is_empty(), "there is no key yet");
    let msg = d.see("key", |n| if let Kind::Field { change, secret: true, .. } = &n.kind { Some(change(" abc ".into())) } else { None }).unwrap();
    d.say(msg);
    d.click("send");
    let q = d.one();
    assert_eq!(q.ask, Ask::AddSource { id: "pixabay".into(), address: String::new(), key: "abc".into() });
    d.say(Msg::Send);
    assert!(d.asks().is_empty(), "once is enough");
    d.answer(q.number, false, "Pixabay does not know this key");
    assert!(d.there("Pixabay does not know this key") && d.there("cancel"));
    d.click("send");
    let q = d.one();
    d.answer(q.number, true, "");
    assert!(!d.there("cancel"));
}

#[test]
fn a_place_to_search_that_was_cancelled_does_not_stay() {
    let mut d = Desk::new(home());
    d.click("Settings");
    let with = |key: &str| Msg::Form(Some(Form::Source { id: "pixabay".into(), address: String::new(), key: key.into(), problem: String::new() }));
    let add = |key: &str| Ask::AddSource { id: "pixabay".into(), address: String::new(), key: key.into() };
    d.say(with("slow"));
    d.click("send");
    let first = d.one();
    d.tell(Tell::Show { page: "live".into() });
    assert!(d.there("Checking"), "the menu of the icon does not take the question away");
    d.asks();
    d.click("cancel");
    assert!(!d.there("cancel"), "it closes at once");
    d.say(with("never sent"));
    d.click("send");
    d.click("cancel");
    d.say(with("good"));
    d.click("send");
    assert!(d.there("Checking") && d.asks().is_empty(), "it waits, or the answer to the first one would replace it");
    let pixabay = Source { id: "pixabay".into(), name: "Pixabay".into() };
    let both = View { sources: [home().sources, vec![pixabay]].concat(), ..home() };
    d.state(both.clone());
    d.answer(first.number, true, "Pixabay works");
    let asks: Vec<Question> = d.asks().into_iter().filter(|q| !matches!(q.ask, Ask::Search { .. })).collect();
    assert_eq!(asks.iter().map(|q| q.ask.clone()).collect::<Vec<_>>(), [Ask::RemoveSource { id: "pixabay".into() }, add("good")]);
    assert!(d.w.message.is_none() && d.there("Checking"));
    d.answer(asks[0].number, true, "Website removed");
    d.state(both);
    d.answer(asks[1].number, true, "Pixabay works");
    assert!(!d.there("cancel") && d.there("Pixabay works") && d.w.view.sources.len() == 2);
}

#[test]
fn nothing_stops_drift_while_it_undoes_its_changes() {
    let mut d = Desk::new(home());
    d.say(Msg::Form(Some(Form::Leave { keys: false, library: false })));
    d.click("send");
    d.say(Msg::Form(None));
    assert!(d.see("cancel", |n| n.disabled.then_some(())).is_some(), "it looks as if it can't be cancelled, because it can't");
}

#[test]
fn a_place_to_search_goes_away_only_after_a_question() {
    let mut d = Desk::new(View { sources: vec![Source { id: "pixabay".into(), name: "Pixabay".into() }], ..home() });
    d.click("Settings");
    let id = d.w.view.sources[0].id.clone();
    d.click(&format!("remove {id}"));
    d.click("cancel");
    assert!(d.asks().is_empty() && d.w.view.sources[0].id == id);
    d.click(&format!("remove {id}"));
    d.click("send");
    assert_eq!(d.one().ask, Ask::RemoveSource { id: id.clone() });
    assert!(!d.there("cancel") && !d.there(&format!("remove {id}")) && d.there(&format!("add {id}")), "its key can be added again");
}

#[test]
fn settings_change_one_thing_and_leave_the_rest() {
    let mut d = Desk::new(home());
    d.click("Settings");
    let old = d.w.view.widgets.clone();
    let msg = d.see("Clock corner", |n| if let Kind::Select { change, .. } = &n.kind { Some(change(2)) } else { None }).unwrap();
    d.say(msg);
    let Ask::Widgets { widgets } = d.one().ask else { panic!() };
    assert_eq!(widgets.list[0].place, "bottom-left");
    assert_eq!((&widgets.list[1..], widgets.list[0].size), (&old.list[1..], old.list[0].size));
    for part in [0.2, 0.5, 1.0] {
        let msg = d.see("opacity", |n| if let Kind::Slider { change, .. } = &n.kind { Some(change(part)) } else { None }).unwrap();
        d.say(msg);
    }
    assert!(d.asks().is_empty(), "the slider still moves");
    d.state(home());
    assert!(d.w.view.widgets.list.iter().all(|w| w.opacity == 100), "an old state does not pull it back");
    d.hand.after.drain(..).collect::<Vec<_>>().into_iter().for_each(|m| d.say(m));
    let Ask::Widgets { widgets } = d.one().ask else { panic!() };
    assert!(widgets.list.iter().all(|w| w.opacity == 100) && widgets.list[0].place == "bottom-left");
}

#[test]
fn a_file_of_ones_own_is_opened_when_it_is_there() {
    let mut d = Desk::new(home());
    d.click("Add your own");
    assert!(d.asks().is_empty(), "nothing was chosen");
    d.hand.file = Some("C:/a.mp4".into());
    d.click("add");
    let q = d.one();
    assert!(d.there("Adding"));
    let mut then = home();
    then.cards.extend([own("file-old", true, 5), own("file-new", true, now())]);
    d.state(then);
    d.answer(q.number, true, "");
    assert_eq!(d.w.open.as_ref().unwrap().card.item.id, "file-new");
}

#[test]
fn the_message_stays_while_the_mouse_is_over_it() {
    let mut d = Desk::new(home());
    d.say(Msg::Remove("commons-3".into()));
    let fade = d.hand.after.pop().unwrap();
    d.hand.over = "message".into();
    d.say(fade);
    assert!(d.there("Undo"));
    d.hand.over.clear();
    let fade = d.hand.after.pop().unwrap();
    d.say(Msg::Remove("commons-2".into()));
    d.say(fade);
    assert!(d.there("Removed Name of commons-2"), "a new message has its own time");
}

#[test]
fn the_background_can_show_a_page_and_close_the_window() {
    let mut d = Desk::new(home());
    d.click("mine:commons-1");
    for (page, at) in [("settings", At::Settings), ("", At::Settings), ("Ocean", At::Topic(2)), ("nonsense", At::Topic(2)), ("screens", At::Screens)] {
        d.tell(Tell::Show { page: page.into() });
        assert_eq!((d.w.at, d.w.open.is_none()), (at, true), "{page}");
    }
    d.tell(Tell::Bye);
    assert!(std::mem::take(&mut d.hand.closed));
    d.say(Msg::Gone);
    assert!(d.hand.closed);
}

#[test]
fn everything_that_can_be_pressed_has_a_name_and_a_key_of_its_own() {
    fn check(node: &Node<Msg>, keys: &mut HashSet<String>) {
        let words = matches!(&node.kind, Kind::Button { text, .. } if !text.is_empty());
        let control = matches!(node.kind, Kind::Switch { .. } | Kind::Slider { .. } | Kind::Select { .. } | Kind::Choice { .. } | Kind::Field { .. } | Kind::Bar(_));
        assert!(words || !node.name.is_empty() || node.press.is_none() && !control, "no name for {:?}", node.key);
        assert!(node.key.is_empty() || keys.insert(node.key.clone()), "two with the key {}", node.key);
        node.kids.iter().for_each(|k| check(k, keys));
    }
    let mut d = Desk::new(home());
    let live = |d: &mut Desk| {
        d.say(Msg::Go(At::Topic(0)));
        d.asks().into_iter().enumerate().for_each(|(n, q)| d.found(q.number, vec![wall(&format!("commons-{n}"), n == 0, 0)], true));
    };
    let steps: [&dyn Fn(&mut Desk); 8] = [
        &|_| {},
        &|d| d.say(Msg::Menu("mine:commons-3".into())),
        &live,
        &|d| d.say(Msg::Open("found:commons-0".into())),
        &|d| d.say(Msg::Menu("more".into())),
        &|d| d.say(Msg::Go(At::Settings)),
        &|d| d.say(Msg::Form(Some(Form::source("own")))),
        &|d| d.say(Msg::Form(Some(Form::Leave { keys: true, library: false }))),
    ];
    for step in steps {
        step(&mut d);
        for width in [1200.0, 820.0] {
            let scene = d.w.view(width, 700.0);
            check(&scene.body, &mut HashSet::new());
            scene.layers.iter().for_each(|l| check(&l.node, &mut HashSet::new()));
        }
    }
}

/// How the lock screen can be, and the pictures of it.
fn locks() -> Vec<(&'static str, LockScreen)> {
    let on = LockScreen { on: true, changed: true, old: true, ..Default::default() };
    vec![
        ("off", LockScreen::default()),
        ("spotlight", LockScreen { turns: true, ..Default::default() }),
        ("on", on.clone()),
        ("stays", LockScreen { on: false, ..on.clone() }),
        ("worst", LockScreen { turns: true, problem: REFUSED.into(), ..on }),
    ]
}

#[test]
fn the_lock_screen_says_what_it_does_and_what_went_wrong() {
    let all = locks();
    let of = |name: &str| {
        let mut d = Desk::new(View { lock: all.iter().find(|l| l.0 == name).unwrap().1.clone(), ..home() });
        d.click("Settings");
        d
    };
    let mut d = of("off");
    assert!(d.there("Use on lock screen") && !d.there("Put my old picture back") && !d.there("Open lock screen settings"));
    let msg = d.see("lock on", |n| if let Kind::Switch { change, on } = &n.kind { Some(change(!on)) } else { None }).unwrap();
    d.say(msg);
    let q = d.one();
    assert_eq!(q.ask, Ask::LockScreen { on: true });
    assert!(d.w.view.lock.on, "the switch moves at once");
    d.answer(q.number, false, REFUSED);
    assert!(d.there(REFUSED));

    let mut d = of("worst");
    d.click("Open lock screen settings");
    assert_eq!(d.one().ask, Ask::LockSettings);
    d.click("Put my old picture back");
    assert_eq!(d.one().ask, Ask::LockBack);
    assert!(d.there("Putting it back") && !d.there("Put my old picture back"));
}

/// Pictures to look at: set DRIFT_SHOTS to a folder.
#[test]
fn pictures_of_the_lock_screen_switch() {
    let Some(out) = std::env::var_os("DRIFT_SHOTS").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&out).unwrap();
    for (name, lock) in locks() {
        let mut d = Desk::new(View { lock, ..home() });
        d.click("Settings");
        for (width, height, scale, colours) in [(1200.0, 800.0, 1.0, kit::Colours::Dark), (1200.0, 800.0, 1.0, kit::Colours::Light), (820.0, 560.0, 1.5, kit::Colours::Dark), (820.0, 560.0, 1.5, kit::Colours::Contrast)] {
            kit::shoot(&d.w, &out.join(format!("{name}-{width}-{}-{colours:?}.png", (scale * 100.0) as u32)), width, height, scale, colours, None).unwrap();
        }
    }
}
