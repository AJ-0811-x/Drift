//! Who is working: the projects and their chats, from T3 Code's database and from the session files of Claude Code.
//! Only names, titles, states and times are asked for, never what was written in a chat. Nothing is written there.
use super::{alive, ask, places, t3, Places};
use crate::window::Tell;
use std::{path::{Path, PathBuf}, sync::Arc, time::Duration};
use windows::core::{s, PCSTR};

/// A chat that works, or waits for the person.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chat {
    pub title: String,
    /// ms since 1970.
    pub since: u64,
    pub waits: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub name: String,
    /// The one that leads the others, from the person's team.json.
    pub leads: bool,
    /// Empty: nothing works here now.
    pub chats: Vec<Chat>,
    folder: PathBuf,
}

/// How often it is read, only while somebody looks.
const AGAIN: Duration = Duration::from_secs(2);

/// A chat that an agent started for another chat is left out while that one works, unless it waits for the person itself.
const TEAM: PCSTR = s!("WITH
    w AS (SELECT thread_id, max(coalesce(json_extract(payload_json, '$.startedAt'), requested_at)) AS since FROM orchestration_v2_projection_runs
        WHERE status IN ('preparing', 'starting', 'running', 'waiting') GROUP BY thread_id),
    q AS (SELECT thread_id FROM orchestration_v2_projection_runtime_requests WHERE status IN ('pending', 'waiting'))
    SELECT json_object(
    'lead', (SELECT project_id FROM orchestration_v2_projection_threads WHERE thread_id = ?1),
    'projects', (SELECT json_group_array(json_object('id', project_id, 'name', title, 'folder', workspace_root)) FROM
        (SELECT * FROM projection_projects WHERE deleted_at IS NULL AND archived_at IS NULL ORDER BY title COLLATE NOCASE)),
    'chats', (SELECT json_group_array(json_object('project', t.project_id, 'title', t.title, 'since', CAST(strftime('%s', w.since) AS INTEGER),
        'waits', t.thread_id IN q)) FROM w JOIN orchestration_v2_projection_threads t ON t.thread_id = w.thread_id
        WHERE t.deleted_at IS NULL AND t.archived_at IS NULL AND (json_extract(t.payload_json, '$.lineage.relationshipToParent') IS NOT 'subagent'
            OR t.thread_id IN q OR coalesce(json_extract(t.payload_json, '$.lineage.parentThreadId'), '') NOT IN (SELECT thread_id FROM w))))");

/// One line, whatever was in it.
pub fn line(text: &serde_json::Value, without: &str) -> String {
    let text = text.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { without.into() } else { text }
}

fn from_t3(database: &Path, lead: &str) -> Option<Vec<Project>> {
    let all: serde_json::Value = serde_json::from_str(&ask(database, TEAM, lead)?).ok()?;
    let chats = |id: &serde_json::Value| {
        let mine = all["chats"].as_array().into_iter().flatten().filter(|c| c["project"] == *id);
        mine.map(|c| Chat { title: line(&c["title"], "New chat"), since: c["since"].as_u64().unwrap_or(0) * 1000, waits: c["waits"] == 1 }).collect()
    };
    let project = |p: &serde_json::Value| Project {
        name: line(&p["name"], "Project"),
        leads: p["id"].is_string() && p["id"] == all["lead"],
        chats: chats(&p["id"]),
        folder: p["folder"].as_str().unwrap_or_default().into(),
    };
    Some(all["projects"].as_array()?.iter().map(project).collect())
}

/// Adds the sessions of Claude Code that run now. `known`: T3 was asked already, so its own sessions are in there.
fn add_sessions(folder: &Path, known: bool, all: &mut Vec<Project>, runs: impl Fn(u32, u64) -> bool) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    for file in files.filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let Some(s) = std::fs::read(file).ok().and_then(|t| serde_json::from_slice::<serde_json::Value>(&t).ok()) else { continue };
        let (Some(number), Some(at)) = (s["pid"].as_u64().and_then(|n| u32::try_from(n).ok()), s["cwd"].as_str().filter(|at| !at.is_empty()).map(PathBuf::from)) else { continue };
        if known && s["entrypoint"] == "t3-code" || !runs(number, s["startedAt"].as_u64().unwrap_or(0) / 1000) {
            continue;
        }
        // The innermost project that holds this folder, or a new one with its name. Windows does not care about big and small letters.
        let small = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        let holds = all.iter().enumerate().filter(|(_, p)| !p.folder.as_os_str().is_empty() && small(&at).starts_with(small(&p.folder)));
        let of = holds.max_by_key(|(_, p)| p.folder.components().count()).map(|(i, _)| i).unwrap_or_else(|| {
            let name = at.file_name().unwrap_or(at.as_os_str()).to_string_lossy().into_owned();
            all.push(Project { name, folder: at, ..Project::default() });
            all.len() - 1
        });
        let waits = s["status"] == "waiting";
        if waits || s["status"] == "busy" {
            all[of].chats.push(Chat { title: line(&s["name"], "New chat"), since: s["statusUpdatedAt"].as_u64().unwrap_or(0), waits });
        }
    }
}

