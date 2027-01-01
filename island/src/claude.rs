//! What Claude does in T3 Code, read from its log folder: a turn ended, a question waits, how much of the week is used.
//! Windows tells when the folder changes, so there is no timer. Permission prompts are not in the log in a form we know.
//! T3's database says who started a turn: "finished" is only told for what the person wrote, not for timers, wake-ups or agents.
mod team;
pub use team::{look, made_up, Chat, Project};
#[cfg(test)]
pub use team::worst;

use crate::{now::News, window::Tell};
use std::{collections::HashMap, fs::File, io::*, os::windows::ffi::OsStrExt, path::{Path, PathBuf}};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use windows::core::{s, w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::*;

/// The tools that wait for the person.
const ASKS: [&str; 2] = ["AskUserQuestion", "mcp__t3-code__request_secret"];

#[derive(Debug, PartialEq)]
enum Heard {
    Finished,
    Asks,
    /// Percent used, and when the week starts new (seconds since 1970).
    Week(u8, u64),
}

/// The questions without an answer: (log file, id of the tool use).
type Open = Vec<(PathBuf, String)>;

/// One line of a log. Text that Claude wrote is escaped there, so it cannot look like these.
fn read(file: &Path, line: &str, open: &mut Open) -> Option<Heard> {
    if line.contains(r#""type":"tool_result""#) {
        open.retain(|(_, id)| !line.contains(&format!(r#""tool_use_id":"{id}""#)));
    }
    let mut new = false;
    for rest in line.split(r#""type":"tool_use","id":""#).skip(1) {
        let (id, rest) = rest.split_once('"')?;
        let asks = ASKS.iter().any(|tool| rest.starts_with(&format!(r#","name":"{tool}""#)));
        if asks && !open.iter().any(|(_, known)| known == id) {
            open.push((file.into(), id.into()));
            new = true;
        }
    }
    if new {
        return Some(Heard::Asks);
    }
    // A turn that ended, or a session that started new: nothing of this chat waits any more.
    let ended = line.contains(r#""type":"result","#);
    if ended || line.contains(r#""subtype":"init""#) {
        open.retain(|(of, _)| of != file);
        // Stopped or failed is not finished.
        return (ended && line.contains(r#""terminal_reason":"completed""#)).then_some(Heard::Finished);
    }
    let used = line.split(r#""seven_day":{"utilization":"#).nth(1)?;
    let (used, rest) = used.split_once(r#","resetsAt":"#)?;
    let used: f32 = used.parse().ok()?;
    let new_at = rest.split([',', '}']).next()?.parse().ok()?;
    Some(Heard::Week((used * 100.0).round() as u8, new_at))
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

/// Did the person start the last turn of the chat with this log? A log is named after its chat, with "-" for ":".
fn by_person(database: &Path, log: &str) -> bool {
    // shortcut: the newest turn that has begun; one that began within the half second since the end would be judged instead
    let question = s!("SELECT json_extract(m.payload_json, '$.createdBy') FROM orchestration_v2_projection_runs r
        JOIN orchestration_v2_projection_messages m ON m.message_id = json_extract(r.payload_json, '$.userMessageId')
        WHERE r.thread_id = (SELECT thread_id FROM orchestration_v2_projection_threads WHERE replace(thread_id, ':', '-') = ?1)
        AND r.status <> 'queued' ORDER BY r.ordinal DESC LIMIT 1");
    ask(database, question, log).as_deref() == Some("user")
}

/// The chat of this log, as the person's own list of projects (team.json) calls it. Empty when it is not there.
fn project(lists: &[PathBuf], log: &str) -> String {
    let all: Option<serde_json::Value> = lists.iter().find_map(|list| std::fs::read(list).ok()).and_then(|text| serde_json::from_slice(&text).ok());
    let projects = all.iter().flat_map(|a| a["managers"].as_array().into_iter().flatten()).flat_map(|m| m["projects"].as_array().into_iter().flatten());
    let mut named = projects.filter(|p| p["chat"].as_str().is_some_and(|chat| chat.replace(':', "-") == log));
    named.next().and_then(|p| p["name"].as_str()).unwrap_or_default().into()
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

/// What the island is told after the logs changed.
struct Update {
    waiting: bool,
    week: Option<(u8, u64)>,
    news: Option<News>,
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

pub fn watch(tell: Tell) {
    let Some(places) = places() else { return };
    let send = move |u: Update| {
        tell.tell(move |core| {
            // Kept also while switched off, so that switching it on shows what is true now.
            core.claude = (u.waiting, u.week.or(core.claude.1));
            core.show_claude();
            if let Some(news) = u.news.filter(|_| core.settings.on && core.settings.claude) {
                core.news(news);
            }
        })
    };
    let _ = std::thread::Builder::new().name("claude".into()).spawn(move || follow(&places, send));
}

/// The week's share from before the start: the last one told, in the newest log that has one.
fn week_before(logs: &HashMap<PathBuf, u64>) -> Option<(u8, u64)> {
    let mut newest: Vec<_> = logs.iter().map(|(p, end)| (std::fs::metadata(p).and_then(|m| m.modified()).ok(), p, *end)).collect();
    newest.sort_by(|a, b| b.0.cmp(&a.0));
    newest.into_iter().take(20).find_map(|(_, p, end)| {
        let (text, mut none) = (lines(p, end.saturating_sub(200_000))?.0, Vec::new());
        text.lines().rev().find_map(|l| match read(Path::new(""), l, &mut none) {
            Some(Heard::Week(percent, new_at)) => Some((percent, new_at)),
            _ => None,
        })
    })
}

/// Until `tell` says no.
fn follow(places: &Places, tell: impl Fn(Update) -> bool) -> Option<()> {
    let folder = places.userdata.join(r"logs\provider");
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // None when T3 Code is not there.
    let changed = unsafe { FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, what) }.ok()?;
    let mut read_to: HashMap<PathBuf, u64> = logs(&folder).into_iter().collect();
    // What the island was last told, so that it draws only for something new.
    let mut told = (false, week_before(&read_to));
    if told.1.is_some() {
        tell(Update { waiting: false, week: told.1, news: None });
    }
    let mut open = Open::new();
    // T3 Code, watched only while a question waits: a question of a T3 that was closed or killed waits for nobody.
    let mut server: Option<Process> = None;
    loop {
        let handles: Vec<HANDLE> = std::iter::once(changed).chain(server.as_ref().map(|s| s.0)).collect();
        let woke = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if woke.0 >= WAIT_OBJECT_0.0 + handles.len() as u32 {
            return None;
        }
        if woke == WAIT_OBJECT_0 {
            // Lines come in bursts.
            std::thread::sleep(std::time::Duration::from_millis(500));
            unsafe { FindNextChangeNotification(changed) }.ok()?;
        }
        if server.as_ref().is_some_and(Process::ended) {
            (server, open) = (None, Open::new());
        }
        let (mut finished, mut asks, mut week) = (None, None, None);
        for (file, end) in logs(&folder) {
            // A new file, or one that was rotated and is short again, is read from its start.
            let old = read_to.get(&file).copied().unwrap_or(0);
            let at = if old <= end { old } else { 0 };
            if end == at {
                continue;
            }
            // Never more than this at once: what is older is of no interest any more.
            let at = at.max(end.saturating_sub(1_000_000));
            let Some((mut text, next)) = lines(&file, at) else { continue };
            read_to.insert(file.clone(), next);
            // Rotated: what was not read yet is in the .log.1 now.
            if old > end {
                text.insert_str(0, &lines(&file.with_extension("log.1"), old).map_or(String::new(), |(rest, _)| rest));
            }
            let log = file.file_stem().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("events.")).unwrap_or_default();
            for line in text.lines() {
                match read(&file, line, &mut open) {
                    Some(Heard::Finished) if by_person(&places.database, log) => finished = Some(project(&places.lists, log)),
                    Some(Heard::Finished) | None => {}
                    Some(Heard::Asks) => asks = Some(project(&places.lists, log)),
                    Some(Heard::Week(percent, new_at)) => week = Some((percent, new_at)),
                }
            }
        }
        if !open.is_empty() && server.is_none() {
            server = t3(&places.userdata);
        }
        match server {
            None => open.clear(), // no T3 runs, so nothing waits
            Some(_) if open.is_empty() => server = None,
            Some(_) => {}
        }
        let waiting = !open.is_empty();
        let news = match (asks, finished) {
            (Some(name), _) if waiting => Some(News::Asks(name)),
            // Not over a question that waits.
            (_, Some(name)) if !waiting => Some(News::Finished(name)),
            _ => None,
        };
        let now = (waiting, week.or(told.1));
        if news.is_none() && now == told {
            continue;
        }
        told = now;
        if !tell(Update { waiting, week, news }) {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_comes_from_an_older_log_when_the_newest_has_none() {
        let folder = std::env::temp_dir().join(format!("drift-week-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("events.old.log"), "{\"seven_day\":{\"utilization\":0.5,\"resetsAt\":9}}\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(folder.join("events.new.log"), "{}\n").unwrap();
        let found = week_before(&logs(&folder).into_iter().collect());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, Some((50, 9)));
    }

    #[test]
    fn the_log_tells_what_claude_does() {
        let (a, b) = (Path::new("a.log"), Path::new("b.log"));
        let mut open = Open::new();
        let ask = r#"{"content":[{"type":"tool_use","id":"t1","name":"AskUserQuestion","input":{}}]}"#;
        assert_eq!((read(a, ask, &mut open), read(a, ask, &mut open)), (Some(Heard::Asks), None), "once");
        read(a, r#"{"tool_use_id":"t1","type":"tool_result"}"#, &mut open);
        assert!(open.is_empty(), "answered");
        read(a, ask, &mut open);
        assert_eq!(read(b, r#"{"type":"result","terminal_reason":"completed"}"#, &mut open), Some(Heard::Finished));
        assert_eq!(read(b, r#"{"type":"result","terminal_reason":"aborted_tools"}"#, &mut open), None, "stopped");
        assert_eq!(open.len(), 1, "the end of another chat answers nothing");
        read(a, r#"{"type":"result","duration_ms":9}"#, &mut open);
        assert!(open.is_empty(), "its own chat ended");
        read(a, ask, &mut open);
        read(a, r#"{"subtype":"init"}"#, &mut open);
        assert!(open.is_empty(), "the session started new");
        assert_eq!(read(a, r#"{"type":"tool_use","id":"t2","name":"Bash"}"#, &mut open), None);
        assert_eq!(read(a, r#"{"seven_day":{"utilization":0.85,"resetsAt":1}}"#, &mut open), Some(Heard::Week(85, 1)));
        assert_eq!(read(a, r#"{"text":"\"type\":\"result\","}"#, &mut open), None, "quoted words are escaped");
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

    /// A made-up database that is open, as it is while T3 Code runs.
    pub fn database(file: &Path, make: PCSTR) -> Db {
        type Open = unsafe extern "system" fn(*const u8, *mut *mut c_void, c_int, *const c_char) -> c_int;
        type Exec = unsafe extern "system" fn(*mut c_void, *const u8, *const c_void, *const c_void, *const c_void) -> c_int;
        let file = CString::new(file.to_str().unwrap()).unwrap();
        unsafe {
            let (open, exec, close): (Open, Exec, Close) =
                (sqlite(s!("sqlite3_open_v2")).unwrap(), sqlite(s!("sqlite3_exec")).unwrap(), sqlite(s!("sqlite3_close_v2")).unwrap());
            let mut db = std::ptr::null_mut();
            assert_eq!(open(file.as_ptr().cast(), &mut db, 6, std::ptr::null()), 0);
            assert_eq!(exec(db, make.0, std::ptr::null(), std::ptr::null(), std::ptr::null()), 0);
            Db(db, close)
        }
    }

    #[test]
    fn finished_is_only_for_what_the_person_wrote() {
        let database = folder("who").join("statev2.sqlite");
        let db = self::database(&database, s!("PRAGMA journal_mode=wal;
            CREATE TABLE orchestration_v2_projection_threads(thread_id);
            CREATE TABLE orchestration_v2_projection_runs(thread_id, ordinal, status, payload_json);
            CREATE TABLE orchestration_v2_projection_messages(message_id, payload_json);
            INSERT INTO orchestration_v2_projection_threads VALUES ('mcp:launch:a'), ('b');
            INSERT INTO orchestration_v2_projection_messages VALUES ('p', '{\"createdBy\":\"user\"}'), ('g', '{\"createdBy\":\"agent\"}');
            INSERT INTO orchestration_v2_projection_runs VALUES ('mcp:launch:a', 1, 'completed', '{\"userMessageId\":\"g\"}'), ('mcp:launch:a', 2, 'completed', '{\"userMessageId\":\"p\"}'),
                ('b', 1, 'completed', '{\"userMessageId\":\"p\"}'), ('b', 2, 'completed', '{\"userMessageId\":\"g\"}');"));
        assert!(!by_person(&database, "none"));
        assert!(by_person(&database, "mcp-launch-a"), "the last turn counts");
        assert!(!by_person(&database, "b"), "an agent or a wake-up started it");
        drop(db);
        assert!(!by_person(&database, "mcp-launch-a"), "closed: nothing is opened, so nothing is made there");
    }

    #[test]
    fn only_a_project_of_the_persons_list_has_a_name() {
        let list = folder("list").join("team.json");
        std::fs::write(&list, r#"{"lead":{"name":"Lead","chat":"l"},"managers":[{"name":"Apps","chat":"m","projects":[{"name":"Drift","chat":"mcp:launch:a"}]}]}"#).unwrap();
        let lists = [PathBuf::from("not there"), list];
        assert_eq!([project(&lists, "mcp-launch-a"), project(&lists, "l"), project(&lists, "x")], ["Drift", "", ""]);
        assert_eq!(project(&lists[..1], "mcp-launch-a"), "");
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

    /// The watcher itself on a copy of a real log: CLAUDE_LOG names the copy, which is then written again piece by piece into an empty folder.
    #[test]
    #[ignore]
    fn the_watcher_on_a_copy_of_a_real_log() {
        let copy = PathBuf::from(std::env::var_os("CLAUDE_LOG").expect("CLAUDE_LOG"));
        let home = folder("real");
        let real = PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(r".t3\userdata");
        let text = std::fs::read(&copy).unwrap();
        let log = home.join(r"logs\provider").join(copy.file_name().unwrap());
        File::create(&log).unwrap();
        std::fs::write(home.join("server-runtime.json"), std::fs::read(real.join("server-runtime.json")).unwrap()).unwrap();
        let database = real.join("statev2.sqlite"); // only read
        let places = Places { userdata: home.clone(), database: database.clone(), lists: vec![PathBuf::from(std::env::var_os("CLAUDE_TEAM").unwrap_or_default())] };
        let (send, heard) = std::sync::mpsc::channel();
        let watcher = std::thread::spawn(move || follow(&places, |u| send.send((u.waiting, u.week, u.news)).is_ok()));
        std::thread::sleep(std::time::Duration::from_secs(1));
        // Opened anew for every piece, as T3 does it: while a writer holds a file open, Windows tells of no change.
        let add = |piece: &[u8]| File::options().append(true).open(&log).unwrap().write_all(piece).unwrap();
        let mut told = Vec::new();
        // A piece ends after each question and each end of a turn, so that the watcher sees them one by one.
        let mut piece = Vec::new();
        for line in text.split_inclusive(|b| *b == b'\n') {
            piece.extend_from_slice(line);
            let words = String::from_utf8_lossy(line);
            if words.contains(r#""type":"result","#) || words.contains(r#""name":"mcp__t3-code__request_secret""#) {
                add(&piece);
                piece.clear();
                told.extend(heard.recv_timeout(std::time::Duration::from_secs(3)));
            }
        }
        let asks = told.iter().filter(|t| matches!(t.2, Some(News::Asks(_)))).count();
        let week = told.iter().rev().find_map(|t| t.1);
        let results = String::from_utf8_lossy(&text).matches(r#""type":"result","#).count();
        let finished = told.iter().filter(|t| matches!(t.2, Some(News::Finished(_)))).count();
        println!("{} updates, {results} turn ends in the log, {finished} finished, {asks} asks, week {week:?}, waits at the end: {:?}", told.len(), told.last().map(|t| t.0));
        // Who started the turns is asked of the real database, only read.
        let name = copy.file_stem().unwrap().to_str().unwrap().trim_start_matches("events.");
        println!("started by the person: {}", by_person(&database, name));
        assert!(!told.is_empty() && !watcher.is_finished());
    }
}
