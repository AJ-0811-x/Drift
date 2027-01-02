//! What the signs of the status piece show: the connection, the sound, the battery, the date and the time. It only reads. The degrees are from heat.rs.

use crate::{
    desk::sign::Sign,
    heat::{self, Heat},
    news::News,
};
use std::ptr::null;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread::Builder;
use std::time::{Duration, Instant};

use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_LONGDATE, DATE_SHORTDATE, TIME_NOSECONDS};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

/// How often Windows is asked about the connection and the sound. The first answer may take as long.
const EVERY: Duration = Duration::from_secs(1);

/// The battery from empty to full, in steps of ten.
const BATTERY: [&str; 11] = [
    "\u{eba0}", "\u{eba1}", "\u{eba2}", "\u{eba3}", "\u{eba4}", "\u{eba5}", "\u{eba6}", "\u{eba7}", "\u{eba8}", "\u{eba9}", "\u{ebaa}",
];

/// The same while it is plugged in.
const PLUGGED: [&str; 11] = [
    "\u{ebab}", "\u{ebac}", "\u{ebad}", "\u{ebae}", "\u{ebaf}", "\u{ebb0}", "\u{ebb1}", "\u{ebb2}", "\u{ebb3}", "\u{ebb4}", "\u{ebb5}",
];

/// The way to the internet. The number is 1 to 4 bars.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Net {
    #[default]
    None,
    Cable,
    Wifi(u8),
    Mobile(u8),
}

/// What the status piece shows at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signs {
    pub net: Net,
    /// 0 to 100, and whether it is muted. None without any sound output.
    pub sound: Option<(u8, bool)>,
    /// 0 to 100, and whether it is plugged in. None on a PC without one.
    pub battery: Option<(u8, bool)>,
    /// The short date, two spaces, the time without seconds: in the person's own Windows format, on one line.
    pub clock: String,
    /// The long date, for the label.
    pub day: String,
    /// How warm and how busy the computer is. None while the chip for it is off.
    pub heat: Option<Arc<Heat>>,
    /// For the free widgets made of words. None while nobody shows one.
    pub news: Option<Arc<News>>,
    /// The numbers that the person put into the bar.
    pub pins: Vec<Pin>,
}

/// One number in the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// Its number in the file.
    pub n: u64,
    pub sign: Sign,
    /// Empty when there is nothing to tell: then only its sign stands there.
    pub text: String,
    /// How full the ring of the temperatures is. For music: 1 when it plays, 2 when it is paused.
    pub value: i32,
    /// 0 is fine, 1 wants a look, 2 is too much.
    pub zone: usize,
    /// For the label, and for a screen reader.
    pub name: String,
}

impl Signs {
    /// The text, the value and the zone of the chip with the temperatures: what the person put there, or the processor.
    pub fn chip(&self) -> Option<(String, i32, usize)> {
        if let Some(pin) = self.warm() {
            return Some((pin.text.clone(), pin.value, pin.zone));
        }
        self.heat.as_ref()?.chip().map(|(number, sign, zone)| (format!("{number}{sign}"), number, zone))
    }

    /// The temperatures that the person put there.
    pub fn warm(&self) -> Option<&Pin> {
        self.pins.iter().find(|p| p.sign == Sign::Temperatures)
    }

    /// The numbers beside the chip.
    pub fn others(&self) -> impl Iterator<Item = &Pin> {
        self.pins.iter().filter(|p| p.sign != Sign::Temperatures)
    }

