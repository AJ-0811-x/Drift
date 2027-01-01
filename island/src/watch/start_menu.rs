//! The programs of the Start menu, with the same ids that Windows gives the senders of notifications.
use crate::draw::Picture;
use windows::{
    core::{w, Result, GUID, HSTRING, PWSTR},
    Win32::{
        Foundation::{E_FAIL, HWND, PROPERTYKEY, SIZE},
        Graphics::{
            Gdi::{DeleteObject, HPALETTE},
            Imaging::{CLSID_WICImagingFactory, IWICImagingFactory, WICBitmapUsePremultipliedAlpha},
        },
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::Shell::{PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow}, BHID_EnumItems, IEnumShellItems, IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY},
    },
};

fn text(p: PWSTR) -> String {
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        text
    }
}

/// Id and name of each.
pub fn programs() -> Result<Vec<(String, String)>> {
    let mut all = vec![];
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut item = [None];
            let _ = items.Next(&mut item, None);
            let [Some(item)] = item else { break };
            if let (Ok(id), Ok(name)) = (item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING), item.GetDisplayName(SIGDN_NORMALDISPLAY)) {
                all.push((text(id), text(name)));
            }
        }
    }
    Ok(all)
}

/// The id that a window gives itself. Empty for most.
pub fn window_id(window: isize) -> String {
    let key = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };
    unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(HWND(window as _)).and_then(|s| s.GetValue(&key)) }.map_or(String::new(), |v| v.to_string())
}

/// 48 pixels wide: old programs have nothing larger.
pub fn icon(id: &str) -> Result<Picture> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{id}")), None)?;
        let bitmap = item.GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY)?;
        let read = || {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory as *const GUID, None, CLSCTX_INPROC_SERVER)?;
            let from = wic.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
            let (mut w, mut h) = (0, 0);
            from.GetSize(&mut w, &mut h)?;
            let mut bytes = vec![0; (w * h * 4) as usize];
            from.CopyPixels(std::ptr::null(), w * 4, &mut bytes)?;
            Ok(Picture { w: w as i32, h: h as i32, px: bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() })
        };
        let picture = read();
        let _ = DeleteObject(bitmap.into());
        picture.and_then(|p: Picture| if p.px.iter().any(|c| c >> 24 != 0) { Ok(p) } else { Err(E_FAIL.into()) })
    }
}
