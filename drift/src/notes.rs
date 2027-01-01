//! The small texts on the wallpaper (clock, date, numbers of the computer), and the names of the screens.
use crate::{stats::Stats, store::Widgets};
use drift_engine::{Corner, Note, Screen, Theme};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, ENUM_DATE_FORMATS_FLAGS, LOCALE_SMONTHDAY, TIME_NOSECONDS},
        System::SystemInformation::GetLocalTime,
    },
};

/// The texts of this moment, the way this computer writes the time and the date.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Texts {
    pub clock: String,
    pub date: String,
    /// One line for each number.
    pub stats: String,
}

pub fn time_and_date() -> (String, String) {
    write(&unsafe { GetLocalTime() })
}

fn write(at: &SYSTEMTIME) -> (String, String) {
    fn text(call: impl FnOnce(&mut [u16]) -> i32) -> String {
        let mut into = [0; 80];
        let long = call(&mut into).max(1) as usize - 1; // it counts the zero at the end too
        String::from_utf16_lossy(&into[..long])
    }
    let here = PCWSTR::null(); // the language and the choices in Windows' settings
    unsafe {
        let clock = text(|into| GetTimeFormatEx(here, TIME_NOSECONDS, Some(at), here, Some(into)));
        // "d MMMM" or "MMMM d". The flag DATE_MONTHDAY is there for this, but Windows 11 refuses it.
        let day = HSTRING::from(format!("dddd, {}", text(|into| GetLocaleInfoEx(here, LOCALE_SMONTHDAY, Some(into)))));
        (clock, text(|into| GetDateFormatEx(here, ENUM_DATE_FORMATS_FLAGS(0), Some(at), &day, Some(into), here)))
    }
}

/// A line for everything that this computer has.
pub fn numbers(stats: &mut Stats) -> String {
    lines(&stats.read())
}

fn lines(now: &serde_json::Value) -> String {
    let number = |name: &str| now[name].as_u64();
    let battery = number("battery").map(|n| format!("Battery {n}%{}", if n < 100 && now["charging"] == true { " charging" } else { "" }));
    let all = [number("cpu").map(|n| format!("CPU {n}%")), number("memory").map(|n| format!("Memory {n}%")), battery, number("gpu").map(|n| format!("GPU {n} °C"))];
    all.into_iter().flatten().collect::<Vec<_>>().join("\n")
}

/// What stands on this screen.
pub fn notes(widgets: &Widgets, screen: &Screen, texts: &Texts) -> Vec<Note> {
    let here = |place: &str| place.is_empty() || place == screen.key || place == "main" && main(screen);
    let on = widgets.list.iter().filter(|w| !widgets.hidden && w.on && here(&w.screen));
    let note = on.filter_map(|w| {
        let (text, sizes) = match w.kind.as_str() {
            "clock" => (&texts.clock, [30.0, 46.0, 72.0]),
            "date" => (&texts.date, [15.0, 20.0, 28.0]),
            _ => (&texts.stats, [15.0, 20.0, 28.0]),
        };
        let corner = match w.place.as_str() {
            "top-left" => Corner::TopLeft,
            "bottom-left" => Corner::BottomLeft,
            "bottom-right" => Corner::BottomRight,
            _ => Corner::TopRight,
        };
        let size = sizes[w.size.clamp(1, 3) as usize - 1];
        Some(Note { text: text.clone(), corner, size, thin: w.kind == "clock", opacity: w.opacity.min(100) as f32 / 100.0 }).filter(|n| !n.text.is_empty())
    });
    note.collect()
}

pub fn theme(widgets: &Widgets) -> Theme {
    match widgets.theme.as_str() {
        "dark" => Theme::Dark,
        "backed" => Theme::Backed,
        _ => Theme::Light,
    }
}

/// Windows puts the main screen at 0, 0.
pub fn main(screen: &Screen) -> bool {
    screen.at[..2] == [0, 0]
}

pub fn tall(screen: &Screen) -> bool {
    screen.at[3] > screen.at[2]
}

