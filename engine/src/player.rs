//! One wallpaper that moves: a thread that decodes or draws, and brings each picture to the screen when it is due.
use super::{
    gpu::{plug_of, Card},
    paint::Shaded,
    picture::{com, Picture},
    scene::Scene,
    video::{Fit, Frame, Look, Media, Video, SECOND},
    Show,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering::SeqCst},
        Arc,
    },
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Interface, Result as Win, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D11::*,
            DirectComposition::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        Media::MediaFoundation::*,
        System::Threading::*,
    },
};

/// What a player says by itself.
pub enum Word {
    /// The first picture is on the window.
    Ready,
    /// The last picture. The player only waits for its end after it, because its window is empty without it.
    Last(Picture),
    /// Its last picture stays until it is ended.
    Failed(String),
    /// The graphics driver was restarted. Its last picture stays as far as Windows still has it.
    Lost,
    /// Its screen hangs on another graphics card now. Its last picture stays until it is ended.
    Elsewhere,
    /// The thread is at its end and holds nothing any more: always the last word.
    Over,
}

pub struct Job {
    pub window: HWND,
    pub monitor: HMONITOR,
    pub size: (u32, u32),
    pub show: Show,
    pub place: i64,
}

struct Orders {
    playing: AtomicBool,
    rest: AtomicBool,
    over: AtomicBool,
    place: AtomicI64,
    /// Set after each change, so that nobody has to look again and again.
    wake: isize,
}

impl Orders {
    /// The canvas has to live so long, because the window is empty without it.
    fn wait_for_the_end(&self) {
        while !self.over.load(SeqCst) {
            unsafe { WaitForSingleObject(HANDLE(self.wake as _), INFINITE) };
        }
    }
}

impl Drop for Orders {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(HANDLE(self.wake as _));
        }
    }
}

pub struct Player(Arc<Orders>);

impl Player {
    pub fn start(job: Job, playing: bool, say: impl Fn(Word) + Send + 'static) -> Result<Player, String> {
        let wake = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| e.message())?.0 as isize;
        let orders = Arc::new(Orders { playing: playing.into(), rest: false.into(), over: false.into(), place: job.place.into(), wake });
        let mine = orders.clone();
        let job = Moved(job);
        let _: JoinHandle<()> = Builder::new()
            .name("wallpaper".into())
            .spawn(move || {
                com();
                if let Err(e) = Media::start().and_then(|_media| run(job.all(), &mine, &say)) {
                    say(if e.code() == DXGI_ERROR_DEVICE_REMOVED { Word::Lost } else { Word::Failed(plain(&e)) });
                }
                say(Word::Over);
            })
            .map_err(|e| e.to_string())?;
        Ok(Player(orders))
    }

    pub fn wake(&self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.0.wake as _));
        }
    }

    pub fn play(&self, on: bool) {
        self.0.playing.store(on, SeqCst);
        self.wake();
    }

    pub fn rest(&self) {
        self.0.rest.store(true, SeqCst);
        self.wake();
    }

    pub fn end(&self) {
        self.0.over.store(true, SeqCst);
        self.wake();
    }

    /// Where the picture that is on the screen stands in the video.
    pub fn place(&self) -> i64 {
        self.0.place.load(SeqCst)
    }
}

/// Handles of windows and screens may go to another thread, only the compiler does not know that.
struct Moved(Job);
unsafe impl Send for Moved {}
impl Moved {
    fn all(self) -> Job {
        self.0
    }
}

/// What a person can read when a file cannot be played.
pub fn plain(e: &Error) -> String {
    let code = e.code();
    if code == MF_E_TOPO_CODEC_NOT_FOUND || code == MF_E_INVALIDMEDIATYPE {
        "Windows has no decoder for this kind of video.".into()
    } else if code == WINCODEC_ERR_IMAGESIZEOUTOFRANGE {
        "This picture is too large. Up to 400 million pixels are possible.".into()
    } else if code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult() {
        "The file is not there any more.".into()
    } else if code.0 >> 16 == MF_E_END_OF_STREAM.0 >> 16 {
        // Any other complaint of Media Foundation.
        "This is not a video, or the file is damaged.".into()
    } else {
        format!("{} ({:#010x})", e.message().trim(), code.0)
    }
}

