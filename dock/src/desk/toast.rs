//! A short line where a widget stood, or above the dock: what just happened, and one button that helps.
use super::pen::{rect, Pen};
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Screen},
    look,
    widgets::{Area, Event, Want, Widget},
};
use serde_json::Value;
use std::time::{Duration, Instant};

const HIGH: f32 = look::ROW;
const PAD: f32 = look::SPACES[2];
const MOST: f32 = 460.0;
/// Long enough to read it and to get there with the mouse.
const STAYS: Duration = Duration::from_secs(6);

/// What its button does.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Undo,
    Desktop,
}

impl Way {
    /// Its words, its message and how wide it is.
    fn button(self) -> (&'static str, &'static str, f32) {
        match self {
            Way::Undo => ("Undo", "undo", 54.0),
            Way::Desktop => ("Show desktop", "desktop", 112.0),
        }
    }
}

pub struct Toast {
    text: String,
    way: Option<Way>,
    until: Option<Instant>,
    hover: bool,
    down: bool,
}

impl Toast {
    pub fn new(text: &str, way: Option<Way>) -> Toast {
        Toast { text: text.into(), way, until: None, hover: false, down: false }
    }

    /// The text, and the whole.
    fn wide(&self, s: &Screen) -> [f32; 2] {
        let text = Words::new(&self.text, look::TEXT[0] * s.scale, s.px(MOST)).w as f32 / s.scale + 2.0;
        [text, text + PAD + self.way.map_or(PAD, |way| way.button().2 + 4.0)]
    }

    fn button(&self, s: &Screen) -> Option<(&'static str, [f32; 4])> {
        let (name, _, wide) = self.way?.button();
        Some((name, [self.wide(s)[1] - wide, 0.0, wide, HIGH]))
    }
}

impl Widget for Toast {
    /// It waits while the mouse is on its button.
    fn tick(&mut self, now: Instant, _moves: bool) -> Result<Want, String> {
        if self.hover {
            self.until = None;
        }
        let end = *self.until.get_or_insert(now + STAYS);
        Ok(if now >= end { Want::Close } else { Want::Nothing })
    }

    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => self.hover = area.is_some(),
            Event::Press(_) => self.down = true,
            Event::Wheel(_) => return Ok(Want::Nothing),
            Event::Release(area) => {
                self.down = false;
                if let Some(way) = self.way.filter(|_| area.is_some()) {
                    return Ok(Want::Message { name: way.button().1, data: Value::Null });
                }
            }
        }
        Ok(Want::Redraw)
    }

    fn round(&self) -> f32 {
        look::NAME
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok([self.wide(s)[1], HIGH].map(|v| s.px(v)))
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        self.button(s).map(|(name, r)| Area { id: 0, rect: rect(s, r), name: name.into() }).into_iter().collect()
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let mut pen = Pen { s, c, p, at };
        pen.plain(&self.text, [PAD, 0.0, self.wide(s)[0], HIGH], 0.0, c.panel[0]);
        if let Some((name, r)) = self.button(s) {
            pen.button(name, r, [self.hover, self.down]);
        }
        Ok(())
    }

    fn words(&self) -> String {
        self.text.clone()
    }
}
