//! Tells when there is a newer version of Drift Taskbar. It asks GitHub once a day for the newest release. It downloads and installs nothing.
use super::calendar::get;
use crate::window::Tell;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};
use windows::core::{w, Result};

const ASK: &str = "https://api.github.com/repos/AJ-0811-x/Drift/releases/latest";
/// Where a click goes. Never an address from the answer.
pub const PAGE: &str = "https://github.com/AJ-0811-x/Drift/releases/latest";
const FILE: &str = "island-version.json";
const DAY: u64 = 24 * 3_600_000;
/// After the start of the island. The start of the computer is busy enough.
const FIRST: Duration = Duration::from_secs(180);
/// How often it looks whether a day is over, and whether a call or a film is.
const AGAIN: Duration = Duration::from_secs(600);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// When it asked the last time, whatever came back.
    asked: u64,
    /// Up to this one the person closed the message.
    hidden: String,
}

/// Only digits and dots, at most 999.999.999. Everything else is no version.
fn parts(version: &str) -> Option<[u16; 3]> {
    let mut all = [0; 3];
    for (i, part) in version.split('.').enumerate() {
        let fine = part.len() <= 3 && part.bytes().all(|b| b.is_ascii_digit());
        *all.get_mut(i)? = part.parse().ok().filter(|_| fine)?;
    }
    Some(all)
}

/// The version in GitHub's answer. A draft or a trial version does not count.
fn newest(answer: &[u8]) -> Option<String> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let name = answer["tag_name"].as_str()?;
    let name = name.strip_prefix('v').unwrap_or(name);
    (answer["draft"] == false && answer["prerelease"] == false && parts(name).is_some()).then(|| name.into())
}

impl Kept {
    /// Asks when a day is over. Some: a version newer than `own` and than the one the person closed.
    fn ask(&mut self, now: u64, own: &str, save: impl Fn(&Kept), fetch: impl Fn(&str) -> Result<Vec<u8>>) -> Option<String> {
        // A time that lies ahead is from a clock that was wrong.
        if now.checked_sub(self.asked).is_some_and(|since| since < DAY) {
            return None;
        }
        self.asked = now;
        save(self); // before it asks, so a fall does not make it ask again
        let new = newest(&fetch(ASK).ok()?)?;
        (parts(&new) > Some(parts(own)?) && parts(&new) > parts(&self.hidden)).then_some(new)
    }
}

/// Ends when it is dropped.
pub struct Versions(Sender<String>);

impl Versions {
    pub fn new(tell: Tell, own: &'static str) -> Option<Versions> {
        let file = drift_common::data_dir()?.join(FILE);
        let (send, heard) = channel();
        std::thread::Builder::new().name("versions".into()).spawn(move || watch(&file, own, heard, [FIRST, AGAIN], |link| get(w!("Drift-Taskbar"), link), |new| tell_core(&tell, new))).ok()?;
        Some(Versions(send))
    }

    /// The person closed the message about this one.
    pub fn hide(&self, version: String) {
        let _ = self.0.send(version);
    }
}

/// False: not now.
fn tell_core(tell: &Tell, new: &str) -> bool {
    let (new, (send, shown)) = (new.to_owned(), channel());
    tell.tell(move |core| _ = send.send(core.newer(new)));
    shown.recv().unwrap_or(false)
}

