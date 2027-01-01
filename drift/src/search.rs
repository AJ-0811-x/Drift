//! Asks all sources at the same time, remembers their answers, and mixes them.
use crate::{
    feeds::Source,
    sources::{commons, Look, Page, OFFLINE},
    store::{now, Item},
    talk::{Kind, TOPICS},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
    sync::{mpsc::channel, Mutex},
    thread,
    time::{Duration, Instant},
};

/// So long each source has.
const LIMIT: Duration = Duration::from_secs(6);
/// While none of them has anything, it waits a little longer: an empty page helps nobody.
const LONGEST: Duration = Duration::from_secs(12);
const DAY: u64 = 24 * 60 * 60 * 1000;
/// An answer is asked for again when it is older than a day, and thrown away after this.
const OLDEST: u64 = 30 * DAY;
/// So many fill the window. Then nobody waits for what comes behind them: Wikimedia often needs more than 6 s for its videos.
const FULL: usize = 24;

/// The words behind a topic. Tried out with real searches.
struct Words {
    /// For videos on Wikimedia Commons: the categories they must be in, and words to narrow that down. The first category is for when the search is busy.
    live_of: &'static str,
    live: &'static str,
    /// The same for pictures, and one category for when the search there is busy.
    still_of: &'static str,
    still: &'static str,
    still_category: &'static str,
    /// For Pixabay and sources of one's own.
    stock: &'static str,
}

/// Pictures that people on Wikimedia Commons have looked at and found excellent, and those with the good ones. There are far fewer upright ones,
/// so those always come from the second list.
const BEST: &str = "Featured pictures on Wikimedia Commons";
const GOOD: &str = "Featured pictures on Wikimedia Commons|Quality images";
/// The judged ones come first. Upright there are only a few of them, then the raindrops follow.
const RAIN: &str = "Featured pictures of rain|Quality images of rain|Featured pictures of lightning|Quality images of lightning|Raindrops on windows|Rain at night";
const NO_RAIN: &str = "-Portsmouth -Malmö -station -castle -château -football -match -school -navy -Attersee -Autokarna -Parkplatz -Kirche -Pfarrkirche -kiosque -bus -Kontorhausviertel";

