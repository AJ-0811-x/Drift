//! What the free widgets made of words show: your agents, the limits of Claude and the next meetings. The island reads all of it already and tells it
//! here. Only what it does not read, because the person turned it off there, the dock reads itself, and with the same code. What plays and the timer are
//! only known to the island, and the battery only to the dock.
use crate::{
    island,
    signs::{text, time},
};
use drift_common::changes::wide;
use drift_island::{Agent, Calendar, Does, Limits, Meeting, Running, Song, Told, COVER};
use std::{
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, OnceLock, PoisonError,
    },
    thread::{sleep, Builder},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::{GetDateFormatEx, GetLocaleInfoEx, LOCALE_SMONTHDAY},
    System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime},
};

const MINUTE: u64 = 60_000;
pub const DAY: u64 = 86_400_000;
/// How often the island is asked. Its answer is an empty line when nothing is new.
const EVERY: Duration = Duration::from_secs(2);
/// How soon and how often it is asked after somebody pressed a button on a widget.
const QUICK: (Duration, u32) = (Duration::from_millis(250), 5);
/// So many times the island may give no answer, because it starts anew, before the dock reads for itself.
const AWAY: u32 = 3;
/// How often it looks which calendars are saved. They are in the password store of Windows.
const CALENDARS: Duration = Duration::from_secs(60);
/// So many times nobody may know of agents. Then T3 Code is not on this computer.
const NOBODY: u32 = 6;
/// So long meetings stay that nobody could read again.
const OLD: u64 = DAY / 2;
/// From 1601, where Windows begins to count, to 1970.
const SINCE_1601: u64 = 11_644_473_600_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    /// None until somebody read them.
    pub agents: Option<Vec<Agent>>,
    /// The 5 hours and the week.
    pub limits: Limits,
    /// Until tomorrow evening. None without a calendar that can be read.
    pub meetings: Option<Vec<Meeting>>,
    /// A calendar is saved, also when it could not be read yet.
    pub calendar: bool,
    /// In ms since 1970, on the full minute.
    pub now: u64,
    /// The person's Windows writes 13:00 and not 1:00 PM.
    pub long: bool,
    /// What plays, for the widget of it. None when nothing does.
    pub music: Option<Arc<Song>>,
    /// The one timer: the island and every widget show the same.
    pub timer: Option<Running>,
    /// None in a computer without a battery.
    pub power: Option<Power>,
    /// The island is off, so nobody knows what plays or runs.
    pub away: bool,
    /// The clock for what runs, in ms since 1970. Who shows the news sets it: the reader leaves it at 0, or its news would be new every time.
    pub tick: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Power {
    pub percent: u8,
    pub plugged: bool,
    /// About so many minutes are left. None while Windows does not know it.
    pub left: Option<u32>,
    pub saver: bool,
}

