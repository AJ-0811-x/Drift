//! Settings, and the questions that belong to them.
use super::*;
use crate::{app::lock::REFUSED, store::Widget};

const CORNERS: [(&str, &str); 4] = [("top-left", "Top left"), ("top-right", "Top right"), ("bottom-left", "Bottom left"), ("bottom-right", "Bottom right")];
const THEMES: [(&str, &str); 3] = [("light", "White"), ("dark", "Black"), ("backed", "On a panel")];
const SIZES: [&str; 3] = ["Small", "Medium", "Large"];
/// Id, name, what the key adds, where people get one.
const KEYS: [(&str, &str, &str, &str); 1] = [
    ("pixabay", "Pixabay", "A free key adds thousands of live wallpapers", "https://pixabay.com/api/docs/#api_search_videos"),
];

fn line(title: &str, more: &str, controls: impl IntoIterator<Item = Node<Msg>>) -> Node<Msg> {
    let more = (!more.is_empty()).then(|| text(more).style(Style::Small).ink(Ink::Muted).lines(0));
    row([column([text(title)].into_iter().chain(more)).wide()].into_iter().chain(controls)).gap(12.0).pads(16.0, 8.0).min_height(48.0)
}

fn group(title: &str, lines: Vec<Node<Msg>>) -> Node<Msg> {
    let mut all = vec![];
    for line in lines {
        if !all.is_empty() {
            all.push(row([hair().height(1.0).wide()]).pad_each(16.0, 0.0, 0.0, 0.0));
        }
        all.push(line);
    }
    column([text(title).style(Style::Strong), column(all).fill(Fill::Card).radius(12.0)]).gap(8.0)
}

fn small(words: &str, msg: Msg) -> Node<Msg> {
    button(words, How::Normal, msg).height(28.0)
}

pub fn page(w: &Window) -> Node<Msg> {
    let v = &w.view;
    let mut general = vec![
        line("Start with Windows", "", [switch(v.autostart, "Start with Windows", |on| Msg::Ask(Ask::Autostart { on }))]),
        line("Pause on battery", "", [switch(v.battery_pause, "Pause on battery", |on| Msg::Ask(Ask::BatteryPause { on }))]),
    ];
    general.splice(1..1, lock(w));
    let all = [
        head("Settings", []),
        group("General", general),
        group("Widgets on the wallpaper", widgets(w)),
        group("Websites to search", places(w)),
        group("Google account", vec![account(w)]),
        group("Windows", windows(w)),
        text(format!("Drift {}. When you close this window, your wallpapers go on. Drift's icon near the clock opens it again", v.version)).style(Style::Small).ink(Ink::Muted).lines(0),
    ];
    column([column(all).gap(24.0).max_width(680.0)])
}

fn lock(w: &Window) -> Vec<Node<Msg>> {
    let l = &w.view.lock;
    let waits = w.asked.values().any(|a| *a == Ask::LockBack);
    let more = match () {
        _ if !l.on && l.changed => "Off. The last picture stays until you choose another one",
        _ if !l.changed && l.turns => "The lock screen shows a still picture. Windows does not play videos there. Now Windows changes your picture by itself. To get that back later, choose it again in Windows Settings",
        _ => "The lock screen shows a still picture. Windows does not play videos there",
    };
    let settings = || small("Open lock screen settings", Msg::Ask(Ask::LockSettings)).key("lock settings");
    let mut lines = vec![line("Use on lock screen", more, [switch(l.on, "Use on lock screen", |on| Msg::Ask(Ask::LockScreen { on })).key("lock on")])];
    if !l.problem.is_empty() {
        lines.push(line(&l.problem, "", (l.problem == REFUSED).then(settings)));
    }
    if l.old {
        let more = if l.turns { "Windows changed it by itself before. To get that back, choose it again in Windows Settings" } else { "" };
        let back = small(if waits { "Putting it back" } else { "Put my old picture back" }, Msg::Ask(Ask::LockBack)).disabled(waits);
        lines.push(line("Your lock screen picture from before", more, [back.key("lock back")]));
    }
    lines
}

