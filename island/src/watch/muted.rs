//! Whether the person is muted in the app of the call itself. Windows does not know that, but the app has a button for it, and the name
//! of the button says it to screen readers. Only this button and the one that ends the call are asked for, and nothing is kept.
//! When the page of a call is not in front, its tab is looked for, so that the call goes on as long as the page is open.
use super::uses::{self, Tab};
use crate::{now::Call, window::Tell};
use std::{
    cell::{Cell, RefCell},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Interface, Result, BOOL, BSTR, HRESULT},
    Win32::{
        Foundation::{HWND, LPARAM, RECT, S_FALSE, TRUE},
        Graphics::{Dwm::*, Gdi::*},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
            Variant::VARIANT,
        },
        UI::{Accessibility::*, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

/// From one look to the next.
const AGAIN: Duration = Duration::from_secs(2);
/// How long an app may take to answer, in ms. Without a limit one that hangs holds the look for more than a minute.
const ANSWERS: u32 = 1000;
/// From one look at the tabs of a browser to the next.
const TABS: Duration = Duration::from_secs(5);
/// From one search for a call behind other tabs to the next, and the least when a window gets another title.
const SEARCH: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(1)];
/// So many looks in a row without an answer end a call: about 30 s.
const UNSURE: u8 = 15;
/// A page that comes back in sight is not described anew at once.
const FRESH: Duration = Duration::from_millis(500);

/// What the buttons of an app are called, in small letters. After the words only a shortcut may follow: "Mute #general" is another button.
struct Words {
    app: &'static str,
    /// The button says so while the person is muted, and while not.
    off: &'static [&'static str],
    on: &'static [&'static str],
    /// The button that ends the call. Without it near by, "Mute" can belong to a chat or a video.
    end: &'static [&'static str],
    /// The button keeps its name and is a switch: on means muted.
    switch: bool,
}

const OFF: &[&str] = &["unmute", "unmute mic", "unmute microphone"];
const ON: &[&str] = &["mute", "mute mic", "mute microphone"];
/// shortcut: English only. In another language nothing is found and a call stays green; add the words when somebody needs them.
const APPS: [Words; 8] = [
    Words { app: "Google Meet", off: &["turn on microphone"], on: &["turn off microphone"], end: &["leave call"], switch: false },
    Words { app: "Teams", off: OFF, on: ON, end: &["leave", "hang up"], switch: false },
    Words { app: "Slack", off: OFF, on: ON, end: &["leave", "leave huddle"], switch: false },
    Words { app: "Zoom", off: OFF, on: ON, end: &["leave", "end"], switch: false },
    Words { app: "WhatsApp", off: OFF, on: ON, end: &["end call", "leave call"], switch: false },
    Words { app: "Discord", off: OFF, on: ON, end: &["disconnect"], switch: true },
    Words { app: "Signal", off: OFF, on: ON, end: &["end", "end call", "leave", "leave call"], switch: false },
    Words { app: "Jitsi Meet", off: OFF, on: ON, end: &["leave the meeting", "leave meeting"], switch: false },
];

/// What one look found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    /// The buttons of a call are there.
    pub call: bool,
    /// None when they do not say it clearly.
    pub muted: Option<bool>,
}

struct Button {
    name: String,
    /// On or off, when it is a switch.
    on: Option<bool>,
    area: RECT,
}

/// The words are the whole name, or a shortcut stands behind them: "Mute (Ctrl+D)", "Unmute, currently muted, Alt+A".
fn named(name: &str, words: &[&str]) -> bool {
    let name = name.trim().to_lowercase();
    words.iter().any(|w| name.strip_prefix(w).is_some_and(|rest| rest.is_empty() || rest.starts_with(',') || rest.trim_start().starts_with(['(', '['])))
}

/// `floating`: the small window of Meet may have no button that ends the call. Nothing else calls its button "Turn off microphone".
fn judge(words: &Words, all: &[Button], floating: bool) -> Seen {
    let shown = |b: &&Button| b.area.right > b.area.left && b.area.bottom > b.area.top;
    let middle = |b: &Button| (b.area.top + b.area.bottom) / 2;
    // In one bar, or in two that lie one above the other.
    let near = |b: &Button| floating || all.iter().filter(shown).any(|e| named(&e.name, words.end) && (middle(b) - middle(e)).abs() <= 3 * (e.area.bottom - e.area.top));
    let says = all.iter().filter(shown).filter(|b| near(b)).filter_map(|b| match b.on {
        _ if named(&b.name, words.off) => Some(true),
        _ if !named(&b.name, words.on) => None,
        Some(on) if words.switch => Some(on),
        _ => Some(false),
    });
    let says: Vec<bool> = says.collect();
    Seen { call: !says.is_empty(), muted: says.first().copied().filter(|first| says.iter().all(|s| s == first)) }
}

/// What is known of the page or window of a call whose buttons are not there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    /// It is still there, but nobody can see it.
    Open,
    /// It is in sight, and the buttons are not in it.
    Left,
    Closed,
    /// The window that had the buttons is gone, and another one may have the call.
    Unsure,
}

/// Whether the call goes on when its buttons are not there.
#[derive(Default)]
struct Hold {
    /// They were there when its window could be seen last.
    there: bool,
    /// What they said then.
    muted: Option<bool>,
    /// The app uses the microphone.
    used: bool,
    /// It was seen without them. That counts until they are back or the microphone is used anew, also when nobody can see it any more.
    left: bool,
    /// How many looks say that the call is gone. One can fall into a moment in which a tab moves or a page is drawn anew.
    gone: u8,
    unsure: u8,
    /// A microphone that is used from now on belongs to another call.
    doubt: bool,
}