/// In the order of `TOPICS`. The last one is for no topic and no words: the best of everything.
const WORDS: [Words; TOPICS.len() + 1] = [
    Words {
        live_of: "Drone videos of nature|Drone videos of bodies of water|Time-lapse videos of nature|Time-lapse videos of bodies of water|Videos of nature|Videos of waterfalls|Videos of rivers|Videos of streams|Videos of lakes",
        live: "-Google -NASA -zoo -swimmers",
        still_of: BEST,
        still: "landscape",
        still_category: "Featured pictures of landscapes",
        stock: "nature landscape",
    },
    Words {
        live_of: "Drone videos of mountains|Videos of mountains|Videos of mountains of Switzerland|Videos of mountains of the United States|Videos of the Alps|Time-lapse videos of mountains|Views of Mount Rainier from Puget Sound|Meteorological inversion|Kanin Mountains|Views from Kehlstein|Sunrises of Bled|Time-lapse videos from Norway",
        live: "-Google -challenge -hike -viadukt -viaduct",
        still_of: BEST,
        still: "mountain landscape",
        still_category: "Featured pictures of mountains",
        stock: "mountains",
    },
    Words {
        live_of: "Videos of water waves|Videos of beaches|Videos of oceans|Videos of seas|Videos of coral reefs|Videos of coastal landforms|Time-lapse videos of beaches|Time-lapse videos of bodies of water|Drone videos of bodies of water|Underwater videos",
        live: "-Google -NASA -SVS -river -lake -Bled -Lac -See -test -Hafen -waterfall -swimmers -Põltsamaa",
        still_of: BEST,
        still: "(ocean OR sea OR waves OR coast) -fish -diver -ship -train -aircraft -shuttle",
        still_category: "Featured pictures of beaches",
        stock: "ocean waves",
    },
    Words {
        live_of: "Videos of forests|Videos of streams|Videos of waterfalls|Videos of trees|Drone videos of nature|Videos of fog",
        live: "-Google -NASA -clearing -dolphins -seals",
        still_of: BEST,
        still: "forest trees",
        still_category: "Featured pictures of forests",
        stock: "forest",
    },
    Words {
        live_of: "Videos of rain|Videos of thunderstorms|Videos of lightning|Videos of water droplets|Time-lapse videos of storms on Earth|Coast of Santa Barbara, California|Videos of atmospheric convection|Thunderstorms in Texas",
        live: "-Google -NASA -SVS",
        still_of: RAIN,
        still: NO_RAIN,
        still_category: "Featured pictures of rain",
        stock: "rain",
    },
    Words {
        live_of: "Drone videos exploring a city|Time-lapse videos of cities|Time-lapse videos of streets|Videos of skylines|Drone videos of buildings|Videos of cities|Time-lapse videos of individual buildings and interiors|Hyperlapse videos portraying a city|Drone videos from Hong Kong|Chicago skyline in 2017|Cityscapes of Rome|Videos from Göteborg|Akershus Fortress|Brisbane River|Time-lapse videos from Australia",
        live: "-Google -NASA -demolition -NärCon -school -laundry -stade -eclipse -Fukushima -Bangkok -Dubai -Canton",
        still_of: BEST,
        still: "(skyline OR cityscape)",
        still_category: "Featured pictures of cityscapes",
        stock: "city",
    },
    Words {
        live_of: "Time-lapse videos of astronomy|Videos of polar aurora|Videos of polar aurora in Slovenia|Time-lapse videos of the moon|Time-lapse videos of sky|Time-lapse videos of sunsets|Videos of the Moon|Videos of night|MeerKAT|October 2024 solar storms in Massachusetts|Hyperlapse videos portraying a city|Chicago skyline in 2017",
        live: "-Google -SVS -NASA -doma -Molenfeuer -airport -I-80",
        still_of: BEST,
        still: "milky OR aurora OR starry OR nightscape",
        still_category: "Featured pictures of the Milky Way",
        stock: "night sky",
    },
    Words {
        live_of: "Videos of astronomical objects|Videos from ESO|Videos of galaxies|Videos of exoplanets|Videos of black holes|Videos of planetary systems|Videos of Earth from space",
        live: "-Google -SVS -NASA -ESOcast -transit",
        still_of: GOOD,
        still: "nebula OR galaxy OR Hubble OR Jupiter OR Saturn OR \"Milky Way\" -sizes",
        still_category: "Featured pictures of galaxies",
        stock: "space galaxy",
    },
    // The pictures are close-ups of ink in water and oil.
    Words {
        live_of: "Videos of fractals created with Mandelbulber|Abstract animations|Videos of fractals|Videos of fractal zoom|Videos of fractals created with Kalles Fraktaler|Mandelbrot set animations|Screensavers|Videos of fluid dynamics",
        live: "",
        still_of: "Abstract photography",
        still: "intitle:dye",
        still_category: "Abstract photography",
        stock: "abstract background",
    },
    Words {
        live_of: "Videos by Giles Laurent|Videos of butterflies|Videos of flocks of birds in flight|Videos of marine animals|Videos of fish",
        live: "-Google -bicarbonate -candle -photographer -eruption -exposure -satellites -calving -lights -traffic -mate -killing",
        still_of: BEST,
        still: "(wildlife OR mammal OR bird) -skull",
        still_category: "",
        stock: "wildlife animals",
    },
    Words {
        live_of: "Drone videos of nature|Drone videos of mountains|Drone videos of bodies of water|Time-lapse videos of clouds|Time-lapse videos of sunsets|Time-lapse videos of sunrises|Time-lapse videos of nature|Time-lapse videos of bodies of water|Time-lapse videos of cities|Videos of waterfalls|Videos of polar aurora|Videos of coral reefs|Videos by Giles Laurent",
        live: "-Google -NASA -SVS -Belfort -airport -swimmers -hour -bicarbonate -candle -photographer -mate -killing",
        still_of: BEST,
        still: "landscape OR nightscape OR cityscape OR aurora OR waterfall OR beach OR nebula",
        still_category: "Featured pictures of landscapes",
        stock: "",
    },
];

