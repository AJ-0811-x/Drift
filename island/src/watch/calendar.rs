//! The calendars that the person adds. A link to one is a secret: it is in Windows' password store and nowhere else.
use crate::{ical, now::Meeting, window::Tell};
use std::{
    collections::{hash_map::DefaultHasher, HashMap},
    ffi::c_void,
    hash::{BuildHasher, BuildHasherDefault},
    ptr::{null, null_mut},
    slice::from_raw_parts,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Result, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, E_FAIL, FILETIME, SYSTEMTIME},
        Networking::WinHttp::*,
        Security::Credentials::*,
        System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime},
    },
};

const AGAIN: Duration = Duration::from_secs(600);
/// After a failure. A laptop that has just woken up has no connection yet.
const SOON: Duration = Duration::from_secs(60);
/// Without a calendar there is nothing to read, so it waits until somebody adds one.
const NEVER: Duration = Duration::from_secs(86_400);
/// A calendar has to come within this time, and may be so large.
const PATIENCE: Duration = Duration::from_secs(60);
const MOST: usize = 5_000_000;
/// So much of the future is remembered, for the time without a connection.
const AHEAD: u64 = 86_400_000;

type Tells = Box<dyn Fn(Option<Vec<Meeting>>) + Send>;

/// What stands before the name of the calendar in the password store.
fn before() -> &'static str {
    if drift_common::test_dir().is_some() { "Drift Taskbar test calendar: " } else { "Drift Taskbar calendar: " }
}

/// Goes up when the list of calendars may have changed, or when nobody wants them any more. So a thread that waits hears of it at once.
static CHANGED: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());

pub fn changed() {
    *CHANGED.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    CHANGED.1.notify_all();
}

/// Name and link of every calendar, by name.
fn saved() -> Vec<(String, String)> {
    let (mut n, mut all) = (0, null_mut());
    unsafe {
        if CredEnumerateW(&HSTRING::from(format!("{}*", before())), None, &mut n, &mut all).is_err() {
            return vec![]; // there is none
        }
        let mut list: Vec<_> = from_raw_parts(all, n as usize).iter().filter_map(|c| {
            let c = c.as_ref().filter(|c| c.CredentialBlobSize > 0)?;
            let link = from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
            Some((c.TargetName.to_string().ok()?.strip_prefix(before())?.to_owned(), String::from_utf8(link).ok()?))
        }).collect();
        CredFree(all as _);
        list.sort();
        list
    }
}

/// The calendars of this person: names only, never the links.
pub fn calendars() -> Vec<String> {
    saved().into_iter().map(|(name, _)| name).collect()
}

/// Reads it once before it is saved, so a wrong link is known at once. That can take some seconds.
pub fn add_calendar(name: &str, link: &str) -> std::result::Result<(), String> {
    let (name, link) = (name.trim(), link.trim());
    if name.is_empty() || name.chars().count() > 60 || name.contains(char::is_control) {
        return Err("Give the calendar a name with up to 60 letters.".into());
    }
    if address(link).is_none() {
        return Err("This is not a calendar link. It has to start with https:// or webcal://.".into());
    }
    if calendars().iter().any(|n| n == name) {
        return Err("You already have a calendar with this name. Choose another name.".into());
    }
    let body = fetch(link).map_err(|e| {
        if e.code() == ERROR_CANCELLED.to_hresult() { "This calendar is larger than 5 MB, so it cannot be shown." } else { "The calendar could not be read. Check the link and your internet connection." }
    })?;
    if !body.windows(15).take(100).any(|w| w.eq_ignore_ascii_case(b"BEGIN:VCALENDAR")) {
        return Err("There is no calendar behind this link. Copy the secret address in iCal format from the settings of your calendar.".into());
    }
    save(name, link).map_err(|e| format!("Windows could not save the calendar: {}", e.message()))?;
    changed();
    Ok(())
}

fn save(name: &str, link: &str) -> Result<()> {
    let (mut target, mut secret): (Vec<u16>, Vec<u8>) = (format!("{}{name}\0", before()).encode_utf16().collect(), link.into());
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlob: secret.as_mut_ptr(),
        CredentialBlobSize: secret.len() as u32,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&entry, 0) }
}

pub fn remove_calendar(name: &str) -> std::result::Result<(), String> {
    let done = unsafe { CredDeleteW(&HSTRING::from(format!("{}{name}", before())), CRED_TYPE_GENERIC, None) };
    changed();
    done.map_err(|e| format!("Windows could not remove the calendar: {}", e.message()))
}

/// Server, port and path of a link. Only https, which is also what a webcal link means.
fn address(link: &str) -> Option<(&str, u16, &str)> {
    let rest = ["https://", "webcal://"].iter().find_map(|kind| {
        let (start, rest) = link.split_at_checked(kind.len())?;
        start.eq_ignore_ascii_case(kind).then_some(rest)
    })?;
    let (server, path) = rest.split_at(rest.find('/')?);
    let (server, port) = server.split_once(':').map_or(Some((server, 443)), |(s, p)| Some((s, p.parse().ok()?)))?;
    let plain = !server.is_empty() && server.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    (plain && link.len() < 2000 && path.bytes().all(|b| b.is_ascii_graphic())).then_some((server, port, path))
}

