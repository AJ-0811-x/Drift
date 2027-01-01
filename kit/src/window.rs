//! A real window: from the messages of Windows to `Ui`, and from `Ui` to the screen. It draws only when something changed, in step with the screen.
use crate::{
    lay::Rect,
    node::*,
    paint::{contrast, plain_format, Gpu, Paint, Skin},
    pics::Pics,
    text::Fonts,
    tree::{Change, Item, Voice},
    uia::Reader,
    ui::{unfold, Ask, Next, Say, Sheet, Ui},
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};
use windows_numerics::Matrix3x2;
use windows::{
    core::{w, Interface, Result, BOOL, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::D2D_RECT_F, *},
            Direct3D11::{ID3D11Device, ID3D11Device4, ID3D11Query, D3D11_QUERY_DESC, D3D11_QUERY_EVENT},
            DirectComposition::*,
            Dwm::*,
            Dxgi::{Common::*, IDXGIDevice, IDXGIDevice3, IDXGISurface},
            Gdi::*,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Memory::*,
            Ole::CF_UNICODETEXT,
            Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
            Threading::{CreateEventW, RegisterWaitForSingleObject, UnregisterWaitEx, INFINITE, WT_EXECUTEONLYONCE},
        },
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::*,
        },
    },
};

/// Something was sent to the page; a picture is there; a screen reader wants something.
const POST: u32 = WM_APP;
const PICTURE: u32 = WM_APP + 1;
const LOST: u32 = WM_APP + 3;
pub(crate) const READER: u32 = WM_APP + 2;
/// The next frame, and the next message of `Win::after`.
const FRAME: usize = 1;
const CLOCK: usize = 2;
/// Nothing has moved for a moment.
const REST: usize = 3;
/// The graphics card is kept awake: so often, and so long after the last picture, in ms. With 190 ms between two jobs it stays awake, with 250 it does not.
const AWAKE: usize = 4;
const NUDGE: u32 = 100;
const STAY: f64 = 10_000.0;
/// The upper part of the page that moves the window, where nothing can be pressed.
const TITLE: f32 = 44.0;

/// What the window asks its page. Only this knows the type of the messages, so everything else in here is compiled once.
trait Host {
    fn view(&mut self, width: f32, height: f32) -> (Vec<Item>, Vec<Sheet>, Vec<Key>);
    fn hear(&mut self, says: Vec<Say>, shell: &Shell);
    /// What other threads and clocks have sent. False: nothing.
    fn post(&mut self, shell: &Shell) -> bool;
}

type Inbox<M> = Arc<Mutex<Vec<M>>>;

struct Pages<P: Page> {
    page: P,
    voices: Vec<Voice<P::Msg>>,
    closes: Vec<Option<P::Msg>>,
    keys: Vec<P::Msg>,
    inbox: Inbox<P::Msg>,
    clocks: Vec<(f64, P::Msg)>,
}

impl<P: Page> Pages<P> {
    fn words(&self, say: Say) -> Option<P::Msg> {
        let change = |i: usize| self.voices.get(i).map(|v| &v.change);
        match say {
            Say::Press(i) => self.voices.get(i)?.press.clone(),
            Say::Menu(i) => self.voices.get(i)?.menu.clone(),
            Say::Close(n) => self.closes.get(n)?.clone(),
            Say::Key(n) => self.keys.get(n).cloned(),
            Say::End(i) => if let Change::End(m) = change(i)? { Some(m.clone()) } else { None },
            Say::Bool(i, v) => if let Change::Bool(f) = change(i)? { Some(f(v)) } else { None },
            Say::Part(i, v) => if let Change::Part(f) = change(i)? { Some(f(v)) } else { None },
            Say::Which(i, v) => if let Change::Which(f) = change(i)? { Some(f(v)) } else { None },
            Say::Text(i, v) => if let Change::Text(f, _) = change(i)? { Some(f(v)) } else { None },
            Say::Enter(i) => if let Change::Text(_, enter) = change(i)? { enter.clone() } else { None },
        }
    }

    fn tell(&mut self, all: Vec<P::Msg>, shell: &Shell) {
        for m in all {
            self.page.update(m, &mut Hand { shell, inbox: &self.inbox, clocks: &mut self.clocks });
        }
    }
}

impl<P: Page> Host for Pages<P> {
    fn view(&mut self, width: f32, height: f32) -> (Vec<Item>, Vec<Sheet>, Vec<Key>) {
        let (items, sheets, voices, closes, keys) = unfold(self.page.view(width, height));
        (self.voices, self.closes) = (voices, closes);
        let (keys, words) = keys.into_iter().unzip();
        self.keys = words;
        (items, sheets, keys)
    }

    fn hear(&mut self, says: Vec<Say>, shell: &Shell) {
        // All of them belong to the view that is there now.
        let all = says.into_iter().filter_map(|s| self.words(s)).collect();
        self.tell(all, shell);
    }

    fn post(&mut self, shell: &Shell) -> bool {
        let now = shell.now();
        let mut all = std::mem::take(&mut *self.inbox.lock().unwrap());
        self.clocks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let due = self.clocks.iter().take_while(|c| c.0 <= now + 1.0).count();
        all.extend(self.clocks.drain(..due).map(|c| c.1));
        let any = !all.is_empty();
        self.tell(all, shell);
        match self.clocks.iter().map(|c| c.0).min_by(f64::total_cmp) {
            Some(t) => shell.wake_at(CLOCK, t),
            None => unsafe { drop(KillTimer(Some(shell.window.get()), CLOCK)) },
        }
        any
    }
}

/// What a page can do with its window.
struct Hand<'a, M> {
    shell: &'a Shell,
    inbox: &'a Inbox<M>,
    clocks: &'a mut Vec<(f64, M)>,
}

impl<M: Msg> Win<M> for Hand<'_, M> {
    fn sender(&self) -> Sender<M> {
        let (inbox, wake) = (self.inbox.clone(), self.shell.waker(POST));
        Sender(Arc::new(move |m| {
            inbox.lock().unwrap().push(m);
            wake();
        }))
    }
    fn after(&mut self, milliseconds: u32, msg: M) {
        self.clocks.push((self.shell.now() + milliseconds as f64, msg));
        let first = self.clocks.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
        self.shell.wake_at(CLOCK, first);
    }
    fn focus(&mut self, key: &str) {
        self.shell.ui.borrow_mut().wish_focus = Some(key.into());
    }
    fn reveal(&mut self, key: &str) {
        self.shell.ui.borrow_mut().wish_reveal = Some(key.into());
    }
    fn pick_file(&mut self, kinds: &str, endings: &[&str]) -> Option<PathBuf> {
        pick(self.shell.window.get(), Some((kinds, endings))).ok()
    }
    fn pick_folder(&mut self) -> Option<PathBuf> {
        pick(self.shell.window.get(), None).ok()
    }
    fn focused(&self) -> String {
        self.shell.ui.borrow().focused()
    }
    fn hovers(&self, key: &str) -> bool {
        self.shell.ui.borrow().hovers(key)
    }
    fn say(&mut self, text: &str) {
        self.shell.reader.say(text);
    }
    fn front(&mut self) {
        let window = self.shell.window.get();
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
    fn close(&mut self) {
        unsafe { drop(PostMessageW(Some(self.shell.window.get()), WM_CLOSE, WPARAM(0), LPARAM(0))) };
    }
}

