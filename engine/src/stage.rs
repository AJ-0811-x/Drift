//! What one screen shows and what comes next. No window and no graphics card in here, so every case can be tested.
use super::{Event, Show};

/// A soft change takes this long.
const MELT: u64 = 600;
/// Until a picture that was cut in is surely on the screen, the one below it stays.
const SURE: u64 = 100;
/// After this time without playing, only a still picture stays in the memory.
const REST: u64 = 60_000;
/// A driver that was just restarted gets this long to come back.
const BREATH: u64 = 500;

/// A layer in front of the others, invisible until it is ready.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub at: [i32; 4],
    pub show: Show,
    /// Where to go on, in the time of the video or the scene.
    pub place: i64,
    /// False: one picture is enough.
    pub live: bool,
    pub playing: bool,
}

/// What a stage needs done. The real hands make windows and threads, those of the tests write down what was asked.
pub trait Hands {
    fn start(&mut self, start: Start) -> u32;
    fn play(&mut self, id: u32, on: bool);
    /// How far it is now.
    fn place(&self, id: u32) -> i64;
    /// The player ends and leaves its last picture in a new layer. `rested` is the answer.
    fn rest(&mut self, id: u32);
    fn fade(&mut self, id: u32, alpha: u8);
    /// Its screen is at another place now.
    fn carry(&mut self, id: u32, x: i32, y: i32);
    fn end(&mut self, id: u32);
    fn tell(&mut self, event: Event);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    Not,
    /// Since when, and how long it takes.
    Coming(u64, u64),
    Fully,
}

struct Layer {
    id: u32,
    show: Show,
    place: i64,
    live: bool,
    seen: Seen,
    /// Its player is gone, or it has the wrong size. It stays until the next one is there.
    old: bool,
    /// Was asked for its last picture.
    leaving: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Works {
    Yes,
    /// The wish does not, so Ridgeline is there instead.
    Ridgeline,
    /// Not even that. What is there stays.
    Nothing,
}

pub struct Stage {
    pub key: String,
    /// None while the screen is not connected or Explorer is away.
    at: Option<[i32; 4]>,
    show: Show,
    playing: bool,
    /// From back to front.
    layers: Vec<Layer>,
    works: Works,
    /// The graphics driver breaks again and again: nothing may move.
    safe: bool,
    told: bool,
    /// Since when nothing plays.
    quiet: u64,
    not_before: u64,
    /// Where the next layer of the same wallpaper goes on.
    place: i64,
}

impl Stage {
    pub fn new(key: String, show: Show, playing: bool, safe: bool, now: u64) -> Stage {
        Stage { key, at: None, show, playing, layers: vec![], works: Works::Yes, safe, told: false, quiet: now, not_before: 0, place: 0 }
    }

    pub fn want(&mut self, show: &Show, playing: bool, now: u64, hands: &mut dyn Hands) {
        if *show != self.show {
            self.show = show.clone();
            (self.works, self.told, self.place) = (Works::Yes, false, 0);
        }
        if playing != self.playing {
            (self.playing, self.quiet) = (playing, now);
            for l in self.layers.iter().filter(|l| l.live && !l.old && !l.leaving) {
                hands.play(l.id, playing);
            }
        }
        self.settle(now, hands);
    }

    /// Where the screen is now. None: it is not there, or Explorer took all windows with it.
    pub fn put(&mut self, at: Option<[i32; 4]>, now: u64, hands: &mut dyn Hands) {
        if at == self.at {
            return;
        }
        self.remember(hands);
        // When another screen becomes the main one, only the places change. Then everything goes along and plays on.
        let fits = self.at.zip(at).is_some_and(|(before, now)| before[2..] == now[2..]);
        self.at = at;
        for l in &mut self.layers {
            l.old |= !fits;
            if let Some([x, y, ..]) = at {
                hands.carry(l.id, x, y);
            }
        }
        if at.is_none() {
            for l in self.layers.drain(..) {
                hands.end(l.id);
            }
            // What did not work without Explorer can work with it.
            self.works = Works::Yes;
        }
        self.settle(now, hands);
    }

    /// The graphics driver was restarted too often.
    pub fn be_safe(&mut self, why: &str, now: u64, hands: &mut dyn Hands) {
        self.safe = true;
        if !matches!(self.show_now(), Show::Still(_)) {
            hands.tell(Event::CannotShow { key: self.key.clone(), file: Default::default(), why: why.into() });
        }
        self.settle(now, hands);
    }