/// Brings a picture of the video to the size of the screen, with what this graphics card does best.
pub enum Scaler {
    Own(Shaded),
    Built(Fit),
}

impl Scaler {
    pub fn new(card: &Arc<Card>, from: &Frame, to: (u32, u32)) -> Win<Scaler> {
        if card.small {
            if let Ok(fit) = Fit::new(card, from, to) {
                return Ok(Scaler::Built(fit));
            }
        }
        Shaded::new(card, from, to).map(Scaler::Own)
    }

    pub fn draw(&self, card: &Card, from: &Frame, to: &ID3D11Texture2D) -> Win<()> {
        let _lock = card.lock();
        match self {
            Scaler::Own(s) => s.draw(card, from, to),
            Scaler::Built(f) => f.draw(from, to),
        }
    }
}

/// A film with its next picture already decoded, or the scene.
enum Source {
    Video { video: Video, scaler: Option<(Look, Scaler)>, shown: Option<Frame>, next: Option<Frame> },
    Scene { scene: Scene, shown: f64, next: f64 },
}

/// Ridgeline moves slowly, more pictures would not be seen.
const SCENE_STEP: f64 = 1.0 / 30.0;

impl Source {
    fn open(card: &Arc<Card>, job: &Job) -> Win<Source> {
        let Show::Video(file) = &job.show else {
            let t = job.place as f64 / SECOND as f64;
            return Ok(Source::Scene { scene: Scene::new(card, job.size)?, shown: t, next: t });
        };
        let mut video = Video::open(card, &file.to_string_lossy())?;
        let next = Some(video.start_at(job.place)?);
        Ok(Source::Video { video, scaler: None, shown: None, next })
    }

    /// The next picture, or the one that is on the screen once more.
    fn draw(&mut self, card: &Arc<Card>, again: bool, to: &ID3D11Texture2D, size: (u32, u32)) -> Win<()> {
        match self {
            Source::Video { scaler, shown, next, .. } => {
                let frame = if again { shown } else { next }.as_ref().ok_or(MF_E_UNEXPECTED)?;
                // Some files change their shape on the way.
                if scaler.as_ref().is_none_or(|s| s.0 != frame.look) {
                    *scaler = Some((frame.look, Scaler::new(card, frame, size)?));
                }
                scaler.as_ref().map_or(Ok(()), |s| s.1.draw(card, frame, to))
            }
            Source::Scene { scene, shown, next } => scene.draw(if again { *shown } else { *next }, None, to),
        }
    }

    /// The next picture is on the screen now. Says how many seconds it is to be seen.
    fn advance(&mut self) -> Win<f64> {
        match self {
            Source::Video { video, shown, next, .. } => {
                *shown = next.take();
                let after = video.next()?;
                let step = after.at - shown.as_ref().map_or(after.at, |s| s.at);
                *next = Some(after);
                // A damaged file must not stand still for hours.
                Ok((step as f64 / SECOND as f64).clamp(0.001, 60.0))
            }
            Source::Scene { shown, next, .. } => {
                *shown = *next;
                *next += SCENE_STEP;
                Ok(SCENE_STEP)
            }
        }
    }

    fn place(&self) -> i64 {
        match self {
            Source::Video { video, shown, .. } => shown.as_ref().map_or(0, |s| video.place(s.at)),
            Source::Scene { shown, .. } => (*shown * SECOND as f64) as i64,
        }
    }
}

