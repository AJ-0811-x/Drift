//! The text in a field while somebody works on it: caret, selection, undo. Places are counted in UTF-16, as DirectWrite does it.
use crate::text::Fonts;
use std::ops::Range;

/// Nobody types more than this into one line. It only stops a mistake with the clipboard.
const MOST: usize = 10_000;

type Before = (Vec<u16>, usize, usize);

#[derive(Clone, Debug, Default)]
pub(crate) struct Edit {
    pub text: Vec<u16>,
    pub caret: usize,
    /// The other end of what is chosen. The same as the caret when nothing is.
    pub anchor: usize,
    /// How far a long text is moved to the left.
    pub x: f32,
    /// The places where the caret can stand: never inside a letter with its accents, or inside an emoji.
    stops: Vec<usize>,
    before: Vec<Before>,
    after: Vec<Before>,
    /// Letters that are typed one after the other are one step for "undo".
    typing: bool,
}

/// Letters and numbers, spaces, or signs: where two different ones meet, a word ends.
fn sort(c: u16) -> u8 {
    match char::from_u32(c as u32) {
        Some(c) if c.is_whitespace() => 0,
        Some(c) if !c.is_alphanumeric() && c != '_' => 1,
        _ => 2,
    }
}

impl Edit {
    /// Everything chosen, as after the Tab key.
    pub fn new(text: &str, fonts: &Fonts) -> Edit {
        let mut e = Edit::default();
        e.put(text.encode_utf16().collect(), fonts);
        (e.anchor, e.caret) = (0, e.text.len());
        e
    }

    fn put(&mut self, text: Vec<u16>, fonts: &Fonts) {
        self.stops = fonts.stops(&text);
        self.text = text;
    }

    /// The page has its own mind about the text.
    pub fn replace(&mut self, text: &str, fonts: &Fonts) {
        self.put(text.encode_utf16().collect(), fonts);
        let end = self.text.len();
        (self.caret, self.anchor, self.typing) = (end, end, false);
    }

    pub fn string(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn chosen(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn chosen_text(&self) -> String {
        String::from_utf16_lossy(&self.text[self.chosen()])
    }

    /// The nearest place where the caret can stand.
    fn stop(&self, at: usize) -> usize {
        self.stops.iter().copied().min_by_key(|s| s.abs_diff(at)).unwrap_or(0)
    }

    /// `keep`: the other end of the selection stays.
    pub fn go(&mut self, to: usize, keep: bool) {
        self.caret = self.stop(to);
        if !keep {
            self.anchor = self.caret;
        }
        self.typing = false;
    }

    /// One place, or one word, to the left or to the right of the caret.
    pub fn next(&self, right: bool, word: bool) -> usize {
        let mut at = self.stops.iter().position(|s| *s == self.caret).unwrap_or(0);
        let kind = |n: usize| self.stops.get(n).and_then(|s| self.text.get(*s)).map(|c| sort(*c));
        if !right {
            at = at.saturating_sub(1);
            while word && at > 0 && (kind(at) == Some(0) || kind(at - 1) == kind(at)) {
                at -= 1;
            }
        } else {
            let first = kind(at);
            at += 1;
            while word && at < self.stops.len() && kind(at) == first {
                at += 1;
            }
            while word && at < self.stops.len() && kind(at) == Some(0) {
                at += 1;
            }
        }
        self.stops.get(at).or(self.stops.last()).copied().unwrap_or(0)
    }

    /// The word around a place, for a double click.
    pub fn word(&self, at: usize) -> Range<usize> {
        let at = at.min(self.text.len().saturating_sub(1));
        let Some(kind) = self.text.get(at).map(|c| sort(*c)) else { return 0..0 };
        let from = self.text[..at].iter().rposition(|c| sort(*c) != kind).map_or(0, |n| n + 1);
        let to = self.text[at..].iter().position(|c| sort(*c) != kind).map_or(self.text.len(), |n| at + n);
        from..to
    }

    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.before.push((self.text.clone(), self.caret, self.anchor));
            if self.before.len() > 100 {
                self.before.remove(0);
            }
        }
        self.typing = typing;
        self.after.clear();
    }

