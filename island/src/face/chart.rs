//! Who is working, as a tree: the one that leads on top, its projects below, each with its chats. All sizes are for a screen at 100 %.
use super::*;
use crate::claude::{Chat, Project};

/// Opaque, because the lines go on below the cards and meet each other.
const CARD: u32 = 0xff1c_1c1e;
const TOP: u32 = 0xff2c_2c2e;
const LINES: u32 = 0xff48_484a;

const MARGIN: f32 = 16.0;
const GAP: f32 = 14.0;
/// From the left of a column to its line, and to its cards.
const RAIL: f32 = 8.0;
const INDENT: f32 = 20.0;
/// From one line of a title to the next, and what is more between two chats.
const ROW: f32 = 17.0;
const APART: f32 = 6.0;
const QUIET: f32 = 24.0;
/// The button that leads here has to be inside of it, or it would close under the mouse. Own buttons above it push it down as far as `more`.
const LOW: f32 = 176.0;

fn column(cols: usize) -> f32 {
    if cols == 1 { 344.0 } else { 280.0 }
}

fn width(cols: usize) -> f32 {
    2.0 * MARGIN + cols as f32 * (column(cols) + GAP) - GAP
}

/// A project, and how many of its chats are shown. Without chats it is only a name.
#[derive(Debug, PartialEq)]
struct Card {
    of: usize,
    col: usize,
    y: f32,
    h: f32,
    shown: usize,
}

#[derive(Debug, Default)]
struct Plan {
    cols: usize,
    h: f32,
    /// The most lines of a title, and how many chats of the lead are shown.
    lines: usize,
    shown: usize,
    /// Where the top card ends.
    top: f32,
    cards: Vec<Card>,
    /// Projects that have no place.
    hidden: usize,
}

/// So many of them show when there is a place for `most`. A line that says "+1 more" is as high as that one.
fn shown(all: usize, most: usize) -> usize {
    if all <= most + 1 { all } else { most }
}

/// `teams`: for each project the lines that its titles need in one column, and in more than one. First the lead's own chats.
/// When it is too high it gets wider, then the titles get shorter, then chats and at last projects are left out.
fn plan(lead: &[[usize; 2]], teams: &[Vec<[usize; 2]>], [wide, high]: [f32; 2]) -> Plan {
    let active = teams.iter().filter(|t| !t.is_empty()).count();
    let first = if active == 0 && teams.len() > 6 { 2 } else { active.clamp(1, 3) };
    let last = (1..=3).rev().find(|c| width(*c) <= wide).unwrap_or(1);
    let mut p = Plan::default();
    for (lines, chats, projects) in [(2, 99, 12), (1, 99, 12), (1, 5, 12), (1, 3, 12), (1, 1, 12), (1, 1, 8), (1, 1, 5), (1, 1, 2)] {
        for cols in first.min(last)..=last {
            let rows = |t: &[[usize; 2]]| {
                let n = shown(t.len(), chats);
                let all: f32 = t[..n].iter().map(|l| l[(cols > 1) as usize].min(lines) as f32 * ROW + APART).sum();
                (n, all + if n < t.len() { ROW + APART } else { 0.0 })
            };
            let (n, own) = rows(lead);
            let top = MARGIN + if n > 0 { 54.0 + own } else { 56.0 };
            let mut ends = vec![top + if cols > 1 { 24.0 } else { GAP }; cols];
            let mut cards = vec![];
            for (of, team) in teams.iter().enumerate().take(projects) {
                let (shown, rows) = rows(team);
                let h = if shown > 0 { 33.0 + rows } else { QUIET };
                let col = (0..cols).min_by(|a, b| ends[*a].total_cmp(&ends[*b])).unwrap_or(0);
                cards.push(Card { of, col, y: ends[col], h, shown });
                ends[col] += h + if shown > 0 { 10.0 } else { 0.0 };
            }
            let hidden = teams.len() - cards.len();
            let low = cards.iter().map(|c| c.y + c.h).fold(top, f32::max);
            let h = low + MARGIN + if hidden > 0 { 22.0 } else { 0.0 };
            p = Plan { cols, h: h.max(LOW), lines, shown: n, top, cards, hidden };
            if h <= high {
                return p;
            }
        }
    }
    p
}