/// The window of Windows for choosing a file, or without `files` a folder. It has its own loop of messages: our window only draws itself again meanwhile.
fn pick(owner: HWND, files: Option<(&str, &[&str])>) -> Result<PathBuf> {
    unsafe {
        let ask: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        if let Some((kinds, endings)) = files {
            let (name, all) = (HSTRING::from(kinds), HSTRING::from(endings.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")));
            ask.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(all.as_ptr()) }])?;
        }
        ask.SetOptions(ask.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | if files.is_some() { FOS_FILEMUSTEXIST } else { FOS_PICKFOLDERS })?;
        ask.Show(Some(owner))?;
        let name = ask.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let file = PathBuf::from(HSTRING::from_wide(name.as_wide()).to_os_string());
        CoTaskMemFree(Some(name.as_ptr() as _));
        Ok(file)
    }
}

/// The picture of the window. It is a surface of the compositor and not a swap chain: when the screen hangs on another graphics card than the one that
/// paints, a swap chain loads the driver of that card too, and that is 65 MB and half a second.
struct Screen {
    gpu: Gpu,
    compositor: IDCompositionDevice,
    _target: IDCompositionTarget,
    /// The colour of the page, for what is not painted yet while the window grows. The picture lies on it.
    ground: IDCompositionVisual,
    picture: IDCompositionVisual,
    surface: Option<IDCompositionSurface>,
    size: (u32, u32),
    waited: bool,
    /// The smallest work for the card.
    nothing: Option<ID3D11Query>,
    _alarm: Option<Alarm>,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Rings when the graphics card has forgotten everything, for example because of a new driver. Without it a window that nobody touches would stay empty.
struct Alarm {
    event: HANDLE,
    wait: HANDLE,
    wake: *mut Wake,
}

impl Alarm {
    unsafe fn new(d3d: &ID3D11Device, wake: Wake) -> Result<Alarm> {
        unsafe extern "system" fn ring(wake: *mut std::ffi::c_void, _: bool) {
            (*(wake as *const Wake))();
        }
        let mut a = Alarm { event: CreateEventW(None, true, false, None)?, wait: HANDLE::default(), wake: Box::into_raw(Box::new(wake)) };
        d3d.cast::<ID3D11Device4>()?.RegisterDeviceRemovedEvent(a.event)?;
        RegisterWaitForSingleObject(&mut a.wait, a.event, Some(ring), Some(a.wake as _), INFINITE, WT_EXECUTEONLYONCE)?;
        Ok(a)
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        unsafe {
            if !self.wait.is_invalid() {
                let _ = UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE)); // comes back when it does not ring any more
            }
            let _ = CloseHandle(self.event);
            drop(Box::from_raw(self.wake));
        }
    }
}

impl Screen {
    fn new(window: HWND, lost: Wake) -> Result<Screen> {
        unsafe {
            let gpu = Gpu::new()?;
            let compositor: IDCompositionDevice = DCompositionCreateDevice(&gpu.d3d.cast::<IDXGIDevice>()?)?;
            let target = compositor.CreateTargetForHwnd(window, true)?;
            let (root, ground, picture) = (compositor.CreateVisual()?, compositor.CreateVisual()?, compositor.CreateVisual()?);
            ground.SetTransform2(&Matrix3x2 { M11: 4096.0, M12: 0.0, M21: 0.0, M22: 4096.0, M31: 0.0, M32: 0.0 })?;
            root.AddVisual(&ground, false, None)?;
            root.AddVisual(&picture, true, &ground)?;
            target.SetRoot(&root)?;
            let _alarm = Alarm::new(&gpu.d3d, lost).ok();
            let mut nothing = None;
            let _ = gpu.d3d.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut nothing));
            Ok(Screen { gpu, compositor, _target: target, ground, picture, surface: None, size: (0, 0), waited: true, nothing, _alarm })
        }
    }

    /// Until the last picture is with the compositor, so that the next one shows what is true as late as possible.
    fn wait(&mut self) {
        if !std::mem::replace(&mut self.waited, true) {
            let _ = unsafe { self.compositor.WaitForCommitCompletion() };
        }
    }

    /// A graphics card that no screen hangs on goes to sleep right after its last work, and takes nothing new for 0.7 s then: a click in that time was seen up
    /// to half a second late. Only work that comes often enough keeps it awake. A single job in the pause sends it to sleep once more.
    fn nudge(&self) {
        if let (Ok(cx), Some(nothing)) = (unsafe { self.gpu.d3d.GetImmediateContext() }, &self.nothing) {
            unsafe { (cx.End(nothing), cx.Flush()) };
        }
    }

    /// The driver keeps the memory of a closed film, up to 250 MB, until it is told that nobody needs it.
    /// The next picture after that can take half a second, so this is only for a window where nothing moves any more.
    fn trim(&self) {
        if let (Ok(cx), Ok(d)) = (unsafe { self.gpu.d3d.GetImmediateContext() }, self.gpu.d3d.cast::<IDXGIDevice3>()) {
            unsafe { (cx.Flush(), d.Trim()) };
        }
    }

    fn draw(&mut self, ui: &Ui, pics: &mut Pics, skin: Skin) -> Result<()> {
        let size = (ui.size.0 as u32, ui.size.1 as u32);
        unsafe {
            if self.surface.is_none() {
                let small = self.compositor.CreateSurface(4, 4, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_IGNORE)?;
                self.paint(&small, (4, 4), |gpu| gpu.dc.Clear(Some(&skin.page)))?;
                self.ground.SetContent(&small)?;
            }
            let surface = match self.surface.take().filter(|_| self.size == size) {
                Some(s) => s,
                None => self.compositor.CreateSurface(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_IGNORE)?,
            };
            self.paint(&surface, size, |gpu| Paint { gpu, pics, ui, skin }.all())?;
            #[cfg(feature = "trace")]
            if std::env::var_os("DRIFT_KIT_HIDDEN").is_some() {
                // The time until the picture is really finished.
                use windows::Win32::Graphics::Direct3D11::*;
                let mut q = None;
                self.gpu.d3d.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q))?;
                let (q, cx) = (q.unwrap(), self.gpu.d3d.GetImmediateContext()?);
                cx.End(&q);
                let mut done = BOOL(0);
                while cx.GetData(&q, Some(&mut done as *mut _ as _), 4, 0).is_err() || !done.as_bool() {
                    std::thread::yield_now();
                }
            }
            self.picture.SetContent(&surface)?;
            (self.surface, self.size, self.waited) = (Some(surface), size, false);
            self.compositor.Commit()
        }
    }

    /// The compositor says where in its memory the new picture has its place.
    unsafe fn paint(&mut self, to: &IDCompositionSurface, size: (u32, u32), what: impl FnOnce(&mut Gpu)) -> Result<()> {
        let mut at = POINT::default();
        let place: IDXGISurface = to.BeginDraw(None, &mut at)?;
        let how = D2D1_BITMAP_PROPERTIES1 { bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, ..plain_format() };
        let target = self.gpu.dc.CreateBitmapFromDxgiSurface(&place, Some(&how));
        let done = target.and_then(|target| {
            let dc = self.gpu.dc.clone();
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: at.x as f32, M32: at.y as f32 });
            dc.PushAxisAlignedClip(&D2D_RECT_F { left: 0.0, top: 0.0, right: size.0 as f32, bottom: size.1 as f32 }, D2D1_ANTIALIAS_MODE_ALIASED);
            what(&mut self.gpu);
            dc.PopAxisAlignedClip();
            let done = dc.EndDraw(None, None);
            dc.SetTarget(None);
            done
        });
        to.EndDraw().and(done)
    }
}