/// What the window asks for.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub kind: Kind,
    pub words: String,
    pub topic: String,
    /// Counts from 1.
    pub page: u32,
    pub tall: bool,
}

#[derive(Debug, Default)]
pub struct Found {
    pub items: Vec<Item>,
    /// Why one of several sources gave nothing. Empty: all of them answered.
    pub problem: String,
    pub more: bool,
}

/// An answer from before.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Known {
    at: u64,
    items: Vec<Item>,
    more: bool,
}

struct Job {
    key: String,
    name: String,
    /// What it finds comes behind what the others have found.
    behind: bool,
    ask: Box<dyn FnOnce(Instant) -> Result<Page, String> + Send>,
    limit: Duration,
}

/// Without what every wallpaper is here ("4K wallpaper") and without the signs that mean something to a search engine.
pub fn clean(words: &str) -> String {
    let words = words.to_lowercase().replace(|c: char| !crate::names::in_word(c) && !"-'&".contains(c), " ");
    let empty = ["4k", "2k", "8k", "uhd", "hd", "wallpaper", "wallpapers", "background", "backgrounds"];
    let good = words.split_whitespace().map(|w| w.trim_matches(['-', '\'', '&'])).filter(|w| !w.is_empty() && !empty.contains(w));
    good.collect::<Vec<_>>().join(" ").chars().take(100).collect()
}

/// `memory` is the file with the answers from before, `api` the address of Wikimedia Commons.
pub fn search(memory: &Path, api: &str, sources: &[Source], wish: &Wish) -> Result<Found, String> {
    let (words, topic) = (clean(&wish.words), TOPICS.iter().position(|t| *t == wish.topic).unwrap_or(TOPICS.len()));
    let topic = Some(&WORDS[topic]).filter(|_| words.is_empty());
    let look = |words: &str| Look { kind: wish.kind, words: words.into(), page: wish.page.max(1) - 1, tall: wish.tall };
    let key = |mark: &str, look: &Look| format!("{mark}|{:?}|{}|{}|{}", look.kind, if look.tall { "tall" } else { "wide" }, look.page, look.words);
    let of = |categories: &str, words: &str| if categories.is_empty() { look(words) } else { look(&format!("incategory:\"{categories}\" {words}")) };
    let (free, category) = match (topic, wish.kind) {
        (Some(t), Kind::Live) => (of(t.live_of, t.live), t.live_of.split('|').next().unwrap_or_default()),
        (Some(t), Kind::Still) => (of(if wish.tall && t.still_of == BEST { GOOD } else { t.still_of }, t.still), t.still_category),
        // Commons itself puts the judged ones first.
        (None, _) => (look(&words), ""),
    };
    let api = api.to_string();
    // The sources that a person has added come first: their videos are made for this.
    let mut jobs = vec![];
    for source in sources.iter().filter(|_| wish.kind == Kind::Live).cloned() {
        let look = look(topic.map_or(words.as_str(), |t| t.stock));
        jobs.push(Job { key: key(&source.mark(), &look), name: source.name.clone(), behind: false, ask: Box::new(move |end| source.search(&look, end).map(|page| Page { poor: page.poor || source.shown_in(&page.items), ..page })), limit: LIMIT });
    }
    // Its pictures are excellent, but most of its videos were never made for a screen.
    let (key, behind) = (key("commons", &free), wish.kind == Kind::Live);
    jobs.push(Job { key, name: "Wikimedia Commons".into(), behind, ask: Box::new(move |end| commons(&api, &free, category, end)), limit: LONGEST });
    gather(memory, jobs, LIMIT)
}

