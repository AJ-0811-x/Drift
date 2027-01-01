//! Presses a shortcut for the person, and makes sure that no key stays down.
//! Windows forgets to tell when it takes no keys from us, and SendInput undoes nothing. A Windows key that stays down makes the whole keyboard useless.
use std::{iter::repeat_n, mem::size_of, ptr::null_mut, time::Duration};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY},
    System::{
        StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO},
        Threading::{GetCurrentProcessId, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
    },
    UI::{
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

/// Why nothing was pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum No {
    /// The person holds a key: with ours it would be another shortcut.
    Held,
    /// Another desktop is in use: the lock screen, a question of Windows, or we are on a hidden one.
    Away,
    /// The window in front has more rights than we have, so Windows takes no keys from us.
    Above,
    /// Windows took not all of them.
    Lost,
}

const HOLD: [u16; 5] = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];

/// The keyboard, or a made-up one in the tests.
trait Board {
    /// Can we press keys now? Only then `down` tells the truth, too.
    fn open(&self) -> Result<(), No>;
    fn down(&self, key: u16) -> bool;
    /// Each key, and whether it goes up. Gives how many of them Windows took.
    fn send(&self, keys: &[(u16, bool)]) -> usize;
    fn wait(&self, ms: u64);
}

/// Presses these keys together and lets them go, the last one first. Afterwards a thread looks that they are up.
pub fn press(keys: &[u16]) -> Result<(), No> {
    let done = send(&Real, keys);
    if matches!(done, Ok(()) | Err(No::Lost)) {
        let keys = keys.to_vec();
        std::thread::spawn(move || let_go(&Real, keys));
    }
    done
}

fn ups(keys: &[u16]) -> Vec<(u16, bool)> {
    keys.iter().rev().map(|k| (*k, true)).collect()
}

fn send(board: &impl Board, keys: &[u16]) -> Result<(), No> {
    board.open()?;
    if HOLD.iter().chain(keys).any(|k| board.down(*k)) {
        return Err(No::Held);
    }
    let all: Vec<_> = keys.iter().map(|k| (*k, false)).chain(ups(keys)).collect();
    let took = board.send(&all);
    if took == all.len() {
        return Ok(());
    }
    if took > 0 {
        board.send(&ups(keys));
    }
    Err(No::Lost)
}

/// Looks after 50, 200 and 1000 ms, and lets go what is still down. A key that was up once is no longer ours: the person can hold it by now.
/// A look that Windows does not allow counts for nothing, so then it looks again every second, for a minute.
fn let_go(board: &impl Board, mut keys: Vec<u16>) {
    let mut looks = 0;
    for ms in [50, 150, 800].into_iter().chain(repeat_n(1000, 60)) {
        board.wait(ms);
        if board.open().is_err() {
            continue;
        }
        keys.retain(|k| board.down(*k));
        if keys.is_empty() {
            return;
        }
        board.send(&ups(&keys));
        looks += 1;
        if looks == 3 {
            return;
        }
    }
}

struct Real;