impl Hold {
    fn on(&mut self, seen: Option<Seen>, used: bool, page: impl FnOnce() -> Page) -> Option<Seen> {
        if used && !self.used {
            (self.left, self.gone) = (false, 0);
        }
        self.used = used;
        let mut seen = seen?;
        // To mute, the person goes to the page, and that is seen. So who was not muted has left, also when a covered page still has its old buttons.
        let over = !used && self.muted == Some(false) && seen.muted.is_none();
        if (seen.call && !over) || !(seen.call || self.there) {
            *self = Hold { there: seen.call, muted: seen.muted.or(self.muted), used, ..Hold::default() };
            return Some(seen);
        }
        let page = if seen.call { Page::Open } else { page() };
        self.left |= page == Page::Left;
        self.gone = match page {
            _ if over || self.left => self.gone.saturating_add(1),
            Page::Closed => self.gone + 1,
            Page::Open => 0,
            _ => self.gone,
        };
        self.unsure = if page == Page::Unsure && !used { self.unsure + 1 } else { 0 };
        self.doubt = self.left || page != Page::Open;
        self.there &= self.gone < 2 && self.unsure < UNSURE;
        seen.call = self.there;
        Some(seen)
    }
}

/// A part of the window of a browser. Only a tab that may be the one of the call has a name here.
struct Part<N> {
    kind: UIA_CONTROLTYPE_ID,
    name: String,
    node: N,
}

/// In these nobody looks for a tab. Pages can be huge, and have tabs of their own.
const CLOSED: [UIA_CONTROLTYPE_ID; 6] = [UIA_DocumentControlTypeId, UIA_TabItemControlTypeId, UIA_ButtonControlTypeId, UIA_EditControlTypeId, UIA_TextControlTypeId, UIA_ImageControlTypeId];

/// The browser lists only the tabs that have room in its row: the one of the call may be there or not.
const CUT: HRESULT = S_FALSE;

/// The tab of the call, if there is one. None when the window shows no tabs, an error when it does not answer or with `CUT`.
/// `all`: whether a row lists all its tabs, None when it lists none, as in a minimized Edge.
fn find_tab<N: Clone>(window: N, below: impl Fn(&N) -> Result<Vec<Part<N>>>, all: impl Fn(&N) -> Result<Option<bool>>, is: impl Fn(&str) -> bool) -> Result<Option<Option<N>>> {
    let (mut left, mut row) = (std::collections::VecDeque::from([window]), None);
    for _ in 0..500 {
        let Some(node) = left.pop_front() else {
            return match row.map(|row| all(&row)).transpose()?.flatten() {
                Some(false) => Err(CUT.into()),
                listed => Ok(listed.map(|_| None)),
            };
        };
        for part in below(&node)? {
            if part.kind == UIA_TabItemControlTypeId && is(&part.name) {
                return Ok(Some(Some(part.node)));
            }
            if part.kind == UIA_TabControlTypeId && row.is_none() {
                row = Some(part.node.clone());
            }
            if !CLOSED.contains(&part.kind) {
                left.push_back(part.node);
            }
        }
    }
    Err(Error::empty())
}

/// The call in a tab of this window. The tab that uses the microphone or the camera counts first. Without one a room of Meet sets `room`:
/// an ended call keeps its title, and Slack or WhatsApp is open all day.
fn call_in<N: Clone>(window: N, below: impl Fn(&N) -> Result<Vec<Part<N>>>, room: &Cell<bool>) -> Option<(&'static str, Option<String>)> {
    let call = RefCell::new(None);
    let is = |name: &str| {
        let tab = uses::tab_call(name);
        room.set(room.get() || tab == Some(("Google Meet", false)));
        *call.borrow_mut() = tab.filter(|(_, records)| *records).map(|(app, _)| (app, uses::room(name)));
        call.borrow().is_some()
    };
    find_tab(window, below, |_| Ok(None), is).ok()??.and(call.into_inner())
}

/// What the tabs of a browser say. `own`: those of the window that had the buttons, None when it is gone. `plain`: it is in sight and would show its tabs.
/// A tab that moves to another window comes to the front there, and its buttons are seen. So a tab elsewhere may be any other page.
fn tabs_say(own: Option<Result<Option<bool>>>, plain: bool, mut others: impl Iterator<Item = Option<bool>>) -> Page {
    match own {
        // A window without tabs, and another page is in it.
        Some(Ok(None)) if plain => Page::Left,
        Some(Err(e)) if e.code() == CUT => Page::Unsure,
        Some(Err(_) | Ok(None | Some(true))) => Page::Open,
        _ if others.all(|has| has == Some(false)) => Page::Closed,
        _ => Page::Unsure,
    }
}

struct Looker {
    /// The windows that were in sight at the last look.
    open: RefCell<Vec<isize>>,
    all: IUIAutomation,
    wanted: IUIAutomationCondition,
    with: IUIAutomationCacheRequest,
    /// Everything but tabs with other names: those never leave the browser.
    parts: IUIAutomationCondition,
    kinds: IUIAutomationCacheRequest,
    tab: IUIAutomationCondition,
    areas: IUIAutomationCacheRequest,
}

impl Looker {
    /// The app itself sorts out which buttons have such names. No other one comes here.
    unsafe fn new(words: &Words) -> Result<Looker> {
        Looker::of(&[words.off, words.on, words.end].concat(), &uses::tab_words(words.app))
    }

