//! The numbers for the PC widget: processor, memory, battery and NVIDIA GPU heat. Windows only.
//! Nothing is read while that widget is off.
use serde_json::{json, Value};
use std::{ffi::c_void, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

// The heat comes from Windows itself, the way Task Manager gets it. NVIDIA's own library knows it too, but that one takes 20 MB
// and never leaves the memory again. These are from d3dkmthk.h.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Adapter {
    handle: u32,
    id: [u32; 2],
    screens: u32,
    precise: i32,
}
#[repr(C)]
struct Adapters {
    count: u32,
    list: *mut Adapter,
}
#[repr(C)]
struct Question {
    adapter: u32,
    kind: u32,
    answer: *mut c_void,
    size: u32,
}
#[repr(C)]
#[derive(Default)]
struct Perf {
    index: u32,
    speeds: [u64; 5],
    fan: u32,
    power: u32,
    /// In tenths of a degree.
    heat: u32,
    changed: u8,
}
const DEVICE_IDS: u32 = 31; // KMTQAITYPE_PHYSICALADAPTERDEVICEIDS: seven numbers, the second is the maker
const PERF_DATA: u32 = 62; // KMTQAITYPE_ADAPTERPERFDATA, since Windows 10 1803
const NVIDIA: u32 = 0x10DE;

#[link(name = "gdi32")]
extern "system" {
    fn D3DKMTEnumAdapters2(all: *mut Adapters) -> i32;
    fn D3DKMTQueryAdapterInfo(question: *const Question) -> i32;
    fn D3DKMTCloseAdapter(handle: *const u32) -> i32;
}

/// Degrees of the first NVIDIA graphics chip.
/// shortcut: other makers are left out, drop that check when someone with another card asks.
fn heat() -> Option<u32> {
    fn ask<T: Default>(adapter: u32, kind: u32) -> Option<T> {
        let mut answer = T::default();
        let question = Question { adapter, kind, answer: (&mut answer as *mut T).cast(), size: size_of::<T>() as u32 };
        (unsafe { D3DKMTQueryAdapterInfo(&question) } == 0).then_some(answer)
    }
    let mut all = Adapters { count: 0, list: null_mut() };
    // The first call tells how many there are, the second one opens them.
    if unsafe { D3DKMTEnumAdapters2(&mut all) } != 0 {
        return None;
    }
    let mut list = vec![Adapter::default(); all.count as usize];
    all.list = list.as_mut_ptr();
    if unsafe { D3DKMTEnumAdapters2(&mut all) } != 0 {
        return None;
    }
    list.truncate(all.count as usize);
    let mut tenths = None;
    for a in &list {
        if tenths.is_none() && ask::<[u32; 7]>(a.handle, DEVICE_IDS).is_some_and(|ids| ids[1] == NVIDIA) {
            tenths = ask::<Perf>(a.handle, PERF_DATA).map(|p| p.heat).filter(|h| *h > 0);
        }
        unsafe { D3DKMTCloseAdapter(&a.handle) };
    }
    tenths.map(|t| (t + 5) / 10)
}

#[derive(Default)]
pub struct Stats {
    /// Idle and whole processor time when it was read last.
    times: Option<(u64, u64)>,
}

/// How busy the processor was between two looks, in percent.
fn busy(before: (u64, u64), now: (u64, u64)) -> Option<u32> {
    let (idle, whole) = (now.0.checked_sub(before.0)?, now.1.checked_sub(before.1)?);
    (whole > 0).then(|| (100 - (idle.min(whole) * 100 / whole)) as u32)
}

impl Stats {
    /// Null for what this computer does not have.
    pub fn read(&mut self) -> Value {
        let number = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        unsafe {
            let mut t: [FILETIME; 3] = std::mem::zeroed();
            let [idle, kernel, user] = &mut t;
            let mut cpu = None;
            if GetSystemTimes(idle, kernel, user) != 0 {
                let now = (number(*idle), number(*kernel) + number(*user)); // the kernel time has the idle time in it
                cpu = self.times.replace(now).and_then(|before| busy(before, now));
            }
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            let memory = (GlobalMemoryStatusEx(&mut m) != 0).then_some(m.dwMemoryLoad);
            let mut p: SYSTEM_POWER_STATUS = std::mem::zeroed();
            let known = GetSystemPowerStatus(&mut p) != 0;
            let battery = (known && p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100).then_some(p.BatteryLifePercent);
            // Asking would wake a graphics chip that sleeps to save the battery.
            let gpu = if known && p.ACLineStatus == 0 { None } else { heat() };
            json!({"cpu": cpu, "memory": memory, "battery": battery, "charging": known && p.ACLineStatus == 1, "gpu": gpu})
        }
    }
}

#[test]
fn the_processor_is_measured_between_two_looks() {
    assert_eq!(busy((100, 1000), (150, 1200)), Some(75), "50 of 200 idle");
    assert_eq!(busy((100, 1000), (300, 1200)), Some(0));
    assert_eq!(busy((100, 1000), (100, 1000)), None, "no time went by");
    assert_eq!(busy((100, 1000), (50, 1200)), None, "a clock that went back");
    let mut stats = Stats::default();
    assert!(stats.read()["cpu"].is_null(), "the first look has nothing to compare with");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let now = stats.read();
    assert!(now["cpu"].as_u64().is_some_and(|n| n <= 100) && now["memory"].as_u64().is_some_and(|n| n > 0 && n <= 100), "{now}");
    assert!(now["gpu"].is_null() || now["gpu"].as_u64().is_some_and(|n| n > 0 && n < 130), "{now}");
}
