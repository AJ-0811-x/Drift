//! The line between the background and the window: a named pipe with one line of JSON for each message. Only programs of this Windows account
//! on this computer can use it. Whoever sends nonsense loses its connection, and nothing else happens.
use crate::{
    app::App,
    talk::{Ask, Line, Question, Res, Tell},
};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    ffi::c_void,
    mem::take,
    path::Path,
    sync::{mpsc::channel, Arc, Condvar, Mutex},
    thread::{sleep, spawn},
    time::{Duration, Instant},
};
use windows::{
    core::{Owned, Result as Win, HSTRING, PWSTR},
    Win32::{
        Foundation::{ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL},
        Security::{
            Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT},
            GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        },
        Storage::FileSystem::{
            CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
            SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
        },
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            Threading::{CreateEventW, GetCurrentProcess, OpenProcessToken},
            IO::{GetOverlappedResult, OVERLAPPED},
        },
        UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY},
    },
};

/// A question is never longer. The longest one is an address with a key.
const QUESTION: usize = 64 << 10;
/// A state with thousands of wallpapers.
const ANSWER: usize = 16 << 20;
/// Who does not listen any more is cut off.
const WAITING: usize = 1000;
const WINDOWS: u32 = 8;

pub struct Pipe(Owned<HANDLE>);
// Reading and writing at the same time from two threads is what the overlapped mode is for.
unsafe impl Send for Pipe {}
unsafe impl Sync for Pipe {}

impl Pipe {
    /// Starts one piece of work and waits for its end. None: the other side is gone.
    fn run(&self, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Win<()>) -> Option<usize> {
        unsafe {
            let event = Owned::new(CreateEventW(None, true, false, None).ok()?);
            let (mut over, mut done) = (OVERLAPPED { hEvent: *event, ..Default::default() }, 0);
            match start(*self.0, &mut over) {
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Some(0),
                Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => return None,
                _ => GetOverlappedResult(*self.0, &over, &mut done, true).ok()?,
            }
            Some(done as usize)
        }
    }

    /// Every line, until the other side is gone, sends more than `most` without an end, or `each` has had enough.
    fn lines(&self, most: usize, mut each: impl FnMut(&[u8]) -> bool) {
        let (mut held, mut some) = (vec![], vec![0; 64 << 10]);
        while let Some(n @ 1..) = self.run(|pipe, over| unsafe { ReadFile(pipe, Some(&mut some), None, Some(over)) }) {
            let mut from = held.len();
            held.extend_from_slice(&some[..n]);
            while let Some(end) = held[from..].iter().position(|b| *b == b'\n').map(|end| from + end) {
                if end > most || !each(&held[..end]) {
                    return;
                }
                held.drain(..=end);
                from = 0;
            }
            if held.len() > most {
                return;
            }
        }
    }

    fn send(&self, what: &impl serde::Serialize) -> bool {
        let Ok(mut line) = serde_json::to_vec(what) else { return true };
        line.push(b'\n');
        let mut rest = &line[..];
        while !rest.is_empty() {
            match self.run(|pipe, over| unsafe { WriteFile(pipe, Some(rest), None, Some(over)) }) {
                Some(n @ 1..) => rest = &rest[n..],
                _ => return false,
            }
        }
        true
    }
}