    /// The first picture is there.
    pub fn ready(&mut self, id: u32, now: u64, hands: &mut dyn Hands) {
        let Some(n) = self.find(id) else { return };
        // The same picture goes on, and nobody may see that. But the light of Ridgeline can have changed meanwhile.
        let same = n > 0 && self.layers[n - 1].show == self.layers[n].show && self.layers[n].show != Show::Ridgeline;
        self.layers[n].seen = Seen::Coming(now, if same { SURE } else { MELT });
        if self.layers[n].show == self.show && !self.told {
            self.told = true;
            hands.tell(Event::Shows { key: self.key.clone() });
        }
    }

    /// The player gave its last picture, which is there in a layer of its own now. False: this is not the stage of that player.
    pub fn rested(&mut self, id: u32, still: u32, now: u64, hands: &mut dyn Hands) -> bool {
        let Some(n) = self.find(id) else { return false };
        let (show, place) = (self.layers[n].show.clone(), hands.place(id));
        // Of a film for an old size of the screen the picture has that size too.
        let old = std::mem::replace(&mut self.layers[n].old, true);
        self.layers.insert(n + 1, Layer { id: still, show, place, live: false, seen: Seen::Coming(now, SURE), old, leaving: false });
        self.settle(now, hands);
        true
    }

    pub fn failed(&mut self, id: u32, why: String, now: u64, hands: &mut dyn Hands) {
        let Some(n) = self.find(id) else { return };
        let show = self.layers[n].show.clone();
        self.drop_player(n, hands);
        if show != self.show_now() || self.works == Works::Nothing {
            return;
        }
        self.works = if show == Show::Ridgeline { Works::Nothing } else { Works::Ridgeline };
        self.place = 0;
        if let Show::Video(file) | Show::Still(file) = show {
            hands.tell(Event::CannotShow { key: self.key.clone(), file, why });
        }
        self.settle(now, hands);
    }

    /// The graphics driver was restarted.
    pub fn lost(&mut self, id: u32, now: u64, hands: &mut dyn Hands) {
        let Some(n) = self.find(id) else { return };
        self.remember(hands);
        self.drop_player(n, hands);
        self.not_before = now + BREATH;
    }

    /// After everything that happens here: does what is due, and says when it wants to be asked again.
    pub fn tick(&mut self, now: u64, hands: &mut dyn Hands) -> Option<u64> {
        if self.not_before > 0 && now >= self.not_before {
            self.not_before = 0;
            self.settle(now, hands);
        }
        let mut next = (self.not_before > 0).then_some(self.not_before);
        let mut soon = |t: u64| next = Some(next.map_or(t, |n| n.min(t)));
        let mut done = 0;
        for (n, l) in self.layers.iter_mut().enumerate() {
            let Seen::Coming(since, long) = l.seen else { continue };
            hands.fade(l.id, if long == SURE { 255 } else { (ease((now - since) as f32 / long as f32) * 255.0) as u8 });
            if now >= since + long {
                (l.seen, done) = (Seen::Fully, n);
            } else {
                soon(if long == SURE { since + long } else { now + 15 });
            }
        }
        // What is covered completely is not needed any more.
        for l in self.layers.drain(..done) {
            hands.end(l.id);
        }
        if let (false, Some(l)) = (self.playing, self.layers.last_mut()) {
            if l.live && l.seen == Seen::Fully && !l.old && !l.leaving {
                if now >= self.quiet + REST {
                    l.leaving = true;
                    hands.rest(l.id);
                } else {
                    soon(self.quiet + REST);
                }
            }
        }
        next
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    fn show_now(&self) -> Show {
        if self.works == Works::Yes { self.show.clone() } else { Show::Ridgeline }
    }

    fn remember(&mut self, hands: &dyn Hands) {
        let show = self.show_now();
        if let Some(l) = self.layers.iter().rev().find(|l| l.show == show && l.seen != Seen::Not) {
            self.place = if l.live { hands.place(l.id) } else { l.place };
        }
    }

    /// A layer that somebody sees stays until the next one is there.
    fn drop_player(&mut self, n: usize, hands: &mut dyn Hands) {
        if self.layers[n].seen == Seen::Not {
            hands.end(self.layers.remove(n).id);
        } else {
            self.layers[n].old = true;
        }
    }

    /// Starts what is missing in front.
    fn settle(&mut self, now: u64, hands: &mut dyn Hands) {
        let show = self.show_now();
        let live = !self.safe && !matches!(show, Show::Still(_));
        // Nobody has seen it and nobody wants it any more.
        while let Some(l) = self.layers.pop_if(|l| l.seen == Seen::Not && (l.show != show || l.old || l.live != live)) {
            hands.end(l.id);
        }
        let Some(at) = self.at else { return };
        if now < self.not_before || self.works == Works::Nothing {
            return;
        }
        if let Some(l) = self.layers.last().filter(|l| l.show == show) {
            if !l.old && (l.leaving || if l.live { live } else { !live || !self.playing }) {
                return;
            }
            self.remember(hands);
        }
        let start = Start { at, show: show.clone(), place: self.place, live, playing: self.playing };
        self.layers.push(Layer { id: hands.start(start), show, place: self.place, live, seen: Seen::Not, old: false, leaving: false });
    }
}

/// Slow, faster, slow again.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [i32; 4] = [0, 0, 2560, 1440];

