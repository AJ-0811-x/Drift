//! The window of the island, and the thread on which all of this happens. It sleeps until Windows has something to say.
use crate::{
    claude, com,
    draw::Picture,
    face::{Act, Artist, Face, Press, BRIEF},
    ical::link,
    now::{Arrived, Call, News, Now, Timer, Times, Uses, Waiting, HANGS},
    own::{self, Own},
    overlay::Overlay,
    place::{Hooks, Place},
    show::{Below, Form, On, Show, Thing},
    speak::{self, Said, SAID},
    stage::Stage,
    watch::{choose_call_tab, deaf, in_browser, in_sight, meet, tidy, window_id, windows as open_windows, Battery, Ears, Microphone, Muted, Search, Seen, Tab, Watch, PAGE},
    Settings,
};
use drift_engine::Beat;
use std::{
    cell::RefCell,
    sync::{
        mpsc::{Receiver, Sender},
        Arc, LazyLock,
    },
    time::Instant,
};
use windows::{
    core::{w, Error, Result, GUID, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED},
            Diagnostics::Debug::MessageBeep,
            LibraryLoader::GetModuleHandleW,
            Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING},
            SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING},
            Threading::*,
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Controls::*,
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
};

/// How long the volume and the like show, and the end of a timer.
const NEWS: u64 = 1600;
const TIME_UP: u64 = 5000;
/// So many frames the bars are drawn by us and by the compositor.
const BOTH: u8 = 3;
/// So many frames pass until the compositor has really taken its bars away.
const BACK: u8 = 2;
/// GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS. With this Windows tells about the brightness as it does about the battery, without WMI.
const BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);
/// ms from a message about another window to the look at all of them, because such messages come in crowds.
const LOOK: u64 = 50;
const LATER: u64 = 600;

/// What a source changes. It runs on the thread of the island.
pub type Change = Box<dyn FnOnce(&mut Core) + Send>;

/// With this a source reaches the island from any thread.
#[derive(Clone)]
pub struct Tell {
    all: Sender<Change>,
    window: isize,
}

impl Tell {
    #[cfg(test)]
    pub fn new(all: Sender<Change>, window: isize) -> Tell {
        Tell { all, window }
    }

    /// False when the island is gone.
    pub fn tell(&self, change: impl FnOnce(&mut Core) + Send + 'static) -> bool {
        self.all.send(Box::new(change)).is_ok() && unsafe { PostMessageW(Some(HWND(self.window as _)), WM_APP, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}

pub enum Heard {
    Mouse([i32; 2]),
    Left,
    Down,
    Up,
    /// The screen or how Windows moves things may be another one.
    Screen,
    /// Another window is in front now, or one moved.
    Front(bool),
    /// The window in front has another title.
    Title,
    Charger(bool),
    Battery(u8),
    Brightness(u8),
    /// Something about a window of Explorer.
    Copying(isize),
    /// Explorer started again.
    Explorer,
}

thread_local! {
    /// What Windows said since the last look. Only noted here, because it can speak while something else is on the way.
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(vec![]) };
}

pub fn hear(what: Heard) {
    HEARD.with_borrow_mut(|all| all.push(what));
}

/// Explorer sends it to every window when it starts again.
static EXPLORER: LazyLock<u32> = LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

unsafe extern "system" fn on_message(window: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // A click has its own place: before a tap of a finger no move of the mouse has to be told.
    if matches!(message, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP) {
        hear(Heard::Mouse([b.0 as i16 as i32, (b.0 >> 16) as i16 as i32]));
    }
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize), // the keyboard stays where it is
        WM_MOUSEMOVE => {}
        WM_MOUSELEAVE => hear(Heard::Left),
        WM_LBUTTONDOWN => hear(Heard::Down),
        WM_LBUTTONUP => hear(Heard::Up),
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => hear(Heard::Screen),
        WM_POWERBROADCAST => {
            if let Some(new) = (a.0 as u32 == PBT_POWERSETTINGCHANGE).then(|| (b.0 as *const POWERBROADCAST_SETTING).as_ref()).flatten() {
                match new.PowerSetting {
                    GUID_ACDC_POWER_SOURCE => hear(Heard::Charger(new.Data[0] == 0)),
                    GUID_BATTERY_PERCENTAGE_REMAINING => hear(Heard::Battery(new.Data[0])),
                    BRIGHTNESS => hear(Heard::Brightness(new.Data[0])),
                    _ => {}
                }
            }
            return LRESULT(1);
        }
        WM_GETOBJECT if b.0 as i32 == UiaRootObjectId => return speak::answer(window, a, b),
        // The computer goes off, and after this message everything ends. Nobody may stay muted.
        WM_ENDSESSION if a.0 != 0 => _ = std::thread::spawn(tidy).join(),
        _ if message == *EXPLORER => hear(Heard::Explorer),
        _ => return DefWindowProcW(window, message, a, b),
    }
    LRESULT(0)
}

unsafe extern "system" fn on_window(_: HWINEVENTHOOK, event: u32, _: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 {
        hear(if event == EVENT_OBJECT_NAMECHANGE { Heard::Title } else { Heard::Front(event == EVENT_SYSTEM_FOREGROUND) });
    }
}

fn animations() -> bool {
    let mut on = TRUE;
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&raw mut on as _), Default::default()) };
    on.as_bool()
}

/// Brings a window to the front. Windows allows it, because the person has just clicked here.
fn front(window: HWND) {
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(GetLastActivePopup(window));
    }
}

/// To the window that plays this. In a browser it can be another tab than the one in front: then that tab is chosen.
/// On a thread of its own, because a browser can take a second to answer.
fn go(app: &str, title: &str) {
    let has = |w: &&(isize, String)| !title.trim().is_empty() && w.1.contains(title.trim());
    let own = open_windows(&|p| p.plays(app));
    let window = own.iter().find(has).or_else(|| own.iter().find(|w| choose_tab(HWND(w.0 as _), title.trim()).is_ok())).or(own.first()).cloned();
    // Some browsers call themselves by a number.
    if let Some((window, _)) = window.or_else(|| open_windows(&|_| true).iter().find(has).cloned()) {
        front(HWND(window as _));
    }
}

fn choose_tab(window: HWND, title: &str) -> Result<()> {
    if title.is_empty() {
        return Err(Error::empty());
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ask: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let tabs = ask.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0))?;
        let named = ask.CreatePropertyConditionEx(UIA_NamePropertyId, &VARIANT::from(title), PropertyConditionFlags_MatchSubstring)?;
        let tab = ask.ElementFromHandle(window)?.FindFirst(TreeScope_Descendants, &ask.CreateAndCondition(&tabs, &named)?)?;
        tab.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?.Select()
    }
}

