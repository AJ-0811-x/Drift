//! What a window is made of. A page is only data: it says what is there now, and the kit does the rest: places, colours, mouse, keyboard, screen
//! reader, scaling, light and dark, moves. All sizes are for a screen at 100 %.
//! Other parts use these names. The kit fills in `Win`, `run` and `shoot` in other files.
use std::rc::Rc;

/// What a click or a change says to the page.
pub trait Msg: Clone + Send + 'static {}
impl<T: Clone + Send + 'static> Msg for T {}

pub trait Page: 'static {
    type Msg: Msg;
    /// What is there now. Called after each message and for each new size. It only looks at the page's own data: no files, no waiting.
    fn view(&self, width: f32, height: f32) -> Scene<Self::Msg>;
    fn update(&mut self, msg: Self::Msg, win: &mut dyn Win<Self::Msg>);
}

/// What a page can do with its window.
pub trait Win<M> {
    /// For other threads: a message sent with it comes to `update`.
    fn sender(&self) -> Sender<M>;
    fn after(&mut self, milliseconds: u32, msg: M);
    /// Puts the keyboard on the node with this key.
    fn focus(&mut self, key: &str);
    /// Scrolls so that the node with this key can be seen.
    fn reveal(&mut self, key: &str);
    /// The normal window of Windows for choosing a file. `kinds`: "Video or picture", ["mp4", "jpg"].
    fn pick_file(&mut self, kinds: &str, endings: &[&str]) -> Option<std::path::PathBuf>;
    /// The same for a folder.
    fn pick_folder(&mut self) -> Option<std::path::PathBuf> {
        None
    }
    /// The key of the node that has the keyboard, or of the nearest one around it that has a key. Empty: none.
    fn focused(&self) -> String;
    /// The mouse is over the node with this key.
    fn hovers(&self, key: &str) -> bool;
    /// Says a sentence to people who use a screen reader.
    fn say(&mut self, text: &str);
    fn front(&mut self);
    fn close(&mut self);
}

#[derive(Clone)]
pub struct Sender<M>(pub std::sync::Arc<dyn Fn(M) + Send + Sync>);

impl<M> Sender<M> {
    pub fn send(&self, msg: M) {
        (self.0)(msg)
    }
}

pub struct Scene<M> {
    pub body: Node<M>,
    /// From bottom to top: an opened picture, a menu, a question, a short message.
    pub layers: Vec<Layer<M>>,
    /// Keys that work everywhere, except while somebody types into a field.
    pub keys: Vec<(Key, M)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Delete,
    Space,
    /// Together with Ctrl.
    Ctrl(char),
    F(u8),
}

pub struct Layer<M> {
    pub key: String,
    pub node: Node<M>,
    pub place: Place,
    /// It grows out of the node with this key and goes back into it. Empty: it fades in and rises a little.
    pub from: String,
    /// What Escape and a click beside it say. None: it stays, like a short message.
    pub close: Option<M>,
    /// Darkens what is behind it and keeps the keyboard inside.
    pub modal: bool,
}

pub enum Place {
    /// The whole window.
    Fill,
    Centre,
    /// Below the node with this key, or above it where there is no room.
    Under(String),
    /// In the middle, 24 px above the lower edge.
    Bottom,
}

pub struct Node<M> {
    /// The same key is the same thing in the next view: it keeps its scroll place, its keyboard focus, its text and its colours on the way. Give one to
    /// everything in a list and to everything another part names. Empty: the place in the tree counts.
    pub key: String,
    pub kind: Kind<M>,
    pub lay: Lay,
    pub look: Look,
    /// What a click, Enter or Space says. Then it is a button for people who use a screen reader.
    pub press: Option<M>,
    /// The same for the right mouse button and the menu key.
    pub menu: Option<M>,
    /// The words for a screen reader, needed for a picture or an icon that can be pressed.
    pub name: String,
    /// A short explanation while the mouse rests on it.
    pub tip: String,
    /// It is the chosen one of its group, or the page that is open.
    pub on: bool,
    pub disabled: bool,
    /// Only there while the mouse is over the parent or the keyboard is in it. Its place is always kept free.
    pub shy: bool,
    pub kids: Vec<Node<M>>,
}

pub type On<T, M> = Rc<dyn Fn(T) -> M>;

