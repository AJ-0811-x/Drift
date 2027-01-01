//! Messages that wait in the programs the person chose. Windows hands over every notification: what comes from another program
//! is dropped at its sender, before its title is read. Nothing of it goes to the disk or leaves the computer.
use super::start_menu;
use crate::{
    draw::Picture,
    now::{Arrived, Waiting},
    window::Tell,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::Duration,
};
use windows::{
    core::{w, Result, PCWSTR, PWSTR},
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD},
    },
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
        NotificationKinds, UserNotification,
    },
};

/// Windows does not call a program without a package when a message comes, so this one looks again and again.
const LOOK: Duration = Duration::from_secs(2);

/// A program whose messages show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// How Windows calls it.
    pub id: String,
    pub name: String,
    /// Words with commas between them: one of them has to be in the title. Empty: every message shows.
    pub words: String,
}

/// Whether Windows lets us see messages.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Reach {
    #[default]
    Open,
    /// Windows keeps them from apps like this one.
    Denied,
    /// Windows shows no notifications at all.
    Off,
}

enum State {
    /// From another program, or without one of the words.
    Other,
    Waits(String),
    /// The person cleared it, and it does not come back.
    Cleared,
}

/// What counts and what is new. No Windows in here.
#[derive(Default)]
struct Rules {
    known: HashMap<u32, State>,
    /// What lay there before the first look counts, but does not pop up.
    ready: bool,
}

impl Rules {
    /// One look at the list. `sender` and `texts` ask Windows, and only about what is new.
    fn look<N>(&mut self, list: &[(u32, N)], wanted: &[Source], sender: impl Fn(&N) -> Option<String>, texts: impl Fn(&N) -> Vec<String>) -> Option<Arrived> {
        self.known.retain(|id, _| list.iter().any(|(i, _)| i == id));
        let mut came = None;
        for (id, n) in list {
            if self.known.contains_key(id) {
                continue;
            }
            let source = sender(n).and_then(|s| wanted.iter().find(|w| w.id == s));
            let counts = source.map(|source| (source, texts(n))).filter(|(source, texts)| passes(&source.words, texts.first().map_or("", |t| t)));
            let state = match counts {
                Some((source, texts)) => {
                    came = Some(arrived(source, &texts));
                    State::Waits(source.id.clone())
                }
                None => State::Other,
            };
            self.known.insert(*id, state);
        }
        let old = std::mem::replace(&mut self.ready, true);
        came.filter(|_| old)
    }

    /// Of one program, or of all.
    fn clear(&mut self, only: Option<&str>) {
        self.known.values_mut().filter(|s| matches!(s, State::Waits(id) if only.is_none_or(|o| o == id))).for_each(|s| *s = State::Cleared);
    }

    /// Other programs or words: everything is looked at again, without what was cleared.
    fn again(&mut self) {
        self.known.retain(|_, s| matches!(s, State::Cleared));
        self.ready = false;
    }

    fn number(&self, id: &str) -> u32 {
        self.known.values().filter(|s| matches!(s, State::Waits(i) if i == id)).count() as u32
    }
}

fn passes(words: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    let mut words = words.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).peekable();
    words.peek().is_none() || words.any(|w| title.contains(&w))
}

/// One line without signs that could turn the text of the island around.
fn plain(text: &str) -> String {
    let odd = |c: &char| c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    text.trim().lines().next().unwrap_or_default().chars().filter(|c| !odd(c)).take(80).collect::<String>().trim().to_owned()
}

/// Where it came from and the first name of whom, never what it says.
fn arrived(source: &Source, texts: &[String]) -> Arrived {
    // A line that stands alone can be the message itself.
    let title = plain(texts.first().filter(|_| texts.len() > 1).map_or("", |t| t));
    // In a channel the text begins with the name: "Mina Hart: ...". Elsewhere the title is the name already.
    // shortcut: a message "Note: ..." that came without a name shows "Note"; better when a program hands the name over by itself
    let from = texts.get(1).filter(|_| title.split_whitespace().any(|w| w.len() > 1 && w.starts_with('#'))).and_then(|t| t.split_once(": ")).map(|(name, _)| plain(name));
    let small = |n: &str| n.split_whitespace().any(|w| w.chars().next().is_some_and(char::is_lowercase));
    let from = from.filter(|n| n.split_whitespace().count() <= 3 && !small(n) && n.chars().all(|c| c.is_alphabetic() || " .-'\u{2019}".contains(c)));
    let from = from.and_then(|n| n.split_whitespace().next().map(str::to_owned)).unwrap_or_default();
    Arrived { id: source.id.clone(), place: if title.is_empty() { source.name.clone() } else { title }, from }
}

