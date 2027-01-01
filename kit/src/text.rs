//! Letters and icons, measured and set by DirectWrite. Sizes are in pixels of the real screen.
use crate::node::Style;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
use windows::{
    core::{BOOL, HSTRING, w},
    Win32::Graphics::DirectWrite::*,
};

/// Text that is ready to be drawn.
pub(crate) struct Words {
    pub layout: IDWriteTextLayout,
    pub w: f32,
    pub lines: u32,
    used: Cell<u32>,
}

pub(crate) struct Fonts {
    factory: IDWriteFactory,
    /// For 12, for 14, and for larger text.
    faces: [HSTRING; 3],
    signs: HSTRING,
    /// Numbers of equal width.
    equal: IDWriteTypography,
    ready: RefCell<HashMap<u64, Rc<Words>>>,
    age: Cell<u32>,
}

/// Size, line height, weight and face of a style, for a screen at 100 %.
fn facts(style: Style) -> (f32, f32, i32, usize) {
    match style {
        Style::Small => (12.0, 16.0, 400, 0),
        Style::Body => (14.0, 20.0, 400, 1),
        Style::Strong => (14.0, 20.0, 600, 1),
        Style::Title => (20.0, 28.0, 600, 2),
        Style::Large => (28.0, 36.0, 600, 2),
    }
}

pub(crate) fn line(style: Style, scale: f32) -> f32 {
    (facts(style).1 * scale).round()
}

/// The place in the text that is nearest to `x`.
pub(crate) fn place(layout: &IDWriteTextLayout, x: f32) -> usize {
    let (mut behind, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
    let _ = unsafe { layout.HitTestPoint(x, 1.0, &mut behind, &mut inside, &mut m) };
    m.textPosition as usize + if behind.as_bool() { m.length as usize } else { 0 }
}

/// Where a place in the text is.
pub(crate) fn at(layout: &IDWriteTextLayout, place: usize) -> f32 {
    let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
    let _ = unsafe { layout.HitTestTextPosition(place as u32, false, &mut x, &mut y, &mut m) };
    x
}

/// A text can come from the internet. One line stays one line, and nobody waits because it is as long as a book.
fn tidy(text: &str, lines: u32) -> Cow<'_, str> {
    let most = if lines == 0 { 20_000 } else { 400 * lines as usize };
    let breaks = |c: char| c.is_control() && (lines == 1 || c != '\n');
    if text.len() <= most && !text.contains(breaks) {
        return text.into();
    }
    text.chars().take(most).map(|c| if breaks(c) { ' ' } else { c }).collect::<String>().into()
}