fn ago(since: u64, time: u64) -> String {
    match time.saturating_sub(since) / 60_000 {
        _ if since == 0 => String::new(),
        0 => "now".into(),
        m @ 1..60 => format!("{m} min"),
        m @ 60..2880 => format!("{} h", m / 60),
        m => format!("{} days", m / 1440),
    }
}

/// How many work, and how many wait for the person.
fn count(team: &[Project]) -> [usize; 2] {
    let waits = team.iter().flat_map(|p| &p.chats).filter(|c| c.waits).count();
    [team.iter().map(|p| p.chats.len()).sum::<usize>() - waits, waits]
}

fn working(n: usize) -> String {
    match n {
        0 => "Nothing is working".into(),
        1 => "1 chat working".into(),
        n => format!("{n} chats working"),
    }
}

fn needs(n: usize) -> String {
    format!("{n} {} you", if n == 1 { "needs" } else { "need" })
}

impl Artist {
    /// The last row of the tools: the button that leads to the chart, and the week beside it. `more`: how high the own buttons above it are.
    pub(super) fn who(&self, f: &mut Face, team: &[Project], week: Option<u8>, more: f32, press: Press) {
        let [works, waits] = count(team);
        let (text, ink) = if waits > 0 { (needs(waits), ORANGE) } else { (working(works), if works > 0 { WHITE } else { GREY }) };
        self.button(f, [12.0, more + 128.0, 173.0, 36.0], Some(("\u{e716}", 16.0)), &text, [PLATE, ink], Act::Chart, &format!("{text}, show who is working"), press);
        if let Some(week) = week {
            let (y, colour) = (self.px(more + 146.0), if week >= 85 { ORANGE } else { WHITE });
            self.words("Week", 13.0, 400, 60.0).draw(&mut f.picture, self.px(203.0), y, GREY);
            let mut line = self.area([243.0, more + 143.0, 70.0, 6.0]);
            f.picture.round_box(line, line[3] / 2.0, PLATE);
            line[2] = (line[2] * week.min(100) as f32 / 100.0).max(line[3]);
            f.picture.round_box(line, line[3] / 2.0, colour);
            let number = self.words(&format!("{week} %"), 13.0, 600, 60.0);
            number.draw(&mut f.picture, self.px(358.0) - number.w, y, colour);
            f.says += &format!(", Claude's week {week} %");
        }
    }

