//! A short line above the dock: what just happened to a free widget, and the way back.
use super::pen::{rect, Pen};
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Screen},
    widgets::{Area, Event, Want, Widget},
};
use serde_json::Value;
use std::time::{Duration, Instant};

const HIGH: f32 = 48.0;
const PAD: f32 = 18.0;
const UNDO: f32 = 64.0;
const MOST: f32 = 460.0;
/// Long enough to read it and to get there with the mouse.
const STAYS: Duration = Duration::from_secs(6);

pub struct Toast {
    text: String,
    undo: bool,
    until: Option<Instant>,
    hover: bool,
    down: bool,
}

impl Toast {
    pub fn new(text: &str, undo: bool) -> Toast {
        Toast { text: text.into(), undo, until: None, hover: false, down: false }
    }

    /// The text, and the whole.
    fn wide(&self, s: &Screen) -> [f32; 2] {
        let text = Words::new(&self.text, 13.0 * s.scale, s.px(MOST)).w as f32 / s.scale + 2.0;
        [text, text + 2.0 * PAD + if self.undo { UNDO + 6.0 } else { 0.0 }]
    }

    fn button(&self, s: &Screen) -> [f32; 4] {
        [self.wide(s)[1] - 10.0 - UNDO, 10.0, UNDO, HIGH - 20.0]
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
            Event::Release(area) => {
                self.down = false;
                if area.is_some() {
                    return Ok(Want::Message { name: "undo", data: Value::Null });
                }
            }
        }
        Ok(Want::Redraw)
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok([self.wide(s)[1], HIGH].map(|v| s.px(v)))
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        self.undo.then(|| Area { id: 0, rect: rect(s, self.button(s)), name: "Undo".into() }).into_iter().collect()
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let mut pen = Pen { s, c, p, at };
        pen.plain(&self.text, [PAD, 0.0, self.wide(s)[0], HIGH], 0.0, c.panel[0]);
        if self.undo {
            pen.button("Undo", self.button(s), [self.hover, self.down]);
        }
        Ok(())
    }

    fn words(&self) -> String {
        self.text.clone()
    }
}
