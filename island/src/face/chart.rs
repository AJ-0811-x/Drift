//! Your agents as a list: who needs the person, who works, and who was done just now. One line for each, and a press opens that chat.
use super::*;
use crate::claude::Does;

const WIDTH: f32 = 360.0;
/// What was done before that is no news.
const HOUR: u64 = 3_600_000;

pub(super) struct Row<'a> {
    title: &'a str,
    project: &'a str,
    since: u64,
    pub does: Does,
    /// The mark of its chat (`claude::mark`). None: it works in a window of its own, and no link leads there.
    at: Option<u64>,
}

impl Row<'_> {
    pub fn colour(&self) -> u32 {
        match self.does {
            Does::Needs => look::NEEDS_PIECE,
            Does::Works => look::WORKS,
            Does::Done => look::DONE,
        }
    }
}

/// First who waits, the longest one on top, then who works, then what was done in the last hour, the newest on top.
pub(super) fn rows(now: &Now) -> Vec<Row<'_>> {
    let recent = |a: &crate::claude::Agent| a.does != Does::Done || now.time.saturating_sub(a.since) < HOUR;
    let mut all: Vec<Row> = now.agents.iter().filter(|a| recent(a)).map(|a| Row { title: &a.title, project: &a.name, since: a.since, does: a.does, at: Some(crate::claude::mark(&a.id)) }).collect();
    for project in now.team.iter().flatten() {
        for chat in project.chats.iter().filter(|c| now.agents.iter().all(|a| a.title != c.title)) {
            all.push(Row { title: &chat.title, project: &project.name, since: chat.since, does: if chat.waits { Does::Needs } else { Does::Works }, at: None });
        }
    }
    all.sort_by_key(|r| match r.does {
        Does::Needs => (0, r.since),
        Does::Works => (1, u64::MAX - r.since),
        Does::Done => (2, u64::MAX - r.since),
    });
    all
}

impl Artist {
    /// None when nobody is there any more.
    pub(super) fn chart(&self, now: &Now, press: Press) -> Option<Face> {
        let all = rows(now);
        // The last line says how many more there are.
        let shown = if all.len() > look::LIST { look::LIST - 1 } else { all.len() };
        let more = all.len() - shown;
        let lines = shown + usize::from(more > 0);
        let mut f = self.blank(WIDTH, 2.0 * look::AROUND_SMALL + lines as f32 * look::ROW);
        let mut says = vec![];
        for (i, row) in all[..shown].iter().enumerate() {
            let y = look::AROUND_SMALL + i as f32 * look::ROW;
            let (act, middle, needs) = (row.at.map(Act::Chat), self.px(y + look::ROW / 2.0), row.does == Does::Needs);
            let time = waited(now.time, row.since);
            let does = match row.does {
                Does::Needs => "needs you",
                Does::Works => "works",
                Does::Done => "is done",
            };
            let name = format!("{}, {}, {does}{}{time}", row.title, row.project, if time.is_empty() { "" } else { ", " });
            if let Some(act) = act {
                self.button(&mut f, [look::AROUND_SMALL, y, WIDTH - 2.0 * look::AROUND_SMALL, look::ROW], None, "", [0, WHITE], act, &format!("Open {name}"), press);
            }
            says.push(name);
            let piece = self.area([18.0, y + 8.0, 4.0, 16.0]);
            f.picture.round_box(piece, piece[2] / 2.0, row.colour());
            let right = self.words(&time, look::TEXT[0], look::NORMAL, 80.0);
            let end = self.px(WIDTH - 16.0);
            right.draw(&mut f.picture, end - right.w, middle, GREY);
            let project = self.words(row.project, look::TEXT[0], look::NORMAL, 100.0);
            let most = (end - right.w - project.w) as f32 / self.scale - 34.0 - 8.0 - 12.0;
            let (weight, colour) = if needs { (look::STRONG, look::NEEDS) } else { (look::NORMAL, WHITE) };
            let title = self.words(row.title, look::TEXT[0], weight, most);
            title.draw(&mut f.picture, self.px(34.0), middle, colour);
            project.draw(&mut f.picture, self.px(34.0) + title.w + self.px(8.0), middle, GREY);
        }
        if more > 0 {
            let words = format!("and {more} more");
            self.words(&words, look::TEXT[0], look::NORMAL, 200.0).draw(&mut f.picture, self.px(34.0), self.px(look::AROUND_SMALL + (shown as f32 + 0.5) * look::ROW), GREY);
            says.push(words);
        }
        f.says = format!("Your agents. {}", says.join(". "));
        (!all.is_empty()).then_some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_has_who_waits_first_and_no_more_than_six_lines() {
        let time = 10 * HOUR;
        let mut now = Now { time, agents: crate::claude::invented(time, 5, 2, 2), ..Now::default() };
        let all: Vec<Does> = rows(&now).iter().map(|r| r.does).collect();
        assert_eq!(all[..2], [Does::Needs; 2]);
        let a = Artist::new(1.0).unwrap();
        let f = a.chart(&now, None).unwrap();
        assert_eq!((f.picture.w, f.picture.h), (360, 12 + 6 * 32));
        assert_eq!(f.buttons.len(), 5, "each line leads to its chat");
        assert!(f.says.ends_with(&format!("and {} more", all.len() - 5)));
        // Done long ago is no news.
        now.agents.iter_mut().for_each(|a| (a.does, a.since) = (Does::Done, time - 2 * HOUR));
        assert!(a.chart(&now, None).is_none());
    }

    #[test]
    fn a_line_keeps_its_chat_when_the_list_changes_before_the_click() {
        let mut now = Now { agents: crate::claude::invented(crate::pictures::TIME, 2, 1, 2), ..crate::pictures::full() };
        let f = Artist::new(1.0).unwrap().main(Form::Chart, &now, None).unwrap();
        now.agents.reverse();
        now.agents.pop();
        let found = |b: &Button| now.agents.iter().find(|a| b.act == Act::Chat(crate::claude::mark(&a.id)));
        let (here, gone): (Vec<_>, Vec<_>) = f.buttons.iter().filter(|b| matches!(b.act, Act::Chat(_))).partition(|b| found(b).is_some());
        assert_eq!((here.len(), gone.len()), (4, 1), "the chat that is gone opens no other one");
        assert!(here.iter().all(|b| b.name.starts_with(&format!("Open {}", found(b).unwrap().title))));
    }

    #[test]
    fn a_chat_outside_of_t3_is_in_the_list_but_no_button() {
        let now = Now { time: HOUR, team: Some(crate::claude::made_up(HOUR)), ..Now::default() };
        let f = Artist::new(1.0).unwrap().chart(&now, None).unwrap();
        assert!(f.buttons.is_empty() && f.picture.h > 12);
    }
}