/// The account as Windows writes it, like S-1-5-21-...
fn account() -> Win<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let (token, mut size, mut data) = (Owned::new(token), 0, [0u64; 32]);
        GetTokenInformation(*token, TokenUser, Some(data.as_mut_ptr().cast()), size_of_val(&data) as u32, &mut size)?;
        name_of((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

unsafe fn name_of(sid: PSID) -> Win<String> {
    let mut text = PWSTR::null();
    ConvertSidToStringSidW(sid, &mut text)?;
    let _free = Owned::new(HLOCAL(text.0.cast()));
    Ok(text.to_string()?)
}

/// Another name for each account and each data folder.
pub fn name(dir: &Path) -> String {
    let who = format!("{}|{}", account().unwrap_or_default(), dir.display().to_string().to_lowercase());
    let mark: String = Sha256::digest(who).iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\Drift-{mark}")
}

/// One more end for a window. `first`: also takes the name, and that only works while no other Drift has it.
fn make(name: &str, first: bool) -> Win<Pipe> {
    unsafe {
        let me = account()?;
        let mut only_me = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(format!("O:{me}D:P(A;;GA;;;{me})")), SDDL_REVISION_1, &mut only_me, None)?;
        let _free = Owned::new(HLOCAL(only_me.0));
        let security = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: only_me.0, bInheritHandle: false.into() };
        let mut flags = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let pipe = CreateNamedPipeW(&HSTRING::from(name), flags, mode, WINDOWS, 64 << 10, 64 << 10, 0, Some(&security));
        if pipe.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Pipe(Owned::new(pipe)))
    }
}

/// Only one Drift can have it. None: there is one already.
pub fn take_name(name: &str) -> Option<Pipe> {
    make(name, true).ok()
}

#[derive(Default)]
struct Out {
    /// It has asked for the state once, so it gets every new one.
    looks: bool,
    /// The state is new. It is only made when it is sent, so many changes in a row are one message.
    state: bool,
    line: VecDeque<Tell>,
    cut: bool,
}

/// One window that is connected.
pub struct Link {
    pipe: Pipe,
    pub process: u32,
    out: Mutex<Out>,
    more: Condvar,
}

impl Link {
    pub fn tell(&self, tell: Tell) {
        let mut out = self.out.lock().unwrap();
        if let Tell::Progress { id, .. } = &tell {
            // Only the newest one is of interest.
            out.line.retain(|t| !matches!(t, Tell::Progress { id: old, .. } if old == id));
        }
        out.line.push_back(tell);
        if out.line.len() > WAITING {
            drop(out);
            return self.cut();
        }
        self.more.notify_one();
    }

    /// `asked`: it wants to know, now and from now on.
    pub fn state(&self, asked: bool) {
        let mut out = self.out.lock().unwrap();
        out.looks |= asked;
        out.state |= out.looks;
        self.more.notify_one();
    }

    pub fn looks(&self) -> bool {
        self.out.lock().unwrap().looks
    }

    /// Ends the connection at once, whatever the other side does.
    fn cut(&self) {
        self.out.lock().unwrap().cut = true;
        self.more.notify_one();
        let _ = unsafe { DisconnectNamedPipe(*self.pipe.0) };
    }

    /// The state goes first, so whoever reads an answer has seen what it changed.
    fn write(&self, app: &App) {
        loop {
            let mut out = self.more.wait_while(self.out.lock().unwrap(), |o| !o.cut && !o.state && o.line.is_empty()).unwrap();
            if out.cut {
                return;
            }
            let (state, line) = (take(&mut out.state), take(&mut out.line));
            drop(out);
            let state = state.then(|| Tell::State { view: Box::new(app.view()) });
            if !state.into_iter().chain(line).all(|tell| self.pipe.send(&tell)) {
                return self.cut();
            }
        }
    }
}

/// Answers everybody who comes, as long as the program runs.
pub fn serve(first: Pipe, name: String, app: Arc<App>) {
    let mut pipe = first;
    loop {
        if pipe.run(|pipe, over| unsafe { ConnectNamedPipe(pipe, Some(over)) }).is_none() {
            // Whoever came is gone already.
            let _ = unsafe { DisconnectNamedPipe(*pipe.0) };
            sleep(Duration::from_millis(10));
            continue;
        }
        // The next end comes first, so there is always one to knock at. None while too many are connected.
        let next = loop {
            match make(&name, false) {
                Ok(next) => break next,
                Err(_) => sleep(Duration::from_millis(200)),
            }
        };
        let pipe = std::mem::replace(&mut pipe, next);
        let mut process = 0;
        let _ = unsafe { GetNamedPipeClientProcessId(*pipe.0, &mut process) };
        let link = Arc::new(Link { pipe, process, out: Default::default(), more: Condvar::new() });
        app.joined(&link);
        let (app_too, link_too) = (app.clone(), link.clone());
        spawn(move || link_too.write(&app_too));
        let app = app.clone();
        spawn(move || {
            link.pipe.lines(QUESTION, |line| match serde_json::from_slice::<Question>(line) {
                Ok(question) => {
                    app.ask(&link, question);
                    true
                }
                Err(_) => false,
            });
            link.cut();
            app.left(&link);
        });
    }
}