/// To the window of a program. Without one the program starts, or opens its window again.
fn show_program(id: String) {
    std::thread::spawn(move || {
        // A page installed as an app runs in the browser's own program. Only its window says who it is.
        let page = id.contains("._crx_");
        let all = open_windows(&|p| p.plays(&id));
        match all.iter().find(|w| window_id(w.0) == id).or(all.first().filter(|_| !page)) {
            Some((window, _)) => front(HWND(*window as _)),
            None => open(format!(r"shell:AppsFolder\{id}")),
        }
    });
}

/// Opens a link in the browser of the person. A browser that starts can take a second, so not on this thread.
fn open(link: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, w!("open"), &HSTRING::from(link), None, None, SW_SHOWNORMAL);
    });
}

/// The bitmap that Windows shows. It only exists while something changes.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    px: *mut u32,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Result<Canvas> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut px = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut px, None, 0);
            let bitmap = bitmap.inspect_err(|_| _ = DeleteDC(dc))?;
            SelectObject(dc, bitmap.into());
            Ok(Canvas { dc, bitmap, px: px.cast() })
        }
    }

    fn show(&mut self, window: HWND, [x, y]: [i32; 2], p: &Picture) -> Result<()> {
        unsafe {
            std::ptr::copy_nonoverlapping(p.px.as_ptr(), self.px, p.px.len());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let (at, size) = (POINT { x, y }, SIZE { cx: p.w, cy: p.h });
            UpdateLayeredWindow(window, None, Some(&at), Some(&size), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

fn running(call: &Option<Call>) -> bool {
    call.as_ref().is_some_and(|c| c.over == 0)
}

/// Takes away a call that is over. True when the microphone was turned off for it, so it comes back.
fn ended(call: &mut Option<Call>, for_call: &mut bool) -> bool {
    call.take().is_some() && std::mem::take(for_call)
}

pub struct Core {
    pub now: Now,
    times: Times,
    pub watch: Watch,
    /// What the watcher last heard: whether a question waits, and the week.
    pub claude: (bool, Option<(u8, u64)>),
    /// Who is working is read only while this is there.
    looks: Option<Arc<()>>,
    battery: Battery,
    /// The microphone is off because of us.
    pub microphone: Option<Microphone>,
    /// All were off already, not by us, and they are listened to.
    pub deaf: Option<Ears>,
    /// It was turned off during a call, so the end of the call turns it on again.
    for_call: bool,
    /// The watcher of Claude runs: only once somebody switched it on.
    watching: bool,
    pub settings: Settings,
    /// What the own buttons do.
    own: Vec<Own>,
    /// Somebody uses the microphone, or a browser the camera, but it is no call yet. When a browser gets another title, it can become one.
    maybe: bool,
    /// Looks for a call behind other tabs, what it found last, and whether there was a call already: what is left of one is no new one.
    search: Option<Search>,
    tab: Option<Tab>,
    had: bool,
    /// The person was told that Windows does not let us look into a browser.
    refused: bool,
    /// Some app uses the microphone: no message pops up.
    talks: bool,
    /// The browser window that shows a page of Meet.
    meet: Option<(isize, Option<String>)>,
    /// Looks whether the person is muted in the app of the call.
    button: Option<Muted>,
    tell: Tell,
    pub test: bool,
    show: Show,
    window: HWND,
    start: Instant,
    place: Place,
    artist: Artist,
    stage: Stage,
    form: Form,
    below: Below,
    /// Only in tests: what is below it, whatever the person has open.
    pub invented: Option<Below>,
    hooks: Option<Hooks>,
    /// When to look at the windows again.
    look: Option<u64>,
    later: Option<u64>,
    /// Windows' "Animation effects", or our own switch.
    motion: bool,
    /// Where the mouse is in the window, and whether its button is held.
    mouse: Option<[i32; 2]>,
    /// How wide the piece over a title bar was that the mouse opened. All of it still belongs to the island then.
    piece: i32,
    held: Option<Act>,
    press: Press,
    tip: Option<Tip>,
    /// Something changed, so the rules have to be asked, and it has to be drawn again.
    stale: bool,
    /// When a number in it changes by itself, in ms().
    due: Option<u64>,
    /// It is on its way to something.
    moves: bool,
    frame: Option<(Picture, Canvas)>,
    overlay: Option<Overlay>,
    /// The compositor moves the bars, since so many frames.
    playing: Option<u8>,
    /// Frames until it may move, because the compositor has to give the bars back first.
    wait: u8,
    /// So many pictures in a row could not be shown.
    failed: usize,
    over: bool,
}

impl Core {
    /// ms since the start. It does not jump when somebody sets the clock.
    fn ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn seconds(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    pub fn show_claude(&mut self) {
        (self.now.waiting, self.now.week) = if self.settings.claude { self.claude } else { (false, None) };
        self.now.team.take_if(|_| !self.settings.claude);
        self.stale = true;
    }

    pub fn news(&mut self, news: News) {
        // Over a title bar everything goes quickly, because the person needs the place.
        let up = news == News::TimeUp;
        // Claude's news and a new version have a cross, and stay their time also over a title bar.
        let cross = matches!(news, News::Finished(_) | News::Asks(_) | News::Version(_));
        let message = matches!(news, News::Message(_));
        let long = match news {
            News::TimeUp => TIME_UP,
            News::Finished(_) | News::Own(..) | News::Message(_) => 5000,
            News::Asks(_) | News::Version(_) => 8000,
            _ => NEWS,
        };
        let time = if self.below != Below::Bar || cross || message { long } else { NEWS };
        (self.now.news, self.stale) = (Some(news), true);
        self.show.news(self.ms(), time, if message { Some(Thing::Messages) } else { up.then_some(Thing::Timer) });
        if cross {
            self.show.hold();
        }
        if message {
            self.show.short();
        }
    }

    /// What waits in the programs the person chose, and what has just come.
    pub fn messages(&mut self, all: Vec<Waiting>, came: Option<Arrived>) {
        if self.watch.messages.is_none() && !self.test {
            return; // switched off while this was on its way
        }
        // A button knows only its place, and another program may stand there now.
        if matches!(self.held, Some(Act::Open(_))) && !all.iter().map(|m| &m.id).eq(self.now.messages.iter().map(|m| &m.id)) {
            self.held = None;
        }
        (self.now.messages, self.stale) = (all, true);
        // Who talks, or watches something over the whole screen, sees only the number. An end of a timer and Claude's news stay.
        let busy = self.form == Form::News && matches!(self.now.news, Some(News::TimeUp | News::Finished(_) | News::Asks(_)));
        if let Some(came) = came.filter(|_| !busy && !self.talks && !running(&self.now.call) && self.below != Below::Full) {
            self.news(News::Message(came));
        }
    }

    pub fn version(&mut self, own: &'static str) {
        self.watch.own = own;
        self.watch.set(&self.settings, &self.tell, self.test);
    }

    /// A newer version is out. False: not a quiet moment, ask again later.
    pub fn newer(&mut self, version: String) -> bool {
        if self.watch.versions.is_none() && !self.test {
            return true; // switched off while this was on its way
        }
        let busy = self.talks || running(&self.now.call) || self.below == Below::Full || matches!(self.form, Form::News | Form::Large(_) | Form::Tools | Form::Chart);
        if !busy {
            self.news(News::Version(version));
        }
        !busy
    }

    fn ask_deaf(&mut self) {
        self.deaf = None;
        if self.microphone.is_none() {
            self.deaf = deaf(&self.tell);
        }
    }

    /// A microphone came while we had none off.
    pub fn came(&mut self) {
        if self.deaf.is_some() {
            self.ask_deaf();
        }
    }

    /// What the person wants to see.
    pub fn set(&mut self, settings: Settings) {
        self.motion = settings.motion || animations();
        self.watch.set(&settings, &self.tell, self.test);
        let (n, s) = (&mut self.now, &settings);
        if !(s.on && s.music) {
            n.music = None;
        }
        // A timer that runs was started by the person: a switch does not throw it away.
        if !s.on {
            n.timer = None;
        }
        if !(s.on && s.meeting) {
            n.meetings.clear();
        }
        if !(s.on && s.call) {
            self.times = Times::default();
        }
        if !(s.on && s.messages) || s.sources.is_empty() {
            n.messages.clear();
            if matches!(n.news, Some(News::Message(_))) {
                n.news = None;
                self.show.close();
            }
        }
        n.battery_first = s.clock_battery;
        if !s.claude && matches!(n.news, Some(News::Finished(_) | News::Asks(_))) || !s.versions && matches!(n.news, Some(News::Version(_))) {
            n.news = None;
            self.show.close();
        }
        n.copying = self.watch.copying.as_mut().and_then(|c| c.look());
        (self.show.off, self.show.details) = (!settings.on, settings.details);
        if !settings.on {
            (self.microphone, self.deaf) = (None, None); // nothing is left that could show it
        }
        // shortcut: switched off it goes on running until the next start; a way to end it when that is felt
        if !self.test && !self.watching && settings.on && settings.claude {
            self.watching = true;
            crate::claude::watch(self.tell.clone());
        }
        self.settings = settings;
        self.own_buttons();
        self.show_claude();
        self.uses();
    }

    /// A list that is not ours: no buttons. One that another program holds just now: the buttons stay, until it can be read.
    fn own_buttons(&mut self) {
        let Some(dir) = drift_common::data_dir() else { return };
        let own = own::saved(&dir);
        if own == Err(own::Lost::Busy) {
            let tell = self.tell.clone();
            std::thread::spawn(move || {
                while own::saved(&dir) == Err(own::Lost::Busy) {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
                tell.tell(|core| core.own_buttons())
            });
            return;
        }
        self.own = own.unwrap_or_default();
        self.now.own = own::tiles(&dir, &self.own);
        self.stale = true;
    }

    /// Who uses the microphone and the camera now, and whether it is a call.
    fn uses(&mut self) {
        let (tab, time) = (self.tab.take(), drift_common::now());
        if let Some(call) = &self.now.call {
            self.times.still(call, time);
        }
        let (uses, call, browsers) = self.watch.uses.as_ref().map(|u| u.read(self.settings.call, self.now.call.as_ref(), tab.as_ref())).unwrap_or_default();
        self.talks = uses.microphone.is_some();
        self.maybe = self.settings.call && (uses.microphone.is_some() || !browsers.is_empty()) && call.is_none();
        // Who is muted in Meet uses no microphone. Then the page in front of the browser says it.
        self.meet = if self.test || !self.settings.call { None } else { meet() };
        let left = self.now.call.as_ref().is_some_and(|c| c.left("Google Meet"));
        let page = || self.meet.clone().filter(|_| !left);
        let call = call.or_else(|| page().map(|(window, room)| Call { app: "Google Meet".into(), since: time, window, room, ..Call::default() }));
        // An app can let go of the microphone while the person is muted in it. As long as its buttons are there, the call is too.
        let held = call.is_none() && self.settings.call && self.watch.uses.is_some();
        let mut call = call.or_else(|| self.now.call.clone().filter(|c| held && c.over == 0 && c.seen).map(|c| Call { used: false, speaks: false, ..c }));
        if let Some(call) = &mut call {
            self.times.of(call, time);
        }
        self.now.uses = if self.settings.privacy { uses } else { Uses::default() };
        let speaks = |call: &Option<Call>| call.as_ref().is_some_and(|c| c.speaks);
        let spoke = speaks(&self.now.call);
        match (call, &mut self.now.call) {
            (Some(new), Some(old)) if new.app == old.app || new.by == old.by => old.follow(new),
            (Some(new), old) => {
                let hidden = !self.test && in_browser(&new) && !in_sight(HWND(new.window as _));
                *old = Some(Call { blind: new.blind || hidden, ..new });
            }
            (None, Some(old)) if old.over == 0 => old.over = time,
            _ => {}
        }
        let freed = spoke && !speaks(&self.now.call);
        let call = self.now.call.as_ref().is_some_and(|c| c.over == 0);
        self.had |= call;
        let wanted = self.settings.on && self.settings.call && !self.test && !call && !browsers.is_empty();
        self.search = wanted.then(|| self.search.take().filter(|s| s.is_of(&browsers)).unwrap_or_else(|| Search::new(browsers, !self.had, self.tell.clone())));
        self.button = match &self.now.call {
            Some(c) if c.over == 0 && self.settings.on && !self.test => self.button.take().filter(|b| b.is_of(c)).or_else(|| Muted::new(c, self.tell.clone())),
            _ => None,
        };
        if let (Some(button), Some(call)) = (&self.button, &self.now.call) {
            button.uses(call.used);
        }
        if let Some(button) = self.button.as_ref().filter(|_| held || freed) {
            button.again(); // it may be the end of the call, or the person muted and goes to another window next
        }
        self.stale = true;
    }

    /// A call was found behind other tabs.
    pub fn behind(&mut self, tab: Tab) {
        self.tab = Some(tab);
        self.uses();
    }

    /// Windows does not let us look into this browser, because it has more rights. Said once.
    pub fn refused(&mut self, browser: Option<String>) {
        if let (Some(name), false) = (browser, std::mem::replace(&mut self.refused, true)) {
            self.news(News::Own(name, "Restart it without admin rights to show calls", true));
        }
    }

    /// What a look at the buttons of the call found. Where it is not clear, the last one counts.
    pub fn seen(&mut self, app: &str, seen: Option<Seen>, doubt: bool) {
        let Some(call) = self.now.call.as_mut().filter(|c| c.app == app) else { return };
        self.times.still(call, drift_common::now()); // while it was still sure
        let was = call.seen;
        self.stale |= call.looked(seen);
        call.doubt = doubt;
        if was && !call.seen {
            self.uses();
        }
    }

    /// Another page or window is in front.
    fn page(&mut self) {
        if let Some(search) = &self.search {
            search.again();
        }
        if self.maybe || self.settings.call && !self.test && self.watch.uses.is_some() && meet() != self.meet {
            self.uses();
        }
    }

    /// The timer of the person. 0 ends it.
    pub fn timer(&mut self, seconds: u32) {
        let whole = seconds as u64 * 1000;
        self.now.timer = (seconds > 0).then(|| Timer { end: drift_common::now() + whole, paused: None, whole, told: false });
    }

    /// Looks again at what is below.
    pub fn look(&mut self) {
        self.look = Some(0);
    }

    pub fn quit(&mut self) {
        self.over = true;
    }

    pub fn act(&mut self, act: Act) {
        let time = self.now.time;
        match (act, &mut self.now.timer) {
            (Act::End, _) => self.now.timer = None,
            (Act::Close, _) => {
                if let (Some(News::Version(version)), Some(versions)) = (&self.now.news, &self.watch.versions) {
                    versions.hide(version.clone());
                }
                self.show.close();
            }
            (Act::Newest, _) => {
                if !self.test {
                    open(PAGE.into());
                }
                self.show.close();
            }
            (Act::Pause, Some(t)) => match t.paused.take() {
                Some(left) => t.end = time + left,
                None => t.paused = Some(t.left(time)),
            },
            (Act::More, Some(t)) => {
                (t.whole, t.told) = (t.whole + 60_000, false); // the new end is told too
                match &mut t.paused {
                    Some(left) => *left += 60_000,
                    None => t.end = t.end.max(time) + 60_000,
                }
            }
            (Act::Back | Act::Play | Act::Next, _) => {
                if let Some(player) = &self.watch.music {
                    player.press(act);
                }
            }
            (Act::App | Act::There, _) => {
                if let Some(call) = self.now.call.clone() {
                    let test = self.test;
                    std::thread::spawn(move || {
                        let window = if test { None } else { choose_call_tab(&call) };
                        front(HWND(window.unwrap_or(call.window) as _));
                    });
                }
            }
            (Act::Tools, _) => {
                self.show.click();
                self.ask_deaf();
            }
            (Act::Chart, _) => self.show.chart(),
            (Act::Own(n), _) => {
                if let Some(own) = self.own.get(n as usize).filter(|_| !self.test) {
                    own::press(own.clone(), self.tell.clone());
                }
                self.show.leave();
            }
            (Act::Go, _) => {
                if let Some(music) = self.now.music.as_ref().filter(|_| !self.test) {
                    let (app, title) = (music.app.clone(), music.title.clone());
                    std::thread::spawn(move || go(&app, &title));
                }
            }
            (Act::Open(at), _) => {
                // Who goes there sees them. Some programs never take their notification back.
                if (at as usize) < self.now.messages.len() {
                    let id = self.now.messages.remove(at as usize).id;
                    if let Some(messages) = &self.watch.messages {
                        messages.clear(Some(id.clone()));
                    }
                    if !self.test {
                        show_program(id);
                    }
                }
                self.show.close();
            }
            (Act::Clear, _) => {
                self.now.messages.clear();
                if let Some(messages) = &self.watch.messages {
                    messages.clear(None);
                }
            }
            (Act::Window, _) => {
                if let Some(copying) = &self.now.copying {
                    front(HWND(copying.window as _));
                }
            }
            (Act::Timer, Some(t)) if t.left(time) > 0 => self.show.open(Thing::Timer),
            (Act::Timer, _) => self.timer(5 * 60), // none, or one that has ended
            (Act::Join, _) => {
                if let Some(link) = self.now.meeting().or_else(|| self.now.coming()).and_then(|m| link(m.join.as_ref()?)).filter(|_| !self.test) {
                    open(link);
                }
            }
            (Act::Mute, _) => {
                match &mut self.microphone {
                    Some(m) if m.all() => self.microphone = None,
                    // One stayed on: try again. Still on: ours come back, else they would be off with no sign.
                    Some(m) => {
                        m.more();
                        if !m.all() {
                            self.microphone = None;
                        }
                    }
                    None => {
                        self.microphone = Microphone::mute(&self.tell);
                        // A call known only by its page ends with a look at another tab, and that may not turn a microphone on.
                        self.for_call = running(&self.now.call) && self.now.call.as_ref().is_some_and(|c| !c.by.is_empty());
                    }
                }
                self.ask_deaf();
            }
            _ => {}
        }
        self.stale = true;
    }

    /// Which button is at this place of the window.
    fn button(&self, [x, y]: [i32; 2]) -> Option<Act> {
        let (_, [left, top]) = self.stage.hit(self.seconds(), x as f32, y as f32);
        let (x, y) = (x - left as i32, y - top as i32);
        let on = |[bx, by, w, h]: [i32; 4]| x >= bx && x < bx + w && y >= by && y < by + h;
        let buttons = matches!(self.form, Form::Large(_) | Form::News | Form::Tools | Form::Chart).then(|| &self.stage.face().buttons)?;
        buttons.iter().find(|b| on(b.area)).map(|b| b.act)
    }

    /// An opened card has signs instead of words. What they mean stands in a small label of Windows when the mouse rests on them.
    fn label(&mut self) {
        let over = self.mouse.filter(|_| matches!(self.form, Form::Large(_)) && self.held.is_none()).map(|[x, y]| {
            let (_, [left, top]) = self.stage.hit(self.seconds(), x as f32, y as f32);
            let (f, [left, top]) = (self.stage.face(), [left as i32, top as i32]);
            let on = |[bx, by, w, h]: [i32; 4]| (bx..bx + w).contains(&(x - left)) && (by..by + h).contains(&(y - top));
            let button = f.buttons.iter().find(|b| on(b.area));
            let (words, [x, y, w, h]) = button.map_or((&f.says, [0, 0, f.picture.w, f.picture.h]), |b| (&b.name, b.area));
            (words.clone(), RECT { left: left + x, top: top + y, right: left + x + w, bottom: top + y + h })
        });
        if self.tip.is_none() && over.is_some() {
            self.tip = Tip::new(self.window, self.artist.px(300.0)).ok();
        }
        if let Some(tip) = &mut self.tip {
            tip.say(over.unwrap_or_default());
        }
    }

    fn on(&self, [x, y]: [i32; 2]) -> On {
        let (on, [left, top]) = self.stage.hit(self.seconds(), x as f32, y as f32);
        // The way from the edge of the screen to the pill belongs to it, and so does the edge above the tiny piece.
        let above = self.show.catches() && (y as f32) < top && x as f32 >= left && (x as f32) < self.stage.w as f32 - left;
        let above = above || (self.show.catches() && y < self.artist.px(BRIEF) && (x - self.stage.w / 2).abs() < self.piece / 2);
        let edge = matches!(self.form, Form::Tiny(_) | Form::Line) && y == 0 && (x - self.stage.w / 2).abs() < self.artist.px(EDGE);
        if on == On::Nothing && (above || edge) { On::Main } else { on }
    }

    fn hear(&mut self, what: Heard) {
        match what {
            Heard::Mouse(at) => {
                if self.mouse.is_none() {
                    let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.window, dwHoverTime: 0 };
                    let _ = unsafe { TrackMouseEvent(&mut track) };
                }
                self.mouse = Some(at);
                let ms = self.ms();
                self.show.moved(ms, at);
            }
            Heard::Left => (self.mouse, self.held) = (None, None),
            Heard::Down => match self.mouse.and_then(|at| self.button(at)) {
                Some(act) => self.held = Some(act),
                None => {
                    self.show.click();
                    self.ask_deaf();
                    self.stale = true;
                }
            },
            Heard::Up => {
                if let Some(act) = self.held.take().filter(|a| self.mouse.and_then(|at| self.button(at)) == Some(*a)) {
                    self.act(act);
                }
            }
            Heard::Charger(plugged) => self.power(self.settings.battery, |b, now| b.source(now, plugged)),
            Heard::Battery(percent) => {
                self.now.battery = Some(percent);
                self.power(self.settings.battery, |b, _| b.level(percent));
            }
            Heard::Brightness(percent) => self.power(self.settings.brightness, |b, now| b.brightness(now, percent)),
            Heard::Copying(window) => {
                if let Some(copies) = self.watch.copying.as_mut().filter(|c| c.about(window)) {
                    (self.now.copying, self.stale) = (copies.look(), true);
                }
            }
            Heard::Explorer => {
                self.watch.copying = None; // it listened to the old one
                self.set(self.settings.clone());
            }
            Heard::Screen => {
                (self.motion, self.stale) = (self.settings.motion || animations(), true);
                let place = Place::now();
                if place != self.place {
                    if place.scale != self.place.scale {
                        self.artist.scale(place.scale);
                        self.stage = Stage::new(place.scale);
                        self.form = Form::Away;
                    }
                    self.place = place;
                    self.artist.screen = self.place.size();
                    self.frame = None;
                }
                self.look = Some(self.ms());
            }
            Heard::Front(other) => {
                if let (true, Some(hooks)) = (other, &mut self.hooks) {
                    hooks.follow(Some(on_window));
                }
                let ms = self.ms();
                self.look.get_or_insert(ms + LOOK);
                // The cover of the Snipping Tool is in front before it can be seen, and it stays a moment after it has let go.
                if other {
                    self.later = Some(ms + LATER);
                }
                if other {
                    self.page();
                }
            }
            Heard::Title => self.page(),
        }
    }

    fn power(&mut self, wanted: bool, change: impl FnOnce(&mut Battery, u64) -> Option<News>) {
        let ms = self.ms();
        if let Some(news) = change(&mut self.battery, ms).filter(|_| self.settings.on && wanted) {
            self.news(news);
        }
    }

    /// Asks the rules what shows now, and begins to move when it is something else.
    fn update(&mut self) {
        let (ms, seconds) = (self.ms(), self.seconds());
        self.now.time = drift_common::now();
        self.times.forget(self.now.call.as_ref(), self.now.time);
        if self.now.call.as_ref().is_none_or(|c| c.over > 0 && c.over + HANGS <= self.now.time) {
            // After a call nobody has to remember that it was turned off for it. Muted before or without one, it stays off.
            if ended(&mut self.now.call, &mut self.for_call) {
                self.microphone = None;
            }
        }
        if let Some(call) = &mut self.now.call {
            call.muted = self.microphone.as_ref().is_some_and(Microphone::all);
        }
        let muted = self.microphone.as_ref().is_some_and(Microphone::all);
        let deaf = self.microphone.is_none() && self.deaf.is_some();
        self.stale |= (self.now.muted, self.now.deaf) != (muted, deaf);
        // The way to the button stays while we hold one off, also when another one is on.
        (self.now.muted, self.now.deaf, self.show.muted) = (muted, deaf, self.microphone.is_some());
        if let Some(t) = self.now.timer.as_mut().filter(|t| t.paused.is_none() && !t.told && t.end <= self.now.time) {
            t.told = true;
            self.news(News::TimeUp);
            if !self.test {
                let _ = unsafe { MessageBeep(MB_ICONASTERISK) }; // a soft sound of Windows, once
            }
        }
        self.stale |= self.due.is_some_and(|t| t <= ms);
        let mut running = self.now.running();
        let order = self.settings.order();
        running.sort_by_key(|t| order.iter().position(|o| o == t));
        // A film can end on this screen while the person works on another one, and nobody tells. So everything new asks again.
        let again = self.hooks.is_none() && self.settings.on || self.below == Below::Full && self.stale;
        if again || self.look.is_some_and(|t| t <= ms) {
            (self.below, self.look) = (self.invented.unwrap_or_else(|| self.place.below()), self.later.take());
        }
        // The mouse can stand still while the drop below it changes.
        let on = self.mouse.map_or(On::Nothing, |at| self.on(at));
        self.show.mouse(ms, on);
        let press = self.mouse.and_then(|at| self.button(at)).map(|act| (act, self.held == Some(act)));
        self.show.waiting = self.now.waiting;
        let form = self.show.step(ms, &running, self.below);
        // The readable piece goes back to the number.
        if matches!(form, Form::Brief(..)) && !self.show.tells(ms) && matches!(self.now.news, Some(News::Message(_))) {
            (self.now.news, self.stale) = (None, true);
        }
        let looks = matches!(form, Form::Tools | Form::Chart) && self.settings.claude && !self.test;
        if looks != self.looks.is_some() {
            self.looks = looks.then(|| claude::look(self.tell.clone()));
        }
        // During a game nothing shows, but Windows has to tell when the game is over, so that the line comes back.
        let listen = self.settings.on || form != Form::Away || !running.is_empty() || self.maybe;
        if listen != self.hooks.is_some() {
            self.hooks = listen.then(|| Hooks::new(Some(on_window)));
        }
        if form == self.form && press == self.press && !self.stale {
            if !self.moves {
                self.label();
            }
            return;
        }
        // The line is there all day. Whatever came on top of it in the meantime goes below again when it changes.
        if form != self.form && form != Form::Away {
            let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        let main: Option<Face> = self.artist.main(form, &self.now, press);
        let bars = |f: &Face| (f.bars, f.picture.w);
        if self.playing.is_some() && (form != self.form || main.as_ref().map(bars) != Some(bars(self.stage.face()))) {
            self.still();
            self.wait = BACK;
        }
        if self.wait > 0 {
            (self.wait, self.stale, self.moves) = (self.wait - 1, true, true);
            return;
        }
        (self.press, self.stale) = (press, false);
        self.due = self.now.tick(form).map(|t| ms + t);
        self.piece = match form {
            Form::Brief(..) => main.as_ref().map_or(0, |f| f.picture.w),
            Form::Tiny(_) | Form::Line | Form::Away => 0,
            _ => self.piece,
        };
        let second = match form {
            Form::Small(_, Some(t)) => Some(self.artist.beside(t, &self.now)),
            _ => None,
        };
        if form == Form::Chart {
            self.room(main.as_ref());
        }
        // A game has the screen for itself at once.
        self.stage.show(seconds, form, main, second, self.motion && self.below != Below::Full);
        self.form = form;
        self.moves = true;
    }

    /// The chart needs a larger window than everything else. Its middle stays where it is.
    fn room(&mut self, face: Option<&Face>) {
        let before = self.stage.w;
        if self.stage.room(face) {
            self.frame = None;
            self.mouse.iter_mut().for_each(|[x, _]| *x += (self.stage.w - before) / 2);
        }
    }

    /// Shows one frame while it moves.
    fn draw(&mut self) -> Result<()> {
        if self.form != Form::Chart && self.stage.rests(self.seconds()) {
            self.room(None);
        }
        let (time, [w, h], frame) = (self.seconds(), [self.stage.w, self.stage.h], self.frame.take());
        let rests = self.stage.rests(time);
        self.moves = !rests;
        if rests {
            self.said();
            self.label();
        }
        if rests && self.form == Form::Away {
            self.still();
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            return Ok(());
        }
        let (mut p, mut canvas) = match frame {
            Some(frame) => frame,
            None => (Picture::new(w, h), Canvas::new(w, h)?),
        };
        // At rest the compositor moves the bars, but only if somebody wants to see things move. For some frames both are there, so nothing blinks.
        let lively = self.motion || self.mouse.is_some();
        let bars = self.stage.bars(time).filter(|b| rests && b.plays && lively && !self.stale);
        let alone = bars.is_some() && self.playing.is_some_and(|frames| frames >= BOTH);
        self.stage.draw(time, if lively { time } else { 0.0 }, !alone, &mut p);
        self.catch(time, &mut p);
        let at = [(self.place.area[0] + self.place.area[2] - w) / 2, self.place.area[1]];
        canvas.show(self.window, at, &p)?;
        if !unsafe { IsWindowVisible(self.window) }.as_bool() {
            unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
        }
        match (bars, &mut self.playing) {
            (Some(_), Some(frames)) => *frames = frames.saturating_add(1),
            (Some(bars), None) => {
                if self.overlay.is_none() {
                    self.overlay = Some(Overlay::new(self.window)?);
                }
                if let Some(o) = &self.overlay {
                    o.play(&bars, time)?;
                }
                self.playing = Some(0);
            }
            (None, _) => self.still(),
        }
        self.moves |= bars.is_some() && !alone;
        if self.moves {
            self.frame = Some((p, canvas));
        }
        Ok(())
    }

    /// Leaves a copy of what shows for screen readers.
    fn said(&self) {
        let (_, [left, top]) = self.stage.hit(self.seconds(), 0.0, 0.0);
        let [x, y] = [(self.place.area[0] + self.place.area[2] - self.stage.w) / 2 + left as i32, self.place.area[1] + top as i32];
        let f = self.stage.face();
        let large = matches!(self.form, Form::Large(_) | Form::Tools | Form::Chart);
        let said = (self.form != Form::Away).then(|| Said {
            tell: self.tell.clone(),
            window: self.window.0 as isize,
            says: f.says.clone(),
            area: [x, y, f.picture.w, f.picture.h],
            buttons: f.buttons.iter().filter(|_| large).map(|b| (b.name.clone(), [x + b.area[0], y + b.area[1], b.area[2], b.area[3]], b.act)).collect(),
        });
        if let Ok(mut all) = SAID.lock() {
            *all = said;
        }
    }

    fn still(&mut self) {
        if let (Some(_), Some(o)) = (self.playing.take(), &self.overlay) {
            o.stop();
        }
    }

    /// Nearly clear pixels, which nobody sees, but the mouse is caught by them.
    fn catch(&self, time: f64, p: &mut Picture) {
        let (_, [left, top]) = self.stage.hit(time, 0.0, 0.0);
        let areas = match self.form {
            Form::Tiny(_) | Form::Line => [(1, p.w / 2 - self.artist.px(EDGE)), (0, 0)],
            _ if self.show.catches() => [(top as i32, left as i32), (self.artist.px(BRIEF), (p.w - self.piece) / 2)],
            _ => return,
        };
        for (high, from) in areas {
            for y in 0..high.min(p.h) {
                for x in from.max(0)..(p.w - from).min(p.w) {
                    let c = &mut p.px[(y * p.w + x) as usize];
                    if *c == 0 {
                        *c = 0x0100_0000;
                    }
                }
            }
        }
    }

    /// ms until something has to happen, also if Windows says nothing until then.
    fn sleep(&self) -> Option<u64> {
        let ms = self.ms();
        let show = self.show.next(ms).into_iter().chain(self.look).chain(self.due).map(|t| t.saturating_sub(ms));
        let time = drift_common::now();
        show.chain(self.now.next().into_iter().chain(self.times.next(self.now.time)).map(|t| t.saturating_sub(time))).min()
    }
}

/// The touch zone at the edge of the screen, to both sides from its middle.
const EDGE: f32 = 48.0;

/// The label of Windows. It belongs to the window of the island and goes with it.
struct Tip {
    label: HWND,
    window: HWND,
    now: (String, RECT),
}

impl Tip {
    fn new(window: HWND, wide: i32) -> Result<Tip> {
        unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES }).ok()?;
            let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
            let label = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, TOOLTIPS_CLASSW, PCWSTR::null(), style, 0, 0, 0, 0, Some(window), None, None, None)?;
            let tip = Tip { label, window, now: Default::default() };
            tip.send(TTM_ADDTOOLW, "");
            SendMessageW(label, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(wide as isize)));
            Ok(tip)
        }
    }

    /// Another place makes Windows wait again until the mouse rests.
    fn say(&mut self, (words, area): (String, RECT)) {
        if self.now.0 == words && self.now.1 == area {
            return;
        }
        let moved = self.now.1 != area;
        self.now = (words, area);
        if moved {
            unsafe { SendMessageW(self.label, TTM_POP, None, None) };
            self.send(TTM_NEWTOOLRECTW, "");
        }
        self.send(TTM_UPDATETIPTEXTW, &self.now.0);
    }

    fn send(&self, message: u32, words: &str) {
        let mut words: Vec<u16> = words.encode_utf16().chain([0]).collect();
        let tool = TTTOOLINFOW {
            // Without its last field the older controls of Windows know it too.
            cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: self.window,
            uId: 1,
            rect: self.now.1,
            lpszText: PWSTR(words.as_mut_ptr()),
            ..Default::default()
        };
        unsafe { SendMessageW(self.label, message, None, Some(LPARAM(&raw const tool as isize))) };
    }
}

