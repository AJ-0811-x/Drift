use super::*;
use crate::{
    draw::Words,
    glass::DARK,
    heat,
};
use serde_json::json;
use std::{cell::Cell, rc::Rc, time::Duration};

const S: Screen = Screen { id: 1, area: [0, 0, 1920, 1080], scale: 1.0 };

/// The stopwatch of README.md.
struct Watch {
    from: Option<Instant>,
    ran: Duration,
    shows: u64,
}

// An id that no real widget takes: the one of README.md may be in list.rs.
const WATCH: Entry = Entry { id: "watch-of-the-tests", name: "Stopwatch", make: watch };

fn watch(config: &Value) -> Result<Box<dyn Widget>, String> {
    fields(config, &[])?;
    Ok(Box::new(Watch { from: None, ran: Duration::ZERO, shows: 0 }))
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

/// Grows from 10 to 20 pixels, draws far outside, counts its drop, remembers the last event, and fails when told so.
#[derive(Default)]
struct Probe {
    wide: i32,
    fails: bool,
    dropped: Rc<Cell<u32>>,
    events: Rc<std::cell::RefCell<Vec<Event>>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.dropped.set(self.dropped.get() + 1);
    }
}

impl Widget for Probe {
    fn tick(&mut self, _now: Instant, moves: bool) -> Result<Want, String> {
        if self.wide >= 20 {
            return Ok(Want::Nothing);
        }
        self.wide = if moves { self.wide + 1 } else { 20 };
        Ok(Want::Resize)
    }

    fn event(&mut self, event: Event, _now: Instant) -> Result<Want, String> {
        self.events.borrow_mut().push(event);
        Ok(Want::Nothing)
    }

    fn moving(&self) -> bool {
        self.wide < 20
    }

    fn size(&self, _s: &Screen) -> Result<[i32; 2], String> {
        Ok([self.wide, 10])
    }

    fn goal(&self, _s: &Screen) -> Result<[i32; 2], String> {
        Ok([20, 10])
    }

    fn areas(&self, _s: &Screen) -> Vec<Area> {
        vec![Area { id: 7, rect: [0, 0, 5, 5], name: "Probe".into() }]
    }

    fn draw(&self, _s: &Screen, _c: &Colours, p: &mut Picture, _at: [i32; 2]) -> Result<(), String> {
        p.px.fill(1);
        if self.fails { Err("broken".into()) } else { Ok(()) }
    }

    fn words(&self) -> String {
        "probe".into()
    }
}

fn probe(wide: i32) -> Probe {
    let mut probe = Probe::default();
    probe.wide = wide;
    probe
}

fn instance(probe: Probe) -> Instance {
    Instance { widget: Box::new(probe), hover: None, pressed: false }
}

fn registry() -> Registry {
    let mut all = list::all();
    all.add(WATCH).expect("a new id");
    all
}

fn warm() -> Signs {
    let numbers = [[Some(62), Some(14)], [Some(47), Some(1)], [None; 2], [None; 2], [None; 2]];
    Signs { heat: Some(heat::tests::invented(numbers).into()), ..Signs::default() }
}

#[test]
fn a_registry_has_each_id_once() {
    // `add` in list.rs drops a taken id without a word.
    assert_eq!(include_str!("list.rs").matches("all.add(").count(), list::all().entries().len(), "an id is twice in list.rs");
    let mut all = registry();
    let has: Vec<_> = all.entries().iter().map(|e| (e.id, e.name)).collect();
    assert!(has.contains(&("temperatures", "Temperatures and use")) && has.contains(&(WATCH.id, WATCH.name)), "{has:?}");
    let ids: std::collections::HashSet<_> = has.iter().map(|one| one.0).collect();
    assert_eq!(ids.len(), has.len(), "each id once");
    assert!(all.add(WATCH).is_err() && all.entries().len() == has.len());
    assert!(all.make(WATCH.id, &Value::Null).is_ok() && all.make("no such widget", &Value::Null).is_err());
}

#[test]
fn a_wrong_configuration_makes_nothing() {
    for wrong in [json!(1), json!([]), json!({"shut": true}), json!({"open": "yes"}), json!({"pinned": 1})] {
        assert!(registry().make("temperatures", &wrong).is_err(), "{wrong}");
    }
    for (config, open) in [(Value::Null, false), (json!({}), false), (json!({"open": true}), true)] {
        assert_eq!(registry().make("temperatures", &config).expect("a widget").state(), json!({ "open": open }));
    }
    let pinned = registry().make("temperatures", &json!({"pinned": true})).expect("a widget").state();
    assert_eq!(pinned, json!({ "open": false, "pinned": true }));
}