    unsafe fn of(buttons: &[&str], tabs: &[&str]) -> Result<Looker> {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        all.SetConnectionTimeout(ANSWERS)?;
        all.SetTransactionTimeout(ANSWERS)?;
        let all: IUIAutomation = all.cast()?;
        let any_of = |words: &[&str]| -> Result<IUIAutomationCondition> {
            words.iter().try_fold(all.CreateFalseCondition()?, |names, word| {
                let has = all.CreatePropertyConditionEx(UIA_NamePropertyId, &VARIANT::from(BSTR::from(*word)), PropertyConditionFlags(PropertyConditionFlags_IgnoreCase.0 | PropertyConditionFlags_MatchSubstring.0))?;
                all.CreateOrCondition(&names, &has)
            })
        };
        let names = any_of(buttons)?;
        let button = all.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        let with = all.CreateCacheRequest()?;
        for what in [UIA_NamePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsTogglePatternAvailablePropertyId, UIA_ToggleToggleStatePropertyId] {
            with.AddProperty(what)?;
        }
        with.SetAutomationElementMode(AutomationElementMode_None)?;
        let tab = all.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0))?;
        let parts = all.CreateOrCondition(&all.CreateNotCondition(&tab)?, &any_of(tabs)?)?;
        let kinds = all.CreateCacheRequest()?;
        kinds.AddProperty(UIA_ControlTypePropertyId)?;
        let areas = all.CreateCacheRequest()?;
        areas.AddProperty(UIA_BoundingRectanglePropertyId)?;
        Ok(Looker { open: RefCell::default(), wanted: all.CreateAndCondition(&button, &names)?, all, with, parts, kinds, tab, areas })
    }

    unsafe fn below(&self, node: &IUIAutomationElement) -> Result<Vec<Part<IUIAutomationElement>>> {
        let found = node.FindAllBuildCache(TreeScope_Children, &self.parts, &self.kinds)?;
        (0..found.Length()?).map(|i| {
            let node = found.GetElement(i)?;
            let kind = node.CachedControlType()?;
            let name = if kind == UIA_TabItemControlTypeId { node.CurrentName()?.to_string() } else { String::new() };
            Ok(Part { kind, name, node })
        }).collect()
    }

    /// Chrome and Edge make tabs narrower down to 32, and leave out the last ones only then. No name is read here.
    unsafe fn lists_all(&self, row: &IUIAutomationElement, window: HWND) -> Result<Option<bool>> {
        let found = row.FindAllBuildCache(TreeScope_Descendants, &self.tab, &self.areas)?;
        // The narrowest: the one in front is wider, and can be the last that has room.
        let wide = (0..found.Length()?).map(|i| found.GetElement(i)?.CachedBoundingRectangle().map(|a| a.right - a.left)).collect::<Result<Vec<_>>>()?;
        Ok(wide.into_iter().min().map(|wide| wide * 96 > 33 * GetDpiForWindow(window) as i32))
    }

    /// The tab of the call in this browser window.
    unsafe fn tab(&self, window: HWND, app: &str) -> Result<Option<Option<IUIAutomationElement>>> {
        find_tab(self.all.ElementFromHandle(window)?, |node| self.below(node), |row| self.lists_all(row, window), |name| uses::tab_of(app, name))
    }

    /// A call behind other tabs in one of the windows of this browser.
    unsafe fn behind(&self, by: &str, rooms: bool) -> Option<Tab> {
        let mut first = None;
        for window in uses::windows_by(by) {
            let (Ok(node), room) = (self.all.ElementFromHandle(HWND(window as _)), Cell::new(false)) else { continue };
            let tab = |app, room| Tab { by: by.into(), window, app, room };
            if let Some((app, room)) = call_in(node, |node| self.below(node), &room) {
                return Some(tab(app, room));
            }
            first = first.or((rooms && room.get()).then(|| tab("Google Meet", None)));
        }
        first
    }

    unsafe fn choose(&self, window: HWND, app: &str) -> Result<()> {
        let tab = self.tab(window, app)?.flatten().ok_or_else(Error::empty)?;
        tab.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?.Select()
    }

    unsafe fn look(&self, window: HWND) -> Result<Vec<Button>> {
        let found = self.all.ElementFromHandle(window)?.FindAllBuildCache(TreeScope_Descendants, &self.wanted, &self.with)?;
        (0..found.Length()?).map(|i| {
            let b = found.GetElement(i)?;
            let switch = bool::try_from(&b.GetCachedPropertyValue(UIA_IsTogglePatternAvailablePropertyId)?).unwrap_or(false);
            let on = if switch { i32::try_from(&b.GetCachedPropertyValue(UIA_ToggleToggleStatePropertyId)?).ok().map(|s| s == ToggleState_On.0) } else { None };
            Ok(Button { name: b.CachedName()?.to_string(), on, area: b.CachedBoundingRectangle()? })
        }).collect()
    }
}

/// Puts the tab of a call in front of the others in its browser and gives that window. None when there is no such tab, and for an app with windows of its own.
pub fn choose_call_tab(call: &Call) -> Option<isize> {
    let words = APPS.iter().find(|w| w.app == call.app)?;
    let mut all = uses::browser(&call.by, &call.app)?;
    all.sort_by_key(|(w, front)| (*w != call.window, !front));
    let looker = unsafe { Looker::new(words) }.ok()?;
    all.into_iter().find(|(w, front)| *front || unsafe { looker.choose(HWND(*w as _), &call.app) }.is_ok()).map(|(w, _)| w)
}

/// Looks for a call behind other tabs, on a thread of its own, while a browser uses the microphone or the camera and no call is known. Dropped it ends.
pub struct Search {
    again: Sender<()>,
    by: Vec<String>,
}

impl Search {
    /// `rooms`: a room of Meet counts also when the browser does not say that its tab uses the microphone.
    pub fn new(by: Vec<String>, rooms: bool, tell: Tell) -> Search {
        let ((again, asked), all) = (channel(), by.clone());
        std::thread::spawn(move || {
            let Ok(looker) = (unsafe { Looker::of(&[], &uses::all_tab_words()) }) else { return };
            loop {
                if let Some(tab) = all.iter().find_map(|by| unsafe { looker.behind(by, rooms) }) {
                    tell.tell(move |core| core.behind(tab));
                } else if let Some(by) = all.iter().find(|by| uses::windows_by(by).into_iter().any(uses::above_us)) {
                    let name = uses::name_by(by);
                    tell.tell(move |core| core.refused(name));
                }
                if asked.recv_timeout(SEARCH[0]) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
                std::thread::sleep(SEARCH[1]);
                while asked.try_recv().is_ok() {}
            }
        });
        Search { again, by }
    }