    /// Writes down what was asked, in short words.
    #[derive(Default)]
    struct Paper {
        said: Vec<String>,
        started: Vec<Start>,
        place: i64,
    }

    impl Hands for Paper {
        fn start(&mut self, start: Start) -> u32 {
            let id = self.started.len() as u32 + 1;
            let name = match &start.show {
                Show::Ridgeline => "ridgeline".into(),
                Show::Video(p) | Show::Still(p) => p.display().to_string(),
            };
            self.said.push(format!("start {id} {name}{}{}", if start.live { "" } else { " still" }, if start.place > 0 { format!(" from {}", start.place) } else { String::new() }));
            self.started.push(start);
            id
        }
        fn play(&mut self, id: u32, on: bool) {
            self.said.push(format!("play {id} {on}"));
        }
        fn place(&self, _: u32) -> i64 {
            self.place
        }
        fn rest(&mut self, id: u32) {
            self.said.push(format!("rest {id}"));
        }
        fn fade(&mut self, id: u32, alpha: u8) {
            if alpha == 255 {
                self.said.push(format!("full {id}"));
            }
        }
        fn carry(&mut self, id: u32, x: i32, y: i32) {
            self.said.push(format!("carry {id} to {x} {y}"));
        }
        fn end(&mut self, id: u32) {
            self.said.push(format!("end {id}"));
        }
        fn tell(&mut self, event: Event) {
            self.said.push(match event {
                Event::Shows { .. } => "shows".into(),
                Event::CannotShow { file, why, .. } => format!("cannot {} {why}", file.display()),
            });
        }
    }

    impl Paper {
        /// What was asked since the last time.
        fn new(&mut self) -> String {
            std::mem::take(&mut self.said).join(", ")
        }
    }

    fn film(name: &str) -> Show {
        Show::Video(name.into())
    }

    /// One screen that has shown the film "a" for ten seconds.
    fn running() -> (Stage, Paper) {
        let (mut s, mut p) = (Stage::new("one".into(), film("a"), true, false, 0), Paper::default());
        s.put(Some(AT), 0, &mut p);
        s.ready(1, 100, &mut p);
        s.tick(700, &mut p);
        assert_eq!(p.new(), "start 1 a, shows, full 1");
        assert_eq!(s.tick(10_000, &mut p), None, "nothing to do between two changes");
        p.place = 9000;
        (s, p)
    }

    #[test]
    fn the_new_wallpaper_melts_in_and_only_then_the_old_one_goes() {
        let (mut s, mut p) = running();
        s.want(&film("b"), true, 10_000, &mut p);
        assert_eq!(p.new(), "start 2 b");
        assert_eq!(s.tick(12_000, &mut p), None, "it is still loading, the old one plays on");
        s.ready(2, 12_000, &mut p);
        assert_eq!(s.tick(12_000, &mut p), Some(12_015));
        assert_eq!(p.new(), "shows");
        s.tick(12_300, &mut p);
        assert_eq!(p.new(), "");
        assert_eq!(s.tick(12_600, &mut p), None);
        assert_eq!(p.new(), "full 2, end 1");
    }

    #[test]
    fn who_changes_their_mind_quickly_gets_the_last_wish_and_nothing_else_stays() {
        let (mut s, mut p) = running();
        s.want(&film("b"), true, 10_000, &mut p);
        s.want(&Show::Still("c".into()), true, 10_010, &mut p);
        assert_eq!(p.new(), "start 2 b, end 2, start 3 c still");
        s.want(&film("a"), true, 10_020, &mut p);
        assert_eq!(p.new(), "end 3", "the first one never went away");
        s.ready(3, 10_030, &mut p);
        assert_eq!(p.new(), "", "a late answer of one that is gone");
    }

