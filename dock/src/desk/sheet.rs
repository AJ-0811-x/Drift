//! The widgets made of words: your agents, the limit of Claude, and today. Those for what runs are laid out in `live`. First the pieces of one are laid out, then they are painted, so what a
//! screen reader says and what makes a new picture is always what stands there.
use super::{
    piece::{key, paint, thin_rows, Brief, Font, Ink, Piece, Pieces, Row, Side},
    sign::Sign,
    live::{self, Press},
    size::{Size, Step},
    tile::{Page, PAD},
};
use crate::{
    draw::Picture,
    look,
    news::{date, hour, local, next_day, same_day, News, DAY},
};
use drift_island::{Agent, Does, Meeting, Song};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Agents,
    Limit,
    Today,
    Music,
    Timer,
    Battery,
}

/// Each kind with its name in the file, its name for people, and the names of its two choices in the file. "-" is none.
pub const KINDS: [(Kind, &str, &str, [&str; 2]); 6] = [
    (Kind::Agents, "agents", "Your agents", ["done", "words"]),
    (Kind::Limit, "limit", "Claude limit", ["week", "-"]),
    (Kind::Today, "today", "Today", ["long", "names"]),
    (Kind::Music, "music", "Music", ["-"; 2]),
    (Kind::Timer, "timer", "Timer", ["-"; 2]),
    (Kind::Battery, "battery", "Battery", ["-"; 2]),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub kind: Kind,
    pub size: Size,
    /// Agents: done ones are shown, and the words of a job. Limit: the small one shows the week. Today: 24 hours, and the names of meetings.
    pub on: [bool; 2],
    /// The projects that the person does not want to see. So a new one shows by itself.
    pub skip: Vec<String>,
}

/// "3 min", "1 h 14 min", "2 days".
fn span(ms: u64) -> String {
    match ms / 60_000 {
        0 => "1 min".into(),
        m @ 1..=59 => format!("{m} min"),
        m @ 60..=1439 if m % 60 == 0 => format!("{} h", m / 60),
        m @ 60..=1439 => format!("{} h {} min", m / 60, m % 60),
        m @ 1440..=2879 => format!("{} day", m / 1440),
        m => format!("{} days", m / 1440),
    }
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn weekday(at: u64) -> &'static str {
    DAYS[local(at).wDayOfWeek as usize % 7]
}

/// The chats of one project that do the same: only what is most important to the person.
struct Project<'a> {
    name: &'a str,
    does: Does,
    count: usize,
    /// Who waits or works the longest, or ended last.
    first: &'a Agent,
}

fn rank(does: &Does) -> u8 {
    match does {
        Does::Needs => 0,
        Does::Works => 1,
        Does::Done => 2,
    }
}

impl Project<'_> {
    fn state(&self) -> String {
        match (&self.does, self.count) {
            (Does::Needs, 1) => "Needs you".into(),
            (Does::Needs, n) => format!("{n} need you"),
            (Does::Works, 1) => "Working".into(),
            (Does::Works, n) => format!("{n} working"),
            (Does::Done, 1) => "Done".into(),
            (Does::Done, n) => format!("{n} done"),
        }
    }

    fn looks(&self) -> (Font, Ink) {
        if self.does == Does::Needs { (Font::Strong, Ink::Zone(1)) } else { (Font::Plain, Ink::Soft) }
    }
}

/// Who needs the person goes first, the longest wait in front. Then who works, then who ended last.
fn projects<'a>(agents: &[&'a Agent]) -> Vec<Project<'a>> {
    let mut all: Vec<Project> = vec![];
    for a in agents {
        let sooner = |old: &Agent| if a.does == Does::Done { a.since > old.since } else { a.since < old.since };
        match all.iter_mut().find(|p| p.name == a.name) {
            Some(p) if p.does == a.does => {
                p.count += 1;
                if sooner(p.first) {
                    p.first = a;
                }
            }
            Some(p) if rank(&a.does) < rank(&p.does) => (p.does, p.count, p.first) = (a.does, 1, a),
            Some(_) => {}
            None => all.push(Project { name: &a.name, does: a.does, count: 1, first: a }),
        }
    }
    all.sort_by_key(|p| (rank(&p.does), if p.does == Does::Done { u64::MAX - p.first.since } else { p.first.since }));
    all
}

const NOTHING: &str = "Nothing more today";

fn nothing(most: f32) -> &'static str {
    if Font::Plain.wide(NOTHING) <= most { NOTHING } else { "Nothing more" }
}

/// The meetings that still come: the one that matters now, the others of today, and those of tomorrow.
struct Plan<'a> {
    next: Option<&'a Meeting>,
    after: Vec<&'a Meeting>,
    tomorrow: Vec<&'a Meeting>,
}

/// "now" or "in 20 min".
fn when(m: &Meeting, now: u64) -> String {
    if m.start <= now { "now".into() } else { format!("in {}", span((m.start - now).next_multiple_of(60_000))) }
}

impl Sheet {
    pub fn fresh(kind: Kind, size: Size, long: bool) -> Sheet {
        let on = match kind {
            Kind::Agents => [true, false],
            Kind::Limit | Kind::Music | Kind::Timer | Kind::Battery => [false, false],
            Kind::Today => [long, true],
        };
        Sheet { kind, size, on, skip: vec![] }
    }