/// One thread for each source, so a slow one never holds up the others. A late answer is not lost: it is in the memory for the next time.
/// What a person has seen here before is there at once. Its new answer is for the next time as well, so an open page never jumps.
fn gather(memory: &Path, jobs: Vec<Job>, limit: Duration) -> Result<Found, String> {
    let (known, start, (tell, hear)) = (remembered(memory), Instant::now(), channel());
    let (mut got, mut names) = (vec![], vec![]);
    for (n, job) in jobs.into_iter().enumerate() {
        let old = known.get(&job.key).cloned();
        let fresh = old.as_ref().is_some_and(|k| now() < k.at + DAY);
        // The links of an own address can be dead after a day, so there the old answer only helps out.
        let at_once = old.as_ref().filter(|_| fresh || !job.key.starts_with("own-"));
        got.push(at_once.map(|k| Ok(Page { items: k.items.clone(), more: k.more, poor: false })));
        names.push((job.name.clone(), job.behind, old));
        if fresh {
            continue;
        }
        let (tell, memory) = (tell.clone(), memory.to_path_buf());
        thread::spawn(move || {
            let answer = (job.ask)(start + job.limit);
            if let Some(page) = answer.as_ref().ok().filter(|p| !p.poor && !p.items.is_empty()) {
                remember(&memory, job.key, page);
            }
            let _ = tell.send((n, answer));
        });
    }
    let full = |got: &[Option<Result<Page, String>>]| {
        let first = || got.iter().zip(&names).filter(|(_, (_, behind, _))| !behind).map(|(answer, _)| answer);
        first().all(Option::is_some) && first().flatten().flatten().map(|p| p.items.len()).sum::<usize>() >= FULL
    };
    while got.iter().any(Option::is_none) {
        let some = got.iter().flatten().flatten().any(|p: &Page| !p.items.is_empty());
        let end = start + if full(&got) { Duration::ZERO } else if some { limit } else { limit * 2 };
        let Ok((n, answer)) = hear.recv_timeout(end.saturating_duration_since(Instant::now())) else { break };
        if got[n].is_none() {
            got[n] = Some(answer);
        }
    }
    let full = full(&got);
    let (mut lists, mut last, mut problems, mut more) = (vec![], vec![], vec![], false);
    for (answer, (name, behind, old)) in got.into_iter().zip(names) {
        let answer = answer.unwrap_or_else(|| Err(format!("{name} did not answer. Try again in a moment.")));
        let list = if behind { &mut last } else { &mut lists };
        match (answer, old) {
            (Ok(page), _) => {
                more |= page.more;
                list.push(page.items);
            }
            // An old one is better than nothing.
            (Err(_), Some(old)) => {
                more |= old.more;
                list.push(old.items);
            }
            (Err(_), None) if behind && full => {}
            (Err(e), None) => problems.push(e),
        }
    }
    // Without the internet every source has the same problem.
    let problem = problems.iter().find(|p| *p == OFFLINE).or(problems.first()).cloned().unwrap_or_default();
    let mut seen = HashSet::new();
    let mut items = mix(lists, &mut seen);
    items.extend(mix(last, &mut seen));
    if items.is_empty() && !problem.is_empty() {
        return Err(problem);
    }
    Ok(Found { items, problem, more })
}

/// Takes turns between the sources, so none of them is buried below another. 4K comes first, and nothing twice.
fn mix(lists: Vec<Vec<Item>>, seen: &mut HashSet<String>) -> Vec<Item> {
    let mut items: Vec<Item> = vec![];
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    loop {
        let round: Vec<Item> = lists.iter_mut().filter_map(Iterator::next).collect();
        if round.is_empty() {
            break;
        }
        items.extend(round.into_iter().filter(|i| i.valid() && seen.insert(i.id.clone()) && seen.insert(i.url.clone())));
    }
    items.sort_by_key(|i| !i.still() && i.width.max(i.height) < 3840);
    items
}

/// Without what is too old, and without what a wrong clock has written.
fn remembered(memory: &Path) -> BTreeMap<String, Known> {
    drift_common::wait_for(memory);
    let mut all: BTreeMap<String, Known> = fs::read(memory).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    all.retain(|_, k| now().checked_sub(k.at).is_some_and(|age| age < OLDEST));
    all
}

/// Two changes at the same moment would lose one of them.
static TURN: Mutex<()> = Mutex::new(());

