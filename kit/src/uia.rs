//! For people who use a screen reader. Windows asks what is in the window and what can be done there. Every question is answered on the thread of the
//! window, from `Ui`; what a reader wants to do happens a moment later, like a click.
#![allow(non_upper_case_globals)] // the names of Windows
use crate::{
    lay::Rect,
    node::{Place, Style},
    tree::{kids, mix, What},
    ui::{Say, Sheet, Ui},
    window::{Shell, READER},
};
use std::{
    cell::{Cell, RefCell},
    rc::Weak,
};
use windows::{
    core::{implement, Error, IUnknown, IUnknownImpl, Result, BOOL, BSTR, HRESULT, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayCreateVector, SafeArrayPutElement},
            Variant::{VARIANT, VT_I4},
        },
        UI::{Accessibility::*, Input::KeyboardAndMouse::{VK_A, VK_ESCAPE}, WindowsAndMessaging::PostMessageW},
    },
};

type Wish = Box<dyn FnOnce(&mut Ui)>;
/// What a reader hears of: an item, and which word of a choice. 0 is all of it.
type Part = (u64, usize);

const HOW: ProviderOptions = ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0);

fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

// --- what a reader hears of ---

fn layer(ui: &Ui, i: usize) -> Option<&Sheet> {
    ui.sheets.iter().skip(1).find(|s| s.items.0 == i)
}

/// A reader hears of this item. The words of all others belong to the next one around them that it hears of.
fn heard(ui: &Ui, i: usize) -> bool {
    let item = &ui.items[i];
    let alone = || !ui.up(i).skip(1).any(|a| ui.items[a].press);
    match &item.what {
        _ if item.press || item.control() => true,
        What::Button { .. } | What::Scroll | What::Bar(_) | What::Ring(_) => true,
        What::Text { text, .. } => !text.is_empty() && alone(),
        What::Picture(_) => !item.name.is_empty() && alone(),
        What::Icon { .. } => false,
        _ => layer(ui, i).is_some() || !ui.members(i).is_empty(),
    }
}

/// The next one around it that a reader hears of. None: the window.
fn around(ui: &Ui, i: usize) -> Option<usize> {
    ui.up(i).skip(1).find(|a| heard(ui, *a))
}

fn walk(ui: &Ui, i: usize, out: &mut Vec<Part>) {
    for k in kids(&ui.items, i) {
        if heard(ui, k) {
            out.push((ui.items[k].id, 0));
        } else {
            walk(ui, k, out);
        }
    }
}

/// What is directly in it. None: in the window. What lies behind an open question is not there for a reader.
fn below(ui: &Ui, i: Option<usize>) -> Vec<Part> {
    let mut out = vec![];
    match i {
        Some(i) => match &ui.items[i].what {
            What::Choice { all, .. } => out.extend((1..=all.len()).map(|n| (ui.items[i].id, n))),
            _ => walk(ui, i, &mut out),
        },
        None => for n in ui.base()..ui.sheets.len() {
            let i = ui.sheets[n].items.0;
            if n == 0 && !heard(ui, i) { walk(ui, i, &mut out) } else { out.push((ui.items[i].id, 0)) }
        },
    }
    out
}

/// The texts in it, without those of other things that can be pressed.
fn words(ui: &Ui, i: usize, out: &mut Vec<String>) {
    for k in kids(&ui.items, i).filter(|k| !ui.items[*k].press && !ui.items[*k].control()) {
        match (&ui.items[k].what, ui.items[k].name.as_str()) {
            (_, name) if !name.is_empty() => out.push(name.into()),
            (What::Text { text, .. }, _) if !text.is_empty() => out.push(text.clone()),
            _ => words(ui, k, out),
        }
    }
}

fn name(ui: &Ui, i: usize) -> String {
    let item = &ui.items[i];
    match &item.what {
        _ if !item.name.is_empty() => return item.name.clone(),
        What::Text { text, .. } | What::Button { text, .. } | What::Field { hint: text, .. } if !text.is_empty() => return text.clone(),
        _ => {}
    }
    let mut all = vec![];
    if item.press || layer(ui, i).is_some() {
        words(ui, i, &mut all);
    }
    if layer(ui, i).is_some_and(|s| !matches!(s.place, Place::Bottom)) {
        all.truncate(1); // a question is called by its headline, the rest is read in it
    }
    if all.is_empty() { item.tip.clone() } else { all.join(", ") }
}