    /// The signs from left to right: the connection, the sound, and the battery if there is one. They are from Segoe Fluent Icons.
    pub fn glyphs(&self) -> Vec<&'static str> {
        let net = match self.net {
            Net::None => "\u{f384}",
            Net::Cable => "\u{e839}",
            Net::Wifi(0 | 1) => "\u{e872}",
            Net::Wifi(2) => "\u{e873}",
            Net::Wifi(3) => "\u{e874}",
            Net::Wifi(_) => "\u{e701}",
            Net::Mobile(0 | 1) => "\u{ec37}",
            Net::Mobile(2) => "\u{ec38}",
            Net::Mobile(3) => "\u{ec39}",
            Net::Mobile(_) => "\u{ec3a}",
        };
        let sound = match self.sound {
            None | Some((0, _) | (_, true)) => "\u{e74f}",
            Some((1..=33, _)) => "\u{e993}",
            Some((34..=66, _)) => "\u{e994}",
            Some(_) => "\u{e995}",
        };
        let battery = self.battery.map(|(percent, plugged)| {
            let step = (usize::from(percent.min(100)) + 5) / 10;
            if plugged {
                PLUGGED[step]
            } else {
                BATTERY[step]
            }
        });
        [net, sound].into_iter().chain(battery).collect()
    }

    /// The same in words, for the label.
    pub fn words(&self) -> String {
        let net = match self.net {
            Net::None => "No internet connection".to_string(),
            Net::Cable => "Connected by cable".to_string(),
            Net::Wifi(bars) => format!("Wi-Fi, {bars} of 4 bars"),
            Net::Mobile(bars) => format!("Mobile data, {bars} of 4 bars"),
        };
        let sound = match self.sound {
            None => "No sound output".to_string(),
            Some((_, true)) => "Sound muted".to_string(),
            Some((percent, false)) => format!("Sound {percent}%"),
        };
        let mut words = vec![net, sound];
        if let Some((percent, plugged)) = self.battery {
            words.push(format!("Battery {percent}%{}", if plugged { ", plugged in" } else { "" }));
        }
        words.join(". ")
    }
}

/// The connection and the sound, as one thread brings them.
type Answer = (Net, Option<(u8, bool)>);

/// Reads the signs, and keeps the last answer about the connection and the sound.
pub struct Reader {
    signs: Signs,
    /// Here comes the answer to the last question.
    answer: Receiver<Answer>,
    /// When that question went out.
    asked: Instant,
}

impl Reader {
    /// Asks once and waits at most 1 s, so that the first picture is right already.
    pub fn new() -> Reader {
        let asked = Instant::now();
        let answer = ask();
        let (net, sound) = answer.recv_timeout(EVERY).unwrap_or_default();
        Reader { signs: Signs { net, sound, ..Signs::default() }, answer, asked }
    }

    /// The signs of this moment. It never waits: the connection and the sound are the last ones that Windows told.
    pub fn now(&mut self) -> &Signs {
        let answer = self.answer.try_recv();
        if let Ok(told) = answer {
            (self.signs.net, self.signs.sound) = told;
        }
        // Empty is a question that still waits. A second one would only hang next to it.
        if answer != Err(TryRecvError::Empty) && self.asked.elapsed() >= EVERY {
            self.asked = Instant::now();
            self.answer = ask();
        }
        let date = |style| text(|buf, size| unsafe { GetDateFormatEx(null(), style, null(), null(), buf, size, null()) });
        self.signs.clock = format!("{}  {}", date(DATE_SHORTDATE), time(null()));
        let format: Vec<u16> = "dddd\0".encode_utf16().collect();
        let weekday = text(|buf, size| unsafe { GetDateFormatEx(null(), 0, null(), format.as_ptr(), buf, size, null()) });
        self.signs.day = with_weekday(&weekday, date(DATE_LONGDATE));
        self.signs.battery = battery();
        self.signs.heat = heat::last();
        &self.signs
    }
}

/// The long date with the weekday in front, when the person's own format leaves it out.
fn with_weekday(weekday: &str, date: String) -> String {
    if date.contains(weekday) { date } else { format!("{weekday}, {date}") }
}

/// Asks about the connection and the sound on a thread of its own, because the services behind them can hang.
/// A thread that Windows refuses, or that ends early, closes the channel. The reader counts that as answered.
fn ask() -> Receiver<Answer> {
    let (send, answer) = channel();
    let _ = Builder::new().spawn(move || {
        // The windows crate keeps its way to the connection for all later threads. The last CoUninitialize could unload the code
        // behind it, and the next question would crash. So the first question holds COM open for good.
        static HELD: OnceLock<bool> = OnceLock::new();
        let held = *HELD.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok());
        if !held || unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return;
        }
        let told = (connection(), sound().ok());
        unsafe { CoUninitialize() };
        // Last, so that no second thread starts as long as anything here hangs.
        let _ = send.send(told);
    });
    answer
}

/// How this PC is connected. This way needs no permission for the location, the wlan API would.
fn connection() -> Net {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return Net::None;
    };
    // Windows counts from 0 to 5, the signs from 1 to 4. A strength that it does not tell counts as the weakest.
    let bars = || profile.GetSignalBars().and_then(|strength| strength.Value()).unwrap_or(1).clamp(1, 4);
    if profile.IsWlanConnectionProfile().unwrap_or(false) {
        Net::Wifi(bars())
    } else if profile.IsWwanConnectionProfile().unwrap_or(false) {
        Net::Mobile(bars())
    } else {
        // shortcut: a VPN over Wi-Fi can count as a cable, look for the adapter below it when somebody misses the bars.
        Net::Cable
    }
}