/// Where the last click was, when, and the how many-th in a row it was.
#[derive(Clone, Copy, Default)]
struct Click {
    at: (i32, i32),
    time: i32,
    n: u32,
}

/// The window. Each message borrows what it needs only for a moment: some calls into Windows send the next message before they come back.
pub(crate) struct Shell {
    pub window: Cell<HWND>,
    min: (f32, f32),
    remember: Option<PathBuf>,
    start: Instant,
    pub ui: RefCell<Ui>,
    pics: RefCell<Pics>,
    screen: RefCell<Option<Screen>>,
    /// Not there while the page is busy with an answer.
    host: RefCell<Option<Box<dyn Host>>>,
    /// Something was sent to the page while it was busy.
    late: Cell<bool>,
    pub reader: Reader,
    /// False when the window is gone: then nothing is sent to it any more.
    alive: Arc<AtomicBool>,
    /// The page has to say again what is there.
    stale: Cell<bool>,
    skin: Cell<Skin>,
    /// The place of the window when it is neither large nor small.
    place: Cell<RECT>,
    /// The graphics card stays awake until then. 0: it may sleep.
    awake: Cell<f64>,
    click: Cell<Click>,
    letting_go: Cell<bool>,
    /// A letter that comes now belongs to the field, because the field was already there when its key went down.
    typing: Cell<bool>,
    /// An input method of the language may help.
    ime: Cell<bool>,
    /// The first half of a letter that has two.
    half: Cell<u16>,
}

impl Shell {
    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    fn waker(&self, what: u32) -> Arc<dyn Fn() + Send + Sync> {
        let (window, alive) = (self.window.get().0 as isize, self.alive.clone());
        Arc::new(move || {
            if alive.load(Ordering::SeqCst) {
                unsafe { drop(PostMessageW(Some(HWND(window as _)), what, WPARAM(0), LPARAM(0))) };
            }
        })
    }

    fn wake_at(&self, which: usize, time: f64) {
        unsafe { SetTimer(Some(self.window.get()), which, (time - self.now()).clamp(1.0, 1e9).ceil() as u32, None) };
    }

    /// Asks for a frame. It comes when no other message waits.
    fn again(&self) {
        let _ = unsafe { InvalidateRect(Some(self.window.get()), None, false) };
    }

    /// Something that a person did.
    fn act<T>(&self, f: impl FnOnce(&mut Ui) -> T) -> T {
        let done = {
            let mut ui = self.ui.borrow_mut();
            ui.now = self.now();
            f(&mut ui)
        };
        self.settle();
        self.again();
        done
    }

    /// Tells the page what happened, and asks it what is there now, until nobody has anything to say.
    fn settle(&self) {
        // A page that answers every answer with a new one must not stop the window.
        for _ in 0..10 {
            let (says, asks) = {
                let mut ui = self.ui.borrow_mut();
                (std::mem::take(&mut ui.says), std::mem::take(&mut ui.asks))
            };
            for ask in asks {
                match ask {
                    Ask::Copy(text) => drop(copy(self.window.get(), &text)),
                    Ask::Paste => if let Some(text) = paste(self.window.get()) {
                        self.ui.borrow_mut().typed(&text, false);
                    },
                }
            }
            let news = !self.ui.borrow().says.is_empty(); // what was pasted
            if says.is_empty() && !self.stale.get() {
                if news { continue } else { break }
            }
            let Some(mut host) = self.host.borrow_mut().take() else { break };
            if !says.is_empty() {
                host.hear(says, self);
            }
            self.view(host.as_mut());
            self.back(host);
        }
        self.languages();
        self.reader.look(&self.ui);
    }

    /// The page is not busy any more, and hears what was sent to it meanwhile.
    fn back(&self, host: Box<dyn Host>) {
        *self.host.borrow_mut() = Some(host);
        if self.late.take() {
            self.waker(POST)();
        }
    }

    fn post(&self) {
        let Some(mut host) = self.host.borrow_mut().take() else { return self.late.set(true) };
        if host.post(self) {
            self.stale.set(true);
        }
        self.back(host);
        self.settle();
        self.again();
    }