enum Order {
    Want(Vec<Source>),
    Clear(Option<String>),
}

/// Looks on its own thread. Dropping it ends that.
pub struct Messages(Sender<Order>);

impl Messages {
    pub fn new(tell: Tell) -> Messages {
        let (order, heard) = channel();
        let _ = std::thread::Builder::new().name("messages".into()).spawn(move || watch(tell, heard));
        Messages(order)
    }

    pub fn want(&self, sources: &[Source]) {
        let _ = self.0.send(Order::Want(sources.to_vec()));
    }

    /// What waits now is not counted any more: in one program, or in all.
    pub fn clear(&self, only: Option<String>) {
        let _ = self.0.send(Order::Clear(only));
    }
}

fn watch(tell: Tell, heard: Receiver<Order>) {
    crate::com();
    let (mut rules, mut wanted, mut told) = (Rules::default(), vec![], vec![]);
    let mut icons: HashMap<String, Option<Arc<Picture>>> = HashMap::new();
    loop {
        match heard.recv_timeout(LOOK) {
            Ok(Order::Want(new)) if new == wanted => continue,
            Ok(Order::Want(new)) => {
                wanted = new;
                rules.again();
            }
            Ok(Order::Clear(only)) => rules.clear(only.as_deref()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let came = match listed() {
            Ok(list) => rules.look(&list, &wanted, sender, texts),
            Err(_) if reach() == Reach::Open => continue, // the next look is in 2 seconds
            Err(_) => {
                rules = Rules::default(); // not allowed any more: nothing is known
                None
            }
        };
        let now: Vec<Waiting> = wanted.iter().filter_map(|s| {
            let number = rules.number(&s.id);
            (number > 0).then(|| Waiting { icon: icons.entry(s.id.clone()).or_insert_with(|| start_menu::icon(&s.id).ok().map(Arc::new)).clone(), id: s.id.clone(), name: s.name.clone(), number })
        }).collect();
        if came.is_some() || now != told {
            told.clone_from(&now);
            if !tell.tell(move |core| core.messages(now, came)) {
                return;
            }
        }
    }
}

fn listed() -> Result<Vec<(u32, UserNotification)>> {
    let list = UserNotificationListener::Current()?.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    Ok(list.into_iter().filter_map(|n| Some((n.Id().ok()?, n))).collect())
}

/// None when the program never told Windows who it is.
fn sender(n: &UserNotification) -> Option<String> {
    Some(n.AppInfo().ok()?.AppUserModelId().ok()?.to_string_lossy())
}

fn texts(n: &UserNotification) -> Vec<String> {
    let read = || -> Result<Vec<String>> {
        let all = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?.GetTextElements()?;
        all.into_iter().take(2).map(|t| Ok(t.Text()?.to_string_lossy())).collect()
    };
    read().unwrap_or_default()
}

pub fn reach() -> Reach {
    crate::com();
    let (mut on, mut size) = (1u32, 4);
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\PushNotifications"), w!("ToastEnabled"), RRF_RT_REG_DWORD, None, Some(&mut on as *mut u32 as _), Some(&mut size));
    }
    match UserNotificationListener::Current().and_then(|l| l.GetAccessStatus()) {
        _ if on == 0 => Reach::Off,
        Ok(UserNotificationListenerAccessStatus::Allowed) => Reach::Open,
        _ => Reach::Denied,
    }
}

/// Chat programs stand in the list before their first message. All others come in with it.
const CHAT: [&str; 14] = ["slack", "teams", "discord", "whatsapp", "telegram", "signal", "messenger", "outlook", "thunderbird", "skype", "element", "mattermost", "zulip", "wechat"];

/// The programs of this computer that somebody can choose, by name. Reads no notification.
pub fn sources() -> Vec<Source> {
    crate::com();
    choice(start_menu::programs().unwrap_or_default(), &senders())
}

// shortcut: a sender that is not in the Start menu cannot be chosen; add its name from the registry when somebody misses one
fn choice(programs: Vec<(String, String)>, senders: &[String]) -> Vec<Source> {
    let chat = |name: &str| name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| CHAT.contains(&w));
    let mut all: Vec<Source> = programs.into_iter().filter(|(id, name)| senders.contains(id) || chat(name)).map(|(id, name)| Source { id, name, words: String::new() }).collect();
    all.sort_by_key(|s| s.name.to_lowercase());
    let twice: Vec<bool> = all.iter().map(|a| all.iter().filter(|b| b.name == a.name).count() > 1).collect();
    // A page installed as an app can be called like the program itself.
    for (s, _) in all.iter_mut().zip(twice).filter(|(_, twice)| *twice) {
        if let Some((browser, _)) = s.id.split_once("._crx_") {
            s.name += &format!(" ({browser})");
        }
    }
    all
}

