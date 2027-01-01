//! One picture that fills the window, and the screens it can go to.
use super::*;

/// The picture that is shown large.
pub struct Open {
    pub card: Card,
    /// The key of the card it grew out of.
    pub from: String,
}

pub fn layer(w: &Window, o: &Open, width: f32, height: f32) -> Layer<Msg> {
    let c = w.card(&o.card.item.id).unwrap_or(&o.card);
    // The small picture is there at once. The large one, or the video, comes over it.
    let mut shown = vec![film(card::still(c), card::moving(c), Play::Always)];
    if !card::live(&c.item) {
        let large = c.file.as_ref().map(|f| f.to_string_lossy().into()).unwrap_or(if c.item.preview.is_empty() { c.item.url.clone() } else { c.item.preview.clone() });
        shown.push(picture(large));
    }
    let mut parts = shown;
    let shape = c.item.width as f32 / c.item.height.max(1) as f32;
    if shape < 1.0 && c.item.width > 0 {
        // An upright one is shown whole, in the middle of its own soft light.
        let side = (1.0 - height * shape / width).max(0.0) / 2.0;
        parts = vec![picture(card::still(c)), row([]).fill(Fill::Dark), pile(parts).at(side, 0.0, 1.0 - side, 1.0)];
    }
    let round = |sign, name: &str, msg| icon_button(sign, name, How::OnPicture, msg).size(40.0, 40.0).key(name);
    let (at, count) = w.beside(o);
    parts.push(row([round('\u{E72B}', "Back", Msg::Back)]).across(Align::Start).pad(16.0));
    let left = if at > 0 { round('\u{E76B}', "Previous wallpaper", Msg::Step(-1)) } else { space() };
    let right = if at + 1 < count { round('\u{E76C}', "Next wallpaper", Msg::Step(1)) } else { space() };
    parts.push(row([left, space(), right]).pads(16.0, 0.0));
    let foot = w.message.iter().map(message).chain([panel(w, c, width)]).map(|n| row([n]).along(Align::Centre));
    parts.push(column(foot).gap(12.0).along(Align::End).pad(24.0));
    let node = pile(parts).fill(Fill::Card).name(c.name.clone());
    Layer { key: "open".into(), node, place: Place::Fill, from: o.from.clone(), close: Some(Msg::Back), modal: true }
}

fn panel(w: &Window, c: &Card, width: f32) -> Node<Msg> {
    let (item, id) = (&c.item, &c.item.id);
    let small = |s: String| text(s).style(Style::Small).ink(Ink::WhiteSoft);
    let size = if item.width > 0 { format!("{} × {}", item.width, item.height) } else { String::new() };
    let license = if item.license == card::source(item) { "" } else { &item.license };
    let line = card::line(c, false);
    let (grade, source) = line.split_once(" · ").unwrap_or(("", &line));
    let mut words = vec![text(&c.name).style(Style::Title).ink(Ink::White), small(card::join([grade, &size, source, &item.author, license])).lines(2)];
    let part = w.progress.get(id).map(|p| p.1);
    if let Some(part) = part {
        // The line can be cut, or a source lets nobody load for a while. Nobody knows which, so it only says whom it waits for.
        let what = if w.stuck(id) { format!("Waiting for {}", card::source(item)) } else { "Downloading".into() };
        words.push(small(part.map_or(what.clone(), |p| format!("{what}, {}%", (p * 100.0) as u32))));
        words.push(row([Node::new(Kind::Bar(part)).name("Download").wide()]).pad_each(0.0, 4.0, 0.0, 0.0));
    } else {
        words.extend(card::soft(c).map(|like| small(format!("Soft: about as sharp as {like}"))));
    }
    let mut parts = vec![column(words).gap(4.0).max_width((width - 480.0).clamp(220.0, 460.0))];

    let screens = &w.view.screens;
    let (many, all) = (screens.len() > 1, !screens.is_empty() && screens.iter().all(|s| s.shows == *id));
    if many {
        parts.push(map::big(w, c));
    }
    // Only this button and the line above change while it is downloaded, so the panel stays as it is.
    let press = match (part, many) {
        (Some(_), _) => button("Cancel", How::Normal, Msg::Cancel(id.clone())),
        (_, true) => button("All screens", How::Normal, Msg::Use(id.clone(), None)).disabled(all),
        _ => button(if all { "In use" } else { "Use" }, How::Main, Msg::Use(id.clone(), None)).disabled(all),
    };
    let more = card::menu(w, c, true).map(|_| icon_button('\u{E712}', "More", How::Quiet, Msg::Menu("more".into())).key("more"));
    parts.push(row([press.width(if many { 100.0 } else { 80.0 }).key("all")].into_iter().chain(more)).gap(4.0));
    row(parts).gap(28.0).pad_each(24.0, 16.0, 16.0, 16.0).fill(Fill::Dark).radius(20.0).line().shadow().key("panel")
}