/// What a window shows. A surface of Windows and no swap chain: NVIDIA's overlay takes every program that calls Present for a game, and
/// says "Press Alt+Z" on the screen seven seconds after each start.
struct Canvas {
    maker: IDCompositionDevice,
    surface: IDCompositionSurface,
    screen: HMONITOR,
    /// The plug of the screen. It says when the screen begins with its next picture.
    plug: Option<IDXGIOutput>,
    _target: IDCompositionTarget,
}

impl Canvas {
    fn new(card: &Card, job: &Job) -> Win<Canvas> {
        unsafe {
            let maker: IDCompositionDevice = DCompositionCreateDevice(&card.device.cast::<IDXGIDevice>()?)?;
            let surface = maker.CreateSurface(job.size.0, job.size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_IGNORE)?;
            let target = maker.CreateTargetForHwnd(job.window, true)?;
            let visual = maker.CreateVisual()?;
            visual.SetContent(&surface)?;
            target.SetRoot(&visual)?;
            Ok(Canvas { maker, surface, screen: job.monitor, plug: plug_of(job.monitor)?.map(|p| p.1), _target: target })
        }
    }

    fn show(&self, card: &Card, size: (u32, u32), draw: impl FnOnce(&ID3D11Texture2D) -> Win<()>) -> Win<()> {
        unsafe {
            let mut at = POINT::default();
            let to: ID3D11Texture2D = self.surface.BeginDraw(None, &mut at)?;
            let _lock = card.lock();
            if (at.x, at.y) == (0, 0) {
                draw(&to)?;
            } else {
                // Windows may put several small surfaces into one texture.
                let own = card.texture(size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
                draw(&own)?;
                card.context.CopySubresourceRegion(&to, 0, at.x as u32, at.y as u32, 0, &own, 0, None);
            }
            self.surface.EndDraw()?;
            self.maker.Commit()
        }
    }

    /// After a change Windows can have counted its screens anew, and the old numbers and plugs mean nothing any more. True: the screen hangs
    /// on another card than this one.
    fn follow(&mut self, card: &Card, window: HWND) -> bool {
        self.screen = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        let (adapter, plug) = plug_of(self.screen).ok().flatten().unzip();
        self.plug = plug;
        adapter.is_some_and(|a| card.is_better(&a))
    }

    /// Waits until the screen begins with its next picture. False when it cannot tell: a sleeping screen answers at once, some have no answer.
    fn tick(&self) -> bool {
        let begin = Instant::now();
        self.plug.as_ref().is_some_and(|p| unsafe { p.WaitForVBlank() }.is_ok()) && begin.elapsed() > Duration::from_millis(1)
    }
}

/// How often this screen is drawn in a second.
fn rate(monitor: HMONITOR) -> f64 {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let known = GetMonitorInfoW(monitor, &mut info as *mut _ as _).as_bool() && EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        // 0 and 1 mean "whatever the hardware likes".
        if known && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency as f64 } else { 60.0 }
    }
}

/// For how many pictures of the screen one picture of the film is seen, when that fits. 60 a second on a screen with 59.95 would stumble
/// every 20 seconds, so such a film runs with the screen and is a little slower. Nobody sees that, and there is no sound. 0: go by the clock.
/// WebM counts in whole milliseconds: there every picture can be one too long or too short.
fn refreshes(step: f64, rate: f64) -> u32 {
    let exact = step * rate;
    let whole = exact.round();
    let close = (exact / whole - 1.0).abs() < 0.02 || (exact - whole).abs() <= 0.001 * rate;
    if (1.0..=4.0).contains(&whole) && close { whole as u32 } else { 0 }
}

/// A timer that is exact to a millisecond without making the whole computer tick faster.
struct Timer(HANDLE);