/// The file is read each time and not kept in the memory, because Drift runs all day and searches once a week.
fn remember(memory: &Path, key: String, page: &Page) {
    let _turn = TURN.lock().unwrap();
    let mut all = remembered(memory);
    all.insert(key, Known { at: now(), items: page.items.clone(), more: page.more });
    while all.len() > 60 {
        let oldest = all.iter().min_by_key(|(_, k)| k.at).map(|(key, _)| key.clone());
        oldest.and_then(|key| all.remove(&key));
    }
    save(memory, &all);
}

/// A source is gone, and so are its answers.
pub fn forget(memory: &Path, source: &str) {
    let _turn = TURN.lock().unwrap();
    let mut all = remembered(memory);
    all.retain(|key, _| !key.starts_with(&format!("{source}:")));
    save(memory, &all);
}

fn save(memory: &Path, all: &BTreeMap<String, Known>) {
    if let Ok(text) = serde_json::to_vec(all) {
        let tmp = memory.with_extension("tmp");
        let _ = fs::write(&tmp, text).and_then(|_| fs::rename(tmp, memory));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::answers;
    use std::path::PathBuf;

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("drift-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("found.json")
    }

    fn page(ids: &[&str], width: u32) -> Page {
        let item = |id: &&str| Item { id: id.to_string(), url: format!("https://x/{id}"), ext: "mp4".into(), width, height: width / 16 * 9, ..Default::default() };
        Page { items: ids.iter().map(item).collect(), more: false, poor: false }
    }

    fn job(name: &str, after: u64, answer: Result<Page, String>) -> Job {
        let ask = move |_| {
            thread::sleep(Duration::from_millis(after));
            answer
        };
        Job { key: name.into(), name: name.into(), behind: name.starts_with("Wikimedia"), ask: Box::new(ask), limit: LIMIT }
    }

    fn ids(found: &Found) -> Vec<&str> {
        found.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn sources_take_turns_and_one_failure_does_not_hide_the_rest() {
        let jobs = vec![job("A", 0, Ok(page(&["a1", "a2", "a3"], 3840))), job("B", 0, Err("Down".into())), job("C", 0, Ok(page(&["b1", "a2"], 3840)))];
        let found = gather(&file("turns"), jobs, LIMIT).unwrap();
        assert_eq!((ids(&found), found.problem.as_str()), (vec!["a1", "b1", "a2", "a3"], "Down"), "nothing twice");
        let small = vec![job("D", 0, Ok(page(&["s1", "s2"], 2560))), job("E", 0, Ok(page(&["l1"], 3840)))];
        assert_eq!(ids(&gather(&file("size"), small, LIMIT).unwrap()), ["l1", "s1", "s2"], "4K comes first");
        let videos = vec![job("Pixabay", 0, Ok(page(&["p1", "p2"], 2560))), job("Wikimedia", 0, Ok(page(&["w1", "p1"], 3840)))];
        assert_eq!(ids(&gather(&file("behind"), videos, LIMIT).unwrap()), ["p1", "p2", "w1"], "the weaker ones come last, also when they are larger");
        assert_eq!(gather(&file("down"), vec![job("F", 0, Err("Down".into()))], LIMIT).unwrap_err(), "Down");
        let both = vec![job("G", 0, Err("Down".into())), job("H", 0, Err(OFFLINE.into()))];
        assert_eq!(gather(&file("off"), both, LIMIT).unwrap_err(), OFFLINE);
        let none = gather(&file("none"), vec![job("I", 0, Ok(page(&[], 1)))], LIMIT).unwrap();
        assert!(none.items.is_empty() && none.problem.is_empty(), "nothing found is no mistake");
    }

    #[test]
    fn a_slow_source_does_not_hold_up_the_others_and_its_late_answer_is_there_next_time() {
        let memory = file("slow");
        let limit = Duration::from_millis(300);
        let start = Instant::now();
        let found = gather(&memory, vec![job("Fast", 0, Ok(page(&["f"], 3840))), job("Slow", 900, Ok(page(&["s"], 3840)))], limit).unwrap();
        assert!(start.elapsed() < Duration::from_millis(700));
        assert_eq!((ids(&found), found.problem.as_str()), (vec!["f"], "Slow did not answer. Try again in a moment."));
        thread::sleep(Duration::from_millis(900));
        let found = gather(&memory, vec![job("Fast", 0, Err("asked again".into())), job("Slow", 0, Err("asked again".into()))], limit).unwrap();
        assert_eq!((ids(&found), found.problem.as_str()), (vec!["f", "s"], ""), "from the memory");
        // Nobody has anything yet: then it waits twice as long.
        let found = gather(&memory, vec![job("Other", 450, Ok(page(&["o"], 3840)))], limit).unwrap();
        assert_eq!(ids(&found), ["o"]);
        // The window is full: nobody waits for what comes behind, and nobody hears that it is late.
        let many: Vec<String> = (0..FULL).map(|n| format!("m{n}")).collect();
        let many = page(&many.iter().map(String::as_str).collect::<Vec<_>>(), 3840);
        let start = Instant::now();
        let found = gather(&file("full"), vec![job("Many", 0, Ok(many)), job("Wikimedia", 900, Ok(page(&["w"], 3840)))], LIMIT).unwrap();
        assert!(start.elapsed() < Duration::from_millis(700));
        assert_eq!((found.items.len(), found.problem.as_str()), (FULL, ""));
    }

    #[test]
    fn what_was_seen_before_is_there_at_once_and_the_new_answer_the_next_time() {
        let memory = file("days");
        let known = |at: u64, id: &str| Known { at, items: page(&[id], 3840).items, more: true };
        let all = [("A", known(now() - DAY / 2, "a")), ("B", known(now() - 29 * DAY, "b")), ("C", known(now() - 31 * DAY, "c")), ("D", known(now() + DAY, "d")), ("own-1:x", known(now() - 2 * DAY, "o"))];
        let all: BTreeMap<String, Known> = all.map(|(key, k)| (key.to_string(), k)).into();
        fs::write(&memory, serde_json::to_vec(&all).unwrap()).unwrap();
        let start = Instant::now();
        let jobs = vec![job("A", 0, Ok(page(&["asked"], 3840))), job("B", 900, Ok(page(&["new"], 3840)))];
        let found = gather(&memory, jobs, LIMIT).unwrap();
        assert!(start.elapsed() < Duration::from_millis(700), "nobody waits for a slow source: {:?}", start.elapsed());
        assert_eq!((ids(&found), found.more, found.problem.as_str()), (vec!["a", "b"], true, ""));
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(remembered(&memory)["A"].items[0].id, "a", "younger than a day: nobody asks");
        assert_eq!(ids(&gather(&memory, vec![job("B", 0, Err("asked again".into()))], LIMIT).unwrap()), ["new"]);
        // The links of an own source can be dead after a day: it is asked first, and the old answer only helps out.
        fs::write(&memory, serde_json::to_vec(&all).unwrap()).unwrap();
        assert_eq!(ids(&gather(&memory, vec![job("own-1:x", 0, Err("Down".into()))], LIMIT).unwrap()), ["o"]);
        assert_eq!(ids(&gather(&memory, vec![job("own-1:x", 0, Ok(page(&["living"], 3840)))], LIMIT).unwrap()), ["living"]);
        assert_eq!(remembered(&memory).into_keys().collect::<Vec<_>>(), ["A", "B", "own-1:x"], "after 30 days it is gone, and what a wrong clock wrote too");
        for name in ["C", "D"] {
            fs::write(&memory, serde_json::to_vec(&all).unwrap()).unwrap();
            assert_eq!(gather(&memory, vec![job(name, 0, Err("Down".into()))], LIMIT).unwrap_err(), "Down");
        }
        // Drift 0.4.0 wrote it in another way, and a file can break. It is only a memory.
        for text in [r#"{"2k|sea||0|":[1,[{"id":"x"}]]}"#, r#"{"A":{"at":1,"it"#, ""] {
            fs::write(&memory, text).unwrap();
            assert!(remembered(&memory).is_empty());
            assert_eq!(ids(&gather(&memory, vec![job("A", 0, Ok(page(&["n"], 3840)))], LIMIT).unwrap()), ["n"]);
            assert_eq!(remembered(&memory).len(), 1, "and it begins again");
        }
    }

    /// Like a program that looks for viruses.
    #[test]
    fn a_memory_that_another_program_holds_for_a_moment_is_not_lost() {
        use std::os::windows::fs::OpenOptionsExt;
        let memory = file("held");
        remember(&memory, "A".into(), &page(&["a"], 3840));
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&memory).unwrap();
        let end = thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            drop(held);
        });
        remember(&memory, "B".into(), &page(&["b"], 3840));
        end.join().unwrap();
        assert_eq!(remembered(&memory).into_keys().collect::<Vec<_>>(), ["A", "B"]);
    }

    #[test]
    fn the_memory_holds_no_key_and_nothing_of_a_source_that_is_gone() {
        let memory = file("key");
        let wish = Wish { words: "sea".into(), page: 1, ..Default::default() };
        let film = |link: &str| (200, serde_json::json!([{"id": 1, "width": 3840, "height": 2160, "url": link}]).to_string());
        let (api, _) = answers(vec![film("https://x.com/v.mp4?key=a%2FSECRET"), film("https://x.com/v.mp4")]);
        let own = Source::own("own-1", &format!("{api}?q={{query}}"), "X-Api-Key: a/SECRET").unwrap();
        for (kept, turn) in [(false, "with the key in the link"), (true, "without it")] {
            assert_eq!(search(&memory, "http://127.0.0.1:9/", std::slice::from_ref(&own), &wish).unwrap().items.len(), 1, "{turn}");
            let text = fs::read_to_string(&memory).unwrap_or_default();
            assert!(!text.contains("SECRET") && text.contains("x.com") == kept, "{turn}: {text}");
        }
        remember(&memory, "commons|Live".into(), &page(&["c"], 3840));
        forget(&memory, "own-1");
        assert_eq!(remembered(&memory).into_keys().collect::<Vec<_>>(), ["commons|Live"]);
    }

    #[test]
    fn words_for_a_search_engine_are_only_words() {
        assert_eq!(clean("  4K Wallpaper: Northern Lights!  "), "northern lights");
        assert_eq!(clean("-rain incategory:\"x\" (sea|sky)"), "rain incategory x sea sky");
        assert_eq!(clean("rock-n-roll"), "rock-n-roll");
        assert_eq!(clean("4k"), "", "then it is the best of everything");
    }

    /// Real searches, to look at. DRIFT_LOOK="still|wide|1|Nature|": kind, shape, page, topic, words. Writes the answer beside DRIFT_OUT.
    #[test]
    #[ignore]
    fn look_for_real() {
        let (look, out) = (std::env::var("DRIFT_LOOK").unwrap(), std::env::var("DRIFT_OUT").unwrap());
        let part: Vec<&str> = look.split('|').collect();
        let wish = Wish {
            kind: if part[0] == "still" { Kind::Still } else { Kind::Live },
            tall: part[1] == "tall",
            page: part[2].parse().unwrap(),
            topic: part[3].into(),
            words: part[4].into(),
        };
        // The key of the person stays in this program and goes only to its own website.
        let key = std::env::var("DRIFT_WITH_KEY").ok().and_then(|_| keyring::Entry::new("Drift", "pixabay").ok()?.get_password().ok());
        let sources: Vec<Source> = key.and_then(|k| Source::known("pixabay", &k)).into_iter().collect();
        let start = Instant::now();
        let found = search(&file(&format!("real-{}", now())), crate::sources::COMMONS, &sources, &wish);
        let took = start.elapsed();
        match found {
            Ok(f) => {
                println!("LOOK {look}: {} found in {took:.1?}, more {}, problem {:?}", f.items.len(), f.more, f.problem);
                let all: Vec<_> = f.items.iter().map(|i| serde_json::json!({"name": crate::names::name(i), "thumb": i.thumb, "url": i.url, "id": i.id, "w": i.width, "h": i.height, "s": i.seconds, "title": i.title})).collect();
                fs::write(out, serde_json::to_vec(&all).unwrap()).unwrap();
            }
            Err(e) => println!("LOOK {look}: {e} after {took:.1?}"),
        }
    }
}