    fn view(&self, host: &mut dyn Host) {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.window.get(), &mut r) };
        let (w, h, scale) = (r.right.max(1) as f32, r.bottom.max(1) as f32, self.ui.borrow().scale);
        let (items, sheets, keys) = host.view(w / scale, h / scale);
        let mut ui = self.ui.borrow_mut();
        (ui.keys, ui.now) = (keys, self.now());
        ui.show(items, sheets, (w, h));
        self.stale.set(false);
    }

    /// One picture for the screen when there is something new, and when the next one is due.
    fn frame(&self) {
        let window = self.window.get();
        let _ = unsafe { (ValidateRect(Some(window), None), KillTimer(Some(window), REST)) };
        if unsafe { IsIconic(window).as_bool() } || self.ui.borrow().items.is_empty() {
            return;
        }
        let Ok(mut place) = self.screen.try_borrow_mut() else { return };
        if place.is_none() {
            match Screen::new(window, self.waker(LOST)) {
                Ok(s) => *place = Some(s),
                Err(_) => return self.wake_at(FRAME, self.now() + 300.0), // the driver starts again
            }
            self.ui.borrow_mut().fresh = true;
        }
        let Some(screen) = place.as_mut() else { return };

        #[cfg(feature = "trace")]
        let begin = self.now();
        let step = || {
            let next = self.ui.borrow_mut().tick(self.now());
            self.settle();
            next
        };
        let mut next = step();
        let new = self.pics.borrow_mut().poll(&screen.gpu, self.now()) || self.ui.borrow().fresh;
        let playing = self.pics.borrow().playing;
        if new {
            #[cfg(feature = "trace")]
            let before = self.now();
            screen.wait();
            #[cfg(feature = "trace")]
            let after = self.now();
            #[cfg(feature = "trace")]
            if after - before > 40.0 {
                println!("waited {:.0} ms for the last picture, at {:.0}", after - before, age());
            }
            next = step();
            let (mut ui, mut pics) = (self.ui.borrow_mut(), self.pics.borrow_mut());
            ui.fresh = false;
            match screen.draw(&ui, &mut pics, self.skin.get()) {
                Ok(()) => {
                    pics.end(ui.now);
                    if self.awake.replace(ui.now + STAY) == 0.0 {
                        unsafe { SetTimer(Some(window), AWAKE, NUDGE, None) };
                    }
                }
                Err(_) => {
                    // The graphics card was taken away, for example by a new driver.
                    pics.lost();
                    ui.fresh = true;
                    next = Next::At(ui.now + 100.0);
                    drop(pics);
                    *place = None;
                }
            }
            #[cfg(feature = "trace")]
            trace(after, before - begin + self.now() - after);
        } else if next == Next::Now || playing {
            #[cfg(feature = "trace")]
            let begin = self.now();
            let _ = unsafe { DwmFlush() }; // nothing new for this picture of the screen
            #[cfg(feature = "trace")]
            if self.now() - begin > 40.0 {
                println!("DwmFlush took {:.0} ms, at {:.0}", self.now() - begin, age());
            }
        }
        let pics = self.pics.borrow();
        let due = |n: Next| match n { Next::Now => 0.0, Next::At(t) => t, Next::Never => f64::INFINITY };
        match due(next).min(due(pics.again)).min(due(if pics.playing { Next::Now } else { Next::Never })) {
            t if t <= self.now() => self.again(),
            f64::INFINITY => {
                let _ = unsafe { KillTimer(Some(window), FRAME) };
                if pics.closed {
                    self.wake_at(REST, self.now() + 5000.0);
                }
            }
            t => self.wake_at(FRAME, t),
        }
    }

    /// The colours and the habits that this person has chosen in Windows.
    fn habits(&self) {
        let window = self.window.get();
        let light = {
            let (mut v, mut size) = (0u32, 4u32);
            let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
            let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut size)) };
            read.is_ok() && v == 1
        };
        let colours = if contrast() { Colours::Contrast } else if light { Colours::Light } else { Colours::Dark };
        self.skin.set(Skin::of(colours));
        let dark = BOOL::from(colours == Colours::Dark);
        let mut moves = BOOL(1);
        unsafe {
            let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut moves as *mut _ as _), Default::default());
        }
        let blink = unsafe { GetCaretBlinkTime() };
        let mut ui = self.ui.borrow_mut();
        ui.moves.calm = !moves.as_bool();
        #[cfg(feature = "trace")]
        if std::env::var_os("DRIFT_KIT_MOVES").is_some() {
            ui.moves.calm = false; // a test has to see the movements, also when they are switched off in Windows
        }
        ui.blink = if blink == u32::MAX { 0.0 } else { blink as f64 };
        ui.fresh = true;
        drop(ui);
        if let Some(s) = self.screen.borrow_mut().as_mut() {
            s.surface = None; // also the colour behind the picture is a new one
        }
    }

    /// Letters of an input method only go where somebody writes, and never into a secret.
    fn languages(&self) {
        let ui = self.ui.borrow();
        let on = ui.edit.is_some() && ui.focus_at().is_some_and(|i| !matches!(ui.items[i].what, crate::tree::What::Field { secret: true, .. }));
        drop(ui);
        if self.ime.replace(on) != on {
            let _ = unsafe { ImmAssociateContextEx(self.window.get(), HIMC::default(), if on { IACE_DEFAULT } else { 0 }) };
        }
    }

    /// The frame of Windows around the page: how far a window can be taken at its edge.
    fn border(&self) -> i32 {
        unsafe {
            let dpi = GetDpiForWindow(self.window.get());
            GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        }
    }

    fn point(&self, l: LPARAM) -> (f32, f32) {
        (l.0 as i16 as f32, (l.0 >> 16) as i16 as f32)
    }

    fn from_screen(&self, l: LPARAM) -> (f32, f32) {
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        let _ = unsafe { ScreenToClient(self.window.get(), &mut p) };
        (p.x as f32, p.y as f32)
    }

    /// Which part of a window is at this point.
    fn part(&self, l: LPARAM) -> u32 {
        let (p, border) = (self.from_screen(l), self.border() as f32);
        let ui = self.ui.borrow();
        if !ui.large && p.1 < border && (p.1 < border / 2.0 || !ui.corner_box(0).has(p) && !ui.corner_box(1).has(p) && !ui.corner_box(2).has(p)) {
            return if p.0 < 2.0 * border { HTTOPLEFT } else if p.0 >= ui.size.0 - 2.0 * border { HTTOPRIGHT } else { HTTOP };
        }
        for (n, part) in [HTMINBUTTON, HTMAXBUTTON, HTCLOSE].into_iter().enumerate() {
            if ui.corner_box(n).has(p) {
                return part;
            }
        }
        if p.1 >= 0.0 && p.1 < ui.px(TITLE) && ui.title(p) { HTCAPTION } else { HTCLIENT }
    }

    /// The keys that are held together with another one.
    fn held(key: VIRTUAL_KEY) -> bool {
        unsafe { GetKeyState(key.0 as i32) < 0 }
    }

    /// None: Windows does what it always does.
    fn message(&self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let window = self.window.get();
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        match msg {
            WM_PAINT => {
                // Windows gives no WM_TIMER while a WM_PAINT waits, and a film asks for one after the other.
                let mut m = MSG::default();
                if unsafe { PeekMessageW(&mut m, Some(window), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() } {
                    unsafe { DispatchMessageW(&m) };
                }
                self.frame()
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            POST => self.post(),
            PICTURE => self.again(),
            WM_TIMER if w.0 == FRAME => {
                let _ = unsafe { KillTimer(Some(window), FRAME) };
                self.again();
            }
            WM_TIMER if w.0 == CLOCK => self.post(),
            WM_TIMER if w.0 == AWAKE => match self.screen.try_borrow().as_deref() {
                Ok(Some(s)) if self.now() < self.awake.get() => s.nudge(),
                _ => {
                    let _ = unsafe { KillTimer(Some(window), AWAKE) };
                    self.awake.set(0.0);
                }
            },
            WM_TIMER if w.0 == REST => {
                let _ = unsafe { KillTimer(Some(window), REST) };
                self.pics.borrow_mut().closed = false;
                if let Some(s) = self.screen.borrow().as_ref() {
                    s.trim();
                }
            }

            // --- its size and its frame ---
            WM_NCCALCSIZE if w.0 != 0 => unsafe {
                let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                let (top, whole) = (r.top, *r);
                // The borders at the left, right and lower edge stay as they are; the title bar becomes part of the page.
                DefWindowProcW(window, msg, w, l);
                r.top = top;
                if IsZoomed(window).as_bool() {
                    r.top += self.border();
                    leave_room(whole, r);
                }
            },
            WM_NCHITTEST => {
                let usual = unsafe { DefWindowProcW(window, msg, w, l) };
                return Some(if usual.0 == HTCLIENT as isize { LRESULT(self.part(l) as isize) } else { usual });
            }
            WM_GETMINMAXINFO => unsafe {
                let (scale, border) = (GetDpiForWindow(window) as f32 / 96.0, self.border());
                let info = &mut *(l.0 as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT { x: (self.min.0 * scale) as i32 + 2 * border, y: (self.min.1 * scale) as i32 + border };
            },
            WM_SIZE => {
                if w.0 == SIZE_MINIMIZED as usize {
                    self.pics.borrow_mut().sleep();
                    self.wake_at(REST, self.now() + 5000.0);
                    return DONE;
                }
                let (large, size) = (w.0 == SIZE_MAXIMIZED as usize, ((l.0 & 0xffff) as f32, (l.0 >> 16 & 0xffff) as f32));
                let mut ui = self.ui.borrow_mut();
                let same = ui.size == size && ui.large == large;
                (ui.large, ui.fresh) = (large, true);
                drop(ui);
                // When the window appears its picture is there already. Another one would hold it up for a tenth of a second.
                if same { self.again() } else { self.sized() }
            }
            WM_WINDOWPOSCHANGED => {
                let mut r = RECT::default();
                unsafe {
                    if !IsZoomed(window).as_bool() && !IsIconic(window).as_bool() && IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut r).is_ok() {
                        self.place.set(r);
                    }
                }
                return None; // it sends WM_SIZE
            }
            WM_DPICHANGED => unsafe {
                self.ui.borrow_mut().scale = (w.0 & 0xffff) as f32 / 96.0;
                let r = *(l.0 as *const RECT);
                let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                self.sized();
            },
            WM_ACTIVATE => {
                self.act(|ui| (ui.front, ui.fresh) = (w.0 & 0xffff != 0, true));
                return None;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                self.habits();
                self.again();
                return None;
            }

            // --- the buttons of Windows, that the page draws ---
            WM_NCMOUSEMOVE => {
                let over = button(w);
                let was = self.ui.borrow().corner;
                if over != was.map(|c| c.0) {
                    self.act(|ui| (ui.corner, ui.fresh) = (over.map(|n| (n, false)), true));
                }
                self.leave(TME_NONCLIENT);
                return if over.is_some() { DONE } else { None };
            }
            WM_NCMOUSELEAVE => {
                self.act(|ui| (ui.corner, ui.fresh) = (None, true));
                return None;
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button(w).is_some() => self.act(|ui| (ui.corner, ui.fresh) = (button(w).map(|n| (n, true)), true)),
            WM_NCLBUTTONUP if button(w).is_some() => {
                let held = self.act(|ui| { ui.fresh = true; ui.corner.replace((button(w).unwrap_or(0), false)) });
                if let Some((n, true)) = held.filter(|h| Some(h.0) == button(w)) {
                    let what = [SC_MINIMIZE, if self.ui.borrow().large { SC_RESTORE } else { SC_MAXIMIZE }, SC_CLOSE][n];
                    self.act(|ui| ui.corner = None);
                    let _ = unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(what as usize), LPARAM(0)) };
                }
            }
            WM_NCRBUTTONUP if w.0 == HTCAPTION as usize || button(w).is_some() => unsafe {
                let menu = GetSystemMenu(window, false);
                let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, l.0 as i16 as i32, (l.0 >> 16) as i16 as i32, None, window, None);
                if chosen.0 != 0 {
                    let _ = PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(chosen.0 as usize), LPARAM(0));
                }
            },
            // Alt with a letter would only make a sound.
            WM_SYSCHAR if w.0 != ' ' as usize => {}
            // The Alt key alone would wait for a menu that is not there.
            WM_SYSCOMMAND if w.0 & 0xfff0 == SC_KEYMENU as usize && l.0 == 0 => {}

            // --- the mouse ---
            WM_MOUSEMOVE => {
                let p = self.point(l);
                self.leave(TRACKMOUSEEVENT_FLAGS(0));
                if self.ui.borrow().mouse != Some(p) {
                    self.act(|ui| ui.moved(Some(p)));
                }
            }
            WM_MOUSELEAVE => self.act(|ui| ui.moved(None)),
            WM_LBUTTONDOWN => {
                let (p, mut c) = (self.point(l), self.click.get());
                let (at, time) = ((p.0 as i32, p.1 as i32), unsafe { GetMessageTime() });
                let near = (at.0 - c.at.0).abs() <= 4 && (at.1 - c.at.1).abs() <= 4;
                c = Click { at, time, n: if near && time.wrapping_sub(c.time) as u32 <= unsafe { GetDoubleClickTime() } { c.n % 3 + 1 } else { 1 } };
                self.click.set(c);
                unsafe { SetCapture(window) };
                self.act(|ui| ui.pressed(p, c.n, w.0 & 4 != 0));
            }
            WM_LBUTTONUP => {
                // The mouse is free before the page hears of it: the page may open another window.
                self.letting_go.set(true);
                let _ = unsafe { ReleaseCapture() };
                self.letting_go.set(false);
                self.act(|ui| ui.released(Some(self.point(l))));
            }
            WM_CAPTURECHANGED if !self.letting_go.get() => self.act(|ui| ui.released(None)),
            WM_RBUTTONUP => self.act(|ui| ui.right(self.point(l))),
            // "Back" on the side of a mouse closes what lies above the page.
            WM_XBUTTONUP if w.0 >> 16 == 1 => {
                if self.ui.borrow().sheets.iter().any(|s| s.close) {
                    self.act(|ui| ui.key(VK_ESCAPE, false, false, false, false));
                }
                return Some(LRESULT(1));
            }
            WM_MOUSEWHEEL if w.0 & 0xc == 0 => {
                let (turn, mut lines) = ((w.0 >> 16) as i16 as f32 / 120.0, 3u32);
                let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut _ as _), Default::default()) };
                let p = self.from_screen(l);
                self.act(|ui| {
                    let step = if lines == u32::MAX { ui.size.1 * 0.8 } else { lines as f32 * 36.0 * ui.scale };
                    ui.wheel(p, -turn * step, turn.fract() == 0.0);
                });
            }
            WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => unsafe {
                let sign = if self.ui.borrow().letters() { IDC_IBEAM } else { IDC_ARROW };
                SetCursor(LoadCursorW(None, sign).ok());
                return Some(LRESULT(1));
            },

            // --- the keyboard ---
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let alt = l.0 >> 29 & 1 != 0 || Self::held(VK_MENU);
                let key = VIRTUAL_KEY(w.0 as u16);
                self.typing.set(self.ui.borrow().edit.is_some());
                if key == VK_PROCESSKEY || !self.act(|ui| ui.key(key, Self::held(VK_CONTROL), Self::held(VK_SHIFT), alt, l.0 >> 30 & 1 != 0)) {
                    return None;
                }
            }
            WM_CHAR => {
                let c = w.0 as u16;
                let text = match c {
                    0xd800..=0xdbff => { self.half.set(c); return DONE }
                    0xdc00..=0xdfff => String::from_utf16_lossy(&[self.half.replace(0), c]),
                    0..=0x1f | 0x7f => return DONE,
                    _ => String::from_utf16_lossy(&[c]),
                };
                if self.typing.get() {
                    self.act(|ui| ui.typed(&text, true));
                }
            }
            WM_IME_STARTCOMPOSITION => {
                self.typing.set(true);
                let place = self.ui.borrow().caret_box();
                if let Some(r) = place {
                    ime_at(window, r);
                }
                return None;
            }
            LOST => {
                *self.screen.borrow_mut() = None;
                self.pics.borrow_mut().lost();
                self.again();
            }
            WM_GETOBJECT => return self.reader.ask(window, w, l),
            READER => {
                for do_it in self.reader.wishes() {
                    self.act(|ui| do_it(ui));
                }
            }

            WM_ENDSESSION if w.0 != 0 => self.save(),
            WM_DESTROY => {
                #[cfg(feature = "trace")]
                TIMES.take().iter().for_each(|(t, work)| println!("frame {t:.2} {work:.2}"));
                self.save();
                self.alive.store(false, Ordering::SeqCst);
                self.reader.gone(window);
                *self.screen.borrow_mut() = None;
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        DONE
    }

    /// The window has a new size: the page is laid out again and drawn at once, or its edge would run behind the mouse.
    fn sized(&self) {
        self.stale.set(true);
        self.settle();
        self.ui.borrow_mut().fresh = true;
        if unsafe { IsWindowVisible(self.window.get()).as_bool() } {
            self.frame();
        }
    }

    /// Tells Windows to tell us when the mouse goes away.
    fn leave(&self, what: TRACKMOUSEEVENT_FLAGS) {
        let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | what, hwndTrack: self.window.get(), dwHoverTime: 0 };
        let _ = unsafe { TrackMouseEvent(&mut t) };
    }

    /// Remembers the place: where it was in pixels, and how large at 100 %, because the next screen may have another scaling.
    fn save(&self) {
        let (Some(file), r) = (&self.remember, self.place.get()) else { return };
        if r.right <= r.left {
            return; // it was never seen
        }
        let (ui, border) = (self.ui.borrow(), self.border());
        let (w, h) = ((r.right - r.left - 2 * border) as f32 / ui.scale, (r.bottom - r.top - border) as f32 / ui.scale);
        let text = format!("{{\"x\":{},\"y\":{},\"width\":{},\"height\":{},\"large\":{}}}", r.left, r.top, w.round(), h.round(), ui.large as u8);
        let _ = std::fs::write(file, text);
    }
}