impl Timer {
    fn new() -> Win<Timer> {
        unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0)).map(Timer) }
    }

    /// True: it is time. False: there is an order.
    fn until(&self, time: Instant, wake: HANDLE) -> bool {
        let left = time.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        unsafe {
            let due = -(left.as_nanos() as i64 / 100).max(1);
            SetWaitableTimer(self.0, &due, 0, None, None, false).is_err() || WaitForMultipleObjects(&[wake, self.0], false, INFINITE) != WAIT_OBJECT_0
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Wakes a resting player when the graphics driver was restarted. Its picture is gone then.
struct Watch(Option<(ID3D11Device4, u32)>);

impl Watch {
    fn new(card: &Card, wake: HANDLE) -> Watch {
        Watch(card.device.cast::<ID3D11Device4>().ok().and_then(|d| unsafe { d.RegisterDeviceRemovedEvent(wake) }.ok().map(|n| (d, n))))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((device, number)) = &self.0 {
            unsafe { device.UnregisterDeviceRemoved(*number) };
        }
    }
}

/// One picture of a wallpaper, made by the processor alone.
pub fn one(show: &Show, size: (u32, u32), place: i64) -> Win<Picture> {
    let _media = Media::start()?;
    let card = Arc::new(Card::none()?);
    let job = Job { window: HWND::default(), monitor: HMONITOR::default(), size, show: show.clone(), place };
    let to = card.texture(size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
    Source::open(&card, &job)?.draw(&card, false, &to, size)?;
    card.read(&to)
}

fn run(job: Job, orders: &Orders, say: &dyn Fn(Word)) -> Win<()> {
    let card = Card::of(job.monitor)?;
    let mut canvas = Canvas::new(&card, &job);
    let done = canvas.as_mut().map_err(|e| e.clone()).and_then(|c| play(&card, c, &job, orders, say));
    say(match done {
        Ok(false) => return Ok(()),
        Ok(true) => Word::Elsewhere,
        Err(e) if card.works() => Word::Failed(plain(&e)),
        // Whatever goes wrong when the driver restarts, the reason is always the same.
        Err(_) => Word::Lost,
    });
    // A person sees the last picture until the next wallpaper is there.
    orders.wait_for_the_end();
    Ok(())
}

/// True: it has to start again on another card. False: nobody needs it any more.
fn play(card: &Arc<Card>, canvas: &mut Canvas, job: &Job, orders: &Orders, say: &dyn Fn(Word)) -> Win<bool> {
    let wake = HANDLE(orders.wake as _);
    let mut source = Source::open(card, job)?;
    let timer = Timer::new()?;
    let _watch = Watch::new(card, wake);
    let (mut rate_now, mut rate_known) = (rate(job.monitor), Instant::now());
    // When the next picture should be there.
    let mut due = Instant::now();
    let (mut first, mut skipped) = (true, false);
    // How long the picture on the screen is to be seen: in seconds, and in pictures of the screen.
    let (mut step, mut count) = (0.0, 0);
    loop {
        if orders.over.load(SeqCst) {
            return Ok(false);
        }
        if !card.works() {
            return Err(DXGI_ERROR_DEVICE_REMOVED.into());
        }
        if !first && orders.rest.load(SeqCst) {
            let copy = card.texture(job.size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
            source.draw(card, true, &copy, job.size)?;
            say(Word::Last(card.read(&copy)?));
            orders.wait_for_the_end();
            return Ok(false);
        }
        if !first && !orders.playing.load(SeqCst) {
            unsafe { WaitForSingleObject(wake, INFINITE) };
            due = Instant::now();
            continue;
        }
        // Sleeps until shortly before, and then goes with the screen: so every picture stays equally long. By the clock alone it would now
        // and then come just before or just after the screen takes the next one.
        let before = Duration::from_secs_f64(if count > 0 { 0.5 } else { 0.25 } / rate_now);
        if !timer.until(due - before, wake) || !canvas.tick() && !timer.until(due, wake) {
            continue;
        }
        let now = Instant::now();
        let late = now.saturating_duration_since(due).as_secs_f64();
        // The screen is slower than the film: leave one out, but never two in a row.
        skipped = count == 0 && late > step && !skipped && !first;
        if !skipped {
            canvas.show(card, job.size, |to| source.draw(card, false, to, job.size))?;
        }
        step = source.advance()?;
        orders.place.store(source.place(), SeqCst);
        if rate_known.elapsed().as_secs() >= 5 {
            if canvas.follow(card, job.window) {
                return Ok(true);
            }
            (rate_now, rate_known) = (rate(canvas.screen), Instant::now());
        }
        count = refreshes(step, rate_now);
        // After sleep, or when the computer was busy, it goes on from now instead of running after the time.
        due = if count > 0 || late > 0.25 { now } else { due } + Duration::from_secs_f64(step);
        if first {
            first = false;
            say(Word::Ready);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_fails_keeps_the_window_until_the_next_wallpaper_is_there() {
        let window = super::super::attach::ear().unwrap();
        let job = Job { window, monitor: unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY) }, size: (64, 64), show: Show::Video("gone.mp4".into()), place: 0 };
        let (say, heard) = std::sync::mpsc::channel();
        let player = Player::start(job, true, move |w| say.send(w).unwrap()).unwrap();
        assert!(matches!(heard.recv_timeout(Duration::from_secs(20)), Ok(Word::Failed(_))));
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "its last picture is still to be seen");
        player.end();
        assert!(matches!(heard.recv_timeout(Duration::from_secs(5)), Ok(Word::Over)));
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window) };
    }

    fn film(name: &str, size: (u32, u32)) -> Job {
        com();
        let show = Show::Video(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name));
        Job { window: HWND::default(), monitor: HMONITOR::default(), size, show, place: 0 }
    }

    /// The first picture of a film on every card of this computer, and on the processor in place of one.
    fn everywhere(name: &str, size: (u32, u32)) -> Vec<Picture> {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.unwrap();
        let cards = (0..).map_while(|n| unsafe { factory.EnumAdapters(n) }.ok()).map(|a| Card::on(Some(&a)));
        let (job, _media) = (film(name, size), Media::start().unwrap());
        let one = |card: Win<Card>| {
            let card = Arc::new(card?);
            let to = card.texture(size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
            Source::open(&card, &job)?.draw(&card, false, &to, size)?;
            card.read(&to)
        };
        cards.chain([Card::none()]).map(|c| one(c).unwrap_or_else(|e| panic!("{name}: {}", plain(&e)))).collect()
    }

    #[test]
    fn a_film_that_the_processor_has_to_decode_is_seen_on_every_card() {
        for p in everywhere("mjpeg.mov", (128, 72)) {
            assert!(p.px.chunks_exact(4).all(|c| (0..3).all(|n| c[n].abs_diff(128) < 6)), "it is grey: {:?}", &p.px[..4]);
        }
    }

    #[test]
    fn a_film_shows_nothing_of_what_lies_beside_its_picture() {
        // 1080 lines are 1088 in the file. The picture of this one is grey, and the 8 lines that nobody should see are green.
        for size in [(1920, 1080), (640, 360)] {
            for p in everywhere("edge.mp4", size) {
                let wrong = p.px.chunks_exact(4).position(|c| c[0].abs_diff(c[1]).max(c[2].abs_diff(c[1])) > 2);
                assert_eq!(wrong.map(|n| n as u32 / p.w), None, "the first line with a colour, of {}", p.h);
            }
        }
    }

    #[test]
    fn a_film_has_its_true_colours_also_when_it_has_more_light_than_the_screen() {
        // The same eight colours in all films. White is a little darker in the first two, so that a lamp or the sun is still brighter than paper.
        for (name, white) in [("pq.webm", 243), ("hlg.webm", 243), ("usual.webm", 255)] {
            let colours = [[white; 3], [192, 192, 192], [128, 128, 128], [64, 64, 64], [32, 32, 32], [200, 40, 40], [40, 180, 60], [40, 60, 200]];
            for p in everywhere(name, (640, 360)) {
                let seen: Vec<_> = (0..8).map(|n| &p.px[(180 * 640 + n * 64 + 32) * 4..][..3]).map(|c| [c[2], c[1], c[0]]).collect();
                assert!(seen.iter().flatten().zip(colours.iter().flatten()).all(|(a, b)| a.abs_diff(*b) < 7), "{name}: {seen:?}");
            }
        }
    }

    #[test]
    fn a_film_of_slow_pictures_does_not_run_faster_than_it_should() {
        let (job, _media) = (film("slow.mp4", (64, 36)), Media::start().unwrap());
        let mut source = Source::open(&Arc::new(Card::none().unwrap()), &job).unwrap();
        assert_eq!((source.advance().unwrap(), source.advance().unwrap()), (2.0, 2.0), "every picture stays for two seconds");
    }

    #[test]
    fn a_film_finds_its_screen_again_when_windows_has_counted_them_anew() {
        let window = super::super::attach::ear().unwrap();
        // This number of a screen is not valid any more.
        let job = Job { window, monitor: HMONITOR(1 as _), size: (64, 64), show: Show::Ridgeline, place: 0 };
        let card = Card::of(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }).unwrap();
        let mut canvas = Canvas::new(&card, &job).unwrap();
        assert!(canvas.plug.is_none());
        assert!(!canvas.follow(&card, window), "it is on the right card");
        assert!(canvas.plug.is_some(), "without it a film stumbles, and on a fast screen it is too slow");
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window) };
    }

    #[test]
    fn a_film_that_the_processor_draws_goes_to_the_real_card_as_soon_as_that_is_there() {
        let (window, _media) = (super::super::attach::ear().unwrap(), Media::start().unwrap());
        let job = Job { window, monitor: unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }, ..film("slow.mp4", (64, 36)) };
        let orders = Arc::new(Orders { playing: true.into(), rest: false.into(), over: false.into(), place: 0.into(), wake: unsafe { CreateEventW(None, false, false, None) }.unwrap().0 as isize });
        let card = Arc::new(Card::none().unwrap());
        let mut canvas = Canvas::new(&card, &job).unwrap();
        let end = Player(orders.clone());
        std::thread::spawn(move || (std::thread::sleep(Duration::from_secs(12)), end.end()));
        assert!(play(&card, &mut canvas, &job, &orders, &|_| {}).unwrap(), "it went on for 12 seconds");
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window) };
    }

    #[test]
    fn a_film_that_counts_in_whole_milliseconds_runs_with_the_screen_too() {
        // WebM: a picture of 1/60 second is said to be 16 or 17 ms long, in turns.
        for (ms, screen, count) in [(16.0, 60.0, 1), (17.0, 60.0, 1), (16.0, 59.0, 1), (17.0, 59.0, 1), (33.0, 59.0, 2), (34.0, 60.0, 2), (8.0, 120.0, 1), (9.0, 120.0, 1), (17.0, 240.0, 4)] {
            assert_eq!(refreshes(ms / 1000.0, screen), count, "{ms} ms on {screen}");
        }
        assert_eq!((refreshes(0.040, 60.0), refreshes(0.042, 60.0), refreshes(0.017, 144.0), refreshes(0.016, 144.0)), (0, 0, 0, 0));
    }

    #[test]
    fn a_film_runs_with_the_screen_when_that_is_close_enough() {
        for (film, screen, count) in [(60.0, 60.0, 1), (60.0, 59.0, 1), (29.97, 60.0, 2), (30.0, 59.95, 2), (24.0, 48.0, 2), (30.0, 120.0, 4)] {
            assert_eq!(refreshes(1.0 / film, screen), count, "{film} on {screen}");
        }
        for (film, screen) in [(24.0, 60.0), (25.0, 60.0), (60.0, 50.0), (60.0, 144.0), (24.0, 144.0)] {
            assert_eq!(refreshes(1.0 / film, screen), 0, "{film} on {screen}");
        }
    }
}