/// The same widgets with one change.
fn with(w: &Window, change: impl FnOnce(&mut crate::store::Widgets)) -> Msg {
    let mut widgets = w.view.widgets.clone();
    change(&mut widgets);
    Msg::Ask(Ask::Widgets { widgets })
}

fn pick(name: String, all: Vec<String>, at: usize, change: impl Fn(usize) -> Msg + 'static) -> Node<Msg> {
    select(all, at, name, change).height(28.0)
}

fn widgets(w: &Window) -> Vec<Node<Msg>> {
    let set = &w.view.widgets;
    let mut lines = vec![];
    if set.hidden {
        lines.push(line("Hidden now", "You hid these with Drift's icon near the clock", [small("Show", with(w, |s| s.hidden = false))]));
    }
    for (n, x) in set.list.iter().enumerate() {
        let (name, more) = match x.kind.as_str() {
            "clock" => ("Clock", ""),
            "date" => ("Date", ""),
            _ => ("Computer", "Processor, memory, battery and heat"),
        };
        let all = set.clone();
        // Each control says the whole new state, so this is all it takes to change one part of it.
        let edit = move |change: fn(&mut Widget, String), to: String| {
            let mut widgets = all.clone();
            change(&mut widgets.list[n], to);
            Msg::Ask(Ask::Widgets { widgets })
        };
        let mut controls = vec![];
        if x.on {
            let mut screens = vec![(String::new(), "Every screen".to_string())];
            screens.extend(w.view.screens.iter().map(|s| (s.key.clone(), s.name.clone())));
            let main = w.view.screens.iter().find(|s| s.at[..2] == [0, 0]).map(|s| s.key.clone()).unwrap_or_default();
            let now = if x.screen == "main" { main } else { x.screen.clone() };
            if !screens.iter().any(|s| s.0 == now) {
                screens.push((now.clone(), "Not connected".into()));
            }
            if screens.len() > 2 {
                let (keys, names): (Vec<_>, Vec<_>) = screens.into_iter().unzip();
                let (at, edit) = (keys.iter().position(|k| *k == now).unwrap_or(0), edit.clone());
                controls.push(pick(format!("{name}: screen"), names, at, move |n| edit(|x, to| x.screen = to, keys[n].clone())).key(format!("{name} screen")));
            }
            let (at, corner) = (CORNERS.iter().position(|c| c.0 == x.place).unwrap_or(1), edit.clone());
            controls.push(pick(format!("{name}: corner"), CORNERS.map(|c| c.1.into()).into(), at, move |n| corner(|x, to| x.place = to, CORNERS[n].0.into())).key(format!("{name} corner")));
            let size = edit.clone();
            controls.push(
                pick(format!("{name}: size"), SIZES.map(String::from).into(), (x.size.clamp(1, 3) - 1) as usize, move |n| size(|x, to| x.size = to.parse().unwrap_or(1), (n + 1).to_string()))
                    .key(format!("{name} size")),
            );
        }
        controls.push(switch(x.on, name, move |on| edit(|x, to| x.on = !to.is_empty(), if on { "on".into() } else { String::new() })).key(format!("{name} on")));
        lines.push(line(name, more, controls));
    }
    if let Some(first) = set.list.iter().find(|x| x.on) {
        let at = THEMES.iter().position(|t| t.0 == set.theme).unwrap_or(0);
        let all = set.clone();
        let theme = choice(THEMES.map(|t| t.1.into()).into(), at, "Text colour", move |n| Msg::Ask(Ask::Widgets { widgets: crate::store::Widgets { theme: THEMES[n].0.into(), ..all.clone() } }));
        lines.push(line("Text colour", "", [theme.key("theme")]));
        let all = set.clone();
        let strong = slider((first.opacity.clamp(20, 100) - 20) as f32 / 80.0, "Opacity", move |at| {
            let mut widgets = all.clone();
            // For all of them: texts on one wallpaper look best alike.
            widgets.list.iter_mut().for_each(|x| x.opacity = 20 + (at * 16.0).round() as u32 * 5);
            Msg::Later(widgets)
        });
        lines.push(line("Opacity", "", [text(format!("{}%", first.opacity)).ink(Ink::Second), strong.width(160.0).key("opacity")]));
    }
    lines
}