/// The other end. It waits a moment for a background that is just starting.
fn reach(name: &str, patience: Duration) -> Res<Pipe> {
    let (start, text) = (Instant::now(), HSTRING::from(name));
    let pipe = loop {
        let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        match unsafe { CreateFileW(&text, (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, flags, None) } {
            Ok(pipe) => break Pipe(unsafe { Owned::new(pipe) }),
            Err(e) => {
                // Busy is also the short moment after somebody else has come, until the next end is there.
                let busy = e.code() == ERROR_PIPE_BUSY.to_hresult();
                if start.elapsed() > if busy { patience.max(Duration::from_secs(1)) } else { patience } {
                    return Err(if busy { "Too many windows of Drift are open. Close one of them.".into() } else { format!("Drift is not running. Open Drift from the Start menu. ({e})") });
                }
                sleep(Duration::from_millis(20));
            }
        }
    };
    // Another account could have made a pipe with this name before Drift did.
    if unsafe { owner(*pipe.0) }.ok() != Some(account().map_err(|e| e.to_string())?) {
        return Err("Drift can't be sure that it talks to itself. Restart the computer, then open Drift again.".into());
    }
    Ok(pipe)
}

/// What the window gets as its `Line`.
pub fn connect(name: &str, patience: Duration) -> Res<Line> {
    let pipe = Arc::new(reach(name, patience)?);
    let ((ask, asks), (tell, hear), writer) = (channel::<Question>(), channel(), pipe.clone());
    // The window never waits for the pipe.
    spawn(move || asks.into_iter().all(|question| writer.send(&question)));
    spawn(move || {
        pipe.lines(ANSWER, |line| {
            // What a newer Drift says and this one does not know is left out.
            serde_json::from_slice(line).map_or(true, |t: Tell| tell.send(t).is_ok())
        })
    });
    let ask = move |question: Question| {
        // The background opens the browser, and only the window that has the keyboard can let that one come to the front.
        if matches!(question.ask, Ask::Open { .. } | Ask::SignIn | Ask::Recovery) {
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        }
        drop(ask.send(question));
    };
    Ok(Line { ask: Box::new(ask), hear })
}

/// One question from the command line. None: no Drift listens there.
pub fn ask(name: &str, ask: Ask) -> Option<Tell> {
    let line = connect(name, Duration::ZERO).ok()?;
    (line.ask)(Question { number: 0, ask }); // the numbers of a window begin with 1
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        match line.hear.recv_timeout(end.saturating_duration_since(Instant::now())).ok()? {
            tell @ (Tell::State { .. } | Tell::Answer { .. } | Tell::Found { .. }) => return Some(tell),
            _ => {}
        }
    }
}

/// The process of the Drift that has this pipe.
pub fn server(name: &str) -> Option<u32> {
    let (pipe, mut id) = (reach(name, Duration::ZERO).ok()?, 0);
    unsafe { GetNamedPipeServerProcessId(*pipe.0, &mut id) }.ok().map(|_| id)
}

unsafe fn owner(pipe: HANDLE) -> Win<String> {
    let (mut sid, mut all) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
    GetSecurityInfo(pipe, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut sid), None, None, None, Some(&mut all)).ok()?;
    let _free = Owned::new(HLOCAL(all.0 as *mut c_void));
    name_of(sid)
}