/// What it is, and a better word for it where Windows has none.
fn role(ui: &Ui, i: usize) -> (UIA_CONTROLTYPE_ID, &'static str) {
    let item = &ui.items[i];
    if let Some(s) = layer(ui, i) {
        return match s.place {
            Place::Under(_) => (UIA_MenuControlTypeId, ""),
            Place::Bottom => (UIA_GroupControlTypeId, "message"),
            _ => (UIA_PaneControlTypeId, "dialog"),
        };
    }
    let kind = match item.what {
        What::Switch(_) => return (UIA_ButtonControlTypeId, "switch"),
        What::Button { .. } => UIA_ButtonControlTypeId,
        What::Slider(_) => UIA_SliderControlTypeId,
        What::Select { .. } => UIA_ComboBoxControlTypeId,
        What::Choice { .. } => UIA_GroupControlTypeId,
        What::Field { .. } => UIA_EditControlTypeId,
        What::Bar(_) | What::Ring(_) => UIA_ProgressBarControlTypeId,
        What::Scroll => UIA_PaneControlTypeId,
        _ if item.press && matches!(ui.sheets[ui.sheet_of(i)].place, Place::Under(_)) => UIA_MenuItemControlTypeId,
        _ if item.press => if set(ui, i).is_some() { UIA_ListItemControlTypeId } else { UIA_ButtonControlTypeId },
        What::Text { .. } => UIA_TextControlTypeId,
        What::Picture(_) => UIA_ImageControlTypeId,
        _ => UIA_ListControlTypeId,
    };
    (kind, "")
}

/// The how many-th it is of its list, and all of them.
fn set(ui: &Ui, i: usize) -> Option<(usize, Vec<usize>)> {
    // the items between it and its list are not heard of
    let all = ui.up(i).skip(1).map(|a| ui.members(a)).find(|m| m.contains(&i))?;
    Some((all.iter().position(|m| *m == i)? + 1, all))
}

fn value(ui: &Ui, i: usize) -> String {
    let item = &ui.items[i];
    match &item.what {
        What::Select { all, at } => all.get(*at).cloned().unwrap_or_default(),
        What::Field { secret: false, text, .. } => ui.edit.as_ref().filter(|_| ui.focus == Some(item.id)).map_or(text.clone(), |e| e.string()),
        What::Switch(on) => on.to_string(),
        What::Slider(v) => v.to_string(),
        _ => String::new(),
    }
}

/// What has the keyboard. In a choice that is the chosen word.
fn focus(ui: &Ui) -> Option<Part> {
    let item = &ui.items[ui.focus_at().filter(|_| ui.front)?];
    Some((item.id, match &item.what { What::Choice { all, at } if *at < all.len() => at + 1, _ => 0 }))
}

/// This way of using something counts for it.
fn can(ui: &Ui, i: usize, part: usize, how: UIA_PATTERN_ID) -> bool {
    let item = &ui.items[i];
    if part > 0 {
        return how == UIA_SelectionItemPatternId;
    }
    match how {
        UIA_InvokePatternId => item.press && !item.control(),
        UIA_TogglePatternId => matches!(item.what, What::Switch(_)),
        UIA_RangeValuePatternId => matches!(item.what, What::Slider(_) | What::Bar(Some(_)) | What::Ring(Some(_))),
        UIA_ValuePatternId => matches!(item.what, What::Field { .. } | What::Select { .. }),
        UIA_ExpandCollapsePatternId => matches!(item.what, What::Select { .. }),
        // "not chosen" is only worth a word where something can be chosen
        UIA_SelectionItemPatternId => item.press && set(ui, i).is_some_and(|(_, all)| all.iter().any(|m| ui.items[*m].on)),
        UIA_ScrollItemPatternId => ui.up(i).skip(1).any(|a| ui.items[a].what == What::Scroll),
        UIA_ScrollPatternId => item.what == What::Scroll && ui.room(i) >= 1.0,
        _ => false,
    }
}

// --- the window tells ---

pub(crate) struct Reader {
    shell: Weak<Shell>,
    /// A reader has asked for this window.
    asked: Cell<bool>,
    wishes: RefCell<Vec<Wish>>,
    /// What had the keyboard, what it showed and which things there were when a reader was told last.
    told: RefCell<(Option<Part>, String, u64)>,
}

