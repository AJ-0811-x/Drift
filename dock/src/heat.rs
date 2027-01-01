//! How warm this computer is and how busy, for the chip on the dock and its panel. It only reads. The degrees come from HWiNFO, while that runs and shares
//! its numbers. Windows tells the use of the processor and of the memory, and the free space. What nobody tells is None, and is not shown.

use std::mem::zeroed;
use std::sync::{Arc, Mutex};
use std::thread::{sleep, Builder};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use drift_common::changes::wide;
use drift_common::test_dir;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows_sys::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ, MEMORY_BASIC_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetSystemTimes;

/// How often it reads.
const EVERY: Duration = Duration::from_secs(5);

/// The seconds after which the numbers of HWiNFO are too old. It has new ones every 2 seconds. Who sets a longer time there gets three times that, at most a minute.
const OLD: u64 = 20;

/// What the panel says instead of the temperatures.
pub const NONE: &str = "No temperatures. HWiNFO is off or does not share them";

/// The minutes that a line shows.
pub const HOUR: usize = 60;

/// The parts of the computer: the name, the word for its use when it has one, and from how many degrees on it is warm and too hot.
pub const PARTS: [(&str, &str, [i32; 2]); 5] = [
    ("Processor", "used", [80, 90]),
    ("Graphics card", "used", [75, 83]),
    ("SSD", "busy", [60, 70]),
    ("Memory", "used", [70, 80]),
    ("Mainboard", "", [85, 95]),
];

pub const ZONES: [&str; 3] = ["Cool", "Warm", "Too hot"];

/// For each part its degrees, and its use in percent.
pub type Numbers = [[Option<i32>; 2]; PARTS.len()];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heat {
    pub now: Numbers,
    /// The last number of every minute, the newest at the end. A minute in which nobody read is empty.
    pub hour: Vec<Numbers>,
    /// The hot spot of the graphics card, its memory, and the hottest spot of the SSD, in degrees.
    pub spots: [Option<i32>; 3],
    /// The GB that are free on C and on D.
    pub free: Vec<(char, u64)>,
}

/// 0 is cool, 1 is warm, 2 is too hot.
pub fn zone(part: usize, degrees: i32) -> usize {
    PARTS[part].2.iter().filter(|limit| degrees >= **limit).count()
}

impl Heat {
    /// For the chip: the degrees of the processor, or how busy it is when nobody knows them. The number, its sign, and the zone.
    pub fn chip(&self) -> Option<(i32, char, usize)> {
        let [degrees, used] = self.now[0];
        degrees.map(|d| (d, '°', zone(0, d))).or(used.map(|u| (u, '%', 0)))
    }

    /// Whether anybody tells a temperature now.
    pub fn told(&self) -> bool {
        self.now.iter().any(|part| part[0].is_some())
    }

    /// One part in words: "Processor 62 °C, cool, 14% used". A number that is missing is said too. None when nobody knows anything about it.
    pub fn part(&self, part: usize) -> Option<String> {
        let ([degrees, used], (name, word, _)) = (self.now[part], PARTS[part]);
        let without = self.told().then(|| "no temperature".to_string()); // when nobody tells one, that is said once for all
        let degrees = degrees.map(|d| format!("{d} °C, {}", ZONES[zone(part, d)].to_lowercase())).or(without);
        let used = used.map(|u| format!("{u}% {word}")).or((!word.is_empty()).then(|| "use unknown".to_string()));
        let all: Vec<String> = degrees.into_iter().chain(used).collect();
        (self.now[part] != [None; 2]).then(|| format!("{name} {}", all.join(", ")))
    }

    /// The numbers below the gauges, each with its name.
    pub fn more(&self) -> Vec<(String, String)> {
        let names = ["Graphics hot spot", "Graphics memory", "SSD hottest spot"];
        let spots = names.into_iter().zip(self.spots).filter_map(|(name, d)| Some((name.to_string(), format!("{} °C", d?))));
        let size = |gb: u64| if gb < 1024 { format!("{gb} GB") } else { format!("{:.1} TB", gb as f64 / 1024.0) };
        spots.chain(self.free.iter().map(|(drive, gb)| (format!("Free on {drive}"), size(*gb)))).collect()
    }

