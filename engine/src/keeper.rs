//! The thread that owns all windows of the wallpapers. It never waits for a file or for the graphics card, because the desktop of Explorer
//! waits for it.
use super::{
    attach::{self, Desk, DARK, LIGHT, LOOK_AGAIN, SAID, WOKE_UP},
    notes::{Glass, Notes},
    picture::{self, Picture, Want},
    player::{plain, Job, Player, Word},
    stage::{Hands, Stage, Start},
    Event, Res, Screen, Show, Wall,
};
use std::{
    sync::mpsc::{channel, Receiver, Sender},
    time::Instant,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Threading::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

/// Until everything has its new place after a change of the screens.
const SETTLE: u64 = 300;
/// How often it looks whether Explorer has changed something without a word.
const LOOK: u64 = 2000;
/// While Explorer starts, and while it is not ready with a change of the screens: it moves its own window one to two seconds after that.
const LOOK_SOON: u64 = 250;
const MOVES: u64 = 4000;
/// So long after the last change most of the memory is left over from the start: 50 of 87 MB for two 4K films.
const TIDY: u64 = 3000;
/// Restarts of the graphics driver: so many in this time are too many.
const TOO_MANY: usize = 3;
const IN: u64 = 600_000;
/// The driver stops for all wallpapers at the same time, and often when the computer wakes up. Both count once or not at all.
const SAME: u64 = 5000;
const AFTER_SLEEP: u64 = 30_000;

pub enum Say {
    Walls(Vec<Wall>),
    Player(u32, Word),
    /// For tests: as if the graphics driver was restarted.
    Break,
    Stop,
}

/// Puts something in the line of the keeper and wakes it up.
#[derive(Clone)]
pub struct Line {
    pub to: Sender<Say>,
    pub thread: u32,
}

impl Line {
    pub fn say(&self, what: Say) {
        let _ = self.to.send(what);
        attach::post(self.thread, SAID);
    }
}

struct Layer {
    id: u32,
    window: HWND,
    at: [i32; 4],
    /// The graphics card draws it. Else Windows keeps its picture.
    live: bool,
    player: Option<Player>,
    /// No thread uses the window any more.
    free: bool,
    ended: bool,
}

struct Real {
    desk: Option<Desk>,
    layers: Vec<Layer>,
    count: u32,
    line: Line,
    tell: Box<dyn Fn(Event)>,
    /// A new window is in front of the notes.
    fresh: bool,
}

fn size([_, _, w, h]: [i32; 4]) -> (u32, u32) {
    (w.max(1) as u32, h.max(1) as u32)
}

impl Real {
    fn id(&mut self) -> u32 {
        self.count += 1;
        self.count
    }

    fn window(&mut self, id: u32, at: [i32; 4], live: bool, free: bool) -> Res<HWND> {
        let window = self.desk.ok_or("Explorer is not there")?.window(at, live)?;
        self.layers.push(Layer { id, window, at, live, player: None, free, ended: false });
        self.fresh = true;
        Ok(window)
    }

    fn begin(&mut self, id: u32, start: Start) -> Res<()> {
        let window = self.window(id, start.at, start.live, false)?;
        let line = self.line.clone();
        let say = move |word| line.say(Say::Player(id, word));
        if start.live {
            // Windows only takes pictures for a window that it shows.
            attach::fade(window, 0);
            attach::appear(window);
            let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
            let player = Player::start(Job { window, monitor, size: size(start.at), show: start.show, place: start.place }, start.playing, say)?;
            if let Some(l) = self.find(id) {
                l.player = Some(player);
            }
            return Ok(());
        }
        let made = std::thread::Builder::new().name("picture".into()).spawn(move || {
            say(match one_picture(&start.show, size(start.at), start.place) {
                Ok(p) => Word::Last(p),
                Err(why) => Word::Failed(why),
            });
            say(Word::Over);
        });
        made.map(|_| ()).map_err(|e| e.to_string())
    }

    /// False: Explorer has ended. It took the window of this layer with it, or gives none.
    fn stands(&self, id: u32) -> bool {
        self.desk.is_some_and(|d| d.stands()) && self.layers.iter().find(|l| l.id == id).is_none_or(|l| unsafe { IsWindow(Some(l.window)) }.as_bool())
    }

    fn find(&mut self, id: u32) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    /// Takes away the windows that nobody needs any more.
    fn clean(&mut self) {
        self.layers.retain(|l| {
            let gone = l.ended && l.free;
            if gone {
                unsafe {
                    let _ = DestroyWindow(l.window);
                }
            }
            !gone
        });
    }
}

/// A picture that will not move: a photo, or one moment of a wallpaper when the graphics card is not to be trusted.
fn one_picture(show: &Show, size: (u32, u32), place: i64) -> Res<Picture> {
    picture::com();
    match show {
        Show::Still(file) => picture::load(file, Want::Fill(size.0, size.1)).map(|p| p.0).map_err(|e| plain(&e)),
        _ => super::player::one(show, size, place).map_err(|e| plain(&e)),
    }
}

impl Hands for Real {
    fn start(&mut self, start: Start) -> u32 {
        let id = self.id();
        if let Err(why) = self.begin(id, start) {
            if let Some(l) = self.find(id) {
                l.free = true;
            }
            // The stage hears it like any other mistake.
            self.line.say(Say::Player(id, Word::Failed(why)));
        }
        id
    }

    fn play(&mut self, id: u32, on: bool) {
        if let Some(p) = self.find(id).and_then(|l| l.player.as_ref()) {
            p.play(on);
        }
    }

    fn place(&self, id: u32) -> i64 {
        self.layers.iter().find(|l| l.id == id).and_then(|l| l.player.as_ref()).map_or(0, |p| p.place())
    }

    fn rest(&mut self, id: u32) {
        if let Some(p) = self.find(id).and_then(|l| l.player.as_ref()) {
            p.rest();
        }
    }

    fn fade(&mut self, id: u32, alpha: u8) {
        if let Some(l) = self.find(id) {
            attach::fade(l.window, alpha);
        }
    }

    fn carry(&mut self, id: u32, x: i32, y: i32) {
        if let Some(l) = self.find(id) {
            (l.at[0], l.at[1]) = (x, y); // its window follows at the end of this look
        }
    }

    fn end(&mut self, id: u32) {
        if let Some(l) = self.find(id) {
            l.ended = true;
            if let Some(p) = &l.player {
                p.end();
            }
        }
        self.clean();
    }

    fn tell(&mut self, event: Event) {
        (self.tell)(event);
    }
}

struct Keeper {
    hands: Real,
    stages: Vec<Stage>,
    walls: Vec<Wall>,
    screens: Vec<Screen>,
    /// With the key of the screen.
    notes: Vec<(String, Notes)>,
    /// Only while there are notes.
    glass: Option<Glass>,
    /// When to look at screens and Explorer again.
    look: u64,
    /// When the screens were different the last time.
    changed: u64,
    /// When to give back the memory that is only needed at a start.
    tidy: u64,
    resets: Vec<u64>,
    woke: u64,
    /// The screens are switched off: nobody sees a film.
    dark: bool,
    safe: bool,
    born: Instant,
}

pub fn run(line: Line, heard: Receiver<Say>, tell: Box<dyn Fn(Event)>, up: Sender<Res<()>>) {
    // Real pixels, whatever the program says about itself.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    picture::com();
    let ear = match attach::ear() {
        Ok(ear) => ear,
        Err(why) => return drop(up.send(Err(why))),
    };
    let _ = up.send(Ok(()));
    let mut k = Keeper::new(line, tell);
    while k.round(&heard) {}
    k.goodbye(&heard);
    unsafe {
        let _ = DestroyWindow(ear);
    }
}

impl Keeper {
    fn new(line: Line, tell: Box<dyn Fn(Event)>) -> Keeper {
        let hands = Real { desk: None, layers: vec![], count: 0, line, tell, fresh: false };
        Keeper { hands, stages: vec![], walls: vec![], screens: vec![], notes: vec![], glass: None, look: 0, changed: 0, tidy: u64::MAX, resets: vec![], woke: 0, dark: false, safe: false, born: Instant::now() }
    }

    /// Counts from a second, because 0 means "never".
    fn now(&self) -> u64 {
        self.born.elapsed().as_millis() as u64 + AFTER_SLEEP
    }

    /// Hears what there is, does what is due, and waits. False: it is over.
    fn round(&mut self, heard: &Receiver<Say>) -> bool {
        self.pump();
        while let Ok(said) = heard.try_recv() {
            match said {
                Say::Stop => return false,
                Say::Walls(walls) => self.want(walls),
                Say::Player(id, word) => self.hear(id, word),
                Say::Break => {
                    super::gpu::break_all();
                    self.hands.layers.iter().filter_map(|l| l.player.as_ref()).for_each(Player::wake);
                }
            }
        }
        let now = self.now();
        if !self.walls.is_empty() && now >= self.look {
            self.look_around();
        }
        let now = self.now();
        let next = self.stages.iter_mut().filter_map(|s| s.tick(now, &mut self.hands)).min();
        if std::mem::take(&mut self.hands.fresh) {
            if let Some(desk) = self.hands.desk {
                self.notes.iter().flat_map(|n| n.1.windows()).for_each(|w| desk.raise(w));
            }
        }
        let next = if self.walls.is_empty() { next } else { Some(next.map_or(self.look, |n| n.min(self.look))) };
        let wait = next.map_or(INFINITE, |t| t.saturating_sub(self.now()) as u32);
        unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        true
    }

    fn pump(&mut self) {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            match m.message {
                LOOK_AGAIN if m.hwnd.is_invalid() => self.look = self.look.min(self.now() + SETTLE),
                WOKE_UP if m.hwnd.is_invalid() => self.woke = self.now(),
                DARK | LIGHT if m.hwnd.is_invalid() => {
                    self.dark = m.message == DARK;
                    let walls = std::mem::take(&mut self.walls);
                    self.want(walls);
                }
                _ => unsafe {
                    DispatchMessageW(&m);
                },
            }
        }
    }

    fn want(&mut self, walls: Vec<Wall>) {
        let (now, dark) = (self.now(), self.dark);
        let hands = &mut self.hands;
        self.stages.retain_mut(|s| {
            let stays = walls.iter().any(|w| w.screen.key == s.key);
            if !stays {
                s.put(None, now, hands);
            }
            stays
        });
        for w in &walls {
            match self.stages.iter_mut().find(|s| s.key == w.screen.key) {
                Some(s) => s.want(&w.show, w.playing && !dark, now, hands),
                None => self.stages.push(Stage::new(w.screen.key.clone(), w.show.clone(), w.playing && !dark, self.safe, now)),
            }
        }
        self.walls = walls;
        self.look = 0;
    }

    /// Explorer, the screens and the order of the windows.
    fn look_around(&mut self) {
        let now = self.now();
        self.look = now + LOOK;
        if now >= self.tidy && give_back() {
            self.tidy = u64::MAX;
        }
        // A window can also be gone alone, then all start again.
        let whole = self.hands.layers.iter().all(|l| l.ended || unsafe { IsWindow(Some(l.window)) }.as_bool());
        if self.hands.desk.is_some_and(|d| !whole || !d.stands()) {
            self.hands.desk = None;
            for s in &mut self.stages {
                s.put(None, now, &mut self.hands);
            }
            // Explorer can have taken only some of the windows with it.
            self.notes.drain(..).for_each(|mut n| n.1.end());
        }
        if self.hands.desk.is_none() {
            self.hands.desk = Desk::find();
            self.changed = now; // it also moves its window after its own start
        }
        let Some(desk) = self.hands.desk else {
            self.look = now + LOOK_SOON;
            return;
        };
        let screens = attach::screens();
        if screens != self.screens {
            self.screens = screens;
            self.changed = now;
        }
        if now < self.changed + MOVES {
            self.look = now + LOOK_SOON;
        }
        for s in &mut self.stages {
            let at = self.screens.iter().find(|o| o.key == s.key).map(|o| o.at);
            s.put(at, now, &mut self.hands);
        }
        self.write_notes(desk);
        let places = self.hands.layers.iter().map(|l| (l.window, l.at)).chain(self.notes.iter().flat_map(|n| n.1.places()));
        places.for_each(|(window, at)| desk.put(window, at));
        // Explorer can put something of its own between the icons and us.
        let mine: Vec<HWND> = self.hands.layers.iter().filter(|l| !l.ended).map(|l| l.window).chain(self.notes.iter().flat_map(|n| n.1.windows())).collect();
        if !mine.is_empty() && !mine.iter().any(|w| desk.in_front(*w)) {
            mine.iter().for_each(|w| desk.raise(*w));
        }
    }

    fn write_notes(&mut self, desk: Desk) {
        // The part of Windows that shows them can restart too.
        let any = self.walls.iter().any(|w| !w.notes.is_empty()) && self.glass.as_ref().is_none_or(Glass::works);
        self.notes.retain_mut(|(key, notes)| {
            let stays = any && self.screens.iter().any(|s| s.key == *key) && self.walls.iter().any(|w| w.screen.key == *key);
            if !stays {
                notes.end();
            }
            stays
        });
        if !any {
            self.glass = None;
            return;
        }
        if self.glass.is_none() {
            // Without its texts a wallpaper is still a wallpaper. The next look is a new try.
            self.glass = Glass::new().ok();
        }
        let Some(glass) = &self.glass else { return };
        for wall in &self.walls {
            let Some(at) = self.screens.iter().find(|s| s.key == wall.screen.key).map(|s| s.at) else { continue };
            if !self.notes.iter().any(|n| n.0 == wall.screen.key) {
                self.notes.push((wall.screen.key.clone(), Notes::default()));
            }
            if let Some((_, notes)) = self.notes.iter_mut().find(|n| n.0 == wall.screen.key) {
                let _ = notes.show(&desk, glass, &wall.notes, wall.theme, at, attach::scale(at));
            }
        }
    }

    fn hear(&mut self, id: u32, word: Word) {
        let now = self.now();
        self.tidy = now + TIDY;
        let hands = &mut self.hands;
        match word {
            // Explorer ends before anybody hears of it. That is no fault of the file. The look at Explorer starts everything again.
            Word::Last(_) | Word::Failed(_) if !hands.stands(id) => self.look = 0,
            Word::Ready => self.stages.iter_mut().for_each(|s| s.ready(id, now, hands)),
            Word::Last(picture) => {
                let Some(layer) = hands.find(id).filter(|l| !l.ended) else { return };
                let (live, at, window) = (layer.live, layer.at, layer.window);
                if live {
                    // The film is at rest. Its last picture gets a window of its own.
                    let still = hands.id();
                    let shown = hands.window(still, at, false, true).and_then(|w| attach::paint(w, &picture).map(|_| attach::fade(w, 255)));
                    if shown.is_ok() {
                        // One that was already loading belongs in front of it.
                        if let Some(desk) = hands.desk {
                            hands.layers.iter().filter(|l| l.id > id && l.id != still && !l.ended).for_each(|l| desk.raise(l.window));
                        }
                        // Meanwhile the wish can have changed, then nobody needs it.
                        if !self.stages.iter_mut().any(|s| s.rested(id, still, now, hands)) {
                            hands.end(still);
                        }
                    } else {
                        hands.end(still);
                        self.stages.iter_mut().for_each(|s| s.lost(id, now, hands));
                    }
                } else if let Err(why) = attach::paint(window, &picture) {
                    self.stages.iter_mut().for_each(|s| s.failed(id, why.clone(), now, hands));
                } else {
                    self.stages.iter_mut().for_each(|s| s.ready(id, now, hands));
                }
            }
            Word::Failed(why) => self.stages.iter_mut().for_each(|s| s.failed(id, why.clone(), now, hands)),
            Word::Lost => {
                self.stages.iter_mut().for_each(|s| s.lost(id, now, hands));
                self.count_reset(now);
            }
            // Nothing is broken, it only has to start on the other card.
            Word::Elsewhere => self.stages.iter_mut().for_each(|s| s.lost(id, now, hands)),
            Word::Over => {
                if let Some(l) = hands.find(id) {
                    l.free = true;
                }
                hands.clean();
            }
        }
    }

    fn count_reset(&mut self, now: u64) {
        if self.safe || now < self.woke + AFTER_SLEEP || self.resets.last().is_some_and(|last| now < last + SAME) {
            return;
        }
        self.resets.retain(|t| now < t + IN);
        self.resets.push(now);
        if self.resets.len() >= TOO_MANY {
            self.safe = true;
            for s in &mut self.stages {
                s.be_safe("The graphics driver stopped three times in ten minutes. Drift shows a still picture until it starts again.", now, &mut self.hands);
            }
        }
    }

    /// Ends everything in order, but not longer than three seconds.
    fn goodbye(&mut self, heard: &Receiver<Say>) {
        let end = Instant::now();
        let now = self.now();
        for s in &mut self.stages {
            s.put(None, now, &mut self.hands);
        }
        self.notes.iter_mut().for_each(|n| n.1.end());
        while !self.hands.layers.is_empty() && end.elapsed().as_secs() < 3 {
            self.pump();
            while let Ok(said) = heard.try_recv() {
                if let Say::Player(id, Word::Over) = said {
                    self.hear(id, Word::Over);
                }
            }
            unsafe { MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
        attach::restore();
    }
}

/// Everything that is in use comes back by itself within a few milliseconds. While somebody works with a window of this program it can wait.
fn give_back() -> bool {
    let mut front = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front));
        front != GetCurrentProcessId() && SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX).is_ok()
    }
}

