//! The list on the left: search, the pages, topics, settings. In a small window only its icons.
use super::*;

const PAGES: [(At, char, &str); 3] = [(At::Screens, '\u{E7F4}', "My screens"), (At::Live, '\u{E714}', "Live"), (At::Still, '\u{E91B}', "Still")];

fn entry(name: &str, sign: Option<char>, on: bool, slim: bool, msg: Msg) -> Node<Msg> {
    let ink = if on { Ink::Main } else { Ink::Second };
    let word = (!slim).then(|| text(name).ink(ink).wide());
    let node = row(sign.map(|s| icon(s).ink(ink)).into_iter().chain(word)).gap(12.0).pads(if slim { 12.0 } else { 10.0 }, 0.0).height(32.0).radius(8.0);
    let node = node.fill(if on { Fill::Veil } else { Fill::None }).hover(Fill::Veil).on(on).name(name).press(msg).key(name);
    if slim { node.tip(name) } else { node }
}

pub fn field(w: &Window) -> Node<Msg> {
    let mut node = kit::field(w.words.as_str(), "Search", Msg::Type);
    if let Kind::Field { icon, enter, .. } = &mut node.kind {
        (*icon, *enter) = (Some('\u{E721}'), Some(Msg::Enter));
    }
    node.key("field")
}

fn topic(w: &Window, n: usize) -> Node<Msg> {
    entry(TOPICS[n], None, w.at == At::Topic(n), false, Msg::Go(At::Topic(n)))
}

pub fn list(w: &Window, slim: bool) -> Node<Msg> {
    let mut middle: Vec<_> = PAGES.iter().map(|(at, sign, name)| entry(name, Some(*sign), w.at == *at, slim, Msg::Go(*at))).collect();
    let find = if slim {
        middle.push(entry("Topics", Some('\u{E8FD}'), matches!(w.at, At::Topic(_)), true, Msg::Menu("Topics".into())));
        entry("Search", Some('\u{E721}'), w.at == At::Words, true, Msg::Menu("Search".into()))
    } else {
        middle.push(row([text("Topics").style(Style::Small).ink(Ink::Muted)]).pad_each(10.0, 18.0, 10.0, 6.0));
        middle.extend((0..TOPICS.len()).map(|n| topic(w, n)));
        field(w)
    };
    let settings = entry("Settings", Some('\u{E713}'), w.at == At::Settings, slim, Msg::Go(At::Settings));
    let list = column([find, scroll(column(middle).gap(2.0), None).key("pages"), settings]).gap(12.0).pad_each(8.0, 12.0, 8.0, 12.0).wide();
    row([list, hair().width(1.0)]).across(Align::Spread).width(if slim { SLIM } else { SIDE }).fill(Fill::Side)
}

/// In a small window: the topics as a menu.
pub fn topics(w: &Window) -> Node<Msg> {
    column((0..TOPICS.len()).map(|n| topic(w, n))).gap(2.0).width(180.0)
}

/// In a small window: the search field, beside its icon.
pub fn finder(w: &Window) -> Node<Msg> {
    column([field(w)]).width(280.0)
}
