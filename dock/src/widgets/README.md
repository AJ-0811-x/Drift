# Widgets

A widget is a panel of the dock. It knows nothing of windows, clocks or the dock: it gets data and events, draws into a picture and says what it wants.
`mod.rs` is the API, `list.rs` has every widget, `temperatures.rs` is one. A widget is one new file and two lines in `list.rs`.

## Write one

A new file in this folder: a struct, `impl Widget` (`size`, `draw` and `words` are needed, the rest has a default), and an `Entry` with a `make`.
This one is a stopwatch:

```rust
use crate::{
    draw::{Picture, Words},
    glass::{Colours, Screen},
    widgets::{fields, Area, Entry, Event, Want, Widget},
};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const ENTRY: Entry = Entry { id: "stopwatch", name: "Stopwatch", make };

fn make(config: &Value) -> Result<Box<dyn Widget>, String> {
    fields(config, &[])?;
    Ok(Box::new(Watch { from: None, ran: Duration::ZERO, shows: 0 }))
}

struct Watch {
    from: Option<Instant>,
    ran: Duration,
    shows: u64,
}

impl Widget for Watch {
    fn tick(&mut self, now: Instant, _moves: bool) -> Result<Want, String> {
        let all = (self.ran + self.from.map_or(Duration::ZERO, |from| now.saturating_duration_since(from))).as_secs();
        Ok(if std::mem::replace(&mut self.shows, all) == all { Want::Nothing } else { Want::Redraw })
    }

    fn event(&mut self, event: Event, now: Instant) -> Result<Want, String> {
        match event {
            Event::Release(Some(0)) => match self.from.take() {
                Some(from) => self.ran += now.saturating_duration_since(from),
                None => self.from = Some(now),
            },
            Event::Release(Some(1)) => (self.from, self.ran, self.shows) = (None, Duration::ZERO, 0),
            _ => return Ok(Want::Nothing),
        }
        Ok(Want::Redraw)
    }

    fn size(&self, s: &Screen) -> Result<[i32; 2], String> {
        Ok([s.px(120.0), s.px(54.0)])
    }

    fn areas(&self, s: &Screen) -> Vec<Area> {
        let area = |(id, x, name): (u32, f32, &str)| Area { id, rect: [s.px(x), s.px(30.0), s.px(60.0), s.px(24.0)], name: name.into() };
        [(0, 0.0, "Start or stop"), (1, 60.0, "Reset")].map(area).into()
    }

    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, [x, y]: [i32; 2]) -> Result<(), String> {
        Words::new(&format!("{} s", self.shows), 13.0 * s.scale, s.px(120.0)).draw(p, x, y, c.panel[0]);
        Ok(())
    }

    fn words(&self) -> String {
        format!("Stopwatch, {} seconds", self.shows)
    }
}
```

## The API

From `mod.rs`. Every method with what it does when it is left out; `size`, `draw` and `words` have no default.

```rust
pub struct Area { pub id: u32, pub rect: [i32; 4] /* left, top, width, height, from the widget's corner */, pub name: String }
pub enum Event { Hover(Option<u32>) /* area under the mouse changed */, Press(u32), Release(Option<u32>) /* None: beside all areas */ }
pub enum Want { Nothing, Redraw, Resize, Close, Message { name: &'static str, data: serde_json::Value } }

pub trait Widget {
    fn update(&mut self, signs: &Signs, now: Instant) -> Result<Want, String>;       // Nothing
    fn tick(&mut self, now: Instant, moves: bool) -> Result<Want, String>;           // Nothing
    fn event(&mut self, event: Event, now: Instant) -> Result<Want, String>;         // Nothing
    fn moving(&self) -> bool;                                                        // false; true asks for the next screen picture
    fn size(&self, s: &Screen) -> Result<[i32; 2], String>;                          // width, height
    fn goal(&self, s: &Screen) -> Result<[i32; 2], String>;                          // size(s): the size at rest
    fn state(&self) -> serde_json::Value;                                            // Null
    fn areas(&self, s: &Screen) -> Vec<Area>;                                        // none
    fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String>;  // your corner is at `at`
    fn words(&self) -> String;
}
```

`Message` has a `name` of your choice and any JSON as `data`. Nobody receives them today: the host only draws again.

When the size changes, the lower right corner of the panel stays: near the right edge of the screen, above the status piece. The host takes the place from
`goal()`: when that is so wide that it reaches over the dock, the panel stands above the dock. On a very low screen the upper edge stops at the top.