/// None when neither of the two is there.
fn read(places: &Places, sessions: &Path) -> Option<Vec<Project>> {
    let list = places.lists.iter().find_map(|l| std::fs::read(l).ok()).and_then(|t| serde_json::from_slice::<serde_json::Value>(&t).ok());
    let lead = list.as_ref().and_then(|l| l["lead"]["chat"].as_str()).unwrap_or_default();
    let t3 = t3(&places.userdata).and_then(|_| from_t3(&places.database, lead).or_else(|| from_t3(&places.database, lead))); // again: T3 may just be writing
    let (known, mut all) = (t3.is_some(), t3.unwrap_or_default());
    add_sessions(sessions, known, &mut all, |number, written| alive(number, written).is_some());
    (!all.is_empty()).then(|| sorted(all))
}

/// Who waits goes first, then who works, then the quiet ones. In a project the one that waits, then the one that works longest.
fn sorted(mut all: Vec<Project>) -> Vec<Project> {
    for p in &mut all {
        p.chats.sort_by_key(|c| (!c.waits, c.since));
    }
    all.sort_by_key(|p| (!p.chats.iter().any(|c| c.waits), p.chats.is_empty()));
    all
}

/// Reads as long as the caller keeps what it gets.
pub fn look(tell: Tell) -> Arc<()> {
    let wanted = Arc::new(());
    let still = Arc::downgrade(&wanted);
    let _ = std::thread::Builder::new().name("team".into()).spawn(move || {
        let Some(places) = places() else { return };
        let sessions = places.userdata.join(r"..\..\.claude\sessions");
        let mut told = None;
        while still.strong_count() > 0 {
            let team = read(&places, &sessions);
            if told.as_ref() != Some(&team) {
                told = Some(team.clone());
                let show = |core: &mut crate::window::Core| {
                    core.now.team = team;
                    core.show_claude();
                };
                if !tell.tell(show) {
                    return;
                }
            }
            std::thread::sleep(AGAIN);
        }
    });
    wanted
}

/// Made-up projects, for the example and the tests: some that work, and quiet ones.
pub fn made_up(time: u64) -> Vec<Project> {
    let chat = |title: &str, minutes: u64, waits| Chat { title: title.into(), since: time.saturating_sub(minutes * 60_000), waits };
    let project = |name: &str, chats: Vec<Chat>| Project { name: name.into(), chats, ..Project::default() };
    sorted(vec![
        Project { leads: true, ..project("Studio lead", vec![chat("Plan the week", 41, false)]) },
        project("Bakery website", vec![chat("Order page for phones", 12, false), chat("Which photo goes on top?", 3, true)]),
        project("Garden planner", vec![chat("Watering plan from the weather report", 74, false)]),
        project("Recipe book", vec![chat("Sort the recipes by season and by how long they take", 6, false), chat("Print version", 1, false)]),
        project("Choir notes", vec![]),
        project("Photo archive", vec![]),
        project("Train model", vec![]),
    ])
}