/// Megabytes of private memory now.
#[cfg(feature = "trace")]
fn mem(what: &str) {
    use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
    let (mut born, mut end, mut kernel, mut user) = Default::default();
    let _ = unsafe { windows::Win32::System::Threading::GetProcessTimes(GetCurrentProcess(), &mut born, &mut end, &mut kernel, &mut user) };
    let all = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
    println!("mem {:.1} {what} (processor {:.0} ms, {:.0} ms old)", m.PrivateUsage as f64 / 1048576.0, all(kernel) + all(user), age());
    thread_local!(static OLD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) });
    let mut all = [windows::Win32::Foundation::HMODULE::default(); 400];
    let mut n = 0u32;
    let _ = unsafe { EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), size_of_val(&all) as u32, &mut n) };
    let names: Vec<String> = all[..(n as usize / 8).min(400)].iter().map(|m| {
        let mut b = [0u16; 260];
        let n = unsafe { K32GetModuleBaseNameW(GetCurrentProcess(), Some(*m), &mut b) };
        String::from_utf16_lossy(&b[..n as usize])
    }).collect();
    OLD.with_borrow_mut(|old| {
        let new: Vec<_> = names.iter().filter(|n| !old.contains(n)).cloned().collect();
        if std::env::var_os("DRIFT_KIT_NEW").is_some() {
            println!("    new: {}", new.join(" "));
        }
        *old = names;
    });
}