impl Reader {
    pub fn new(shell: Weak<Shell>) -> Reader {
        Reader { shell, asked: Cell::default(), wishes: RefCell::default(), told: RefCell::default() }
    }

    fn listens(&self) -> bool {
        self.asked.get() && unsafe { UiaClientsAreListening().as_bool() }
    }

    fn root(&self) -> IRawElementProviderSimple {
        Root { shell: self.shell.clone() }.into()
    }

    pub fn ask(&self, window: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if l.0 as i32 != UiaRootObjectId {
            return None;
        }
        self.asked.set(true);
        Some(unsafe { UiaReturnRawElementProvider(window, w, l, &self.root()) })
    }

    pub fn wishes(&self) -> Vec<Wish> {
        self.wishes.take()
    }

    /// Says something that happened, without moving the keyboard.
    pub fn say(&self, text: &str) {
        if self.listens() {
            let _ = unsafe { UiaRaiseNotificationEvent(&self.root(), NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, &BSTR::from(text), &BSTR::from("drift")) };
        }
    }

    /// Tells a reader what is different now. While it is told, it may ask questions, so nothing of the window is held then.
    pub fn look(&self, ui: &RefCell<Ui>) {
        if !self.listens() {
            return;
        }
        let (new, change) = {
            let ui = ui.borrow();
            let shape = ui.items.iter().fold(ui.base() as u64, |h, i| mix(h, i.id));
            let at = ui.focus_at();
            let change = at.map(|i| match &ui.items[i].what {
                What::Switch(on) => (UIA_ToggleToggleStatePropertyId, VARIANT::from(*on as i32)),
                What::Slider(v) => (UIA_RangeValueValuePropertyId, VARIANT::from(*v as f64 * 100.0)),
                _ => (UIA_ValueValuePropertyId, VARIANT::from(value(&ui, i).as_str())),
            });
            ((focus(&ui), at.map_or(String::new(), |i| value(&ui, i)), shape), change)
        };
        let old = self.told.replace(new.clone());
        unsafe {
            if new.2 != old.2 {
                let _ = UiaRaiseStructureChangedEvent(&self.root(), StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0);
            }
            let Some(at) = new.0 else { return };
            let here: IRawElementProviderSimple = Thing { shell: self.shell.clone(), id: at.0, part: at.1 }.into();
            if new.0 != old.0 {
                let _ = UiaRaiseAutomationEvent(&here, UIA_AutomationFocusChangedEventId);
            } else if let Some((what, now)) = change.filter(|_| new.1 != old.1) {
                let _ = UiaRaiseAutomationPropertyChangedEvent(&here, what, &VARIANT::default(), &now);
            }
        }
    }

    /// The window is going away.
    pub fn gone(&self, window: HWND) {
        if self.asked.get() {
            unsafe { UiaReturnRawElementProvider(window, WPARAM(0), LPARAM(0), None) };
        }
    }
}

// --- the window is asked ---

/// The window for a reader. Windows adds its frame and its place among the other windows.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, Agile = false)]
struct Root {
    shell: Weak<Shell>,
}

/// One thing in the window.
#[implement(
    IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IToggleProvider, IRangeValueProvider, IValueProvider, IExpandCollapseProvider,
    ISelectionItemProvider, IScrollItemProvider, IScrollProvider, Agile = false
)]
struct Thing {
    shell: Weak<Shell>,
    id: u64,
    part: usize,
}

/// Looks at the window as it is now. Err: it is gone, or busy.
fn with<T>(shell: &Weak<Shell>, f: impl FnOnce(&Ui, HWND) -> Result<T>) -> Result<T> {
    let shell = shell.upgrade().ok_or_else(gone)?;
    let ui = shell.ui.try_borrow().map_err(|_| gone())?;
    f(&ui, shell.window.get())
}

