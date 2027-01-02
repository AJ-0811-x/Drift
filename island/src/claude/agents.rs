//! What the agents of Claude do in T3 Code, for the line: who works, who is done and who waits for the person.
//! Only names, states and times are read, never what was written.

use super::{ask, project, t3, team::line, Places};
use windows::core::{s, PCSTR};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

/// What an agent does, in the order of the pieces on the line.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Does {
    Works,
    /// Its last turn ended, and the person did not look at it yet.
    Done,
    /// It asked something and waits for the answer.
    Needs,
}

/// One chat in which Claude works, is done or waits.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Agent {
    /// Its id in T3 Code, with which a link opens it.
    pub id: String,
    /// A short name: the project.
    pub name: String,
    /// The title of the chat.
    pub title: String,
    pub does: Does,
    /// Since when, in ms since 1970.
    pub since: u64,
    /// The person was in this chat since then.
    pub seen: bool,
}

/// Short for the id of a chat, so that a button can carry it.
pub fn mark(id: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

/// Green that nobody looks at goes away after so many seconds.
const DONE: u64 = 3 * 3600;

/// Who works or waits is asked as in the chart. Done is only what the person wrote themselves, not a timer, a wake-up or another agent,
/// and only until they open the chat. `?1`: nothing that was done before this is of interest.
const AGENTS: PCSTR = s!("WITH
    w AS (SELECT thread_id, max(coalesce(json_extract(payload_json, '$.startedAt'), requested_at)) AS at FROM orchestration_v2_projection_runs
        WHERE status IN ('preparing', 'starting', 'running', 'waiting') GROUP BY thread_id),
    q AS (SELECT thread_id, max(created_at) AS at FROM orchestration_v2_projection_runtime_requests WHERE status IN ('pending', 'waiting') GROUP BY thread_id),
    d AS (SELECT r.thread_id, r.completed_at AS at FROM orchestration_v2_projection_runs r
        JOIN orchestration_v2_projection_messages m ON m.message_id = json_extract(r.payload_json, '$.userMessageId')
        WHERE r.status = 'completed' AND r.completed_at > strftime('%Y-%m-%dT%H:%M:%S', ?1, 'unixepoch') AND json_extract(m.payload_json, '$.createdBy') = 'user'
        AND r.ordinal = (SELECT max(ordinal) FROM orchestration_v2_projection_runs WHERE thread_id = r.thread_id AND status <> 'queued')),
    t AS (SELECT thread_id, project_id, title, json_extract(payload_json, '$.lastVisitedAt') AS seen, json_extract(payload_json, '$.settledAt') AS settled,
        coalesce(json_extract(payload_json, '$.lineage.relationshipToParent') = 'subagent', 0) AS helper, json_extract(payload_json, '$.lineage.parentThreadId') AS parent
        FROM orchestration_v2_projection_threads WHERE deleted_at IS NULL AND archived_at IS NULL)
    SELECT json_group_array(json_object('id', t.thread_id, 'project', p.title, 'title', t.title, 'works', w.at IS NOT NULL, 'asks', w.at IS NOT NULL AND q.at IS NOT NULL,
        'since', CAST(strftime('%s', CASE WHEN w.at IS NULL THEN d.at ELSE coalesce(q.at, w.at) END) AS INTEGER), 'seen', coalesce(t.seen >= q.at, 0)))
    FROM t LEFT JOIN projection_projects p ON p.project_id = t.project_id LEFT JOIN w ON w.thread_id = t.thread_id
    LEFT JOIN q ON q.thread_id = t.thread_id LEFT JOIN d ON d.thread_id = t.thread_id
    WHERE w.at IS NOT NULL AND (NOT t.helper OR q.at IS NOT NULL OR coalesce(t.parent, '') NOT IN (SELECT thread_id FROM w))
        OR w.at IS NULL AND d.at > coalesce(t.seen, '') AND d.at > coalesce(t.settled, '') AND NOT t.helper");

/// None: the database could not be read just now. `time` in ms since 1970.
fn from_t3(places: &Places, time: u64) -> Option<Vec<Agent>> {
    let all: serde_json::Value = serde_json::from_str(&ask(&places.database, AGENTS, &(time / 1000).saturating_sub(DONE).to_string())?).ok()?;
    let agent = |a: &serde_json::Value| {
        let id = a["id"].as_str()?.to_string();
        let name = project(&places.lists, &id).unwrap_or_else(|| line(&a["project"], "Claude"));
        let does = if a["asks"] == 1 { Does::Needs } else if a["works"] == 1 { Does::Works } else { Does::Done };
        Some((Agent { name, title: line(&a["title"], "New chat"), does, since: a["since"].as_u64().unwrap_or(0) * 1000, seen: a["seen"] == 1, id }, format!("{} / {}", line(&a["project"], ""), line(&a["title"], ""))))
    };
    let (mut all, in_front): (Vec<Agent>, Vec<String>) = all.as_array()?.iter().filter_map(agent).unzip();
    let front = if all.iter().any(|a| a.does != Does::Works) && somebody() { front() } else { String::new() };
    for (a, title) in all.iter_mut().zip(in_front) {
        a.seen |= a.does != Does::Works && title == front;
    }
    Some(all)
}

/// The mouse or the keys were used in the last minute. A chat that is in front of nobody was not seen.
fn somebody() -> bool {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    !unsafe { GetLastInputInfo(&mut last) }.as_bool() || unsafe { GetTickCount() }.wrapping_sub(last.dwTime) < 60_000
}

/// The title of the window in front. T3 Code's says which chat it shows: "Project / Chat".
fn front() -> String {
    let mut title = [0; 512];
    let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut title) } as usize;
    line(&String::from_utf16_lossy(&title[..n]).into(), "")
}

