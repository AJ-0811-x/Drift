//! Messages in the island: on or off, from which programs, and only with which words in the title.
use super::*;
use drift_island::{Reach, Source};

/// Windows' own pages. Only the person changes something there.
const PAGE: &str = "ms-settings:notifications";
const ACCESS: &str = "ms-settings:privacy-notifications";

pub(super) fn lines(now: &Now) -> Vec<Node<Msg>> {
    let shows = &now.shows;
    let more = "Windows hands over all your notifications. Drift looks only at the programs you choose, shows where a message came from but not what it says, and saves none";
    let on = {
        let shows = shows.clone();
        move |on| Msg::Tell(Tell::Shows(Shows { messages: on, ..shows.clone() }))
    };
    let mut all = vec![line("New messages", more, [switch(shows.messages, "New messages", on).key("messages")])];
    if !shows.messages {
        return all;
    }
    let (says, ink, page) = match now.reach {
        Reach::Open => ("They must be on in Windows, also for each program", Ink::Muted, PAGE),
        Reach::Off => ("They are off in Windows, so no message can show here", Ink::Bad, PAGE),
        Reach::Denied => ("Windows does not let apps read them, so no message can show here", Ink::Bad, ACCESS),
    };
    let words = column([text("Windows notifications"), text(says).style(Style::Small).ink(ink).lines(0)]).wide();
    let open = small("Open settings", Msg::Tell(Tell::Windows(page))).name("Open the notification settings of Windows").key("windows notifications");
    all.push(row([words, open]).gap(12.0).pads(16.0, 8.0).min_height(48.0));
    all.extend((0..shows.sources.len()).map(|n| chosen(shows, n)));
    all.extend(now.senders.as_ref().map(|senders| add(shows, senders)));
    all
}

fn with(shows: &Shows, sources: Vec<Source>) -> Msg {
    Msg::Tell(Tell::Shows(Shows { sources, ..shows.clone() }))
}

fn chosen(shows: &Shows, n: usize) -> Node<Msg> {
    let source = &shows.sources[n];
    let mut rest = shows.sources.clone();
    rest.remove(n);
    let remove = small("Remove", with(shows, rest)).name(format!("Remove {}", source.name)).key(format!("remove sender {}", source.id));
    let shows = shows.clone();
    let words = field(&source.words, "Any title, or words with commas between them", move |words| {
        let mut sources = shows.sources.clone();
        sources[n].words = words;
        with(&shows, sources)
    });
    let label = text("Only when the title contains").style(Style::Small).ink(Ink::Muted);
    let words = words.name(format!("{}: only when the title contains", source.name)).key(format!("words {}", source.id));
    column([row([text(&source.name).wide(), remove]).gap(12.0), label, words]).gap(6.0).pads(16.0, 10.0)
}

fn add(shows: &Shows, senders: &[Source]) -> Node<Msg> {
    let left: Vec<Source> = senders.iter().filter(|s| shows.sources.iter().all(|c| c.id != s.id)).cloned().collect();
    let more = match (shows.sources.is_empty(), left.is_empty()) {
        (true, true) => "None yet. A program comes in with its first notification",
        (true, false) => "Nothing shows until you choose one",
        (false, true) => "Others come in with their first notification",
        (false, false) => "One that is missing comes in with its first notification",
    };
    let names = ["Choose".to_owned()].into_iter().chain(left.iter().map(|s| s.name.clone())).collect();
    let pick = (!left.is_empty()).then(|| {
        let shows = shows.clone();
        let pick = move |n: usize| {
            let new = n.checked_sub(1).and_then(|n| left.get(n)).cloned();
            with(&shows, shows.sources.iter().cloned().chain(new).collect())
        };
        select(names, 0, "Add a program", pick).height(28.0).key("add sender")
    });
    line("Add a program", more, pick)
}

#[cfg(test)]
mod tests {
    use super::{super::tests::*, *};

    fn source(id: &str) -> Source {
        Source { id: id.into(), name: id.to_uppercase(), words: String::new() }
    }

    #[test]
    fn it_is_off_at_first_and_then_nothing_is_chosen() {
        let mut now = Now::default();
        assert!(!now.shows.messages && lines(&now).len() == 1);
        now.shows.messages = true;
        assert!(now.shows.sources.is_empty() && lines(&now).len() == 2, "no list before Windows was asked");
        now.senders = Some(vec![source("team"), source("letters")]);
        assert_eq!(lines(&now).len(), 3);
    }

    #[test]
    fn quick_typing_ends_with_the_last_words_and_keeps_the_other_program() {
        let (mut w, mut win, heard, _) = page(Now { shows: Shows { messages: true, sources: vec![source("team"), source("letters")], ..Shows::default() }, ..Now::default() });
        for end in 1..=7 {
            let mut sources = w.seen().shows.sources;
            sources[1].words = "harbour"[..end].into();
            let msg = with(&w.seen().shows, sources);
            w.update(msg, &mut win);
        }
        settle(&mut w, &mut win, &heard);
        assert_eq!(w.now.shows.sources, [source("team"), Source { words: "harbour".into(), ..source("letters") }]);
    }
}
