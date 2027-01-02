//! How large a free widget is: one of four ready sizes, or an own one that the person pulled. And which layout has room in it.
use crate::look::WIDGET;
use serde_json::{json, Value};

/// Width and height in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size(pub u16, pub u16);

/// The ready sizes with their name in the file and their name for people. Two small ones and the gap are as wide as a medium one.
pub const SIZES: [(Size, &str, &str); 4] = [(Size::MINI, "XS", "Mini"), (Size::SMALL, "S", "Small"), (Size::MEDIUM, "M", "Medium"), (Size::LARGE, "L", "Large")];

/// An own size is never smaller than this on any side, and never larger than MOST.
pub const LEAST: u16 = 64;
pub const MOST: u16 = 1200;

/// What a size has room for. Each layout begins at its ready size, so nothing is ever squeezed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// A short name and a number.
    Mini,
    /// One wide line.
    Low,
    /// One narrow column.
    Thin,
    /// A name, a number and a word.
    Word,
    Small,
    /// Between the small and the medium one: a narrow left side and a list.
    List,
    Medium,
    Large,
}

impl Size {
    pub const MINI: Size = Size(WIDGET[0], WIDGET[0]);
    pub const SMALL: Size = Size(WIDGET[1], WIDGET[1]);
    pub const MEDIUM: Size = Size(WIDGET[2], WIDGET[1]);
    pub const LARGE: Size = Size(WIDGET[2], WIDGET[2]);

    /// A name, or two numbers. None for what this program does not know: the entry stays in the file.
    pub fn read(v: &Value) -> Option<Size> {
        if let Some((size, ..)) = SIZES.into_iter().find(|(_, key, _)| *v == *key) {
            return Some(size);
        }
        let side = |n: usize| u16::try_from(v[n].as_u64()?).ok().filter(|side| (LEAST..=MOST).contains(side));
        (v.as_array()?.len() == 2).then_some(Size(side(0)?, side(1)?))
    }

    /// What stands in the file. Older programs know only the names, and keep an entry that they cannot read.
    pub fn key(self) -> Value {
        SIZES.iter().find(|s| s.0 == self).map_or_else(|| json!([self.0, self.1]), |s| s.1.into())
    }

    pub fn points(self) -> [f32; 2] {
        [self.0.into(), self.1.into()]
    }

    pub fn name(self) -> String {
        SIZES.iter().find(|s| s.0 == self).map_or_else(|| format!("Own size, {} by {}", self.0, self.1), |s| s.2.into())
    }

    /// The nearest size that is allowed.
    pub fn near([w, h]: [f32; 2]) -> Size {
        let [w, h] = [w, h].map(|v| v.round().clamp(LEAST.into(), MOST.into()) as u16);
        Size(w, h)
    }

    pub fn step(self) -> Step {
        // shortcut: a tall small one keeps its empty middle, until somebody misses a layout for it.
        match self {
            Size(..250, ..96) => Step::Mini,
            Size(_, ..96) => Step::Low,
            Size(..112, ..156) => Step::Mini,
            Size(..112, _) => Step::Thin,
            Size(250.., ..156) => Step::Low,
            Size(..156, 240..) => Step::Thin,
            Size(..156, _) | Size(_, ..156) => Step::Word,
            Size(..250, _) => Step::Small,
            Size(..328, _) => Step::List,
            Size(_, ..328) => Step::Medium,
            _ => Step::Large,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_come_back_from_the_file() {
        for (key, size) in [("S", Size::SMALL), ("M", Size::MEDIUM), ("L", Size::LARGE), ("XS", Size::MINI)] {
            assert_eq!((Size::read(&json!(key)), size.key()), (Some(size), json!(key)));
        }
        assert_eq!((Size::read(&json!([240, 100])), Size(240, 100).key()), (Some(Size(240, 100)), json!([240, 100])));
        assert_eq!(Size::read(&json!([64, 64])).unwrap().key(), json!("XS"), "a ready size gets its name");
        for broken in [json!(null), json!("XL"), json!([63, 100]), json!([100, 1201]), json!([100]), json!([100, 100, 100]), json!(["a", 100]), json!([-80, 100]), json!([80.5, 100]), json!({"0": 80})] {
            assert_eq!(Size::read(&broken), None, "{broken}");
        }
        assert_eq!([Size::SMALL.name(), Size(240, 168).name()], ["Small", "Own size, 240 by 168"]);
        assert_eq!([Size::near([0.0, f32::MAX]), Size::near([100.4, 99.6])], [Size(64, 1200), Size(100, 100)]);
    }

    #[test]
    fn every_size_has_its_layout() {
        let steps = [(72, 72), (64, 64), (249, 95), (250, 72), (72, 156), (64, 400), (112, 112), (155, 239), (249, 120), (250, 155), (156, 156), (249, 900), (264, 156), (327, 400), (328, 156), (900, 327), (328, 328)];
        let steps = steps.map(|(w, h)| Size(w, h).step());
        use Step::*;
        assert_eq!(steps, [Mini, Mini, Mini, Low, Thin, Thin, Word, Word, Word, Low, Small, Small, List, List, Medium, Medium, Large]);
    }
}
