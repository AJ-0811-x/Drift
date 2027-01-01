//! The volume, and the microphone for "Mute for all apps".
use crate::{com, now::News, window::Tell};
use std::{any::Any, fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering::Relaxed}};
use windows::{
    core::{implement, w, Result, GUID, HSTRING, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, PROPERTYKEY},
        Media::Audio::{
            eCapture, eMultimedia, eRender, EDataFlow, ERole,
            Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl},
            IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
            DEVICE_STATE_ACTIVE,
        },
        System::{
            Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
            Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
    },
};

fn devices() -> Result<IMMDeviceEnumerator> {
    com(); // tidy() is also called where no island runs
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
}

fn volume_of(device: &IMMDevice) -> Result<IAudioEndpointVolume> {
    unsafe { device.Activate(CLSCTX_INPROC_SERVER, None) }
}

/// Hears from Windows when the volume of one device changes.
#[implement(IAudioEndpointVolumeCallback)]
struct Changed(Box<dyn Fn(u8, bool) + Send + Sync>);

impl IAudioEndpointVolumeCallback_Impl for Changed_Impl {
    fn OnNotify(&self, new: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if let Some(new) = unsafe { new.as_ref() } {
            (self.0)((new.fMasterVolume * 100.0).round() as u8, new.bMuted.as_bool());
        }
        Ok(())
    }
}

/// One device that is listened to.
struct Heard {
    device: IAudioEndpointVolume,
    call: IAudioEndpointVolumeCallback,
}

impl Heard {
    fn new(device: IAudioEndpointVolume, say: impl Fn(u8, bool) + Send + Sync + 'static) -> Result<Heard> {
        let call: IAudioEndpointVolumeCallback = Changed(Box::new(say)).into();
        unsafe { device.RegisterControlChangeNotify(&call)? };
        Ok(Heard { device, call })
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        let _ = unsafe { self.device.UnregisterControlChangeNotify(&self.call) };
    }
}

/// Hears from Windows when the sound goes to another device, and when one comes.
#[implement(IMMNotificationClient)]
struct Moved(Tell);

impl Moved {
    /// A microphone that comes while all are off goes off too. One that left while it was off is on again when it comes back.
    fn came(&self) -> Result<()> {
        self.0.tell(|core| match &mut core.microphone {
            Some(m) => m.more(),
            None => {
                tidy();
                core.came(); // the one that came may be on
            }
        });
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Moved_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if (flow, role) == (eRender, eMultimedia) {
            // Not here: Windows waits for the end of this call.
            self.0.tell(|core| core.watch.volume.iter_mut().for_each(Volume::follow));
        }
        // A headset may not have been ready when it came. Now Windows begins to use it.
        if flow == eCapture { self.came() } else { Ok(()) }
    }