/// Starts the thread. The answer comes when it can hear.
pub fn start(tell: impl Fn(Event) + Send + 'static) -> Res<(Line, std::thread::JoinHandle<()>)> {
    let (to, heard) = channel();
    let (up, ready) = channel::<Res<()>>();
    let (number, thread) = channel();
    let mine = to.clone();
    let join = std::thread::Builder::new().name("wallpapers".into()).spawn(move || {
        let line = Line { to: mine, thread: unsafe { GetCurrentThreadId() } };
        let _ = number.send(line.thread);
        run(line, heard, Box::new(tell), up);
    });
    let join = join.map_err(|e| e.to_string())?;
    ready.recv().map_err(|_| "The wallpapers could not start")??;
    let thread = thread.recv().map_err(|_| "The wallpapers could not start")?;
    Ok((Line { to, thread }, join))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wallpaper_that_starts_while_explorer_is_away_is_not_called_broken() {
        let (to, heard) = channel();
        let (told, events) = channel();
        let mut k = Keeper::new(Line { to, thread: unsafe { GetCurrentThreadId() } }, Box::new(move |e| told.send(e).unwrap()));
        let mut stage = Stage::new("one".into(), Show::Video("good.mp4".into()), true, false, 0);
        stage.put(Some([0, 0, 2560, 1440]), 0, &mut k.hands);
        k.stages.push(stage);
        k.look = 5000;
        let Ok(Say::Player(id, word @ Word::Failed(_))) = heard.try_recv() else { panic!("a window without Explorer") };
        k.hear(id, word);
        assert_eq!(k.look, 0, "it looks for Explorer at once");
        assert!(events.try_recv().is_err() && heard.try_recv().is_err(), "nobody hears that the film is broken, and Ridgeline is not tried");
    }

    fn wall(key: &str, notes: &[&str]) -> Wall {
        let notes = notes.iter().map(|t| super::super::Note { text: t.to_string(), corner: super::super::Corner::TopLeft, size: 20.0, thin: false, opacity: 1.0 }).collect();
        Wall { screen: Screen { key: key.into(), at: [0; 4] }, show: Show::Still("gone.jpg".into()), playing: true, notes, theme: super::super::Theme::Light }
    }

    /// A keeper with an invented Explorer and invented screens. All its windows are inside of one that nobody sees.
    fn invented(desk: Desk, screens: &[(&str, [i32; 4])], walls: Vec<Wall>) -> Keeper {
        picture::com();
        set_screens(desk, screens);
        let mut k = Keeper::new(Line { to: channel().0, thread: unsafe { GetCurrentThreadId() } }, Box::new(|_| {}));
        k.want(walls);
        k.look_around();
        k
    }

    fn set_screens(desk: Desk, screens: &[(&str, [i32; 4])]) {
        let screens = screens.iter().map(|(key, at)| Screen { key: key.to_string(), at: *at }).collect();
        attach::INVENTED.set(Some((Some(desk), screens)));
    }

    #[test]
    fn when_another_screen_becomes_the_main_one_every_wallpaper_stays_on_its_own() {
        let desktop = attach::ear().unwrap();
        let desk = Desk { parent: desktop, icons: HWND_TOP };
        let mut k = invented(desk, &[("wide", [0, 0, 2560, 1440]), ("tall", [2560, -304, 1080, 1920])], vec![wall("wide", &[]), wall("tall", &[])]);
        let there = |k: &Keeper| k.hands.layers.iter().map(|l| (l.window, attach::seen_at(l.window))).collect::<Vec<_>>();
        let before = there(&k);
        assert_eq!(before.iter().map(|w| w.1).collect::<Vec<_>>(), [[0, 0, 2560, 1440], [2560, -304, 1080, 1920]]);
        set_screens(desk, &[("wide", [-2560, 304, 2560, 1440]), ("tall", [0, 0, 1080, 1920])]);
        k.look_around();
        assert_eq!(there(&k), [(before[0].0, [-2560, 304, 2560, 1440]), (before[1].0, [0, 0, 1080, 1920])], "the same windows, and none of them on the screen of the other");
        let _ = unsafe { DestroyWindow(desktop) };
    }

    #[test]
    fn a_film_that_goes_to_another_graphics_card_is_no_fault_of_the_driver() {
        let desktop = attach::ear().unwrap();
        let mut k = invented(Desk { parent: desktop, icons: HWND_TOP }, &[("one", [0, 0, 2560, 1440])], vec![wall("one", &[])]);
        let id = k.hands.layers[0].id;
        k.hear(id, Word::Elsewhere);
        assert!(k.resets.is_empty(), "after three of them only still pictures would be shown");
        let soon = k.now() + 1000;
        k.stages[0].tick(soon, &mut k.hands);
        assert_eq!(k.hands.layers.iter().filter(|l| !l.ended).map(|l| l.id).collect::<Vec<_>>(), [id + 1], "and it starts again");
        let _ = unsafe { DestroyWindow(desktop) };
    }

    #[test]
    fn after_explorer_has_built_its_icons_anew_no_old_text_stays_and_it_looks_again_soon() {
        let desktop = attach::ear().unwrap();
        let icons = || unsafe { CreateWindowExW(Default::default(), windows::core::w!("Static"), None, WS_CHILD, 0, 0, 9, 9, Some(desktop), None, None, None) }.unwrap();
        let screens = [("one", [0, 0, 2560, 1440])];
        let first = icons();
        let mut k = invented(Desk { parent: desktop, icons: first }, &screens, vec![wall("one", &["10:42"])]);
        let old: Vec<HWND> = k.notes.iter().flat_map(|n| n.1.windows()).collect();
        assert_eq!(old.len(), 1);
        k.changed = 0; // that was long ago
        unsafe { DestroyWindow(first) }.unwrap();
        set_screens(Desk { parent: desktop, icons: icons() }, &screens);
        std::thread::sleep(std::time::Duration::from_millis(5));
        k.look_around();
        assert_eq!(k.notes.iter().flat_map(|n| n.1.windows()).count(), 1);
        assert!(!unsafe { IsWindow(Some(old[0])) }.as_bool(), "the clock stands there twice, and one has stopped");
        assert!(k.look <= k.now() + LOOK_SOON, "Explorer moves its window some time after it has started");
        let _ = unsafe { DestroyWindow(desktop) };
    }

    /// Handles, windows and the like, memory of its own, memory of the graphics cards (both in MB).
    fn used() -> [i64; 4] {
        use windows::{core::Interface, Win32::Graphics::Dxgi::*};
        #[link(name = "kernel32")]
        extern "system" {
            fn K32GetProcessMemoryInfo(process: HANDLE, out: *mut [usize; 10], size: u32) -> i32;
        }
        unsafe {
            let (me, mut handles, mut m) = (GetCurrentProcess(), 0, [0usize; 10]);
            GetProcessHandleCount(me, &mut handles).unwrap();
            K32GetProcessMemoryInfo(me, &mut m, 80);
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            let on_cards = (0..).map_while(|n| factory.EnumAdapters(n).ok()).map(|a| {
                let mut v = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                let _ = a.cast::<IDXGIAdapter3>().unwrap().QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut v);
                v.CurrentUsage as i64
            });
            [handles as i64, (GetGuiResources(me, GR_GDIOBJECTS) + GetGuiResources(me, GR_USEROBJECTS)) as i64, m[9] as i64 / 1_000_000, on_cards.sum::<i64>() / 1_000_000]
        }
    }

    /// Takes a minute, so it only runs when it is asked for. It needs no screen: all windows are inside of one that nobody sees.
    #[test]
    #[ignore]
    fn a_thousand_quick_changes_leave_nothing_behind() {
        let desktop = attach::ear().unwrap();
        let desk = Desk { parent: desktop, icons: HWND_TOP };
        let places = [[("wide", [0, 0, 2560, 1440]), ("tall", [2560, -304, 1080, 1920])], [("wide", [-2560, 304, 2560, 1440]), ("tall", [0, 0, 1080, 1920])], [("wide", [0, 0, 1440, 2560]), ("tall", [1440, 0, 1080, 1920])]];
        picture::com();
        set_screens(desk, &places[0]);
        let (to, heard) = channel();
        let line = Line { to, thread: unsafe { GetCurrentThreadId() } };
        let mut k = Keeper::new(line.clone(), Box::new(|_| {}));
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let count = std::env::var("DRIFT_CHANGES").map_or(1000, |n| n.parse().unwrap());
        std::thread::spawn(move || {
            let mut dice = 7u32;
            let mut chance = |below: u32| {
                dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
                (dice >> 16) % below
            };
            // No WebM: of each one that is opened, Windows' own decoder keeps two handles for ever.
            let shows = [Show::Video(here.join("edge.mp4")), Show::Video(here.join("slow.mp4")), Show::Video(here.join("mjpeg.mov")), Show::Video("gone.mp4".into()), Show::Still("gone.jpg".into()), Show::Ridgeline];
            for _ in 0..count {
                let one = |key: &str, show: u32, text: u32| Wall { show: shows[show as usize].clone(), playing: show % 3 > 0, ..wall(key, &[["9:59", "10:00", ""][text as usize]]) };
                line.say(Say::Walls(vec![one("wide", chance(6), chance(3)), one("tall", chance(6), chance(3))]));
                std::thread::sleep(std::time::Duration::from_millis([0, 5, 30, 60, 150][chance(5) as usize]));
            }
            line.say(Say::Stop);
        });
        let (mut n, mut before, mut most) = (0, [0; 4], [0; 4]);
        while k.round(&heard) {
            n += 1;
            if n % 40 == 0 {
                // The main screen changes, and now and then a screen turns.
                set_screens(desk, &places[n / 40 % 3]);
                k.look = 0;
            }
            if n % 100 == 0 {
                let now = used();
                eprintln!("{n}: {now:?}, {} windows", k.hands.layers.len());
                if n == 400 {
                    before = now;
                }
                most = now;
            }
        }
        let now = k.now();
        k.stages.iter_mut().for_each(|s| s.put(None, now, &mut k.hands));
        k.notes.drain(..).for_each(|mut n| n.1.end());
        let end = Instant::now();
        while !k.hands.layers.is_empty() && end.elapsed().as_secs() < 5 {
            if let Ok(Say::Player(id, Word::Over)) = heard.recv_timeout(std::time::Duration::from_millis(50)) {
                k.hear(id, Word::Over);
            }
        }
        assert!(k.hands.layers.is_empty(), "a player does not end");
        eprintln!("at the end: {:?}", used());
        let more: Vec<i64> = most.iter().zip(before).map(|(a, b)| a - b).collect();
        assert!(more.iter().zip([200, 40, 60, 150]).all(|(m, most)| *m < most), "from the 400th round on: {more:?} more");
        let _ = unsafe { DestroyWindow(desktop) };
    }

    #[test]
    fn a_wallpaper_stays_in_its_place_when_explorer_moves_the_desktop() {
        // 27 Dec 2026: a screen came back, and Explorer moved its window from 0,0 to 0,-304 only after ours had their places in it.
        let desktop = attach::ear().unwrap();
        let mut k = Keeper::new(Line { to: channel().0, thread: unsafe { GetCurrentThreadId() } }, Box::new(|_| {}));
        k.hands.desk = Some(Desk { parent: desktop, icons: HWND_TOP });
        let at = [10, 20, 300, 200];
        let window = unsafe { CreateWindowExW(Default::default(), windows::core::w!("Static"), None, WS_CHILD, at[0], at[1], at[2], at[3], Some(desktop), None, None, None) }.unwrap();
        k.hands.layers.push(Layer { id: 1, window, at, live: false, player: None, free: true, ended: false });
        k.look_around();
        assert_eq!(attach::seen_at(window), at);
        unsafe { SetWindowPos(desktop, None, 0, -304, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE) }.unwrap();
        assert_eq!(attach::seen_at(window), [10, -284, 300, 200], "ours goes with it");
        k.look_around();
        assert_eq!(attach::seen_at(window), at);
        let _ = unsafe { DestroyWindow(desktop) };
    }
}
