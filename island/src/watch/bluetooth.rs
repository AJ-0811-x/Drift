//! Bluetooth devices that connect, and how full their battery is. Windows tells about them.
//!
//! This is what WinRT's `DeviceWatcher` does, one level below: the same question costs 2.3 MB there and 0.06 MB here.
use crate::{now::News, window::Tell};
use std::{
    ffi::c_void,
    slice::from_raw_parts,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Mutex,
    },
    time::Duration,
};
use windows::core::{Result, GUID, HRESULT};

/// A device keeps its last battery value for ever, so it gets this time to tell the new one.
const TELLS: Duration = Duration::from_millis(1200);

pub struct Bluetooth(*mut c_void, Box<Hears>);

struct Hears {
    /// The devices told before this were connected already.
    ready: AtomicBool,
    /// Some devices are of both kinds and would come twice.
    last: Mutex<(String, u64)>,
    tell: Tell,
}

impl Bluetooth {
    pub fn new(tell: Tell) -> Result<Bluetooth> {
        let mut watch = Bluetooth(std::ptr::null_mut(), Box::new(Hears { ready: AtomicBool::new(false), last: Mutex::default(), tell }));
        let want = [NAME, CONTAINER];
        with(CONNECTED, |tests| unsafe {
            DevCreateObjectQuery(ENDPOINT, KEEP_TELLING, 2, want.as_ptr(), tests.len() as u32, tests.as_ptr(), heard, &*watch.1 as *const Hears as _, &mut watch.0).ok()
        })?;
        Ok(watch)
    }
}

impl Drop for Bluetooth {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DevCloseObjectQuery(self.0) } // comes back when nobody is in `heard` any more
        }
    }
}

unsafe extern "system" fn heard(_: *mut c_void, hears: *const c_void, change: *const Change) {
    let (hears, change) = (&*(hears as *const Hears), &*change);
    match change.what {
        STATE if change.object.kind == ALL_TOLD => hears.ready.store(true, Relaxed),
        ADDED if hears.ready.load(Relaxed) => {
            let [name, container] = change.object.values() else { return };
            let name: Vec<u16> = name.bytes().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
            hears.joined(String::from_utf16_lossy(&name), container.guid());
        }
        _ => {}
    }
}

impl Hears {
    fn joined(&self, name: String, container: Option<GUID>) {
        let time = drift_common::now();
        let Ok(mut last) = self.last.lock() else { return };
        if name.trim().is_empty() || last.0 == name && time < last.1 + 10_000 {
            return;
        }
        *last = (name.clone(), time);
        let tell = self.tell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(TELLS);
            let battery = container.and_then(battery);
            tell.tell(move |core| core.news(News::Joined(name, battery)));
        });
    }
}

/// One of the parts of the device knows it.
fn battery(container: GUID) -> Option<u8> {
    ask(PART, BATTERY, &[is(PART_CONTAINER, &container)]).iter().filter(|v| v.len() == 1).map(|v| v[0]).find(|b| *b <= 100)
}

/// One value of everything that fits.
fn ask(kind: i32, want: Key, tests: &[Test]) -> Vec<Vec<u8>> {
    let (mut count, mut all) = (0, std::ptr::null_mut());
    unsafe {
        if DevGetObjects(kind, 0, 1, &want, tests.len() as u32, tests.as_ptr(), &mut count, &mut all).is_err() || all.is_null() {
            return vec![];
        }
        let found = from_raw_parts(all, count as usize).iter().flat_map(Object::values).map(|v| v.bytes().to_vec()).collect();
        DevFreeObjects(count, all);
        found
    }
}

/// Bluetooth devices of both kinds for which `state` is true. Saying that no search is wanted keeps the radio quiet.
fn with<T>(state: Key, then: impl FnOnce(&[Test]) -> T) -> T {
    const CLASSIC: GUID = GUID::from_u128(0xe0cbf06c_cd8b_4647_bb8a_263b43f0f974);
    const LOW_ENERGY: GUID = GUID::from_u128(0xbb7bb05e_5972_42b5_94fc_76eaa7084d49);
    let mark = |how| Test { how, ..is(NAME, &()) };
    let (and, and_end, or, or_end) = (mark(0x100000), mark(0x200000), mark(0x300000), mark(0x400000));
    then(&[and, or, is(PROTOCOL, &CLASSIC), is(PROTOCOL, &LOW_ENERGY), or_end, or, is(state, &TRUE), is(SEARCH, &FALSE), or_end, and_end])
}

