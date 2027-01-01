//! The person's own buttons for the island's quick tools, on the page Island: the list, and the sheet where one is made. island\src\own.rs keeps and runs them.
use super::*;
use crate::{apps, draw};
use drift_island::own::{self, icon_file, started, Lost, Own, What, MOST, NAME, SIGNS};
use std::path::Path;

/// Another program holds the list of the buttons.
const BUSY: &str = "Your buttons can't be read just now. Try again in a moment";
const KINDS: [&str; 5] = ["App", "Website", "File", "Shortcut", "Script"];
const SITE: usize = 1;
const FILE: usize = 2;
const KEYS: usize = 3;
const SCRIPT: usize = 4;
/// After "Try it" the person goes to the app that should get the keys.
const GO_THERE: std::time::Duration = std::time::Duration::from_secs(3);

/// A button that is being made or changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// Its place in the list. None: a new one.
    place: Option<usize>,
    kind: usize,
    /// For every kind what was chosen or typed, so that nothing is lost when somebody only looks at another kind. Of an app its id.
    target: [String; 5],
    icons: [Option<u64>; 5],
    search: String,
    with: String,
    hidden: bool,
    name: String,
    sign: Option<char>,
    /// The question about a script is open. true: it is saved after the yes, false: it is tried.
    pub(super) asking: Option<bool>,
    /// The script that the person said yes to, exactly so.
    allowed: Option<What>,
    pub(super) problem: String,
    worked: bool,
    /// It is on its way to the dock. The answer for a sheet that was closed meanwhile is not for this one.
    sent: bool,
}

/// What happens to a button in the settings.
#[derive(Clone)]
pub enum Do {
    Add,
    Change(usize),
    Up(usize),
    Remove,
    Close,
    /// Every app there is: its name and its id.
    Apps(Vec<(String, String)>),
    Kind(usize),
    Search(String),
    Target(String),
    /// Opens the window of Windows. true: for a folder.
    Pick(bool),
    Icon(usize, String, Option<u64>),
    With(String),
    Hidden(bool),
    Name(String),
    Sign(Option<char>),
    Try,
    Save,
    /// The answer to the question about a script.
    Allow(bool),
}

impl Draft {
    fn of(place: usize, b: &Own) -> Draft {
        let mut d = Draft { place: Some(place), name: b.name.clone(), sign: b.sign, ..Draft::default() };
        let target = match &b.what {
            What::App(id) => id,
            What::Site(link) => { d.kind = SITE; link }
            What::Path(file) => { d.kind = FILE; file }
            What::Keys(keys) => { d.kind = KEYS; keys }
            What::Script { file, with, hidden } => {
                (d.kind, d.with, d.hidden) = (SCRIPT, with.clone(), *hidden);
                file
            }
        };
        (d.target[d.kind], d.icons[d.kind]) = (target.clone(), b.icon);
        d.allowed = Some(b.what.clone()); // they said yes when it was made
        d
    }

    fn target(&self) -> &str {
        self.target[self.kind].trim()
    }

    /// As it was typed. Only what() says whether it can be a button.
    fn typed(&self) -> What {
        let target = self.target().to_string();
        match self.kind {
            SITE => What::Site(target),
            FILE => What::Path(target),
            KEYS => What::Keys(target),
            SCRIPT => What::Script { file: target, with: self.with.clone(), hidden: self.hidden },
            _ => What::App(target),
        }
    }

    fn what(&self) -> Result<What, &'static str> {
        self.typed().checked()
    }

    /// The name that it gets when the person types none.
    fn usual(&self, apps: &[(String, String)]) -> String {
        let (t, file) = (self.target(), Path::new(self.target()));
        let name = match self.kind {
            SITE => {
                let host = t.split("//").last().unwrap_or(t).split(['/', '?', '#', ':']).next().unwrap_or(t);
                host.strip_prefix("www.").unwrap_or(host).to_string()
            }
            FILE | SCRIPT => file.file_stem().map_or(t.into(), |n| n.to_string_lossy().into_owned()),
            KEYS => self.what().map_or(t.into(), |what| if let What::Keys(names) = what { names } else { t.into() }),
            _ => apps.iter().find(|a| a.1 == t).map(|a| a.0.clone()).unwrap_or("App".into()),
        };
        short(&name)
    }
}

