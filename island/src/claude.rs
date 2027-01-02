//! What Claude does in T3 Code: what its agents do, from T3's database, and how much of the week is left, from its usage file and its log folder.
//! Windows tells when the log folder changes. Only while there are agents it is looked at every few seconds, too. Everything there is only read.
mod agents;
mod team;
pub use agents::{invented, link, mark, Agent, Does};
pub use team::{look, made_up, Project};
#[cfg(test)]
pub use team::worst;

use std::{collections::HashMap, fs::File, io::*, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, sync::Arc, time::Duration};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use windows::core::{s, w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::*;

/// The 5 hours and the week: percent left, and when each starts new (seconds since 1970).
pub type Limits = [Option<(u8, u64)>; 2];

/// Rounded as T3 Code does it, so both show the same number.
fn left(used: f64) -> u8 {
    (100.0 - used.clamp(0.0, 100.0)).round() as u8
}

/// What a line of a log says about one of them.
fn limit(line: &str, name: &str) -> Option<(u8, u64)> {
    let used = line.split(&format!(r#""{name}":{{"utilization":"#)).nth(1)?;
    let (used, rest) = used.split_once(r#","resetsAt":"#)?;
    let used: f64 = used.parse().ok()?;
    Some((left(used * 100.0), rest.split([',', '}']).next()?.parse().ok()?))
}

/// The last that these lines say about both.
fn limits(text: &str) -> Limits {
    ["five_hour", "seven_day"].map(|name| text.lines().rev().find_map(|line| limit(line, name)))
}

/// The part of T3's file about Claude that is read. Everything else in it is passed over and never kept.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cache {
    usage_limits: Windows,
}

#[derive(serde::Deserialize)]
struct Windows {
    windows: Vec<Window>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    id: String,
    used_percent: Option<f64>,
    resets_at: Option<String>,
}

/// "2027-01-06T09:00:00.000Z" in seconds since 1970.
fn seconds(time: &str) -> Option<u64> {
    let n = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let at = crate::ical::day_of(n(0, 4)?, n(5, 7)?, n(8, 10)?) * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?;
    time.ends_with('Z').then_some(at)?.try_into().ok()
}

/// What T3 Code shows itself: it keeps the answer of Claude's usage page in a file.
#[derive(Default)]
struct Usage {
    /// The time and the length of the file when it was read.
    stamp: Option<(std::time::SystemTime, u64)>,
    limits: Limits,
}

impl Usage {
    fn read(file: &Path) -> Option<Limits> {
        let cache: Cache = serde_json::from_reader(BufReader::new(File::open(file).ok()?)).ok()?;
        let limit = |w: &Window| Some((left(w.used_percent?), seconds(w.resets_at.as_deref()?)?));
        Some(["five_hour", "seven_day"].map(|name| cache.usage_limits.windows.iter().find(|w| w.id == name).and_then(limit)))
    }

    /// Only those whose time still runs at `now`. The file is read again only when it changed.
    fn look(&mut self, file: &Path, now: u64) -> Limits {
        let stamp = std::fs::metadata(file).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp != self.stamp {
            *self = Usage { stamp, limits: Usage::read(file).unwrap_or_default() };
        }
        self.limits.map(|l| l.filter(|(_, new)| *new > now))
    }
}

/// What is missing in the first is taken from the second.
fn or([five, week]: Limits, old: Limits) -> Limits {
    [five.or(old[0]), week.or(old[1])]
}

fn logs(folder: &Path) -> Vec<(PathBuf, u64)> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    // The length from the open file: the one in the folder's list is late while the writer holds it.
    let length = |p: PathBuf| Some((std::fs::metadata(&p).ok()?.len(), p)).map(|(l, p)| (p, l));
    entries.map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "log")).filter_map(length).collect()
}

/// The full lines from `at` on, and where the next ones start.
fn lines(file: &Path, at: u64) -> Option<(String, u64)> {
    let mut f = File::open(file).ok()?;
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    bytes.truncate(bytes.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1));
    Some((String::from_utf8_lossy(&bytes).into_owned(), at + bytes.len() as u64))
}

/// A function of Windows' own SQLite.
unsafe fn sqlite<F>(name: PCSTR) -> Option<F> {
    let dll = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
    let found = GetProcAddress(dll, name)?;
    Some(std::mem::transmute_copy(&found))
}