    pub fn is_of(&self, by: &[String]) -> bool {
        self.by == by
    }

    /// Looks at once.
    pub fn again(&self) {
        let _ = self.again.send(());
    }
}

/// Looks again and again at the windows of one call, on a thread of its own. Dropped it ends.
pub struct Muted {
    again: Sender<()>,
    /// The app uses the microphone.
    used: Arc<AtomicBool>,
    /// The app, and who uses the microphone for it.
    of: [String; 2],
}

impl Muted {
    /// None for an app whose button nobody knows.
    pub fn new(call: &Call, tell: Tell) -> Option<Muted> {
        let words = APPS.iter().find(|w| w.app == call.app)?;
        let ((again, asked), of) = (channel(), [call.app.clone(), call.by.clone()]);
        let ([app, by], used) = (of.clone(), Arc::new(AtomicBool::new(call.used)));
        let (mut hold, mut at) = (Hold { there: call.seen, muted: call.quiet, used: call.used, ..Hold::default() }, call.window);
        let (in_use, blind) = (used.clone(), call.blind);
        std::thread::spawn(move || {
            let Ok(looker) = (unsafe { Looker::new(words) }) else { return };
            let mut tabs = None;
            loop {
                let places = uses::places(&by, &app);
                // Who looks at another page can have the buttons in the small window of Meet.
                let floats = if (hold.there || blind) && app == "Google Meet" { uses::floating(&by) } else { vec![] };
                let found = look(&looker, words, &places, &floats);
                at = found.at.unwrap_or(at);
                let page = || {
                    if found.empty.contains(&at) {
                        return Page::Left;
                    }
                    let Some(all) = uses::browser(&by, &app) else {
                        let there = unsafe { IsWindow(Some(HWND(at as _))).as_bool() && IsWindowVisible(HWND(at as _)).as_bool() };
                        // Its other windows are all in sight and none has the buttons. Without a window it is closed too.
                        let none = places.is_empty() || !in_use.load(Relaxed) && places.iter().all(|w| found.empty.contains(w));
                        return if there { Page::Open } else if none { Page::Closed } else { Page::Unsure };
                    };
                    if !found.empty.is_empty() {
                        return Page::Left;
                    }
                    let own = all.iter().find(|(w, _)| *w == at);
                    if own.is_some_and(|(_, front)| *front) {
                        return Page::Open;
                    }
                    if let Some((_, known)) = tabs.filter(|(when, known)| matches!(known, Page::Open | Page::Unsure) && Instant::elapsed(when) < TABS) {
                        return known;
                    }
                    let tab = |w: isize| unsafe { looker.tab(HWND(w as _), &app) }.map(|tabs| tabs.map(|tab| tab.is_some()));
                    let others = all.iter().filter(|(w, _)| *w != at).map(|(w, front)| if *front { Some(true) } else { tab(*w).ok().flatten() });
                    let known = tabs_say(own.map(|_| tab(at)), plain(HWND(at as _)), others);
                    tabs = Some((Instant::now(), known));
                    known
                };
                let (seen, app) = (hold.on(found.seen, in_use.load(Relaxed), page), app.clone());
                let doubt = hold.doubt;
                if !tell.tell(move |core| core.seen(&app, seen, doubt)) {
                    return;
                }
                if asked.recv_timeout(AGAIN) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        });
        Some(Muted { again, used, of })
    }

    pub fn is_of(&self, call: &Call) -> bool {
        self.of == [call.app.as_str(), call.by.as_str()]
    }

    pub fn uses(&self, microphone: bool) {
        self.used.store(microphone, Relaxed);
    }

    /// Looks at once.
    pub fn again(&self) {
        let _ = self.again.send(());
    }
}

/// In sight and not full screen: there a browser takes the frame away, and its tabs too.
fn plain(window: HWND) -> bool {
    (unsafe { GetWindowLongPtrW(window, GWL_STYLE) }) as u32 & WS_CAPTION.0 == WS_CAPTION.0 && in_sight(window)
}

/// A browser stops to describe a page that nobody can see: its button stays as it was. So some part of the window has to be in sight.
/// Where that is not clear it counts as covered.
pub fn in_sight(window: HWND) -> bool {
    struct Left(HWND, HRGN);
    unsafe fn cloaked(w: HWND) -> bool {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(w, DWMWA_CLOAKED, &raw mut cloaked as _, 4).is_ok() && cloaked != 0
    }
    /// Without the clear border that Windows puts around a window.
    unsafe fn area(w: HWND) -> Option<RECT> {
        let mut area = RECT::default();
        DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &raw mut area as _, size_of::<RECT>() as u32).ok()?;
        Some(area)
    }
    unsafe fn change(region: HRGN, area: &RECT, how: RGN_COMBINE_MODE) {
        let part = CreateRectRgnIndirect(area);
        CombineRgn(Some(region), Some(region), Some(part), how);
        let _ = DeleteObject(part.into());
    }
    unsafe extern "system" fn screen(_: HMONITOR, _: HDC, area: *mut RECT, all: LPARAM) -> BOOL {
        change(HRGN(all.0 as _), &*area, RGN_OR);
        TRUE
    }
    /// From the front one to ours: each takes its part away.
    unsafe extern "system" fn above(w: HWND, left: LPARAM) -> BOOL {
        let left = &*(left.0 as *const Left);
        if w == left.0 {
            return BOOL(0);
        }
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(w, GWL_EXSTYLE) as u32);
        let (mut clear, mut how) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        // Our own windows and most signs on the screen have clear parts. What cannot be asked is such a one.
        let solid = !style.contains(WS_EX_LAYERED) || GetLayeredWindowAttributes(w, None, Some(&mut clear), Some(&mut how)).is_ok() && how == LWA_ALPHA && clear == 255;
        if solid && !style.contains(WS_EX_TRANSPARENT) && IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() && !cloaked(w) {
            if let Some(area) = area(w) {
                change(left.1, &area, RGN_DIFF);
            }
        }
        TRUE
    }
    unsafe {
        let Some(area) = area(window).filter(|_| !IsIconic(window).as_bool() && !cloaked(window)) else { return false };
        let left = Left(window, CreateRectRgn(0, 0, 0, 0));
        let _ = EnumDisplayMonitors(None, None, Some(screen), LPARAM(left.1 .0 as isize));
        let own = CreateRectRgnIndirect(&area);
        CombineRgn(Some(left.1), Some(left.1), Some(own), RGN_AND);
        let _ = DeleteObject(own.into());
        let _ = EnumWindows(Some(above), LPARAM(&raw const left as isize));
        let mut rest = RECT::default();
        let seen = GetRgnBox(left.1, &mut rest).0 > NULLREGION.0;
        let _ = DeleteObject(left.1.into());
        seen
    }
}