fn short(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(NAME).collect()
}

/// What is sure after "Try it": nobody knows yet how a script ends, or whether the app in front took the keys.
fn tried(what: &What) -> &'static str {
    match what {
        What::Keys(_) => "Keys sent",
        What::Script { .. } => "Started",
        _ => "Opened",
    }
}

/// A file by its name first: of a long path the end says the most. And then its folder.
fn parts(file: &str) -> (String, String) {
    let path = Path::new(file);
    match (path.file_name(), path.parent()) {
        (Some(name), Some(folder)) => (name.to_string_lossy().into_owned(), folder.display().to_string()),
        _ => (file.into(), String::new()),
    }
}

/// The icon of an app or a file, kept for the island. Windows can need a second for it.
fn icon_of(dir: &Path, kind: usize, target: &str) -> Option<u64> {
    let place = if kind == 0 { format!(r"shell:AppsFolder\{target}") } else { target.to_string() };
    let picture: draw::Picture = apps::shell(move || apps::known(&apps::Who::default(), &place, "", 0, own::ICON).3)??;
    own::keep_icon(dir, &picture.sized([own::ICON; 2]).px)
}

/// What the dock does with it. Returns a problem in plain words.
pub fn tell(dir: &Path, tell: &Tell) -> Result<(), String> {
    match tell {
        Tell::Buttons(all, new) => {
            new.and_then(|n| all.get(n)).map_or(Ok(()), |b| own::there(&b.what))?;
            own::save(dir, all)
        }
        Tell::Try(what) => {
            if let What::Keys(_) = what {
                thread::sleep(GO_THERE);
            }
            Ok(own::try_out(what)?)
        }
        _ => Ok(()),
    }
}