fn on_screen(window: HWND, r: Rect) -> UiaRect {
    let mut p = POINT::default();
    let _ = unsafe { ClientToScreen(window, &mut p) };
    UiaRect { left: p.x as f64 + r.x as f64, top: p.y as f64 + r.y as f64, width: r.w.max(0.0) as f64, height: r.h.max(0.0) as f64 }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(HOW)
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(Error::empty())
    }
    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(VARIANT::default()) // Windows knows the title
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        with(&self.shell, |_, window| unsafe { UiaHostProviderFromHwnd(window) })
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let all = with(&self.shell, |ui, _| Ok(below(ui, None)))?;
        let found = match to { NavigateDirection_FirstChild => all.first(), NavigateDirection_LastChild => all.last(), _ => None };
        found.map(|(id, part)| Thing { shell: self.shell.clone(), id: *id, part: *part }.into()).ok_or(Error::empty())
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Err(Error::empty())
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        with(&self.shell, |ui, window| Ok(on_screen(window, ui.whole())))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(Error::empty())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let found = with(&self.shell, |ui, window| {
            let mut p = POINT { x: x as i32, y: y as i32 };
            let _ = unsafe { ScreenToClient(window, &mut p) };
            let p = (p.x as f32, p.y as f32);
            Ok(ui.hit(p).and_then(|i| if heard(ui, i) { Some(i) } else { around(ui, i) }).map(|i| {
                let r = ui.shown(i);
                let part = match &ui.items[i].what { What::Choice { all, .. } if !all.is_empty() => (((p.0 - r.x) / r.w * all.len() as f32) as usize).min(all.len() - 1) + 1, _ => 0 };
                (ui.items[i].id, part)
            }))
        })?;
        Ok(found.map_or_else(|| self.to_interface(), |(id, part)| Thing { shell: self.shell.clone(), id, part }.into()))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let (id, part) = with(&self.shell, |ui, _| focus(ui).ok_or(Error::empty()))?;
        Ok(Thing { shell: self.shell.clone(), id, part }.into())
    }
}

impl Thing {
    fn with<T>(&self, f: impl FnOnce(&Ui, usize) -> Result<T>) -> Result<T> {
        with(&self.shell, |ui, _| f(ui, ui.place_of(self.id).ok_or_else(gone)?))
    }

    /// Does it a moment later, when the window is not busy.
    fn later(&self, f: impl FnOnce(&mut Ui, usize) + 'static) -> Result<()> {
        self.with(|ui, i| if ui.items[i].disabled { Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32))) } else { Ok(()) })?;
        let (shell, id) = (self.shell.upgrade().ok_or_else(gone)?, self.id);
        shell.reader.wishes.borrow_mut().push(Box::new(move |ui| if let Some(i) = ui.place_of(id) { f(ui, i) }));
        unsafe { PostMessageW(Some(shell.window.get()), READER, WPARAM(0), LPARAM(0)) }
    }
}