    #[test]
    fn a_file_that_cannot_be_played_becomes_ridgeline_and_is_not_tried_again_and_again() {
        let (mut s, mut p) = running();
        s.want(&film("b"), true, 10_000, &mut p);
        s.failed(2, "broken".into(), 10_100, &mut p);
        assert_eq!(p.new(), "start 2 b, end 2, cannot b broken, start 3 ridgeline");
        s.want(&film("b"), true, 11_000, &mut p);
        s.ready(3, 11_000, &mut p);
        s.tick(12_000, &mut p);
        assert_eq!(p.new(), "full 3, end 1", "the old one stayed until then");
        s.want(&film("a"), true, 13_000, &mut p);
        s.want(&film("b"), true, 13_010, &mut p);
        assert_eq!(p.new(), "start 4 a, end 4, start 5 b", "a new wish is a new try");
    }

    #[test]
    fn when_not_even_ridgeline_can_be_drawn_it_stops_trying() {
        let (mut s, mut p) = running();
        s.failed(1, "gone".into(), 10_000, &mut p);
        assert_eq!(p.new(), "cannot a gone, start 2 ridgeline", "what was seen stays for now");
        s.failed(2, "no card".into(), 10_100, &mut p);
        assert_eq!(p.new(), "end 2");
        assert_eq!(s.tick(99_000, &mut p), None);
        s.want(&film("a"), true, 99_000, &mut p);
        assert_eq!(p.new(), "");
        s.put(None, 100_000, &mut p);
        s.put(Some(AT), 101_000, &mut p);
        assert_eq!(p.new(), "end 1, start 3 a", "but Explorer was away, and that is a new try");
    }

    #[test]
    fn after_a_minute_of_rest_only_a_still_stays_and_the_film_goes_on_from_there() {
        let (mut s, mut p) = running();
        s.want(&film("a"), false, 10_000, &mut p);
        assert_eq!(s.tick(10_000, &mut p), Some(70_000));
        assert_eq!(s.tick(70_000, &mut p), None);
        assert_eq!(p.new(), "play 1 false, rest 1");
        s.rested(1, 50, 70_100, &mut p);
        assert_eq!(s.tick(70_100, &mut p), Some(70_200));
        assert_eq!(s.tick(70_200, &mut p), None);
        assert_eq!(p.new(), "full 50, full 50, end 1");
        p.place = 0;
        s.want(&film("a"), true, 500_000, &mut p);
        assert_eq!(p.new(), "start 2 a from 9000");
        s.ready(2, 500_300, &mut p);
        s.tick(500_400, &mut p);
        assert_eq!(p.new(), "full 2, end 50", "cut in, because it is the same picture");
    }

    #[test]
    fn who_comes_back_while_the_film_is_leaving_gets_it_back() {
        let (mut s, mut p) = running();
        s.want(&film("a"), false, 10_000, &mut p);
        s.tick(70_000, &mut p);
        s.want(&film("a"), true, 70_010, &mut p);
        assert_eq!(p.new(), "play 1 false, rest 1");
        s.rested(1, 50, 70_100, &mut p);
        assert_eq!(p.new(), "start 2 a from 9000");
        // And the other way: the wish has changed before the picture came.
        let (mut s, mut p) = running();
        s.want(&film("a"), false, 10_000, &mut p);
        s.tick(70_000, &mut p);
        s.put(None, 70_010, &mut p);
        assert!(!s.rested(1, 50, 70_100, &mut p), "nobody needs the picture");
        assert_eq!(p.new(), "play 1 false, rest 1, end 1");
    }

    #[test]
    fn a_film_that_goes_to_rest_while_the_screen_changes_leaves_no_picture_of_the_old_size() {
        let (mut s, mut p) = running();
        s.want(&film("a"), false, 10_000, &mut p);
        s.tick(70_000, &mut p);
        s.put(Some([0, 0, 1440, 2560]), 70_010, &mut p);
        assert_eq!(p.new(), "play 1 false, rest 1, carry 1 to 0 0, start 2 a from 9000");
        s.rested(1, 50, 70_020, &mut p);
        // The one with the right size is gone before anybody saw it.
        s.lost(2, 70_030, &mut p);
        s.tick(70_600, &mut p);
        assert_eq!(p.new(), "end 2, start 3 a from 9000, full 50, end 1");
    }