/// Windows keeps a key for each program that has sent one.
fn senders() -> Vec<String> {
    let mut all = vec![];
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings"), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return all;
        }
        for at in 0.. {
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            if RegEnumKeyExW(key, at, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            all.push(PCWSTR(name.as_ptr()).to_string().unwrap_or_default());
        }
        let _ = RegCloseKey(key);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    type Toast = (u32, (&'static str, [&'static str; 2]));

    fn source(id: &str, words: &str) -> Source {
        Source { id: id.into(), name: id.to_uppercase(), words: words.into() }
    }

    /// Looks, and notes whose texts were read.
    fn look(rules: &mut Rules, list: &[Toast], wanted: &[Source], read: &RefCell<Vec<&'static str>>) -> Option<Arrived> {
        rules.look(list, wanted, |n| Some(n.0.to_owned()), |n| {
            read.borrow_mut().push(n.0);
            n.1.map(str::to_owned).to_vec()
        })
    }

    #[test]
    fn a_program_that_was_not_chosen_is_dropped_before_its_title_is_read() {
        let (mut rules, read) = (Rules::default(), RefCell::default());
        let list = [(1, ("bank", ["Your balance", "12"])), (2, ("team", ["Mina", "Hello"]))];
        look(&mut rules, &list, &[source("team", "")], &read);
        look(&mut rules, &list, &[source("team", "")], &read);
        assert_eq!(*read.borrow(), ["team"], "and the other one is read only once");
        assert_eq!((rules.number("team"), rules.number("bank")), (1, 0));
    }

    #[test]
    fn what_lay_there_counts_but_only_a_new_one_pops_up() {
        let (mut rules, read, team) = (Rules::default(), RefCell::default(), [source("team", "")]);
        let (old, new) = ((1, ("team", ["Mina", "Hello"])), (2, ("team", ["#harbour", "Jonas Berg: The boat is here"])));
        assert_eq!(look(&mut rules, &[old], &team, &read), None);
        assert_eq!(look(&mut rules, &[old, new], &team, &read), Some(Arrived { id: "team".into(), place: "#harbour".into(), from: "Jonas".into() }));
        assert_eq!(look(&mut rules, &[old, new], &team, &read), None, "once");
        assert_eq!(rules.number("team"), 2);
        look(&mut rules, &[new], &team, &read);
        assert_eq!(rules.number("team"), 1, "gone from the list of Windows");
    }

    #[test]
    fn what_was_cleared_stays_away_also_with_other_words() {
        let (mut rules, read) = (Rules::default(), RefCell::default());
        let (a, b) = ((1, ("team", ["#harbour", ""])), (2, ("team", ["#office", ""])));
        look(&mut rules, &[a], &[source("team", "")], &read);
        rules.clear(None);
        assert_eq!(rules.number("team"), 0);
        rules.again();
        assert_eq!(look(&mut rules, &[a, b], &[source("team", "harbour, office")], &read), None, "a change in the settings pops nothing up");
        assert_eq!(rules.number("team"), 1);
    }

    #[test]
    fn who_goes_to_a_program_clears_only_its_number_and_the_next_message_counts_from_one() {
        let (mut rules, read, wanted) = (Rules::default(), RefCell::default(), [source("team", ""), source("mail", "")]);
        let (a, b, c, d) = ((1, ("team", ["Mina", ""])), (2, ("team", ["Jon", ""])), (3, ("mail", ["Ada", ""])), (4, ("team", ["Mina", ""])));
        look(&mut rules, &[a, b, c], &wanted, &read);
        rules.clear(Some("team"));
        assert_eq!((rules.number("team"), rules.number("mail")), (0, 1));
        assert!(look(&mut rules, &[a, b, c, d], &wanted, &read).is_some(), "the new one pops up");
        assert_eq!((rules.number("team"), rules.number("mail")), (1, 1));
    }

    #[test]
    fn one_of_the_words_is_enough_and_no_word_lets_everything_through() {
        for (words, title, yes) in [("", "Mina", true), (" , ", "", true), ("harbour", "#Client-HARBOUR", true), ("office, mina", "Mina Hart", true), ("office", "Mina", false), ("office", "", false), ("ÜBER", "#über-uns", true)] {
            assert_eq!(passes(words, title), yes, "{words:?} in {title:?}");
        }
    }

    #[test]
    fn a_pop_up_never_shows_what_the_message_says() {
        let of = |title: &str, text: &str| {
            let a = arrived(&source("team", ""), &[title.into(), text.into()]);
            (a.place, a.from)
        };
        assert_eq!(of("Mina Hart", "Secret: 1234"), ("Mina Hart".into(), "".into()));
        assert_eq!(of("#harbour", "See https://example.com"), ("#harbour".into(), "".into()));
        assert_eq!(of("#harbour", "We meet at the old house at 5: bring all"), ("#harbour".into(), "".into()));
        assert_eq!(of("#harbour", "No name here"), ("#harbour".into(), "".into()));
        assert_eq!(of("#harbour", "The password is: 1234"), ("#harbour".into(), "".into()));
        assert_eq!(of("C# help", "Secret: 1234"), ("C# help".into(), "".into()));
        assert_eq!(of("New in #harbour", "Mina Hart: 1234"), ("New in #harbour".into(), "Mina".into()));
        assert_eq!(arrived(&source("team", ""), &["Only the message".into()]).place, "TEAM");
        assert_eq!(of("", "Hello"), ("TEAM".into(), "".into()), "without a title the program stands there");
        assert_eq!(of("\u{202e}one\ntwo", ""), ("one".into(), "".into()));
    }

    #[test]
    fn chat_programs_and_all_that_have_sent_something_can_be_chosen() {
        let programs = [("Slack!App", "Slack"), ("Paint", "Paint"), ("Mail", "Post"), ("Teams!App", "Microsoft Teams"), ("Chrome._crx_abc.Default", "Microsoft Teams"), ("x", "Teamspirit")];
        let all = choice(programs.map(|(id, name)| (id.into(), name.into())).into(), &["Mail".into(), "Windows.Something".into()]);
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Microsoft Teams", "Microsoft Teams (Chrome)", "Post", "Slack"]);
    }

    /// cargo test -p drift-island --lib messages_on_this_computer -- --ignored --nocapture
    /// Prints only numbers. Whoever wants to measure sets LOOKS, for example 30, and EVERY in ms.
    #[test]
    #[ignore]
    fn messages_on_this_computer() {
        let (reach, start) = (reach(), std::time::Instant::now());
        println!("{reach:?}, {} keys, {} programs with a name in {:?}", senders().len(), sources().len(), start.elapsed());
        let (chosen, start) = (sources(), std::time::Instant::now());
        println!("{} of them with an icon in {:?}", chosen.iter().filter(|s| start_menu::icon(&s.id).is_ok()).count(), start.elapsed());
        let (mut rules, number) = (Rules::default(), |name: &str, or| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(or));
        let mut took = vec![];
        for _ in 0..number("LOOKS", 3) {
            let start = std::time::Instant::now();
            let list = listed().unwrap();
            rules.look(&list, &[], sender, texts);
            took.push((start.elapsed(), list.len()));
            std::thread::sleep(Duration::from_millis(number("EVERY", 100)));
        }
        took[1..].sort();
        println!("first {:?}, then middle {:?} and longest {:?}", took[0], took[1..][took.len() / 2 - 1], took.last());
    }
}