fn is<T>(key: Key, value: &T) -> Test {
    let kind = match size_of::<T>() {
        16 => A_GUID,
        1 => A_BOOL,
        _ => 0,
    };
    Test { how: 2, value: Value { key, kind, size: size_of::<T>() as u32, data: value as *const T as _ } }
}

const ENDPOINT: i32 = 5;
const PART: i32 = 3;
const KEEP_TELLING: u32 = 1;
const STATE: i32 = 0;
const ADDED: i32 = 1;
const ALL_TOLD: i32 = 1;
const A_GUID: u32 = 13;
const A_BOOL: u32 = 17;
const TRUE: u8 = 255;
const FALSE: u8 = 0;

const NAME: Key = key(0xb725f130_47ef_101a_a5f1_02608c9eebac, 10);
const PROTOCOL: Key = key(0x3b2ce006_5e61_4fde_bab8_9b8aac9b26df, 5);
const CONNECTED: Key = key(0xa35996ab_11cf_4935_8b61_a6761081ecdf, 7);
const SEARCH: Key = key(0x9744311e_7951_4b2e_b6f0_ecb293cac119, 1);
const CONTAINER: Key = key(0xe7c3fb29_caa7_4f47_8c8b_be59b330d4c5, 2);
const PART_CONTAINER: Key = key(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c, 2);
/// The battery of a device, as Windows' own settings show it. It has no name in the documentation, only this number.
const BATTERY: Key = key(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5, 2);

const fn key(id: u128, number: u32) -> Key {
    Key { id: GUID::from_u128(id), number, store: 0, language: std::ptr::null() }
}

// The names in Windows' own headers (devquery.h): DEVPROPCOMPKEY, DEVPROPERTY, DEVPROP_FILTER_EXPRESSION, DEV_OBJECT, DEV_QUERY_RESULT_ACTION_DATA.
#[repr(C)]
#[derive(Clone, Copy)]
struct Key {
    id: GUID,
    number: u32,
    store: i32,
    language: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Value {
    key: Key,
    kind: u32,
    size: u32,
    data: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Test {
    how: u32,
    value: Value,
}

#[repr(C)]
struct Object {
    kind: i32,
    id: *const u16,
    count: u32,
    values: *const Value,
}

/// For a `STATE` only the number at the place of `object.kind` is there, and it is the state.
#[repr(C)]
struct Change {
    what: i32,
    object: Object,
}

impl Object {
    fn values(&self) -> &[Value] {
        if self.values.is_null() {
            return &[];
        }
        unsafe { from_raw_parts(self.values, self.count as usize) }
    }
}

impl Value {
    fn bytes(&self) -> &[u8] {
        if self.data.is_null() {
            return &[];
        }
        unsafe { from_raw_parts(self.data as *const u8, self.size as usize) }
    }

    fn guid(&self) -> Option<GUID> {
        (self.kind == A_GUID && self.bytes().len() == 16).then(|| unsafe { (self.data as *const GUID).read_unaligned() })
    }
}

windows::core::link!("api-ms-win-devices-query-l1-1-0.dll" "system" fn DevCreateObjectQuery(kind: i32, flags: u32, wants: u32, want: *const Key, tests: u32, test: *const Test, heard: unsafe extern "system" fn(*mut c_void, *const c_void, *const Change), hears: *const c_void, query: *mut *mut c_void) -> HRESULT);
windows::core::link!("api-ms-win-devices-query-l1-1-0.dll" "system" fn DevCloseObjectQuery(query: *mut c_void));
windows::core::link!("api-ms-win-devices-query-l1-1-0.dll" "system" fn DevGetObjects(kind: i32, flags: u32, wants: u32, want: *const Key, tests: u32, test: *const Test, count: *mut u32, objects: *mut *mut Object) -> HRESULT);
windows::core::link!("api-ms-win-devices-query-l1-1-0.dll" "system" fn DevFreeObjects(count: u32, objects: *mut Object));

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a computer on which a device was once connected: cargo test -p drift-island --lib paired -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_battery_of_a_paired_device_is_known() {
        const PAIRED: Key = key(0xa35996ab_11cf_4935_8b61_a6761081ecdf, 16);
        let paired = with(PAIRED, |tests| ask(ENDPOINT, CONTAINER, tests));
        let known = paired.iter().filter_map(|id| battery(unsafe { (id.as_ptr() as *const GUID).read_unaligned() })).count();
        println!("{} paired, {known} with a battery", paired.len());
        assert!(known > 0);
    }
}