    /// Everything in words, for a screen reader.
    pub fn words(&self) -> String {
        let more = self.more().into_iter().map(|(name, value)| format!("{name} {value}"));
        let none = (!self.told()).then(|| NONE.to_string());
        (0..PARTS.len()).filter_map(|n| self.part(n)).chain(more).chain(none).collect::<Vec<_>>().join(". ")
    }

    /// Looks at everything again. `used` is that of the processor, `memory` that of HWiNFO.
    fn look(&mut self, used: Option<i32>, memory: Option<Vec<u8>>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
        let all = memory.as_deref().and_then(|m| readings(m, now)).unwrap_or_default();
        let degrees = |d: f64| (1.0..=150.0).contains(&d).then(|| d.round() as i32);
        let hottest = |fits: &dyn Fn(&str) -> bool| all.iter().filter(|r| r.kind == 1 && fits(r.name)).filter_map(|r| degrees(r.value)).max();
        let starting = |name: &str| hottest(&|n| n.starts_with(name));
        // The first one is that of the first card or drive, so its degrees and its use belong together.
        let first = |kind, name| all.iter().find(|r| r.kind == kind && r.name == name);
        let percent = |r: &Reading| (r.value >= 0.0).then(|| r.value.round().min(100.0) as i32);
        let card = first(1, "GPU Temperature");
        let load = all.iter().find(|r| r.kind == 7 && r.name == "GPU Core Load" && card.is_none_or(|c| c.sensor == r.sensor)); // the first use can be that of another card
        self.now = [
            [hottest(&|n| ["CPU Package", "Core Max", "CPU (Tctl/Tdie)"].contains(&n)), used], // the last one is the name on a computer with AMD
            [card.and_then(|r| degrees(r.value)), load.and_then(percent)],
            [first(1, "Drive Temperature").and_then(|r| degrees(r.value)), first(7, "Total Activity").and_then(percent)],
            [starting("SPD Hub"), memory_used()],
            [starting("PCH Temp"), None],
        ];
        self.spots = ["GPU Hot Spot", "GPU Memory Junction", "Drive Temperature"].map(starting);
        self.free = ['C', 'D'].into_iter().filter_map(|drive| Some((drive, free(drive)?))).collect();
    }

    /// Writes the numbers into the hour. `late` is how many minutes went by since the last time.
    fn keep(&mut self, late: u64) {
        let new = if self.hour.is_empty() { 1 } else { late.min(HOUR as u64) as usize };
        self.hour.resize(self.hour.len() + new, Numbers::default());
        self.hour.drain(..self.hour.len().saturating_sub(HOUR));
        self.hour.iter_mut().last().into_iter().for_each(|last| *last = self.now);
    }
}

/// What was read last, and when.
static LAST: Mutex<Option<(Instant, Arc<Heat>)>> = Mutex::new(None);

/// None while nobody reads, or when nothing new came for some time: an old number would be a wrong one.
pub fn last() -> Option<Arc<Heat>> {
    let last = LAST.lock().ok()?;
    last.as_ref().filter(|(at, _)| at.elapsed() < 6 * EVERY).map(|(_, heat)| heat.clone())
}