    #[test]
    fn the_picture_of_a_resting_film_is_no_business_of_the_other_screen() {
        let (mut other, mut p) = running();
        assert!(!other.rested(7, 50, 70_100, &mut p));
        assert_eq!(p.new(), "", "it once threw the picture away");
    }

    #[test]
    fn a_new_graphics_driver_gets_a_short_pause_and_then_the_film_goes_on() {
        let (mut s, mut p) = running();
        s.lost(1, 10_000, &mut p);
        s.want(&film("a"), true, 10_010, &mut p);
        assert_eq!(p.new(), "", "never a loop without a pause");
        assert_eq!(s.tick(10_010, &mut p), Some(10_500));
        s.tick(10_500, &mut p);
        assert_eq!(p.new(), "start 2 a from 9000");
        // Lost again before anybody saw it.
        s.lost(2, 10_600, &mut p);
        s.tick(11_100, &mut p);
        assert_eq!(p.new(), "end 2, start 3 a from 9000");
        s.be_safe("three times", 11_200, &mut p);
        assert_eq!(p.new(), "cannot  three times, end 3, start 4 a still from 9000");
    }

    #[test]
    fn a_still_picture_does_not_care_about_safe_mode() {
        let (mut s, mut p) = (Stage::new("one".into(), Show::Still("c".into()), true, false, 0), Paper::default());
        s.put(Some(AT), 0, &mut p);
        s.ready(1, 0, &mut p);
        s.tick(600, &mut p);
        s.be_safe("three times", 700, &mut p);
        s.want(&Show::Still("c".into()), false, 800, &mut p);
        assert_eq!(s.tick(99_000, &mut p), None);
        assert_eq!(p.new(), "start 1 c still, shows, full 1");
    }

    #[test]
    fn a_screen_that_only_moves_takes_its_film_along() {
        let (mut s, mut p) = running();
        // Another screen is the main one now, and all places count from there.
        s.put(Some([-2560, 304, 2560, 1440]), 10_000, &mut p);
        assert_eq!(p.new(), "carry 1 to -2560 304");
        s.put(Some([-1440, 0, 1440, 2560]), 11_000, &mut p);
        assert_eq!(p.new(), "carry 1 to -1440 0, start 2 a from 9000", "another size needs another picture");
        assert_eq!(p.started[1].at, [-1440, 0, 1440, 2560]);
    }

    #[test]
    fn it_comes_back_after_explorer_and_follows_the_screen() {
        let (mut s, mut p) = running();
        s.put(None, 10_000, &mut p);
        s.want(&film("a"), true, 10_100, &mut p);
        s.put(Some(AT), 11_000, &mut p);
        assert_eq!(p.new(), "end 1, start 2 a from 9000");
        s.ready(2, 11_200, &mut p);
        s.tick(12_000, &mut p);
        p.new();
        s.put(Some([0, 0, 1440, 2560]), 13_000, &mut p);
        s.ready(3, 13_200, &mut p);
        s.tick(13_300, &mut p);
        assert_eq!(p.new(), "carry 2 to 0 0, start 3 a from 9000, full 3, end 2");
        assert_eq!(p.started[2].at, [0, 0, 1440, 2560]);
    }

    /// Players that answer at any time and in any order.
    #[derive(Default)]
    struct Crowd {
        count: u32,
        /// Number, how it was started, whether it plays, whether it was asked to leave, whether it has answered.
        all: Vec<(u32, Start, bool, bool, bool)>,
        /// These say nothing any more.
        gone: Vec<u32>,
    }

    impl Hands for Crowd {
        fn start(&mut self, start: Start) -> u32 {
            self.count += 1;
            self.all.push((self.count, start.clone(), start.playing, false, false));
            self.count
        }
        fn play(&mut self, id: u32, on: bool) {
            self.all.iter_mut().find(|l| l.0 == id).expect("a player that is gone").2 = on;
        }
        fn place(&self, _: u32) -> i64 {
            5
        }
        fn rest(&mut self, id: u32) {
            self.all.iter_mut().find(|l| l.0 == id).expect("a player that is gone").3 = true;
        }
        fn fade(&mut self, _: u32, _: u8) {}
        fn carry(&mut self, id: u32, x: i32, y: i32) {
            let start = &mut self.all.iter_mut().find(|l| l.0 == id).expect("a player that is gone").1;
            (start.at[0], start.at[1]) = (x, y);
        }
        fn end(&mut self, id: u32) {
            let n = self.all.iter().position(|l| l.0 == id).expect("ended twice");
            self.all.remove(n);
        }
        fn tell(&mut self, _: Event) {}
    }