## Closing and errors

The host drops the instance when its panel closes: after `Close` or an `Err`, but also by Esc, a click outside, another window in front, a second click on the
chip, or when the dock goes. No event comes then, also between `Press` and `Release`. To clean up (stop a thread, save), implement
`Drop` for your struct, and never panic there.

The text of an `Err`, also from `make`, is thrown away today: nobody shows or keeps it. So test errors through `Instance`, where you get the `Result`.

## Register

Two lines in `list.rs`, nowhere else. The id must be new: with one that is there already, `add` gives `Err`, `all()` ignores it, the first widget stays and
yours is not there. A test in `tests.rs` turns red then.

```rust
#[path = "stopwatch.rs"]
mod stopwatch;
// and in all():
let _ = all.add(stopwatch::ENTRY);
```

## Configure

`make` gets JSON. `fields(config, &["open", "pinned"])` gives the object, takes Null as empty and refuses unknown keys; check the type of each value yourself.
`list::all().make("temperatures", &json!({"open": true}))`.

Registering puts the widget into the menu of the status piece (a right click there, `Dock::widget_rows`), under its `Entry.name`. The menu makes it with
`{"pinned": true}`, so take that key and start pinned; without it the check mark in the menu never shows and the menu cannot close it. The menu leaves a widget out while
`make` without a configuration, `update` and `tick` end in `Want::Close` or an error: that is how a widget says that it has nothing to show.

There is one panel at a time: opening one takes the other away. A chip of its own needs code in `glass.rs`: a click in `Dock::press` that calls `Dock::open_widget`,
as `show_heat` does. `press` still takes every widget panel for the temperatures (`Part::Heat`).

From then on the host does the rest: mouse, updates, ticks, size, closing. Only the left button reaches a widget.

## Reference

Colours are `0xAARRGGBB`. Sizes are pixels of the screen; give your numbers for scale 1 and put them through `s.px`.

```rust
// crate::glass::Screen
pub struct Screen { pub id: isize, pub area: [i32; 4] /* left, top, right, bottom */, pub scale: f32 }
fn px(&self, v: f32) -> i32;                                        // v * scale, rounded

// crate::draw
pub struct Picture { pub w: i32, pub h: i32, pub px: Vec<u32> }    // premultiplied alpha, row by row
Picture::new(w: i32, h: i32) -> Picture;                            // clear
fn round_box(&mut self, [x, y, w, h]: [i32; 4], round: f32, colour: impl Fn(i32) -> u32);  // colour of each row, from 0; round 0.0 is sharp
fn line(&mut self, points: &[[f32; 2]], wide: f32, colour: u32);    // round ends; one point is a dot
fn arc(&mut self, centre: [f32; 2], [radius, wide]: [f32; 2], [from, to]: [f32; 2], colour: u32); // degrees, 0 right, clockwise, from <= to
fn put(&mut self, from: &Picture, x: i32, y: i32);
pub fn over(under: u32, colour: u32, part: f32) -> u32;             // for one pixel of your own
Words::new(text: &str, size: f32, most: i32) -> Words;              // one line, size in pixels, cut with dots after `most` pixels
Words::sign(sign: &str, size: f32, most: i32) -> Words;             // a sign of Segoe Fluent Icons
pub struct Words { pub w: i32, pub h: i32, .. }
fn draw(&self, to: &mut Picture, x: i32, y: i32, colour: u32);      // x, y: upper left corner
```

`Colours` (`crate::glass::Colours`) is light or dark as the taskbar is; take the colour from it, never fix one. For a panel:
`panel[0]` main words, `panel[1]` quiet words; `track` thin lines and the empty part of a ring or bar; `zones[0..3]` cool, warm, too hot;
`ink` signs, `plate[0]` below what is under the mouse, `plate[1]` below what is pressed.
The others belong to the dock and the status piece: `tint`, `plain` (glass, and what replaces it), `edge` (the two lines around a panel), `line` (separator),
`dot` (open app), `lit`, `label` (the name above an icon), `chip` (cool and warm on the dock itself). The panel's ground, shadow and edge are drawn by the host.

