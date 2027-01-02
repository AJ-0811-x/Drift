//! The few words under a right click on a free widget.
use super::pen::{rect, Pen};
use crate::{
    draw::Picture,
    glass::{Colours, Screen},
    look,
    widgets::{Area, Event, Want, Widget},
};
use serde_json::Value;
use std::time::Instant;

const WIDE: f32 = 184.0;
const ROW: f32 = look::ROW;
const PAD: f32 = look::AROUND_SMALL;

/// What a row says to the host, and to the person.
type Row = (&'static str, &'static str);

pub struct Menu {
    rows: Vec<Row>,
    hover: Option<u32>,
    down: Option<u32>,
}

impl Menu {
    /// `bar`: it can go into the bar. Not when one of its kind is there already, and never the battery.
    pub fn new(bar: bool) -> Menu {
        let rows = [Some(("edit", "Edit")), bar.then_some(("to_bar", "Move to the bar")), Some(("remove", "Remove"))];
        Menu { rows: rows.into_iter().flatten().collect(), hover: None, down: None }
    }

    /// Under a number in the bar.
    pub fn bar() -> Menu {
        Menu { rows: vec![("to_desk", "Move to the desktop"), ("remove", "Remove")], hover: None, down: None }
    }

    fn row(n: usize) -> [f32; 4] {
        [PAD, PAD + n as f32 * ROW, WIDE - 2.0 * PAD, ROW]
    }
}

impl Widget for Menu {
    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        match event {
            Event::Hover(area) => self.hover = area,
            Event::Press(area) => self.down = Some(area),
            Event::Wheel(_) => return Ok(Want::Nothing),
            Event::Release(area) => {
                let down = self.down.take();
                // Without a press it is a screen reader.
                if let Some((name, _)) = area.filter(|a| down.is_none_or(|d| d == *a)).and_then(|a| self.rows.get(a as usize)) {
                    return Ok(Want::Message { name, data: Value::Null });
                }
            }
        }
        Ok(Want::Redraw)
    }

    fn round(&self) -> f32 {
        look::SMALL
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok([WIDE, 2.0 * PAD + self.rows.len() as f32 * ROW].map(|v| s.px(v)))
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        self.rows.iter().enumerate().map(|(n, (_, text))| Area { id: n as u32, rect: rect(s, Menu::row(n)), name: (*text).into() }).collect()
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String> {
        let mut pen = Pen { s, c, p, at };
        for (n, (_, text)) in self.rows.iter().enumerate() {
            let ([x, y, w, h], id) = (Menu::row(n), Some(n as u32));
            pen.lit([x, y, w, h], look::ROW_SMALL, [self.hover == id, self.down == id]);
            pen.plain(text, [x + 10.0, y, w - 20.0, h], 0.0, c.panel[0]);
        }
        Ok(())
    }

    fn words(&self) -> String {
        self.rows.iter().map(|r| r.1).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_says_what_was_clicked() {
        let mut m = Menu::new(true);
        assert_eq!(m.words(), "Edit, Move to the bar, Remove");
        assert_eq!(Menu::new(false).words(), "Edit, Remove");
        let now = Instant::now();
        let mut click = |down: Option<u32>, up| {
            if let Some(d) = down {
                m.event(Event::Press(d), now).unwrap();
            }
            match m.event(Event::Release(up), now).unwrap() {
                Want::Message { name, .. } => Some(name),
                _ => None,
            }
        };
        assert_eq!((click(Some(1), Some(1)), click(None, Some(2))), (Some("to_bar"), Some("remove")), "with the mouse, and with a screen reader");
        assert_eq!((click(Some(1), Some(2)), click(Some(1), None), click(None, Some(9))), (None, None, None), "let go elsewhere");
    }

    #[test]
    fn every_row_lies_in_the_menu() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (s, m) = (Screen { id: 1, area: [0, 0, 1920, 1080], scale }, Menu::new(true));
            let [w, h] = m.size(&s).unwrap();
            let all = m.areas(&s);
            assert!(all.iter().all(|a| a.rect[0] > 0 && a.rect[0] + a.rect[2] < w && a.rect[1] + a.rect[3] < h), "{scale}");
            assert!(all.windows(2).all(|a| a[0].rect[1] + a[0].rect[3] <= a[1].rect[1] + 1), "{scale}");
        }
    }
}
