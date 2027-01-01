//! What plays in any app: Windows collects it for its own media keys, and tells about it.
use super::apps;
use crate::{
    draw::Picture,
    face::Act,
    now::Music,
    window::Tell,
};
use drift_common::now;
use std::{
    sync::{
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result, GUID},
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::IRandomAccessStreamReference,
    Win32::{
        Graphics::Imaging::*,
        System::{
            Com::{CoCreateInstance, IStream, CLSCTX_INPROC_SERVER},
            WinRT::CreateStreamOverRandomAccessStream,
        },
    },
};

enum What {
    /// Another app plays, or none.
    Sessions,
    Song,
    /// It plays, waits, or is at another place.
    Place,
    Press(Act),
    /// Nobody wants to know any more.
    End,
}

/// Messages about one change come in groups, and only what is true after the last one counts.
const SOON: Duration = Duration::from_millis(30);
/// Between two songs some apps are gone for a moment. Only after this time the music has ended.
const GONE: Duration = Duration::from_secs(1);

pub struct Player(Sender<What>);

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.send(What::End);
    }
}

impl Player {
    /// On a thread of its own, because an app that hangs would let the island wait.
    pub fn new(tell: Tell) -> Player {
        let (all, heard) = channel();
        let own = all.clone();
        let _ = std::thread::Builder::new().name("music".into()).spawn(move || listen(tell, own, heard));
        Player(all)
    }

    pub fn press(&self, act: Act) {
        let _ = self.0.send(What::Press(act));
    }
}

/// One app that can play, and the promise of Windows to call.
struct App {
    session: Session,
    calls: [i64; 3],
}

impl App {
    fn new(session: Session, tell: &Sender<What>) -> Result<App> {
        let say = |what: fn() -> What| {
            let tell = tell.clone();
            move || _ = tell.send(what())
        };
        let (song, state, place) = (say(|| What::Song), say(|| What::Place), say(|| What::Place));
        let calls = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| Ok(song())))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| Ok(state())))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| Ok(place())))?,
        ];
        Ok(App { session, calls })
    }

    fn plays(&self) -> bool {
        self.session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Status::Playing)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.calls[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.calls[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.calls[2]);
    }
}

fn listen(tell: Tell, own: Sender<What>, heard: Receiver<What>) {
    let Ok(manager) = Manager::RequestAsync().and_then(|m| m.join()) else { return };
    let say = |tell: Sender<What>| move || _ = tell.send(What::Sessions);
    let (one, two) = (say(own.clone()), say(own.clone()));
    let calls = (manager.SessionsChanged(&TypedEventHandler::new(move |_, _| Ok(one()))), manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| Ok(two()))));
    let (mut apps, mut last, mut id): (Vec<App>, Option<Music>, _) = (vec![], None, String::new());
    let (mut sessions, mut song, mut gone) = (true, true, None::<Instant>);
    'all: loop {
        let mut wait = if sessions || song { Some(SOON) } else { gone.map(|since| GONE.saturating_sub(since.elapsed())) };
        while let Some(what) = match wait {
            Some(time) => match heard.recv_timeout(time) {
                Ok(what) => Some(what),
                Err(RecvTimeoutError::Timeout) => None,
                Err(_) => break 'all,
            },
            None => heard.recv().ok(),
        } {
            wait = Some(SOON);
            match what {
                What::End => break 'all,
                What::Sessions => sessions = true,
                What::Song => song = true,
                What::Place => {}
                What::Press(act) => {
                    if let Some(app) = apps.first() {
                        press(&app.session, act);
                    }
                }
            }
        }
        if std::mem::take(&mut sessions) {
            let all = manager.GetSessions().map(|all| all.into_iter().collect::<Vec<_>>()).unwrap_or_default();
            apps = all.into_iter().filter_map(|s| App::new(s, &own).ok()).collect();
            // The one that the media keys would reach comes first.
            let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).unwrap_or_default();
            apps.sort_by_key(|a| a.session.SourceAppUserModelId().ok() != Some(current.clone()));
        }
        // But if that one waits while another one plays, the one that plays is heard.
        if let Some(i) = apps.iter().position(App::plays) {
            apps[..=i].rotate_right(1);
        }
        let new = apps.first().and_then(|a| Some((read(&a.session, song, last.as_ref(), &id)?, a.session.SourceAppUserModelId().ok()?.to_string())));
        song = false;
        let Some((music, from)) = new else {
            id.clear();
            if last.is_none() || gone.get_or_insert_with(Instant::now).elapsed() >= GONE {
                gone = None;
                if last.take().is_some() && !tell.tell(|core| core.now.music = None) {
                    break;
                }
            }
            continue;
        };
        (id, gone) = (from, None);
        if last.as_ref().is_some_and(|l| l.same(&music)) {
            continue; // many apps repeat every second where they are
        }
        last = Some(music.clone());
        if !tell.tell(move |core| core.now.music = Some(music)) {
            break;
        }
    }
    let _ = calls.0.map(|c| manager.RemoveSessionsChanged(c));
    let _ = calls.1.map(|c| manager.RemoveCurrentSessionChanged(c));
}

