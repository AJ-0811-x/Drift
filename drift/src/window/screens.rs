//! The first page: the person's screens as they are now, and all their wallpapers.
use super::*;

pub fn page(w: &Window, width: f32, height: f32) -> Node<Msg> {
    let paused = w.view.paused;
    let (sign, name) = if paused { ('\u{E768}', "Resume live wallpapers") } else { ('\u{E769}', "Pause live wallpapers") };
    let mut all = vec![head("My screens", [icon_button(sign, name, How::Normal, Msg::Ask(Ask::Pause { on: !paused })).key("pause")])];
    if !w.view.screens.is_empty() {
        all.push(map::stage(w, width, (height * 0.4).clamp(200.0, 460.0)));
    }
    let adding = w.asked.values().any(|a| matches!(a, Ask::Import { .. }));
    let mut add = button(if adding { "Adding" } else { "Add your own" }, How::Normal, Msg::Add).disabled(adding).key("add");
    if let Kind::Button { icon, .. } = &mut add.kind {
        *icon = Some('\u{E710}');
    }
    let choice = choice(SORTS.map(String::from).into(), w.mine, "Live or still", Msg::Mine).key("mine");
    all.push(row([text("Your wallpapers").style(Style::Title).wide(), choice, add]).gap(8.0).pad_each(0.0, 8.0, 0.0, 0.0));

    let mut cards: Vec<_> = w.library().map(|c| card::card(w, c, "mine", false, w.mine == 0)).collect();
    if w.view.cards.len() < 2 || cards.is_empty() {
        let (words, press, at) = match w.mine {
            2 => ("Still pictures you use are kept here", "Browse still wallpapers", At::Still),
            1 => ("Videos you use are kept here", "Browse live wallpapers", At::Live),
            _ => ("Wallpapers you use are kept here", "Browse live wallpapers", At::Live),
        };
        let kids = [text(words).ink(Ink::Second).lines(3).centred(), button(press, How::Main, Msg::Go(at))];
        cards.push(column([column(kids).gap(16.0).pad(24.0).along(Align::Centre).across(Align::Centre).ratio(1.6).radius(12.0).fill(Fill::Card)]));
    }
    all.push(grid(least(width), cards).gap(20.0).key("cards"));
    column(all).gap(16.0)
}