impl IRawElementProviderSimple_Impl for Thing_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(HOW)
    }
    fn GetPatternProvider(&self, how: UIA_PATTERN_ID) -> Result<IUnknown> {
        if self.with(|ui, i| Ok(can(ui, i, self.part, how)))? { Ok(self.to_interface()) } else { Err(Error::empty()) }
    }
    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.with(|ui, i| {
            let item = &ui.items[i];
            let here = focus(ui) == Some((self.id, self.part));
            if let (What::Choice { all, .. }, 1..) = (&item.what, self.part) {
                return Ok(match what {
                    UIA_NamePropertyId => all.get(self.part - 1).map_or("", |t| t.as_str()).into(),
                    UIA_ControlTypePropertyId => UIA_RadioButtonControlTypeId.0.into(),
                    UIA_IsEnabledPropertyId | UIA_IsKeyboardFocusablePropertyId => (!item.disabled).into(),
                    UIA_HasKeyboardFocusPropertyId => here.into(),
                    UIA_PositionInSetPropertyId => (self.part as i32).into(),
                    UIA_SizeOfSetPropertyId => (all.len() as i32).into(),
                    _ => VARIANT::default(),
                });
            }
            let r = ui.visible(i);
            Ok(match what {
                UIA_NamePropertyId => name(ui, i).as_str().into(),
                UIA_ControlTypePropertyId => role(ui, i).0 .0.into(),
                UIA_LocalizedControlTypePropertyId if !role(ui, i).1.is_empty() => role(ui, i).1.into(),
                UIA_AutomationIdPropertyId if !item.key.is_empty() => item.key.as_str().into(),
                UIA_HelpTextPropertyId if !item.tip.is_empty() && item.tip != name(ui, i) => item.tip.as_str().into(),
                UIA_IsEnabledPropertyId => (!item.disabled).into(),
                UIA_IsKeyboardFocusablePropertyId => item.active().into(),
                UIA_HasKeyboardFocusPropertyId => here.into(),
                UIA_IsPasswordPropertyId => matches!(item.what, What::Field { secret: true, .. }).into(),
                UIA_IsOffscreenPropertyId => (r.w <= 0.0 || r.h <= 0.0).into(),
                UIA_IsDialogPropertyId => (role(ui, i).1 == "dialog").into(),
                UIA_LiveSettingPropertyId if role(ui, i).1 == "message" => Polite.0.into(),
                UIA_HeadingLevelPropertyId => match item.what { What::Text { style: Style::Large, .. } => HeadingLevel1.0.into(), What::Text { style: Style::Title, .. } => HeadingLevel2.0.into(), _ => VARIANT::default() },
                UIA_PositionInSetPropertyId => set(ui, i).map_or(VARIANT::default(), |s| (s.0 as i32).into()),
                UIA_SizeOfSetPropertyId => set(ui, i).map_or(VARIANT::default(), |s| (s.1.len() as i32).into()),
                _ => VARIANT::default(),
            })
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for Thing_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let found = self.with(|ui, i| {
            let up = if self.part > 0 { Some(i) } else { around(ui, i) };
            if to == NavigateDirection_Parent {
                return Ok(Some(up.map(|a| (ui.items[a].id, 0))));
            }
            let all = match to {
                NavigateDirection_FirstChild | NavigateDirection_LastChild if self.part > 0 => vec![],
                NavigateDirection_FirstChild | NavigateDirection_LastChild => below(ui, Some(i)),
                _ => below(ui, up),
            };
            let here = all.iter().position(|p| *p == (self.id, self.part));
            Ok(match to {
                NavigateDirection_FirstChild => all.first(),
                NavigateDirection_LastChild => all.last(),
                NavigateDirection_NextSibling => here.and_then(|n| all.get(n + 1)),
                _ => here.and_then(|n| all.get(n.checked_sub(1)?)),
            }.map(|p| Some(*p)))
        })?;
        match found {
            Some(Some((id, part))) => Ok(Thing { shell: self.shell.clone(), id, part }.into()),
            Some(None) => Ok(Root { shell: self.shell.clone() }.into()),
            None => Err(Error::empty()),
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let parts = [UiaAppendRuntimeId as i32, self.id as i32, (self.id >> 32) as i32, self.part as i32];
        unsafe {
            let list = SafeArrayCreateVector(VT_I4, 0, parts.len() as u32);
            if list.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            for (n, part) in parts.iter().enumerate() {
                SafeArrayPutElement(list, &(n as i32), part as *const i32 as _)?;
            }
            Ok(list)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        with(&self.shell, |ui, window| {
            let i = ui.place_of(self.id).ok_or_else(gone)?;
            let mut r = ui.visible(i);
            if let (What::Choice { all, .. }, 1..) = (&ui.items[i].what, self.part) {
                r.w /= all.len().max(1) as f32;
                r.x += r.w * (self.part - 1) as f32;
            }
            Ok(on_screen(window, r))
        })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(Error::empty())
    }
    fn SetFocus(&self) -> Result<()> {
        self.later(|ui, i| if ui.items[i].active() {
            ui.set_focus(Some(ui.items[i].id), true);
            ui.reveal(i);
        })
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root { shell: self.shell.clone() }.into())
    }
}

impl IInvokeProvider_Impl for Thing_Impl {
    fn Invoke(&self) -> Result<()> {
        self.later(|ui, i| ui.act(i))
    }
}

impl IToggleProvider_Impl for Thing_Impl {
    fn Toggle(&self) -> Result<()> {
        self.later(|ui, i| ui.act(i))
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        self.with(|ui, i| Ok(if ui.items[i].what == What::Switch(true) { ToggleState_On } else { ToggleState_Off }))
    }
}

impl IRangeValueProvider_Impl for Thing_Impl {
    fn SetValue(&self, to: f64) -> Result<()> {
        let to = (to / 100.0) as f32;
        self.later(move |ui, i| if matches!(ui.items[i].what, What::Slider(_)) && to.is_finite() {
            ui.says.push(Say::Part(i, to.clamp(0.0, 1.0)));
        })
    }
    fn Value(&self) -> Result<f64> {
        self.with(|ui, i| match ui.items[i].what { What::Slider(v) | What::Bar(Some(v)) | What::Ring(Some(v)) => Ok((v as f64 * 100.0).round()), _ => Err(gone()) })
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        self.with(|ui, i| Ok((!matches!(ui.items[i].what, What::Slider(_)) || ui.items[i].disabled).into()))
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(5.0)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(5.0)
    }
}

impl IValueProvider_Impl for Thing_Impl {
    fn SetValue(&self, to: &PCWSTR) -> Result<()> {
        let to = if to.is_null() { String::new() } else { String::from_utf16_lossy(unsafe { to.as_wide() }) };
        self.later(move |ui, i| if matches!(ui.items[i].what, What::Field { .. }) {
            ui.set_focus(Some(ui.items[i].id), ui.seen);
            ui.key(VK_A, true, false, false, false);
            ui.typed(&to, false);
        })
    }
    fn Value(&self) -> Result<BSTR> {
        self.with(|ui, i| match ui.items[i].what { What::Field { secret: true, .. } => Err(E_ACCESSDENIED.into()), _ => Ok(value(ui, i).into()) })
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        self.with(|ui, i| Ok((!matches!(ui.items[i].what, What::Field { .. }) || ui.items[i].disabled).into()))
    }
}

impl IExpandCollapseProvider_Impl for Thing_Impl {
    fn Expand(&self) -> Result<()> {
        self.later(|ui, i| if ui.opened() != Some(ui.items[i].id) { ui.act(i) })
    }
    fn Collapse(&self) -> Result<()> {
        self.later(|ui, i| if ui.opened() == Some(ui.items[i].id) { let _ = ui.key(VK_ESCAPE, false, false, false, false); })
    }
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        self.with(|ui, _| Ok(if ui.opened() == Some(self.id) { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed }))
    }
}

