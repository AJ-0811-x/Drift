//! Widgets: panels of the dock that know nothing of windows or clocks. README.md says how to write one.
pub mod list;

use crate::{
    draw::Picture,
    glass::{Colours, Screen},
    signs::Signs,
};
use serde_json::{Map, Value};
use std::time::Instant;

/// A clickable part. `rect` is left, top, width, height in pixels from the widget's corner. `name` is for a screen reader.
pub struct Area {
    pub id: u32,
    pub rect: [i32; 4],
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The area under the mouse changed.
    Hover(Option<u32>),
    /// Left button down on an area.
    Press(u32),
    /// Left button up: on this area, or beside all of them.
    Release(Option<u32>),
    /// The wheel over the widget: 120 for a notch, above zero is up.
    Wheel(i32),
}

#[derive(Debug, PartialEq)]
pub enum Want {
    Nothing,
    Redraw,
    Resize,
    Close,
    Message { name: &'static str, data: Value },
}

pub trait Widget {
    /// New data of the dock. A widget with data of its own reads it in tick.
    fn update(&mut self, _signs: &Signs, _now: Instant) -> Result<Want, String> {
        Ok(Want::Nothing)
    }
    /// `moves` is false while animations are off.
    fn tick(&mut self, _now: Instant, _moves: bool) -> Result<Want, String> {
        Ok(Want::Nothing)
    }
    fn event(&mut self, _event: Event, _now: Instant) -> Result<Want, String> {
        Ok(Want::Nothing)
    }
    /// Still moving: the host asks for the next screen picture.
    fn moving(&self) -> bool {
        false
    }
    /// The corner of its glass, in points.
    fn round(&self) -> f32 {
        crate::look::BIG
    }
    fn size(&self, s: &Screen) -> Result<[i32; 2], String>;
    /// The size at rest; the host places by it.
    fn goal(&self, s: &Screen) -> Result<[i32; 2], String> {
        self.size(s)
    }
    /// What holds now, for host and tests. Asking changes nothing.
    fn state(&self) -> Value {
        Value::Null
    }
    fn areas(&self, _s: &Screen) -> Vec<Area> {
        vec![]
    }
    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String>;
    /// Everything it shows, in words.
    fn words(&self) -> String;
}

pub type Make = fn(&Value) -> Result<Box<dyn Widget>, String>;

#[derive(Clone, Copy)]
pub struct Entry {
    pub id: &'static str,
    pub name: &'static str,
    pub make: Make,
}

#[derive(Default)]
pub struct Registry(Vec<Entry>);

impl Registry {
    /// Err when the id is taken.
    pub fn add(&mut self, entry: Entry) -> Result<(), String> {
        if self.0.iter().any(|e| e.id == entry.id) {
            return Err(format!("there is a widget {} already", entry.id));
        }
        self.0.push(entry);
        Ok(())
    }

    pub fn entries(&self) -> &[Entry] {
        &self.0
    }

    /// Err for an unknown id or a wrong configuration.
    pub fn make(&self, id: &str, config: &Value) -> Result<Instance, String> {
        let entry = self.0.iter().find(|e| e.id == id).ok_or_else(|| format!("there is no widget {id}"))?;
        Ok(Instance { widget: (entry.make)(config)?, hover: None, pressed: false })
    }
}

/// The configuration as an object with no other keys than these. Null is empty. For every `make`.
pub fn fields(config: &Value, known: &[&str]) -> Result<Map<String, Value>, String> {
    let all = match config {
        Value::Null => Map::new(),
        Value::Object(all) => all.clone(),
        _ => return Err("the configuration is not an object".into()),
    };
    match all.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(format!("the configuration has no {key}")),
        None => Ok(all),
    }
}

/// One running widget, as its host holds it. No window, no clock, no borrow of the dock.
pub struct Instance {
    widget: Box<dyn Widget>,
    hover: Option<u32>,
    pressed: bool,
}