fn places(w: &Window) -> Vec<Node<Msg>> {
    let there = |id: &str| w.view.sources.iter().any(|s| s.id == id);
    let remove = |id: &str, name: &str| small("Remove", Msg::Form(Some(Form::Forget { id: id.into(), name: name.into() }))).name(format!("Remove {name}")).key(format!("remove {id}"));
    let mut lines = vec![line("Wikimedia Commons", "Always there, needs no key", [])];
    for (id, name, more, _) in KEYS {
        lines.push(match there(id) {
            true => line(name, "", [remove(id, name)]),
            false => line(name, more, [small("Add a key", Msg::Form(Some(Form::source(id)))).name(format!("Add a {name} key")).key(format!("add {id}"))]),
        });
    }
    for s in w.view.sources.iter().filter(|s| s.id.starts_with("own-")) {
        lines.push(line(&s.name, "Your own website", [remove(&s.id, &s.name)]));
    }
    lines.push(line("Another website", "For developers: a website with a JSON search", [small("Add", Msg::Form(Some(Form::source("own")))).name("Add another website").key("add own")]));
    lines
}

fn account(w: &Window) -> Node<Msg> {
    let v = &w.view;
    match &v.account {
        Some(who) if !v.sync_error.is_empty() => line(who, &quiet(&v.sync_error), [small("Try again", Msg::Ask(Ask::SyncNow)), small("Sign out", Msg::Ask(Ask::SignOut))]),
        Some(who) => line(who, "Your library is the same on every computer. Files you added yourself stay on this one", [small("Sign out", Msg::Ask(Ask::SignOut))]),
        None if v.google_ready => {
            let waits = w.asked.values().any(|a| *a == Ask::SignIn);
            let press = small(if waits { "Waiting for the browser" } else { "Sign in with Google" }, Msg::Ask(Ask::SignIn)).disabled(waits);
            line("Not signed in", "Sign in to keep your library on every computer", [press.key("sign in")])
        }
        None => line("Not set up", "Keep your library on every computer. For now this needs a client file from Google Cloud", [small("Choose file", Msg::GoogleFile)]),
    }
}

fn windows(w: &Window) -> Vec<Node<Msg>> {
    let changes = if w.view.changes.is_empty() { "Nothing right now".into() } else { w.view.changes.join(", ") };
    vec![
        line("What Drift changed", &changes, []),
        line("If something does not go back", "How to put everything back by hand", [small("Open", Msg::Ask(Ask::Recovery)).name("Open the steps for putting everything back")]),
        line("Undo everything and close Drift", "", [small("Undo and close", Msg::Form(Some(Form::Leave { keys: false, library: false }))).name("Undo everything and close Drift").key("leave")]),
    ]
}

/// A small question in the middle of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// `id`: pixabay or own.
    Source { id: String, address: String, key: String, problem: String },
    /// A website to search. Its key is gone after that, and nobody can bring it back.
    Forget { id: String, name: String },
    Leave { keys: bool, library: bool },
}

impl Form {
    pub fn source(id: &str) -> Form {
        Form::Source { id: id.into(), address: String::new(), key: String::new(), problem: String::new() }
    }

    /// What the main button asks for. None: something is missing.
    pub fn ask(&self) -> Option<Ask> {
        match self {
            Form::Source { id, address, key, .. } => {
                let (own, address, key) = (id == "own", address.trim(), key.trim());
                let ready = if own { !address.is_empty() } else { !key.is_empty() };
                ready.then(|| Ask::AddSource { id: if own { String::new() } else { id.clone() }, address: address.into(), key: key.into() })
            }
            Form::Forget { id, .. } => Some(Ask::RemoveSource { id: id.clone() }),
            Form::Leave { keys, library } => Some(Ask::RemoveAll { keys: *keys, library: *library }),
        }
    }
}

