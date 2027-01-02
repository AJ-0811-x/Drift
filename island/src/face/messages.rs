//! Messages that wait: the number of each program, and for a moment where a new one came from.
use super::*;
use crate::now::{Arrived, Waiting};

/// So many programs have room in the pill and in the large one.
const ROOM: usize = 3;

fn number(n: u32) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

impl Artist {
    /// The program's own icon, or its first letter.
    fn program(&self, from: Option<&Waiting>, size: f32) -> Picture {
        let s = self.px(size);
        let corners = s as f32 * 0.24;
        if let Some(icon) = from.and_then(|f| f.icon.as_ref()) {
            return icon.sized(s, s);
        }
        let mut p = Picture::new(s, s);
        p.round_box([0.0, 0.0, s as f32, s as f32], corners, 0xff3a_3a3c);
        let letter = from.and_then(|f| f.name.chars().next()).unwrap_or('\u{2022}').to_uppercase().to_string();
        let letter = self.words(&letter, size * 0.55, 600, size);
        letter.draw(&mut p, (s - letter.w) / 2, s / 2, WHITE);
        p
    }

    /// For the round piece: how many there are in all.
    pub(super) fn waiting_badge(&self, now: &Now, size: f32) -> Picture {
        let s = self.px(size);
        let mut p = Picture::new(s, s);
        let text = self.words(&number(all(now)), look::TEXT[0], look::STRONG, size * 2.0);
        text.draw(&mut p, (s - text.w) / 2, s / 2, WHITE);
        p
    }

    pub(super) fn waiting_says(&self, now: &Now) -> String {
        let each: Vec<String> = now.messages.iter().map(|m| format!("{} {}", m.name, m.number)).collect();
        format!("Messages: {}", each.join(", "))
    }

    /// The time, and for each program its icon and its number.
    pub(super) fn waiting_small(&self, now: &Now) -> Face {
        let mut f = self.line(None, &[(&time_of_day(now.time), WHITE, 90.0)]);
        let mut x = f.picture.w + self.px(2.0);
        for from in now.messages.iter().take(ROOM) {
            let (icon, n) = (self.program(Some(from), 20.0), self.words(&number(from.number), look::TEXT[0], look::STRONG, 60.0));
            f.picture = f.picture.wider(x + icon.w + self.px(6.0) + n.w + self.px(14.0));
            f.picture.lay(&icon, x, (f.picture.h - icon.h) / 2, 1.0);
            x += icon.w + self.px(6.0);
            n.draw(&mut f.picture, x, self.px(SMALL / 2.0), WHITE);
            x += n.w + self.px(14.0);
        }
        f
    }

    /// Where, and the first name of whom. A press opens the program.
    pub(super) fn message(&self, came: &Arrived, now: &Now) -> (Face, String) {
        let at = now.messages.iter().position(|m| m.id == came.id);
        let from = at.and_then(|i| now.messages.get(i));
        let words = [(came.place.as_str(), WHITE, 190.0), (came.from.as_str(), GREY, 110.0)];
        let mut f = self.line(Some(self.program(from, 20.0)), &words[..if came.from.is_empty() { 1 } else { 2 }]);
        let says = message_says(came, now);
        if let Some(at) = at {
            f.buttons.push(Button { area: [0, 0, f.picture.w, f.picture.h], name: says.clone(), act: Act::Open(at as u8) });
        }
        (f, says)
    }

    /// Over a title bar: how many there are, and while a new one is told its place, with the name when both have room.
    pub(super) fn waiting_brief(&self, now: &Now) -> (String, Option<Words>) {
        let Some(crate::now::News::Message(came)) = &now.news else { return (number(all(now)), None) };
        let words = |text: &str| self.words(text, 12.0, 600, 2.0 * TITLE);
        let whom = (!came.from.is_empty()).then(|| words(&came.from)).filter(|w| words(&came.place).w + self.px(5.0) + w.w <= self.px(TITLE));
        (came.place.clone(), whom)
    }

    pub(super) fn waiting_brief_says(&self, now: &Now) -> String {
        match &now.news {
            Some(crate::now::News::Message(came)) => message_says(came, now),
            _ => self.waiting_says(now),
        }
    }