/// Reads on a thread of its own, because a drive can let it wait. The thread ends when this is gone.
pub struct Reader(#[allow(dead_code)] Arc<()>);

impl Reader {
    pub fn new() -> Reader {
        let here = Arc::new(());
        let wanted = Arc::downgrade(&here);
        let _ = Builder::new().spawn(move || {
            let (start, mut heat, mut minute, mut before) = (Instant::now(), Heat::default(), 0, times());
            sleep(Duration::from_millis(300)); // how busy the processor is can only be told for some time
            let mut told: Option<(i32, Instant)> = None;
            while wanted.strong_count() > 0 {
                let (now, after) = (start.elapsed().as_secs() / 60, times());
                heat.look(busy(before, after), copy(&name()));
                heat.keep(now - minute);
                (minute, before) = (now, after);
                // The island shows it in its clock and forgets it after 30 s. It is told when it changes, or after 20 s.
                if let Some(degrees) = heat.now[0][0].filter(|d| told.is_none_or(|(old, at)| old != *d || at.elapsed() >= Duration::from_secs(20))) {
                    crate::island::heat(degrees as usize);
                    told = Some((degrees, Instant::now()));
                }
                let new = Arc::new(heat.clone()); // before the lock, because the dock waits for it
                if let Ok(mut last) = LAST.lock() {
                    *last = Some((Instant::now(), new));
                }
                sleep(EVERY);
            }
        });
        Reader(here)
    }
}

/// The name of the memory that HWiNFO shares. For tests of the whole program sensors.txt in the test profile has the name of another one.
fn name() -> String {
    let other = test_dir().and_then(|dir| std::fs::read_to_string(dir.join("sensors.txt")).ok());
    other.map_or(r"Global\HWiNFO_SENS_SM2".into(), |name| name.trim().into())
}

/// A copy of that memory. None when HWiNFO does not run, or does not share. It is opened every time, because HWiNFO cannot make it anew while somebody
/// holds the old one.
fn copy(name: &str) -> Option<Vec<u8>> {
    unsafe {
        let map = OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr());
        if map.is_null() {
            return None;
        }
        let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(map); // the view holds it
        if view.Value.is_null() {
            return None;
        }
        let mut region: MEMORY_BASIC_INFORMATION = zeroed();
        VirtualQuery(view.Value, &mut region, size_of::<MEMORY_BASIC_INFORMATION>());
        let from = view.Value as *const u8;
        let whole = |size: usize| {
            let mut to = vec![0u8; size.min(region.RegionSize)];
            std::ptr::copy_nonoverlapping(from, to.as_mut_ptr(), to.len());
            to
        };
        // The view is some 25 MB, and only the start of it is used. HWiNFO can write at the same time, so a number is from this look or from the one before.
        let end = place(&whole(44)).map(|[at, size, many]| at.saturating_add(size.saturating_mul(many)));
        let all = end.filter(|end| *end <= 8 << 20).map(whole);
        UnmapViewOfFile(view);
        all
    }
}

fn four(all: &[u8], at: usize) -> Option<u32> {
    all.get(at..at + 4)?.try_into().ok().map(u32::from_le_bytes)
}

/// Where the readings start, how long one is, and how many there are.
fn place(all: &[u8]) -> Option<[usize; 3]> {
    let [at, size, many] = [32, 36, 40].map(|n| four(all, n).map(|v| v as usize));
    (all.starts_with(b"HWiS")).then_some([at?, size?, many?]).filter(|[_, size, _]| *size >= 292)
}

/// One number of HWiNFO. `kind` 1 is a temperature, always in °C here, and 7 a use. The name is the English one.
struct Reading<'a> {
    kind: u32,
    sensor: u32,
    name: &'a str,
    value: f64,
}

/// None when they are too old. `now` is in seconds, as HWiNFO counts.
fn readings(all: &[u8], now: u64) -> Option<Vec<Reading<'_>>> {
    let ([at, size, many], told) = (place(all)?, i64::from_le_bytes(all.get(12..20)?.try_into().ok()?));
    let old = four(all, 44).map_or(OLD, |ms| (3 * ms as u64 / 1000).clamp(OLD, 60)); // how often it looks, in an old HWiNFO something else
    if told.abs_diff(now as i64) > old {
        return None;
    }
    fn one(r: &[u8]) -> Option<Reading<'_>> {
        let text = |from: usize, to: usize| r[from..to].split(|b| *b == 0).next().unwrap_or_default();
        let (kind, value) = (four(r, 0)?, f64::from_le_bytes(r[284..292].try_into().ok()?));
        let value = if kind == 1 && text(268, 284).ends_with(b"F") { (value - 32.0) / 1.8 } else { value }; // HWiNFO can be set to °F
        Some(Reading { kind, sensor: four(r, 4)?, name: std::str::from_utf8(text(12, 140)).ok()?, value })
    }
    Some(all.get(at..)?.chunks_exact(size).take(many).filter_map(one).collect())
}