    #[test]
    fn whatever_happens_in_whatever_order_the_last_wish_is_there_in_the_end() {
        for seed in 1..4000u32 {
            let mut dice = seed;
            let mut chance = |below: u32| {
                dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
                (dice >> 16) % below
            };
            let shows = [film("a"), film("b"), Show::Still("c".into()), Show::Ridgeline];
            let places = [None, Some(AT), Some([0, 0, 1440, 2560]), Some([2560, 0, 2560, 1440])];
            let (mut s, mut c, mut now, mut story) = (Stage::new("one".into(), film("a"), true, false, 0), Crowd::default(), 0u64, vec![]);
            let (mut show, mut playing, mut at) = (film("a"), true, Some(AT));
            s.put(at, 0, &mut c);
            for step in 0..60 {
                now += [1, 20, 200, 700, 61_000][chance(5) as usize];
                let one = (!c.all.is_empty()).then(|| c.all[chance(c.all.len() as u32) as usize].clone()).filter(|l| !c.gone.contains(&l.0));
                match (chance(9), one) {
                    (0, _) => show = shows[chance(4) as usize].clone(),
                    (1, _) => playing = !playing,
                    (2, _) => at = places[chance(4) as usize],
                    (3, Some(l)) if l.1.live => {
                        story.push(format!("{now}: lost {}", l.0));
                        c.gone.push(l.0);
                        s.lost(l.0, now, &mut c);
                    }
                    (4, Some(l)) if seed % 2 == 0 && !l.4 && l.1.show != Show::Ridgeline => {
                        story.push(format!("{now}: failed {}", l.0));
                        c.gone.push(l.0);
                        s.failed(l.0, "broken".into(), now, &mut c);
                    }
                    (5..=7, Some(l)) => answer(&mut s, &mut c, l.0, now),
                    _ => {}
                }
                // The end of the story: the screen is there. And where a file was broken, somebody chooses another one.
                if step == 59 {
                    at = Some(AT);
                    if seed % 2 == 0 {
                        s.want(&film("d"), playing, now, &mut c);
                        show = film("b");
                    }
                }
                s.put(at, now, &mut c);
                s.want(&show, playing, now, &mut c);
                s.tick(now, &mut c);
                // Everything is on its own screen, and only what has the size of it counts as good.
                let fits = |l: &Layer| c.all.iter().any(|o| o.0 == l.id && at.is_some_and(|at| o.1.at[..2] == at[..2] && (l.old || o.1.at == at)));
                assert!(s.layers.iter().all(fits), "seed {seed}: {:?}\n{}", c.all, story.join("\n"));
                story.push(format!("{now}: {show:?} playing {playing} at {at:?} -> {:?}", s.layers.iter().map(|l| (l.id, l.show.clone(), l.live, l.seen, l.old, l.leaving)).collect::<Vec<_>>()));
            }
            // Everybody answers, and nothing else happens.
            for _ in 0..12 {
                for id in c.all.iter().map(|l| l.0).collect::<Vec<_>>() {
                    answer(&mut s, &mut c, id, now);
                }
                now += 700;
                s.tick(now, &mut c);
            }
            let l = &s.layers;
            let fine = l.len() == 1 && l[0].show == s.show_now() && l[0].seen == Seen::Fully && !l[0].old && c.all.len() == 1 && c.all[0].1.at == AT && (!l[0].live || c.all[0].2 == playing);
            assert!(fine, "seed {seed}: {:?}\n{}", c.all, story.join("\n"));
        }

        fn answer(s: &mut Stage, c: &mut Crowd, id: u32, now: u64) {
            let Some(l) = c.all.iter_mut().find(|l| l.0 == id && !c.gone.contains(&id)) else { return };
            if !std::mem::replace(&mut l.4, true) {
                s.ready(id, now, c);
            } else if std::mem::take(&mut l.3) {
                let start = Start { live: false, playing: false, ..l.1.clone() };
                c.count += 1;
                let still = c.count;
                c.all.push((still, start, false, false, true));
                if !s.rested(id, still, now, c) {
                    c.end(still);
                }
            }
        }
    }
}
