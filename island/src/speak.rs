//! What a screen reader finds: what the island says at this moment, and its buttons with their names.
use crate::{face::Act, window::Tell};
use std::{ptr::null_mut, sync::Mutex};
use windows::{
    core::{implement, Error, IUnknown, Result},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayCreateVector, SafeArrayPutElement},
            Variant::{VARIANT, VT_I4},
        },
        UI::Accessibility::*,
    },
};

/// Left, top, width and height on the screen.
type Area = [i32; 4];

/// A copy of what shows, because a screen reader asks on a thread of its own.
pub struct Said {
    pub tell: Tell,
    pub window: isize,
    pub says: String,
    pub area: Area,
    pub buttons: Vec<(String, Area, Act)>,
}

/// None while nothing shows.
pub static SAID: Mutex<Option<Said>> = Mutex::new(None);

fn said<T>(ask: impl FnOnce(&Said) -> Option<T>) -> Option<T> {
    SAID.lock().ok()?.as_ref().and_then(ask)
}

/// The answer when Windows asks the window for its content.
pub fn answer(window: HWND, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe { UiaReturnRawElementProvider(window, a, b, &IRawElementProviderSimple::from(Island)) }
}

/// The window goes, and with it everything that a screen reader still holds.
pub fn over(window: HWND) {
    unsafe { UiaReturnRawElementProvider(window, WPARAM(0), LPARAM(0), None) };
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Island;

/// One of the buttons, by its place in the list.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider)]
struct Button(usize);

/// In COM this is "there is none", and no failure.
fn none<T>() -> Result<T> {
    Err(Error::empty())
}

fn button(i: usize) -> Result<IRawElementProviderFragment> {
    match said(|s| s.buttons.get(i).map(|_| ())) {
        Some(()) => Ok(Button(i).into()),
        None => none(),
    }
}

fn rect(area: Option<Area>) -> UiaRect {
    let [left, top, width, height] = area.unwrap_or_default().map(f64::from);
    UiaRect { left, top, width, height }
}

fn property(what: UIA_PROPERTY_ID, kind: UIA_CONTROLTYPE_ID, name: impl FnOnce() -> Option<String>) -> VARIANT {
    match what {
        UIA_NamePropertyId => name().map_or(VARIANT::default(), |n| VARIANT::from(n.as_str())),
        UIA_ControlTypePropertyId => VARIANT::from(kind.0),
        UIA_IsKeyboardFocusablePropertyId => VARIANT::from(false),
        _ => VARIANT::default(),
    }
}

impl IRawElementProviderSimple_Impl for Island_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(property(what, UIA_PaneControlTypeId, || said(|s| Some(s.says.clone()))))
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        said(|s| unsafe { UiaHostProviderFromHwnd(HWND(s.window as _)) }.ok()).map_or_else(none, Ok)
    }
}

impl IRawElementProviderFragment_Impl for Island_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        match to {
            NavigateDirection_FirstChild => button(0),
            NavigateDirection_LastChild => button(said(|s| Some(s.buttons.len())).unwrap_or(0).wrapping_sub(1)),
            _ => none(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut()) // the window has one
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(rect(said(|s| Some(s.area))))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(()) // it never takes the keyboard
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Island.into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Island_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let on = |[left, top, w, h]: Area| x >= left as f64 && x < (left + w) as f64 && y >= top as f64 && y < (top + h) as f64;
        match said(|s| s.buttons.iter().position(|(_, area, _)| on(*area))) {
            Some(i) => button(i),
            None => Ok(Island.into()),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        none()
    }
}

impl IRawElementProviderSimple_Impl for Button_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> Result<IUnknown> {
        if what == UIA_InvokePatternId { Ok(IInvokeProvider::from(Button(self.0)).into()) } else { none() }
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(property(what, UIA_ButtonControlTypeId, || said(|s| Some(s.buttons.get(self.0)?.0.clone()))))
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Button_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        match to {
            NavigateDirection_Parent => Ok(Island.into()),
            NavigateDirection_NextSibling => button(self.0 + 1),
            NavigateDirection_PreviousSibling => button(self.0.wrapping_sub(1)),
            _ => none(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        unsafe {
            let id = SafeArrayCreateVector(VT_I4, 0, 2);
            for (i, n) in [UiaAppendRuntimeId as i32, self.0 as i32].into_iter().enumerate() {
                SafeArrayPutElement(id, &(i as i32), &raw const n as _)?;
            }
            Ok(id)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(rect(said(|s| Some(s.buttons.get(self.0)?.1))))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Island.into())
    }
}

impl IInvokeProvider_Impl for Button_Impl {
    fn Invoke(&self) -> Result<()> {
        let done = said(|s| {
            let act = s.buttons.get(self.0)?.2;
            Some(s.tell.tell(move |core| core.act(act)))
        });
        if done == Some(true) { Ok(()) } else { Err(Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))) }
    }
}