impl Board for Real {
    fn open(&self) -> Result<(), No> {
        unsafe {
            let (mut used, mut long) = (0i32, 0);
            let asked = GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()), UOI_IO, &mut used as *mut _ as _, size_of::<i32>() as u32, &mut long);
            if asked == 0 || used == 0 {
                return Err(No::Away);
            }
            let (front, mut its) = (GetForegroundWindow(), 0);
            GetWindowThreadProcessId(front, &mut its);
            // Without a window in front nobody can be above us. One that we may not ask is.
            let above = !front.is_null() && level(its).is_none_or(|l| level(GetCurrentProcessId()).is_none_or(|own| l > own));
            if above { Err(No::Above) } else { Ok(()) }
        }
    }

    fn down(&self, key: u16) -> bool {
        unsafe { GetAsyncKeyState(key as i32) < 0 }
    }

    fn send(&self, keys: &[(u16, bool)]) -> usize {
        let far = [VK_DELETE, VK_INSERT, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_LWIN, VK_SNAPSHOT];
        let one = |&(key, up): &(u16, bool)| {
            let how = if far.contains(&key) { KEYEVENTF_EXTENDEDKEY } else { 0 } | if up { KEYEVENTF_KEYUP } else { 0 };
            let scan = unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC) } as u16;
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: scan, dwFlags: how, time: 0, dwExtraInfo: 0 } } }
        };
        let all: Vec<INPUT> = keys.iter().map(one).collect();
        unsafe { SendInput(all.len() as u32, all.as_ptr(), size_of::<INPUT>() as i32) as usize }
    }

    fn wait(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// How high Windows puts the rights of a program. It takes keys only for programs that are not above ours.
fn level(process: u32) -> Option<u32> {
    unsafe {
        let program = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if program.is_null() {
            return None;
        }
        let (mut token, mut label, mut long): (HANDLE, _, _) = (null_mut(), [0usize; 16], 0);
        let opened = OpenProcessToken(program, TOKEN_QUERY, &mut token) != 0;
        CloseHandle(program);
        if !opened {
            return None;
        }
        let asked = GetTokenInformation(token, TokenIntegrityLevel, label.as_mut_ptr() as _, size_of_val(&label) as u32, &mut long);
        CloseHandle(token);
        let sid = (*(label.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
        (asked != 0).then(|| *GetSidSubAuthority(sid, *GetSidSubAuthorityCount(sid) as u32 - 1))
    }
}

/// Everything here runs on a made-up keyboard. No test may press a real key: it would reach the person at this computer.
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const A: u16 = b'A' as u16;

    #[derive(Default)]
    struct Fake {
        down: RefCell<Vec<u16>>,
        sent: RefCell<Vec<(u16, bool)>>,
        /// So many key-ups get lost.
        lose: Cell<usize>,
        /// Windows takes only so many of the first call.
        takes: Cell<Option<usize>>,
        shut: Cell<Option<No>>,
        /// At this time it is open again.
        opens: Cell<u64>,
        time: Cell<u64>,
        /// At this time the person presses the Windows key and holds it.
        person: Cell<u64>,
    }

    impl Board for Fake {
        fn open(&self) -> Result<(), No> {
            self.shut.get().map_or(Ok(()), Err)
        }
        fn down(&self, key: u16) -> bool {
            self.shut.get().is_none() && self.down.borrow().contains(&key) // as Windows: "not down" when it does not let us look
        }
        fn send(&self, keys: &[(u16, bool)]) -> usize {
            let n = self.takes.take().unwrap_or(keys.len());
            for &(key, up) in &keys[..n] {
                self.sent.borrow_mut().push((key, up));
                if !up {
                    self.down.borrow_mut().push(key);
                } else if self.lose.get() > 0 {
                    self.lose.set(self.lose.get() - 1);
                } else {
                    self.down.borrow_mut().retain(|k| *k != key);
                }
            }
            n
        }
        fn wait(&self, ms: u64) {
            let (from, to) = (self.time.get(), self.time.get() + ms);
            self.time.set(to);
            if (from..to).contains(&self.opens.get()) {
                self.shut.set(None);
            }
            if (from + 1..=to).contains(&self.person.get()) {
                self.down.borrow_mut().push(VK_LWIN);
            }
        }
    }

    #[test]
    fn a_shortcut_goes_down_and_up_once() {
        let b = Fake::default();
        assert_eq!(send(&b, &[VK_LWIN, A]), Ok(()));
        let_go(&b, vec![VK_LWIN, A]);
        assert_eq!(*b.sent.borrow(), [(VK_LWIN, false), (A, false), (A, true), (VK_LWIN, true)]);
        assert_eq!(b.time.get(), 50, "one look is enough");
    }

    #[test]
    fn nothing_is_sent_when_it_could_go_wrong() {
        for no in [No::Away, No::Above] {
            let b = Fake { shut: Some(no).into(), ..Fake::default() };
            assert_eq!(send(&b, &[VK_LWIN, A]), Err(no));
            assert!(b.sent.borrow().is_empty());
        }
        for held in HOLD.into_iter().chain([A]) {
            let b = Fake { down: vec![held].into(), ..Fake::default() };
            assert_eq!(send(&b, &[VK_LWIN, A]), Err(No::Held));
            assert!(b.sent.borrow().is_empty() && *b.down.borrow() == [held], "the key of the person stays as it is");
        }
    }

    #[test]
    fn a_key_that_stayed_down_is_let_go() {
        // Lost are: both ups, then also those after 50 ms, and after 200 ms.
        for (lose, time) in [(2, 200), (4, 1000), (6, 1000)] {
            let b = Fake { lose: lose.into(), ..Fake::default() };
            assert_eq!(send(&b, &[VK_LWIN, A]), Ok(()));
            assert_eq!(b.down.borrow().len(), 2);
            let_go(&b, vec![VK_LWIN, A]);
            assert!(b.down.borrow().is_empty(), "{lose} lost");
            assert_eq!(b.time.get(), time, "{lose} lost");
        }
    }

    #[test]
    fn what_windows_took_of_a_part_goes_up_at_once() {
        for took in 0..4 {
            let b = Fake { takes: Some(took).into(), ..Fake::default() };
            assert_eq!(send(&b, &[VK_LWIN, A]), Err(No::Lost));
            assert!(b.down.borrow().is_empty(), "{took} taken");
            assert_eq!(b.sent.borrow().len(), if took == 0 { 0 } else { took + 2 });
        }
    }

    /// The screen was locked in between: Windows says "not down" until it is open again, and that is not true.
    #[test]
    fn behind_the_lock_screen_it_waits_until_it_can_look() {
        let b = Fake { lose: 1.into(), opens: 20_000.into(), ..Fake::default() };
        assert_eq!(send(&b, &[VK_LWIN]), Ok(()));
        b.shut.set(Some(No::Away));
        let_go(&b, vec![VK_LWIN]);
        assert!(b.down.borrow().is_empty() && b.time.get() > 20_000 && b.time.get() < 23_000, "{}", b.time.get());
        let b = Fake { shut: Some(No::Away).into(), opens: u64::MAX.into(), ..Fake::default() };
        let_go(&b, vec![VK_LWIN]);
        assert_eq!(b.time.get(), 61_000, "it ends");
    }

    #[test]
    fn a_key_the_person_holds_afterwards_is_theirs() {
        let b = Fake { person: 100.into(), lose: 1.into(), ..Fake::default() };
        assert_eq!(send(&b, &[VK_LWIN, A]), Ok(())); // the up of A is lost, so it looks a second time
        let_go(&b, vec![VK_LWIN, A]);
        assert_eq!(*b.down.borrow(), [VK_LWIN]);
    }

    /// Presses nothing, it only asks. DESK is "used" on the desktop in use and "hidden" on a hidden one.
    #[test]
    #[ignore = "asks the real desktop"]
    fn the_real_keyboard_knows_its_desktop() {
        let hidden = std::env::var("DESK").expect("DESK is used or hidden") == "hidden";
        let (open, own) = (Real.open(), level(unsafe { GetCurrentProcessId() }));
        println!("{open:?}, own level {own:?}");
        assert!(own.is_some() && (open == Err(No::Away)) == hidden);
    }
}