#[cfg(test)]
pub fn worst(time: u64) -> Vec<Project> {
    let long = "Rewrite the whole booking calendar so that it also works across all time zones !!";
    assert!(long.len() >= 80);
    let chat = |i: usize| Chat { title: if i % 3 == 0 { "Donaudampfschifffahrtsgesellschaftskapitaensmuetzenabzeichenverleihungsurkunde-2".into() } else { long.into() }, since: time.saturating_sub(i as u64 * 7_000_000), waits: i % 7 == 0 };
    sorted((0..12).map(|p| Project { name: format!("Project number {p} with a name that is much too long"), leads: p == 0, chats: (0..30).filter(|c| c % 12 == p).map(chat).collect(), ..Project::default() }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::tests::{database, folder};

    #[test]
    fn t3_tells_projects_and_who_works_or_waits() {
        let file = folder("team").join("statev2.sqlite");
        let db = database(&file, s!("PRAGMA journal_mode=wal;
            CREATE TABLE projection_projects(project_id, title, workspace_root, deleted_at, archived_at);
            CREATE TABLE orchestration_v2_projection_threads(thread_id, project_id, title, deleted_at, archived_at, payload_json);
            CREATE TABLE orchestration_v2_projection_runs(thread_id, status, requested_at, payload_json);
            CREATE TABLE orchestration_v2_projection_runtime_requests(thread_id, status);
            INSERT INTO projection_projects VALUES ('p1', 'bread', 'C:\\bread', NULL, NULL), ('p2', 'Apples', 'C:\\apples', NULL, NULL), ('p3', 'gone', '', '2027', NULL);
            INSERT INTO orchestration_v2_projection_threads VALUES ('a', 'p1', 'Bake\n it', NULL, NULL, '{}'), ('b', 'p1', 'Old', NULL, NULL, '{}'),
                ('c', 'p1', 'Helper', NULL, NULL, '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"a\"}}'), ('d', 'p2', NULL, NULL, NULL, '{}'), ('e', 'p2', 'Archived', NULL, '2027', '{}'),
                ('f', 'p1', 'Helper that asks', NULL, NULL, '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"a\"}}'), ('g', 'p2', 'Left alone', NULL, NULL, '{\"lineage\":{\"relationshipToParent\":\"subagent\",\"parentThreadId\":\"b\"}}');
            INSERT INTO orchestration_v2_projection_runs VALUES ('a', 'completed', '2027-01-01T00:00:00.000Z', '{}'), ('a', 'running', '2027-01-01T00:00:00.000Z', '{\"startedAt\":\"2027-01-01T00:01:00.500Z\"}'),
                ('b', 'completed', '2027-01-01T00:00:00.000Z', '{}'), ('c', 'running', '2027-01-01T00:00:00.000Z', '{}'), ('d', 'waiting', '2027-01-01T00:00:00.000Z', '{}'), ('e', 'running', '2027-01-01T00:00:00.000Z', '{}'),
                ('f', 'running', '2027-01-01T00:00:00.000Z', '{}'), ('g', 'running', '2027-01-01T00:00:00.000Z', '{}');
            INSERT INTO orchestration_v2_projection_runtime_requests VALUES ('a', 'resolved'), ('d', 'pending'), ('f', 'pending');"));
        let all = from_t3(&file, "b").unwrap();
        drop(db);
        let chat = |title: &str, seconds: u64, waits| Chat { title: title.into(), since: (1_798_761_600 + seconds) * 1000, waits };
        assert_eq!(all.len(), 2, "what was deleted is gone");
        assert_eq!((&all[0].name[..], &all[0].chats[..], all[0].leads), ("Apples", &[chat("New chat", 0, true), chat("Left alone", 0, false)][..], false));
        assert_eq!((&all[1].name[..], &all[1].chats[..], all[1].leads), ("bread", &[chat("Bake it", 60, false), chat("Helper that asks", 0, true)][..], true), "no helper beside its chat, no old turn");
        assert!(from_t3(&file, "").is_none(), "closed: nothing is opened, so nothing is made there");
    }

    #[test]
    fn sessions_go_to_their_project_or_make_one_from_their_folder() {
        let at = folder("sessions");
        let put = |name: &str, text: &str| std::fs::write(at.join(name), text).unwrap();
        put("1.json", r#"{"pid":1,"cwd":"c:\\Bread\\oven","name":"Heat it","status":"busy","statusUpdatedAt":5,"startedAt":1000,"entrypoint":"cli"}"#);
        put("2.json", r#"{"pid":2,"cwd":"C:\\pears","status":"idle","startedAt":1000,"entrypoint":"cli"}"#);
        put("3.json", r#"{"pid":3,"cwd":"C:\\bread","name":"From T3","status":"busy","startedAt":1000,"entrypoint":"t3-code"}"#);
        put("4.json", r#"{"pid":4,"cwd":"C:\\dead","status":"busy","startedAt":1000,"entrypoint":"cli"}"#);
        put("5.json", "half a fi");
        put("6.json", r#"{"pid":6,"cwd":"","status":"busy","startedAt":1000,"entrypoint":"cli"}"#);
        put("1.key", r#"{"pid":1,"cwd":"C:\\secret","status":"busy"}"#);
        let runs = |number, written| number != 4 && written == 1;
        let bread = Project { name: "Bread".into(), folder: r"C:\bread".into(), ..Project::default() };
        let mut all = vec![bread];
        add_sessions(&at, true, &mut all, runs);
        let names = |all: &[Project]| all.iter().map(|p| (p.name.clone(), p.chats.len())).collect::<Vec<_>>();
        assert_eq!(names(&all), [("Bread".to_string(), 1), ("pears".to_string(), 0)]);
        assert_eq!(all[0].chats[0], Chat { title: "Heat it".into(), since: 5, waits: false });
        let mut alone = vec![];
        add_sessions(&at, false, &mut alone, runs);
        let mut alone = names(&alone);
        alone.sort();
        assert_eq!(alone, [("bread".to_string(), 1), ("oven".to_string(), 1), ("pears".to_string(), 0)], "without T3 by folder");
    }

    #[test]
    fn with_neither_of_the_two_there_is_nothing() {
        let at = folder("nobody");
        let places = Places { database: at.join("statev2.sqlite"), userdata: at.clone(), lists: vec![] };
        assert_eq!(read(&places, &at.join("sessions")), None);
    }

    /// What is on this computer, only counted: cargo test -p drift-island --lib real_team -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_real_team() {
        let places = places().unwrap();
        let start = std::time::Instant::now();
        let all = read(&places, &places.userdata.join(r"..\..\.claude\sessions")).unwrap_or_default();
        let chats = |waits| all.iter().flat_map(|p| &p.chats).filter(|c| c.waits == waits).count();
        println!("{} projects, {} work, {} wait, {} lead, {:?}", all.len(), chats(false), chats(true), all.iter().filter(|p| p.leads).count(), start.elapsed());
    }
}
