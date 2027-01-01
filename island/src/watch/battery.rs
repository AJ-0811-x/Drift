//! The charger, the battery and the brightness. Windows sends a message when one of them changes, and one at the start.
use crate::now::News;

/// Below these it says that the battery is low.
const LOW: [u8; 2] = [20, 10];
/// ms after the charger changed. Windows has another brightness for each of the two, and nobody asked for that.
const QUIET: u64 = 2000;

#[derive(Default)]
pub struct Battery {
    plugged: Option<bool>,
    percent: Option<u8>,
    bright: Option<u8>,
    /// When the charger changed.
    changed: u64,
}

impl Battery {
    /// The charger is in or out.
    pub fn source(&mut self, now: u64, plugged: bool) -> Option<News> {
        let before = self.plugged.replace(plugged)?; // the first message only says how it is
        self.changed = now;
        (before != plugged).then_some(News::Power(plugged, self.percent?))
    }

    pub fn level(&mut self, percent: u8) -> Option<News> {
        let before = self.percent.replace(percent)?;
        let passed = LOW.iter().any(|low| before > *low && percent <= *low);
        (passed && self.plugged == Some(false)).then_some(News::Low(percent))
    }

    pub fn brightness(&mut self, now: u64, percent: u8) -> Option<News> {
        let before = self.bright.replace(percent)?;
        (before != percent && now >= self.changed + QUIET).then_some(News::Brightness(percent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_speaks_when_the_charger_changes_and_when_the_battery_is_low() {
        let mut b = Battery::default();
        assert_eq!((b.source(0, true), b.level(80), b.brightness(0, 90)), (None, None, None), "the first messages only say how it is");
        assert_eq!(b.source(9000, false), Some(News::Power(false, 80)));
        assert_eq!((b.source(9001, false), b.level(21)), (None, None));
        assert_eq!((b.level(20), b.level(19)), (Some(News::Low(20)), None), "only once");
        assert_eq!(b.level(9), Some(News::Low(9)), "it slept meanwhile and passed 10");
        assert_eq!(b.source(20_000, true), Some(News::Power(true, 9)));
        assert_eq!((b.level(11), b.level(10)), (None, None), "with the charger in, nobody has to do anything");
        assert_eq!(b.brightness(20_100, 70), None, "that was the charger");
        assert_eq!((b.brightness(30_000, 75), b.brightness(30_001, 75)), (Some(News::Brightness(75)), None));
        let mut b = Battery::default();
        assert_eq!((b.source(0, true), b.source(1, false)), (None, None), "a computer without a battery");
    }
}