/// How long the processor had nothing to do since Windows started, and all of its time.
fn times() -> [u64; 2] {
    let mut t: [FILETIME; 3] = unsafe { zeroed() };
    let [idle, kernel, user] = &mut t;
    unsafe { GetSystemTimes(idle, kernel, user) };
    let [idle, kernel, user] = t.map(|t| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64);
    [idle, kernel + user] // the kernel counts the idle time too
}

/// How busy it was between two of them, in percent. Task Manager counts the same way since the Windows 11 of 2025.
fn busy(from: [u64; 2], to: [u64; 2]) -> Option<i32> {
    let [idle, all] = [0, 1].map(|n| to[n].saturating_sub(from[n]) as f64);
    (all > 0.0).then(|| (100.0 * (1.0 - idle / all)).round().clamp(0.0, 100.0) as i32)
}

/// How much of the memory is used, in percent.
fn memory_used() -> Option<i32> {
    let mut m: MEMORYSTATUSEX = unsafe { zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.dwMemoryLoad as i32)
}

/// The free GB of a drive that is built in, as Explorer counts them.
fn free(drive: char) -> Option<u64> {
    let (root, mut free) = (wide(&format!("{drive}:\\")), 0);
    let built_in = unsafe { GetDriveTypeW(root.as_ptr()) } == 3; // DRIVE_FIXED
    (built_in && unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0).then_some(free >> 30)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, PAGE_READWRITE};

    const NOW: u64 = 1_800_000_000;

    /// The memory of HWiNFO with these readings, as it was at this time.
    fn memory(told: u64, readings: &[(u32, &str, f64)]) -> Vec<u8> {
        let mut all = vec![0u8; 64];
        all[..4].copy_from_slice(b"HWiS");
        all[12..20].copy_from_slice(&(told as i64).to_le_bytes());
        for (at, v) in [(32, 64), (36, 460), (40, readings.len() as u32), (44, 2000)] {
            all[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (kind, name, value) in readings {
            let mut one = vec![0u8; 460];
            one[..4].copy_from_slice(&kind.to_le_bytes());
            one[12..12 + name.len()].copy_from_slice(name.as_bytes());
            one[284..292].copy_from_slice(&value.to_le_bytes());
            all.extend(one);
        }
        all
    }

    /// As a laptop has them. Some names are nearly the right ones.
    const LAPTOP: [(u32, &str, f64); 18] = [
        (1, "P-core 0", 99.0),
        (1, "CPU Package", 60.4),
        (1, "Core Max", 58.0),
        (1, "CPU Package", 57.0),
        (1, "PCH Temperature", 51.0),
        (1, "SPD Hub Temperature", 44.0),
        (1, "Drive Temperature", 42.0),
        (1, "Drive Temperature 2", 36.0),
        (1, "Drive Temperature 3", 55.0),
        (7, "Total Activity", 88.5),
        (1, "GPU Temperature", 46.6),
        (1, "GPU Memory Junction Temperature", 52.0),
        (1, "GPU Hot Spot Temperature", 48.9),
        (1, "GPU Thermal Limit", 87.0),
        (7, "GPU Core Load", 1.0),
        (7, "GPU Memory Usage", 25.1),
        (1, "GPU Core Temperature", 56.0),
        (5, "CPU Package", 45.0),
    ];

    /// Looks at such a memory, under a name of its own.
    fn look(name: &str, all: Option<&[u8]>) -> Heat {
        let mut heat = Heat::default();
        let map = all.map(|all| unsafe {
            let map = CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, all.len() as u32, wide(name).as_ptr());
            let view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
            std::ptr::copy_nonoverlapping(all.as_ptr(), view.Value as *mut u8, all.len());
            UnmapViewOfFile(view);
            map
        });
        heat.look(Some(14), copy(name));
        map.map(|map| unsafe { CloseHandle(map) });
        heat
    }

    fn seconds() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    /// For the other tests: a computer with these degrees and percents.
    pub fn invented(now: Numbers) -> Heat {
        let wave = |minute: usize, v: i32, n: usize| (v as f32 + 6.0 * ((minute + 7 * n) as f32 / 6.0).sin() - (HOUR - 1 - minute) as f32 / 6.0).max(1.0) as i32;
        let mut hour: Vec<Numbers> = (0..HOUR).map(|m| std::array::from_fn(|p| std::array::from_fn(|k| now[p][k].map(|v| wave(m, v, p + k))))).collect();
        hour[HOUR - 1] = now;
        let card = now[1][0];
        Heat { now, hour, spots: [card.map(|d| d + 3), card.map(|d| d + 6), now[2][0].map(|d| d + 13)], free: vec![('C', 212), ('D', 1094)] }
    }

    #[test]
    fn the_numbers_of_hwinfo_are_found_by_their_names() {
        let heat = look(r"Local\Drift test heat a", Some(&memory(seconds(), &LAPTOP)));
        assert_eq!(heat.now[0], [Some(60), Some(14)], "the hottest of its two, and the use comes from Windows");
        assert_eq!(heat.now[1], [Some(47), Some(1)], "not its limit, and not the other card");
        assert_eq!(heat.now[2], [Some(42), Some(89)], "the first of three spots");
        assert_eq!((heat.now[3][0], heat.now[4]), (Some(44), [Some(51), None]));
        assert!(heat.now[3][1].is_some_and(|m| (1..=100).contains(&m)), "the memory comes from Windows");
        assert_eq!(heat.spots, [Some(49), Some(52), Some(55)]);
        assert!(heat.free.iter().any(|(drive, gb)| *drive == 'C' && *gb > 0), "{:?}", heat.free);
        assert_eq!(heat.chip(), Some((60, '°', 0)));
        assert!(heat.words().starts_with("Processor 60 °C, cool, 14% used. Graphics card 47 °C, cool, 1% used. SSD 42 °C, cool, 89% busy. Memory 44 °C, cool, "));
        assert!(heat.words().contains("Mainboard 51 °C, cool. Graphics hot spot 49 °C. Graphics memory 52 °C. SSD hottest spot 55 °C. Free on C "));
    }

    #[test]
    fn it_goes_and_comes_with_hwinfo() {
        let (name, all) = (r"Local\Drift test heat b", memory(seconds(), &LAPTOP));
        let windows_only = |heat: Heat, when: &str| {
            assert_eq!((heat.now[0], heat.now[1], heat.now[2], heat.now[4]), ([None, Some(14)], [None; 2], [None; 2], [None; 2]), "{when}");
            assert!(heat.now[3][0].is_none() && heat.now[3][1].is_some() && heat.spots == [None; 3], "{when}");
            assert_eq!((heat.chip(), heat.part(0).as_deref(), heat.part(1)), (Some((14, '%', 0)), Some("Processor 14% used"), None), "{when}");
        };
        windows_only(look(name, None), "it does not run");
        assert_eq!(look(name, Some(&all)).now[0][0], Some(60), "it runs");
        windows_only(look(name, None), "it ended");
        windows_only(look(name, Some(&memory(seconds() - 22, &LAPTOP))), "it hangs for 22 seconds");
        let slow = |ms: u32, ago: u64| {
            let mut all = memory(seconds() - ago, &LAPTOP);
            all[44..48].copy_from_slice(&ms.to_le_bytes());
            look(name, Some(&all)).now[0][0]
        };
        assert_eq!([slow(15_000, 40), slow(15_000, 47), slow(u32::MAX, 55), slow(u32::MAX, 62), slow(0, 15)], [Some(60), None, Some(60), None, Some(60)], "it looks more seldom");
        assert_eq!(look(name, Some(&all)).now[0][0], Some(60), "it runs again");
        let mut dead = all.clone();
        dead[..4].copy_from_slice(b"DEAD");
        windows_only(look(name, Some(&dead)), "it says goodbye");
    }

    #[test]
    fn a_damaged_memory_is_no_crash_and_no_number() {
        let whole = memory(NOW, &LAPTOP);
        assert_eq!(readings(&whole, NOW).map(|r| r.len()), Some(LAPTOP.len()));
        for (at, value) in [(32, u32::MAX), (36, 0), (36, 291), (36, u32::MAX), (40, u32::MAX), (40, 0)] {
            let mut all = whole.clone();
            all[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert!(readings(&all, NOW).is_none_or(|r| r.len() <= LAPTOP.len()), "{value} at {at}");
            assert!(look(&format!(r"Local\Drift test heat c{at} {value}"), Some(&all)).now[3][1].is_some(), "{value} at {at}");
        }
        for short in [0, 3, 19, 43, 64, 200] {
            assert!(readings(&whole[..short], NOW).is_none_or(|r| r.is_empty()), "only {short} bytes");
        }
        let wrong = [(1, "CPU Package", f64::NAN), (1, "Core Max", 0.0), (1, "GPU Temperature", -40.0), (1, "Drive Temperature", 4e9), (7, "GPU Core Load", f64::NAN), (7, "Total Activity", 104.0)];
        let heat = look(r"Local\Drift test heat d", Some(&memory(seconds(), &wrong)));
        assert_eq!(heat.now[..3], [[None, Some(14)], [None, None], [None, Some(100)]], "nothing that cannot be true");
    }

    #[test]
    fn a_computer_without_a_graphics_card_and_one_that_is_too_hot() {
        let without: Vec<_> = LAPTOP.iter().copied().filter(|r| !r.1.starts_with("GPU")).collect();
        let heat = look(r"Local\Drift test heat e", Some(&memory(seconds(), &without)));
        assert!(heat.now[1] == [None; 2] && heat.spots == [None, None, Some(55)] && heat.part(1).is_none());
        assert!(!heat.words().contains("Graphics"), "{}", heat.words());
        let hot = look(r"Local\Drift test heat f", Some(&memory(seconds(), &[(1, "CPU Package", 100.0)])));
        assert_eq!((hot.chip(), hot.part(0).as_deref()), (Some((100, '°', 2)), Some("Processor 100 °C, too hot, 14% used")));
        let drives = Heat { free: vec![('C', 1023), ('D', 1920)], ..Heat::default() }.words();
        assert_eq!(drives, format!("Free on C 1023 GB. Free on D 1.9 TB. {NONE}"));
        assert_eq!([79, 80, 89, 90].map(|d| zone(0, d)), [0, 1, 1, 2]);
        assert_eq!([(1, 83), (2, 70), (3, 80), (4, 95)].map(|(part, d)| [zone(part, d - 1), zone(part, d)]), [[1, 2]; 4]);
    }

    #[test]
    fn a_number_that_is_missing_is_said_and_never_guessed() {
        let with = |fits: &dyn Fn(&str) -> bool| look(r"Local\Drift test heat h", Some(&memory(seconds(), &LAPTOP.iter().copied().filter(|r| fits(r.1)).collect::<Vec<_>>())));
        // The mainboard and the cores beside it are no temperature of the processor.
        let heat = with(&|name| !["CPU Package", "Core Max"].contains(&name));
        assert_eq!((heat.now[0], heat.chip(), heat.part(0).as_deref()), ([None, Some(14)], Some((14, '%', 0)), Some("Processor no temperature, 14% used")));
        assert!(heat.told() && !heat.words().contains(NONE));
        let heat = with(&|name| name != "GPU Temperature");
        assert_eq!((heat.now[1], heat.part(1).as_deref()), ([None, Some(1)], Some("Graphics card no temperature, 1% used")));
        assert_eq!(with(&|name| name != "GPU Core Load").part(1).as_deref(), Some("Graphics card 47 °C, cool, use unknown"));
        assert_eq!(with(&|name| name != "Total Activity").part(2).as_deref(), Some("SSD 42 °C, cool, use unknown"));
        // On a computer with AMD. The average is lower, and not what the processor goes by.
        let heat = look(r"Local\Drift test heat amd", Some(&memory(seconds(), &[(1, "CPU Die (average)", 65.0), (1, "CPU (Tctl/Tdie)", 81.4)])));
        assert_eq!((heat.chip(), heat.part(0).as_deref()), (Some((81, '°', 1)), Some("Processor 81 °C, warm, 14% used")));
        let heat = with(&|_| false);
        assert!(!heat.told() && heat.words().starts_with("Processor 14% used. Memory ") && heat.words().ends_with(NONE), "{}", heat.words());
    }

    #[test]
    fn two_graphics_cards_and_degrees_in_fahrenheit() {
        let mut all = memory(seconds(), &[(7, "GPU Core Load", 3.0), (1, "GPU Temperature", 140.0), (7, "GPU Core Load", 99.0), (1, "Drive Temperature", 42.0)]);
        let mut set = |row: usize, at: usize, to: &[u8]| all[64 + 460 * row + at..][..to.len()].copy_from_slice(to);
        [(1, 4, &[2][..]), (2, 4, &[2]), (1, 268, b"\xb0F"), (3, 268, b"\xb0C")].map(|(row, at, to)| set(row, at, to));
        let heat = look(r"Local\Drift test heat g", Some(&all));
        assert_eq!(heat.now[1], [Some(60), Some(99)], "both from the same card, 140 °F are 60 °C");
        assert_eq!(heat.now[2][0], Some(42));
    }

    #[test]
    fn a_minute_in_which_nobody_read_stays_empty() {
        let mut heat = Heat::default();
        let mut read = |degrees: i32, late: u64| {
            heat.now[0][0] = Some(degrees);
            heat.keep(late);
            heat.hour.iter().map(|m| m[0][0]).collect::<Vec<_>>()
        };
        assert_eq!(read(50, 0), [Some(50)]);
        assert_eq!(read(51, 0), [Some(51)], "the same minute");
        assert_eq!(read(52, 1), [Some(51), Some(52)]);
        assert_eq!(read(53, 3), [Some(51), Some(52), None, None, Some(53)], "the laptop slept");
        assert_eq!(read(54, 1_000), [vec![None; HOUR - 1], vec![Some(54)]].concat(), "a whole night");
        (0..70).for_each(|_| drop(read(55, 1)));
        assert_eq!(read(56, 1).len(), HOUR);
    }

    #[test]
    fn how_busy_the_processor_is() {
        assert_eq!(busy([1_000, 4_000], [1_860, 5_000]), Some(14));
        assert_eq!((busy([0, 0], [0, 10]), busy([0, 0], [10, 10]), busy([5, 5], [5, 5])), (Some(100), Some(0), None), "without any time nobody can tell");
        let before = times();
        sleep(Duration::from_millis(100));
        assert!(busy(before, times()).is_some());
    }

    #[test]
    fn the_thread_reads_and_ends() {
        let reader = Reader::new();
        let alive = Arc::downgrade(&reader.0);
        let end = Instant::now() + Duration::from_secs(5);
        while last().is_none() && Instant::now() < end {
            sleep(Duration::from_millis(20));
        }
        let heat = last().expect("the first numbers come at once");
        assert!(heat.hour.len() == 1 && heat.now[0][1].is_some() && heat.chip().is_some(), "{heat:?}");
        println!("this computer: {}", heat.words());
        drop(reader);
        assert_eq!(alive.strong_count(), 0, "so the thread ends after its next look");
    }
}