impl Fonts {
    pub fn new() -> windows::core::Result<Fonts> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut all = None;
            factory.GetSystemFontCollection(&mut all, false)?;
            let there = |name: &str| {
                let (mut n, mut yes) = (0, BOOL(0));
                all.as_ref().is_some_and(|a| a.FindFamilyName(&HSTRING::from(name), &mut n, &mut yes).is_ok()) && yes.as_bool()
            };
            let or = |new: &str, old: &str| HSTRING::from(if there(new) { new } else { old }); // Windows 10 does not have the new ones
            let faces = ["Segoe UI Variable Small", "Segoe UI Variable Text", "Segoe UI Variable Display"].map(|f| or(f, "Segoe UI"));
            let signs = or("Segoe Fluent Icons", "Segoe MDL2 Assets");
            let equal = factory.CreateTypography()?;
            equal.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            Ok(Fonts { factory, faces, signs, equal, ready: RefCell::default(), age: Cell::new(0) })
        }
    }

    /// Called for each new view: forgets the texts that have not been seen for a while.
    pub fn tidy(&self) {
        let age = self.age.get() + 1;
        self.age.set(age);
        let mut ready = self.ready.borrow_mut();
        if ready.len() > 600 {
            ready.retain(|_, w| w.used.get() + 1 >= age);
        }
    }

    /// `width`: how much room there is, infinite for measuring. `lines`: at most so many, then "…", or 0.
    pub fn words(&self, text: &str, style: Style, scale: f32, width: f32, lines: u32, centre: bool) -> Rc<Words> {
        let text = &*tidy(text, lines);
        let natural = self.set(text, style, scale, None, 1, false);
        // Most texts have room, and then one layout is enough for measuring and drawing.
        if width >= natural.w && !(centre && lines != 1) && !text.contains('\n') { natural } else { self.set(text, style, scale, Some(width.max(1.0)), lines, centre) }
    }

    pub fn sign(&self, glyph: char, size: f32) -> Rc<Words> {
        self.remember((glyph, size.to_bits()), || self.plain(glyph.encode_utf8(&mut [0; 4]), size))
    }

    fn remember(&self, key: impl Hash, make: impl FnOnce() -> windows::core::Result<IDWriteTextLayout>) -> Rc<Words> {
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        let words = self.ready.borrow_mut().entry(h.finish()).or_insert_with(|| {
            let layout = make().expect("DirectWrite sets a text"); // it fails only without memory
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = unsafe { layout.GetMetrics(&mut m) };
            Rc::new(Words { layout, w: m.widthIncludingTrailingWhitespace.ceil(), lines: m.lineCount, used: Cell::new(0) })
        }).clone();
        words.used.set(self.age.get());
        words
    }

    fn set(&self, text: &str, style: Style, scale: f32, width: Option<f32>, lines: u32, centre: bool) -> Rc<Words> {
        self.remember((text, style as u8, scale.to_bits(), width.map(f32::to_bits), lines, centre), || unsafe {
            let layout = self.layout(text, style, scale, width.unwrap_or(1e6))?;
            if width.is_some() {
                if lines != 1 {
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                }
                if lines > 0 {
                    layout.SetMaxHeight(line(style, scale) * lines as f32)?;
                    let dots = self.factory.CreateEllipsisTrimmingSign(&layout)?;
                    layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &dots)?;
                }
                if centre {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
            }
            Ok(layout)
        })
    }

    /// One line that is never cut, with its capital letters exactly in the middle of the line. Also for a field, which changes with each key and is not
    /// worth remembering.
    pub fn layout(&self, text: &str, style: Style, scale: f32, width: f32) -> windows::core::Result<IDWriteTextLayout> {
        let (size, _, weight, face) = facts(style);
        let (size, high) = (size * scale, line(style, scale));
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.factory.CreateTextFormat(
                &self.faces[face], None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // capital letters of Segoe UI are 0.7 of the size high
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, high, (high / 2.0 + size * 0.35).round())?;
            let layout = self.factory.CreateTextLayout(&wide, &format, width, high)?;
            layout.SetTypography(&self.equal, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 })?;
            Ok(layout)
        }
    }

    /// The places in a text where a caret can stand, also the first and the last one.
    pub fn stops(&self, text: &[u16]) -> Vec<usize> {
        let mut n = 0;
        let Ok(layout) = self.layout(&String::from_utf16_lossy(text), Style::Body, 1.0, 1e6) else { return vec![0, text.len()] };
        unsafe {
            let _ = layout.GetClusterMetrics(None, &mut n); // says only how many there are
            let mut all = vec![DWRITE_CLUSTER_METRICS::default(); n as usize];
            let _ = layout.GetClusterMetrics(Some(&mut all), &mut n);
            let mut at = 0;
            std::iter::once(0).chain(all.iter().map(|c| { at += c.length as usize; at.min(text.len()) })).collect()
        }
    }

    fn plain(&self, sign: &str, size: f32) -> windows::core::Result<IDWriteTextLayout> {
        let wide: Vec<u16> = sign.encode_utf16().collect();
        unsafe {
            let format = self.factory.CreateTextFormat(
                &self.signs, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""),
            )?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size, size)?;
            self.factory.CreateTextLayout(&wide, &format, size * 2.0, size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_from_outside_stays_in_its_line_and_costs_no_time() {
        assert!(matches!(tidy("Lake at dawn, 4K · Pixabay", 1), Cow::Borrowed(_)), "most texts are used as they are");
        assert_eq!(tidy("Lake\r\nat\tdawn\u{0}", 1), "Lake  at dawn ");
        assert_eq!(tidy("one\r\ntwo", 2), "one \ntwo");
        assert_eq!(tidy(&"ü".repeat(1_000_000), 1).chars().count(), 400);
        let f = Fonts::new().unwrap();
        let w = f.words("Lake\nat dawn", Style::Body, 1.0, 1e6, 1, false);
        assert_eq!((w.lines, w.w), (1, f.words("Lake at dawn", Style::Body, 1.0, 1e6, 1, false).w));
    }
}
