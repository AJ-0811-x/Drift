//! One wallpaper: its picture, its two lines of text, its menu. The same on every page.
use super::*;
use crate::store::{Item, DEFAULT};

pub fn live(item: &Item) -> bool {
    item.id == DEFAULT || VIDEOS.contains(&item.ext.as_str())
}

/// Its file is on this computer.
pub fn here(c: &Card) -> bool {
    c.file.is_some() || c.item.id == DEFAULT
}

fn path(p: &Path) -> String {
    p.to_string_lossy().into()
}

/// The address of its small picture.
pub fn still(c: &Card) -> String {
    match (&c.still, &c.file) {
        (Some(p), _) => path(p),
        (None, Some(p)) if c.item.thumb.is_empty() && !live(&c.item) => path(p),
        _ => c.item.thumb.clone(),
    }
}

/// The address of what moves. Empty for a still wallpaper.
pub fn moving(c: &Card) -> String {
    match &c.file {
        _ if !live(&c.item) => String::new(),
        Some(p) => path(p),
        None => c.item.preview.clone(),
    }
}

/// What people call this many pixels on the longer side.
fn grade(long: u32) -> &'static str {
    match long {
        0 => "",
        3840.. => "4K",
        2560.. => "2K",
        1920.. => "1080p",
        _ => "720p",
    }
}

/// What it really looks like, when the file has much less detail than its size says.
pub fn soft(c: &Card) -> Option<&'static str> {
    let long = c.item.width.max(c.item.height);
    (c.sharp > 0 && c.sharp * 10 < long * 6).then(|| grade([2560, 1920, 1280].into_iter().min_by_key(|g| c.sharp.abs_diff(*g)).unwrap_or(0)))
}

pub fn source(item: &Item) -> &str {
    match item.id.split('-').next().unwrap_or_default() {
        DEFAULT => "Comes with Drift",
        "pixabay" => "Pixabay",
        "pexels" => "Pexels",
        "commons" => "Wikimedia Commons",
        "file" => "Your own",
        _ => &item.license,
    }
}

pub fn join<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    let parts: Vec<S> = parts.into_iter().filter(|p| !p.as_ref().is_empty()).collect();
    parts.iter().map(S::as_ref).collect::<Vec<_>>().join(" · ")
}

/// "Soft 4K · Pixabay". `mixed`: live and still ones stand together, so it says which are live.
pub fn line(c: &Card, mixed: bool) -> String {
    let size = grade(c.item.width.max(c.item.height));
    let size = if soft(c).is_some() { format!("Soft {size}") } else { size.into() };
    let away = c.item.url.is_empty() && !here(c);
    join([if mixed && live(&c.item) { "Live" } else { "" }, &size, if away { "Not on this computer" } else { source(&c.item) }])
}

/// The same, and "Tall" for an upright one in a list of wide ones, where only its middle can be seen.
fn words(c: &Card, tall: bool, mixed: bool) -> String {
    join([if !tall && c.item.height > c.item.width { "Tall" } else { "" }, &line(c, mixed)])
}

/// The names of the screens that show it now.
fn seen_on<'a>(w: &'a Window, id: &str) -> Vec<&'a str> {
    w.view.screens.iter().filter(|s| s.shows == id).map(|s| s.name.as_str()).collect()
}

/// `place`: the list it stands in, "mine" or "found". Its key is "mine:pixabay-1".
pub fn card(w: &Window, c: &Card, place: &str, tall: bool, mixed: bool) -> Node<Msg> {
    let id = &c.item.id;
    let (key, on, words) = (format!("{place}:{id}"), seen_on(w, id), words(c, tall, mixed));
    let parts = [film(still(c), moving(c), Play::Hover), over(w, c, &key, tall)];
    let name = if on.is_empty() { format!("{}, {words}", c.name) } else { format!("{}, {words}, on {}", c.name, on.join(" and ")) };
    let shape = if tall { 9.0 / 16.0 } else { 1.6 };
    column([
        pile(parts).ratio(shape).fill(Fill::Card).radius(12.0).ring(!on.is_empty()).name(name).press(Msg::Open(key.clone())).menu(Msg::Menu(key.clone())).key(key),
        column([text(&c.name), text(words).style(Style::Small).ink(Ink::Muted)]).gap(2.0),
    ])
    .gap(10.0)
}

/// What lies on the picture: the menu and the screens under the mouse, or the download.
fn over(w: &Window, c: &Card, key: &str, tall: bool) -> Node<Msg> {
    let id = &c.item.id;
    let foot = match w.progress.get(id) {
        // On its own dark strip: at the edge of the picture a white line would melt into a white page.
        Some((_, part)) => {
            let bar = Node::new(Kind::Bar(*part)).name(format!("Downloading {}", c.name)).wide();
            let cancel = button("Cancel", How::Quiet, Msg::Cancel(id.clone())).name(format!("Cancel {}", c.name)).key(format!("{key} cancel"));
            row([bar, cancel]).gap(4.0).pad_each(14.0, 2.0, 2.0, 2.0).wide().fill(Fill::Dark).radius(12.0)
        }
        None => {
            let more = format!("more {key}");
            let more = if menu(w, c, false).is_some() { icon_button('\u{E712}', "More", How::OnPicture, Msg::Menu(more.clone())).key(more) } else { space() };
            row([more, space(), map::small(w, c, key, tall)]).across(Align::End).wide()
        }
    };
    let foot = row([foot]).across(Align::End).pad(8.0);
    if w.busy(id) { foot } else { foot.shy() }
}

/// An empty place while the pictures are on their way. As high as a card, so nothing moves when they come.
pub fn empty<M>(tall: bool) -> Node<M> {
    column([row([]).ratio(if tall { 9.0 / 16.0 } else { 1.6 }).fill(Fill::Card).radius(12.0), row([]).height(38.0)]).gap(10.0)
}

pub fn choose(name: &str, sign: char, msg: Msg) -> Node<Msg> {
    row([icon(sign), text(name).wide()]).gap(12.0).pads(12.0, 0.0).height(32.0).radius(6.0).hover(Fill::Veil).name(name).press(msg).key(name)
}

/// What the right mouse button offers. `open`: the opened picture has its own buttons for the screens. None: there is nothing to do with it,
/// like the included one that is on every screen.
pub fn menu(w: &Window, c: &Card, open: bool) -> Option<Node<Msg>> {
    let (item, id) = (&c.item, &c.item.id);
    let (many, all) = (w.view.screens.len() > 1, w.view.screens.iter().all(|s| s.shows == *id));
    let mut rows = vec![];
    if !open && !all && !w.busy(id) {
        rows.push(choose(if many { "Use on all screens" } else { "Use" }, '\u{E7F4}', Msg::Use(id.clone(), None)));
    }
    if w.mine(id).is_none() && !w.busy(id) {
        rows.push(choose("Add to your wallpapers", '\u{E710}', Msg::Keep(id.clone())));
    }
    if item.page.starts_with("https://") {
        let site = match item.id.split('-').next() {
            Some("pixabay" | "pexels" | "commons") => format!("Open on {}", source(item)),
            _ => "Open its web page".into(),
        };
        rows.push(choose(&site, '\u{E8A7}', Msg::Ask(Ask::Open { url: item.page.clone() })));
    }
    if w.mine(id).is_some() && id != DEFAULT {
        rows.push(choose("Remove", '\u{E74D}', Msg::Remove(id.clone())));
    }
    (!rows.is_empty()).then(|| column(rows))
}
