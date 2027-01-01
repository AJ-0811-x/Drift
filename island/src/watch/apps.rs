//! The names of apps, and which ones run.
use windows::{
    core::{HSTRING, PCWSTR, PWSTR},
    ApplicationModel::AppInfo,
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WIN32_ERROR},
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::{
            ProcessStatus::EnumProcesses,
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    },
};

// Two functions, for which the big package would need one more feature, and then everybody has to compile it again.
windows::core::link!("kernel32.dll" "system" fn GetPackageFamilyName(process: HANDLE, length: *mut u32, name: PWSTR) -> WIN32_ERROR);
windows::core::link!("kernel32.dll" "system" fn GetApplicationUserModelId(process: HANDLE, length: *mut u32, id: PWSTR) -> WIN32_ERROR);

/// What a program calls itself: "Google Chrome" for chrome.exe.
pub fn program_name(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    let said = || unsafe {
        let mut data = vec![0u8; GetFileVersionInfoSizeW(&file, None) as usize];
        GetFileVersionInfoW(&file, None, data.len() as u32, data.as_mut_ptr() as _).ok()?;
        let ask = |what: &str| {
            let (mut at, mut n) = (std::ptr::null_mut(), 0);
            VerQueryValueW(data.as_ptr() as _, &HSTRING::from(what), &mut at, &mut n).as_bool().then(|| std::slice::from_raw_parts(at as *const u16, n as usize))
        };
        let language = ask(r"\VarFileInfo\Translation").filter(|l| l.len() >= 2)?;
        let name = ask(&format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", language[0], language[1]))?;
        let name = String::from_utf16_lossy(name).trim_matches(['\0', ' ']).to_owned();
        (!name.is_empty() && name.len() < 60).then_some(name)
    };
    said().or_else(|| Some(std::path::Path::new(path).file_stem()?.to_string_lossy().into_owned()))
}

/// The name of an app by its id: one from the Store, or the file name of a program.
pub fn name(id: &str) -> Option<String> {
    let store = || AppInfo::GetFromAppUserModelId(&HSTRING::from(id)).ok()?.DisplayInfo().ok()?.DisplayName().ok();
    match store().map(|n| n.to_string_lossy()).filter(|n| !n.is_empty()) {
        Some(name) => Some(name),
        None => {
            let file = id.rsplit(['\\', '/', '!']).next()?;
            let file = file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(file);
            let mut letters = file.chars();
            Some(letters.next()?.to_uppercase().chain(letters).collect())
        }
    }
}

/// A program that runs: its file, and for an app from the Store its package and its id.
pub struct Program {
    pub file: String,
    pub family: String,
    id: String,
}

impl Program {
    pub fn of(process: u32) -> Option<Program> {
        unsafe {
            let p: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let (mut path, mut n) = ([0u16; 1024], 1024);
            let fine = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n);
            let ask = |what: &dyn Fn(&mut u32, PWSTR) -> WIN32_ERROR| {
                let (mut text, mut n) = ([0u16; 256], 256);
                let done = what(&mut n, PWSTR(text.as_mut_ptr()));
                if done == ERROR_SUCCESS { String::from_utf16_lossy(&text[..n.max(1) as usize - 1]) } else { String::new() }
            };
            let family = ask(&|n, text| GetPackageFamilyName(p, n, text));
            let id = if family.is_empty() { String::new() } else { ask(&|n, text| GetApplicationUserModelId(p, n, text)) };
            let _ = CloseHandle(p);
            fine.ok().map(|_| Program { file: String::from_utf16_lossy(&path[..n as usize]), family, id })
        }
    }

    /// Whether this id of what plays belongs to it: "Chrome", "Chrome.UserData.Profile1", "Spotify.exe", or that of an app from the Store.
    pub fn plays(&self, id: &str) -> bool {
        let id = id.to_lowercase();
        let file = std::path::Path::new(&self.file).file_stem().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
        let store = !self.family.is_empty() && id.split('!').next() == Some(&self.family.to_lowercase());
        store || !file.is_empty() && id.rsplit(['\\', '/']).next().and_then(|i| i.strip_prefix(&file)).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }

    /// The first one that runs and is the right one.
    pub fn find(right: impl Fn(&Program) -> bool) -> Option<Program> {
        let (mut all, mut bytes) = (vec![0u32; 2048], 0);
        unsafe { EnumProcesses(all.as_mut_ptr(), 8192, &mut bytes).ok()? };
        all.truncate(bytes as usize / 4);
        all.into_iter().filter_map(Program::of).find(right)
    }
}

pub fn name_of(p: &Program) -> Option<String> {
    if p.id.is_empty() { program_name(&p.file) } else { name(&p.id) }
}

/// A text that ends with a zero, as Windows gives it.
pub fn text(p: PWSTR) -> String {
    if p.is_null() { String::new() } else { unsafe { PCWSTR(p.0).to_string() }.unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_plays_is_found_by_the_id_of_its_app() {
        let p = |file: &str, family: &str| Program { file: file.into(), family: family.into(), id: String::new() };
        let chrome = p(r"C:\Program Files\Google\Chrome\Application\chrome.exe", "");
        assert!(chrome.plays("Chrome") && chrome.plays("Chrome.UserData.Profile1") && !chrome.plays("ChromeRemote") && !chrome.plays("MSEdge"));
        assert!(p(r"C:\x\Spotify.exe", "").plays("Spotify.exe"));
        assert!(p(r"C:\x\a.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0").plays("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
    }
}
