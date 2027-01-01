//! The graphics card that drives a screen.
use super::picture::Picture;
use std::sync::{
    atomic::{AtomicBool, Ordering::SeqCst},
    Arc, Mutex, Weak,
};
use std::time::{Duration, Instant};
use windows::{
    core::{Interface, Result as Win},
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dwm::DwmFlush,
            Dxgi::{Common::*, *},
            Gdi::HMONITOR,
        },
    },
};

pub struct Card {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// It has no memory of its own. Then it is a small one, and its video part scales better than our own drawing would.
    pub small: bool,
    lock: ID3D11Multithread,
    id: i64,
    broken: AtomicBool,
}

// Every use of the context from two threads goes through the lock of the device.
unsafe impl Send for Card {}
unsafe impl Sync for Card {}

/// While this lives, no other thread draws.
pub struct Lock<'a>(&'a ID3D11Multithread);

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        unsafe { self.0.Leave() }
    }
}

/// The card this screen is connected to, and its plug there. A laptop can have two cards.
pub fn plug_of(screen: HMONITOR) -> Win<Option<(IDXGIAdapter, IDXGIOutput)>> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for n in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(n) else { break };
            for m in 0.. {
                let Ok(output) = adapter.EnumOutputs(m) else { break };
                if output.GetDesc()?.Monitor == screen {
                    return Ok(Some((adapter.cast()?, output)));
                }
            }
        }
        Ok(None)
    }
}

/// The beat of one screen: the moment it begins with its next picture. DwmFlush is no such beat. With two screens, each on a card of its own,
/// it comes unevenly, and a dock that followed it moved 45 times a second instead of 60.
#[derive(Default)]
pub struct Beat {
    screen: HMONITOR,
    plug: Option<IDXGIOutput>,
    /// So many answers in a row came at once.
    quick: u32,
}

impl Beat {
    /// Waits for the next one. False when there is none, because the screens are off.
    pub fn wait(&mut self, screen: HMONITOR) -> bool {
        if self.screen != screen {
            (self.screen, self.plug) = (screen, plug_of(screen).ok().flatten().map(|p| p.1));
        }
        let begin = Instant::now();
        if self.plug.as_ref().is_some_and(|p| unsafe { p.WaitForVBlank() }.is_ok()) {
            // A screen that is off answers at once every time. One that is on does so only now and then, when the work before took just that long.
            self.quick = if begin.elapsed() < Duration::from_millis(1) { self.quick + 1 } else { 0 };
            if self.quick < 5 {
                return true;
            }
        }
        // Also for a screen without a plug of its own, as in a remote session.
        self.plug = None;
        let fine = unsafe { DwmFlush() }.is_ok();
        if !fine {
            self.screen = HMONITOR::default(); // the plug is looked up again, once they are on
        }
        fine
    }
}

fn id_of(adapter: &IDXGIAdapter) -> i64 {
    unsafe { adapter.GetDesc() }.map_or(0, |d| (d.AdapterLuid.HighPart as i64) << 32 | d.AdapterLuid.LowPart as i64)
}

static ALL: Mutex<Vec<Weak<Card>>> = Mutex::new(vec![]);