fn watch(file: &Path, own: &str, heard: Receiver<String>, [first, again]: [Duration; 2], fetch: impl Fn(&str) -> Result<Vec<u8>>, show: impl Fn(&str) -> bool) {
    let mut kept: Kept = std::fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let save = |kept: &Kept| _ = drift_common::put(file, serde_json::json!(kept).to_string().as_bytes());
    // shortcut: a version that waits for the end of a call is forgotten when the computer goes off, and comes the next day; keep it in the file when that is felt
    let (mut new, mut wait) = (None, first);
    loop {
        match heard.recv_timeout(wait) {
            Ok(version) => {
                kept.hidden = version;
                save(&kept);
            }
            Err(RecvTimeoutError::Timeout) => {
                new = kept.ask(drift_common::now(), own, save, &fetch).or(new).filter(|new| !show(new));
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        wait = again;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn answer(name: &str) -> Vec<u8> {
        format!(r#"{{"tag_name":"{name}","draft":false,"prerelease":false,"body":"text that nobody sees"}}"#).into_bytes()
    }

    fn ask(kept: &mut Kept, now: u64, own: &str, name: &str) -> Option<String> {
        kept.ask(now, own, |_| (), |link| { assert_eq!(link, ASK); Ok(answer(name)) })
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        for (new, own, newer) in [("1.10.0", "1.9.0", true), ("1.9.0", "1.10.0", false), ("1.2.0", "1.2.0", false), ("1.2", "1.2.0", false), ("2", "1.99.99", true), ("v1.3.0", "1.2.0", true), ("1.3.0", "no version", false)] {
            assert_eq!(ask(&mut Kept::default(), DAY, own, new).is_some(), newer, "{new} after {own}");
        }
        assert_eq!(ask(&mut Kept::default(), DAY, "1.2.0", "v1.3.0").as_deref(), Some("1.3.0"));
    }

    #[test]
    fn a_strange_answer_is_silence() {
        for name in ["", ".", "1..2", "1.3.0-beta", "+1.3.0", "-1", "1.3.0.1", "1.1000.0", "9999999999999", "1.3.0 <b>", "1.3.0\\nClick here", "\u{661}.\u{662}", "vv1.3", "latest"] {
            assert_eq!(newest(&answer(name)), None, "{name:?}");
        }
        let odd = [r#"{"tag_name":"1.3.0","draft":true,"prerelease":false}"#, r#"{"tag_name":"1.3.0","draft":false,"prerelease":true}"#, r#"{"tag_name":"1.3.0"}"#, r#"{"tag_name":13,"draft":false,"prerelease":false}"#, r#"[1]"#, r#"{"message":"API rate limit exceeded"}"#, "<html>", "", "\0\u{fffd}"];
        for odd in odd {
            assert_eq!(newest(odd.as_bytes()), None, "{odd}");
        }
    }

    #[test]
    fn it_asks_once_a_day_also_when_nothing_came_back() {
        let (asked, mut kept) = (Cell::new(0), Kept::default());
        let now = 400 * DAY;
        let mut at = |kept: &mut Kept, now| {
            assert_eq!(kept.ask(now, "1.2.0", |k| assert_eq!(k.asked, now), |_| { asked.set(asked.get() + 1); Err(windows::Win32::Foundation::E_FAIL.into()) }), None);
            asked.get()
        };
        assert_eq!([now, now + 1, now + DAY - 1, now + DAY, now + DAY + 5].map(|t| at(&mut kept, t)), [1, 1, 1, 2, 2]);
        assert_eq!(at(&mut kept, now), 3, "the clock was wrong and is right again");
    }

    #[test]
    fn what_was_closed_stays_hidden_until_a_newer_one() {
        let mut kept = Kept { asked: 0, hidden: "1.3.0".into() };
        assert_eq!(ask(&mut kept, DAY, "1.2.0", "1.3.0"), None);
        assert_eq!(ask(&mut kept, 2 * DAY, "1.2.0", "1.2.9"), None);
        assert_eq!(ask(&mut kept, 3 * DAY, "1.2.0", "1.3.1").as_deref(), Some("1.3.1"));
    }

    /// The whole way with made-up answers: busy at first, then shown, then closed, and the next start knows it.
    #[test]
    fn it_waits_for_a_quiet_moment_and_remembers_the_cross() {
        let file = std::env::temp_dir().join(format!("drift-version-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let short = [Duration::from_millis(5); 2];
        let (asked, tried) = (Cell::new(0), RefCell::new(vec![]));
        let fetch = |_: &str| { asked.set(asked.get() + 1); Ok(answer("1.3.0")) };
        let (send, heard) = channel();
        let send = RefCell::new(Some(send));
        watch(&file, "1.2.0", heard, short, fetch, |new| {
            tried.borrow_mut().push(new.to_string());
            let quiet = tried.borrow().len() == 3;
            if quiet {
                let _ = send.take().unwrap().send(new.to_string()); // the cross, and then the switch
            }
            quiet
        });
        assert_eq!((asked.get(), tried.borrow().len()), (1, 3));
        let mut kept: Kept = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(kept.hidden, "1.3.0");
        assert_eq!(ask(&mut kept, drift_common::now() + DAY, "1.2.0", "1.3.0"), None);
        // Switched off: it ends without a request.
        let _ = std::fs::remove_file(&file);
        let (send, heard) = channel();
        drop(send);
        watch(&file, "1.2.0", heard, short, |_| panic!("a request"), |_| panic!("shown"));
        assert!(!file.exists());
    }

    /// By hand, one real request.
    /// cargo test -p drift-island --lib the_real_page -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_real_page_answers() {
        match get(w!("Drift-Taskbar"), ASK) {
            Ok(body) => println!("{} bytes, version {:?}", body.len(), newest(&body)),
            Err(e) => println!("nothing: {e}"),
        }
    }
}