/// What was told last, and what the person saw: T3 Code itself notes a look into a chat only now and then.
#[derive(Default)]
pub struct Agents {
    last: Vec<Agent>,
    /// When the database answered last.
    heard: u64,
    saw: Vec<(String, u64)>,
}

/// ms that an answer counts when no new one comes. After that T3 Code may have changed its tables, and nobody knows what its agents do.
const COUNTS: u64 = 60_000;

impl Agents {
    /// Nothing when T3 Code does not run: then nobody works, and a question waits for nobody.
    pub fn look(&mut self, places: &Places, time: u64) -> Vec<Agent> {
        match t3(&places.userdata).map(|_| from_t3(places, time)) {
            None => self.last.clear(),
            Some(None) if time.saturating_sub(self.heard) < COUNTS => {} // it may just be writing: then what was is still true
            Some(None) => self.last.clear(),
            Some(Some(all)) => (self.last, self.heard) = (self.sight(all), time),
        }
        self.last.clone()
    }

    fn sight(&mut self, mut all: Vec<Agent>) -> Vec<Agent> {
        self.saw.retain(|(id, since)| all.iter().any(|a| (&a.id, a.since) == (id, *since)));
        for a in &mut all {
            let this = (a.id.clone(), a.since);
            if self.saw.contains(&this) {
                a.seen = true;
            } else if a.seen {
                self.saw.push(this);
            }
        }
        all.retain(|a| a.does != Does::Done || !a.seen);
        all.sort_by(|a, b| (a.since, &a.id).cmp(&(b.since, &b.id)));
        all
    }
}

/// The link that opens this chat in T3 Code. None without the name that T3 gave to this computer.
pub fn link(chat: &str) -> Option<String> {
    let computer = std::fs::read_to_string(super::places()?.userdata.join("environment-id")).ok()?;
    (!computer.trim().is_empty()).then(|| link_in(computer.trim(), chat))
}

fn link_in(computer: &str, chat: &str) -> String {
    let safe = |text: &str| text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    format!("t3code://threads/{}/{}", safe(computer), safe(chat))
}

/// Made-up agents, for the examples and the tests. All names are invented.
pub fn invented(time: u64, works: usize, done: usize, needs: usize) -> Vec<Agent> {
    const NAMES: [(&str, &str); 6] = [("Website", "Order page for phones"), ("Garden", "Watering plan"), ("Recipes", "Sort by season"), ("Choir", "Print version"), ("Photos", "Find doubles"), ("Trains", "Timetable")];
    let all = [(Does::Needs, needs), (Does::Works, works), (Does::Done, done)];
    let all = all.into_iter().flat_map(|(does, n)| (0..n).map(move |_| does)).enumerate();
    all.map(|(i, does)| Agent { id: i.to_string(), name: NAMES[i % 6].0.into(), title: NAMES[i % 6].1.into(), does, since: time.saturating_sub((6 + i as u64 * 9) * 60_000), seen: false }).collect()
}