impl ISelectionItemProvider_Impl for Thing_Impl {
    fn Select(&self) -> Result<()> {
        let part = self.part;
        self.later(move |ui, i| if part > 0 { ui.says.push(Say::Which(i, part - 1)) } else { ui.act(i) })
    }
    fn AddToSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }
    fn IsSelected(&self) -> Result<BOOL> {
        self.with(|ui, i| Ok(match &ui.items[i].what { What::Choice { at, .. } => *at + 1 == self.part, _ => ui.items[i].on }.into()))
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Err(Error::empty())
    }
}

impl IScrollItemProvider_Impl for Thing_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        self.later(|ui, i| ui.reveal(i))
    }
}

impl IScrollProvider_Impl for Thing_Impl {
    fn Scroll(&self, _: ScrollAmount, by: ScrollAmount) -> Result<()> {
        let part = match by { ScrollAmount_LargeIncrement => 0.9, ScrollAmount_LargeDecrement => -0.9, ScrollAmount_SmallIncrement => 0.1, ScrollAmount_SmallDecrement => -0.1, _ => return Ok(()) };
        self.later(move |ui, i| { let _ = ui.scroll_by(i, ui.items[i].rect.h * part, 0.0); })
    }
    fn SetScrollPercent(&self, _: f64, to: f64) -> Result<()> {
        self.later(move |ui, i| if (0.0..=100.0).contains(&to) {
            let by = ui.room(i) * to as f32 / 100.0 - ui.scroll(ui.items[i].id);
            ui.scroll_by(i, by, 0.0);
        })
    }
    fn HorizontalScrollPercent(&self) -> Result<f64> {
        Ok(UIA_ScrollPatternNoScroll)
    }
    fn VerticalScrollPercent(&self) -> Result<f64> {
        self.with(|ui, i| Ok(ui.scroll(self.id) as f64 / ui.room(i).max(1.0) as f64 * 100.0))
    }
    fn HorizontalViewSize(&self) -> Result<f64> {
        Ok(100.0)
    }
    fn VerticalViewSize(&self) -> Result<f64> {
        self.with(|ui, i| { let h = ui.items[i].rect.h as f64; Ok(h / (h + ui.room(i) as f64).max(1.0) * 100.0) })
    }
    fn HorizontallyScrollable(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn VerticallyScrollable(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}