/// The first column of the first row of T3's database, only read. `value` stands for ?1.
fn ask(database: &Path, question: PCSTR, value: &str) -> Option<String> {
    // Only while T3 has it open: else SQLite would make these two anew, and nothing of ours may write there.
    if !["-wal", "-shm"].iter().all(|end| Path::new(&format!("{}{end}", database.display())).exists()) {
        return None;
    }
    type Open = unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
    type Patience = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;
    type Prepare = unsafe extern "system" fn(*mut c_void, *const u8, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
    type Bind = unsafe extern "system" fn(*mut c_void, c_int, *const c_char, c_int, isize) -> c_int;
    type Step = unsafe extern "system" fn(*mut c_void) -> c_int;
    type Text = unsafe extern "system" fn(*mut c_void, c_int) -> *const c_char;
    const ONLY_READ: c_int = 1;
    const ROW: c_int = 100;
    let file = CString::new(database.to_str()?).ok()?;
    let bound = CString::new(value).ok()?;
    unsafe {
        let open: Open = sqlite(s!("sqlite3_open_v2"))?;
        let patience: Patience = sqlite(s!("sqlite3_busy_timeout"))?;
        let prepare: Prepare = sqlite(s!("sqlite3_prepare_v2"))?;
        let bind: Bind = sqlite(s!("sqlite3_bind_text"))?;
        let step: Step = sqlite(s!("sqlite3_step"))?;
        let text: Text = sqlite(s!("sqlite3_column_text"))?;
        let finish: Step = sqlite(s!("sqlite3_finalize"))?;
        let close: Step = sqlite(s!("sqlite3_close_v2"))?;
        let (mut db, mut row) = (std::ptr::null_mut(), std::ptr::null_mut());
        let copy = -1; // SQLite copies the text
        let fine = open(file.as_ptr(), &mut db, ONLY_READ, std::ptr::null()) == 0
            && patience(db, 200) == 0
            && prepare(db, question.0, -1, &mut row, std::ptr::null_mut()) == 0
            && bind(row, 1, bound.as_ptr(), -1, copy) == 0
            && step(row) == ROW;
        let answer = fine.then(|| text(row, 0)).filter(|t| !t.is_null()).map(|t| CStr::from_ptr(t).to_string_lossy().into_owned());
        finish(row);
        close(db);
        answer
    }
}

/// This chat, as the person's own list of projects (team.json) calls it. None when it is not there.
fn project(lists: &[PathBuf], chat: &str) -> Option<String> {
    let all: serde_json::Value = lists.iter().find_map(|list| std::fs::read(list).ok()).and_then(|text| serde_json::from_slice(&text).ok())?;
    let mut projects = all["managers"].as_array().into_iter().flatten().flat_map(|m| m["projects"].as_array().into_iter().flatten());
    projects.find(|p| p["chat"] == chat)?["name"].as_str().filter(|name| !name.trim().is_empty()).map(Into::into)
}

/// A process that runs. Its handle is signalled when it ends.
struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn ended(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) != WAIT_TIMEOUT }
    }
}

/// The running T3 Code, from the file it writes when it starts.
fn t3(userdata: &Path) -> Option<Process> {
    let file = userdata.join("server-runtime.json");
    let about: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    let written = std::fs::metadata(&file).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    alive(u32::try_from(about["pid"].as_u64()?).ok()?, written)
}

/// The process with this number, when it runs and is not younger than what was written about it (seconds since 1970).
fn alive(number: u32, written: u64) -> Option<Process> {
    unsafe {
        let process = Process(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, number).ok()?);
        let [mut begin, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        GetProcessTimes(process.0, &mut begin, &mut end, &mut kernel, &mut user).ok()?;
        let began = (((begin.dwHighDateTime as u64) << 32 | begin.dwLowDateTime as u64) / 10_000_000).saturating_sub(11_644_473_600);
        (!process.ended() && began <= written + 60).then_some(process) // a minute for a clock that was put right meanwhile
    }
}

/// Where T3 keeps its things, and the person's list of projects.
struct Places {
    userdata: PathBuf,
    database: PathBuf,
    /// The first of these that is there.
    lists: Vec<PathBuf>,
}

fn places() -> Option<Places> {
    let home = std::env::var_os("USERPROFILE")?;
    // In the settings folder, or beside the program, where the person can see it.
    let program = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let lists = [drift_common::data_dir(), program].into_iter().flatten().map(|d| d.join("team.json")).collect();
    let userdata = PathBuf::from(home).join(r".t3\userdata");
    Some(Places { database: userdata.join("statev2.sqlite"), userdata, lists })
}