/// Milliseconds since the process was started.
#[cfg(feature = "trace")]
fn age() -> f64 {
    use windows::Win32::System::{SystemInformation::GetSystemTimePreciseAsFileTime, Threading::*};
    let (mut born, mut a, mut b, mut c) = Default::default();
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut born, &mut a, &mut b, &mut c) };
    let all = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (all(unsafe { GetSystemTimePreciseAsFileTime() }) - all(born)) as f64 / 10_000.0
}

#[cfg(feature = "trace")]
thread_local!(static TIMES: RefCell<Vec<(f64, f64)>> = RefCell::default());

/// When a frame was drawn and how many milliseconds of work it was, without the waiting for the screen.
#[cfg(feature = "trace")]
fn trace(time: f64, work: f64) {
    TIMES.with_borrow_mut(|t| {
        if t.is_empty() {
            println!("first {:.0}", age());
        }
        t.push((time, work));
    });
}

/// Which of the three buttons of Windows this part of the window is.
fn button(part: WPARAM) -> Option<usize> {
    [HTMINBUTTON, HTMAXBUTTON, HTCLOSE].iter().position(|b| *b as usize == part.0)
}

/// A large window would cover a taskbar that hides itself completely, and it would never come back.
unsafe fn leave_room(window: RECT, r: &mut RECT) {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(MonitorFromRect(&window, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
        return;
    }
    let hides = |edge: u32| {
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, uEdge: edge, rc: info.rcMonitor, ..Default::default() };
        SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut d) != 0
    };
    if hides(ABE_BOTTOM) {
        r.bottom -= 2;
    } else if hides(ABE_TOP) {
        r.top += 2;
    } else if hides(ABE_LEFT) {
        r.left += 2;
    } else if hides(ABE_RIGHT) {
        r.right -= 2;
    }
}

/// The small window of an input method opens at the caret, with letters of the same size.
fn ime_at(window: HWND, r: Rect) {
    unsafe {
        let c = ImmGetContext(window);
        if c.is_invalid() {
            return;
        }
        let place = POINT { x: r.x as i32, y: r.y as i32 };
        let _ = ImmSetCompositionWindow(c, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: place, rcArea: RECT::default() });
        let _ = ImmSetCandidateWindow(c, &CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: place, rcArea: RECT { left: place.x, top: place.y, right: place.x + 1, bottom: r.bottom() as i32 } });
        let mut font = LOGFONTW { lfHeight: -(r.h * 0.7) as i32, ..Default::default() };
        for (to, from) in font.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
            *to = from;
        }
        let _ = ImmSetCompositionFontW(c, &font);
        let _ = ImmReleaseContext(window, c);
    }
}

fn copy(window: HWND, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(Some(window))?;
        let done = (|| {
            EmptyClipboard()?;
            let place = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let to = GlobalLock(place) as *mut u16;
            if to.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), to, wide.len());
            let _ = GlobalUnlock(place);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(place.0))).map(|_| ())
        })();
        let _ = CloseClipboard();
        done
    }
}

fn paste(window: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(window)).ok()?;
        let read = || {
            let place = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
            let from = GlobalLock(place) as *const u16;
            if from.is_null() {
                return None;
            }
            // Another program wrote this: it may have forgotten the end.
            let all = std::slice::from_raw_parts(from, GlobalSize(place) / 2);
            let text = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(all.len())]);
            let _ = GlobalUnlock(place);
            Some(text)
        };
        let text = read();
        let _ = CloseClipboard();
        text
    }
}

/// Where the window opens, in pixels: where it was, when that place still exists, or in the middle of the screen with the mouse.
fn first_place(options: &Options) -> (RECT, bool) {
    let old = options.remember.as_deref().and_then(read_place);
    unsafe {
        let mut mouse = POINT::default();
        let _ = GetCursorPos(&mut mouse);
        let screen = |[x, y, w, h, _]: [f32; 5]| MonitorFromRect(&RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 }, MONITOR_DEFAULTTONULL);
        let old = old.filter(|o| !screen(*o).is_invalid());
        let monitor = old.map_or_else(|| MonitorFromPoint(mouse, MONITOR_DEFAULTTOPRIMARY), screen);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut same) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        let border = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let work = [info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom].map(|v| v as f32);
        let place = fit(old, options.size, dpi as f32 / 96.0, border as f32, work);
        (RECT { left: place[0] as i32, top: place[1] as i32, right: (place[0] + place[2]) as i32, bottom: (place[1] + place[3]) as i32 }, old.is_some_and(|o| o[4] == 1.0))
    }
}

/// Left, top, width and height of the window on a screen with this free space (left, top, right, bottom).
fn fit(old: Option<[f32; 5]>, size: (f32, f32), scale: f32, border: f32, work: [f32; 4]) -> [f32; 4] {
    let (all_w, all_h) = (work[2] - work[0], work[3] - work[1]);
    let size = old.map_or(size, |o| (o[2], o[3]));
    let w = (size.0 * scale + 2.0 * border).round().min(all_w + 2.0 * border);
    let h = (size.1 * scale + border).round().min(all_h + border);
    let (x, y) = old.map_or((work[0] + ((all_w - w) / 2.0).round(), work[1] + ((all_h - h) / 2.0).round()), |o| (o[0], o[1]));
    // The title bar stays where a person can take it.
    let keep = 120.0 * scale;
    [x.min(work[2] - keep).max(work[0] - w + keep), y.min(work[3] - TITLE * scale).max(work[1]), w, h]
}