/// What one look at the windows of a call found.
struct Found {
    /// None when an app did not answer in time.
    seen: Option<Seen>,
    /// The window with the buttons.
    at: Option<isize>,
    /// The windows in sight that have none.
    empty: Vec<isize>,
}

/// A minimized window shows no buttons, so the call counts as not seen. Of a covered one only the call counts: what its button says can be old.
fn look(looker: &Looker, words: &Words, windows: &[isize], floating: &[isize]) -> Found {
    let mut best = Found { seen: Some(Seen::default()), at: None, empty: vec![] };
    let all = || windows.iter().chain(floating).copied();
    let open: Vec<isize> = all().filter(|w| in_sight(HWND(*w as _))).collect();
    if looker.open.replace(open.clone()).iter().filter(|w| open.contains(w)).count() < open.len() {
        std::thread::sleep(FRESH);
    }
    for window in all() {
        if unsafe { IsIconic(HWND(window as _)) }.as_bool() {
            continue;
        }
        let floats = !windows.contains(&window);
        match unsafe { looker.look(HWND(window as _)) }.map(|all| judge(words, &all, floats)) {
            Ok(seen) if seen.call => {
                let clear = open.contains(&window);
                best.seen = Some(Seen { muted: seen.muted.filter(|_| clear), ..seen });
                best.at = Some(window).filter(|_| !floats).or(best.at);
                if clear {
                    break;
                }
            }
            Ok(_) if !floats && open.contains(&window) => best.empty.push(window),
            Ok(_) => {}
            Err(_) if best.seen == Some(Seen::default()) => best.seen = None,
            Err(_) => {}
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(name: &str, y: i32) -> Button {
        Button { name: name.into(), on: None, area: RECT { left: 0, top: y, right: 40, bottom: y + 40 } }
    }

    fn of(app: &str, all: &[Button]) -> (bool, Option<bool>) {
        let seen = judge(APPS.iter().find(|w| w.app == app).unwrap(), all, false);
        (seen.call, seen.muted)
    }

    #[test]
    fn the_button_of_the_call_says_whether_the_person_is_muted() {
        for (app, off, on, end) in [
            ("Google Meet", "Turn on microphone (ctrl + d)", "Turn off microphone (ctrl + d)", "Leave call"),
            ("Teams", "Unmute mic (Ctrl+Shift+M)", "Mute (Ctrl+Shift+M)", "Leave (Ctrl+Shift+H)"),
            ("Zoom", "Unmute, currently muted, Alt+A", "Mute, currently unmuted, Alt+A", "End, Alt+Q"),
            ("Signal", "Unmute mic", "Mute mic", "Leave"),
            ("Jitsi Meet", "Unmute microphone", "Mute microphone", "Leave the meeting"),
        ] {
            assert_eq!(of(app, &[b(off, 900), b(end, 900)]), (true, Some(true)), "{app}");
            assert_eq!(of(app, &[b(on, 900), b(end, 900)]), (true, Some(false)), "{app}");
        }
        let switch = |on| [Button { on: Some(on), ..b("Mute", 900) }, b("Disconnect", 840)];
        assert_eq!([of("Discord", &switch(true)), of("Discord", &switch(false))], [(true, Some(true)), (true, Some(false))]);
    }

    /// A made-up window of a browser: kind, name, what is below.
    struct Made(UIA_CONTROLTYPE_ID, &'static str, Vec<Made>);

    fn tab_in(window: &Made) -> Result<Option<bool>> {
        fn below<'a>(n: &&'a Made) -> Result<Vec<Part<&'a Made>>> {
            assert!(n.0 != UIA_DocumentControlTypeId, "no page is opened");
            Ok(n.2.iter().map(|m| Part { kind: m.0, name: m.1.into(), node: m }).collect())
        }
        // "cut" stands for the narrow tabs of a full row.
        let all = |row: &&Made| Ok(row.2.last().map(|tab| tab.1 != "cut"));
        find_tab(window, below, all, |name| uses::tab_of("Google Meet", name)).map(|tabs| tabs.map(|tab| tab.is_some()))
    }

    #[test]
    fn the_tab_of_a_call_is_found_also_behind_others() {
        let window = |tabs: Vec<Made>| {
            let page = Made(UIA_DocumentControlTypeId, "", vec![Made(UIA_TabItemControlTypeId, "Meet - in-the-page", vec![])]);
            Made(UIA_WindowControlTypeId, "", vec![page, Made(UIA_PaneControlTypeId, "", tabs)])
        };
        let strip = |names: &[&'static str]| vec![Made(UIA_TabControlTypeId, "", names.iter().map(|n| Made(UIA_TabItemControlTypeId, n, vec![])).collect())];
        assert_eq!(tab_in(&window(strip(&["News", "Meet - abc-defg-hij - Microphone recording"]))), Ok(Some(true)));
        assert_eq!(tab_in(&window(strip(&["News", "Google Meet"]))), Ok(Some(false)), "closed, and a tab inside a page does not count");
        assert_eq!(tab_in(&window(vec![])), Ok(None), "a window that shows no tabs says nothing");
        assert_eq!(tab_in(&window(strip(&[]))), Ok(None), "a minimized Edge has a row without tabs");
        assert_eq!(tab_in(&window(strip(&["News", "cut"]))), Err(CUT.into()), "the last tabs have no room");
        assert_eq!(tab_in(&window(strip(&["Meet - abc-defg-hij", "cut"]))), Ok(Some(true)));
        assert!(find_tab((), |_| Err(Error::empty()), |_| Ok(None), |_| true).is_err());
    }

    #[test]
    fn a_search_finds_the_tab_that_uses_the_microphone_first() {
        fn below<'a>(n: &&'a Made) -> Result<Vec<Part<&'a Made>>> {
            Ok(n.2.iter().map(|m| Part { kind: m.0, name: m.1.into(), node: m }).collect())
        }
        let look = |names: &[&'static str]| {
            let strip = Made(UIA_TabControlTypeId, "", names.iter().map(|n| Made(UIA_TabItemControlTypeId, n, vec![])).collect());
            let (window, room) = (Made(UIA_WindowControlTypeId, "", vec![strip]), Cell::new(false));
            (call_in(&window, below, &room).map(|(app, _)| app), room.get())
        };
        assert_eq!(look(&["Repository", "Meet - abc-defg-hij - Microphone recording"]), (Some("Google Meet"), false));
        assert_eq!(look(&["Repository", "Meet - abc-defg-hij - Desktop content shared"]), (Some("Google Meet"), false), "sharing the screen");
        assert_eq!(look(&["Meet - abc-defg-hij", "Design review | Microsoft Teams - Camera recording"]).0, Some("Teams"), "the ended call is not the one");
        assert_eq!(look(&["Meet - abc-defg-hij", "Repository"]), (None, true));
        assert_eq!(look(&["Google Meet", "Chat | Slack", "How we meet - a blog", "Voice recorder - Microphone recording"]), (None, false));
    }

    const NONE: Option<Seen> = Some(Seen { call: false, muted: None });
    const RED: Option<Seen> = Some(Seen { call: true, muted: Some(true) });
    const GREEN: Option<Seen> = Some(Seen { call: true, muted: Some(false) });
    /// Goes on, but nobody can see the button.
    const DIM: Option<Seen> = Some(Seen { call: true, muted: None });

    /// A call whose buttons were just seen, and the microphone is free.
    fn after(seen: Option<Seen>) -> Hold {
        let mut hold = Hold::default();
        assert_eq!(hold.on(seen, false, || panic!("not asked")), seen);
        hold
    }

    #[test]
    fn a_call_goes_on_until_its_page_is_closed_or_left() {
        assert_eq!(Hold::default().on(NONE, false, || Page::Open), NONE, "an open page is no call before its buttons were there");
        let mut hold = after(RED);
        for _ in 0..1800 {
            assert_eq!(hold.on(NONE, false, || Page::Open), DIM, "muted for an hour, with another tab in front");
        }
        assert!(!hold.doubt, "who unmutes now is in the same call");
        assert_eq!(hold.on(None, false, || panic!("not asked")), None, "the app hangs");
        assert_eq!([Page::Closed, Page::Open].map(|p| hold.on(NONE, false, || p)), [DIM, DIM], "one look can be wrong");
        assert_eq!([Page::Closed, Page::Closed].map(|p| hold.on(NONE, false, || p)), [DIM, NONE], "closed");
        assert_eq!(hold.on(NONE, false, || Page::Open), NONE, "the page after the call is none");
    }

    #[test]
    fn a_window_without_tabs_does_not_hold_a_call_whose_tab_was_closed() {
        let says = |own, plain, others: &[Option<bool>]| tabs_say(own, plain, others.iter().copied());
        let (no, popup) = (|| Some(Ok(Some(false))), None);
        assert_eq!(says(no(), true, &[Some(false)]), Page::Closed);
        assert_eq!([says(no(), true, &[popup]), says(None, false, &[popup])], [Page::Unsure; 2], "a popup beside it");
        assert_eq!([says(no(), true, &[Some(true)]), says(None, false, &[Some(true)])], [Page::Unsure; 2], "another page with such a name");
        assert_eq!([says(Some(Ok(Some(true))), true, &[]), says(Some(Err(Error::empty())), true, &[])], [Page::Open; 2]);
        assert_eq!([says(Some(Ok(None)), false, &[]), says(Some(Ok(None)), true, &[])], [Page::Open, Page::Left], "a call in a popup: nobody sees it, another page is in it");
        assert_eq!(says(Some(Err(CUT.into())), true, &[]), Page::Unsure, "more tabs than the row has room for");
        let mut hold = after(RED);
        let looks = (0..40).take_while(|_| hold.on(NONE, false, || Page::Unsure) == DIM).count() as u32;
        assert!((20..=40).contains(&(looks * AGAIN.as_secs() as u32)), "{looks} looks");
        let mut hold = after(RED);
        assert!((0..100).all(|_| hold.on(NONE, true, || Page::Unsure) == DIM), "the microphone is used");
    }

    #[test]
    fn who_leaves_and_looks_at_something_else_at_once_is_in_no_call() {
        let mut hold = after(RED);
        assert_eq!([Page::Left, Page::Open].map(|p| hold.on(NONE, false, || p)), [DIM, NONE]);
        let mut hold = after(RED);
        assert_eq!(hold.on(NONE, true, || Page::Left), DIM);
        assert_eq!(hold.on(NONE, false, || Page::Open), NONE, "the app lets go of the microphone only later");
        let mut hold = after(RED);
        assert_eq!(hold.on(NONE, false, || Page::Left), DIM);
        assert_eq!([(); 3].map(|_| hold.on(NONE, true, || Page::Open)), [DIM; 3], "the microphone is used anew");
        let mut hold = after(RED);
        assert_eq!([NONE, RED, NONE].map(|s| hold.on(s, false, || Page::Left)), [DIM, RED, DIM], "the buttons are back");
    }

    #[test]
    fn who_was_not_muted_and_uses_no_microphone_any_more_is_in_no_call() {
        let mut hold = after(GREEN);
        assert_eq!([(); 3].map(|_| hold.on(NONE, true, || Page::Open)), [DIM; 3]);
        assert_eq!([(); 2].map(|_| hold.on(NONE, false, || Page::Open)), [DIM, NONE], "the other side ended it, its tab is behind");
        assert!(!hold.doubt, "or only another microphone was taken");
        let mut hold = after(RED);
        assert_eq!([Page::Open, Page::Left, Page::Left].map(|p| hold.on(NONE, false, || p)), [DIM, DIM, NONE], "ended while muted: over when the page is seen again");
    }

    #[test]
    fn a_covered_page_with_old_buttons_does_not_hold_a_call_that_is_over() {
        let covered = |hold: &mut Hold, used| hold.on(DIM, used, || panic!("not asked"));
        let mut hold = after(GREEN);
        assert_eq!([(); 3].map(|_| covered(&mut hold, true)), [DIM; 3], "it goes on behind another window");
        assert_eq!([(); 4].map(|_| covered(&mut hold, false)), [DIM, NONE, NONE, NONE], "the other side ended it");
        assert_eq!(covered(&mut hold, true), DIM, "only another microphone was taken");
        let mut hold = after(RED);
        assert!((0..100).all(|_| covered(&mut hold, false) == DIM), "who is muted may use none");
        let mut hold = after(GREEN);
        assert_eq!([DIM, GREEN, DIM].map(|s| hold.on(s, false, || panic!("not asked"))), [DIM, GREEN, DIM], "seen again in between");
    }

    #[test]
    fn the_small_window_of_meet_says_it_without_the_button_that_ends_the_call() {
        let small = |name| judge(&APPS[0], &[b(name, 200)], true).muted;
        assert_eq!([small("Turn on microphone"), small("Turn off microphone"), small("Mute tab")], [Some(true), Some(false), None]);
    }

    /// The window of a made-up call, in a program of its own: shown until it is ended. With HANG it never answers.
    #[test]
    #[ignore]
    fn hold_a_window() {
        use windows::{core::{w, HSTRING}, Win32::UI::WindowsAndMessaging::*};
        unsafe {
            let title = HSTRING::from(std::env::var("TITLE").unwrap());
            let top = CreateWindowExW(Default::default(), w!("STATIC"), &title, WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 500, 300, None, None, None, None).unwrap();
            for (n, name) in [w!("Unmute"), w!("Leave")].into_iter().enumerate() {
                CreateWindowExW(Default::default(), w!("BUTTON"), name, WS_CHILD | WS_VISIBLE, 10 + 120 * n as i32, 200, 100, 30, Some(top), None, None, None).unwrap();
            }
            if std::env::var("HANG").is_ok() {
                std::thread::sleep(Duration::from_secs(12));
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }

    /// Its window and the program. Only on a desktop that nobody sees.
    fn held(title: &str, hang: bool) -> (HWND, std::process::Child) {
        use windows::{core::HSTRING, Win32::UI::WindowsAndMessaging::FindWindowW};
        let mut program = std::process::Command::new(std::env::current_exe().unwrap());
        program.args(["--ignored", "--exact", "watch::muted::tests::hold_a_window"]).env("TITLE", title);
        let child = if hang { program.env("HANG", "1") } else { &mut program }.spawn().unwrap();
        std::thread::sleep(Duration::from_secs(2));
        (unsafe { FindWindowW(None, &HSTRING::from(title)) }.unwrap(), child)
    }

    #[test]
    #[ignore]
    fn a_button_that_nobody_can_see_does_not_say_muted() {
        use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
        let (window, mut child) = held("Made-up call", false);
        let words = APPS.iter().find(|w| w.app == "Zoom").unwrap();
        let looker = unsafe { Looker::new(words) }.unwrap();
        let now = || look(&looker, words, &[window.0 as isize], &[]).seen.map(|s| (s.call, s.muted));
        let place = |w, [x, y, wide, high]: [i32; 4]| unsafe { SetWindowPos(w, Some(HWND_TOP), x, y, wide, high, SWP_NOACTIVATE | SWP_SHOWWINDOW) }.unwrap();
        place(window, [100, 100, 500, 300]);
        let mut seen = vec![now()];
        let other = unsafe { CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), w!("Other"), WS_POPUP | WS_VISIBLE, 0, 0, 400, 600, None, None, None, None) }.unwrap();
        for area in [[0, 0, 400, 600], [0, 0, 800, 600], [0, 0, 400, 600]] {
            place(other, area);
            seen.push(now());
        }
        let _ = (unsafe { DestroyWindow(other) }, child.kill(), child.wait());
        let yes = Some((true, Some(true)));
        assert_eq!(seen, [yes, yes, Some((true, None)), yes], "alone, half covered, covered, half covered");
    }

    #[test]
    #[ignore]
    fn a_program_that_hangs_holds_the_look_only_shortly() {
        let (window, mut child) = held("Made-up call that hangs", true);
        let words = APPS.iter().find(|w| w.app == "Zoom").unwrap();
        let looker = unsafe { Looker::new(words) }.unwrap();
        let since = std::time::Instant::now();
        let seen = look(&looker, words, &[window.0 as isize], &[]).seen;
        let took = since.elapsed();
        let _ = (child.kill(), child.wait());
        assert!(took < Duration::from_secs(4) && seen.and_then(|s| s.muted).is_none(), "{seen:?} after {took:?}");
    }

    #[test]
    fn a_button_that_may_not_belong_to_the_call_says_nothing() {
        let nothing = (false, None);
        assert_eq!(of("Slack", &[]), nothing);
        assert_eq!(of("Slack", &[b("Unmute #general", 900), b("Unmute conversation", 900), b("Leave", 900)]), nothing, "a chat");
        assert_eq!(of("Slack", &[b("Unmute", 900)]), nothing, "a video without a call");
        assert_eq!(of("Slack", &[b("Unmute", 100), b("Mute", 900), b("Leave", 900)]), (true, Some(false)), "a video far from the call");
        assert_eq!(of("Slack", &[b("Unmute", 860), b("Mute", 900), b("Leave", 900)]), (true, None), "two that say different things");
        let hidden = Button { area: RECT::default(), ..b("Unmute", 0) };
        assert_eq!(of("Slack", &[hidden, b("Mute", 900), b("Leave", 900)]), (true, Some(false)));
    }

    /// Pages in a test browser on a desktop of its own: tools\mute\trial.ps1. A title is "T_Slack_muted_", or that of Meet.
    #[test]
    #[ignore]
    fn the_buttons_of_test_pages() {
        let all = uses::windows(&|_| true);
        let (mut bad, mut n) = (0, 0);
        for (window, title) in &all {
            let [_, app, want] = title.split('_').take(3).collect::<Vec<_>>()[..] else { continue };
            if app == "Tab" {
                // The page of Meet is a tab behind this one, or there is none. With 100 tabs the browser leaves it out: then nobody knows.
                let cut = title.contains("_100_");
                let looker = unsafe { Looker::new(&APPS[0]) }.unwrap();
                for small in [false, true] {
                    if small {
                        let _ = unsafe { ShowWindow(HWND(*window as _), SW_SHOWMINNOACTIVE) };
                        std::thread::sleep(FRESH);
                    }
                    let begun = Instant::now();
                    let found = unsafe { looker.tab(HWND(*window as _), APPS[0].app) }.map(|tabs| tabs.map(|tab| tab.is_some()));
                    // A minimized window may say that it does not know, but nothing wrong.
                    let good = if cut { found == Err(CUT.into()) } else { found == Ok(Some(want == "yes")) } || small && !matches!(found, Ok(Some(_)));
                    println!("{}: tab behind, {want}, minimized {small}: {found:?} after {} ms: {}", title.split(' ').next().unwrap_or(""), begun.elapsed().as_millis(), if good { "good" } else { "BAD" });
                    (bad, n) = (bad + !good as u32, n + 1);
                    // The dock starts while the tab of the call is already behind: no title tells of it.
                    let (begun, room) = (Instant::now(), Cell::new(false));
                    let call = unsafe { looker.all.ElementFromHandle(HWND(*window as _)) }.ok().and_then(|node| call_in(node, |n| unsafe { looker.below(n) }, &room));
                    let good = room.get() == (want == "yes" && !cut) && call.is_none() || small && !room.get();
                    println!("dock starts while the call's tab is already behind, {want}, minimized {small}: {} after {} ms: {}", room.get(), begun.elapsed().as_millis(), if good { "good" } else { "BAD" });
                    (bad, n) = (bad + !good as u32, n + 1);
                }
                continue;
            }
            let Some(words) = APPS.iter().find(|w| w.app == app) else { continue };
            let looker = unsafe { Looker::new(words) }.unwrap();
            let begun = std::time::Instant::now();
            let mut seen = look(&looker, words, &[*window], &[]).seen;
            let first = begun.elapsed().as_millis();
            // A browser begins to describe its page only when somebody asks.
            for _ in 0..8 {
                if seen.is_some_and(|s| s.call) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
                seen = look(&looker, words, &[*window], &[]).seen;
            }
            let muted = match want { "muted" => Some(true), "open" => Some(false), _ => None };
            let good = seen == Some(Seen { call: muted.is_some(), muted });
            println!("{app}, {want}: {seen:?} first look {first} ms, found after {} ms: {}", begun.elapsed().as_millis(), if good { "good" } else { "BAD" });
            (bad, n) = (bad + !good as u32, n + 1);
        }
        let words = &APPS[0];
        let looker = unsafe { Looker::new(words) }.unwrap();
        let (mut times, mut changes, mut last, begun) = (vec![], 0, None, std::time::Instant::now());
        while begun.elapsed() < Duration::from_secs(24) {
            let now = std::time::Instant::now();
            let seen = look(&looker, words, &uses::places("", words.app), &[]).seen.and_then(|s| s.muted);
            times.push(now.elapsed().as_millis());
            changes += (seen.is_some() && last.is_some() && seen != last) as u32;
            last = seen.or(last);
            std::thread::sleep(AGAIN);
        }
        println!("Meet: {changes} changes seen (the page mutes every 6 s), ms per look {times:?}");
        assert!(bad == 0 && n > 0 && changes >= 2, "{bad} of {n} bad, {changes} changes");
    }
}