/// What we read of T3's tables.
#[cfg(test)]
pub const TABLES: PCSTR = s!("PRAGMA journal_mode=wal;
    CREATE TABLE projection_projects(project_id, title, workspace_root, deleted_at, archived_at);
    CREATE TABLE orchestration_v2_projection_threads(thread_id, project_id, title, deleted_at, archived_at, payload_json);
    CREATE TABLE orchestration_v2_projection_runs(thread_id, ordinal, status, requested_at, completed_at, payload_json);
    CREATE TABLE orchestration_v2_projection_messages(message_id, payload_json);
    CREATE TABLE orchestration_v2_projection_runtime_requests(thread_id, status, created_at);
    INSERT INTO orchestration_v2_projection_messages VALUES ('me', '{\"createdBy\":\"user\"}'), ('agent', '{\"createdBy\":\"agent\"}');");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::tests::{database, folder};
    use Does::*;

    /// 1 January 2027, 0:00, in ms since 1970.
    const DAY: u64 = 1_798_761_600_000;

    #[test]
    fn t3_tells_who_works_is_done_or_asks() {
        let home = folder("agents");
        let file = home.join("statev2.sqlite");
        let db = database(&file, TABLES);
        db.run(s!("INSERT INTO projection_projects VALUES ('p', 'Bread', '', NULL, NULL);
            INSERT INTO orchestration_v2_projection_threads VALUES ('works', 'p', 'Bake\n it', NULL, NULL, '{}'), ('asks', 'p', NULL, NULL, NULL, '{\"lastVisitedAt\":\"2027-01-01T00:00:59.000Z\"}'),
                ('read', 'p', 'Read', NULL, NULL, '{\"lastVisitedAt\":\"2027-01-01T00:02:00.000Z\"}'), ('done', 'p', 'Done', NULL, NULL, '{\"lastVisitedAt\":\"2027-01-01T00:00:30.000Z\"}'),
                ('looked', 'p', 'Looked at', NULL, NULL, '{\"lastVisitedAt\":\"2027-01-01T00:02:00.000Z\"}'), ('settled', 'p', 'Put away', NULL, NULL, '{\"settledAt\":\"2027-01-01T00:02:00.000Z\"}'),
                ('woken', 'p', 'Woken', NULL, NULL, '{}'), ('failed', 'p', 'Failed', NULL, NULL, '{}'), ('old', 'p', 'Old', NULL, NULL, '{}'), ('archived', 'p', 'Archived', NULL, '2027', '{}'),
                ('helper', 'p', 'Helper', NULL, NULL, '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"works\"}}'),
                ('left', 'p', 'Left alone', NULL, NULL, '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"done\"}}'),
                ('dead', 'p', 'Asked and was stopped', NULL, NULL, '{}');
            INSERT INTO orchestration_v2_projection_runs VALUES ('works', 1, 'completed', '', '2027-01-01T00:00:00.000Z', '{\"userMessageId\":\"me\"}'), ('works', 2, 'running', '2027-01-01T00:01:00.000Z', NULL, '{}'),
                ('asks', 1, 'waiting', '2027-01-01T00:00:00.000Z', NULL, '{}'), ('read', 1, 'running', '2027-01-01T00:00:00.000Z', NULL, '{}'),
                ('done', 1, 'completed', '', '2027-01-01T00:01:00.000Z', '{\"userMessageId\":\"me\"}'), ('done', 2, 'queued', '2027-01-01T00:01:00.000Z', NULL, '{}'),
                ('looked', 1, 'completed', '', '2027-01-01T00:01:00.000Z', '{\"userMessageId\":\"me\"}'), ('settled', 1, 'completed', '', '2027-01-01T00:01:00.000Z', '{\"userMessageId\":\"me\"}'),
                ('woken', 1, 'completed', '', '2027-01-01T00:01:00.000Z', '{\"userMessageId\":\"agent\"}'), ('failed', 1, 'completed', '', '2027-01-01T00:01:00.000Z', '{\"userMessageId\":\"me\"}'), ('failed', 2, 'failed', '', '2027-01-01T00:02:00.000Z', '{}'),
                ('old', 1, 'completed', '', '2026-12-31T20:00:00.000Z', '{\"userMessageId\":\"me\"}'), ('archived', 1, 'running', '', NULL, '{}'), ('helper', 1, 'running', '', NULL, '{}'),
                ('left', 1, 'running', '2027-01-01T00:00:00.000Z', NULL, '{}'), ('dead', 1, 'interrupted', '', '2027-01-01T00:02:00.000Z', '{}');
            INSERT INTO orchestration_v2_projection_runtime_requests VALUES ('asks', 'resolved', '2027-01-01T00:02:00.000Z'), ('asks', 'pending', '2027-01-01T00:01:00.000Z'),
                ('read', 'pending', '2027-01-01T00:01:00.000Z'), ('dead', 'pending', '2027-01-01T00:01:00.000Z');"));
        let places = Places { userdata: home.clone(), database: file, lists: vec![] };
        let mut all = from_t3(&places, DAY + 180_000).unwrap();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        let told: Vec<_> = all.iter().map(|a| (&a.id[..], a.does, (a.since - DAY) / 1000, a.seen)).collect();
        assert_eq!(told, [("asks", Needs, 60, false), ("done", Done, 60, false), ("left", Works, 0, false), ("read", Needs, 60, true), ("works", Works, 60, false)]);
        assert_eq!((&all[4].name[..], &all[4].title[..], &all[0].title[..]), ("Bread", "Bake it", "New chat"));
        assert_eq!(Agents::default().look(&places, DAY), [], "T3 Code does not run");
    }

    #[test]
    fn an_answer_counts_for_a_minute_when_no_new_one_comes() {
        let home = folder("old-answer");
        let places = Places { userdata: home.clone(), database: home.join("statev2.sqlite"), lists: vec![] };
        let db = database(&places.database, TABLES);
        db.run(s!("INSERT INTO orchestration_v2_projection_threads VALUES ('a', 'p', 'Bake it', NULL, NULL, '{}');
            INSERT INTO orchestration_v2_projection_runs VALUES ('a', 1, 'running', '1970-01-02T00:00:00.000Z', NULL, '{}');"));
        std::fs::write(home.join("server-runtime.json"), format!(r#"{{"pid":{}}}"#, std::process::id())).unwrap();
        let mut agents = Agents::default();
        assert_eq!(agents.look(&places, DAY).len(), 1);
        db.run(s!("DROP TABLE orchestration_v2_projection_runs;"));
        assert_eq!([1, COUNTS - 1, COUNTS].map(|later| agents.look(&places, DAY + later).len()), [1, 1, 0]);
    }

    #[test]
    fn what_was_seen_stays_seen_until_it_asks_again() {
        let agent = |does, since, seen| Agent { id: "a".into(), name: "Bread".into(), title: "Bake it".into(), does, since, seen };
        let mut agents = Agents::default();
        assert!(!agents.sight(vec![agent(Needs, 1, false)])[0].seen);
        assert!(agents.sight(vec![agent(Needs, 1, true)])[0].seen && agents.sight(vec![agent(Needs, 1, false)])[0].seen);
        assert!(!agents.sight(vec![agent(Needs, 2, false)])[0].seen, "another question");
        assert_eq!(agents.sight(vec![agent(Done, 3, false)]).len(), 1);
        assert_eq!((agents.sight(vec![agent(Done, 3, true)]), agents.sight(vec![agent(Done, 3, false)])), (vec![], vec![]), "green until it was looked at");
    }

    #[test]
    fn a_link_holds_only_what_belongs_into_one() {
        assert_eq!(link_in("ab-1", "mcp:launch:a/b?c"), "t3code://threads/ab-1/mcp%3Alaunch%3Aa%2Fb%3Fc");
    }

    /// What is on this computer, only counted: cargo test -p drift-island --lib real_agents -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_real_agents() {
        let places = crate::claude::places().unwrap();
        let start = std::time::Instant::now();
        let all = Agents::default().look(&places, drift_common::now());
        println!("{:?} work, done, need; {:?}", [Works, Done, Needs].map(|d| all.iter().filter(|a| a.does == d).count()), start.elapsed());
    }
}