/// How loud this PC is, and whether it is muted. It is an error too when there is no sound output.
fn sound() -> windows::core::Result<(u8, bool)> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let output = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let volume = output.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None)?;
        let percent = (volume.GetMasterVolumeLevelScalar()? * 100.0).round() as u8;
        Ok((percent, volume.GetMute()?.as_bool()))
    }
}

/// The battery, if there is one. Bit 128 means that there is none, and 255 stands for everything that Windows does not know.
fn battery() -> Option<(u8, bool)> {
    let mut power: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    let told = unsafe { GetSystemPowerStatus(&mut power) } != 0;
    let there = told && power.BatteryFlag & 128 == 0 && power.BatteryLifePercent <= 100;
    there.then_some((power.BatteryLifePercent, power.ACLineStatus == 1))
}

/// This time without seconds, or the one of now for null.
pub fn time(at: *const SYSTEMTIME) -> String {
    text(|buf, size| unsafe { GetTimeFormatEx(null(), TIME_NOSECONDS, at, null(), buf, size) })
}

/// One text that Windows writes in the person's own format. Empty when it refuses.
pub(crate) fn text(fill: impl FnOnce(*mut u16, i32) -> i32) -> String {
    let mut buf = [0u16; 80];
    let length = fill(buf.as_mut_ptr(), buf.len() as i32);
    // The length counts the ending zero, and it is 0 when Windows refuses.
    String::from_utf16_lossy(&buf[..length.max(1) as usize - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_changes_at_the_limits_of_its_scale() {
        let nets = [Net::None, Net::Cable, Net::Wifi(1), Net::Wifi(4), Net::Mobile(1), Net::Mobile(4)];
        let nets = nets.map(|net| Signs { net, ..Signs::default() }.glyphs()[0]);
        assert_eq!(nets, ["\u{f384}", "\u{e839}", "\u{e872}", "\u{e701}", "\u{ec37}", "\u{ec3a}"]);

        let sound = |percent, muted| Signs { sound: Some((percent, muted)), ..Signs::default() }.glyphs()[1];
        let loud = [0, 1, 33, 34, 66, 67].map(|percent| sound(percent, false));
        assert_eq!(loud, ["\u{e74f}", "\u{e993}", "\u{e993}", "\u{e994}", "\u{e994}", "\u{e995}"]);
        assert_eq!(sound(80, true), "\u{e74f}");

        let battery = |plugged| [84, 85, 94, 95].map(|percent| Signs { battery: Some((percent, plugged)), ..Signs::default() }.glyphs()[2]);
        assert_eq!(battery(false), ["\u{eba8}", "\u{eba9}", "\u{eba9}", "\u{ebaa}"]);
        assert_eq!(battery(true), ["\u{ebb3}", "\u{ebb4}", "\u{ebb4}", "\u{ebb5}"]);
    }

    #[test]
    fn the_words_are_sentences_without_a_full_stop_at_the_end() {
        let laptop = Signs { net: Net::Wifi(3), sound: Some((40, false)), battery: Some((80, true)), ..Signs::default() };
        assert_eq!(laptop.words(), "Wi-Fi, 3 of 4 bars. Sound 40%. Battery 80%, plugged in");
        let tower = Signs { net: Net::Cable, sound: Some((80, true)), ..Signs::default() };
        assert_eq!(tower.words(), "Connected by cable. Sound muted");
    }

    #[test]
    fn the_long_date_gets_the_weekday_once() {
        assert_eq!(with_weekday("Sunday", "27 December 2026".into()), "Sunday, 27 December 2026");
        assert_eq!(with_weekday("Sunday", "Sunday, December 27, 2026".into()), "Sunday, December 27, 2026");
        assert_eq!(with_weekday("", "27 December 2026".into()), "27 December 2026", "Windows told no weekday");
    }

    #[test]
    fn this_pc_tells_the_date_and_the_time() {
        let mut reader = Reader::new();
        let signs = reader.now();
        let (date, time) = signs.clock.split_once("  ").unwrap_or_default();
        let digits = |text: &str| text.chars().filter(|c| c.is_numeric()).count();
        assert!(digits(date) >= 2 && digits(time) >= 3 && digits(&signs.day) >= 1, "{signs:?}");
        assert_eq!(signs.glyphs().len(), 2 + usize::from(signs.battery.is_some()));
    }
}