    pub fn names(&self) -> (&'static str, &'static str, [&'static str; 2]) {
        let (_, key, name, choices) = KINDS[self.kind as usize];
        (key, name, choices)
    }

    pub(super) fn sign(&self) -> Sign {
        match self.kind {
            Kind::Agents => Sign::Agents,
            Kind::Limit => Sign::Limit,
            Kind::Today => Sign::Today,
            Kind::Music => Sign::Music,
            Kind::Timer => Sign::Timer,
            Kind::Battery => Sign::Battery,
        }
    }

    pub fn read(entry: &Value) -> Option<Sheet> {
        let (kind, _, _, choices) = KINDS.into_iter().find(|(_, key, ..)| entry["kind"] == *key)?;
        let mut sheet = Sheet::fresh(kind, Size::read(&entry["size"])?, false);
        for (on, key) in sheet.on.iter_mut().zip(choices).filter(|(_, key)| *key != "-") {
            *on = entry[key].as_bool().unwrap_or(*on);
        }
        sheet.skip = entry["skip"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(Into::into)).collect();
        Some(sheet)
    }

    pub fn write(&self, entry: &mut Value) {
        let (kind, _, choices) = self.names();
        (entry["kind"], entry["size"]) = (kind.into(), self.size.key());
        for (on, key) in self.on.into_iter().zip(choices).filter(|(_, key)| *key != "-") {
            entry[key] = on.into();
        }
        if self.kind == Kind::Agents {
            entry["skip"] = self.skip.clone().into();
        }
    }

    /// It tells what others should not read when the screen is shared: it is left out of the picture then.
    pub fn private(&self) -> bool {
        match self.kind {
            Kind::Agents | Kind::Music => true,
            Kind::Today => self.on[1],
            _ => false,
        }
    }

    /// For when Windows lets others see it while the screen is shared.
    pub fn without_names(&self, news: &News) -> News {
        let mut names: Vec<&str> = vec![];
        let agents = news.agents.iter().flatten().filter(|a| !self.skip.contains(&a.name));
        let agents = agents.map(|a| {
            let n = names.iter().position(|name| *name == a.name).unwrap_or_else(|| {
                names.push(&a.name);
                names.len() - 1
            });
            Agent { name: format!("Project {}", n + 1), title: String::new(), ..a.clone() }
        });
        let agents = agents.collect();
        let meetings = news.meetings.as_ref().map(|all| all.iter().map(|m| Meeting { title: String::new(), ..m.clone() }).collect());
        let music = news.music.as_ref().map(|song| Arc::new(Song { title: "Music".into(), artist: String::new(), cover: vec![], ..(**song).clone() }));
        News { agents: news.agents.is_some().then_some(agents), limits: news.limits, meetings, music, ..news.clone() }
    }

    /// The chats that count here. None: not read yet.
    fn counted<'a>(&self, news: &'a News) -> Option<Vec<&'a Agent>> {
        let all = news.agents.as_ref()?.iter();
        Some(all.filter(|a| !self.skip.contains(&a.name) && (a.does != Does::Done || self.on[0] && !a.seen)).collect())
    }

    pub(super) fn pin(&self, news: &News) -> (String, Ink) {
        match self.kind {
            Kind::Agents => match self.agents_brief(news) {
                Brief { word: (Ink::Zone(1), _), mut rows, .. } => (rows.swap_remove(0).number, Ink::Zone(1)),
                _ => (String::new(), Ink::Text),
            },
            Kind::Limit => {
                let row = self.limit_brief(news).rows.swap_remove(0);
                (if row.ink == Ink::Soft { String::new() } else { row.whole() }, row.ink)
            }
            Kind::Today => (self.today_brief(news).foot.1, Ink::Text),
            kind => live::pin(kind, news),
        }
    }

    /// The same for the bar, where it has to fit into a room that never changes, and how bad it is. From an hour on the minutes do not matter.
    pub(super) fn bar(&self, news: &News) -> (String, usize) {
        let (mut text, ink) = self.pin(news);
        if let Some(hours) = text.find(" h") {
            text.truncate(hours + 2);
        }
        (text, if let Ink::Zone(zone) = ink { zone } else { 0 })
    }

    /// What the number in the bar means, in words: "50% of the week left, new Wednesday 14:30". `text` is what stands there.
    pub(super) fn says(&self, news: &News, text: &str) -> String {
        let week = self.on[0] as usize;
        match (self.kind, Sheet::shares(news)[week]) {
            (Kind::Limit, Some(s)) => format!("{}% of the {} left, {}", s.left, ["5 hours", "week"][week], s.fresh(news).join(" ").replace("New on ", "new ").replace("New ", "new ")),
            (Kind::Timer, _) => live::timer_says(news),
            (Kind::Battery, _) => news.power.as_ref().map_or("Battery".into(), |p| format!("Battery, {text} {}", live::meant(p))),
            _ => format!("{} {text}", self.names().1).trim_end().to_string(),
        }
    }

    /// For the four small layouts.
    fn agents_brief(&self, news: &News) -> Brief {
        let all = self.counted(news);
        let many = |does| all.iter().flatten().filter(|a| a.does == does).count();
        let row = |n: usize, name: &str, ink| Row { names: vec![name.into()], number: n.to_string(), tail: "", ink };
        let [needs, works, done] = [Does::Needs, Does::Works, Does::Done].map(many);
        let mut rows = vec![row(needs, if needs == 1 { "needs you" } else { "need you" }, Ink::Zone(1)), row(works, "working", Ink::Text), row(done, "done", Ink::Text)];
        rows.retain(|row| row.number != "0");
        let (mut word, mut about) = (if needs > 0 { Ink::Zone(1) } else { Ink::Soft }, String::new());
        match &all {
            None => rows = vec![Row { names: vec!["Agents".into()], number: "–".into(), tail: "", ink: Ink::Soft }],
            Some(_) if rows.is_empty() => rows = vec![row(0, "working", Ink::Text)],
            Some(all) => about = projects(all)[0].name.into(),
        }
        let name = if all.is_some() { rows[0].names[0].clone() } else { String::new() };
        if all.is_none() {
            word = Ink::Soft;
        }
        let side: Vec<String> = rows.iter().skip(1).map(|row| format!("{} {}", row.number, row.names[0])).collect();
        let low = if about.is_empty() { [(Font::Strong, Ink::Text, "Your agents".into()), (Font::Plain, Ink::Soft, name.clone())] } else { [(Font::Strong, if needs > 0 { word } else { Ink::Text }, name.clone()), (Font::Plain, Ink::Soft, about)] };
        Brief {
            sign: Sign::Agents,
            title: vec!["Your agents".into(), "Agents".into()],
            word: (word, vec![name]),
            low,
            mark: false,
            foot: (Ink::Soft, side.get(thin_rows(self.size) - 1).cloned().unwrap_or_default()),
            side: Side::Lines([0, 1].map(|n| side.get(n).cloned().unwrap_or_default())),
            rows,
        }
    }

    fn agents(&self, news: &News, p: &mut Pieces) {
        let ([w, h], step) = (self.size.points(), self.size.step());
        let (wide, full) = (w - 2.0 * PAD, w - PAD);
        p.left(Font::Strong, Ink::Text, "Your agents", [PAD, 16.0, wide]);
        let Some(all) = self.counted(news) else { return };
        let [needs, works, done] = [Does::Needs, Does::Works, Does::Done].map(|does| all.iter().filter(|a| a.does == does).count());
        let (number, word, ink) = match [needs, works, done] {
            [0, 0, 0] => return p.nothing(self.size, ["No one is", "working"], ["Agents show up", "when they start"]),
            [0, 0, n] => (n, "done", Ink::Text),
            [0, n, _] => (n, "working", Ink::Text),
            [1, ..] => (1, "needs you", Ink::Zone(1)),
            [n, ..] => (n, "need you", Ink::Zone(1)),
        };
        let word = if needs > 0 { (Font::Strong, ink, word) } else { (Font::Plain, Ink::Soft, word) };
        // What the big number does not say.
        let done = (needs + works > 0 && done > 0).then(|| format!("{done} done"));
        let works = (needs > 0 && works > 0).then(|| format!("{works} working"));
        let rest: Vec<String> = [works, done].into_iter().flatten().collect();
        let line = rest.join(", ");
        if step == Step::List {
            let (number, font) = (number.to_string(), Font::Big);
            p.left(font, ink, &number, [PAD - 2.0, 36.0, 80.0]);
            let x = PAD + font.wide(&number) + 8.0;
            let more = rest.first().filter(|more| x + word.0.wide(word.2) + 10.0 + Font::Plain.wide(more) <= full);
            p.line([x, 64.0], full, word, (Font::Plain, Ink::Soft, more.map_or("", String::as_str)));
        } else {
            let left = if step == Step::Medium { 104.0 } else { wide };
            p.left(Font::Big, ink, number.to_string(), [PAD - 2.0, 36.0, left]);
            p.line([PAD, 88.0], PAD + left, word, (Font::Plain, Ink::Soft, if step == Step::Large { line.as_str() } else { "" }));
            if step != Step::Large {
                // Who works goes before who is done.
                let line = if Font::Plain.wide(&line) > left { rest[0].clone() } else { line };
                p.left(Font::Plain, Ink::Soft, line, [PAD, h - 36.0, left]);
            }
        }

        let projects = projects(&all);
        let more = |shown: usize| match projects.len() - shown {
            1 => "1 more project".to_string(),
            n => format!("{n} more projects"),
        };
        match step {
            Step::List | Step::Medium => {
                // The list stands at the foot of the card, the medium one has its lines in the middle of the right side.
                let list = step == Step::List;
                let x = if list { PAD } else { 136.0 };
                let most = if list { (h - 104.0) / 24.0 } else { (h - 24.0) / 32.0 } as usize;
                let (lines, more_than) = (projects.len().min(most), projects.len() > most);
                let step = if list { 24.0 } else if lines == most { (h - 56.0) / (most - 1) as f32 } else { 32.0 };
                let top = if list { h - PAD - 24.0 * lines as f32 } else { (h - step * (lines - 1) as f32 - 24.0) / 2.0 + 2.0 };
                for (n, project) in projects.iter().take(if more_than { most - 1 } else { most }).enumerate() {
                    let (y, (font, ink)) = (top + step * n as f32, project.looks());
                    p.line([x, y], full, (Font::Plain, Ink::Text, project.name), (font, ink, &project.state()));
                }
                if more_than {
                    p.left(Font::Plain, Ink::Soft, more(most - 1), [x, top + step * (most - 1) as f32, full - x]);
                }
            }
            Step::Large => {
                let most = ((h - 136.0) / 48.0) as usize;
                let most = if projects.len() > most { ((h - 160.0) / 48.0) as usize } else { most };
                let lines = projects.len().min(most);
                let low = if projects.len() > most { h - PAD - 24.0 } else { h - PAD };
                for (n, project) in projects.iter().take(most).enumerate() {
                    let (y, (font, ink)) = (low + 8.0 - 48.0 * (lines - n) as f32, project.looks());
                    p.line([PAD, y], full, (Font::Strong, Ink::Text, project.name), (font, ink, &project.state()));
                    let (since, done) = (project.first.since, project.does == Does::Done);
                    let long = if done { hour(since, news.long) } else { span(news.now.saturating_sub(since)) };
                    if self.on[1] {
                        p.line([PAD, y + look::TEXT[1]], full, (Font::Plain, Ink::Soft, &project.first.title), (Font::Plain, Ink::Soft, &long));
                    } else {
                        let before = match project.does {
                            Does::Needs => "Waiting for",
                            Does::Works => "For",
                            Does::Done => "Ended",
                        };
                        p.left(Font::Plain, Ink::Soft, format!("{before} {long}"), [PAD, y + look::TEXT[1], wide]);
                    }
                }
                if projects.len() > most {
                    p.left(Font::Plain, Ink::Soft, more(most), [PAD, h - 36.0, wide]);
                }
            }
            _ => {}
        }
    }

    /// The 5 hours and the week.
    fn shares(news: &News) -> [Option<Share>; 2] {
        [Share::of(news.limits[0], 5 * 3_600_000, news.now), Share::of(news.limits[1], 7 * DAY, news.now)]
    }

    /// For the four small layouts.
    fn limit_brief(&self, news: &News) -> Brief {
        let week = self.on[0] as usize;
        let shares = Sheet::shares(news);
        let names = [["Claude, 5 hours", "Claude, 5 h", "5 hours"], ["Claude, week", "Week", "Week"]].map(|names| names.map(String::from).to_vec());
        let thin = self.size.step() == Step::Thin;
        let row = |n: usize| {
            let (number, ink) = shares[n].map_or(("–".into(), Ink::Soft), |s| (format!("{}%", s.left), if s.zone() > 0 { s.ink() } else { Ink::Text }));
            Row { names: if thin { vec![["5 hours", "Week"][n].into()] } else { names[n].clone() }, number, tail: if shares[n].is_some() { "left" } else { "" }, ink }
        };
        let rows = [week, 1 - week].map(row).to_vec();
        let word = match shares[week] {
            Some(s) => match s.word() {
                Some(word) => (s.ink(), vec![word.into()]),
                None => (Ink::Soft, vec![s.fresh(news)[0].clone(), s.fresh(news)[0].replace(" on ", " ")]),
            },
            None => (Ink::Soft, vec!["No number yet".into(), "No number".into()]),
        };
        let other = shares[1 - week].map_or(String::new(), |s| format!("{} {}% left", ["5 hours", "Week"][1 - week], s.left));
        Brief {
            sign: Sign::Limit,
            title: names[week].clone(),
            low: [(Font::Strong, Ink::Text, ["Claude, 5 h", "Claude, week"][week].into()), (if word.0 == Ink::Soft { Font::Plain } else { Font::Strong }, word.0, word.1[0].clone())],
            mark: false,
            side: shares[week].map_or(Side::None, |s| Side::Bar(s.left, s.ink(), other)),
            foot: (Ink::Soft, "Claude".into()),
            word,
            rows,
        }
    }

    fn limit(&self, news: &News, p: &mut Pieces) {
        let [five, week] = Sheet::shares(news);
        let ([w, h], step) = (self.size.points(), self.size.step());
        let titles = [if step == Step::List { "5 hours" } else { "Claude, 5 hours" }, "Week"];
        let (wide, full) = (w - 2.0 * PAD, w - PAD);
        let none = |p: &mut Pieces| {
            p.left(Font::Strong, Ink::Text, "Claude limit", [PAD, 16.0, wide]);
            p.nothing(self.size, ["No number", "yet"], ["It comes with the", "next answer"]);
        };
        match step {
            Step::Small => {
                let (title, own, other, name) = if self.on[0] { ("Claude, week", week, five, "5 hours") } else { (titles[0], five, week, "Week") };
                let Some(own) = own else { return none(p) };
                let below = other.map(|o| format!("{name} {}% left", o.left)).unwrap_or_else(|| own.fresh(news)[1].clone());
                own.half(p, title, [PAD, wide, h], below, news);
            }
            _ if five.is_none() && week.is_none() => none(p),
            Step::List | Step::Medium => {
                let gap = if step == Step::List { 16.0 } else { 24.0 };
                for (n, share) in [five, week].into_iter().enumerate() {
                    let wide = (w - 2.0 * PAD - gap) / 2.0;
                    let x = PAD + (wide + gap) * n as f32;
                    match share {
                        Some(share) => share.half(p, titles[n], [x, wide, h], share.fresh(news)[1].clone(), news),
                        None => {
                            p.left(Font::Strong, Ink::Text, titles[n], [x, 16.0, wide]);
                            p.left(Font::Plain, Ink::Soft, "No number yet", [x, 88.0, wide]);
                        }
                    }
                }
            }
            _ => {
                for (n, share) in [five, week].into_iter().enumerate() {
                    let y = PAD + (h - 80.0) / 2.0 * n as f32;
                    let Some(share) = share else {
                        p.left(Font::Strong, Ink::Text, titles[n], [PAD, y, wide]);
                        p.left(Font::Head, Ink::Text, "No number yet", [PAD, y + 20.0, wide]);
                        p.left(Font::Plain, Ink::Soft, "It comes with Claude’s next answer", [PAD, y + 52.0, wide]);
                        continue;
                    };
                    let ink = share.ink();
                    p.line([PAD, y], full, (Font::Strong, Ink::Text, titles[n]), (Font::Strong, ink, share.word().unwrap_or("")));
                    p.left(Font::Big, if share.zone() > 0 { ink } else { Ink::Text }, format!("{}% left", share.left), [PAD - 2.0, y + 20.0, 180.0]);
                    let [at, left] = share.fresh(news);
                    p.text((Font::Plain, Ink::Text, &at), [full, y + 26.0, 140.0], true);
                    p.text((Font::Plain, Ink::Soft, &left), [full, y + 46.0, 140.0], true);
                    p.0.push(Piece::Bar { at: [PAD, y + 76.0, wide, 8.0], full: share.left, ink, over: Some(100 - share.over) });
                    if let Some(pace) = share.pace(news) {
                        p.left(Font::Plain, Ink::Soft, pace, [PAD, y + 88.0, wide]);
                    }
                }
                p.left(Font::Plain, Ink::Soft, "The line shows how much of the time is left", [PAD, h - 36.0, wide]);
            }
        }
    }

    /// For the four small layouts.
    fn today_brief(&self, news: &News) -> Brief {
        let here = local(news.now);
        let clock = hour(news.now, self.on[0]);
        let (clock, half) = clock.split_once(' ').unwrap_or((&clock, ""));
        let title = vec![format!("{}, {}", date(&here, "ddd"), date(&here, "")), format!("{} {}", date(&here, "ddd"), here.wDay)];
        let plan = self.plan(news);
        let mut rows = vec![Row { names: title.clone(), number: clock.into(), tail: "", ink: Ink::Text }];
        let (mut word, mut low, mut side, mut foot) = ((Ink::Soft, vec![half.to_string()]), [(Font::Strong, Ink::Text, title[0].clone()), (Font::Plain, Ink::Soft, half.to_string())], Side::None, String::new());
        let next = plan.as_ref().and_then(|plan| plan.next);
        if let Some(m) = next {
            let runs = m.start <= news.now;
            let (name, at) = if runs { ("Until", hour(m.end, self.on[0])) } else { ("Next", hour(m.start, self.on[0])) };
            word.1 = vec![format!("{name} {at}")];
            low = [(Font::Strong, Ink::Text, self.called(m)), (Font::Plain, Ink::Soft, self.range(m))];
            foot = when(m, news.now);
            side = Side::Lines([foot.clone(), String::new()]);
            rows.push(Row { names: vec![name.into()], number: at, tail: "", ink: Ink::Text });
        } else if plan.is_some() {
            word.1 = vec![NOTHING.into(), "Nothing more".into()];
            low[1].2 = "Nothing more".into();
        }
        Brief { sign: Sign::Today, title, rows, word, low, mark: next.is_some(), side, foot: (Ink::Zone(0), foot) }
    }

    /// The name of a meeting, when names may be seen.
    fn called(&self, m: &Meeting) -> String {
        if self.on[1] && !m.title.trim().is_empty() { m.title.clone() } else { "Meeting".into() }
    }

    fn range(&self, m: &Meeting) -> String {
        let [from, to] = [m.start, m.end].map(|t| hour(t, self.on[0]));
        match (from.split_once(' '), to.split_once(' ')) {
            (Some((short, a)), Some((_, b))) if a == b => format!("{short}–{to}"),
            _ => format!("{from}–{to}"),
        }
    }

    /// None without a calendar.
    fn plan<'a>(&self, news: &'a News) -> Option<Plan<'a>> {
        let now = news.now;
        let coming: Vec<&Meeting> = news.meetings.as_ref()?.iter().filter(|m| m.end > now).collect();
        let today = |m: &Meeting| m.start <= now || same_day(m.start, now);
        // One that begins soon goes before one that still runs.
        let next = coming.iter().rev().find(|m| m.start <= now + 600_000).or(coming.first()).copied().filter(|m| today(m));
        let after = coming.iter().copied().filter(|m| next.is_some_and(|n| m.start >= n.start && !std::ptr::eq(*m, n)) && today(m) && m.start > now).collect();
        let tomorrow = coming.iter().copied().filter(|m| m.start > now && next_day(m.start, now)).collect();
        Some(Plan { next, after, tomorrow })
    }

    fn today(&self, news: &News, p: &mut Pieces) {
        let long = self.on[0];
        let (now, blue) = (news.now, Ink::Zone(0));
        let ([w, h], step) = (self.size.points(), self.size.step());
        let (wide, full) = (w - 2.0 * PAD, w - PAD);
        let (here, free) = (local(now), news.meetings.is_none());
        let day = date(&here, "dddd");
        let (title, below) = match step {
            Step::Large => (format!("{day}, {}", date(&here, "")), None),
            // The meeting below needs the line of the date when the card is low.
            Step::Small | Step::List if !free && (step == Step::Small || h < 168.0) => (format!("{}, {}", date(&here, "ddd"), date(&here, "")), None),
            _ => (day, Some(date(&here, ""))),
        };
        let left = if step == Step::Medium { 136.0 } else { wide };
        let clock = hour(now, long);
        let (clock, half) = clock.split_once(' ').unwrap_or((&clock, ""));
        p.line([PAD, 16.0], PAD + left, (Font::Strong, Ink::Text, &title), (Font::Plain, Ink::Soft, half));
        p.left(Font::Clock, Ink::Text, clock, [PAD - 2.0, 36.0, left + 6.0]);
        if let Some(below) = below {
            p.left(Font::Plain, Ink::Soft, below, [PAD, 88.0, left]);
        }
        let Some(Plan { next, after, tomorrow }) = self.plan(news) else { return };
        let (name, range, when) = (|m: &Meeting| self.called(m), |m: &Meeting| self.range(m), |m: &Meeting| when(m, now));

        match (step, next) {
            (Step::Small | Step::List, None) => p.left(Font::Plain, Ink::Soft, nothing(wide), [PAD, h - 36.0, wide]),
            (Step::List, Some(m)) => {
                p.0.push(Piece::Mark([PAD, h - 56.0, 3.0, 40.0]));
                p.left(Font::Strong, Ink::Text, name(m), [PAD + 13.0, h - 56.0, wide - 13.0]);
                p.line([PAD + 13.0, h - 36.0], full, (Font::Plain, Ink::Soft, &range(m)), (Font::Strong, blue, &when(m)));
            }
            (Step::Small, Some(m)) => {
                p.left(Font::Strong, Ink::Text, name(m), [PAD, h - 56.0, wide]);
                let (at, when) = (format!("{}, ", hour(m.start, long)), when(m));
                let mut x = PAD;
                // With little room the time that is left is enough.
                if Font::Plain.wide(&at) + Font::Strong.wide(&when) < wide - 4.0 {
                    p.left(Font::Plain, Ink::Soft, at.as_str(), [x, h - 36.0, wide]);
                    x += Font::Plain.wide(&at) + 1.0;
                }
                p.left(Font::Strong, blue, when, [x, h - 36.0, PAD + wide - x]);
            }
            (Step::Medium, next) => {
                const X: f32 = 168.0;
                let most = full - X;
                match next {
                    Some(m) => {
                        p.0.push(Piece::Mark([X, 16.0, 3.0, 60.0]));
                        p.left(Font::Strong, Ink::Text, name(m), [X + 13.0, 16.0, most - 13.0]);
                        p.left(Font::Plain, Ink::Soft, range(m), [X + 13.0, 36.0, most - 13.0]);
                        p.left(Font::Strong, blue, when(m), [X + 13.0, 56.0, most - 13.0]);
                    }
                    None => p.left(Font::Plain, Ink::Soft, nothing(most), [X, 16.0, most]),
                }
                if let Some((word, m)) = after.first().map(|m| ("Then", m)).or(tomorrow.first().map(|m| ("Tomorrow", m))) {
                    p.left(Font::Plain, Ink::Soft, word, [X, h - 76.0, most]);
                    p.left(Font::Plain, Ink::Text, name(m), [X, h - 56.0, most]);
                    p.left(Font::Plain, Ink::Soft, range(m), [X, h - 36.0, most]);
                }
            }
            (_, next) => {
                match next {
                    Some(m) => {
                        p.0.push(Piece::Mark([PAD, 100.0, 3.0, 40.0]));
                        p.line([PAD + 13.0, 100.0], full, (Font::Strong, Ink::Text, &name(m)), (Font::Strong, blue, &when(m)));
                        p.left(Font::Plain, Ink::Soft, range(m), [PAD + 13.0, 120.0, 200.0]);
                    }
                    None => p.left(Font::Plain, Ink::Soft, nothing(wide), [PAD, 100.0, wide]),
                }
                // From below: 6 lines have room in the ready size, and today goes first.
                let room = 6 + ((h - 328.0) / 26.0) as usize;
                let word = !tomorrow.is_empty();
                let days = after.len().min(room);
                let left = if word { room.saturating_sub(days + 1) } else { 0 };
                let (mut hidden, mut lines) = (after.len() - days, vec![]);
                lines.extend(after.iter().take(if hidden > 0 { room - 1 } else { days }).map(|m| Some(*m)));
                if hidden > 0 {
                    hidden += 1;
                }
                if left > 0 {
                    lines.push(None);
                    lines.extend(tomorrow.iter().take(left).map(|m| Some(*m)));
                }
                let many = lines.len() + (hidden > 0) as usize;
                let extra = if lines.iter().skip(1).any(|l| l.is_none()) { 6.0 } else { 0.0 };
                let mut y = h - PAD - 26.0 * many as f32 + 6.0 - extra;
                let column = if long { 52.0 } else { 72.0 };
                for (n, line) in lines.iter().enumerate() {
                    match line {
                        Some(m) => {
                            p.left(Font::Plain, Ink::Soft, hour(m.start, long), [PAD, y, column]);
                            p.left(Font::Plain, Ink::Text, name(m), [PAD + column, y, wide - column]);
                        }
                        None => {
                            y += if n > 0 { extra } else { 0.0 };
                            p.left(Font::Plain, Ink::Soft, "Tomorrow", [PAD, y, wide]);
                        }
                    }
                    y += 26.0;
                }
                if hidden > 0 {
                    p.left(Font::Plain, Ink::Soft, format!("{hidden} more"), [PAD + column, y, wide - column]);
                }
            }
        }
    }

    fn pieces(&self, news: &News) -> Vec<Piece> {
        let mut p = Pieces::default();
        if matches!(self.kind, Kind::Music | Kind::Timer | Kind::Battery) {
            live::pieces(self.kind, self.size, news, &mut p);
            return p.0;
        }
        if matches!(self.size.step(), Step::Mini | Step::Low | Step::Thin | Step::Word) {
            let brief = match self.kind {
                Kind::Agents => self.agents_brief(news),
                Kind::Limit => self.limit_brief(news),
                _ => self.today_brief(news),
            };
            p.brief(self.size, &brief);
            return p.0;
        }
        match self.kind {
            Kind::Agents => self.agents(news, &mut p),
            Kind::Limit => self.limit(news, &mut p),
            _ => self.today(news, &mut p),
        }
        p.0
    }

    /// Everything in the picture that changes: its words, and how much of the time is over.
    pub fn key(&self, news: &News) -> (String, Option<Vec<Option<i32>>>) {
        key(&self.pieces(news))
    }

    /// For its sign in the bar: 1 when a song plays, 2 when it is paused, 0 for everything else.
    pub fn plays(&self, news: &News) -> i32 {
        news.music.as_ref().filter(|_| self.kind == Kind::Music).map_or(0, |song| 2 - song.playing as i32)
    }

    /// What a click here does, in points.
    pub fn press(&self, [x, y]: [f32; 2], news: &News) -> Option<Press> {
        self.pieces(news).iter().rev().find_map(|piece| match piece {
            Piece::Button { at: [l, t, w, h], press, .. } if (*l..l + w).contains(&x) && (*t..t + h).contains(&y) => Some(*press),
            _ => None,
        })
    }

    pub fn draw(&self, news: &News, light: bool, scale: f32) -> Picture {
        let (mut page, look) = Page::blank(self.size, light, scale);
        paint(&mut page, look, &self.pieces(news));
        page.p
    }
}