impl Instance {
    /// One that is not in the list of the dock's widgets.
    pub fn new(widget: impl Widget + 'static) -> Instance {
        Instance { widget: Box::new(widget), hover: None, pressed: false }
    }

    #[cfg(test)]
    pub fn areas(&self, s: &Screen) -> Vec<Area> {
        self.widget.areas(s)
    }

    pub fn update(&mut self, signs: &Signs, now: Instant) -> Result<Want, String> {
        self.widget.update(signs, now)
    }

    pub fn tick(&mut self, now: Instant, moves: bool) -> Result<Want, String> {
        self.widget.tick(now, moves)
    }

    fn hit(&self, s: &Screen, at: Option<[i32; 2]>) -> Option<u32> {
        let [x, y] = at?;
        let inside = |a: &Area| {
            let [left, top, w, h] = a.rect;
            x >= left && x < left.saturating_add(w) && y >= top && y < top.saturating_add(h)
        };
        self.widget.areas(s).into_iter().find(inside).map(|a| a.id)
    }

    /// `at` is from the widget's corner, None when the mouse is not on it. `held`: its window has the captured mouse.
    /// None back: the same area as before.
    pub fn mouse(&mut self, s: &Screen, at: Option<[i32; 2]>, held: bool, now: Instant) -> Option<Result<Want, String>> {
        if self.pressed && !held {
            self.pressed = false; // the mouse was taken away; the hover follows with the next look
            return Some(self.widget.event(Event::Release(None), now));
        }
        let hover = self.hit(s, at);
        if hover == self.hover {
            return None;
        }
        self.hover = hover;
        Some(self.widget.event(Event::Hover(hover), now))
    }

    pub fn wheel(&mut self, by: i32, now: Instant) -> Result<Want, String> {
        self.widget.event(Event::Wheel(by), now)
    }

    pub fn button(&mut self, s: &Screen, down: bool, at: Option<[i32; 2]>, now: Instant) -> Result<Want, String> {
        let area = self.hit(s, at);
        let event = match (down, area) {
            (true, Some(id)) if !self.pressed => Event::Press(id),
            (false, _) if self.pressed || area.is_some() => Event::Release(area),
            _ => return Ok(Want::Nothing),
        };
        self.pressed = down;
        self.widget.event(event, now)
    }

    pub fn moving(&self) -> bool {
        self.widget.moving()
    }

    pub fn round(&self) -> f32 {
        self.widget.round()
    }

    #[allow(dead_code)] // only tests ask so far
    pub fn state(&self) -> Value {
        self.widget.state()
    }

    pub fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        sane(self.widget.size(s)?)
    }

    pub fn goal(&self, s: &Screen) -> Result<[i32; 2], String> {
        sane(self.widget.goal(s)?)
    }

    /// Draws it with its corner at `at`. What it draws outside its size is put back.
    pub fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let ([w, h], before) = (self.size(s)?, p.clone());
        self.widget.draw(s, c, p, at)?;
        for (n, (pixel, was)) in p.px.iter_mut().zip(&before.px).enumerate() {
            let [x, y] = [n as i32 % before.w - at[0], n as i32 / before.w - at[1]];
            if x < 0 || x >= w || y < 0 || y >= h {
                *pixel = *was;
            }
        }
        Ok(())
    }

    pub fn words(&self) -> String {
        self.widget.words()
    }

    /// The name of the area under the mouse, or everything.
    pub fn label(&self, s: &Screen) -> String {
        let area = self.hover.and_then(|id| self.widget.areas(s).into_iter().find(|a| a.id == id));
        area.map_or_else(|| self.words(), |a| a.name)
    }
}

/// A window of another size cannot be made, or is a mistake.
fn sane(size: [i32; 2]) -> Result<[i32; 2], String> {
    if size.iter().all(|side| (1..=8192).contains(side)) { Ok(size) } else { Err(format!("a widget of {size:?} pixels")) }
}

#[cfg(test)]
mod tests;