fn press(session: &Session, act: Act) {
    let done = match act {
        Act::Back => session.TrySkipPreviousAsync(),
        Act::Next => session.TrySkipNextAsync(),
        _ => session.TryTogglePlayPauseAsync(),
    };
    let _ = done.and_then(|d| d.join());
}

/// `song` says that title and picture have to be read again.
fn read(session: &Session, song: bool, last: Option<&Music>, id: &str) -> Option<Music> {
    let info = session.GetPlaybackInfo().ok()?;
    let playing = match info.PlaybackStatus().ok()? {
        Status::Playing => true,
        Status::Paused => false,
        Status::Changing => last.is_some_and(|l| l.playing),
        _ => return None, // stopped or closed
    };
    let app = session.SourceAppUserModelId().ok()?.to_string();
    let mut music = match last.filter(|_| !song && id == app) {
        Some(last) => last.clone(),
        None => {
            let about = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let title = about.Title().unwrap_or_default().to_string_lossy();
            let picture = about.Thumbnail().ok().and_then(|t| cover(&t).ok());
            let tint = picture.as_ref().map_or(0, tint);
            Music {
                // An app that says nothing about its song says at least its name.
                title: if title.trim().is_empty() { apps::name(&app).unwrap_or_else(|| "Sound".into()) } else { title },
                artist: about.Artist().unwrap_or_default().to_string_lossy(),
                picture: picture.map(Arc::new),
                tint,
                ..Music::default()
            }
        }
    };
    let time = now();
    if !playing && (music.playing || music.paused == 0) {
        music.paused = if last.is_some() { time } else { 1 }; // it was paused before the island came, so that is no news
    }
    (music.playing, music.app) = (playing, app);
    if let Ok(c) = info.Controls() {
        let both = c.IsPlayEnabled().unwrap_or(false) || c.IsPauseEnabled().unwrap_or(false);
        music.can = [c.IsPreviousEnabled().unwrap_or(false), both || c.IsPlayPauseToggleEnabled().unwrap_or(false), c.IsNextEnabled().unwrap_or(false)];
    }
    music.rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0) as f32;
    if let Ok(t) = session.GetTimelineProperties() {
        // 100 ns to ms. Windows counts its time since 1601.
        let ms = |v: i64| (v / 10_000).max(0) as u64;
        let start = t.StartTime().unwrap_or_default().Duration;
        music.length = ms(t.EndTime().unwrap_or_default().Duration - start);
        music.at = ms(t.Position().unwrap_or_default().Duration - start);
        let told = ms(t.LastUpdatedTime().unwrap_or_default().UniversalTime).saturating_sub(11_644_473_600_000);
        music.told = if told + 86_400_000 > time { told.min(time) } else { time };
        if music.length > 86_400_000 {
            music.length = 0; // a live stream
        }
    }
    Some(music)
}