```rust
// crate::signs::Signs, what `update` gets. Signs::default() is all empty.
pub struct Signs {
    pub net: Net,                       // crate::signs::Net: None, Cable, Wifi(u8), Mobile(u8)
    pub sound: Option<(u8, bool)>,      // 0 to 100, muted
    pub battery: Option<(u8, bool)>,    // 0 to 100, plugged in
    pub clock: String,                  // short date and time
    pub day: String,                    // long date
    pub heat: Option<Arc<Heat>>,        // crate::heat::Heat: now, hour, spots, free; None while nobody reads
}

// crate::heat::Heat. The parts, in this order (crate::heat::PARTS): processor, graphics card, SSD, memory, mainboard.
pub struct Heat {
    pub now: Numbers,                   // [[Option<i32>; 2]; 5]: for each part [degrees, percent used]
    pub hour: Vec<Numbers>,             // the last of every minute, newest at the end; an unread minute is empty
    pub spots: [Option<i32>; 3],        // degrees: graphics hot spot, graphics memory, hottest spot of the SSD
    pub free: Vec<(char, u64)>,         // drive letter and free GB
}

// Instance, what a host and a test hold. `at` is from the widget's corner.
Registry::make(&self, id: &str, config: &Value) -> Result<Instance, String>;
fn update(&mut self, signs: &Signs, now: Instant) -> Result<Want, String>;
fn tick(&mut self, now: Instant, moves: bool) -> Result<Want, String>;
fn mouse(&mut self, s: &Screen, at: Option<[i32; 2]>, held: bool, now: Instant) -> Option<Result<Want, String>>;  // the hover; None: nothing changed
fn button(&mut self, s: &Screen, down: bool, at: Option<[i32; 2]>, now: Instant) -> Result<Want, String>;          // left button
fn moving(&self) -> bool;
fn state(&self) -> Value;
fn size(&self, s: &Screen) -> Result<[i32; 2], String>;             // Err outside 1..=8192
fn goal(&self, s: &Screen) -> Result<[i32; 2], String>;
fn draw(&self, s: &Screen, c: &Colours, p: &mut Picture, at: [i32; 2]) -> Result<(), String>;
fn words(&self) -> String;
fn label(&self, s: &Screen) -> String;                              // the name of the hovered area, or words()
```

The colour sets for a test are `crate::glass::DARK` and `crate::glass::LIGHT`.

## Test

No window and no clock is needed: `list::all()` (or a `Registry` of your own), `make`, then `update`, `tick`, `mouse`, `button`, `draw`, `words`, `state`.
Take one `Instant` and add to it. `tests.rs` has the stopwatch above.

## Rules

1. Time comes only as `now`; a widget never reads a clock.
2. Order: `make`, `update`, `tick`, only then the first `size` and `draw`. Then each step: clicks, hover, `update`, `tick`. At rest `tick` returns `Nothing`.
   After `Close` or an `Err` nothing more is called.
3. With `moves` false `tick` goes to the end state at once, and `moving` is false.
4. Each `Press` is followed by exactly one `Release`, unless the panel closes first: then no event comes. If the mouse is taken away (pressed and not held), `mouse()` sends `Release(None)`.
   `Release(Some)` may come without a `Press`; who needs a whole click remembers the `Press`.
5. `Redraw`, `Resize` and `Message` all draw again, and give the window another size if `size()` differs from it. A held button stays held. `Message` says that something changed, `state()` says what holds.
6. `Instance::draw` puts back every pixel outside `size()` after the widget drew.
7. After each hover change and each draw the host names the window `label()`. A changed area name needs `Redraw`.
8. Areas have unique ids and no empty names; the first of two overlapping ones wins.
9. An `Instance` borrows nothing and may live, `update` and `tick` without a window. The host keeps, steps and closes it.
10. Any `Err`, also from `draw`, drops only this instance and its window. Never panic (the release build aborts): checked indexing and arithmetic.
11. Match `Event` with `_ =>`.
12. A new widget is its own file and two lines in `list.rs`. Opening it is host code; every widget panel counts as `Part::Heat`.

## Pin and movement

The host (`glass/pinned.rs`) gives every widget panel two things more:

- Movement: it fades in and out. A widget that glides from one size to another gives the size of now in `size`, the one at rest in `goal`, and is `moving`
  meanwhile.
- A pin: a widget whose `state()` has `"pinned": true` after a click stays open without its dock, also after Esc, a click outside or another window in front.
  The button for it is the widget's own, see `PIN_BUTTON` in `temperatures.rs`.