pub fn question(w: &Window, form: &Form) -> Layer<Msg> {
    let waits = w.trying().is_some() || w.leaving();
    let mut foot = vec![];
    let mut all = vec![];
    let (title, press) = match form.clone() {
        Form::Source { id, address, key, problem } => {
            let known = KEYS.iter().find(|k| k.0 == id);
            let edit = |change: fn(&mut Form, String)| {
                let old = form.clone();
                move |to: String| {
                    let mut new = old.clone();
                    change(&mut new, to);
                    Msg::Form(Some(new))
                }
            };
            let enter = form.ask().filter(|_| !waits).map(|_| Msg::Send);
            let words = if known.is_some() { "A key is free. Windows keeps it in its password store" } else { HELP };
            all.push(text(words).ink(Ink::Second).lines(0));
            if known.is_none() {
                let set = edit(|f, to| if let Form::Source { address, problem, .. } = f { (*address, *problem) = (to, String::new()) });
                all.push(input(field(address, "https://api.example.com/videos?q={query}&page={page}", set), false, enter.clone()).name("Address").key("address"));
            }
            let set = edit(|f, to| if let Form::Source { key, problem, .. } = f { (*key, *problem) = (to, String::new()) });
            all.push(input(field(key, if known.is_some() { "Paste your key" } else { "Key, if it needs one" }, set), true, enter).key("key"));
            if !problem.is_empty() {
                all.push(text(problem).ink(Ink::Bad).lines(0));
            }
            if let Some(k) = known {
                foot.push(button("Get a free key", How::Normal, Msg::Ask(Ask::Open { url: k.3.into() })).key("get"));
            }
            let title = known.map_or("Add another website".into(), |k| format!("Add a {} key", k.1));
            (title, button(if waits { "Checking" } else { "Add" }, How::Main, Msg::Send))
        }
        Form::Forget { id, name } => {
            let what = if id.starts_with("own-") { "its address and key" } else { "your key" };
            all.push(text(format!("Drift forgets {what}. The wallpapers you already have stay")).ink(Ink::Second).lines(0));
            (format!("Remove {name}?"), button("Remove", How::Danger, Msg::Send))
        }
        Form::Leave { keys, library } => {
            all.push(text("Drift undoes its changes in Windows and closes. To remove the app too, open Windows Settings, then Apps. Your wallpapers and keys stay, unless you delete them here").ink(Ink::Second).lines(0));
            let copy = if w.view.account.is_some() { "The copy in Google Drive stays" } else { "" };
            all.push(
                column([
                    line("Delete my saved keys and Google sign-in", "", [switch(keys, "Delete my saved keys and Google sign-in", move |keys| Msg::Form(Some(Form::Leave { keys, library })))]),
                    row([hair().height(1.0).wide()]).pad_each(16.0, 0.0, 0.0, 0.0),
                    line("Delete my wallpapers for good", copy, [switch(library, "Delete my wallpapers for good", move |library| Msg::Form(Some(Form::Leave { keys, library })))]),
                ])
                .fill(Fill::Card)
                .radius(8.0),
            );
            ("Undo everything and close Drift?".into(), button("Undo and close", How::Danger, Msg::Send))
        }
    };
    foot.extend([space(), button("Cancel", How::Normal, Msg::Form(None)).disabled(w.leaving()).key("cancel"), press.disabled(waits || form.ask().is_none()).key("send")]);
    let mut kids = vec![text(title).style(Style::Title)];
    kids.extend(all);
    kids.push(row(foot).gap(8.0).pad_each(0.0, 8.0, 0.0, 0.0));
    let node = column(kids).gap(12.0).pad(20.0).width(420.0).fill(Fill::Raised).radius(14.0).line().shadow();
    Layer { key: "question".into(), node, place: Place::Centre, from: String::new(), close: Some(Msg::Form(None)), modal: true }
}

/// The same words as before: people who have an API know them.
const HELP: &str = "Write {query} in the address for the search word, and {page} for the page number. The key is sent as the Authorization header. For another header, write it as X-Api-Key: your key. If the key belongs in the address, write {key} there";

fn input(mut node: Node<Msg>, hidden: bool, send: Option<Msg>) -> Node<Msg> {
    if let Kind::Field { secret, enter, .. } = &mut node.kind {
        (*secret, *enter) = (hidden, send);
    }
    node
}