/// A limit whose time still runs.
#[derive(Clone, Copy)]
struct Share {
    /// In percent, as T3 Code shows it.
    left: u8,
    /// In ms since 1970.
    new: u64,
    /// How long it runs in all, and how much of that is over, in percent.
    long: u64,
    over: u8,
}

impl Share {
    /// None when its time is over: then the number is not true any more.
    fn of(told: Option<(u8, u64)>, long: u64, now: u64) -> Option<Share> {
        let (left, new) = told.map(|(left, new)| (left.min(100), new * 1000)).filter(|(_, new)| *new > now)?;
        Some(Share { left, new, long, over: (long.saturating_sub(new - now) * 100 / long) as u8 })
    }

    fn zone(&self) -> usize {
        (self.left <= 20) as usize + (self.left <= 5) as usize
    }

    fn ink(&self) -> Ink {
        Ink::Zone(self.zone())
    }

    /// For people who do not see the colour.
    fn word(&self) -> Option<&'static str> {
        (self.zone() > 0).then_some(if self.left == 0 { "Used up" } else { "Running low" })
    }

    /// When it starts new: "New at 16:30" and "in 1 h 50 min", or "New on Tuesday" and "at 09:00".
    fn fresh(&self, news: &News) -> [String; 2] {
        let (left, at) = (self.new - news.now, hour(self.new, news.long));
        if left < DAY / 2 || same_day(self.new, news.now) {
            [format!("New at {at}"), format!("in {}", span(left.next_multiple_of(60_000)))]
        } else if next_day(self.new, news.now) {
            ["New tomorrow".into(), format!("at {at}")]
        } else {
            [format!("New on {}", weekday(self.new)), format!("at {at}")]
        }
    }

    /// None while too little of the time is over to tell.
    fn pace(&self, news: &News) -> Option<String> {
        if self.over < 5 || self.left == 0 {
            return None;
        }
        let begin = self.new - self.long;
        let full = begin + (news.now - begin) * 100 / (100 - self.left as u64).max(1);
        if full >= self.new {
            return Some("At this pace it lasts".into());
        }
        // It is a guess: the full hour for the week, and 5 minutes for the 5 hours.
        let step = if self.long > DAY { 3_600_000 } else { 300_000 };
        let full = (full / step * step).max(news.now);
        let at = hour(full, news.long);
        Some(match full {
            _ if same_day(full, news.now) => format!("At this pace it runs out at {at}"),
            _ if next_day(full, news.now) => format!("At this pace it runs out tomorrow, {at}"),
            _ => format!("At this pace it runs out on {}, {at}", weekday(full)),
        })
    }

    /// The small one, and each half of the medium one and of the list. `h` is the height of the card.
    fn half(&self, p: &mut Pieces, title: &str, [x, wide, h]: [f32; 3], below: String, news: &News) {
        p.left(Font::Strong, Ink::Text, title, [x, 16.0, wide]);
        let number = format!("{}% left", self.left);
        let font = Font::big(&number, wide + 2.0);
        p.left(font, if self.zone() > 0 { self.ink() } else { Ink::Text }, number, [x - 2.0, 62.0 - font.size()[1] / 2.0, wide + 2.0]);
        let mut at = self.fresh(news)[0].clone();
        if Font::Plain.wide(&at) > wide {
            at = at.replace(" on ", " ");
        }
        let below = match self.word() {
            Some(word) => {
                p.left(Font::Strong, self.ink(), word, [x, 88.0, wide]);
                at
            }
            None => {
                p.left(Font::Plain, Ink::Soft, at, [x, 88.0, wide]);
                below
            }
        };
        p.0.push(Piece::Bar { at: [x, h - 45.0, wide, 6.0], full: self.left, ink: self.ink(), over: None });
        p.left(Font::Plain, Ink::Soft, below, [x, h - 36.0, wide]);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            size::SIZES,
            tile::{DARK, LIGHT},
        },
        *,
    };

    use crate::news::Power;
    use drift_island::{Running, Song};

    const MINUTE: u64 = 60_000;
    const LONG: &str = "A project with a very long name that never ends";
    /// What people write, so it may end with dots.
    const THEIRS: [&str; 6] = [LONG, "東京の写真を整理する長い名前のプロジェクト", "W", "👩‍🍳 Kitchen", "Averylongnamewithoutanyspaceinitatall", " "];

    fn agent(name: &str, does: Does, since: u64) -> Agent {
        Agent { id: String::new(), name: name.into(), title: LONG.into(), does, since, seen: false }
    }

    /// Everything at its longest.
    fn worst(long: bool) -> News {
        let now = News::sample(long).now;
        let many = |does, count: u64, name: &'static str| (0..count).map(move |n| agent(name, does, now - (1439 + n) * MINUTE));
        let mut agents: Vec<Agent> = THEIRS.iter().enumerate().flat_map(|(n, name)| many([Does::Needs, Does::Works, Does::Done][n % 3], 11, name)).collect();
        agents.extend((0..6).map(|n| agent(&format!("Project {n}"), Does::Done, now - n * MINUTE)));
        let meeting = |title: &str, start: u64, long: u64| Meeting { title: title.into(), start: now + start * MINUTE, end: now + (start + long) * MINUTE, join: None };
        let mut meetings = vec![Meeting { start: now - 60 * MINUTE, ..meeting(LONG, 0, 90) }, meeting(THEIRS[1], 5, 130)];
        meetings.extend((0..9).map(|n| meeting(THEIRS[n as usize % 6], 30 + n * 40, 30)));
        meetings.extend((0..5).map(|n| meeting(THEIRS[n as usize], 1250 + n * 40, 60)));
        News { agents: Some(agents), limits: [Some((if long { 100 } else { 0 }, now / 1000 + 9 * 60)), Some((if long { 20 } else { 4 }, now / 1000 + 5 * 86_400))], meetings: Some(meetings), calendar: true, now, long, ..heavy(now) }
    }

    /// A song with names that never end, a timer of more than an hour, and a battery that is almost empty.
    fn heavy(now: u64) -> News {
        let sample = News::sample(true);
        let song = Song { title: LONG.into(), artist: THEIRS[1].into(), at: 4_000_000, length: 7_300_000, cover: vec![], ..(**sample.music.as_ref().unwrap()).clone() };
        let timer = Some(Running { end: now + 3_852_000, paused: None, whole: 5_400_000 });
        News { music: Some(song.into()), timer, power: Some(Power { percent: 9, plugged: false, left: Some(5), saver: true }), ..sample }
    }

    /// Nothing read, nothing there, and only one of each.
    fn bare(n: usize, long: bool) -> News {
        let mut all = News::sample(long);
        let (now, timer, music) = (all.now, all.timer.unwrap(), (**all.music.as_ref().unwrap()).clone());
        match n {
            0 => (all.music, all.timer, all.power) = (None, None, None),
            1 => (all.music, all.timer, all.power, all.away) = (None, None, Some(Power { percent: 100, plugged: true, left: None, saver: true }), true),
            2 => (all.music, all.timer) = (Some(Song { playing: false, can: [false, true, false], length: 0, ..music }.into()), Some(Running { paused: Some(61_000), ..timer })),
            _ => (all.music, all.timer, all.power) = (Some(Song { can: [false; 3], artist: String::new(), ..music }.into()), Some(Running { end: now, ..timer }), Some(Power { percent: 50, plugged: false, left: None, saver: false })),
        }
        match n {
            0 => News { agents: None, limits: [None; 2], meetings: None, ..all },
            1 => News { agents: Some(vec![]), limits: [None, Some((20, now / 1000 + 100_000))], meetings: Some(vec![]), ..all },
            2 => News { agents: Some(vec![agent("W", Does::Done, now)]), limits: [Some((100, now / 1000 + 60)), None], meetings: Some(all.meetings.unwrap()[3..].to_vec()), ..all },
            _ => News { agents: Some(vec![agent("W", Does::Needs, now)]), limits: [Some((93, now / 1000 + 17_990)), Some((1, now / 1000 + 30))], meetings: Some(all.meetings.unwrap()[2..3].to_vec()), ..all },
        }
    }

    fn all_news() -> Vec<News> {
        [true, false].into_iter().flat_map(|long| [News::sample(long), worst(long)].into_iter().chain((0..4).map(move |n| bare(n, long)))).collect()
    }

    /// Every kind and size, with its choices, for this clock.
    fn all_sheets(long: bool) -> Vec<Sheet> {
        let mut all = vec![];
        for (kind, size) in KINDS.iter().flat_map(|k| SIZES.map(|size| (k.0, size.0))) {
            for (a, b) in [(true, true), (true, false), (false, true), (false, false)] {
                if if kind as usize > Kind::Today as usize { a && b } else { kind != Kind::Today || a == long } {
                    all.push(Sheet { on: [a, b], ..Sheet::fresh(kind, size, long) });
                }
            }
        }
        all
    }

    /// Sizes that a person can pull: every layout, just below and just above where it changes.
    fn pulled() -> Vec<Size> {
        let sides = [64, 72, 95, 96, 111, 112, 130, 156, 167, 168, 200, 240, 249, 250, 300, 327, 328, 352, 420, 600];
        sides.into_iter().flat_map(|w| sides.map(|h| Size(w, h))).collect()
    }

    /// Where a piece stands, in points: left, top, right, bottom.
    fn place(piece: &Piece) -> [f32; 4] {
        match piece {
            Piece::Text { font, text, x, y, most, ends, .. } => {
                let wide = font.wide(text).min(*most);
                let x = if *ends { x - wide } else { *x };
                [x, *y, x + wide, y + font.size()[1]]
            }
            Piece::Bar { at, .. } | Piece::Mark(at) => [at[0], at[1], at[0] + at[2], at[1] + at[3]],
            Piece::Sign { at, .. } => [at[0], at[1], at[0] + 16.0, at[1] + 16.0],
            Piece::Cover { at, .. } | Piece::Button { at, .. } => [at[0], at[1], at[0] + at[2], at[1] + at[3]],
        }
    }

    #[test]
    fn no_piece_leaves_the_sheet_or_covers_another() {
        let mut wrong = vec![];
        for news in all_news() {
            let own = pulled().into_iter().flat_map(|size| KINDS.map(|k| Sheet::fresh(k.0, size, news.long)));
            for sheet in all_sheets(news.long).into_iter().chain(own) {
                let side = match sheet.size.step() {
                    Step::Mini | Step::Thin => look::SPACES[1],
                    Step::Low | Step::Word => look::SPACES[2],
                    _ => PAD,
                };
                let [w, h] = sheet.size.points();
                let mut pieces = sheet.pieces(&news);
                // The whole card can be a picture or a button.
                pieces.retain(|p| place(p) != [0.0, 0.0, w, h]);
                for (n, piece) in pieces.iter().enumerate() {
                    let [l, t, r, b] = place(piece);
                    if !(l >= side - 2.0 && t >= side - 1.0 && r <= w - side + 1.0 && b <= h - side.min(12.0) + 1.0) {
                        wrong.push(format!("{sheet:?}: {piece:?} at {l} {t} {r} {b}"));
                    }
                    for other in &pieces[..n] {
                        let [l2, t2, r2, b2] = place(other);
                        // The line of the big number is higher than its letters.
                        if !(r <= l2 || r2 <= l || b <= t2 + 4.0 || b2 <= t + 4.0) {
                            wrong.push(format!("{sheet:?}: {piece:?} covers {other:?}"));
                        }
                    }
                    if let Piece::Text { font, text, most, .. } = piece {
                        let theirs = THEIRS.iter().any(|name| name.len() > 3 && text.contains(name)) || ["Garden meeting", "plan for the summer", "Evening by the lake", "The Paper Boats"].iter().any(|name| text.contains(name)) || text.contains("weather report");
                        if !theirs && font.wide(text) > *most + 1.0 {
                            wrong.push(format!("{sheet:?}: {text:?} gets dots, {} of {most}", font.wide(text)));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn nothing_touches_the_edge() {
        for (scale, light) in [(1.0, false), (1.25, true), (1.5, false), (2.0, true)] {
            let look = if light { &LIGHT } else { &DARK };
            for news in [News::sample(true), worst(false), bare(0, true)] {
                for sheet in all_sheets(news.long).into_iter().filter(|s| s.on[1] && s.size != Size::MINI) {
                    let p = sheet.draw(&news, light, scale);
                    let px = |v: f32| (v * scale).round() as i32;
                    let on = |(x, y): (i32, i32)| p.px[(y * p.w + x) as usize] != look.solid;
                    // A band inside the thin line and the round corners.
                    let (near, far) = (px(3.0), px(11.0));
                    let band = (near..p.h - near).flat_map(|y| (near..p.w - near).map(move |x| (x, y))).filter(|&(x, y)| x < far || y < far || x >= p.w - far || y >= p.h - far);
                    let corner = |x: i32, y: i32| (x < px(24.0) || x >= p.w - px(24.0)) && (y < px(24.0) || y >= p.h - px(24.0));
                    assert_eq!(band.filter(|&(x, y)| !corner(x, y)).find(|&at| on(at)), None, "{sheet:?} {scale}");
                }
            }
        }
    }

    #[test]
    fn a_new_picture_comes_only_with_new_words() {
        let news = News::sample(true);
        for sheet in all_sheets(true) {
            let key = sheet.key(&news);
            let other = News { now: news.now + 25 * MINUTE, ..News::sample(true) };
            let same = sheet.draw(&news, false, 1.0).px == sheet.draw(&other, false, 1.0).px;
            assert_eq!(key == sheet.key(&other), same, "{sheet:?}");
        }
    }

    #[test]
    fn private_words_are_only_there_when_the_person_chose_them() {
        let news = News::sample(true);
        let text = |sheet: Sheet| sheet.key(&news).0;
        let agents = Sheet::fresh(Kind::Agents, Size::LARGE, true);
        assert!(!text(agents.clone()).contains("photo goes on top") && agents.private());
        assert!(text(Sheet { on: [true, true], ..agents }).contains("photo goes on top"));
        let today = Sheet::fresh(Kind::Today, Size::LARGE, true);
        assert!(text(today.clone()).contains("Garden meeting") && today.private());
        let quiet = Sheet { on: [true, false], ..today };
        assert!(!text(quiet.clone()).contains("Garden") && !text(quiet.clone()).contains("Dentist") && !quiet.private());
        assert!(!Sheet::fresh(Kind::Limit, Size::LARGE, true).private());
        let music = Sheet::fresh(Kind::Music, Size::MEDIUM, true);
        assert!(text(music.clone()).contains("Evening by the lake") && music.private());
        let (bare, song) = (music.without_names(&news), news.music.as_ref().unwrap());
        let shown = bare.music.as_ref().unwrap();
        assert!((&*shown.title, &*shown.artist, shown.cover.len()) == ("Music", "", 0) && (shown.playing, shown.can) == (song.playing, song.can));
    }

    #[test]
    fn what_was_chosen_comes_back_and_broken_things_do_not() {
        for mut sheet in all_sheets(true) {
            let mut entry = serde_json::json!({});
            if sheet.kind == Kind::Agents {
                sheet.skip = vec!["Recipe book".into()];
            }
            sheet.write(&mut entry);
            let back = Sheet::read(&entry).unwrap();
            assert_eq!((back.kind, back.size, &back.skip), (sheet.kind, sheet.size, &sheet.skip));
            assert!(back.on[0] == sheet.on[0] && (sheet.kind == Kind::Limit || back.on[1] == sheet.on[1]) || sheet.names().2[0] == "-");
        }
        for broken in [r#"{}"#, r#"{"kind":"agents","size":"XL"}"#, r#"{"kind":"x","size":"S"}"#, r#"{"kind":7,"size":7}"#] {
            assert_eq!(Sheet::read(&serde_json::from_str(broken).unwrap()), None, "{broken}");
        }
        let odd = serde_json::json!({"kind": "agents", "size": "L", "done": "yes", "skip": [1, "W", null]});
        assert_eq!(Sheet::read(&odd).unwrap(), Sheet { skip: vec!["W".into()], ..Sheet::fresh(Kind::Agents, Size::LARGE, false) });
    }

    #[test]
    fn who_needs_the_person_goes_first() {
        let news = News::sample(true);
        let all: Vec<&Agent> = news.agents.as_ref().unwrap().iter().collect();
        let told: Vec<_> = projects(&all).iter().map(|p| (p.name.to_string(), p.state())).collect();
        let told: Vec<_> = told.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(told, [("Bakery website", "Needs you"), ("Garden planner", "Working"), ("Recipe book", "3 working"), ("Photo archive", "2 done")]);
        // Hidden projects and done ones do not count.
        let sheet = Sheet { on: [false, false], skip: vec!["Bakery website".into()], ..Sheet::fresh(Kind::Agents, Size::SMALL, true) };
        let text = sheet.key(&news).0;
        assert!(text.contains("4 working") && !text.contains("done") && !text.contains("need"), "{text}");
    }

    #[test]
    fn the_pace_is_a_guess_that_can_be_true() {
        let news = News::sample(true);
        let share = |used: u8, left: u64, long| Share::of(Some((100 - used, (news.now + left) / 1000)), long, news.now);
        const FIVE: u64 = 300 * MINUTE;
        assert!(share(50, 0, FIVE).is_none()); // its time is over
        assert_eq!(share(10, 295 * MINUTE, FIVE).unwrap().pace(&news), None); // too early
        assert_eq!(share(100, 60 * MINUTE, FIVE).unwrap().pace(&news), None); // nothing is left
        assert_eq!(share(0, 60 * MINUTE, FIVE).unwrap().pace(&news).unwrap(), "At this pace it lasts");
        // 4 hours for 80 % are 5 hours for everything. With 96 % nothing is left after 4 hours and 10 minutes.
        assert_eq!(share(80, 60 * MINUTE, FIVE).unwrap().pace(&news).unwrap(), "At this pace it lasts");
        assert_eq!(share(96, 60 * MINUTE, FIVE).unwrap().pace(&news).unwrap(), "At this pace it runs out at 14:50");
        assert_eq!([79, 80, 94, 95, 100].map(|used| share(used, 60 * MINUTE, FIVE).unwrap().zone()), [0, 1, 1, 2, 2]);
    }

    #[test]
    fn what_is_left_says_so_in_every_size() {
        let news = News::sample(true);
        for size in pulled().into_iter().chain(SIZES.map(|size| size.0)) {
            for (week, mut told) in [(true, vec!["Week 66% left", "66% left"]), (false, vec!["54% left"])] {
                let sheet = Sheet { on: [week, true], ..Sheet::fresh(Kind::Limit, size, true) };
                let text = sheet.key(&news).0.replace(", left", " left");
                told.retain(|told| text.contains(told));
                assert!(!told.is_empty() && !text.contains("used"), "{size:?}: {text}");
                let bars = sheet.pieces(&news).into_iter().filter_map(|p| if let Piece::Bar { full, .. } = p { Some(full) } else { None });
                assert!(bars.into_iter().all(|full| [54, 66].contains(&full)), "{size:?}");
            }
            for kind in [Kind::Battery, Kind::Timer] {
                let text = Sheet::fresh(kind, size, true).key(&news).0.replace(", left", " left");
                assert!(text.contains(" left"), "{kind:?} {size:?}: {text}");
            }
        }
        let in_bar = |kind, on| {
            let sheet = Sheet { on, ..Sheet::fresh(kind, Size::MINI, true) };
            let text = sheet.bar(&news).0;
            (sheet.says(&news, &text), text)
        };
        assert_eq!(in_bar(Kind::Limit, [true; 2]), ("66% of the week left, new Tuesday at 09:00".into(), "66% left".into()));
        assert_eq!(in_bar(Kind::Limit, [false; 2]), ("54% of the 5 hours left, new at 16:30 in 1 h 50 min".into(), "54% left".into()));
        assert_eq!(in_bar(Kind::Timer, [true; 2]), ("Timer, 4:12 left".into(), "4:12".into()));
        let zone = |left| Sheet::fresh(Kind::Limit, Size::MINI, true).bar(&News { limits: [Some((left, news.now / 1000 + 60)); 2], ..news.clone() }).1;
        assert_eq!([21, 20, 6, 5, 0].map(zone), [0, 1, 1, 2, 2]);
    }

    /// PICS=folder. "Claude limit" with plenty left, at 20 % (amber), at 5 % (red) and with nothing left, and the other two that say "left".
    #[test]
    #[ignore]
    fn pictures_of_what_is_left() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let (scale, gap, old) = (1.5, 24, News::sample(true));
        let sizes: Vec<_> = [[64.0; 2], [64.0, 240.0], [96.0, 300.0], [200.0, 64.0], [420.0, 72.0]].map(Size::near).into_iter().chain(SIZES.map(|size| size.0)).collect();
        let limits = |left| News { limits: [Some((left, old.now / 1000 + 6600)), Some((left, old.now / 1000 + 300_000))], ..old.clone() };
        let cases = [(Kind::Limit, limits(49)), (Kind::Limit, limits(20)), (Kind::Limit, limits(5)), (Kind::Limit, limits(0)), (Kind::Battery, old.clone()), (Kind::Timer, old.clone())];
        for week in [true, false] {
            let rows: Vec<Vec<Picture>> = cases.iter().map(|(kind, news)| sizes.iter().map(|size| {
                let mut sheet = Sheet::fresh(*kind, *size, true);
                sheet.on[0] = if *kind == Kind::Limit { week } else { sheet.on[0] };
                sheet.draw(news, false, scale)
            }).collect()).collect();
            let wide = rows.iter().map(|row| row.iter().map(|p| p.w + gap).sum::<i32>()).max().unwrap() + gap;
            let high = rows.iter().map(|row| row.iter().map(|p| p.h).max().unwrap() + gap).sum::<i32>() + gap;
            let mut all = Picture::new(wide, high);
            all.px.iter_mut().for_each(|c| *c = 0xff2c_3a4c);
            let mut y = gap;
            for row in &rows {
                let mut x = gap;
                for p in row {
                    all.put(p, x, y);
                    x += p.w + gap;
                }
                y += row.iter().map(|p| p.h).max().unwrap() + gap;
            }
            crate::glass::tests::save(&folder.join(if week { "left-week.bmp" } else { "left-5h.bmp" }), &all);
        }
    }

    /// PICS=folder. Each kind, dark and light: the large one, the medium one, and below it the small one and the small one with nothing to tell.
    #[test]
    #[ignore]
    fn pictures_of_the_sheets() {
        let folder = std::path::PathBuf::from(std::env::var("PICS").expect("PICS is the folder"));
        let long = true;
        let nothing = News { limits: [None; 2], agents: Some(vec![]), meetings: None, music: None, timer: None, power: None, ..News::sample(long) };
        for (name, scale, news, words) in [("sheets-100", 1.0, News::sample(long), false), ("sheets-150", 1.5, News::sample(long), false), ("sheets-words", 1.5, News::sample(long), true), ("sheets-worst", 1.5, worst(false), true)] {
            let gap = (16.0 * scale) as i32;
            let [xs, s, m, l] = SIZES.map(|size| size.0.points().map(|v| (v * scale) as i32));
            let (wide, high) = (l[0] + m[0] + xs[0] + 4 * gap, l[1] + 2 * gap);
            let mut all = Picture::new(wide * 2, high * KINDS.len() as i32);
            let w = all.w;
            all.px.iter_mut().enumerate().for_each(|(n, c)| *c = if n as i32 % w < wide { 0xff2c_3a4c } else { 0xffb9_c9d8 });
            for (row, (kind, ..)) in KINDS.iter().enumerate() {
                for light in [false, true] {
                    let (x, y) = (gap + light as i32 * wide, gap + row as i32 * high);
                    let mut put = |size, news: &News, x, y| {
                        let mut sheet = Sheet::fresh(*kind, size, news.long);
                        sheet.on[1] |= words;
                        all.put(&sheet.draw(news, light, scale), x, y);
                    };
                    put(Size::LARGE, &news, x, y);
                    put(Size::MEDIUM, &news, x + l[0] + gap, y);
                    put(Size::MINI, &news, x + l[0] + m[0] + 2 * gap, y);
                    put(Size::SMALL, &news, x + l[0] + gap, y + m[1] + gap);
                    put(Size::SMALL, &nothing, x + l[0] + gap + s[0] + gap, y + m[1] + gap);
                }
            }
            crate::glass::tests::save(&folder.join(format!("{name}.bmp")), &all);
        }
    }
}