    fn OnDeviceStateChanged(&self, _: &PCWSTR, new: DEVICE_STATE) -> Result<()> {
        if new == DEVICE_STATE_ACTIVE { self.came() } else { Ok(()) }
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.came()
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub struct Volume {
    all: IMMDeviceEnumerator,
    call: IMMNotificationClient,
    heard: Option<Heard>,
    tell: Tell,
}

impl Volume {
    pub fn new(tell: Tell) -> Result<Volume> {
        let (all, call) = (devices()?, IMMNotificationClient::from(Moved(tell.clone())));
        unsafe { all.RegisterEndpointNotificationCallback(&call)? };
        let mut v = Volume { all, call, heard: None, tell };
        v.follow();
        Ok(v)
    }

    /// Listens to the device that is used now.
    fn follow(&mut self) {
        self.heard = None;
        let Ok(device) = unsafe { self.all.GetDefaultAudioEndpoint(eRender, eMultimedia) }.and_then(|d| volume_of(&d)) else { return };
        let (tell, start) = (self.tell.clone(), AtomicU64::new(drift_common::now()));
        self.heard = Heard::new(device, move |percent, muted| {
            // A device that has just come sets its own volume, and nobody asked for that.
            if drift_common::now().saturating_sub(start.load(Relaxed)) > 1000 {
                tell.tell(move |core| {
                    if core.settings.volume {
                        core.news(News::Volume(percent, muted));
                    }
                });
            }
        })
        .ok();
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        let _ = unsafe { self.all.UnregisterEndpointNotificationCallback(&self.call) };
    }
}

/// The microphones of the computer, and the note about those that we turned off. Invented ones in the tests.
trait Mics: Sync {
    /// Every microphone that is there, and whether it is on. When that cannot be asked, it counts as on.
    fn present(&self) -> Option<Vec<(String, bool)>>;
    fn switch(&self, id: &str, off: bool) -> bool;
    /// Says whether it is muted, after every change, until the answer is dropped.
    fn listen(&self, id: &str, say: Box<dyn Fn(bool) + Send + Sync>) -> Option<Box<dyn Any>>;
    fn noted(&self) -> Vec<String>;
    fn note(&self, off: &[String]) -> bool;
}

struct Windows;

impl Mics for Windows {
    fn present(&self) -> Option<Vec<(String, bool)>> {
        present().ok()
    }
    fn switch(&self, id: &str, off: bool) -> bool {
        switch(id, off).is_ok()
    }
    fn listen(&self, id: &str, say: Box<dyn Fn(bool) + Send + Sync>) -> Option<Box<dyn Any>> {
        Some(Box::new(Heard::new(volume_by(id).ok()?, move |_, muted| say(muted)).ok()?))
    }
    fn noted(&self) -> Vec<String> {
        noted()
    }
    fn note(&self, off: &[String]) -> bool {
        note(off).is_some()
    }
}

/// We turned microphones off, until this is dropped.
pub struct Microphone {
    mics: &'static dyn Mics,
    /// Every muted one: somebody can turn it on again in Windows, or with a key of the keyboard.
    heard: Vec<Box<dyn Any>>,
    /// Not one is on. Only then the island says that they are off.
    all: bool,
    tell: Tell,
}

fn file() -> Option<PathBuf> {
    Some(drift_common::data_dir()?.join("island-muted.json"))
}

/// The microphones that we turned off. Only this file knows them, so that a crash does not leave the person muted.
fn noted() -> Vec<String> {
    let Some(file) = file() else { return vec![] };
    drift_common::wait_for(&file);
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn note(off: &[String]) -> Option<()> {
    let file = file()?;
    if off.is_empty() {
        return fs::remove_file(file).ok();
    }
    fs::create_dir_all(file.parent()?).ok()?;
    drift_common::put(&file, &serde_json::to_vec(off).ok()?).ok() // an empty note after a power cut, and nobody turns them on again
}

fn volume_by(id: &str) -> Result<IAudioEndpointVolume> {
    volume_of(&unsafe { devices()?.GetDevice(&HSTRING::from(id))? })
}

fn switch(id: &str, off: bool) -> Result<()> {
    unsafe { volume_by(id)?.SetMute(off, std::ptr::null::<GUID>()) }
}

/// All of them, because an app may use another one than Windows does.
fn present() -> Result<Vec<(String, bool)>> {
    unsafe {
        let all = devices()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        (0..all.GetCount()?)
            .map(|i| {
                let device = all.Item(i)?;
                let id = device.GetId()?;
                let name = super::apps::text(id);
                CoTaskMemFree(Some(id.0 as _));
                let muted = volume_of(&device).and_then(|v| v.GetMute()).is_ok_and(|m| m.as_bool());
                Ok((name, !muted))
            })
            .collect()
    }
}

/// The microphones that are on now.
#[cfg(test)]
fn on() -> Result<Vec<String>> {
    Ok(present()?.into_iter().filter_map(|(id, on)| on.then_some(id)).collect())
}

/// Only one program at a time changes the microphones. The dock could tidy up and throw the note away while an island is turning them off,
/// and then one stays off that nobody remembers.
fn alone<T>(change: impl FnOnce() -> T) -> T {
    unsafe {
        let turn = CreateMutexW(None, false, w!("DriftIsland microphones"));
        if let Ok(turn) = turn {
            WaitForSingleObject(turn, 2000); // it takes some ms, so who has it for longer hangs
        }
        let done = change();
        if let Ok(turn) = turn {
            let _ = ReleaseMutex(turn);
            let _ = CloseHandle(turn);
        }
        done
    }
}

/// There are microphones or none, and not one of them is on.
fn off_in(mics: &dyn Mics) -> bool {
    mics.present().is_some_and(|all| all.iter().all(|(_, on)| !on))
}

/// Turns off every microphone that is on, and says which ones that were.
fn quiet(mics: &dyn Mics) -> Vec<String> {
    alone(|| {
        let mut off: Vec<String> = mics.present().unwrap_or_default().into_iter().filter_map(|(id, on)| on.then_some(id)).collect();
        let mut all = mics.noted();
        all.retain(|id| !off.contains(id));
        all.extend_from_slice(&off);
        // First the note, then the change: the other way round a crash between the two would stay for good.
        if off.is_empty() || !mics.note(&all) {
            return vec![];
        }
        off.retain(|id| mics.switch(id, true));
        off
    })
}

impl Microphone {
    /// None when all of them are off already, or there is none. Also when one stays on: the island must not say that all are off.
    pub fn mute(tell: &Tell) -> Option<Microphone> {
        Self::mute_in(&Windows, tell)
    }

    fn mute_in(mics: &'static dyn Mics, tell: &Tell) -> Option<Microphone> {
        if quiet(mics).is_empty() {
            return None;
        }
        let mut m = Microphone { mics, heard: vec![], all: false, tell: tell.clone() };
        m.hear();
        m.all.then_some(m)
    }

    /// Whether every microphone is off now.
    pub fn all(&self) -> bool {
        self.all
    }

    /// Another microphone may have come, also one that left while it was off.
    pub fn more(&mut self) {
        quiet(self.mics);
        self.hear();
    }

    /// Listens anew to every muted one: what one that left was told is worth nothing when it is back.
    fn hear(&mut self) {
        self.heard.clear();
        let ears = listen_muted(self.mics, &self.tell);
        // Asked after listening, so that nothing falls between the two.
        self.all = ears.is_some() && off_in(self.mics);
        self.heard = ears.unwrap_or_default();
    }
}

/// One listener for each muted microphone.
pub type Ears = Vec<Box<dyn Any>>;

/// None when one cannot be listened to. Whoever turns one on, in Windows or with a key, ends what we say about them: all of ours come back.
fn listen_muted(mics: &dyn Mics, tell: &Tell) -> Option<Ears> {
    let muted = mics.present()?.into_iter().filter(|(_, on)| !on);
    muted
        .map(|(id, _)| {
            let tell = tell.clone();
            let say = move |muted: bool| {
                if !muted {
                    tell.tell(|core| (core.microphone, core.deaf) = (None, None));
                }
            };
            mics.listen(&id, Box::new(say))
        })
        .collect()
}

/// Some while all are off already, not by us, and every one is listened to: only so long may the island say that they are off.
pub fn deaf(tell: &Tell) -> Option<Ears> {
    deaf_in(&Windows, tell)
}

fn deaf_in(mics: &dyn Mics, tell: &Tell) -> Option<Ears> {
    listen_muted(mics, tell).filter(|_| off_in(mics))
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.heard.clear(); // from here on it is us
        tidy_in(self.mics);
    }
}

/// Turns on again every microphone that an island turned off. One that is not there stays in the note, and is turned on when it comes back.
pub fn tidy() {
    tidy_in(&Windows);
}

fn tidy_in(mics: &dyn Mics) {
    alone(|| {
        let mut off = mics.noted();
        if !off.is_empty() {
            off.retain(|id| !mics.switch(id, false));
            mics.note(&off);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    type Say = Arc<dyn Fn(bool) + Send + Sync>;

    #[derive(Default)]
    struct Invented {
        id: &'static str,
        muted: bool,
        gone: bool,
        /// Cannot be switched, or cannot be asked.
        stuck: bool,
        blind: bool,
    }

    #[derive(Default)]
    struct Fake {
        mics: Mutex<Vec<Invented>>,
        note: Mutex<Vec<String>>,
        heard: Arc<Mutex<Vec<(String, Say)>>>,
    }

    struct Ear(Arc<Mutex<Vec<(String, Say)>>>, String);

    impl Drop for Ear {
        fn drop(&mut self) {
            self.0.lock().unwrap().retain(|(id, _)| *id != self.1);
        }
    }

    impl Fake {
        fn new(ids: &[&'static str]) -> &'static Fake {
            let fake = Fake::default();
            *fake.mics.lock().unwrap() = ids.iter().map(|id| Invented { id, ..Invented::default() }).collect();
            Box::leak(Box::new(fake))
        }
        fn change(&self, id: &str, change: impl FnOnce(&mut Invented)) {
            change(self.mics.lock().unwrap().iter_mut().find(|m| m.id == id).unwrap());
        }
        fn muted(&self) -> Vec<bool> {
            self.mics.lock().unwrap().iter().map(|m| m.muted).collect()
        }
        fn heard(&self) -> Vec<String> {
            self.heard.lock().unwrap().iter().map(|(id, _)| id.clone()).collect()
        }
    }

    impl Mics for Fake {
        fn present(&self) -> Option<Vec<(String, bool)>> {
            Some(self.mics.lock().unwrap().iter().filter(|m| !m.gone).map(|m| (m.id.into(), m.blind || !m.muted)).collect())
        }
        fn switch(&self, id: &str, off: bool) -> bool {
            let mut all = self.mics.lock().unwrap();
            all.iter_mut().find(|m| m.id == id && !m.gone && !m.stuck).map(|m| m.muted = off).is_some()
        }
        fn listen(&self, id: &str, say: Box<dyn Fn(bool) + Send + Sync>) -> Option<Box<dyn Any>> {
            self.heard.lock().unwrap().push((id.into(), say.into()));
            Some(Box::new(Ear(self.heard.clone(), id.into())))
        }
        fn noted(&self) -> Vec<String> {
            self.note.lock().unwrap().clone()
        }
        fn note(&self, off: &[String]) -> bool {
            *self.note.lock().unwrap() = off.to_vec();
            true
        }
    }

    #[test]
    fn an_invented_microphone_that_comes_back_muted_is_listened_to_again() {
        let fake = Fake::new(&["a", "b"]);
        let (all, changes) = std::sync::mpsc::channel();
        let mut m = Microphone::mute_in(fake, &Tell::new(all, 0)).unwrap();
        fake.change("b", |b| b.gone = true);
        m.more();
        assert_eq!((fake.heard(), m.all()), (vec!["a".to_owned()], true));
        fake.change("b", |b| b.gone = false);
        m.more();
        assert_eq!(fake.heard(), ["a", "b"]);
        let say = fake.heard.lock().unwrap()[1].1.clone();
        say(false);
        assert!(changes.try_recv().is_ok(), "the island hears that it is on again");
        drop(m);
        assert_eq!((fake.muted(), fake.noted()), (vec![false, false], vec![]));
    }

    #[test]
    fn an_invented_microphone_that_fails_counts_as_on() {
        let tell = Tell::new(std::sync::mpsc::channel().0, 0);
        for stuck in [true, false] {
            let fake = Fake::new(&["a", "b"]);
            fake.change("b", |b| (b.stuck, b.blind) = (stuck, !stuck));
            assert!(Microphone::mute_in(fake, &tell).is_none(), "nothing may say that they are off");
            assert!(!fake.muted()[0] && !off_in(fake));
        }
        // One that comes while the others are off: they stay off, but the sign goes.
        let fake = Fake::new(&["a", "b"]);
        fake.change("b", |b| (b.gone, b.stuck) = (true, true));
        let mut m = Microphone::mute_in(fake, &tell).unwrap();
        fake.change("b", |b| b.gone = false);
        m.more();
        assert!(!m.all() && fake.muted() == [true, false]);
    }

    #[test]
    fn invented_microphones_that_were_off_before_are_listened_to() {
        let fake = Fake::new(&["a", "b"]);
        fake.change("a", |a| a.muted = true);
        let (all, changes) = std::sync::mpsc::channel();
        let tell = Tell::new(all, 0);
        assert!(deaf_in(fake, &tell).is_none(), "one is on");
        fake.change("b", |b| b.muted = true);
        let ears = deaf_in(fake, &tell).unwrap();
        assert_eq!(fake.heard(), ["a", "b"]);
        let say = fake.heard.lock().unwrap()[0].1.clone();
        say(false);
        assert!(changes.try_recv().is_ok(), "the island hears that one is on");
        drop(ears);
        assert!(fake.heard().is_empty() && fake.muted() == [true, true], "listening changes nothing");
    }

    /// Also a test that fails leaves the microphones on.
    struct Back(Vec<String>);

    impl Drop for Back {
        fn drop(&mut self) {
            self.0.iter().for_each(|id| _ = switch(id, false));
            note(&[]);
        }
    }

    /// Turns the real microphones off for a moment. Needs a test profile (DRIFT_DATA), so that the note is not the one of the person:
    /// cargo test -p drift-island --lib the_real_microphones -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_real_microphones_go_off_and_always_come_back() {
        assert!(drift_common::test_dir().is_some(), "only with a test profile");
        let before = on().unwrap();
        println!("{} microphones are on", before.len());
        assert!(!before.is_empty() && !file().unwrap().exists(), "nothing is on, or something is off because of us: there is nothing to test");
        let _back = Back(before.clone());
        let (all, changes) = std::sync::mpsc::channel();
        let tell = Tell::new(all, 0);
        let m = Microphone::mute(&tell).expect("they can be turned off");
        assert!(on().unwrap().is_empty() && noted() == before, "all of them, not only the one that Windows uses");
        assert!(Microphone::mute(&tell).is_none() && on().unwrap().is_empty(), "what is off already stays as it is");
        drop(m);
        assert!(on().unwrap() == before && !file().unwrap().exists());

        // A headset that went away while it was off stands first in the note. It must not keep the others off.
        let ghost = "{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}".to_owned();
        note(&[ghost.clone()]).unwrap();
        std::mem::forget(Microphone::mute(&tell)); // as if the program ended here
        assert!(on().unwrap().is_empty() && noted().len() == before.len() + 1);
        let start = std::time::Instant::now();
        // The dock and a new island can do it at the same time, from threads that know nothing of COM.
        std::thread::scope(|s| [s.spawn(tidy), s.spawn(tidy)].map(|t| t.join().unwrap()));
        println!("both were ready after {:?}", start.elapsed());
        assert!(on().unwrap() == before && noted() == [ghost], "the headset is remembered until it comes back");
        note(&[]).unwrap();

        // One that comes during the call.
        let mut m = Microphone::mute(&tell).unwrap();
        m.heard.clear();
        switch(&before[0], false).unwrap();
        m.more();
        assert!(on().unwrap().is_empty() && noted().len() == before.len() && m.all());

        while changes.try_recv().is_ok() {}
        switch(&before[0], false).unwrap(); // the person uses the key of the keyboard
        assert!(changes.recv_timeout(std::time::Duration::from_secs(2)).is_ok(), "the island hears that it is on again");
        drop(m);
        assert!(on().unwrap() == before && !file().unwrap().exists());

        // The dock can tidy up at the very moment in which somebody presses Mute.
        std::thread::scope(|s| {
            s.spawn(|| (0..100).for_each(|_| drop(Microphone::mute(&tell))));
            s.spawn(|| (0..200).for_each(|_| tidy()));
        });
        assert!(on().unwrap() == before && !file().unwrap().exists(), "one stayed off, and nobody remembers it");
    }
}