#[test]
fn two_instances_share_nothing() {
    let (all, start) = (registry(), Instant::now());
    let [mut a, mut b] = [(); 2].map(|_| all.make(WATCH.id, &Value::Null).unwrap());
    assert_eq!(a.button(&S, true, Some([10, 40]), start), Ok(Want::Nothing));
    assert_eq!(a.button(&S, false, Some([10, 40]), start), Ok(Want::Redraw));
    let later = start + Duration::from_secs(3);
    assert_eq!((a.tick(later, true), b.tick(later, true)), (Ok(Want::Redraw), Ok(Want::Nothing)));
    assert_eq!((a.words(), b.words()), ("Stopwatch, 3 seconds".into(), "Stopwatch, 0 seconds".into()));

    let [mut a, mut b] = [(); 2].map(|_| all.make("temperatures", &Value::Null).unwrap());
    let signs = warm();
    assert_eq!((a.update(&signs, start), b.update(&signs, start)), (Ok(Want::Redraw), Ok(Want::Redraw)));
    assert_eq!(a.update(&signs, start), Ok(Want::Nothing), "the same numbers");
    let low = [20, a.size(&S).unwrap()[1] - 10];
    assert_eq!(a.button(&S, false, Some(low), start), Ok(Want::Resize));
    assert_eq!((a.state(), b.state()), (json!({"open": true}), json!({"open": false})));
    assert_eq!(a.update(&Signs::default(), start), Ok(Want::Close));
}

/// The stopwatch is added here only, and is driven by its areas.
#[test]
fn a_widget_is_pressed_released_and_ticks() {
    let (start, seconds) = (Instant::now(), |n| Duration::from_secs(n));
    let mut watch = registry().make(WATCH.id, &Value::Null).unwrap();
    assert_eq!(watch.mouse(&S, Some([70, 40]), false, start), Some(Ok(Want::Nothing)));
    assert_eq!(watch.label(&S), "Reset");
    assert_eq!(watch.mouse(&S, Some([80, 40]), false, start), None, "the same area");
    let click = |watch: &mut Instance, x, at| {
        watch.button(&S, true, Some([x, 40]), at).unwrap();
        watch.button(&S, false, Some([x, 40]), at).unwrap()
    };
    assert_eq!(click(&mut watch, 10, start), Want::Redraw);
    watch.tick(start + seconds(5), true).unwrap();
    click(&mut watch, 10, start + seconds(5));
    watch.tick(start + seconds(9), true).unwrap();
    assert_eq!(watch.words(), "Stopwatch, 5 seconds");
    assert_eq!(click(&mut watch, 70, start + seconds(9)), Want::Redraw);
    assert_eq!(watch.words(), "Stopwatch, 0 seconds");
    watch.mouse(&S, None, false, start);
    assert_eq!(watch.label(&S), watch.words());
    let mut p = Picture::new(200, 100);
    watch.draw(&S, &DARK, &mut p, [10, 10]).unwrap();
    assert!(p.px.iter().any(|pixel| *pixel != 0));
}

#[test]
fn an_error_of_one_widget_leaves_the_other_one() {
    let mut broken = probe(20);
    broken.fails = true;
    let (bad, good) = (instance(broken), instance(probe(20)));
    let mut p = Picture::new(30, 30);
    assert!(bad.draw(&S, &DARK, &mut p, [0, 0]).is_err());
    assert!(good.draw(&S, &DARK, &mut p, [0, 0]).is_ok());
    assert!(instance(probe(0)).size(&S).is_err(), "no width");
}

#[test]
fn a_widget_goes_with_its_instance() {
    let one = probe(0);
    let dropped = one.dropped.clone();
    let one = instance(one);
    assert_eq!(dropped.get(), 0);
    drop(one);
    assert_eq!(dropped.get(), 1);
}

#[test]
fn what_is_drawn_outside_the_size_is_cut_off() {
    let mut p = Picture::new(30, 30);
    instance(probe(20)).draw(&S, &DARK, &mut p, [3, 4]).unwrap();
    for (n, pixel) in p.px.iter().enumerate() {
        let (x, y) = (n as i32 % 30, n as i32 / 30);
        assert_eq!(*pixel, u32::from((3..23).contains(&x) && (4..14).contains(&y)), "{x},{y}");
    }
}

#[test]
fn a_taken_mouse_releases_once() {
    let (watched, now) = (probe(20), Instant::now());
    let events = watched.events.clone();
    let mut one = instance(watched);
    one.button(&S, true, Some([1, 1]), now).unwrap();
    assert!(one.mouse(&S, None, true, now).is_none(), "held, and the hover is as before");
    assert!(one.mouse(&S, None, false, now).is_some());
    assert!(one.mouse(&S, None, false, now).is_none());
    one.button(&S, false, None, now).unwrap();
    assert_eq!(*events.borrow(), [Event::Press(7), Event::Release(None)]);
}

#[test]
fn goal_differs_from_size_until_it_is_there_and_without_moves_at_once() {
    let now = Instant::now();
    let mut slow = instance(probe(10));
    assert_eq!((slow.size(&S), slow.goal(&S)), (Ok([10, 10]), Ok([20, 10])));
    assert_eq!((slow.tick(now, true), slow.moving(), slow.size(&S)), (Ok(Want::Resize), true, Ok([11, 10])));
    assert_eq!((slow.tick(now, false), slow.moving(), slow.size(&S)), (Ok(Want::Resize), false, Ok([20, 10])));
    assert_eq!(slow.tick(now, false), Ok(Want::Nothing), "at rest");
}