/// T3 Code was used on this computer.
pub fn has_t3() -> bool {
    places().is_some_and(|p| p.userdata.exists())
}

/// Reads as long as the caller keeps what it gets.
pub fn watch(tell: impl Fn(Vec<Agent>, Limits) + Send + 'static) -> Arc<()> {
    let wanted = Arc::new(());
    let still = Arc::downgrade(&wanted);
    let _ = std::thread::Builder::new().name("claude".into()).spawn(move || {
        let places = places().filter(|p| p.userdata.exists())?;
        // Its logs may come only with the first chat, or go away for an update.
        while still.strong_count() > 0 {
            let _ = follow(&places, || still.strong_count() > 0, &tell);
            std::thread::sleep(AWAY);
        }
        Some(())
    });
    wanted
}

/// The limits from before the start: the last ones told, in the newest log that has them.
fn limits_before(logs: &HashMap<PathBuf, u64>) -> Limits {
    let mut newest: Vec<_> = logs.iter().map(|(p, end)| (std::fs::metadata(p).and_then(|m| m.modified()).ok(), p, *end)).collect();
    newest.sort_by(|a, b| b.0.cmp(&a.0));
    let mut found = [None; 2];
    for (_, p, end) in newest.into_iter().take(20) {
        if found.iter().all(Option::is_some) {
            break;
        }
        found = or(found, lines(p, end.saturating_sub(200_000)).map_or([None; 2], |l| limits(&l.0)));
    }
    found
}

/// Lines come in bursts, and the database is a little later than they are.
const BURST: Duration = Duration::from_millis(1500);
/// While there are agents. An answer, a look into a chat and the end of T3 Code change nothing in the logs.
const AGAIN: u32 = 5000;

/// Until it looks again for logs that are not there.
const AWAY: Duration = Duration::from_secs(30);

/// Until `wanted` says no. Then nothing more is read.
fn follow(places: &Places, wanted: impl Fn() -> bool, tell: impl Fn(Vec<Agent>, Limits)) -> Option<()> {
    let folder = places.userdata.join(r"logs\provider");
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // None when T3 Code has no logs yet.
    let changed = unsafe { FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, what) }.ok()?;
    let _closes = Closes(changed);
    let file = places.userdata.with_file_name("caches").join("claudeAgent.json");
    let mut usage = Usage::default();
    let mut read_to: HashMap<PathBuf, u64> = logs(&folder).into_iter().collect();
    let (mut used, mut agents) = (limits_before(&read_to), agents::Agents::default());
    // What the island was last told, so that it draws only for something new.
    let (mut told, mut new) = (None, true);
    loop {
        let time = drift_common::now();
        // The logs are behind the file: they count only where it says nothing.
        let now = (agents.look(places, time), or(usage.look(&file, time / 1000), used));
        if told.as_ref() != Some(&now) {
            tell(now.0.clone(), now.1);
            told = Some(now);
        }
        // Once more after something new: the database may not have had it yet.
        let quiet = !new && told.as_ref().is_some_and(|t| t.0.is_empty());
        let woke = unsafe { WaitForSingleObject(changed, if quiet { INFINITE } else { AGAIN }) };
        new = woke == WAIT_OBJECT_0;
        if !wanted() {
            return None;
        }
        if woke == WAIT_TIMEOUT {
            continue;
        }
        if !new {
            return None;
        }
        std::thread::sleep(BURST);
        unsafe { FindNextChangeNotification(changed) }.ok()?;
        for (file, end) in logs(&folder) {
            // A new file, or one that was rotated and is short again, is read from its start.
            let old = read_to.get(&file).copied().unwrap_or(0);
            let at = if old <= end { old } else { 0 };
            if end == at {
                continue;
            }
            // Never more than this at once: what is older is of no interest any more.
            let Some((text, next)) = lines(&file, at.max(end.saturating_sub(1_000_000))) else { continue };
            read_to.insert(file, next);
            used = or(limits(&text), used);
        }
    }
}

struct Closes(HANDLE);