#[cfg(test)]
thread_local! {
    /// The drivers of the graphics cards are not there.
    static AWAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// For tests: every card behaves as after a restart of its driver.
pub fn break_all() {
    for card in ALL.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(Weak::upgrade) {
        card.broken.store(true, SeqCst);
    }
}

impl Card {
    /// All wallpapers on the same card share it: a second one costs 30 MB.
    pub fn of(screen: HMONITOR) -> Win<Arc<Card>> {
        let adapter = plug_of(screen)?.map(|p| p.0);
        let id = adapter.as_ref().map_or(0, id_of);
        let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|c| c.strong_count() > 0);
        if let Some(card) = all.iter().filter_map(Weak::upgrade).find(|c| c.id == id && c.works()) {
            return Ok(card);
        }
        let card = Arc::new(Card::on(adapter.as_ref())?);
        all.push(Arc::downgrade(&card));
        Ok(card)
    }

    /// None: whichever Windows prefers.
    pub fn on(adapter: Option<&IDXGIAdapter>) -> Win<Card> {
        match adapter {
            Some(a) => Card::make(Some(a), D3D_DRIVER_TYPE_UNKNOWN).map(|c| Card { id: id_of(a), ..c }),
            None => Card::make(None, D3D_DRIVER_TYPE_HARDWARE),
        }
        .or_else(|_| Card::none())
    }

    /// Draws with the processor. For a computer without a working card.
    pub fn none() -> Win<Card> {
        Card::make(None, D3D_DRIVER_TYPE_WARP)
    }

    fn make(adapter: Option<&IDXGIAdapter>, kind: D3D_DRIVER_TYPE) -> Win<Card> {
        #[cfg(test)]
        if AWAY.get() && kind != D3D_DRIVER_TYPE_WARP {
            return Err(DXGI_ERROR_DEVICE_REMOVED.into());
        }
        // An older card cannot run the drawing programs of paint.rs. Without this level the processor would not take over there.
        // Without threads of the driver: they cost memory, and there is too little to draw for them.
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(adapter, kind, HMODULE::default(), flags, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            // The decoder of Windows works on it from threads of its own.
            let lock: ID3D11Multithread = context.cast()?;
            let _ = lock.SetMultithreadProtected(true);
            let mut facts = D3D11_FEATURE_DATA_D3D11_OPTIONS2::default();
            let _ = device.CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS2, &mut facts as *mut _ as _, size_of_val(&facts) as u32);
            Ok(Card { device, context, small: facts.UnifiedMemoryArchitecture.as_bool(), lock, id: 0, broken: false.into() })
        }
    }

    /// Whether this other card should draw instead: a screen hangs on it, and it works. While a driver is updated the processor draws in
    /// its place, and that would go on for ever.
    pub fn is_better(&self, other: &IDXGIAdapter) -> bool {
        id_of(other) != self.id && Card::make(Some(other), D3D_DRIVER_TYPE_UNKNOWN).is_ok()
    }

    /// False after the driver was restarted or the card was taken away.
    pub fn works(&self) -> bool {
        !self.broken.load(SeqCst) && unsafe { self.device.GetDeviceRemovedReason() }.is_ok()
    }

    pub fn lock(&self) -> Lock<'_> {
        unsafe { self.lock.Enter() };
        Lock(&self.lock)
    }

    pub fn texture(&self, (w, h): (u32, u32), format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> Win<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind.0 as u32, ..Default::default() };
        let mut made = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut made))? };
        Ok(made.unwrap())
    }

    /// Fetches a picture into main memory.
    pub fn read(&self, from: &ID3D11Texture2D) -> Win<Picture> {
        let _lock = self.lock();
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            from.GetDesc(&mut desc);
            let (w, h) = (desc.Width, desc.Height);
            desc = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..desc };
            let mut copy = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = copy.unwrap();
            self.context.CopyResource(&copy, from);
            let mut there = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut there))?;
            let mut px = vec![0u8; (w * h * 4) as usize];
            for (row, line) in px.chunks_exact_mut(w as usize * 4).enumerate() {
                line.copy_from_slice(std::slice::from_raw_parts((there.pData as *const u8).add(row * there.RowPitch as usize), line.len()));
            }
            self.context.Unmap(&copy, 0);
            Ok(Picture { w, h, px })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY},
    };

    #[test]
    fn when_the_driver_is_back_the_processor_does_not_go_on_drawing_in_its_place() {
        let at = super::super::attach::screens()[0].at;
        let screen = unsafe { MonitorFromPoint(POINT { x: at[0], y: at[1] }, MONITOR_DEFAULTTOPRIMARY) };
        let soft = |c: &Arc<Card>| unsafe { c.device.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetDesc() }.unwrap().VendorId == 0x1414;
        let own = plug_of(screen).unwrap().unwrap().0;
        AWAY.set(true);
        // Another test may just use the real one.
        let instead = (0..500).find_map(|_| Some(Card::of(screen).unwrap()).filter(soft).or_else(|| (std::thread::sleep(Duration::from_millis(20)), None).1)).expect("the processor in place of the card");
        assert!(!instead.is_better(&own), "there is nothing better yet");
        AWAY.set(false);
        assert!(instead.is_better(&own), "a film that was started in between has to go to the real card");
        let real = Card::of(screen).unwrap();
        assert!(!soft(&real), "and the next film starts there");
        assert!(!real.is_better(&own), "and stays there");
    }

    #[test]
    fn a_beat_comes_with_every_picture_of_the_screen() {
        let mut beat = Beat::default();
        let screens = super::super::attach::screens();
        let ids = screens.iter().map(|s| unsafe { MonitorFromPoint(POINT { x: s.at[0], y: s.at[1] }, MONITOR_DEFAULTTOPRIMARY) });
        // The last one is no screen at all. For that one Windows' own beat has to do.
        for id in ids.chain([HMONITOR(1 as _)]) {
            if !beat.wait(id) {
                continue; // the screens are off
            }
            let begin = Instant::now();
            let all = (0..30).all(|_| beat.wait(id));
            let one = begin.elapsed().as_secs_f32() * 1000.0 / 30.0;
            assert!(!all || (1.5..60.0).contains(&one), "{id:?}: one beat takes {one} ms");
            assert_eq!(beat.plug.is_some(), all && id.0 as usize != 1);
        }
    }
}
