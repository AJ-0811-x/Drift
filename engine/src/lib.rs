//! The wallpapers of Drift: one window per screen behind the desktop icons, drawn by the graphics card.
//! This file is what the rest of Drift sees. The other parts use these names and types.
//! The work is done in other files of this folder.
mod attach;
mod film;
mod gpu;
mod keeper;
mod notes;
mod paint;
mod picture;
mod player;
mod scene;
mod stage;
mod still;
mod video;

pub use gpu::{plug_of, Beat};
use std::path::{Path, PathBuf};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

pub type Res<T> = Result<T, String>;

/// A connected screen. The key survives restarts, so its wallpaper is remembered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    pub key: String,
    /// x, y, width, height in real pixels.
    pub at: [i32; 4],
}

/// From left to right, which is also how the window numbers them.
pub fn screens() -> Vec<Screen> {
    attach::screens()
}

/// Which of these screens nobody can see now: one app fills it (a game, a video), or the computer is locked.
pub fn covered(screens: &[Screen]) -> Vec<bool> {
    attach::covered(screens)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Show {
    /// The scene that comes with Drift. Its light follows the clock.
    Ridgeline,
    Video(PathBuf),
    /// A picture: JPG, PNG or WebP.
    Still(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// The colours of the notes: white, black, or white on a soft dark panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Theme {
    Light,
    Dark,
    Backed,
}

/// A small text on the wallpaper, like the clock. Notes in the same corner stand below each other, in this order.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub corner: Corner,
    /// Height of the letters for a screen at 100 %.
    pub size: f32,
    /// Thin letters, for a big clock.
    pub thin: bool,
    /// 0 to 1.
    pub opacity: f32,
}

/// What one screen shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    pub screen: Screen,
    pub show: Show,
    /// False: nothing moves and nothing is drawn. After a minute only a still picture stays in the memory.
    pub playing: bool,
    pub notes: Vec<Note>,
    pub theme: Theme,
}

/// What the engine tells by itself, on its own thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The screen shows what it should, from the first picture on.
    Shows { key: String },
    /// This file cannot be played. The screen shows Ridgeline instead. An empty `file`: the graphics driver failed three times in a short
    /// time, so until the next start only still pictures are shown.
    CannotShow { key: String, file: PathBuf, why: String },
}

/// Runs on a thread of its own. It repairs itself after a restart of Explorer or of the graphics driver, after sleep, and when screens
/// come and go. When it is dropped, the normal wallpaper of Windows is back.
pub struct Engine {
    line: keeper::Line,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    pub fn start(tell: impl Fn(Event) + Send + 'static) -> Res<Engine> {
        let (line, thread) = keeper::start(tell)?;
        Ok(Engine { line, thread: Some(thread) })
    }

    /// The whole wish, as often as you like: only what is different costs something. A new wallpaper comes with a soft change.
    pub fn set(&self, walls: Vec<Wall>) {
        self.line.say(keeper::Say::Walls(walls));
    }

    /// For tests: as if the graphics driver was restarted.
    #[doc(hidden)]
    pub fn break_card(&self) {
        self.line.say(keeper::Say::Break);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.line.say(keeper::Say::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a file really is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub width: u32,
    pub height: u32,
    /// 0 for a picture.
    pub seconds: f32,
    /// How many of its pixels carry detail, as the longer side of a picture that would look the same. A soft 4K file has about 1900.
    /// 0: there is nothing in it to tell by.
    pub sharp: u32,
}

/// Looks at a video or a picture, and saves a small JPG of it for the cards. `longest` is its longer side.
pub fn still(file: &Path, to: &Path, longest: u32) -> Res<Facts> {
    still::still(file, to, longest)
}

/// Two files with the same picture, even when one of them was saved anew and lost a little.
pub fn alike(a: &Path, b: &Path) -> bool {
    still::alike(a, b)
}

/// Ridgeline at this hour (0 to 24) as a JPG.
pub fn ridgeline(to: &Path, width: u32, height: u32, hour: f32) -> Res<()> {
    still::ridgeline(to, width, height, hour)
}

/// A video for the inside of a window, for example of a card under the mouse. Muted, and it starts again at its end.
pub struct Film(film::Film);

impl Film {
    /// `file` can also be an https address. `longest`: it needs no more pixels than this on its longer side.
    pub fn open(file: &str, longest: u32) -> Res<Film> {
        film::Film::open(file, longest).map(Film)
    }

    /// The newest picture as a texture of this device, in BGRA. None when there is no new one since the last call.
    pub fn frame(&mut self, device: &ID3D11Device) -> Option<ID3D11Texture2D> {
        self.0.frame(device)
    }

    /// Width and height. None before the first picture.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.0.size()
    }

    pub fn play(&mut self, on: bool) {
        self.0.play(on)
    }
}