/// What Windows says of the battery.
pub fn power() -> Option<Power> {
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    (unsafe { GetSystemPowerStatus(&mut s) } != 0 && s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then(|| {
        let plugged = s.ACLineStatus == 1;
        let left = (!plugged && s.BatteryLifeTime != u32::MAX).then(|| about(s.BatteryLifeTime / 60));
        Power { percent: s.BatteryLifePercent, plugged, left, saver: s.SystemStatusFlag == 1 }
    })
}

/// The guess of Windows jumps by minutes. So it is told in steps of 5 minutes, and from an hour on in hours.
fn about(minutes: u32) -> u32 {
    if minutes < 55 { ((minutes + 2) / 5 * 5).max(5) } else { (minutes + 30) / 60 * 60 }
}

/// What the island said last, and whether it gave an answer since somebody looked.
static TOLD: Mutex<(Option<Told>, bool)> = Mutex::new((None, false));
static LAST: Mutex<Option<Arc<News>>> = Mutex::new(None);

/// A line of the island.
pub fn heard(line: &str) {
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if !line.is_empty() {
        told.0 = serde_json::from_str(line).ok();
    }
    told.1 = true;
}

/// The news of the island, when it gave an answer since the last look.
fn answer() -> Option<Told> {
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::take(&mut told.1).then(|| told.0.clone()).flatten()
}

pub fn last() -> Option<Arc<News>> {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// How many readers there were. The newest one alone says what the island has to read.
static READERS: AtomicU32 = AtomicU32::new(0);

/// A reader ends. When no newer one came in its place, nobody wants to know any more what plays.
fn ends(own: u32, readers: &AtomicU32, songs: impl FnOnce(bool) -> bool) {
    if readers.load(Ordering::SeqCst) == own {
        songs(false);
    }
}

/// Reads as long as it is there. `wants`: what Claude does, the calendars, what plays, and the timer or the battery.
pub struct Reader {
    pub wants: [bool; 4],
    seen: bool,
    /// Whether somebody sees the widgets. The reader ends with it.
    sees: Sender<bool>,
}

/// Waits until it is time to ask again. While nobody sees the widgets, nobody is asked. Some(true): somebody pressed a button, so news come soon.
/// None: nothing wants the news any more.
fn pause(sees: &Receiver<bool>, seen: &mut bool, most: Duration) -> Option<bool> {
    loop {
        let new = if *seen { sees.recv_timeout(most) } else { sees.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match new {
            Ok(new) => {
                let was = std::mem::replace(seen, new);
                if new {
                    return Some(was);
                }
            }
            Err(RecvTimeoutError::Timeout) => return Some(false),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// What the dock reads itself.
#[derive(Default)]
struct Own {
    claude: Option<(Vec<Agent>, Limits)>,
    meetings: Option<Vec<Meeting>>,
}

impl Reader {
    pub fn new(wants: [bool; 4]) -> Reader {
        let (sees, told_seen) = channel();
        let own_number = READERS.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = Builder::new().name("news".into()).spawn(move || {
            let own = Arc::new(Mutex::new(Own::default()));
            let saved = || if wants[1] { drift_island::calendars() } else { vec![] };
            let (mut claude, mut calendar, mut names, mut looked, mut seen) = (None, None, saved(), Instant::now(), true);
            let mut news = last().map_or_else(News::default, |n| (*n).clone());
            let (mut silent, mut nobody, mut read, mut quick) = (0, 0, drift_common::now(), 0);
            loop {
                let runs = island::news(wants[2]);
                sleep(Duration::from_millis(200)); // for the answer
                let told = answer().filter(|_| runs);
                silent = if told.is_some() { 0 } else { silent + (quick == 0) as u32 };
                let [agents, meetings] = mine([wants[0], wants[1]], told.as_ref().map(|t| t.reads), silent);
                if !agents {
                    claude = None;
                    own.lock().unwrap_or_else(PoisonError::into_inner).claude = None;
                } else if claude.is_none() {
                    let own = own.clone();
                    claude = Some(drift_island::read_claude(move |all, limits| own.lock().unwrap_or_else(PoisonError::into_inner).claude = Some((all, limits))));
                }
                // One that was added or removed in the settings is read from now on.
                let now = if looked.elapsed() < CALENDARS {
                    names.clone()
                } else {
                    looked = Instant::now();
                    saved()
                };
                if now != names {
                    news.meetings = None;
                }
                if !meetings || now != names {
                    (calendar, names) = (None, now);
                    own.lock().unwrap_or_else(PoisonError::into_inner).meetings = None;
                }
                if meetings && calendar.is_none() {
                    let own = own.clone();
                    calendar = Some(Calendar::telling(Box::new(move |all| own.lock().unwrap_or_else(PoisonError::into_inner).meetings = all)));
                }
                news.calendar = !names.is_empty();
                let time = drift_common::now();
                news.runs(told.as_ref(), silent);
                news.power = if wants[3] { power() } else { None };
                let knows = news.take(told, [agents, meetings], &own.lock().unwrap_or_else(PoisonError::into_inner));
                nobody = if knows[0] { 0 } else { nobody + 1 };
                if nobody >= NOBODY {
                    (news.agents, news.limits) = (Some(vec![]), [None; 2]);
                }
                if knows[1] {
                    read = time;
                } else if !news.calendar || time > read + OLD {
                    news.meetings = None;
                }
                news.now = time / MINUTE * MINUTE;
                news.long = long();
                let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
                if last.as_deref() != Some(&news) {
                    *last = Some(Arc::new(news.clone()));
                }
                drop(last);
                // The clock goes on with the minute, not up to two seconds later.
                let most = if quick > 0 { QUICK.0 } else { EVERY };
                quick = match pause(&told_seen, &mut seen, most.min(Duration::from_millis(MINUTE - drift_common::now() % MINUTE + 5))) {
                    Some(true) => QUICK.1,
                    Some(false) => quick.saturating_sub(1),
                    None => break,
                };
            }
            ends(own_number, &READERS, island::news);
        });
        Reader { wants, seen: true, sees }
    }

    pub fn seen(&mut self, seen: bool) {
        if std::mem::replace(&mut self.seen, seen) != seen {
            _ = self.sees.send(seen);
        }
    }

    /// Somebody pressed a button: what comes of it should be there at once.
    pub fn soon(&self) {
        if self.seen {
            _ = self.sees.send(true);
        }
    }
}

/// What the dock has to read itself, when the island reads `reads`. None: it gave no answer, and this is the `silent`th time.
fn mine(wants: [bool; 2], reads: Option<[bool; 2]>, silent: u32) -> [bool; 2] {
    let reads = reads.unwrap_or([silent < AWAY; 2]);
    [0, 1].map(|n| wants[n] && !reads[n])
}

impl News {
    /// What plays and the timer. They stay while the island gives no answer, until it counts as off.
    fn runs(&mut self, told: Option<&Told>, silent: u32) {
        if let Some(told) = told {
            self.timer = told.timer;
            if self.music.as_deref() != told.song.as_ref() {
                self.music = told.song.clone().map(Arc::new);
            }
        }
        self.away = silent >= AWAY;
        if self.away {
            (self.music, self.timer) = (None, None);
        }
    }

    /// What nobody knows at this moment stays as it was. Gives back whether somebody knows the agents, and the meetings.
    fn take(&mut self, told: Option<Told>, mine: [bool; 2], own: &Own) -> [bool; 2] {
        let (claude, meetings) = told.map_or((None, None), |t| (t.agents.map(|all| (all, t.limits)), t.meetings));
        let claude = if mine[0] { own.claude.clone() } else { claude };
        let meetings = if mine[1] { own.meetings.clone() } else { meetings };
        let knows = [claude.is_some(), meetings.is_some()];
        if let Some((agents, limits)) = claude {
            (self.agents, self.limits) = (Some(agents), limits);
        }
        if meetings.is_some() {
            self.meetings = meetings;
        }
        knows
    }

    /// Invented, for the pictures in the library: nothing of the person has to be read for them.
    pub fn sample(long: bool) -> News {
        const AT: fn([u16; 3]) -> u64 = |[day, hour, minute]| {
            let (mut utc, mut file) = unsafe { (std::mem::zeroed(), FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }) };
            let local = SYSTEMTIME { wYear: 2026, wMonth: 5, wDayOfWeek: 0, wDay: day, wHour: hour, wMinute: minute, wSecond: 0, wMilliseconds: 0 };
            unsafe { TzSpecificLocalTimeToSystemTime(null(), &local, &mut utc) };
            unsafe { SystemTimeToFileTime(&utc, &mut file) };
            (((file.dwHighDateTime as u64) << 32 | file.dwLowDateTime as u64) / 10_000).saturating_sub(SINCE_1601)
        };
        let now = AT([14, 14, 40]);
        let agent = |name: &str, title: &str, does: Does, since: u64| Agent { id: format!("{name}{since}"), name: name.into(), title: title.into(), does, since, seen: false };
        let recipes = "Sort the recipes by season";
        let agents = vec![
            agent("Bakery website", "Which photo goes on top?", Does::Needs, now - 3 * MINUTE),
            agent("Garden planner", "Watering plan from the weather report", Does::Works, now - 74 * MINUTE),
            agent("Recipe book", recipes, Does::Works, now - 6 * MINUTE),
            agent("Recipe book", recipes, Does::Works, now - 5 * MINUTE),
            agent("Recipe book", recipes, Does::Works, now - 4 * MINUTE),
            agent("Photo archive", "Find photos that are there twice", Does::Done, now - 20 * MINUTE),
            agent("Photo archive", "Name the places", Does::Done, now - 30 * MINUTE),
        ];
        let meeting = |title: &str, start, end| Meeting { title: title.into(), start: AT(start), end: AT(end), join: None };
        let meetings = vec![
            meeting("Garden meeting", [14, 15, 0], [14, 15, 45]),
            meeting("Call with the bakery", [14, 16, 30], [14, 17, 0]),
            meeting("Choir practice", [14, 18, 0], [14, 19, 30]),
            meeting("Dentist", [15, 9, 30], [15, 10, 0]),
            meeting("Book club, plan for the summer", [15, 14, 0], [15, 15, 0]),
        ];
        let limits = [Some((54, AT([14, 16, 30]) / 1000)), Some((66, AT([19, 9, 0]) / 1000))];
        let timer = Some(Running { end: now + 252_000, paused: None, whole: 300_000 });
        let power = Some(Power { percent: 80, plugged: false, left: Some(180), saver: false });
        News { agents: Some(agents), limits, meetings: Some(meetings), calendar: true, now, long, music: Some(evening(now)), timer, power, away: false, tick: now }
    }
}

/// An invented song with an invented picture: the sun over a lake. Made once, because the library asks for it again and again.
fn evening(now: u64) -> Arc<Song> {
    static SONG: OnceLock<Arc<Song>> = OnceLock::new();
    let paint = |n: i32| {
        let [x, y] = [n % COVER, n / COVER].map(|v| v as f32 / COVER as f32);
        let mix = |a: [f32; 3], b: [f32; 3], part: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * part);
        let sky = mix([62.0, 64.0, 128.0], [247.0, 166.0, 112.0], (y / 0.62).min(1.0));
        let sun = ((x - 0.64).powi(2) + (y - 0.44).powi(2)).sqrt() < 0.13;
        let glitter = (x - 0.64).abs() < 0.02 + (y - 0.62) * 0.3 && (y * 28.0) as i32 % 2 == 0;
        let [r, g, b] = match (y > 0.62, sun, glitter) {
            (false, true, _) => [255.0, 236.0, 196.0],
            (false, ..) => sky,
            (true, _, true) => [250.0, 196.0, 140.0],
            (true, ..) => mix([126.0, 92.0, 126.0], [34.0, 40.0, 82.0], (y - 0.62) / 0.38),
        };
        0xff00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
    };
    let cover = || (0..COVER * COVER).map(paint).collect();
    let song = || Song { title: "Evening by the lake".into(), artist: "The Paper Boats".into(), playing: true, at: 84_000, told: now, length: 230_000, rate: 1.0, can: [true; 3], cover: cover() };
    SONG.get_or_init(|| song().into()).clone()
}

/// Whether the person's Windows writes 13:00.
pub fn long() -> bool {
    let one = SYSTEMTIME { wYear: 2026, wMonth: 5, wDayOfWeek: 4, wDay: 14, wHour: 13, wMinute: 0, wSecond: 0, wMilliseconds: 0 };
    time(&one).contains("13")
}

/// This time where the person is.
pub fn local(ms: u64) -> SYSTEMTIME {
    let ticks = (ms + SINCE_1601) * 10_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    unsafe {
        let (mut utc, mut here) = std::mem::zeroed();
        FileTimeToSystemTime(&file, &mut utc);
        SystemTimeToTzSpecificLocalTime(null(), &utc, &mut here);
        here
    }
}

/// Where the person is, counted from any day. Not in hours, because a day has 23 or 25 of them when the clock changes.
fn day(ms: u64) -> u64 {
    let SYSTEMTIME { wYear, wMonth, wDay, .. } = local(ms);
    let mut file = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe { SystemTimeToFileTime(&SYSTEMTIME { wYear, wMonth, wDay, ..std::mem::zeroed() }, &mut file) };
    ((file.dwHighDateTime as u64) << 32 | file.dwLowDateTime as u64) / 10_000 / DAY
}

pub fn same_day(a: u64, b: u64) -> bool {
    day(a) == day(b)
}

/// `a` is on the day after `b`.
pub fn next_day(a: u64, b: u64) -> bool {
    day(a) == day(b) + 1
}

/// "16:30" or "4:30 PM".
pub fn hour(ms: u64, long: bool) -> String {
    let SYSTEMTIME { wHour: h, wMinute: m, .. } = local(ms);
    if long { format!("{h:02}:{m:02}") } else { format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" }) }
}

/// In the person's own language: "dddd" is the day of the week, "ddd" the short one, and "" the day and the month.
pub fn date(at: &SYSTEMTIME, how: &str) -> String {
    // Windows has a flag for the day and the month, but refuses it here (26H2).
    let format = if how.is_empty() { text(|buf, size| unsafe { GetLocaleInfoEx(null(), LOCALE_SMONTHDAY, buf, size) }) } else { how.into() };
    text(|buf, size| unsafe { GetDateFormatEx(null(), 0, at, wide(&format).as_ptr(), buf, size, null_mut()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_read_twice() {
        let (soon, late) = (AWAY - 1, AWAY);
        assert_eq!(mine([true, true], Some([true, true]), soon), [false, false], "the island reads both");
        assert_eq!(mine([true, true], Some([false, true]), soon), [true, false], "agents are off in the island");
        assert_eq!(mine([false, true], Some([false, false]), soon), [false, true], "only what a widget wants");
        assert_eq!(mine([true, true], None, soon), [false, false], "it may only start anew");
        assert_eq!(mine([true, true], None, late), [true, true], "the island is off");
    }

    #[test]
    fn nobody_is_asked_while_nobody_sees_it() {
        let (sees, heard) = channel();
        let (mut seen, short) = (true, Duration::from_millis(1));
        assert!(pause(&heard, &mut seen, short) == Some(false) && seen, "again and again");
        sees.send(true).unwrap();
        assert_eq!(pause(&heard, &mut seen, Duration::from_secs(9)), Some(true), "somebody pressed a button");
        sees.send(false).unwrap();
        let away = std::thread::spawn(move || (pause(&heard, &mut seen, Duration::from_secs(1)), seen, heard));
        sleep(Duration::from_millis(1500));
        assert!(!away.is_finished(), "it waits until somebody sees it");
        sees.send(true).unwrap();
        let (goes, mut seen, heard) = away.join().unwrap();
        assert!(goes == Some(false) && seen);
        sees.send(false).unwrap();
        drop(sees);
        assert_eq!(pause(&heard, &mut seen, short), None, "it ends although nobody sees it");
    }

    #[test]
    fn only_the_last_reader_tells_the_island_that_nobody_wants_songs() {
        let (readers, mut told) = (AtomicU32::new(2), vec![]);
        for own in [1, 2] {
            ends(own, &readers, |wants| {
                told.push((own, wants));
                true
            });
        }
        assert_eq!(told, [(2, false)]);
    }

    #[test]
    fn what_the_island_says_goes_first_and_old_news_stay_while_nobody_knows() {
        let News { agents, limits, meetings, .. } = News::sample(true);
        let told = Told { reads: [true, true], agents: agents.clone(), limits, meetings: meetings.clone(), ..Told::default() };
        let told: Told = serde_json::from_str(&serde_json::to_string(&told).unwrap()).unwrap();
        let mut news = News::default();
        news.take(Some(told), [false, false], &Own::default());
        assert_eq!((&news.agents, news.limits, &news.meetings), (&agents, limits, &meetings), "it comes over as it was");
        news.take(None, [false, false], &Own::default());
        assert_eq!(news.agents, agents);
        news.take(None, [true, false], &Own { claude: Some((vec![], [None; 2])), meetings: None });
        assert_eq!((&news.agents, news.limits, &news.meetings), (&Some(vec![]), [None; 2], &meetings));
        // An island that has only begun knows nothing yet. That is not "nobody".
        news.take(Some(Told { reads: [true, true], agents, ..Told::default() }), [false, false], &Own::default());
        let knows = news.take(Some(Told { reads: [true, true], ..Told::default() }), [false, false], &Own::default());
        assert_eq!((knows, news.agents.map(|a| a.len()), news.meetings), ([false, false], Some(7), meetings));
    }

    #[test]
    fn what_plays_stays_until_the_island_counts_as_off() {
        let sample = News::sample(true);
        let told = Told { timer: sample.timer, song: sample.music.as_deref().cloned(), ..Told::default() };
        let told: Told = serde_json::from_str(&serde_json::to_string(&told).unwrap()).unwrap();
        let mut news = News::default();
        news.runs(Some(&told), 0);
        assert_eq!((&news.music, news.timer, news.away), (&sample.music, sample.timer, false));
        let first = news.music.clone().unwrap();
        news.runs(Some(&told), 0);
        assert!(Arc::ptr_eq(&first, news.music.as_ref().unwrap()), "the same song is no news");
        news.runs(None, AWAY - 1);
        assert!(news.music.is_some() && news.timer.is_some() && !news.away, "it may only start anew");
        news.runs(None, AWAY);
        assert!(news.music.is_none() && news.timer.is_none() && news.away);
        news.runs(Some(&Told::default()), 0);
        assert!(news.music.is_none() && !news.away, "nothing plays");
    }

    #[test]
    fn what_is_left_is_told_in_steps() {
        assert_eq!([0, 3, 12, 13, 54, 55, 89, 90, 400].map(about), [5, 5, 10, 15, 55, 60, 60, 120, 420]);
    }

    #[test]
    fn an_empty_line_says_the_same_as_before_and_no_line_says_nothing() {
        let told = Told { reads: [true, false], agents: Some(vec![]), ..Told::default() };
        heard(&serde_json::to_string(&told).unwrap());
        assert_eq!(answer(), Some(told.clone()));
        assert_eq!(answer(), None, "it hangs");
        heard("");
        assert_eq!(answer(), Some(told));
        heard("{\"broken");
        assert_eq!(answer(), None);
    }

    #[test]
    fn times_are_those_of_the_person() {
        let now = News::sample(true).now;
        assert_eq!([hour(now, true), hour(now, false)], ["14:40", "2:40 PM"]);
        assert_eq!([hour(now - 14 * 60 * MINUTE, true), hour(now - 14 * 60 * MINUTE, false)], ["00:40", "12:40 AM"]);
        assert_eq!(local(now).wDayOfWeek, 4);
        assert!(same_day(now, now + 9 * 60 * MINUTE) && !same_day(now, now + 10 * 60 * MINUTE));
        assert!(next_day(now + 10 * 60 * MINUTE, now) && !next_day(now + 9 * 60 * MINUTE, now) && !next_day(now + 34 * 60 * MINUTE, now));
        assert!(next_day(now + 18 * DAY, now + 17 * DAY), "from May to June");
        let all = ["dddd", "ddd", ""].map(|how| date(&local(now), how));
        assert!(!all[0].is_empty() && all[1].len() <= all[0].len() && all[2].contains("14"), "{all:?}");
    }
}