pub enum Kind<M> {
    /// Kids beside each other. What does not fit is cut off.
    Row,
    /// Kids below each other.
    Column,
    /// Beside each other, and on the next line where the width ends.
    Wrap,
    /// Columns of the same width, as many as fit, each at least this wide.
    Grid(f32),
    /// On top of each other, each at `lay.at`, or over the whole box.
    Pile,
    /// One kid that can be higher than the box. `end`: said once, when the end is less than one page away.
    Scroll { end: Option<M> },
    Text { text: String, style: Style, ink: Ink, lines: u32, centre: bool },
    /// A character of Segoe Fluent Icons.
    Icon { glyph: char, size: f32, ink: Ink },
    Picture(Picture),
    Button { text: String, icon: Option<char>, how: How },
    Switch { on: bool, change: On<bool, M> },
    /// From 0 to 1.
    Slider { at: f32, change: On<f32, M> },
    /// Shows the chosen one, a click opens the list.
    Select { all: Vec<String>, at: usize, change: On<usize, M> },
    /// Two to five words beside each other, one is chosen.
    Choice { all: Vec<String>, at: usize, change: On<usize, M> },
    /// One line of text. `secret` shows dots and never gives the text to a screen reader.
    Field { text: String, hint: String, icon: Option<char>, secret: bool, change: On<String, M>, enter: Option<M> },
    /// 0 to 1. None: it is not known how long it takes.
    Bar(Option<f32>),
    /// The same as a small circle.
    Ring(Option<f32>),
}

/// Fills its box completely and is cut at the edges, never squeezed. Until it is loaded, the colour `Fill::Card` is there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    /// A file or an https address. It is loaded on another thread, only as large as needed.
    pub still: String,
    /// A video over it, also a file or an https address. Empty: none.
    pub film: String,
    /// It moves only then. With `Play::Hover` while the mouse is over the parent.
    pub play: Play,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Play {
    #[default]
    Never,
    Hover,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// The one main action of a page or a question.
    Main,
    Normal,
    /// Only text or an icon until the mouse is over it.
    Quiet,
    /// It deletes something.
    Danger,
    /// On a picture: a dark soft disk or pill with white.
    OnPicture,
}