impl Drop for Closes {
    fn drop(&mut self) {
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_comes_from_an_older_log_when_the_newest_has_none() {
        let folder = std::env::temp_dir().join(format!("drift-week-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("events.old.log"), "{\"five_hour\":{\"utilization\":0.1,\"resetsAt\":7},\"seven_day\":{\"utilization\":0.5,\"resetsAt\":9}}\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(folder.join("events.new.log"), "{\"five_hour\":{\"utilization\":0.2,\"resetsAt\":8}}\n").unwrap();
        let found = limits_before(&logs(&folder).into_iter().collect());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [Some((80, 8)), Some((50, 9))], "each from the newest log that has it");
    }

    #[test]
    fn the_log_tells_the_week() {
        assert_eq!(limits(r#"{"seven_day":{"utilization":0.85,"resetsAt":1}}"#), [None, Some((15, 1))]);
        let left = |used: &str| limits(&format!(r#"{{"seven_day":{{"utilization":{used},"resetsAt":1}}}}"#))[1].unwrap().0;
        assert_eq!(["0", "0.07", "0.505", "0.57", "0.994", "1", "1.2"].map(left), [100, 93, 50, 43, 1, 0, 0], "as in T3 Code");
        assert_eq!(limits(r#"{"text":"\"seven_day\":{\"utilization\":0.85"}"#), [None; 2], "quoted words are escaped");
    }

    /// Made up, in the form of T3's file.
    fn cache(five: &str, week: &str) -> String {
        let window = |id, used, new| format!(r#"{{"id":"{id}","label":"x","usedPercent":{used},"resetsAt":"{new}"}}"#);
        format!(r#"{{"models":[{{"id":"x"}}],"usageLimits":{{"checkedAt":"2027-01-01T00:00:00.000Z","windows":[{},{}]}},"version":"1"}}"#, window("five_hour", "11", five), window("seven_day", "51", week))
    }

    #[test]
    fn the_file_of_t3_wins_over_the_log() {
        let file = folder("usage").join("claudeAgent.json");
        let (now, log) = (1_800_000_000, [Some((90, 1_800_000_100)), Some((50, 1_800_000_200))]);
        let mut usage = Usage::default();
        let mut look = |now| or(usage.look(&file, now), log);
        assert_eq!(look(now), log, "no file: as the log says");
        std::fs::write(&file, cache("2027-01-15T09:00:00.000Z", "2027-01-20T09:00:00.000Z")).unwrap();
        let both = [Some((89, 1_800_003_600)), Some((49, 1_800_435_600))];
        assert_eq!(look(now), both, "51 used are 49 left");
        assert_eq!(look(now + 3600), [log[0], both[1]], "its 5 hours are over");
        std::fs::write(&file, &cache("2027-01-15T09:00:00.000Z", "2027-01-20T09:00:00.000Z")[..150]).unwrap();
        assert_eq!(look(now), log, "half written");
        std::fs::write(&file, cache("soon", "2027-01-20T09:00:00.000Z").replace("51", "50.5")).unwrap();
        assert_eq!(look(now), [log[0], Some((50, 1_800_435_600))], "no time, and a half");
        std::fs::write(&file, r#"{"usageLimits":null}"#).unwrap();
        assert_eq!(look(now), log);
        assert_eq!([seconds("1970-01-02T00:00:01Z"), seconds("2027-01-15T08:00:00.000+02:00"), seconds("")], [Some(86_401), None, None]);
    }

    /// Only the limits, to compare them with what T3 Code shows: cargo test -- --ignored --nocapture the_limits_on_this
    #[test]
    #[ignore]
    fn the_limits_on_this_computer() {
        let file = PathBuf::from(std::env::var("USERPROFILE").unwrap()).join(r".t3\caches\claudeAgent.json");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        println!("left: {:?}", Usage::default().look(&file, now));
    }

    pub fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("drift-claude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join(r"logs\provider")).unwrap();
        folder
    }

    type Close = unsafe extern "system" fn(*mut c_void) -> c_int;
    /// Closed when it is dropped.
    pub struct Db(*mut c_void, Close);

    impl Drop for Db {
        fn drop(&mut self) {
            unsafe { (self.1)(self.0) };
        }
    }

    impl Db {
        pub fn run(&self, what: PCSTR) {
            type Exec = unsafe extern "system" fn(*mut c_void, *const u8, *const c_void, *const c_void, *const c_void) -> c_int;
            let exec: Exec = unsafe { sqlite(s!("sqlite3_exec")) }.unwrap();
            assert_eq!(unsafe { exec(self.0, what.0, std::ptr::null(), std::ptr::null(), std::ptr::null()) }, 0);
        }
    }

    /// A made-up database that is open, as it is while T3 Code runs.
    pub fn database(file: &Path, make: PCSTR) -> Db {
        type Open = unsafe extern "system" fn(*const u8, *mut *mut c_void, c_int, *const c_char) -> c_int;
        let file = CString::new(file.to_str().unwrap()).unwrap();
        unsafe {
            let (open, close): (Open, Close) = (sqlite(s!("sqlite3_open_v2")).unwrap(), sqlite(s!("sqlite3_close_v2")).unwrap());
            let mut db = std::ptr::null_mut();
            assert_eq!(open(file.as_ptr().cast(), &mut db, 6, std::ptr::null()), 0);
            let db = Db(db, close);
            db.run(make);
            db
        }
    }

    #[test]
    fn only_a_project_of_the_persons_list_has_a_name() {
        let list = folder("list").join("team.json");
        std::fs::write(&list, r#"{"lead":{"name":"Lead","chat":"l"},"managers":[{"name":"Apps","chat":"m","projects":[{"name":"Drift","chat":"mcp:launch:a"}]}]}"#).unwrap();
        let lists = [PathBuf::from("not there"), list];
        assert_eq!([project(&lists, "mcp:launch:a"), project(&lists, "l"), project(&lists, "x")], [Some("Drift".into()), None, None]);
        assert_eq!(project(&lists[..1], "mcp:launch:a"), None);
    }

    #[test]
    fn a_question_of_a_t3_that_runs_no_more_does_not_count() {
        let userdata = folder("t3");
        assert!(t3(&userdata).is_none(), "no file");
        let file = userdata.join("server-runtime.json");
        std::fs::write(&file, format!(r#"{{"pid":{}}}"#, std::process::id())).unwrap();
        assert!(t3(&userdata).is_some());
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        File::options().write(true).open(&file).unwrap().set_modified(long_ago).unwrap();
        assert!(t3(&userdata).is_none(), "the number went to a younger program");
        let mut child = std::process::Command::new("cmd").args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::fs::write(&file, format!(r#"{{"pid":{}}}"#, child.id())).unwrap();
        let server = t3(&userdata).unwrap();
        assert!(!server.ended());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(server.ended() && t3(&userdata).is_none(), "killed");
    }

    /// The watcher itself, in a folder of its own: T3 Code comes, asks, is answered and ends.
    #[test]
    fn the_watcher_tells_what_is_new_and_ends_when_it_is_switched_off() {
        let home = folder(r"watch\userdata");
        let caches = home.with_file_name("caches");
        let _ = std::fs::remove_dir_all(&caches);
        std::fs::create_dir(&caches).unwrap();
        let database = home.join("statev2.sqlite");
        let db = self::database(&database, agents::TABLES);
        db.run(s!("INSERT INTO projection_projects VALUES ('p', 'Bread', '', NULL, NULL);
            INSERT INTO orchestration_v2_projection_threads VALUES ('a', 'p', 'Bake it', NULL, NULL, '{}');"));
        std::fs::write(home.join("server-runtime.json"), format!(r#"{{"pid":{}}}"#, std::process::id())).unwrap();
        let places = Places { userdata: home.clone(), database, lists: vec![] };
        let (send, heard) = std::sync::mpsc::channel();
        let wanted = Arc::new(());
        let still = Arc::downgrade(&wanted);
        let watcher = std::thread::spawn(move || follow(&places, || still.strong_count() > 0, |all, week| _ = send.send((all.iter().map(|a| (a.name.clone(), a.does)).collect::<Vec<_>>(), week))));
        let next = || heard.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(next(), (vec![], [None; 2]), "at once, so that nothing old stays");
        db.run(s!("INSERT INTO orchestration_v2_projection_runs VALUES ('a', 1, 'running', '2027-01-01T00:00:00.000Z', NULL, '{}');"));
        std::fs::write(home.join(r"logs\provider\events.a.log"), "{\"seven_day\":{\"utilization\":0.5,\"resetsAt\":9}}\n").unwrap();
        assert_eq!(next(), (vec![("Bread".into(), Does::Works)], [None, Some((50, 9))]));
        db.run(s!("INSERT INTO orchestration_v2_projection_runtime_requests VALUES ('a', 'pending', '2027-01-01T00:00:01.000Z');"));
        assert_eq!(next().0, [("Bread".into(), Does::Needs)], "without a line in the log");
        std::fs::write(caches.join("claudeAgent.json"), cache("2000-01-01T00:00:00.000Z", "2100-01-01T00:00:00.000Z")).unwrap();
        assert_eq!(next().1, [None, Some((49, 4_102_444_800))], "the number T3 Code shows");
        drop(wanted);
        db.run(s!("DELETE FROM orchestration_v2_projection_runtime_requests;"));
        watcher.join().unwrap();
        assert!(heard.try_recv().is_err(), "switched off: nothing more is read");
    }
}
