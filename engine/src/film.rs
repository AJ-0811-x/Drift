//! A video for the inside of a window. It has its own thread and its own device, so nothing here can hold up the drawing of the window, and
//! the window gets finished pictures only.
use super::{
    gpu::Card,
    picture::{com, Want},
    player::Scaler,
    video::{Media, Video, SECOND},
    Res,
};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result as Win},
    Win32::{
        Foundation::{E_FAIL, HANDLE},
        Graphics::{
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
};

/// One is shown, one is ready, one is being drawn.
const COUNT: usize = 3;
/// When nobody has asked for a picture for so long, the window is hidden or gone, and the film waits.
const FORGOTTEN: Duration = Duration::from_secs(1);

struct State {
    playing: bool,
    over: bool,
    asked: Instant,
    /// The card of the window. Known from the first question on.
    adapter: Option<IDXGIAdapter>,
    size: Option<(u32, u32)>,
    handles: [isize; COUNT],
    /// How many pictures there were, and which one is the newest.
    count: u64,
    newest: usize,
    /// The window draws this one.
    held: usize,
}

// The adapter only goes from the thread of the window to the one of the film.
unsafe impl Send for State {}

struct Shared {
    state: Mutex<State>,
    bell: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Film {
    shared: Arc<Shared>,
    seen: u64,
    /// The pictures as the device of the window knows them.
    mine: [Option<ID3D11Texture2D>; COUNT],
    device: Option<ID3D11Device>,
}

impl Film {
    pub fn open(file: &str, longest: u32) -> Res<Film> {
        let state = State { playing: true, over: false, asked: Instant::now(), adapter: None, size: None, handles: [0; COUNT], count: 0, newest: 0, held: COUNT };
        let shared = Arc::new(Shared { state: Mutex::new(state), bell: Condvar::new() });
        let (theirs, file) = (shared.clone(), file.to_string());
        let run = move || {
            com();
            // What cannot be played has no pictures. The card shows its still picture then.
            let _ = Media::start().and_then(|_media| run(&theirs, &file, longest));
        };
        std::thread::Builder::new().name("film".into()).spawn(run).map_err(|e| e.to_string())?;
        Ok(Film { shared, seen: 0, mine: Default::default(), device: None })
    }

    pub fn frame(&mut self, device: &ID3D11Device) -> Option<ID3D11Texture2D> {
        let mut state = self.shared.lock();
        state.asked = Instant::now();
        if state.adapter.is_none() {
            state.adapter = device.cast::<IDXGIDevice>().and_then(|d| unsafe { d.GetAdapter() }).ok();
        }
        self.shared.bell.notify_all();
        if let (Some(size), true) = (state.size, state.handles.contains(&0)) {
            // The device of the window makes the pictures and the one of the film opens them. The other way round the graphics card keeps
            // about 6 MB for each closed film until the program ends.
            for (mine, handle) in self.mine.iter_mut().zip(&mut state.handles) {
                let made = shared_texture(device, size).ok()?;
                (*mine, *handle) = (Some(made.0), made.1);
            }
            self.device = Some(device.clone());
        }
        if state.count == self.seen {
            return None;
        }
        if self.device.as_ref() != Some(device) {
            (self.device, self.mine) = (Some(device.clone()), Default::default());
        }
        let n = state.newest;
        if self.mine[n].is_none() {
            unsafe { device.OpenSharedResource(HANDLE(state.handles[n] as _), &mut self.mine[n]) }.ok()?;
        }
        (self.seen, state.held) = (state.count, n);
        self.mine[n].clone()
    }

    pub fn size(&self) -> Option<(u32, u32)> {
        self.shared.lock().size
    }

    pub fn play(&mut self, on: bool) {
        self.shared.lock().playing = on;
        self.shared.bell.notify_all();
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.shared.lock().over = true;
        self.shared.bell.notify_all();
    }
}

fn run(shared: &Shared, file: &str, longest: u32) -> Win<()> {
    let mut state = shared.lock();
    while state.adapter.is_none() && !state.over {
        state = shared.bell.wait(state).unwrap_or_else(|e| e.into_inner());
    }
    let adapter = state.adapter.clone();
    drop(state);
    let card = Arc::new(Card::on(adapter.as_ref())?);
    let mut video = Video::open(&card, file)?;
    let mut frame = video.start_at(0)?;
    let size = Want::Longest(longest).of(frame.look.size()).0;
    let mut scaler = (frame.look, Scaler::new(&card, &frame, size)?);
    let done = {
        let mut q = None;
        unsafe { card.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q))? };
        q.ok_or(E_FAIL)?
    };
    let mut state = shared.lock();
    state.size = Some(size);
    while state.handles.contains(&0) && !state.over {
        state = shared.bell.wait(state).unwrap_or_else(|e| e.into_inner());
    }
    if state.over {
        return Ok(());
    }
    let mut ring: [Option<ID3D11Texture2D>; COUNT] = Default::default();
    for (to, from) in ring.iter_mut().zip(state.handles) {
        unsafe { card.device.OpenSharedResource(HANDLE(from as _), to)? };
    }
    drop(state);
    let (mut begin, mut first) = (Instant::now(), frame.at);
    loop {
        let mut state = shared.lock();
        let mut waited = false;
        // The first picture is there also for a film that does not play yet.
        while !state.over && state.count > 0 && (!state.playing || state.asked.elapsed() > FORGOTTEN) {
            state = shared.bell.wait(state).unwrap_or_else(|e| e.into_inner());
            waited = true;
        }
        if state.over {
            return Ok(());
        }
        let due = begin + Duration::from_nanos(((frame.at - first).max(0) * (1_000_000_000 / SECOND)) as u64);
        let now = Instant::now();
        if waited || now > due + Duration::from_millis(250) {
            (begin, first) = (now, frame.at);
        } else if now < due {
            // Ends at once when the film is closed or stopped.
            let (s, time) = shared.bell.wait_timeout(state, due - now).unwrap_or_else(|e| e.into_inner());
            if !time.timed_out() {
                continue;
            }
            state = s;
        }
        // One that nobody shows and nobody will ask for.
        let free = (0..COUNT).find(|n| *n != state.held && (*n != state.newest || state.count == 0)).unwrap_or(0);
        drop(state);
        if scaler.0 != frame.look {
            scaler = (frame.look, Scaler::new(&card, &frame, size)?);
        }
        scaler.1.draw(&card, &frame, ring[free].as_ref().ok_or(E_FAIL)?)?;
        // The window has another device, which would not wait for this one.
        unsafe {
            card.context.End(&done);
            card.context.Flush();
            while card.works() && !is_done(&card, &done) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let mut state = shared.lock();
        state.newest = free;
        state.count += 1;
        drop(state);
        drop(frame);
        frame = video.next()?;
    }
}

fn is_done(card: &Card, query: &ID3D11Query) -> bool {
    let mut yes = windows::core::BOOL(0);
    let _ = unsafe { card.context.GetData(query, Some(&mut yes as *mut _ as _), 4, 0) };
    yes.as_bool()
}

/// A picture that another device can open, and its handle.
fn shared_texture(device: &ID3D11Device, (w, h): (u32, u32)) -> Win<(ID3D11Texture2D, isize)> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        ..Default::default()
    };
    unsafe {
        let mut made = None;
        device.CreateTexture2D(&desc, None, Some(&mut made))?;
        let made: ID3D11Texture2D = made.ok_or(E_FAIL)?;
        let handle = made.cast::<IDXGIResource>()?.GetSharedHandle()?;
        Ok((made, handle.0 as isize))
    }
}