    /// Puts it in place of what is chosen. False when nothing changed.
    pub fn insert(&mut self, new: &str, typing: bool, fonts: &Fonts) -> bool {
        let new: Vec<u16> = new.trim_end_matches(['\r', '\n']).chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().encode_utf16().collect();
        let old = self.chosen();
        let room = MOST.saturating_sub(self.text.len() - old.len());
        let new = &new[..new.len().min(room)];
        if new.is_empty() && old.is_empty() {
            return false;
        }
        self.remember(typing && old.is_empty());
        let mut text = self.text.clone();
        let end = old.start + new.len();
        text.splice(old, new.iter().copied());
        self.put(text, fonts);
        self.caret = self.stop(end);
        self.anchor = self.caret;
        true
    }

    /// Takes away what is chosen, or what is between the caret and this place.
    pub fn erase(&mut self, to: usize, fonts: &Fonts) -> bool {
        let (caret, typing) = (self.caret, self.typing);
        if self.chosen().is_empty() {
            self.anchor = to;
        }
        self.typing = typing;
        let done = self.insert("", false, fonts);
        if !done {
            (self.caret, self.anchor) = (caret, caret);
        }
        done
    }

    /// One step back, or forward again.
    pub fn undo(&mut self, back: bool, fonts: &Fonts) -> bool {
        let Some(step) = (if back { &mut self.before } else { &mut self.after }).pop() else { return false };
        let now = (self.text.clone(), self.caret, self.anchor);
        (if back { &mut self.after } else { &mut self.before }).push(now);
        self.put(step.0, fonts);
        (self.caret, self.anchor, self.typing) = (step.1, step.2, false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(text: &str) -> (Edit, Fonts) {
        let fonts = Fonts::new().unwrap();
        let mut e = Edit::new(text, &fonts);
        e.go(usize::MAX, false);
        (e, fonts)
    }

    #[test]
    fn typing_replaces_what_is_chosen_and_one_undo_takes_back_a_whole_word() {
        let (mut e, f) = edit("sea");
        for c in ["s", "i", "d", "e"] {
            e.insert(c, true, &f);
        }
        assert_eq!(e.string(), "seaside");
        assert!(e.undo(true, &f));
        assert_eq!(e.string(), "sea", "four letters, one step");
        assert!(e.undo(false, &f));
        assert_eq!((e.string().as_str(), e.caret), ("seaside", 7), "and forward again");
        (e.anchor, e.caret) = (3, 7);
        e.insert("gull", false, &f);
        assert_eq!(e.string(), "seagull");
        assert!(!e.undo(false, &f), "after a new change there is no way forward");
    }

    #[test]
    fn the_caret_never_stands_inside_a_letter() {
        let (mut e, f) = edit("ae\u{301}\u{1f600}b"); // a, e with an accent of its own, an emoji of two parts, b
        let mut places = vec![e.caret];
        while e.caret > 0 {
            e.go(e.next(false, false), false);
            places.push(e.caret);
        }
        assert_eq!(places, [6, 5, 3, 1, 0]);
        e.go(4, false);
        assert_ne!(e.caret, 4, "also not with the mouse");
        e.go(5, false);
        assert!(e.erase(e.next(false, false), &f));
        assert_eq!(e.string(), "ae\u{301}b", "the backspace key takes the whole emoji");
    }

    #[test]
    fn words_end_where_the_kind_of_letter_changes() {
        let (mut e, _) = edit("mountain lake, 4K");
        assert_eq!(e.next(false, true), 15);
        e.go(15, false);
        assert_eq!(e.next(false, true), 13, "the comma stands alone");
        e.go(0, false);
        assert_eq!(e.next(true, true), 9, "to the start of the next word");
        assert_eq!(e.word(11), 9..13);
        assert_eq!(e.word(99), 15..17);
        assert_eq!(edit("").0.word(3), 0..0);
    }

    #[test]
    fn a_strange_clipboard_becomes_one_line() {
        let (mut e, f) = edit("");
        e.insert("12345-abcdef\r\n", false, &f);
        assert_eq!(e.string(), "12345-abcdef", "a copied key often has a line end");
        e.insert("a\nb\tc", false, &f);
        assert_eq!(e.string(), "12345-abcdefa b c");
        e.insert(&"x".repeat(1_000_000), false, &f);
        assert_eq!(e.text.len(), MOST);
        assert!(!e.insert("", false, &f) && !e.erase(e.caret, &f), "nothing to do is no change");
    }
}