/// The five numbers of the file. Anything strange in it, and it does not count.
fn read_place(file: &Path) -> Option<[f32; 5]> {
    let text = std::fs::read_to_string(file).ok()?;
    let all: Vec<f32> = text.split(|c: char| !c.is_ascii_digit() && c != '-' && c != '.').filter_map(|n| n.parse().ok()).collect();
    let all: [f32; 5] = all.try_into().ok()?;
    (all.iter().all(|v| v.abs() < 100_000.0) && all[2] >= 100.0 && all[3] >= 100.0).then_some(all)
}

unsafe extern "system" fn proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let shell = (*(l.0 as *const CREATESTRUCTW)).lpCreateParams as *const Shell;
        (*shell).window.set(window);
        SetWindowLongPtrW(window, GWLP_USERDATA, shell as isize);
    }
    let shell = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Shell;
    #[cfg(feature = "trace")]
    let begin = Instant::now();
    let done = if shell.is_null() { None } else { (*shell).message(msg, w, l) };
    #[cfg(feature = "trace")]
    if begin.elapsed().as_millis() >= if msg == WM_PAINT { 40 } else { 8 } {
        println!("slow message {msg:#x}: {} ms, at {:.0}", begin.elapsed().as_millis(), age());
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
    }
    done.unwrap_or_else(|| DefWindowProcW(window, msg, w, l))
}

/// Opens a window with this page and stays until it is closed.
pub fn run<P: Page>(options: Options, start: impl FnOnce(&mut dyn Win<P::Msg>) -> P) -> std::result::Result<(), String> {
    let inbox = Inbox::<P::Msg>::default();
    open(options, |shell| {
        let mut clocks = vec![];
        let page = start(&mut Hand { shell, inbox: &inbox, clocks: &mut clocks });
        Box::new(Pages { page, voices: vec![], closes: vec![], keys: vec![], inbox: inbox.clone(), clocks })
    })
    .map_err(|e| format!("no window: {}", e.message()))
}