impl Window {
    pub(super) fn own(&mut self, what: Do, win: &mut dyn Win<Msg>) {
        let mut all = self.seen().buttons;
        // The list that is here is empty, and would take the place of the real one.
        if let (Do::Remove | Do::Save | Do::Allow(true), Some(Lost::Busy), Some(d)) = (&what, self.now.lost, self.draft.as_mut()) {
            win.say(BUSY);
            (d.asking, d.problem) = (None, BUSY.into());
            return;
        }
        match what {
            Do::Add | Do::Change(_) => {
                self.draft = Some(if let Do::Change(n) = what { all.get(n).map(|b| Draft::of(n, b)).unwrap_or_default() } else { Draft::default() });
                win.after(0, Msg::Fade(0)); // the field is there after the next view
                if self.now.dir.is_some() {
                    let sender = win.sender();
                    thread::spawn(move || sender.send(Msg::Own(Do::Apps(own::apps()))));
                }
            }
            // Until a new one is kept, this list does not have it, and would throw it away.
            Do::Up(_) | Do::Remove if self.keeping() => {}
            Do::Up(n) if n > 0 && n < all.len() => {
                all.swap(n, n - 1);
                self.tell(Tell::Buttons(all, None), win);
            }
            Do::Apps(apps) => self.apps = Some(apps),
            Do::Close => self.draft = None,
            what => {
                if let Some(d) = self.draft.as_mut() {
                    let same = matches!(what, Do::Icon(..) | Do::Name(_) | Do::Sign(_) | Do::Search(_));
                    if !same {
                        (d.problem, d.worked) = (String::new(), false);
                    }
                    match what {
                        Do::Remove => {
                            if let Some(n) = d.place.filter(|n| *n < all.len()) {
                                all.remove(n);
                                self.draft = None;
                                self.tell(Tell::Buttons(all, None), win);
                            }
                        }
                        Do::Kind(kind) => {
                            d.kind = kind;
                            win.after(0, Msg::Fade(0));
                        }
                        Do::Search(text) => d.search = text,
                        Do::Target(text) => {
                            (d.target[d.kind], d.icons[d.kind]) = (text, None);
                            if d.kind == 0 {
                                self.ask_icon(win);
                            }
                        }
                        Do::Pick(folder) => {
                            let script = d.kind == SCRIPT;
                            let file = if folder { win.pick_folder() } else if script { win.pick_file("Scripts and programs", &["ps1", "cmd", "bat", "exe"]) } else { win.pick_file("All files", &["*"]) };
                            if let Some((d, file)) = self.draft.as_mut().zip(file) {
                                (d.target[d.kind], d.icons[d.kind]) = (file.display().to_string(), None);
                                match d.what() {
                                    Ok(_) => self.ask_icon(win),
                                    Err(problem) => d.problem = problem.into(),
                                }
                            }
                        }
                        Do::Icon(kind, target, icon) if d.target[kind] == target => d.icons[kind] = icon,
                        Do::With(text) => d.with = text,
                        Do::Hidden(on) => d.hidden = on,
                        Do::Name(text) => d.name = short(&text),
                        Do::Sign(sign) => d.sign = sign,
                        Do::Try => self.go(false, win),
                        Do::Save => self.go(true, win),
                        Do::Allow(yes) => {
                            if let Some(save) = d.asking.take().filter(|_| yes) {
                                d.allowed = d.what().ok();
                                self.go(save, win);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Nobody waits for it: until it is there, and when there is none, the button has a sign.
    fn ask_icon(&self, win: &mut dyn Win<Msg>) {
        if let (Some(d), Some(dir)) = (&self.draft, self.now.dir.clone()) {
            let (kind, target, sender) = (d.kind, d.target[d.kind].clone(), win.sender());
            thread::spawn(move || {
                let icon = icon_of(&dir, kind, &target);
                sender.send(Msg::Own(Do::Icon(kind, target, icon)));
            });
        }
    }

    /// A new or changed button is on its way to the dock.
    fn keeping(&self) -> bool {
        self.asked.iter().any(|t| matches!(t, Tell::Buttons(_, Some(_))))
    }

    /// Saves it or tries it. What can start something only after the person saw exactly what will start, and said yes to that.
    fn go(&mut self, save: bool, win: &mut dyn Win<Msg>) {
        let mut all = self.seen().buttons;
        if self.keeping() || self.asked.iter().any(|t| matches!(t, Tell::Try(_))) {
            return; // pressed twice, too quickly
        }
        let Some(d) = self.draft.as_mut().filter(|d| !d.target().is_empty()) else { return };
        let what = match d.what() {
            Ok(what) => what,
            Err(problem) => {
                win.say(problem);
                d.problem = problem.into();
                return;
            }
        };
        if what.asks() && d.allowed.as_ref() != Some(&what) {
            d.asking = Some(save);
            return;
        }
        if !save {
            self.tell(Tell::Try(what), win);
            return;
        }
        let name = if d.name.trim().is_empty() { d.usual(self.apps.as_deref().unwrap_or_default()) } else { d.name.trim().into() };
        d.sent = true;
        let button = Own { name, what, sign: d.sign, icon: d.icons[d.kind] };
        let n = d.place.filter(|n| *n < all.len()).unwrap_or(all.len());
        if n < all.len() { all[n] = button } else if n < MOST { all.push(button) } else { return }
        self.tell(Tell::Buttons(all, Some(n)), win);
    }

    /// The dock answered. True: the sheet says it, and nothing else has to.
    pub(super) fn own_done(&mut self, done: Option<&Tell>, result: &Result<(), String>, win: &mut dyn Win<Msg>) -> bool {
        let problem = result.as_ref().err().cloned().unwrap_or_default();
        match (done, self.draft.as_mut()) {
            (Some(Tell::Try(what)), d) => {
                if let Some(d) = d.filter(|d| d.what().as_ref() == Ok(what)) {
                    win.say(if problem.is_empty() { tried(what) } else { &problem });
                    (d.worked, d.problem) = (problem.is_empty(), problem);
                }
                true
            }
            (Some(Tell::Buttons(all, Some(_))), Some(d)) if d.sent => {
                d.sent = false;
                // Saved, and only the island did not answer: the same again would be a second button.
                if problem.is_empty() || self.now.buttons == *all {
                    self.draft = None;
                    return false;
                }
                win.say(&problem);
                d.problem = problem;
                true
            }
            _ => false,
        }
    }

    pub(super) fn own_list(&self, now: &Now) -> Node<Msg> {
        let many = now.buttons.len();
        let mut lines: Vec<_> = now.buttons.iter().enumerate().map(|(n, b)| {
            let more = match &b.what {
                What::App(_) => "App".into(),
                What::Site(t) | What::Keys(t) => t.clone(),
                What::Path(t) | What::Script { file: t, .. } => parts(t).0,
            };
            let words = column([text(b.name.as_str()), text(more).style(Style::Small).ink(Ink::Muted)]).wide();
            let up = (n > 0).then(|| small("Up", Msg::Own(Do::Up(n))).name(format!("Move {} up", b.name)).key(format!("own up {n}")));
            let change = small("Change", Msg::Own(Do::Change(n))).name(format!("Change {}", b.name)).key(format!("own {n}"));
            row([face(now, b.sign, b.icon, &b.what), words].into_iter().chain(up).chain([change])).gap(12.0).pads(16.0, 8.0).min_height(48.0)
        }).collect();
        lines.push(match many {
            _ if now.lost == Some(Lost::Busy) => line("Your buttons can't be read just now", "Another program is using their file. They come back by themselves", []),
            MOST.. => line("All six places are taken", "To add another button, change or remove one of these", []),
            _ => {
                let more = if now.lost.is_some() { "Your buttons could not be read, so the island shows none. Add them again" } else if many == 0 { "Open an app, a website or a file, press a shortcut, or run a script" } else { "" };
                line("Add a button", more, [small("Add", Msg::Own(Do::Add)).name("Add a button").key("own add")])
            }
        });
        group("Your buttons in the quick tools", lines)
    }

    pub(super) fn own_sheet(&self, d: &Draft) -> Layer<Msg> {
        let close = Msg::Own(Do::Close);
        match (d.asking, d.what()) {
            (Some(save), Ok(What::Script { file, with, hidden })) => return ask(&file, &with, hidden, save),
            (Some(save), Ok(What::Path(file))) => return ask_file(&file, save),
            _ => {}
        }
        let none = vec![];
        let (apps, now) = (self.apps.as_ref().unwrap_or(&none), self.seen());
        let usual = d.usual(apps);
        let mut lines = vec![choice(KINDS.map(String::from).into(), d.kind, "What the button does", |kind| Msg::Own(Do::Kind(kind))).key("own kind")];
        let about = |words: &str| text(words).style(Style::Small).ink(Ink::Second).lines(0);
        // Both have the key of the field in the sheet for calendars, which gets the keyboard at the start.
        let typed = |hint: &str| {
            let mut field = field(d.target[d.kind].as_str(), hint, |text| Msg::Own(Do::Target(text)));
            if let Kind::Field { enter, .. } = &mut field.kind {
                *enter = Some(Msg::Own(Do::Save));
            }
            field.key("link")
        };
        let named = |name: &str, field: Node<Msg>| row([text(name).ink(Ink::Second).width(76.0), field.wide()]).gap(8.0);
        let chosen = |words: &str| {
            let (name, folder) = parts(d.target());
            match d.target() {
                "" => text(words).ink(Ink::Second).lines(2).wide(),
                whole => column([text(name), text(folder).style(Style::Small).ink(Ink::Second)]).name(whole).tip(whole).wide(),
            }
        };
        match d.kind {
            SITE => lines.push(typed("example.com").name("Web address")),
            KEYS => lines.extend([typed("Ctrl+Shift+M").name("Shortcut"), about("The app in front gets the keys. \"Try it\" waits 3 seconds, so you can go to that app first")]),
            FILE => lines.push(row([chosen("Choose a file or a folder"), small("File", Msg::Own(Do::Pick(false))).name("Choose a file").key("link"), small("Folder", Msg::Own(Do::Pick(true))).name("Choose a folder").key("folder")]).gap(8.0).min_height(36.0)),
            SCRIPT => lines.extend([
                row([chosen("Choose a .ps1, .cmd, .bat or .exe file"), small("Choose", Msg::Own(Do::Pick(false))).name("Choose a script").key("link")]).gap(8.0).min_height(36.0),
                named("Arguments", field(d.with.as_str(), "If it needs any", |text| Msg::Own(Do::With(text))).name("Arguments").key("with")),
                row([text("Hide its window").wide(), switch(d.hidden, "Hide its window", |on| Msg::Own(Do::Hidden(on))).key("hidden")]).min_height(32.0),
            ]),
            _ if d.target().is_empty() => {
                let find = d.search.trim().to_lowercase();
                let found: Vec<_> = apps.iter().filter(|a| a.0.to_lowercase().contains(&find)).collect();
                let app = |(name, id): &(String, String)| row([text(name.as_str()).wide()]).pads(10.0, 0.0).height(32.0).radius(8.0).hover(Fill::Veil).name(name.as_str()).press(Msg::Own(Do::Target(id.clone()))).key(format!("app {id}"));
                lines.push(field(d.search.as_str(), "Search your apps", |text| Msg::Own(Do::Search(text))).key("link"));
                lines.push(if found.is_empty() {
                    column([about(if self.apps.is_none() { "Looking for your apps" } else { "No app has this name" })]).height(192.0)
                } else {
                    scroll(column(found.into_iter().map(app)).wide(), None).key("own apps").height(192.0)
                });
            }
            _ => lines.push(row([text(usual.as_str()).wide(), small("Choose another", Msg::Own(Do::Target(String::new()))).key("link")]).gap(8.0).min_height(36.0)),
        }
        let ready = !d.target().is_empty();
        if ready {
            let name = field(d.name.as_str(), usual.as_str(), |text| Msg::Own(Do::Name(text))).name("Name below the button").key("own name");
            lines.push(named("Name", name));
            // First its own icon, or the usual sign when that is none of the twelve.
            let (what, own_icon) = (d.typed(), d.icons[d.kind].is_some());
            let usual = Some(what.sign()).filter(|sign| !own_icon && SIGNS.iter().any(|s| s.0 == *sign));
            let first = usual.is_none().then_some((None, if own_icon { "Its own icon" } else { "The usual sign" }));
            let signs = first.into_iter().chain(SIGNS.map(|(sign, name)| (Some(sign), name))).map(|(sign, name)| {
                let on = d.sign.or(usual) == sign;
                let shown = face(&now, sign, d.icons[d.kind], &what);
                row([shown]).along(Align::Centre).size(30.0, 30.0).radius(8.0).fill(if on { Fill::Veil } else { Fill::None }).ring(on).hover(Fill::Veil).on(on).name(name).tip(name).press(Msg::Own(Do::Sign(sign))).key(format!("sign {name}"))
            });
            lines.push(row(signs).along(Align::Spread));
        }
        let (trying, saving) = (self.asked.iter().any(|t| matches!(t, Tell::Try(_))), self.keeping());
        if !d.problem.is_empty() {
            lines.push(text(d.problem.as_str()).ink(Ink::Bad).lines(0));
        } else if d.worked {
            lines.push(about(tried(&d.typed())));
        }
        let remove = d.place.map(|_| button("Remove", How::Normal, Msg::Own(Do::Remove)).key("remove"));
        let foot = [
            button("Cancel", How::Normal, close.clone()).key("cancel"),
            button(if trying { "Trying" } else { "Try it" }, How::Normal, Msg::Own(Do::Try)).disabled(!ready || trying || saving).key("try"),
            button("Save", How::Main, Msg::Own(Do::Save)).disabled(!ready || trying || saving).key("send"),
        ];
        lines.push(row(remove.into_iter().chain([space()]).chain(foot)).gap(8.0).pad_each(0.0, 8.0, 0.0, 0.0));
        sheet(if d.place.is_some() { "Change this button" } else { "Add a button" }, lines, close)
    }
}

/// Exactly what will start, before the first time and after every change of it.
fn ask(file: &str, with: &str, hidden: bool, save: bool) -> Layer<Msg> {
    let (program, words) = started(file, with);
    let part = |title: &str, more: String| column([text(title).style(Style::Small).ink(Ink::Second), text(more).lines(0)]).gap(2.0).wide();
    // What the person chose comes first. Windows PowerShell gets words of ours before the file, they are at the end.
    let ours = started(file, "").1.len();
    let mut parts = vec![part("File", file.into())];
    if words.len() > ours {
        parts.push(part(&format!("Arguments: {}, each on its own line", words.len() - ours), words[ours..].join("\n")));
    }
    if ours > 0 {
        parts.push(part("Started with", format!("{} {}", program.display(), words[..ours - 1].join(" "))));
    }
    let lines = vec![
        text("It can do everything that you can do on this computer. Allow it only if you know what is in it").ink(Ink::Second).lines(0),
        scroll(column(parts).gap(10.0).pad(12.0).wide(), None).key("own parts").max_height(170.0).fill(Fill::Card).radius(8.0),
        text(if hidden { "Its window stays hidden. You see when it starts and if it fails, but not if it asks something" } else { "It gets its own window" }).lines(0),
        text("It never gets administrator rights. You are asked again if you change something here, but not if the file changes").style(Style::Small).ink(Ink::Second).lines(0),
    ];
    allow("Allow this to run?", lines, save)
}

/// The same for a file that opens with its app.
fn ask_file(file: &str, save: bool) -> Layer<Msg> {
    let lines = vec![
        text("A file of this kind may start something on this computer. Allow it only if you know what is in it").ink(Ink::Second).lines(0),
        scroll(column([text("File").style(Style::Small).ink(Ink::Second), text(file).lines(0)]).gap(2.0).pad(12.0).wide(), None).key("own parts").max_height(170.0).fill(Fill::Card).radius(8.0),
        text("It opens with its usual app. You are asked again if you choose another file, but not if this one changes").style(Style::Small).ink(Ink::Second).lines(0),
    ];
    allow("Allow this to open?", lines, save)
}

fn allow(title: &str, lines: Vec<Node<Msg>>, save: bool) -> Layer<Msg> {
    let foot = vec![
        button("Back", How::Normal, Msg::Own(Do::Allow(false))).key("back"),
        button(if save { "Allow and save" } else { "Allow and try" }, How::Main, Msg::Own(Do::Allow(true))).key("allow"),
    ];
    panel(title, lines, foot, Msg::Own(Do::Allow(false)))
}

/// Its icon or its sign, as large as a letter needs beside it.
fn face(now: &Now, sign: Option<char>, icon_: Option<u64>, what: &What) -> Node<Msg> {
    match icon_.filter(|_| sign.is_none()).zip(now.dir.as_ref()) {
        Some((number, dir)) => picture(icon_file(dir, number).display().to_string()).size(20.0, 20.0),
        None => row([icon(sign.unwrap_or(what.sign())).ink(Ink::Main)]).along(Align::Centre).size(20.0, 20.0),
    }
}
