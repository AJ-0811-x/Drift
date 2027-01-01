//! Pictures from files and addresses: read, turned the right way and made as small as they are shown, by the decoders of Windows.
use crate::{node::Film, paint::Gpu, ui::Next};
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
};
use windows::{
    core::{w, Interface, HSTRING},
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::{
            Direct2D::ID2D1Bitmap1,
            Imaging::*,
        },
        System::Com::{CoCreateInstance, CoInitializeEx, StructuredStorage::PROPVARIANT, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
    },
};

/// More pixels than this are not a picture for a card, but a mistake or an attack.
const MOST: u64 = 400_000_000;

/// A picture in the memory: BGRA, already multiplied with its alpha.
pub(crate) struct Raw {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    /// Width by height of the whole picture. What is far outside of the box is not in the memory.
    pub shape: f32,
}

pub(crate) fn imaging() -> windows::core::Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Reads a file, or these bytes, so that it covers a box of this size and is not larger than needed.
pub(crate) fn read(file: &str, bytes: Option<Vec<u8>>, need: (u32, u32)) -> Result<Raw, String> {
    unsafe { decode(file, bytes.as_deref(), need) }.map_err(|e| e.message())
}

unsafe fn decode(file: &str, bytes: Option<&[u8]>, need: (u32, u32)) -> windows::core::Result<Raw> {
    let all = imaging()?;
    let source = match bytes {
        Some(b) => {
            let stream = all.CreateStream()?;
            stream.InitializeFromMemory(b)?;
            all.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
        }
        None => all.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?,
    };
    let frame = source.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    if w == 0 || h == 0 || w as u64 * h as u64 > MOST {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    let turn = turned(&frame);
    let aside = turn.0 & WICBitmapTransformRotate90.0 != 0; // also 270
    let need = if aside { (need.1, need.0) } else { need };
    let k = (need.0 as f32 / w as f32).max(need.1 as f32 / h as f32).min(1.0);
    let (w, h) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
    let mut picture: IWICBitmapSource = frame.cast()?;
    if k < 1.0 {
        // Straight on the frame: a JPG is then already read in half or a quarter of its size.
        let small = all.CreateBitmapScaler()?;
        small.Initialize(&picture, w, h, WICBitmapInterpolationModeFant)?;
        picture = small.cast()?;
    }
    // An upright picture in a wide card would need three times the memory for what nobody sees. A little more than the box stays, for a box that changes its shape.
    let shape = w as f32 / h as f32;
    let most = |have: u32, need: u32| have.min((need as f32 * 1.25).ceil() as u32);
    let (whole, (w, h)) = ((w, h), (most(w, need.0), most(h, need.1)));
    if whole != (w, h) {
        let cut = all.CreateBitmapClipper()?;
        cut.Initialize(&picture, &WICRect { X: ((whole.0 - w) / 2) as i32, Y: ((whole.1 - h) / 2) as i32, Width: w as i32, Height: h as i32 })?;
        picture = cut.cast()?;
    }
    let same = all.CreateFormatConverter()?;
    same.Initialize(&picture, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
    picture = same.cast()?;
    if turn != WICBitmapTransformRotate0 {
        let other = all.CreateBitmapFlipRotator()?;
        other.Initialize(&picture, turn)?;
        picture = other.cast()?;
    }
    let (w, h) = if aside { (h, w) } else { (w, h) };
    let mut px = vec![0; w as usize * h as usize * 4];
    picture.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
    Ok(Raw { w, h, px, shape: if aside { 1.0 / shape } else { shape } })
}

/// How the camera was held.
unsafe fn turned(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let mut v = PROPVARIANT::default();
    let read = frame.GetMetadataQueryReader().and_then(|q| q.GetMetadataByName(w!("System.Photo.Orientation"), &mut v));
    match read.and_then(|_| u16::try_from(&v)).unwrap_or(1) {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// So much for pictures that the page does not show now, but at most so much for all of them together. And so many films at a time.
const SPARE: usize = 4 << 20;
const ROOM: usize = 64 << 20;
const FILMS: usize = 2;
/// The mouse has to stay on a card for so long before its film is opened, or a way across the page would open all of them.
const STAY: f64 = 150.0;
const FADE: f64 = 120.0;
/// One that did not come is asked for again after so long, when something is painted: on slow internet it would stay broken for as long as it is in view.
const AGAIN: f64 = 5000.0;
/// Threads for files, and for addresses: those mostly wait for an answer.
const READERS: [usize; 2] = [2, 4];

type Need = (u32, u32);
type Fetch = fn(&str) -> Result<Vec<u8>, String>;

struct Pic {
    /// None: it cannot be read.
    bitmap: Option<ID2D1Bitmap1>,
    /// The box it was read for, and one that is as large as all boxes of the last frame that showed it.
    need: Need,
    most: Need,
    size: usize,
    shape: f32,
    /// When it was there, for its fade.
    since: f64,
    /// The number of the last frame that showed it.
    used: u64,
}

struct Job {
    file: String,
    need: Need,
}

/// What the threads that read have to do, and what they have done.
#[derive(Default)]
struct Desk {
    /// Files, and addresses. The last one is the next one: it is what a person looks at now.
    todo: Mutex<([Vec<Job>; 2], bool)>,
    more: Condvar,
    done: Mutex<Vec<(Job, Result<Raw, String>)>>,
}

/// Opened by the page's own function.
type Open = fn(&str, u32) -> Result<Box<dyn Film>, String>;

/// A film on its place.
struct Show {
    id: u64,
    file: String,
    need: u32,
    always: bool,
    film: Option<Box<dyn Film>>,
    now: Option<ID2D1Bitmap1>,
    /// When it was wanted first, when its first picture was there, and when it was not wanted any more.
    asked: f64,
    since: f64,
    gone: Option<f64>,
    used: u64,
}

/// The pictures that are in the memory of the graphics card.
#[derive(Default)]
pub(crate) struct Pics {
    ready: HashMap<String, Pic>,
    /// Reads while it paints, instead of on another thread: for a picture of a page.
    pub at_once: bool,
    desk: Arc<Desk>,
    /// Asked for, and not there yet.
    wanted: HashMap<String, (Need, u64)>,
    started: [bool; 2],
    fetch: Option<Fetch>,
    /// Tells the window that something is there.
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    shows: Vec<Show>,
    open: Option<Open>,
    frame: u64,
    /// When something in here wants to be painted again.
    pub again: Next,
    /// A film runs: its next picture can come at any time.
    pub playing: bool,
    /// One was closed, and the driver still has its memory.
    pub closed: bool,
}

fn web(file: &str) -> bool {
    file.starts_with("https://")
}

/// A box that is as wide and as high as both.
fn both(a: Need, b: Need) -> Need {
    (a.0.max(b.0), a.1.max(b.1))
}

impl Pics {
    pub fn new(fetch: Option<Fetch>, open: Option<Open>, wake: Arc<dyn Fn() + Send + Sync>) -> Pics {
        let mut pics = Pics::default();
        (pics.fetch, pics.open, pics.wake) = (fetch, open, Some(wake));
        pics
    }

    /// The picture, and how far its fade is. None: not there yet.
    pub fn get(&mut self, gpu: &Gpu, file: &str, need: Need, now: f64) -> Option<(ID2D1Bitmap1, f32)> {
        if file.is_empty() || need.0 == 0 || need.1 == 0 {
            return None;
        }
        if self.at_once {
            let old = self.ready.get(file).map_or((0, 0), |p| p.need);
            if old.0 < need.0 || old.1 < need.1 {
                let need = both(old, need);
                self.put(gpu, file, need, read(file, None, need), f64::MIN);
            }
        } else if self.ready.get(file).is_none_or(|p| p.bitmap.is_none() && now - p.since > AGAIN) {
            self.ask(file, need);
        }
        let pic = self.ready.get_mut(file)?;
        pic.most = if pic.used == self.frame { both(pic.most, need) } else { need };
        pic.used = self.frame;
        Some((pic.bitmap.clone()?, ((now - pic.since) / FADE).clamp(0.0, 1.0) as f32))
    }

    /// The longer side of a film that covers a box and looks like this picture.
    pub fn longest(&self, file: &str, need: Need) -> u32 {
        let (w, h) = (need.0 as f32, need.1 as f32);
        let shape = self.ready.get(file).filter(|p| p.bitmap.is_some()).map_or(w / h, |p| p.shape);
        w.max(h * shape).max(h.max(w / shape)).ceil() as u32
    }

    pub fn failed(&self, file: &str) -> bool {
        self.ready.get(file).is_some_and(|p| p.bitmap.is_none())
    }

    fn put(&mut self, gpu: &Gpu, file: &str, need: Need, raw: Result<Raw, String>, now: f64) {
        let (size, shape) = raw.as_ref().map_or((0, 1.0), |r| (r.px.len(), r.shape));
        let bitmap = raw.ok().and_then(|r| gpu.picture(r.w, r.h, &r.px).ok());
        // A better one of the same picture takes its place without a fade, and when there is no better one it stays.
        match self.ready.get_mut(file) {
            Some(old) if old.bitmap.is_some() => {
                old.need = need;
                if bitmap.is_some() {
                    (old.bitmap, old.size, old.shape) = (bitmap, size, shape);
                }
            }
            _ => drop(self.ready.insert(file.into(), Pic { bitmap, need, most: need, size, shape, since: now, used: self.frame })),
        }
    }

    fn ask(&mut self, file: &str, mut need: Need) {
        let frame = self.frame;
        if let Some((asked, used)) = self.wanted.get_mut(file) {
            *used = frame;
            need = both(*asked, need);
            if *asked == need {
                return;
            }
        }
        self.wanted.insert(file.into(), (need, frame));
        let kind = web(file) as usize;
        self.desk.todo.lock().unwrap().0[kind].push(Job { file: file.into(), need });
        self.desk.more.notify_all();
        if !std::mem::replace(&mut self.started[kind], true) {
            for _ in 0..READERS[kind] {
                let (desk, fetch, wake) = (self.desk.clone(), self.fetch, self.wake.clone());
                let _ = std::thread::Builder::new().name("pictures".into()).spawn(move || work(&desk, kind, fetch, wake));
            }
        }
    }

    /// True: a picture or a film has something new.
    pub fn poll(&mut self, gpu: &Gpu, now: f64) -> bool {
        let mut new = match self.again {
            Next::Now => true,
            Next::At(t) => now >= t,
            Next::Never => false,
        };
        let done = std::mem::take(&mut *self.desk.done.lock().unwrap());
        for (job, raw) in done {
            self.wanted.remove(&job.file);
            self.put(gpu, &job.file, job.need, raw, now);
            new = true;
        }
        for s in &mut self.shows {
            let Some(t) = s.film.as_mut().and_then(|f| f.frame(&gpu.d3d)) else { continue };
            if let Ok(b) = gpu.wrap(&t) {
                if s.now.replace(b).is_none() {
                    s.since = now;
                }
                new = true;
            }
        }
        new
    }

    pub fn begin(&mut self) {
        self.frame += 1;
    }

    /// The film at this place, when it already has a picture, and how strong it is.
    pub fn film(&mut self, id: u64, file: &str, always: bool, need: u32, now: f64) -> Option<(ID2D1Bitmap1, f32)> {
        self.open?;
        let frame = self.frame;
        let n = self.shows.iter().position(|s| s.id == id && s.file == file).unwrap_or_else(|| {
            self.shows.push(Show { id, file: file.into(), need, always, film: None, now: None, asked: now, since: now, gone: None, used: frame });
            self.shows.len() - 1
        });
        let s = &mut self.shows[n];
        (s.used, s.always, s.gone) = (frame, always, None);
        if s.need > 0 && (s.film.is_none() || need as f32 > s.need as f32 * 1.2) {
            (s.need, s.film) = (need, None); // in a much larger box it is opened again, or it would not be sharp
        }
        Some((s.now.clone()?, ((now - s.since) / FADE).clamp(0.0, 1.0) as f32))
    }

    /// The last picture of a film that is not wanted any more, while it goes away.
    pub fn after(&self, id: u64, file: &str, now: f64) -> Option<(ID2D1Bitmap1, f32)> {
        let s = self.shows.iter().find(|s| s.id == id && s.file == file)?;
        Some((s.now.clone()?, 1.0 - ((now - s.gone.unwrap_or(now)) / FADE).clamp(0.0, 1.0) as f32))
    }

    /// After a frame: forgets what nobody looks at, starts and stops films.
    pub fn end(&mut self, now: f64) {
        let frame = self.frame;
        // A card that is a little larger now keeps its picture: nobody sees a fifth, and while a window is resized it would be read again and again.
        // One that was open, and is only a small card now, gives its memory back.
        let other = |p: &Pic| p.used == frame && p.bitmap.as_ref().is_some_and(|b| {
            let (s, most, need) = (unsafe { b.GetPixelSize() }, (p.most.0 as f32, p.most.1 as f32), (p.need.0 as f32, p.need.1 as f32));
            // when it is smaller than the box it was read for, there is no larger one
            (most.0 > need.0 * 1.2 || most.1 > need.1 * 1.2) && s.width >= p.need.0 && s.height >= p.need.1 || need.0 > most.0 * 1.5 && need.1 > most.1 * 1.5
        });
        if !self.at_once {
            let all: Vec<_> = self.ready.iter().filter(|(f, p)| other(p) && (!web(f) || p.need.0 < p.most.0 || p.need.1 < p.most.1)).map(|(f, p)| (f.clone(), p.most)).collect();
            all.into_iter().for_each(|(f, most)| self.ask(&f, most));
        }
        // What has scrolled away while it waited does not have to be read.
        let gone: Vec<String> = self.wanted.iter().filter(|(_, w)| w.1 < frame).map(|(f, _)| f.clone()).collect();
        if !gone.is_empty() {
            let mut todo = self.desk.todo.lock().unwrap();
            for list in &mut todo.0 {
                list.retain(|j| {
                    let stays = !gone.contains(&j.file);
                    if !stays {
                        self.wanted.remove(&j.file);
                    }
                    stays
                });
            }
        }
        // One that failed gets a new chance when it comes into view again.
        self.ready.retain(|_, p| p.bitmap.is_some() || p.used == frame);
        let sum = |all: bool| self.ready.values().filter(|p| all || p.used == frame).map(|p| p.size).sum::<usize>();
        let (mut all, room) = (sum(true), (sum(false) + SPARE).min(ROOM));
        while all > room {
            let Some(old) = self.ready.iter().filter(|(_, p)| p.used < frame).min_by_key(|(_, p)| p.used).map(|(f, _)| f.clone()) else { break };
            all -= self.ready.remove(&old).map_or(0, |p| p.size);
        }

        let mut next = if self.ready.values().any(|p| p.used == frame && now - p.since < FADE) { now } else { f64::INFINITY };
        for s in self.shows.iter_mut().filter(|s| s.used < frame && s.gone.is_none()) {
            (s.gone, s.film) = (Some(now), None);
        }
        self.shows.retain(|s| s.gone.map_or(true, |g| s.now.is_some() && now - g < FADE));
        // Those that always play come first, then the one that the mouse came to last.
        let mut order: Vec<usize> = (0..self.shows.len()).filter(|n| self.shows[*n].gone.is_none()).collect();
        order.sort_by(|a, b| { let (a, b) = (&self.shows[*a], &self.shows[*b]); b.always.cmp(&a.always).then(b.asked.total_cmp(&a.asked)) });
        for (n, at) in order.into_iter().enumerate() {
            let s = &mut self.shows[at];
            if n >= FILMS {
                s.film = None;
            } else if s.film.is_none() && s.need > 0 {
                if !s.always && now < s.asked + STAY {
                    next = next.min(s.asked + STAY);
                    continue;
                }
                s.film = self.open.and_then(|open| open(&s.file, s.need).ok());
                match &mut s.film {
                    Some(f) => f.play(true),
                    None => s.need = 0, // it does not open, and it will not the next time
                }
            }
        }
        let playing = self.shows.iter().any(|s| s.film.is_some());
        self.closed |= self.playing && !playing;
        self.playing = playing;
        if self.shows.iter().any(|s| s.gone.is_some() || s.now.is_some() && now - s.since < FADE) {
            next = now;
        }
        self.again = match next {
            n if n <= now => Next::Now,
            f64::INFINITY => Next::Never,
            n => Next::At(n),
        };
    }

    /// The graphics card has forgotten everything. The pictures come again by themselves.
    pub fn lost(&mut self) {
        self.ready.clear();
        self.sleep();
    }

    /// Nobody looks at the window: films cost nothing then.
    pub fn sleep(&mut self) {
        self.shows.clear();
        self.closed |= self.playing;
        (self.playing, self.again) = (false, Next::Never);
    }
}

impl Drop for Pics {
    fn drop(&mut self) {
        self.desk.todo.lock().unwrap().1 = true;
        self.desk.more.notify_all();
    }
}

/// One of the threads that read pictures.
fn work(desk: &Desk, kind: usize, fetch: Option<Fetch>, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    loop {
        let job = {
            let mut todo = desk.todo.lock().unwrap();
            loop {
                if todo.1 {
                    return;
                }
                if let Some(job) = todo.0[kind].pop() {
                    // The same picture for a smaller box is not needed any more.
                    todo.0[kind].retain(|j| j.file != job.file);
                    break job;
                }
                todo = desk.more.wait(todo).unwrap();
            }
        };
        let raw = if kind == 0 { read(&job.file, None, job.need) } else { fetch.ok_or("no way to get it".into()).and_then(|f| f(&job.file)).and_then(|b| read("", Some(b), job.need)) };
        desk.done.lock().unwrap().push((job, raw));
        if let Some(wake) = &wake {
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
    use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};

    #[test]
    fn a_film_rests_while_another_window_is_in_front() {
        use crate::{node::*, paint::{Paint, Skin}, text::Fonts, ui::{unfold, Ui}};
        struct Dark;
        impl Film for Dark {
            fn frame(&mut self, _: &ID3D11Device) -> Option<ID3D11Texture2D> {
                None
            }
            fn size(&self) -> Option<(u32, u32)> {
                None
            }
            fn play(&mut self, _: bool) {}
        }
        let (mut gpu, mut pics) = (Gpu::new().unwrap(), Pics::new(None, Some(|_, _| Ok(Box::new(Dark))), nobody()));
        let mut ui = Ui::new(std::rc::Rc::new(Fonts::new().unwrap()), 1.0);
        let (items, sheets, ..) = unfold(Scene::<i32> { body: pile([film("", "a", Play::Always)]), layers: vec![], keys: vec![] });
        ui.show(items, sheets, (100.0, 100.0));
        let target = gpu.bitmap(100, 100, None, windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS_TARGET).unwrap();
        unsafe { gpu.dc.SetTarget(&target) };
        let mut plays = |front: bool| {
            ui.front = front;
            unsafe { gpu.dc.BeginDraw() };
            Paint { gpu: &mut gpu, pics: &mut pics, ui: &ui, skin: Skin::of(Colours::Dark) }.all();
            unsafe { gpu.dc.EndDraw(None, None) }.unwrap();
            pics.end(ui.now);
            pics.playing
        };
        assert!(plays(true));
        assert!(!plays(false), "nobody decodes it now");
        assert!(plays(true), "it goes on when the window is in front again");
    }

    const SKY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../design/img/sky.jpg");

    fn nobody() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| ())
    }

    #[test]
    fn a_picture_covers_its_box_and_what_is_far_outside_of_it_is_not_kept() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let wide = read(SKY, None, (320, 200)).unwrap();
        assert_eq!((wide.w, wide.h), (379, 200), "all of it, because not much is outside");
        let tall = read(SKY, None, (100, 250)).unwrap();
        assert_eq!((tall.w, tall.h, tall.px.len()), (125, 250, 125 * 250 * 4));
        assert!((tall.shape - wide.w as f32 / wide.h as f32).abs() < 0.02, "but it is known how wide the whole one is");
        assert!(read("C:/no/such file.jpg", None, (10, 10)).is_err() && read("", Some(vec![1, 2, 3]), (10, 10)).is_err());
    }

    #[test]
    fn a_picture_in_two_boxes_is_read_for_both_and_then_never_again() {
        static READS: AtomicI32 = AtomicI32::new(0);
        fn fetch(_: &str) -> Result<Vec<u8>, String> {
            READS.fetch_add(1, SeqCst);
            std::fs::read(SKY).map_err(|e| e.to_string())
        }
        let (gpu, mut pics, mut now) = (Gpu::new().unwrap(), Pics::new(Some(fetch), None, nobody()), 0.0);
        let mut run = |pics: &mut Pics, file: &str, boxes: &[Need]| {
            for _ in 0..60 {
                now += 10.0;
                pics.poll(&gpu, now);
                pics.begin();
                boxes.iter().for_each(|b| drop(pics.get(&gpu, file, *b, now)));
                pics.end(now);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        run(&mut pics, "https://a", &[(300, 190), (100, 250)]);
        let reads = READS.load(SeqCst);
        assert_eq!(pics.ready["https://a"].need, (300, 250));
        run(&mut pics, "https://a", &[(300, 190), (100, 250)]);
        run(&mut pics, "https://a", &[(60, 40)]);
        assert_eq!(READS.load(SeqCst), reads, "also a smaller one is not fetched from the internet again");
        assert!(reads <= 2);

        run(&mut pics, SKY, &[(300, 190)]);
        run(&mut pics, SKY, &[(300, 190), (1200, 700)]);
        assert_eq!(pics.ready[SKY].need, (1200, 700), "it was opened");
        run(&mut pics, SKY, &[(300, 190)]);
        assert_eq!(pics.ready[SKY].need, (300, 190), "and closed: a file gives its memory back");
        run(&mut pics, "https://b", &[(300, 190)]);
        assert!(!pics.failed("https://b"));
    }

    #[test]
    fn a_picture_that_did_not_come_is_asked_for_again_while_it_is_looked_at() {
        static READS: AtomicI32 = AtomicI32::new(0);
        fn fetch(_: &str) -> Result<Vec<u8>, String> {
            if READS.fetch_add(1, SeqCst) == 0 { Err("the connection was cut".into()) } else { std::fs::read(SKY).map_err(|e| e.to_string()) }
        }
        let (gpu, mut pics) = (Gpu::new().unwrap(), Pics::new(Some(fetch), None, nobody()));
        let mut look = |from: f64| {
            for n in 0..40 {
                let now = from + n as f64 * 10.0;
                pics.poll(&gpu, now);
                pics.begin();
                let _ = pics.get(&gpu, "https://a", (300, 190), now);
                pics.end(now);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            pics.failed("https://a")
        };
        assert!(look(0.0));
        assert_eq!(READS.load(SeqCst), 1, "not again and again");
        assert!(!look(6000.0), "the connection is back, and nobody has to scroll for the picture");
    }

    #[test]
    fn pictures_that_nobody_looks_at_go_when_there_are_too_many() {
        let (gpu, mut pics) = (Gpu::new().unwrap(), Pics::new(None, None, nobody()));
        for n in 0..40 {
            pics.begin();
            pics.put(&gpu, &n.to_string(), (512, 512), Ok(Raw { w: 512, h: 512, px: vec![0; 1 << 20], shape: 1.0 }), 0.0);
            let _ = pics.get(&gpu, "0", (512, 512), 0.0);
            pics.end(0.0);
        }
        let mut left: Vec<u32> = pics.ready.keys().map(|k| k.parse().unwrap()).collect();
        left.sort();
        assert_eq!(left, [0, 35, 36, 37, 38, 39], "the two of the last frame, and 4 MB of the ones before");
    }

    #[test]
    fn at_most_two_films_play_and_only_where_the_mouse_stays() {
        static OPEN: AtomicI32 = AtomicI32::new(0);
        static BROKEN: AtomicI32 = AtomicI32::new(0);
        struct Fake;
        impl Film for Fake {
            fn frame(&mut self, device: &ID3D11Device) -> Option<ID3D11Texture2D> {
                let how = D3D11_TEXTURE2D_DESC { Width: 4, Height: 4, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
                let mut t = None;
                unsafe { device.CreateTexture2D(&how, None, Some(&mut t)) }.unwrap();
                t
            }
            fn size(&self) -> Option<(u32, u32)> {
                None
            }
            fn play(&mut self, _: bool) {}
        }
        impl Drop for Fake {
            fn drop(&mut self) {
                OPEN.fetch_sub(1, SeqCst);
            }
        }
        fn open(file: &str, _: u32) -> Result<Box<dyn Film>, String> {
            if file == "broken" {
                BROKEN.fetch_add(1, SeqCst);
                return Err("no film".into());
            }
            OPEN.fetch_add(1, SeqCst);
            Ok(Box::new(Fake))
        }
        let (gpu, mut pics, mut now) = (Gpu::new().unwrap(), Pics::new(None, Some(open), nobody()), 0.0);
        // For so long these films are wanted. How many are open then, and how strong the last one is.
        let mut run = |ms: u32, films: &[(&str, bool)]| {
            let mut last = None;
            for _ in 0..ms / 10 {
                now += 10.0;
                pics.poll(&gpu, now);
                pics.begin();
                last = films.iter().enumerate().map(|(n, f)| pics.film(n as u64, f.0, f.1, 300, now).map(|f| f.1)).last().flatten();
                pics.end(now);
            }
            (OPEN.load(SeqCst), last)
        };
        assert_eq!(run(140, &[("a", false)]), (0, None), "the mouse only goes across it");
        assert_eq!(run(50, &[]), (0, None));
        assert_eq!(run(400, &[("a", false)]), (1, Some(1.0)));
        assert_eq!(run(400, &[("a", false), ("b", true), ("c", true)]).0, 2);
        assert_eq!(run(400, &[("a", false), ("b", false), ("c", true)]).0, 2);
        assert_eq!(run(400, &[("broken", false)]), (0, None));
        assert_eq!(BROKEN.load(SeqCst), 1, "it is not tried again and again");
        assert_eq!(run(400, &[]).0, 0);
        run(400, &[("a", true)]);
        assert!(pics.closed, "since the first one");
        pics.closed = false;
        pics.sleep();
        assert_eq!((OPEN.load(SeqCst), pics.playing, pics.closed), (0, false, true), "nobody looks at the window");
    }
}