/// The picture of a song in the size of the largest place where it shows, as a square.
fn cover(from: &IRandomAccessStreamReference) -> Result<Picture> {
    const SIDE: u32 = 112;
    /// No cover has more pixels. Some files are unpacked as a whole, and then each one takes 4 bytes.
    const MOST: u64 = 50_000_000;
    let stream = from.OpenReadAsync()?.join()?;
    if stream.Size()? > 20_000_000 {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = wic.CreateDecoderFromStream(&stream, std::ptr::null::<GUID>(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w as u64 * h as u64 > MOST {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        let part = SIDE as f64 / w.min(h).max(1) as f64;
        let size = |v: u32| ((v as f64 * part).round() as u32).clamp(SIDE, 8 * SIDE);
        let (w, h) = (size(w), size(h));
        let small = wic.CreateBitmapScaler()?;
        small.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let plain = wic.CreateFormatConverter()?;
        plain.Initialize(&small, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bytes = vec![0; (w * h * 4) as usize];
        plain.cast::<IWICBitmapSource>()?.CopyPixels(std::ptr::null(), w * 4, &mut bytes)?;
        let px = bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        Ok(square(&Picture { w: w as i32, h: h as i32, px }))
    }
}

/// The middle of a wide picture. One player puts its name below the cover and leaves the sides empty: that is cut off.
fn square(p: &Picture) -> Picture {
    let empty = |x: i32| (0..p.h).all(|y| p.px[(y * p.w + x) as usize] >> 24 < 8);
    let left = (0..p.w / 2).take_while(|x| empty(*x)).count() as i32;
    let right = (p.w / 2..p.w).rev().take_while(|x| empty(*x)).count() as i32;
    // An icon is empty also above: that one stays in its middle.
    let above = (0..p.w).all(|x| p.px[x as usize] >> 24 < 8);
    let (w, trimmed) = (p.w - left - right, left + right > 0 && !above);
    let side = w.min(p.h);
    let (x, y) = (left + (w - side) / 2, if trimmed { 0 } else { (p.h - side) / 2 });
    let mut to = Picture::new(side, side);
    to.lay(p, -x, -y, 1.0);
    to
}

/// The colour that is strongest in the picture, so light that it can be seen on black. 0 when all of it is grey.
fn tint(p: &Picture) -> u32 {
    let (mut sum, mut all) = ([0.0f32; 3], 0.0f32);
    for c in &p.px {
        let c = [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0);
        let strong = (c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])).powi(2);
        (0..3).for_each(|i| sum[i] += c[i] * strong);
        all += strong;
    }
    if all < p.px.len() as f32 * 0.004 {
        return 0;
    }
    let most = sum[0].max(sum[1]).max(sum[2]);
    let mut c = sum.map(|v| v / most);
    // White is added until it is six times as light as the black around it.
    while 0.2126 * c[0].powf(2.2) + 0.7152 * c[1].powf(2.2) + 0.0722 * c[2].powf(2.2) < 0.26 {
        c = c.map(|v| v + (1.0 - v) * 0.1);
    }
    c.iter().fold(255, |to, v| to << 8 | (v * 255.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::now::cover as invented;
    use windows::Storage::Streams::{InMemoryRandomAccessStream, RandomAccessStreamReference};

    #[test]
    fn a_tiny_file_with_a_giant_picture_is_not_unpacked() {
        // It says that it has 20000 by 20000 pixels.
        let file = b"\x89PNG\x0d\x0a\x1a\x0a\0\0\0\x0dIHDR\0\0N\x20\0\0N\x20\x08\0\0\0\0\xc6\x1b\x19\xe5\0\0\0\x0bIDATx\x9cc\x60\x80\x01\0\0\x0a\0\x01\x7f\x80t\x5e\0\0\0\0IEND\xaeB\x60\x82";
        let from = unsafe {
            windows::Win32::System::Com::CoIncrementMTAUsage().unwrap();
            let memory = InMemoryRandomAccessStream::new().unwrap();
            let to: IStream = CreateStreamOverRandomAccessStream(&memory).unwrap();
            to.Write(file.as_ptr() as _, file.len() as u32, None).unwrap();
            to.Commit(windows::Win32::System::Com::STGC_DEFAULT).unwrap();
            RandomAccessStreamReference::CreateFromStream(&memory).unwrap()
        };
        assert_eq!(cover(&from.cast().unwrap()).err().map(|e| e.code()), Some(windows::Win32::Foundation::E_INVALIDARG));
    }

    #[test]
    fn the_bars_get_the_colour_of_the_picture_and_can_be_seen_on_black() {
        let one = |c: u32| Picture { w: 8, h: 8, px: vec![c; 64] };
        assert_eq!(tint(&one(0xff80_8080)), 0, "grey has no colour");
        let blue = tint(&one(0xff00_0060));
        assert!(blue & 255 == 255 && blue >> 16 & 255 > 100, "a dark blue gets light: {blue:x}");
        let sunset = tint(&invented());
        assert!(sunset >> 16 & 255 > 200 && sunset & 255 < 190, "an evening sky stays warm: {sunset:x}");
    }

    #[test]
    fn a_picture_becomes_a_square() {
        let mut wide = Picture::new(30, 10);
        wide.px.fill(0xff11_1111);
        wide.px[15] = 0xffff_ffff;
        let s = square(&wide);
        assert_eq!((s.w, s.h, s.px[5]), (10, 10, 0xffff_ffff), "the middle of a film");
        let mut named = Picture::new(30, 30);
        named.round_box([4.0, 0.0, 22.0, 22.0], 0.0, 0xff22_2222);
        named.round_box([4.0, 25.0, 10.0, 3.0], 0.0, 0xffff_ffff);
        let s = square(&named);
        assert_eq!((s.w, s.h), (22, 22));
        assert!(s.px.iter().all(|c| *c == 0xff22_2222), "without the name of the player below it");
        let mut icon = Picture::new(30, 30);
        icon.round_box([3.0, 3.0, 24.0, 24.0], 12.0, 0xff22_2222);
        let s = square(&icon);
        assert!(s.w == 24 && s.px[12] >> 24 > 200 && s.px[23 * 24 + 12] >> 24 > 200 && s.px[23 * 24] == 0, "an icon is round also below");
    }
}
