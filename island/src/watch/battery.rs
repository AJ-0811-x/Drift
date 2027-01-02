//! The battery. Windows sends a message when it or the charger changes, and one at the start.
use crate::now::News;

/// Below these it says that the battery is low.
const LOW: [u8; 2] = [20, 10];

#[derive(Default)]
pub struct Battery {
    /// The charger is in.
    pub plugged: bool,
    percent: Option<u8>,
}

impl Battery {
    pub fn level(&mut self, percent: u8) -> Option<News> {
        let before = self.percent.replace(percent)?; // the first message only says how it is
        let passed = LOW.iter().any(|low| before > *low && percent <= *low);
        (passed && !self.plugged).then_some(News::Low(percent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_speaks_only_when_the_battery_is_low_and_the_charger_is_out() {
        let mut b = Battery::default();
        assert_eq!((b.level(15), b.level(21)), (None, None), "the first message only says how it is");
        assert_eq!((b.level(20), b.level(19)), (Some(News::Low(20)), None), "only once");
        assert_eq!(b.level(9), Some(News::Low(9)), "it slept meanwhile and passed 10");
        b.plugged = true;
        assert_eq!((b.level(11), b.level(10)), (None, None), "with the charger in, nobody has to do anything");
    }
}