    pub(super) fn chart(&self, team: &[Project], time: u64, more: f32) -> Face {
        let lead = team.iter().find(|p| p.leads);
        let team: Vec<&Project> = team.iter().filter(|p| !p.leads).collect();
        let own = lead.map_or(&[][..], |l| &l.chats);
        let need = |chats: &[Chat], cards: [f32; 2]| -> Vec<[usize; 2]> {
            chats.iter().map(|c| cards.map(|card| self.title(&c.title, 2, self.room_of(c, time, card)).len())).collect()
        };
        let teams: Vec<_> = team.iter().map(|p| need(&p.chats, [1, 2].map(|cols| column(cols) - INDENT))).collect();
        let mut p = plan(&need(own, [column(1) - 2.0; 2]), &teams, [self.screen[0] - 40.0, (self.screen[1] * 0.75).min(640.0)]);
        p.h = p.h.max(LOW + more);
        let w = width(p.cols);
        let mut f = self.blank(w, p.h);

        let box_w = column(1);
        let left = (w - box_w) / 2.0;
        self.lines(&mut f.picture, &p, w / 2.0);
        f.picture.round_box(self.area([left, MARGIN, box_w, p.top - MARGIN]), self.px(14.0) as f32, TOP);
        let name = lead.map_or("Claude", |l| &l.name);
        self.words(name, 15.0, 600, box_w - 28.0).draw(&mut f.picture, self.px(left + 14.0), self.px(MARGIN + 20.0), WHITE);
        let all = lead.into_iter().chain(team.iter().copied()).flat_map(|p| &p.chats);
        let (waits, all) = (all.clone().filter(|c| c.waits).count(), all.count());
        let sum = if waits == 0 { working(all) } else if waits < all { working(all - waits) + "," } else { String::new() };
        let words = self.words(&sum, 13.0, 400, 200.0);
        words.draw(&mut f.picture, self.px(left + 14.0), self.px(MARGIN + 40.0), GREY);
        if waits > 0 {
            let x = self.px(left + 14.0) + if sum.is_empty() { 0 } else { words.w + self.px(4.0) };
            self.words(&needs(waits), 13.0, 400, 110.0).draw(&mut f.picture, x, self.px(MARGIN + 40.0), ORANGE);
        }
        f.says = format!("Who is working. {name}: {}.", if waits > 0 { format!("{sum} {}", needs(waits)).trim_start().to_string() } else { sum });
        self.chats(&mut f, own, p.shown, p.lines, [left + 2.0, MARGIN + 62.0, box_w - 2.0], time);

        for c in &p.cards {
            let (project, x, card) = (team[c.of], MARGIN + c.col as f32 * (column(p.cols) + GAP) + INDENT, column(p.cols) - INDENT);
            f.says += &format!(" {}:", project.name);
            if c.shown == 0 {
                self.words(&project.name, 12.0, 400, card - 12.0).draw(&mut f.picture, self.px(x + 6.0), self.px(c.y + 12.0), GREY);
                f.says += " quiet.";
                continue;
            }
            f.picture.round_box(self.area([x, c.y, card, c.h]), self.px(12.0) as f32, CARD);
            self.words(&project.name, 13.0, 600, card - 24.0).draw(&mut f.picture, self.px(x + 12.0), self.px(c.y + 19.0), WHITE);
            self.chats(&mut f, &project.chats, c.shown, p.lines, [x, c.y + 41.0, card], time);
        }
        if p.hidden > 0 {
            let text = format!("and {} more {}", p.hidden, if p.hidden == 1 { "project" } else { "projects" });
            let words = self.words(&text, 12.0, 400, 200.0);
            let x = (f.picture.w - words.w) / 2;
            words.draw(&mut f.picture, x, self.px(p.h - 20.0), GREY);
            f.says += &format!(" {text}.");
        }
        f
    }

    /// The chats of a card: a dot, the title, and since when or what it needs.
    fn chats(&self, f: &mut Face, chats: &[Chat], shown: usize, lines: usize, [x, mut y, w]: [f32; 3], time: u64) {
        for c in &chats[..shown] {
            let colour = if c.waits { ORANGE } else { GREEN };
            f.picture.round_box(self.area([x + 12.0, y - 3.5, 7.0, 7.0]), self.px(7.0) as f32 / 2.0, colour);
            let end = self.end(c, time);
            end.draw(&mut f.picture, self.px(x + w - 12.0) - end.w, self.px(y), if c.waits { ORANGE } else { GREY });
            for line in self.title(&c.title, lines, self.room_of(c, time, w)) {
                line.draw(&mut f.picture, self.px(x + 27.0), self.px(y), WHITE);
                y += ROW;
            }
            y += APART;
            f.says += &format!(" {}, {};", c.title, if c.waits { "needs you".into() } else { ago(c.since, time) });
        }
        if shown < chats.len() {
            let text = format!("+{} more", chats.len() - shown);
            self.words(&text, 12.0, 400, 100.0).draw(&mut f.picture, self.px(x + 27.0), self.px(y), GREY);
            f.says += &format!(" {text}.");
        }
    }

