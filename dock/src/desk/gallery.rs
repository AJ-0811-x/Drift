//! "Add widgets": the three sizes as they will look on the wallpaper, with the numbers of now. A click adds one, and one can be dragged out.
use super::{
    pen::{rect, Pen},
    tile::{Size, Tile, SIZES},
};
use crate::{
    draw::Picture,
    glass::{Colours, Screen},
    heat::Heat,
    signs::Signs,
    widgets::{Area, Event, Want, Widget},
};
use serde_json::json;
use std::{sync::Arc, time::Instant};

const DONE: u32 = 9;
const PAD: f32 = 20.0;
const GAP: f32 = 20.0;
const TOP: f32 = 76.0;

#[derive(Default)]
pub struct Gallery {
    heat: Arc<Heat>,
    hover: Option<u32>,
    down: Option<u32>,
}

impl Gallery {
    pub fn new(heat: Arc<Heat>) -> Gallery {
        Gallery { heat, ..Gallery::default() }
    }

    /// How big the pictures are: smaller on a screen where they would fill everything.
    fn shrink(s: &Screen) -> f32 {
        let [w, h] = [s.area[2] - s.area[0], s.area[3] - s.area[1]].map(|v| v as f32 / s.scale);
        if w >= 1000.0 && h >= 640.0 { 0.72 } else { 0.5 }
    }

    /// The three pictures, their lower edges on one line.
    fn boxes(s: &Screen) -> [[f32; 4]; 3] {
        let (part, mut x) = (Self::shrink(s), PAD);
        let low = TOP + Size::Large.points()[1] * part;
        SIZES.map(|(size, ..)| {
            let [w, h] = size.points().map(|v| v * part);
            let at = [x, low - h, w, h];
            x += w + GAP;
            at
        })
    }

    fn sides(s: &Screen) -> [f32; 2] {
        let last = Self::boxes(s)[2];
        [last[0] + last[2] + PAD, last[1] + last[3] + 26.0 + 16.0 + 32.0 + 16.0]
    }

    fn done(s: &Screen) -> [f32; 4] {
        let [w, h] = Self::sides(s);
        [w - PAD - 80.0, h - 16.0 - 32.0, 80.0, 32.0]
    }

    fn told(name: &'static str, id: u32) -> Want {
        Want::Message { name, data: json!({"size": SIZES[id as usize].0.key()}) }
    }
}

impl Widget for Gallery {
    fn update(&mut self, signs: &Signs, _now: Instant) -> Result<Want, String> {
        match &signs.heat {
            Some(new) if !Arc::ptr_eq(new, &self.heat) => self.heat = new.clone(),
            _ => return Ok(Want::Nothing),
        }
        Ok(Want::Redraw)
    }

    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => {
                self.hover = area;
                // Pressed and then away from its picture: from here on the window of the new widget follows the mouse.
                if let Some(id) = self.down.take_if(|id| *id < 3 && area != Some(*id)) {
                    return Ok(Self::told("drag", id));
                }
            }
            Event::Press(id) => (self.down, self.hover) = (Some(id), Some(id)),
            Event::Release(area) => match (self.down.take(), area) {
                (down, Some(DONE)) if down.is_none_or(|d| d == DONE) => return Ok(Want::Close),
                // A release without a press comes from a screen reader.
                (down, Some(id)) if id < 3 && down.is_none_or(|d| d == id) => return Ok(Self::told("add", id)),
                _ => {}
            },
        }
        Ok(Want::Redraw)
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok(Self::sides(s).map(|v| s.px(v)))
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        let pictures = Self::boxes(s).into_iter().zip(SIZES).enumerate();
        let mut all: Vec<Area> = pictures.map(|(n, (r, (_, _, name)))| Area { id: n as u32, rect: rect(s, [r[0], r[1], r[2], r[3] + 26.0]), name: format!("Add a {} widget", name.to_lowercase()) }).collect();
        all.push(Area { id: DONE, rect: rect(s, Self::done(s)), name: "Done".into() });
        all
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let (wide, part) = (Self::sides(s)[0] - 2.0 * PAD, Self::shrink(s));
        let mut pen = Pen { s, c, p, at };
        let (ink, soft, light) = (c.panel[0], pen.soft(), pen.light());
        pen.strong("Add widgets", 17.0, [PAD, 16.0, wide, 22.0], 0.0, ink);
        pen.plain("Click a size to add it, or drag it to where you want it", [PAD, 40.0, wide, 18.0], 0.0, soft);
        for (n, (r, (size, _, name))) in Self::boxes(s).into_iter().zip(SIZES).enumerate() {
            let here = |id| id == Some(n as u32);
            pen.lit([r[0] - 6.0, r[1] - 6.0, r[2] + 12.0, r[3] + 32.0], 22.0, [here(self.hover), here(self.down)]);
            // Only the large one has the room to say that HWiNFO is off.
            let tile = Tile::fresh(size, &self.heat).draw(&self.heat, light, s.scale * part, size != Size::Large);
            let [x, y, ..] = rect(s, r);
            pen.p.put(&tile, at[0] + x, at[1] + y);
            pen.plain(name, [r[0], r[1] + r[3] + 4.0, r[2], 18.0], 0.5, ink);
        }
        pen.button("Done", Self::done(s), [self.hover, self.down].map(|id| id == Some(DONE)));
        Ok(())
    }

    fn words(&self) -> String {
        "Add widgets. Choose small, medium or large".into()
    }
}
