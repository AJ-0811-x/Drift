//! What the window and the background say to each other. The background program always runs and owns everything: the library, the keys, the
//! wallpapers. The window is the same program started with `--window`. It only shows a `View` and sends an `Ask`, one line of JSON each.
//! Other parts use these names.
use crate::store::{Item, Played, Widgets};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type Res<T> = Result<T, String>;

/// One wallpaper of the library, as the window needs it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub item: Item,
    /// Made for people: "Sunset over mountains" instead of a list of tags.
    pub name: String,
    /// The file on this computer. None: it comes from another computer and is not here yet.
    pub file: Option<PathBuf>,
    /// A small picture of it on this computer.
    pub still: Option<PathBuf>,
    /// How many of its pixels carry detail, as a width (see `Facts::sharp` of the engine). 0: not known yet.
    pub sharp: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Monitor {
    pub key: String,
    /// "Main screen", "Left screen", "Right screen", "Upper screen" ... Short and different from each other.
    pub name: String,
    /// x, y, width, height in real pixels.
    pub at: [i32; 4],
    /// The id of what it shows: an item, or "ridgeline".
    pub shows: String,
    /// False: it rests now, because nobody sees it, on battery, or paused.
    pub playing: bool,
}

/// Everything the window draws. It never contains a secret.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub version: String,
    pub cards: Vec<Card>,
    pub history: Vec<Played>,
    pub screens: Vec<Monitor>,
    pub paused: bool,
    pub battery_pause: bool,
    pub autostart: bool,
    pub lock: LockScreen,
    pub widgets: Widgets,
    /// Added places to search in. Wikimedia Commons is always there and needs no key.
    pub sources: Vec<Place>,
    /// The email of the Google account, when signed in.
    pub account: Option<String>,
    /// A file for signing in with Google is there.
    pub google_ready: bool,
    pub sync_error: String,
    /// What Drift changed in Windows and can undo, in plain words.
    pub changes: Vec<String>,
    /// The file of Ridgeline's picture for the time of day.
    pub ridgeline: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockScreen {
    pub on: bool,
    /// A picture from Drift is there, also when this is off again.
    pub changed: bool,
    /// The picture from before Drift can go back.
    pub old: bool,
    /// Windows changes the picture by itself, or did so before Drift.
    pub turns: bool,
    /// Why the last picture is not there.
    pub problem: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// pixabay, or own-1 to own-5.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Live,
    Still,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "kebab-case")]
pub enum Ask {
    /// Answer: `State`. After it, every change comes as a `State` by itself.
    View,
    /// Answer: `Found`. `topic` is empty or one of `TOPICS`. `tall`: for upright screens. Pages start at 1.
    Search { kind: Kind, words: String, topic: String, page: u32, tall: bool },
    /// Downloads it when it is not here, then shows it on this screen, or on all of them (None). `item.id` = "ridgeline" is the included one.
    /// Meanwhile `Progress`. Answer: `Done` when it is shown.
    Use { item: Item, screen: Option<String> },
    /// Only downloads it into the library.
    Keep { item: Item },
    /// Ends a download.
    Cancel { id: String },
    /// Takes it out of the library. The screens that show it get the one from before, or Ridgeline. The file is deleted after a minute.
    Remove { id: String },
    /// Brings the last removed one back, also on its screens.
    Undo,
    Pause { on: bool },
    BatteryPause { on: bool },
    Autostart { on: bool },
    /// A still picture of the main screen's wallpaper on the lock screen. Answer: when it is there.
    LockScreen { on: bool },
    /// Puts the picture from before Drift back, and switches it off.
    LockBack,
    /// Opens the page of Windows for the lock screen.
    LockSettings,
    Widgets { widgets: Widgets },
    /// Tries it with a real search first. `id`: pixabay, or empty for an address of one's own.
    AddSource { id: String, address: String, key: String },
    RemoveSource { id: String },
    /// A file of one's own (video or picture): copies it into the library.
    Import { file: PathBuf },
    GoogleClient { file: PathBuf },
    SignIn,
    SignOut,
    SyncNow,
    /// Opens an https page in the browser: the page of the author or the license.
    Open { url: String },
    /// Opens the steps for putting Windows back by hand.
    Recovery,
    /// Undoes every change in Windows and closes Drift. Keys and library only go when asked for.
    RemoveAll { keys: bool, library: bool },
}

/// `number` is chosen by the window and comes back in the `Answer`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub number: u64,
    #[serde(flatten)]
    pub ask: Ask,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "kebab-case")]
pub enum Tell {
    /// The whole state, after every change.
    State { view: Box<View> },
    Progress { id: String, done: u64, total: u64 },
    /// The end of a question. `text` is a sentence for people: what was done, or what went wrong and what to do.
    Answer { number: u64, ok: bool, text: String },
    /// The end of a `Search`. `problem`: one source did not answer, the others did. `more`: there is another page.
    Found { number: u64, cards: Vec<Card>, problem: String, more: bool },
    /// The user wants the window in front (a click on the icon while it is open), maybe on another page.
    Show { page: String },
    /// Close the window now: Drift ends.
    Bye,
}

/// The topics of the search: name for people. The background knows the words behind each.
pub const TOPICS: [&str; 10] = ["Nature", "Mountains", "Ocean", "Forest", "Rain", "City", "Night", "Space", "Abstract", "Animals"];

/// The window's end of the line: `pub fn open(line: Line) -> i32` in window\mod.rs gets it. main.rs makes the real one from the pipe, tests and pictures
/// make an invented one. When `hear` has ended, the background is gone and the window closes.
pub struct Line {
    pub ask: Box<dyn Fn(Question) + Send + Sync>,
    pub hear: std::sync::mpsc::Receiver<Tell>,
}