/// Closes itself.
struct Web(*mut c_void);

impl Web {
    fn new(handle: *mut c_void) -> Result<Web> {
        if handle.is_null() { Err(Error::from_thread()) } else { Ok(Web(handle)) }
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Reads one calendar, only from the address that the person gave. Nothing about the person is sent.
fn fetch(link: &str) -> Result<Vec<u8>> {
    get(w!("calendar/1.0"), link)
}

/// `who` is the name of the program that asks.
pub(super) fn get(who: PCWSTR, link: &str) -> Result<Vec<u8>> {
    let (server, port, path) = address(link).ok_or(Error::from_hresult(E_FAIL))?;
    let began = Instant::now();
    unsafe {
        let session = Web::new(WinHttpOpen(who, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000)?;
        let server = Web::new(WinHttpConnect(session.0, &HSTRING::from(server), port, 0))?;
        let ask = Web::new(WinHttpOpenRequest(server.0, w!("GET"), &HSTRING::from(path), None, None, null(), WINHTTP_FLAG_SECURE))?;
        let never = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(Some(ask.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&never.to_ne_bytes()))?;
        WinHttpSetOption(Some(ask.0), WINHTTP_OPTION_DECOMPRESSION, Some(&(WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_ne_bytes()))?;
        WinHttpSendRequest(ask.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(ask.0, null_mut())?;
        let (mut status, mut size) = (0u32, 4);
        WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&raw mut status as _), &mut size, null_mut())?;
        if status != 200 {
            return Err(E_FAIL.into());
        }
        let (mut body, mut part) = (vec![], vec![0u8; 32 * 1024]);
        loop {
            let mut n = 0;
            WinHttpReadData(ask.0, part.as_mut_ptr() as _, part.len() as u32, &mut n)?;
            match n as usize {
                0 => return Ok(body),
                n if body.len() + n > MOST => return Err(ERROR_CANCELLED.to_hresult().into()),
                _ if began.elapsed() > PATIENCE => return Err(E_FAIL.into()),
                n => body.extend(&part[..n]),
            }
        }
    }
}

/// A time that a clock here shows, as the time of the world. Both in seconds since 1970.
fn here(at: i64) -> i64 {
    const SINCE_1601: i64 = 11_644_473_600;
    let ticks = (at.clamp(0, 1 << 36) + SINCE_1601) as u64 * 10_000_000;
    let (mut time, mut local, mut world) = (FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, SYSTEMTIME::default(), SYSTEMTIME::default());
    let done = unsafe { FileTimeToSystemTime(&time, &mut local).and_then(|_| TzSpecificLocalTimeToSystemTime(None, &local, &mut world)).and_then(|_| SystemTimeToFileTime(&world, &mut time)) };
    done.map_or(at, |_| (((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 10_000_000) as i64 - SINCE_1601)
}

/// Reads all of them from time to time, on a thread of its own, until it is dropped.
pub struct Calendar(Arc<AtomicBool>);

impl Calendar {
    pub fn new(tell: Tell) -> Calendar {
        Calendar::telling(Box::new(move |all| {
            _ = tell.tell(move |core| {
                let soon = drift_common::now() + AHEAD;
                core.now.meetings = all.iter().flatten().filter(|m| m.start < soon).cloned().collect();
                core.calendar = all;
            })
        }))
    }

    /// Tells the meetings of today and tomorrow. None: no calendar could be read.
    pub fn telling(tell: Tells) -> Calendar {
        Calendar::start(tell, fetch)
    }

    fn start(tell: Tells, fetch: fn(&str) -> Result<Vec<u8>>) -> Calendar {
        let over = Arc::new(AtomicBool::new(false));
        let own = over.clone();
        let _ = std::thread::Builder::new().name("calendar".into()).spawn(move || read(tell, own, fetch));
        Calendar(over)
    }
}

impl Drop for Calendar {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
        changed();
    }
}

fn read(tell: Tells, over: Arc<AtomicBool>, fetch: fn(&str) -> Result<Vec<u8>>) {
    // Each with the time when it was read. `told` also has how many are near: one that comes near is news, too.
    let (mut known, mut told): (HashMap<String, (u64, Vec<Meeting>)>, (Option<Vec<Meeting>>, usize)) = Default::default();
    let (mut list, mut due) = (0, Instant::now());
    while !over.load(Relaxed) {
        let seen = *CHANGED.0.lock().unwrap_or_else(|e| e.into_inner());
        let saved = saved();
        // Only a number of the list is kept, not the links.
        let now = BuildHasherDefault::<DefaultHasher>::default().hash_one(&saved);
        if now != list || Instant::now() >= due {
            list = now;
            due = Instant::now() + if saved.is_empty() { NEVER } else { AGAIN };
            known.retain(|name, _| saved.iter().any(|(n, _)| n == name));
            let time = drift_common::now();
            for (name, link) in saved {
                match fetch(&link) {
                    Ok(body) => _ = known.insert(name, (time, ical::meetings(&body, time.saturating_sub(3_600_000), time + 2 * AHEAD, &here))),
                    Err(_) => due = due.min(Instant::now() + SOON), // what is known already stays
                }
            }
            // After a day without an answer nobody knows any more whether today is free.
            known.retain(|_, (read, _)| time < *read + AHEAD);
            // The same meeting can be in two calendars.
            let mut all: Vec<Meeting> = known.values().flat_map(|(_, all)| all).cloned().collect();
            all.sort_by(|a, b| (a.start, &a.title).cmp(&(b.start, &b.title)));
            all.dedup_by(|a, b| a.start == b.start && a.title == b.title);
            let near = all.iter().filter(|m| m.start < time + AHEAD).count();
            let new = ((!known.is_empty()).then_some(all), near);
            if new != told && !over.load(Relaxed) {
                told = new;
                tell(told.0.clone());
            }
        }
        let changed = CHANGED.0.lock().unwrap_or_else(|e| e.into_inner());
        // In short pieces: a wait stands still while the computer sleeps, `due` does not.
        let _ = CHANGED.1.wait_timeout_while(changed, due.saturating_duration_since(Instant::now()).min(SOON), |now| *now == seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_safe_and_plain_link_is_read() {
        assert_eq!(address("https://calendar.google.com/calendar/ical/a%40b/private-1/basic.ics"), Some(("calendar.google.com", 443, "/calendar/ical/a%40b/private-1/basic.ics")));
        assert_eq!(address("WEBCAL://p01-caldav.icloud.com/published/2/abc"), Some(("p01-caldav.icloud.com", 443, "/published/2/abc")));
        assert_eq!(address("https://example.org:8443/a.ics?x=1"), Some(("example.org", 8443, "/a.ics?x=1")));
        for bad in ["http://example.org/a.ics", "https://example.org", "https:///a.ics", "https://me:word@example.org/a.ics", "https://example.org/a b", "https://example.org/a\r\nX: 1", "file:///C:/a.ics", "", "https", "https://ex\u{e4}mple.org/"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_time_of_this_computer_goes_through_the_same_clock_as_windows() {
        // Whatever zone it is in: at most 14 hours away, and one hour later is one hour later.
        let noon = 1_798_372_800;
        assert!((here(noon) - noon).abs() <= 14 * 3600 && here(noon + 3600) - here(noon) == 3600, "{}", here(noon) - noon);
    }

    /// The window of the settings is another program, so the list is looked at again with every change of the settings.
    /// Needs a test profile (DRIFT_DATA): cargo test -p drift-island --lib list_of -- --ignored
    #[test]
    #[ignore]
    fn the_list_of_calendars_is_looked_at_again_but_a_known_one_is_not_read_again() {
        static READ: Mutex<Vec<String>> = Mutex::new(vec![]);
        fn read(link: &str) -> Result<Vec<u8>> {
            READ.lock().unwrap().push(link[20..].to_owned());
            Ok(vec![])
        }
        fn next(now: &[&str]) {
            changed();
            std::thread::sleep(Duration::from_millis(150));
            assert_eq!(std::mem::take(&mut *READ.lock().unwrap()), now);
        }
        assert!(drift_common::test_dir().is_some(), "only with a test profile");
        let gone = |name: &str| unsafe { CredDeleteW(&HSTRING::from(format!("{}{name}", before())), CRED_TYPE_GENERIC, None) };
        _ = (gone("One"), gone("Two"));
        save("One", "https://example.org/one").unwrap();
        let calendar = Calendar::start(Box::new(|_| ()), read);
        next(&["one"]);
        next(&[]);
        save("Two", "https://example.org/two").unwrap();
        next(&["one", "two"]);
        next(&[]);
        assert!(gone("One").is_ok());
        next(&["two"]);
        assert!(gone("Two").is_ok());
        next(&[]);
        drop(calendar);
    }

    /// Needs the internet and a test profile (DRIFT_DATA): cargo test -p drift-island --lib real_web -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_web_calendars_are_added_read_and_removed() {
        assert!(drift_common::test_dir().is_some(), "only with a test profile");
        let holidays = "https://calendar.google.com/calendar/ical/en.usa%23holiday%40group.v.calendar.google.com/public/basic.ics";
        let _ = remove_calendar("Holidays");
        assert_eq!(add_calendar(" Holidays ", holidays), Ok(()));
        assert_eq!(calendars(), ["Holidays"]);
        assert!(add_calendar("Holidays", holidays).unwrap_err().contains("already"));
        assert_eq!(saved()[0].1, holidays);
        println!("{} bytes", fetch(holidays).unwrap().len());
        assert_eq!((remove_calendar("Holidays"), calendars().len()), (Ok(()), 0));
        let wrong = |link: &str| add_calendar("Wrong", link).unwrap_err();
        println!("a page: {}\nno https: {}", wrong("https://example.com/"), wrong("http://example.com/a.ics"));
        println!("it leads somewhere else: {}\nan old certificate: {}", wrong("https://google.com/a.ics"), wrong("https://expired.badssl.com/a.ics"));
        assert_eq!(calendars().len(), 0);
    }
}