fn window(test: bool) -> Result<HWND> {
    unsafe {
        let class = if test { w!("DriftIsland test") } else { w!("DriftIsland") };
        let kind = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: GetModuleHandleW(None)?.into(), hCursor: LoadCursorW(None, IDC_ARROW)?, lpszClassName: class, ..Default::default() };
        RegisterClassW(&kind); // the second time it is there already
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        CreateWindowExW(ex, class, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(kind.hInstance), None)
    }
}

/// The thread. `ready` hears how to reach it, or why it could not start.
pub fn run(settings: Settings, test: bool, all: Sender<Change>, changes: Receiver<Change>, ready: Sender<Result<Tell>>) {
    com(); // also for screen readers
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // It does nearly nothing, but when it moves every picture has to be there in time.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let place = Place::now();
    let made = window(test).and_then(|window| Ok((window, Artist::new(place.scale)?)));
    let (window, artist) = match made {
        Ok(made) => made,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let tell = Tell { all, window: window.0 as isize };
    let mut core = Core {
        now: Now::default(),
        times: Times::default(),
        watch: Watch::default(),
        claude: (false, None),
        looks: None,
        battery: Battery::default(),
        microphone: None,
        deaf: None,
        for_call: false,
        watching: false,
        settings: Settings::default(),
        own: vec![],
        maybe: false,
        search: None,
        tab: None,
        had: false,
        refused: false,
        talks: false,
        meet: None,
        button: None,
        tell: tell.clone(),
        test,
        show: Show::default(),
        window,
        start: Instant::now(),
        artist,
        place,
        stage: Stage::new(place.scale),
        form: Form::Away,
        below: Below::Free,
        invented: None,
        hooks: None,
        look: None,
        later: None,
        motion: false,
        mouse: None, piece: 0,
        held: None,
        press: None,
        tip: None,
        stale: false,
        due: None,
        moves: false,
        frame: None,
        overlay: None,
        playing: None,
        wait: 0,
        failed: 0,
        over: false,
    };
    core.artist.screen = core.place.size();
    let _ = ready.send(Ok(tell));
    let mut beat = Beat::default();
    tidy();
    core.set(settings);
    for what in [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, BRIGHTNESS] {
        let _ = unsafe { RegisterPowerSettingNotification(HANDLE(window.0), &what, DEVICE_NOTIFY_WINDOW_HANDLE) }; // goes with the window
    }
    loop {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        for what in HEARD.take() {
            core.hear(what);
        }
        while let Ok(change) = changes.try_recv() {
            change(&mut core);
            core.stale = true;
        }
        if core.over {
            break;
        }
        core.update();
        let mut wait = core.sleep();
        if core.moves {
            if core.draw().is_ok() && beat.wait(core.place.screen) {
                core.failed = 0;
                continue;
            }
            // It fails while the screen changes, and perhaps for as long as it is locked. Then every try waits longer for the next one.
            // The end of a timer or of a call does not wait for that.
            let next = [100, 1000, 10_000][core.failed.min(2)];
            wait = Some(wait.unwrap_or(next).min(next));
            (core.moves, core.failed) = (true, core.failed + 1);
        }
        let wait = wait.map_or(INFINITE, |ms| ms.min(INFINITE as u64 - 1) as u32);
        let events = core.watch.uses.as_ref().map(|u| u.events());
        let woke = unsafe { MsgWaitForMultipleObjectsEx(events.as_ref().map(|e| &e[..]), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if events.is_some_and(|e| woke.0 < e.len() as u32) {
            core.uses();
            if let Some(search) = &core.search {
                search.again();
            }
        }
    }
    drop(core);
    if let Ok(mut said) = SAID.lock() {
        *said = None;
    }
    speak::over(window);
    let _ = unsafe { DestroyWindow(window) };
}

/// All of them need a test profile (DRIFT_DATA) and one thread, and they show nothing:
/// cargo test -p drift-island --lib window:: -- --ignored --test-threads=1
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Island;
    use std::time::Duration;

    fn ask<T: Send + 'static>(island: &Island, what: impl FnOnce(&mut Core) -> T + Send + 'static) -> T {
        let (tell, heard) = std::sync::mpsc::channel();
        island.tell.tell(move |core| _ = tell.send(what(core)));
        heard.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    #[ignore]
    fn during_a_game_the_island_listens_for_its_end_so_that_the_line_comes_back() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        island.invent("full");
        ask(&island, |_| ());
        assert!(ask(&island, |core| core.hooks.is_some() && core.form == Form::Away));
        island.invent("free");
        ask(&island, |_| ());
        std::thread::sleep(Duration::from_millis(200));
        assert!(ask(&island, |core| core.form == Form::Line));
    }

    #[test]
    #[ignore]
    fn over_a_title_bar_a_click_beside_the_piece_goes_to_the_window_below() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        island.invent("bar");
        island.timer(252);
        std::thread::sleep(Duration::from_secs(1));
        // Windows gives a click to the island where its picture is not wholly clear.
        let (form, beside, caught, wide, piece) = ask(&island, |core| {
            let (time, mut p) = (core.seconds(), Picture::new(core.stage.w, core.stage.h));
            core.stage.draw(time, 0.0, true, &mut p);
            core.catch(time, &mut p);
            let caught: Vec<i32> = (0..p.h).map(|y| (0..p.w).filter(|x| p.px[(y * p.w + x) as usize] != 0).count() as i32).collect();
            let left = core.stage.hit(time, 0.0, 0.0).1[0] as i32;
            (core.form, core.on([left - core.artist.px(20.0), 0]), caught, core.stage.w - 2 * left + core.artist.px(30.0), core.artist.px(BRIEF))
        });
        assert!(matches!(form, Form::Brief(..)) && beside == On::Nothing, "{form:?} {beside:?}");
        assert!(caught[0] > 0 && caught.iter().all(|n| *n <= wide), "{caught:?} {wide}");
        assert!(caught[piece as usize + 3..].iter().all(|n| *n == 0), "nor below it: {caught:?}");
        // A pill can be narrower than the piece it came from. The mouse at the end of the piece must not lose it, or it opens again and again.
        ask(&island, |core| {
            core.now.timer = None;
            (core.claude, core.now.waiting) = ((true, None), true);
            core.now.uses.microphone = Some("Camera".into());
            core.stale = true;
        });
        std::thread::sleep(Duration::from_secs(1));
        ask(&island, |core| {
            let left = core.stage.hit(core.seconds(), 0.0, 0.0).1[0] as i32;
            core.mouse = Some([core.stage.w - left - 2, 2]);
        });
        std::thread::sleep(Duration::from_millis(300));
        let mut seen = vec![];
        for _ in 0..40 {
            seen.push(ask(&island, |core| core.form));
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(seen.iter().all(|f| matches!(f, Form::Small(..) | Form::Large(_))), "{seen:?}");
    }

    #[test]
    #[ignore]
    fn while_nothing_can_be_shown_it_tries_less_and_less_often() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        island.invent("free"); // whatever the person has open
        ask(&island, |core| core.stage.w = 0); // a picture without a width fails, as every picture may on a locked screen
        island.timer(2);
        std::thread::sleep(Duration::from_millis(2400));
        let (failed, told) = ask(&island, |core| (core.failed, core.now.timer.as_ref().is_some_and(|t| t.told)));
        assert!((3..12).contains(&failed), "{failed} tries, and it was one every 0.1 s before");
        assert!(told, "a timer ends in time all the same");
        let end = Instant::now();
        drop(island);
        assert!(end.elapsed() < Duration::from_secs(1), "it does not wait for the next try when it has to end");
    }

    #[test]
    #[ignore]
    fn the_window_grows_for_the_chart_and_goes_back() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        island.invent("free");
        island.invent("team");
        std::thread::sleep(Duration::from_millis(300));
        let before = ask(&island, |core| [core.stage.w, core.stage.h]);
        ask(&island, |core| {
            let ms = core.ms();
            core.show.mouse(ms, On::Main);
            core.show.click();
            core.act(Act::Chart);
        });
        let (mut largest, mut shown, start) = ([0; 2], false, Instant::now());
        while start.elapsed() < Duration::from_secs(3) {
            let (size, chart, failed) = ask(&island, |core| ([core.stage.w, core.stage.h], core.form == Form::Chart, core.failed));
            assert_eq!(failed, 0);
            shown |= chart;
            largest = [0, 1].map(|i| largest[i].max(size[i]));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(shown && largest[0] > before[0], "{before:?} {largest:?}");
        assert_eq!(ask(&island, |core| ([core.stage.w, core.stage.h], core.form == Form::Chart)), (before, false), "the mouse is not on it, so it closes");
    }

    #[test]
    #[ignore]
    fn a_timer_that_got_one_more_minute_after_its_end_tells_the_new_end_too() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        island.invent("full");
        let told = || ask(&island, |core| core.now.timer.as_ref().is_some_and(|t| t.told));
        island.timer(1);
        std::thread::sleep(Duration::from_millis(1300));
        assert!(told(), "the first end");
        ask(&island, |core| {
            core.act(Act::More);
            core.now.timer.iter_mut().for_each(|t| t.end -= 59_000); // so that the test does not take a minute
            (core.now.news, core.show) = (None, Show::default());
        });
        assert!(!told(), "it runs again");
        std::thread::sleep(Duration::from_millis(1300));
        assert!(told() && ask(&island, |core| core.now.news == Some(News::TimeUp)), "the second end");
    }

    #[test]
    #[ignore]
    fn a_message_does_not_push_away_the_end_of_a_timer() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        island.invent("free");
        let came = || Some(Arrived { id: "a".into(), place: "#harbour".into(), from: String::new() });
        island.timer(1);
        std::thread::sleep(Duration::from_millis(1500));
        ask(&island, move |core| core.messages(vec![], came()));
        assert!(ask(&island, |core| core.form == Form::News && core.now.news == Some(News::TimeUp)));
        ask(&island, move |core| (core.show.close(), core.stale = true));
        std::thread::sleep(Duration::from_millis(700));
        ask(&island, move |core| core.messages(vec![], came()));
        assert!(ask(&island, |core| matches!(core.now.news, Some(News::Message(_)))));
    }

    #[test]
    #[ignore]
    fn a_click_on_a_program_clears_its_number_and_leaves_the_others() {
        let island = Island::start(Settings { music: false, copying: false, ..Settings::default() }, true).unwrap();
        let waits = |id: &str| Waiting { id: id.into(), name: id.into(), icon: None, number: 2 };
        let all = vec![waits("a"), waits("b")];
        let left = ask(&island, move |core| {
            core.messages(all, None);
            core.act(Act::Open(0));
            core.act(Act::Open(7)); // a picture can be older than the list
            core.now.messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>()
        });
        assert_eq!(left, ["b"]);
        let held = |before: Vec<Waiting>, after: Vec<Waiting>| ask(&island, move |core| {
            core.messages(before, None);
            core.held = Some(Act::Open(0));
            core.messages(after, None);
            core.held.is_some()
        });
        assert!(held(vec![waits("b")], vec![Waiting { number: 3, ..waits("b") }]));
        assert!(!held(vec![waits("b")], vec![waits("a"), waits("b")]), "another program stands there now");
    }

    /// A real message through Windows and its way to the pop-up. TRIAL = a program that sends one with the title "#demo"
    /// by the sender ID and takes it away after 10 s. Only on a desktop that nobody sees.
    #[test]
    #[ignore]
    fn a_message_pops_up_then_counts_then_goes_with_the_notification() {
        let (Ok(trial), Ok(id)) = (std::env::var("TRIAL"), std::env::var("ID")) else { return println!("no TRIAL") };
        let source = crate::Source { id, name: "Trial".into(), words: "other, DEMO".into() };
        let island = Island::start(Settings { messages: true, sources: vec![source], music: false, copying: false, claude: false, ..Settings::default() }, false).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let start = Instant::now();
        let mut sent = std::process::Command::new(trial).args(["try", "reg"]).env("TITLE", "#demo").env("HOLD", "10000").spawn().unwrap();
        let (mut last, mut steps) = (None, vec![]);
        while start.elapsed() < Duration::from_secs(20) {
            let now = ask(&island, |core| (match &core.now.news { Some(News::Message(m)) if core.form == Form::News => Some((m.place.clone(), m.from.clone())), _ => None }, core.now.messages.iter().map(|m| m.number).sum::<u32>(), core.form));
            if last.as_ref() != Some(&now) {
                println!("{:5} ms {now:?}", start.elapsed().as_millis());
                steps.push(now.clone());
                last = Some(now);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        sent.wait().unwrap();
        let up = Some(("#demo".to_owned(), String::new()));
        assert_eq!(steps, [(None, 0, Form::Line), (up, 1, Form::News), (None, 1, Form::Small(Thing::Messages, None)), (None, 0, Form::Line)]);
    }
}

#[cfg(test)]
mod call_tests {
    use super::*;

    #[test]
    fn only_a_microphone_turned_off_during_the_call_comes_back_at_its_end() {
        let call = |over| Some(Call { app: "a".into(), by: "a".into(), since: 1, over, ..Call::default() });
        assert!(running(&call(0)) && !running(&call(5)) && !running(&None));
        let (mut now, mut for_call) = (call(5), false);
        assert!(!ended(&mut now, &mut for_call) && now.is_none(), "muted before the call: stays off");
        (now, for_call) = (call(5), true);
        assert!(ended(&mut now, &mut for_call) && !for_call);
    }
}
