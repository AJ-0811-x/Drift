//! The page "Widgets": every widget there is, on the desktop and in the bar, and the way to more of them.
use super::*;
use crate::desk::{Card, Home};

const WHAT: &str = "Temperatures, agents, Claude limit, today, music, timer and battery";

/// One that is there: its number, its name, and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub n: u64,
    pub name: &'static str,
    pub place: String,
}

impl Row {
    /// None for a kind that this version does not know. `screens`: there is more than one.
    pub fn read(entry: &serde_json::Value, screens: bool) -> Option<Row> {
        let (n, card) = (entry["n"].as_u64()?, Card::read(entry)?);
        let place = if entry["bar"] == true {
            "In the bar".into()
        } else {
            let (home, size) = (Home::read(&entry["home"])?, card.size().name());
            let screen = if screens { format!(", {}", home.name) } else { String::new() };
            format!("{size}, {}{screen}", if entry["top"] == true { "always on top" } else { "on the desktop" })
        };
        Some(Row { n, name: card.kind()[1], place })
    }
}

pub(super) fn page(now: &Now) -> Vec<Node<Msg>> {
    if now.wish.look != "glass" {
        let way = small("Choose", Msg::Go(At::Taskbar)).name("Choose the look Glass").key("glass");
        return vec![head("Widgets"), group("", vec![line("Widgets come with Glass", "Choose the look Glass, then you can add them", [way])])];
    }
    let add = line("Add widgets", WHAT, [small("Open", Msg::Tell(Tell::AddWidgets)).name("Add widgets").key("add")]);
    let mut all = vec![head("Widgets"), group("", vec![add])];
    if !now.widgets.is_empty() {
        let row = |w: &Row| line(w.name, &w.place, [small("Remove", Msg::Tell(Tell::RemoveWidget(w.n))).name(format!("Remove {}: {}", w.name, w.place)).key(format!("widget {}", w.n))]);
        all.push(group("Your widgets", now.widgets.iter().map(row).collect()));
        let clear = small("Remove all", Msg::Tell(Tell::RemoveWidgets)).name("Remove all widgets").key("clear");
        all.push(group("", vec![line("Remove all widgets", "You can undo it for 6 seconds", [clear])]));
    }
    all
}