/// "Main screen", "Right screen" and so on, seen from the main one. Two on the same side get numbers, the nearest one first.
pub fn screen_names(screens: &[Screen]) -> Vec<String> {
    let [x, y, wide, high] = screens.iter().find(|s| main(s)).or(screens.first()).map(|s| s.at).unwrap_or_default();
    let place = |s: &Screen| {
        let at = s.at;
        let name = match () {
            _ if at[..2] == [x, y] => "Main screen",
            _ if at[0] + at[2] <= x => "Left screen",
            _ if at[0] >= x + wide => "Right screen",
            _ if at[1] < y => "Upper screen",
            _ => "Lower screen",
        };
        (name, (at[0] + at[2] / 2 - x - wide / 2).abs() + (at[1] + at[3] / 2 - y - high / 2).abs())
    };
    let all: Vec<_> = screens.iter().map(place).collect();
    let name = |(n, (name, far)): (usize, &(&str, i32))| {
        let same: Vec<_> = all.iter().enumerate().filter(|(_, o)| o.0 == *name).collect();
        let nearer = same.iter().filter(|(m, o)| (o.1, *m) < (*far, n)).count();
        if same.len() < 2 { name.to_string() } else { format!("{name} {}", nearer + 1) }
    };
    all.iter().enumerate().map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(key: &str, at: [i32; 4]) -> Screen {
        Screen { key: key.into(), at }
    }

    #[test]
    fn every_screen_gets_a_name_of_its_own() {
        let main = at("m", [0, 0, 2560, 1440]);
        let names = |more: &[[i32; 4]]| {
            let all: Vec<Screen> = [main.clone()].into_iter().chain(more.iter().map(|a| at("x", *a))).collect();
            screen_names(&all).join(", ")
        };
        assert_eq!(names(&[]), "Main screen");
        assert_eq!(names(&[[2560, -304, 1080, 1920]]), "Main screen, Right screen", "an upright one on the right");
        assert_eq!(names(&[[-1920, 900, 1920, 1080], [300, -1080, 1920, 1080], [0, 1440, 1280, 800]]), "Main screen, Left screen, Upper screen, Lower screen");
        assert_eq!(names(&[[4480, 0, 1920, 1080], [2560, 0, 1920, 1080]]), "Main screen, Right screen 2, Right screen 1", "the nearest one is number 1");
        assert_eq!(screen_names(&[at("a", [5, 5, 100, 100]), at("a", [5, 5, 100, 100])]), ["Main screen 1", "Main screen 2"], "none at 0, 0, and two that mirror each other");
        assert!(screen_names(&[]).is_empty());
    }

    #[test]
    fn notes_stand_where_the_person_wants_them() {
        let texts = Texts { clock: "14:05".into(), date: "Sunday, December 27".into(), stats: "CPU 3%".into() };
        let (first, second) = (at("one", [0, 0, 2560, 1440]), at("two", [2560, 0, 1080, 1920]));
        let mut widgets = Widgets::default();
        let shown = |w: &Widgets, s: &Screen| notes(w, s, &texts).iter().map(|n| n.text.clone()).collect::<Vec<_>>();
        assert_eq!(notes(&widgets, &first, &texts), [Note { text: "14:05".into(), corner: Corner::TopRight, size: 30.0, thin: true, opacity: 0.9 }]);
        assert!(shown(&widgets, &second).is_empty(), "only on the main screen");
        for w in &mut widgets.list {
            w.on = true;
        }
        (widgets.list[1].screen, widgets.list[2].screen) = ("two".into(), String::new());
        assert_eq!(shown(&widgets, &first), ["14:05", "CPU 3%"]);
        assert_eq!(shown(&widgets, &second), ["Sunday, December 27", "CPU 3%"]);
        widgets.list[1].size = 3;
        assert_eq!(notes(&widgets, &second, &texts)[0].size, 28.0);
        widgets.hidden = true;
        assert!(shown(&widgets, &first).is_empty() && shown(&widgets, &second).is_empty());
    }

    #[test]
    fn numbers_that_a_computer_does_not_have_are_left_out() {
        assert_eq!(lines(&json!({"cpu": 7, "memory": 45, "battery": 80, "charging": true, "gpu": 51})), "CPU 7%\nMemory 45%\nBattery 80% charging\nGPU 51 °C");
        assert_eq!(lines(&json!({"cpu": null, "memory": 45, "battery": 100, "charging": true, "gpu": null})), "Memory 45%\nBattery 100%");
        assert_eq!(lines(&json!({"memory": 45, "battery": null, "charging": false})), "Memory 45%");
    }

    #[test]
    fn time_and_date_are_the_ones_of_this_computer() {
        let (clock, date) = write(&SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 27, wDayOfWeek: 0, wHour: 14, wMinute: 5, wSecond: 59, wMilliseconds: 0 });
        assert!(clock.contains("05") && !clock.contains("59"), "{clock}");
        assert!(date.contains("27") && date.contains(", ") && !date.contains("2026"), "{date}");
        println!("{clock} | {date}");
    }
}