    fn end(&self, c: &Chat, time: u64) -> Words {
        self.words(&if c.waits { "needs you".into() } else { ago(c.since, time) }, 12.0, 400, 80.0)
    }

    /// How wide the first line of a title can be in a card, and the others. Only the first one has something at its right.
    fn room_of(&self, c: &Chat, time: u64, card: f32) -> [i32; 2] {
        let all = self.px(card - 39.0);
        [all - self.end(c, time).w - self.px(10.0), all]
    }

    /// A title in at most so many lines. It breaks at spaces, and what does not fit ends with dots.
    /// shortcut: a title without spaces stays on one line, split by characters when a language needs it
    fn title(&self, title: &str, lines: usize, room: [i32; 2]) -> Vec<Words> {
        let write = |text: &str, most: i32| self.pen.words(text, 13.0 * self.scale, 400, most);
        let end = title.char_indices().nth(200).map_or(title.len(), |(i, _)| i);
        let (mut rest, mut done) = (&title[..end], vec![]);
        loop {
            let most = room[done.len().min(1)];
            let all = write(rest, i32::from(i16::MAX));
            if all.w <= most {
                done.push(all);
                return done;
            }
            // From a little after where it should end, back to the first space where it fits.
            let near = rest.len() * most as usize / all.w as usize + 4;
            let fits = rest.match_indices(' ').rev().filter(|(i, _)| *i <= near).find_map(|(i, _)| Some((i, write(&rest[..i], i32::from(i16::MAX)))).filter(|(_, l)| l.w <= most));
            match fits.filter(|_| done.len() + 1 < lines) {
                Some((i, line)) => {
                    done.push(line);
                    rest = &rest[i + 1..];
                }
                None => {
                    done.push(write(rest, most - 2)); // words come with a pixel more on each side
                    return done;
                }
            }
        }
    }

