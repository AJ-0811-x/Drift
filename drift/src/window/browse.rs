//! Live, Still, a topic, or what a search found.
use super::*;

/// One page of results: a question for live ones, for still ones, or both.
pub struct Part {
    pub number: u64,
    pub sort: Sort,
    /// None: still on its way.
    pub cards: Option<Vec<Card>>,
    pub problem: String,
    /// There is another page.
    pub more: bool,
}

/// How many empty places stand for an answer that is on its way.
const EMPTY: usize = 24;

/// Live and still ones take turns. An answer that is on its way has empty places, so nothing moves when it comes.
pub fn mix(round: &[Part], first: bool) -> Vec<Option<&Card>> {
    let empty = if first { EMPTY } else { 6 } / round.len().max(1);
    let lists: Vec<Vec<Option<&Card>>> = round.iter().map(|p| p.cards.as_ref().map_or(vec![None; empty], |c| c.iter().map(Some).collect())).collect();
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest).flat_map(|n| lists.iter().filter_map(move |l| l.get(n).copied())).collect()
}

fn words(at: At, sought: &str) -> String {
    match at {
        At::Live => "Live".into(),
        At::Still => "Still".into(),
        At::Topic(n) => TOPICS[n].into(),
        _ => format!("“{sought}”"),
    }
}

/// The key that adds the most here. None: everything useful is there. Pixabay gives only small still pictures, so it does not count for those.
fn missing(w: &Window) -> Option<(&'static str, &'static str)> {
    let has = |id: &str| w.view.sources.iter().any(|s| s.id == id);
    match w.at {
        At::Still => None,
        _ if w.view.sources.is_empty() => Some(("pixabay", "These come from Wikimedia Commons. A free Pixabay key adds thousands more")),
        _ => None,
    }
    .filter(|(id, _)| !has(id))
}

pub fn page(w: &Window, width: f32) -> Node<Msg> {
    let title = words(w.at, &w.sought);
    let mixed = matches!(w.at, At::Topic(_) | At::Words);
    let (wide, tall) = w.shapes();
    let mut controls = vec![];
    if mixed {
        controls.push(choice(SORTS.map(String::from).into(), w.sorts, "Live or still", Msg::Sorts).key("sorts"));
    }
    if wide && tall {
        controls.push(choice(vec!["Wide".into(), "Tall".into()], w.tall() as usize, "Shape", |n| Msg::Tall(n == 1)).key("shape"));
    }
    let mut all = vec![head(&title, controls)];
    let cards = w.results();
    let waiting = w.found.iter().flatten().any(|p| p.cards.is_none());
    let problem = |round: &[Part]| round.iter().map(|p| p.problem.clone()).find(|p| !p.is_empty());
    let trouble = w.found.first().and_then(|round| problem(round));
    if cards.is_empty() && !waiting {
        let say = if w.at == At::Words { format!("Nothing found for {title}. Try a simpler word, like sea or stars") } else { "Nothing found here. Try another topic, or search for a word".into() };
        all.push(match (trouble, missing(w)) {
            (Some(text), _) => nothing(&text, Some(button("Try again", How::Normal, Msg::Again))),
            (None, Some((id, _))) => nothing(&format!("{say}. A free key finds more"), Some(button("Add a key", How::Normal, Msg::Form(Some(Form::source(id)))))),
            _ => nothing(&say, None),
        });
        return column(all).gap(16.0).high();
    }
    if let Some(text) = trouble {
        all.push(note(&text, "Try again", Msg::Again));
    } else if let Some((id, text)) = missing(w) {
        all.push(note(text, "Add a key", Msg::Form(Some(Form::source(id)))));
    }
    let tall = w.tall();
    let least = if tall { TALL } else { least(width) };
    all.push(grid(least, cards.iter().map(|c| c.map_or_else(|| card::empty(tall), |c| card::card(w, c, "found", tall, mixed && w.sorts == 0)))).gap(20.0).key("cards"));
    // A later page that failed says so where the person is: at the end.
    all.extend(w.found.iter().skip(1).find_map(|round| problem(round)).map(|text| note(&text, "Try again", Msg::Again)));
    column(all).gap(16.0)
}

/// A quiet line under the title.
fn note(words: &str, press: &str, msg: Msg) -> Node<Msg> {
    row([text(words).ink(Ink::Muted).lines(2), button(press, How::Normal, msg).height(28.0)]).gap(12.0)
}