fn open(options: Options, start: impl FnOnce(&Shell) -> Box<dyn Host>) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let me = HINSTANCE(GetModuleHandleW(None)?.0);
        #[cfg(feature = "trace")]
        mem("start");
        let (place, large) = first_place(&options);
        let fonts = Rc::new(Fonts::new()?);
        let shell = Rc::new_cyclic(|me| Shell {
            window: Cell::default(), min: options.min, remember: options.remember.clone(), start: Instant::now(), ui: RefCell::new(Ui::new(fonts, 1.0)), pics: RefCell::default(),
            screen: RefCell::default(), host: RefCell::default(), late: Cell::default(), reader: Reader::new(me.clone()), alive: Arc::new(AtomicBool::new(true)), stale: Cell::new(false), skin: Cell::new(Skin::of(Colours::Dark)),
            place: Cell::default(), awake: Cell::default(), click: Cell::default(), letting_go: Cell::default(), typing: Cell::default(), ime: Cell::new(true), half: Cell::default(),
        });
        let class = w!("DriftWindow");
        let sign = |size| LoadImageW(Some(me), PCWSTR(options.icon as usize as _), IMAGE_ICON, size, size, LR_SHARED).map(|i| HICON(i.0)).unwrap_or_default();
        let how = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: me, lpszClassName: class, hIcon: sign(GetSystemMetrics(SM_CXICON)), hIconSm: sign(GetSystemMetrics(SM_CXSMICON)),
            ..Default::default()
        };
        RegisterClassExW(&how); // the second window of one program finds it there already
        // Without a button in the taskbar: Windows gives none to a window that belongs to a hidden one.
        let owner = if options.taskbar { None } else { Some(CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(me), None)?) };
        let window = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP, class, &HSTRING::from(&options.title), WS_OVERLAPPEDWINDOW, place.left, place.top, place.right - place.left, place.bottom - place.top, owner, None, Some(me),
            Some(Rc::as_ptr(&shell) as _),
        )?;
        {
            let mut ui = shell.ui.borrow_mut();
            (ui.scale, ui.front) = (GetDpiForWindow(window) as f32 / 96.0, true);
        }
        *shell.pics.borrow_mut() = Pics::new(options.fetch, options.film, shell.waker(PICTURE));
        shell.habits();
        // The frame that was measured while the window was made did not know about the page yet.
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        let host = start(&shell);
        *shell.host.borrow_mut() = Some(host);
        shell.stale.set(true);
        shell.settle();
        // The first picture is there before the window is, so nobody sees an empty one. A large one gets its size only when it is shown: Windows hides it until then.
        let hide = |on: bool| { let on = BOOL::from(on); drop(DwmSetWindowAttribute(window, DWMWA_CLOAK, &on as *const _ as _, 4)) };
        if large {
            hide(true);
            let _ = ShowWindow(window, SW_SHOWMAXIMIZED);
        }
        #[cfg(feature = "trace")]
        mem("before the first frame");
        shell.frame();
        #[cfg(feature = "trace")]
        if std::env::var("DRIFT_KIT_HIDDEN").as_deref() == Ok("reader") {
            // For a try with a screen reader: it lives for half a minute and is never shown.
            let (end, mut m) = (Instant::now() + std::time::Duration::from_secs(30), MSG::default());
            while Instant::now() < end && m.message != WM_QUIT {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() && m.message != WM_QUIT {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                shell.frame();
                MsgWaitForMultipleObjects(None, false, 5, QS_ALLINPUT);
            }
            return Ok(());
        }
        #[cfg(feature = "trace")]
        if std::env::var_os("DRIFT_KIT_HIDDEN").is_some() {
            // Only to measure: the window is never shown.
            mem("after the first frame");
            if std::env::var("DRIFT_KIT_HIDDEN").as_deref() == Ok("steps") {
                let mut m = MSG::default();
                let mut run = |ms: u128| {
                    let begin = Instant::now();
                    while begin.elapsed().as_millis() < ms {
                        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&m);
                        }
                        shell.frame();
                    }
                };
                run(600);
                mem("60 cards");
                let at = |x: f32, y: f32| Some((x, y));
                let click = |x, y| { shell.act(|ui| ui.pressed((x, y), 1, false)); shell.act(|ui| ui.released(at(x, y))) };
                if std::env::var_os("GALLERY_FILMS").is_some() {
                    let part = |what: &str| {
                        let mut t: Vec<f64> = TIMES.take().iter().map(|t| t.1).collect();
                        t.sort_by(f64::total_cmp);
                        let there = shell.pics.borrow().playing;
                        println!("{what}: plays {there}, {} pictures, work of the middle one {:.2} ms, most {:.2}", t.len(), t.get(t.len() / 2).unwrap_or(&0.0), t.last().unwrap_or(&0.0));
                        mem(what);
                    };
                    TIMES.take();
                    for x in [415.0, 690.0, 960.0] {
                        shell.act(|ui| ui.moved(at(x, 200.0)));
                        run(3000);
                        part("a film in a card");
                    }
                    shell.act(|ui| ui.moved(at(246.0, 500.0)));
                    run(1500);
                    part("it is gone");
                    for x in [415.0, 690.0, 960.0] {
                        click(x, 200.0);
                        run(3000);
                        part("an open film");
                        shell.act(|ui| ui.key(VK_ESCAPE, false, false, false, false));
                        shell.act(|ui| ui.moved(at(246.0, 500.0)));
                        run(6500);
                        part("it is closed");
                    }
                    return Ok(());
                }
                for n in 0..3 {
                    for _ in 0..40 {
                        shell.act(|ui| ui.wheel((246.0, 400.0), if n % 2 == 0 { 120.0 } else { -120.0 }, true));
                        run(16);
                    }
                    run(300);
                    mem("scrolled");
                }
                shell.act(|ui| ui.moved(at(415.0, 300.0)));
                run(1200);
                mem("a film for one second");
                shell.act(|ui| ui.moved(at(246.0, 300.0)));
                run(600);
                mem("the film is gone");
                shell.act(|ui| ui.moved(at(415.0, 300.0)));
                run(1200);
                shell.act(|ui| ui.moved(at(246.0, 300.0)));
                run(600);
                mem("the same film again, and gone");
                shell.act(|ui| ui.right((415.0, 300.0)));
                run(400);
                mem("a menu");
                click(1100.0, 700.0);
                run(400);
                mem("the menu is closed");
                for _ in 0..2 {
                    click(415.0, 300.0);
                    run(700);
                    mem("an open picture");
                    shell.act(|ui| ui.key(VK_ESCAPE, false, false, false, false));
                    run(700);
                    mem("closed");
                }
                shell.act(|ui| ui.key(VK_DELETE, false, false, false, false));
                run(400);
                mem("a question");
                run(3000);
                mem("three seconds later");
                return Ok(());
            }
            for size in [(1200, 800), (2560, 1440)] {
                let _ = SetWindowPos(window, None, 0, 0, size.0, size.1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                for _ in 0..30 {
                    shell.ui.borrow_mut().fresh = true;
                    shell.frame();
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
                mem(&format!("{size:?}"));
                TIMES.take();
                for n in 0..150 {
                    shell.act(|ui| ui.wheel((size.0 as f32 / 2.0, size.1 as f32 / 2.0), if n < 75 { -0.4 } else { 0.4 }, true));
                    shell.ui.borrow_mut().fresh = true;
                    shell.frame();
                }
                let mut t: Vec<f64> = TIMES.take().iter().map(|t| t.1).collect();
                t.sort_by(f64::total_cmp);
                if size.0 == 1200 {
                    // As if the driver had started again. Nobody touches the window, and it is painted again.
                    let old = shell.screen.borrow().as_ref().map(|s| s.gpu.d3d.as_raw());
                    if let Some(a) = shell.screen.borrow().as_ref().and_then(|s| s._alarm.as_ref()) {
                        windows::Win32::System::Threading::SetEvent(a.event)?;
                    }
                    let (begin, mut m) = (Instant::now(), MSG::default());
                    while shell.screen.borrow().as_ref().map(|s| s.gpu.d3d.as_raw()) == old && begin.elapsed().as_millis() < 1000 {
                        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&m);
                        }
                        if shell.screen.borrow().is_none() {
                            shell.frame();
                        }
                    }
                    println!("after a new driver: painted again {}, {} ms", shell.screen.borrow().is_some(), begin.elapsed().as_millis());
                }
                println!("{size:?} drawing: half of them below {:.1} ms, 95 % below {:.1}, worst {:.1}, {} pictures", t[t.len() / 2], t[t.len() * 95 / 100], t[t.len() - 1], t.len());
                mem("after scrolling");
            }
            return Ok(());
        }
        #[cfg(feature = "trace")]
        println!("drawn {:.0}", age());
        let _ = ShowWindow(window, SW_SHOW);
        hide(false);
        #[cfg(feature = "trace")]
        println!("visible {:.0}", age());
        let _ = SetForegroundWindow(window);
        #[cfg(feature = "trace")]
        println!("shown {:.0}", age());

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if let Some(owner) = owner {
            let _ = DestroyWindow(owner);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_where_it_was_but_never_where_nobody_can_take_it() {
        let work = [0.0, 0.0, 2560.0, 1400.0];
        assert_eq!(fit(None, (1200.0, 800.0), 1.0, 8.0, work), [672.0, 296.0, 1216.0, 808.0], "in the middle the first time");
        let old = Some([100.0, 50.0, 900.0, 600.0, 0.0]);
        assert_eq!(fit(old, (1200.0, 800.0), 1.5, 8.0, work), [100.0, 50.0, 1366.0, 908.0], "the same size to the eye at another scaling");
        let far = fit(Some([2550.0, 1390.0, 900.0, 600.0, 0.0]), (0.0, 0.0), 1.0, 8.0, work);
        assert_eq!((far[0], far[1]), (2440.0, 1356.0));
        let above = fit(Some([-5000.0, -300.0, 900.0, 600.0, 0.0]), (0.0, 0.0), 1.0, 8.0, work);
        assert_eq!((above[0], above[1]), (-796.0, 0.0));
        let small = fit(None, (1200.0, 800.0), 2.0, 16.0, [0.0, 0.0, 1080.0, 1880.0]);
        assert_eq!((small[2], small[0]), (1112.0, -16.0), "not wider than the screen");
    }

    /// Its window is never shown. On a laptop whose screens hang on the other graphics card all but the first are 0.3 s late without `nudge`.
    #[test]
    fn a_picture_after_a_short_pause_is_not_late() {
        unsafe {
            let window = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), None, WS_POPUP, 0, 0, 800, 560, None, None, None, None).unwrap();
            let mut screen = Screen::new(window, Arc::new(|| ())).unwrap();
            let (mut ui, mut pics) = (Ui::new(Rc::new(Fonts::new().unwrap()), 1.0), Pics::default());
            ui.size = (800.0, 560.0);
            let mut waited = vec![];
            for _ in 0..8 {
                screen.draw(&ui, &mut pics, Skin::of(Colours::Dark)).unwrap();
                let begin = Instant::now();
                screen.wait();
                waited.push(begin.elapsed().as_millis());
                for _ in 0..4 {
                    std::thread::sleep(std::time::Duration::from_millis(NUDGE as u64));
                    screen.nudge();
                }
            }
            DestroyWindow(window).unwrap();
            assert!(waited.iter().filter(|ms| **ms > 100).count() < 3, "waited for the card, in ms: {waited:?}");
        }
    }

    #[test]
    fn a_broken_file_with_the_place_does_not_count() {
        let file = std::env::temp_dir().join(format!("drift-kit-place-{}", std::process::id()));
        for (text, good) in [
            ("{\"x\":-100,\"y\":50,\"width\":900,\"height\":600,\"large\":0}", true), ("", false), ("{\"x\":1}", false), ("{\"x\":0,\"y\":0,\"width\":3,\"height\":600,\"large\":0}", false),
            ("{\"x\":99999999999,\"y\":50,\"width\":900,\"height\":600,\"large\":0}", false), ("1 2 3 4 5 6 7", false),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(read_place(&file).is_some(), good, "{text}");
        }
        std::fs::remove_file(&file).unwrap();
        assert!(read_place(&file).is_none());
    }
}