    /// From the top card down to a bar, from there down beside each column, and a round branch to each card.
    fn lines(&self, to: &mut Picture, p: &Plan, middle: f32) {
        let (thick, round, px) = (self.px(1.25).max(1) as f32, self.px(7.0) as f32, |v: f32| self.px(v) as f32);
        // A piece of the outline of a round box. What is outside of `part` is not drawn.
        let mut piece = |part: [f32; 4], [x, y, w, h]: [f32; 4]| {
            let inner = [x + thick, y + thick, w - 2.0 * thick, h - 2.0 * thick];
            to.fill(part, LINES, |a, b| distance(a, b, [x, y, w, h], round).max(-distance(a, b, inner, round - thick)));
        };
        let rail = |col: usize| px(MARGIN + col as f32 * (column(p.cols) + GAP) + RAIL);
        let at = |c: &Card| px(c.y + if c.shown > 0 { 19.0 } else { 12.0 });
        let end = |col: usize| p.cards.iter().filter(|c| c.col == col).map(at).fold(0.0, f32::max);
        let used = (0..p.cols).filter(|c| end(*c) > 0.0).count();
        let (top, bar, far) = (px(p.top) - 1.0, px(p.top + 12.0), 4.0 * round);
        for c in &p.cards {
            let (x, y) = (rail(c.col), at(c));
            piece([x, y - round, px(INDENT - RAIL), round + thick], [x, y + thick - far, far, far]);
        }
        let straight = |x: f32, from: f32, to: f32| ([x, from, thick, to - from], [x, from - far, far, to - from + 2.0 * far]);
        match used {
            0 => {}
            1 => {
                let (a, b) = straight(rail(0), top, end(0) - round);
                piece(a, b);
            }
            _ => {
                let (a, b, m) = (rail(0), rail(used - 1) + thick, px(middle));
                let all = [a, bar, b - a, 9999.0];
                piece([a, bar, m - a, end(0) - round - bar], all);
                piece([m, bar, b - m, end(used - 1) - round - bar], all);
                let (part, all) = straight(m, top, bar);
                piece(part, all);
                for col in 1..used - 1 {
                    let (part, all) = straight(rail(col), bar, end(col) - round);
                    piece(part, all);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::{made_up, worst};

    const TIME: u64 = 1_798_363_320_000;

    #[test]
    fn a_plan_fits_the_screen_and_no_card_lies_on_another() {
        let team = |sizes: &[usize]| sizes.iter().map(|n| vec![[1, 2]; *n]).collect::<Vec<_>>();
        let cases: [(usize, Vec<usize>); 8] =
            [(0, vec![]), (1, vec![1]), (0, vec![0; 12]), (3, vec![3; 11]), (30, vec![]), (1, vec![30]), (2, vec![9, 1, 0, 0, 0]), (4, vec![2; 40])];
        for screen in [[813.0, 340.0], [1240.0, 540.0], [1880.0, 640.0]] {
            for (own, sizes) in &cases {
                let p = plan(&vec![[1, 2]; *own], &team(sizes), screen);
                assert!(p.h <= screen[1] && p.h >= LOW && width(p.cols) <= screen[0], "{own} {sizes:?} {screen:?}: {p:?}");
                assert_eq!(p.cards.len() + p.hidden, sizes.len());
                for (i, a) in p.cards.iter().enumerate() {
                    assert!(a.y >= p.top && a.y + a.h <= p.h);
                    assert!(a.shown > 0 || sizes[a.of] == 0, "who works is never shown as quiet");
                    assert!(p.cards[..i].iter().all(|b| b.col != a.col || b.y + b.h <= a.y), "{p:?}");
                }
            }
        }
        let p = plan(&[], &team(&[1, 1, 1, 0]), [1240.0, 540.0]);
        assert_eq!((p.cols, p.lines), (3, 2), "a column for each that works, and whole titles while there is room");
    }

    #[test]
    fn a_title_keeps_its_words_and_its_room() {
        let artist = Artist::new(1.5).unwrap();
        let room = [200, 300];
        for p in worst(TIME).iter().chain(&made_up(TIME)) {
            for c in &p.chats {
                let lines = artist.title(&c.title, 2, room);
                assert!((1..=2).contains(&lines.len()) && lines.iter().zip(room).all(|(l, most)| l.w <= most), "{}", c.title);
            }
        }
        assert_eq!(artist.title("Short", 2, room).len(), 1);
        assert_eq!(artist.title("", 2, room).len(), 1);
        assert_eq!(artist.title("Two words that go on to a second line", 2, room).len(), 2);
    }

    #[test]
    fn it_says_what_it_shows() {
        let artist = Artist::new(1.0).unwrap();
        let says = artist.chart(&made_up(TIME), TIME, 0.0).says;
        assert!(says.starts_with("Who is working. Studio lead: 5 chats working, 1 needs you. Plan the week, 41 min;"), "{says}");
        assert!(says.contains("Bakery website: Which photo goes on top?, needs you; Order page for phones, 12 min;") && says.contains("Choir notes: quiet."), "{says}");
        assert!(artist.chart(&[], TIME, 0.0).says.contains("Claude: Nothing is working."));
        // The mouse is still on the button after the click. Outside of the chart it would close it again.
        for more in [0.0, OWN] {
            let mut tools = artist.blank(376.0, more + 176.0);
            artist.who(&mut tools, &[], None, more, None);
            let button = tools.buttons[0].area;
            let chart = artist.chart(&[], TIME, more).picture;
            assert!(button[1] + button[3] <= chart.h, "{more}: {button:?} in a chart of {}", chart.h);
        }
        let waits = made_up(TIME).into_iter().map(|mut p| { p.chats.retain(|c| c.waits); p }).collect::<Vec<_>>();
        assert!(artist.chart(&waits, TIME, 0.0).says.contains("Studio lead: 1 needs you."));
        assert_eq!([0, 59, 60, 2879, 2880].map(|m| ago(TIME - m * 60_000, TIME)), ["now", "59 min", "1 h", "47 h", "2 days"]);
    }
}