    /// One row: a button for each program, and one that clears the numbers. Alone a program has room for its name.
    pub(super) fn waiting_large(&self, now: &Now, press: Press) -> Option<Face> {
        now.messages.first()?;
        // The sign of a muted microphone needs the place of one.
        let (many, room) = (now.messages.len(), ROOM - usize::from(now.muted));
        let shown = if many > room { room - 1 } else { many };
        let (mut x, mut cells) = (6.0, vec![]);
        for from in &now.messages[..shown] {
            let name = (many == 1).then(|| self.cell(&from.name, "", look::STRONG, 120.0));
            let (n, wide) = self.cell(&number(from.number), "", look::STRONG, 60.0);
            let at = x + 34.0 + name.as_ref().map_or(0.0, |(_, w)| w + 8.0);
            cells.push((x, name, at, n));
            x = at + wide + 10.0;
        }
        // shortcut: a program behind "+3" cannot be opened from here; a list when somebody has that many
        let more = (many > shown).then(|| self.cell(&format!("+{}", many - shown), "", look::STRONG, 60.0));
        let at = x + 4.0;
        x = more.as_ref().map_or(x, |(_, wide)| at + wide + 8.0) + 4.0;
        let (mut f, middle) = (self.blank(x + KEY + 6.0, ROW), self.px(ROW / 2.0));
        for (i, (from, (x, name, at, n))) in now.messages.iter().zip(cells).enumerate() {
            let says = format!("Open {}, {} {}", from.name, from.number, if from.number == 1 { "message" } else { "messages" });
            self.button(&mut f, [x, 6.0, at - x + n.w as f32 / self.scale + 10.0, KEY], None, "", [0, WHITE], Act::Open(i as u8), &says, press);
            let icon = self.program(Some(from), 20.0);
            f.picture.lay(&icon, self.px(x + 8.0), middle - icon.h / 2, 1.0);
            if let Some((name, _)) = name {
                name.draw(&mut f.picture, self.px(x + 34.0), middle, WHITE);
            }
            n.draw(&mut f.picture, self.px(at), middle, if many == 1 { GREY } else { WHITE });
        }
        if let Some((more, _)) = more {
            more.draw(&mut f.picture, self.px(at), middle, GREY);
        }
        self.cross_at(&mut f, [x, 6.0], look::CROSS_PLATE, Act::Clear, "Clear the numbers", press);
        f.says = self.waiting_says(now);
        if now.muted {
            let sign = f.picture.w - self.px(6.0);
            self.mic_off(&mut f, now);
            self.give_back(&mut f, sign, now);
        }
        Some(f)
    }
}

fn message_says(came: &Arrived, now: &Now) -> String {
    let from = now.messages.iter().find(|m| m.id == came.id).map_or("a program", |f| &f.name);
    let whom = if came.from.is_empty() { String::new() } else { format!(", from {}", came.from) };
    format!("New message in {from}, {}{whom}", came.place)
}

fn all(now: &Now) -> u32 {
    now.messages.iter().map(|m| m.number).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(numbers: &[u32]) -> Now {
        let messages = numbers.iter().enumerate().map(|(i, n)| Waiting { id: i.to_string(), name: format!("Program {i}"), icon: None, number: *n }).collect();
        Now { messages, ..Now::default() }
    }

    #[test]
    fn each_row_opens_its_own_program_and_no_button_lies_on_another() {
        let artist = Artist::new(1.0).unwrap();
        for (many, acts) in [(1, 2), (3, 4), (9, 3)] {
            let f = artist.main(Form::Large(Thing::Messages), &waits(&vec![500; many]), None).unwrap();
            assert_eq!(f.buttons.len(), acts);
            assert_eq!((f.buttons[0].act, f.buttons[acts - 1].act), (Act::Open(0), Act::Clear));
            let apart = |a: [i32; 4], b: [i32; 4]| a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0];
            assert!(f.buttons.iter().enumerate().all(|(i, a)| f.buttons[i + 1..].iter().all(|b| apart(a.area, b.area))));
            assert!(f.picture.w <= WIDE as i32 + 35 && f.picture.h == ROW as i32, "as small as the other cards");
        }
    }

    #[test]
    fn a_muted_microphone_has_its_way_back_beside_the_messages() {
        let artist = Artist::new(1.0).unwrap();
        for many in [1, 2, 3, 9] {
            let f = artist.main(Form::Large(Thing::Messages), &Now { muted: true, ..waits(&vec![500; many]) }, None).unwrap();
            let [.., clear, tools] = &f.buttons[..] else { panic!("no buttons") };
            assert_eq!((clear.act, tools.act), (Act::Clear, Act::Sign));
            assert!(clear.area[0] + clear.area[2] <= tools.area[0] && tools.area[0] + tools.area[2] == f.picture.w);
            assert!(f.picture.w <= WIDE as i32, "{}", f.picture.w);
        }
    }

    #[test]
    fn over_a_title_bar_the_name_gives_way_to_a_long_place() {
        let artist = Artist::new(1.0).unwrap();
        let brief = |place: &str| {
            let now = Now { news: Some(crate::now::News::Message(Arrived { id: "0".into(), place: place.into(), from: "Mina".into() })), ..waits(&[3]) };
            (artist.waiting_brief(&now).1.is_some(), artist.main(Form::Brief(Thing::Messages, None), &now, None).unwrap())
        };
        let ((short, f), (long, wide)) = (brief("#harbour"), brief("Quarterly planning with the whole Lisbon team"));
        assert!(short && !long && wide.picture.w <= 170, "{}", wide.picture.w);
        assert_eq!(f.says, "New message in Program 0, #harbour, from Mina");
        assert_eq!(artist.waiting_brief(&waits(&[3, 2])).0, "5");
    }

    #[test]
    fn a_pop_up_opens_the_program_it_came_from() {
        let artist = Artist::new(1.0).unwrap();
        let came = |id: &str| Some(crate::now::News::Message(Arrived { id: id.into(), place: "#harbour".into(), from: "Mina".into() }));
        let f = artist.main(Form::News, &Now { news: came("1"), ..waits(&[1, 2]) }, None).unwrap();
        assert_eq!((f.buttons[0].act, f.says.as_str()), (Act::Open(1), "New message in Program 1, #harbour, from Mina"));
        let f = artist.main(Form::News, &Now { news: came("gone"), ..waits(&[1, 2]) }, None).unwrap();
        assert!(f.buttons.is_empty(), "read in the meantime: nothing wrong opens");
    }
}