/// Segoe UI Variable. Nothing else is used.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Style {
    /// 12
    Small,
    /// 14
    #[default]
    Body,
    /// 14, a little bolder
    Strong,
    /// 20, a little bolder
    Title,
    /// 28, a little bolder
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ink {
    #[default]
    Main,
    Second,
    Muted,
    Accent,
    /// On `Fill::Accent`.
    OnAccent,
    Bad,
    /// Always white: on pictures.
    White,
    /// White, a little weaker.
    WhiteSoft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fill {
    #[default]
    None,
    /// The background of the window.
    Page,
    /// The background of the list on the left.
    Side,
    /// One step above the page: a group of settings, the place of a picture.
    Card,
    /// Two steps: menus, questions, messages.
    Raised,
    /// A soft veil in the colour of the text, for the chosen row.
    Veil,
    Accent,
    /// Dark soft glass on a picture.
    Dark,
    /// White at 30 %, only on a picture.
    Light,
    /// From see-through at the top to dark at the lower edge, so that white text can be read on a picture.
    Shade,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub fill: Fill,
    /// While the mouse is over it. Only for things that can be pressed.
    pub hover: Fill,
    pub radius: f32,
    /// A thin line around it, in the colour of the text at 8 %.
    pub line: bool,
    /// A white line of 1.5 px at 85 %, for a screen in the map on a picture.
    pub frame: bool,
    /// A line of 2 px in the accent colour, for the chosen one among pictures.
    pub ring: bool,
    /// A soft shadow. Only for things that lie above the page.
    pub shadow: bool,
    /// Kids and pictures are cut at the round corners.
    pub clip: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Len {
    /// As large as what is in it.
    #[default]
    Auto,
    Fix(f32),
    /// The rest, shared by these numbers.
    Rest(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Start,
    Centre,
    End,
    /// Along the box: the free space goes between the kids. Across it: each kid gets the full size.
    Spread,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lay {
    pub width: Len,
    pub height: Len,
    pub min_width: f32,
    pub min_height: f32,
    /// 0: no limit.
    pub max_width: f32,
    pub max_height: f32,
    /// Width divided by height. The height follows from the width. 0: free.
    pub ratio: f32,
    /// Left, top, right, bottom.
    pub pad: [f32; 4],
    pub gap: f32,
    /// Along the box.
    pub along: Align,
    /// Across it.
    pub across: Align,
    /// In a `Pile`: left, top, right and bottom as parts of the box from 0 to 1.
    pub at: Option<[f32; 4]>,
}

/// So that a page reads like a list: `column([text("Settings").style(Style::Large), row([...]).gap(8.0)])`.
impl<M> Node<M> {
    pub fn new(kind: Kind<M>) -> Node<M> {
        Node {
            key: String::new(), kind, lay: Lay::default(), look: Look::default(), press: None, menu: None, name: String::new(), tip: String::new(), on: false,
            disabled: false, shy: false, kids: vec![],
        }
    }
    pub fn kids(mut self, kids: impl IntoIterator<Item = Node<M>>) -> Self {
        self.kids = kids.into_iter().collect();
        self
    }
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = tip.into();
        self
    }
    pub fn press(mut self, msg: M) -> Self {
        self.press = Some(msg);
        self
    }
    pub fn menu(mut self, msg: M) -> Self {
        self.menu = Some(msg);
        self
    }
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn shy(mut self) -> Self {
        self.shy = true;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.lay.width = Len::Fix(width);
        self
    }
    pub fn height(mut self, height: f32) -> Self {
        self.lay.height = Len::Fix(height);
        self
    }
    pub fn size(self, width: f32, height: f32) -> Self {
        self.width(width).height(height)
    }
    /// Takes the rest of the width.
    pub fn wide(mut self) -> Self {
        self.lay.width = Len::Rest(1.0);
        self
    }
    /// Takes the rest of the height.
    pub fn high(mut self) -> Self {
        self.lay.height = Len::Rest(1.0);
        self
    }
    pub fn max_width(mut self, width: f32) -> Self {
        self.lay.max_width = width;
        self
    }
    pub fn max_height(mut self, height: f32) -> Self {
        self.lay.max_height = height;
        self
    }
    pub fn min_height(mut self, height: f32) -> Self {
        self.lay.min_height = height;
        self
    }
    pub fn ratio(mut self, ratio: f32) -> Self {
        self.lay.ratio = ratio;
        self
    }
    pub fn pad(mut self, all: f32) -> Self {
        self.lay.pad = [all; 4];
        self
    }
    /// Left and right, then top and bottom.
    pub fn pads(mut self, sides: f32, ends: f32) -> Self {
        self.lay.pad = [sides, ends, sides, ends];
        self
    }
    pub fn pad_each(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.lay.pad = [left, top, right, bottom];
        self
    }
    pub fn gap(mut self, gap: f32) -> Self {
        self.lay.gap = gap;
        self
    }
    pub fn along(mut self, align: Align) -> Self {
        self.lay.along = align;
        self
    }
    pub fn across(mut self, align: Align) -> Self {
        self.lay.across = align;
        self
    }
    pub fn at(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.lay.at = Some([left, top, right, bottom]);
        self
    }

    pub fn fill(mut self, fill: Fill) -> Self {
        self.look.fill = fill;
        self
    }
    pub fn hover(mut self, fill: Fill) -> Self {
        self.look.hover = fill;
        self
    }
    pub fn radius(mut self, radius: f32) -> Self {
        (self.look.radius, self.look.clip) = (radius, true);
        self
    }
    pub fn line(mut self) -> Self {
        self.look.line = true;
        self
    }
    pub fn frame(mut self) -> Self {
        self.look.frame = true;
        self
    }
    pub fn ring(mut self, on: bool) -> Self {
        self.look.ring = on;
        self
    }
    pub fn shadow(mut self) -> Self {
        self.look.shadow = true;
        self
    }

    /// Only for a text.
    pub fn style(mut self, new: Style) -> Self {
        if let Kind::Text { style, .. } = &mut self.kind {
            *style = new;
        }
        self
    }
    /// For a text and an icon.
    pub fn ink(mut self, new: Ink) -> Self {
        if let Kind::Text { ink, .. } | Kind::Icon { ink, .. } = &mut self.kind {
            *ink = new;
        }
        self
    }
    /// At most so many lines, then "…". 0: as many as needed. A text has one by itself.
    pub fn lines(mut self, new: u32) -> Self {
        if let Kind::Text { lines, .. } = &mut self.kind {
            *lines = new;
        }
        self
    }
    pub fn centred(mut self) -> Self {
        if let Kind::Text { centre, .. } = &mut self.kind {
            *centre = true;
        }
        self
    }
}

pub fn row<M>(kids: impl IntoIterator<Item = Node<M>>) -> Node<M> {
    let mut node = Node::new(Kind::Row).kids(kids);
    node.lay.across = Align::Centre;
    node
}
pub fn column<M>(kids: impl IntoIterator<Item = Node<M>>) -> Node<M> {
    let mut node = Node::new(Kind::Column).kids(kids);
    node.lay.across = Align::Spread;
    node
}
pub fn wrap<M>(kids: impl IntoIterator<Item = Node<M>>) -> Node<M> {
    Node::new(Kind::Wrap).kids(kids)
}
pub fn grid<M>(min_width: f32, kids: impl IntoIterator<Item = Node<M>>) -> Node<M> {
    Node::new(Kind::Grid(min_width)).kids(kids)
}
pub fn pile<M>(kids: impl IntoIterator<Item = Node<M>>) -> Node<M> {
    Node::new(Kind::Pile).kids(kids)
}
pub fn scroll<M>(kid: Node<M>, end: Option<M>) -> Node<M> {
    Node::new(Kind::Scroll { end }).kids([kid]).wide().high()
}
/// Free space.
pub fn space<M>() -> Node<M> {
    Node::new(Kind::Row).wide()
}
pub fn text<M>(text: impl Into<String>) -> Node<M> {
    Node::new(Kind::Text { text: text.into(), style: Style::Body, ink: Ink::Main, lines: 1, centre: false })
}
pub fn icon<M>(glyph: char) -> Node<M> {
    Node::new(Kind::Icon { glyph, size: 16.0, ink: Ink::Second })
}
pub fn picture<M>(still: impl Into<String>) -> Node<M> {
    Node::new(Kind::Picture(Picture { still: still.into(), ..Default::default() }))
}
pub fn film<M>(still: impl Into<String>, film: impl Into<String>, play: Play) -> Node<M> {
    Node::new(Kind::Picture(Picture { still: still.into(), film: film.into(), play }))
}
pub fn button<M>(text: impl Into<String>, how: How, msg: M) -> Node<M> {
    Node::new(Kind::Button { text: text.into(), icon: None, how }).press(msg)
}
/// A button with only an icon needs words for the screen reader. They are also its tip.
pub fn icon_button<M>(glyph: char, name: impl Into<String>, how: How, msg: M) -> Node<M> {
    let name = name.into();
    Node::new(Kind::Button { text: String::new(), icon: Some(glyph), how }).tip(name.clone()).name(name).press(msg)
}
pub fn switch<M>(on: bool, name: impl Into<String>, change: impl Fn(bool) -> M + 'static) -> Node<M> {
    Node::new(Kind::Switch { on, change: Rc::new(change) }).name(name)
}
pub fn slider<M>(at: f32, name: impl Into<String>, change: impl Fn(f32) -> M + 'static) -> Node<M> {
    Node::new(Kind::Slider { at, change: Rc::new(change) }).name(name)
}
pub fn select<M>(all: Vec<String>, at: usize, name: impl Into<String>, change: impl Fn(usize) -> M + 'static) -> Node<M> {
    Node::new(Kind::Select { all, at, change: Rc::new(change) }).name(name)
}
pub fn choice<M>(all: Vec<String>, at: usize, name: impl Into<String>, change: impl Fn(usize) -> M + 'static) -> Node<M> {
    Node::new(Kind::Choice { all, at, change: Rc::new(change) }).name(name)
}
/// The hint is also its name for the screen reader.
pub fn field<M>(text: impl Into<String>, hint: impl Into<String>, change: impl Fn(String) -> M + 'static) -> Node<M> {
    let hint = hint.into();
    Node::new(Kind::Field { text: text.into(), hint: hint.clone(), icon: None, secret: false, change: Rc::new(change), enter: None }).name(hint)
}

/// A video inside a window. The engine of Drift has one, the kit only needs to know this much about it.
pub trait Film {
    /// The newest picture as a texture of this device, in BGRA. None when there is no new one since the last call.
    fn frame(&mut self, device: &windows::Win32::Graphics::Direct3D11::ID3D11Device) -> Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>;
    fn size(&self) -> Option<(u32, u32)>;
    fn play(&mut self, on: bool);
}

pub struct Options {
    pub title: String,
    /// Width and height at the first start, and the smallest ones.
    pub size: (f32, f32),
    pub min: (f32, f32),
    /// The number of the icon in the program's resources.
    pub icon: u16,
    /// Where the window remembers its place. None: it does not.
    pub remember: Option<std::path::PathBuf>,
    /// Keeps its button in the taskbar. The windows of Drift do.
    pub taskbar: bool,
    /// Opens a video: a file or address, and the longest side that is needed.
    pub film: Option<fn(&str, u32) -> Result<Box<dyn Film>, String>>,
    /// Gets the bytes of a picture from an https address. Called on other threads.
    pub fetch: Option<fn(&str) -> Result<Vec<u8>, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colours {
    Dark,
    Light,
    /// The colours of Windows' contrast themes.
    Contrast,
}

// The kit has these two in lib.rs:
// pub fn run<P: Page>(options: Options, start: impl FnOnce(&mut dyn Win<P::Msg>) -> P) -> Result<(), String>;   blocks until the window is closed
// pub fn shoot<P: Page>(page: &P, file: &Path, width: f32, height: f32, scale: f32, colours: Colours, pointer: Option<&str>) -> Result<(), String>;
//     draws the page into a PNG without a window. `pointer`: the mouse is over the node with this key. Pictures are loaded before it draws.
