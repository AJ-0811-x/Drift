//! Draws what a person sees, into files and not on the screen: cargo test -p drift-island --lib pictures -- --ignored
use crate::{draw::*, face::*, now::*, show::*, stage::*};
use std::sync::Arc;
use windows::{
    core::{GUID, HSTRING},
    Win32::{
        Foundation::GENERIC_WRITE,
        Graphics::Imaging::*,
        System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
    },
};

pub fn save(name: &str, p: &Picture) {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\design\out\island");
    std::fs::create_dir_all(&folder).unwrap();
    let write = || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(folder.join(format!("{name}.png")).as_path()), GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null::<GUID>())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(p.w as u32, p.h as u32)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        let bytes: Vec<u8> = p.px.iter().flat_map(|c| (c | 0xff00_0000).to_le_bytes()).collect();
        frame.WritePixels(p.h as u32, p.w as u32 * 4, &bytes)?;
        frame.Commit()?;
        encoder.Commit()
    };
    write().unwrap();
}

const MINUTE: u64 = 60_000;
/// 27 December 2026, 14:52 in India.
pub const TIME: u64 = 1_798_363_320_000;

/// Something of everything. All names are invented.
pub fn full() -> Now {
    let picture = Arc::new(cover());
    Now {
        muted: false,
        deaf: false,
        clock: false,
        agents: vec![],
        back: None,
        week: None,
        team: None,
        closed: vec![],
        under: false,
        time: TIME,
        call: Some(Call { app: "Zoom".into(), since: TIME - 754_000, window: 1, ..Call::default() }),
        meetings: vec![Meeting { title: "Design review".into(), start: TIME + 8 * MINUTE, end: TIME + 38 * MINUTE, join: Some("https://meet.google.com/abc-defg-hij".into()) }],
        timer: Some(Timer { end: TIME + 252_000, paused: None, whole: 600_000, told: false }),
        music: Some(Music {
            app: String::new(),
            title: "Paper Lanterns".into(),
            artist: "The Quiet Coast".into(),
            tint: 0xffff_8a5c,
            picture: Some(picture),
            playing: true,
            at: 83_000,
            told: TIME,
            length: 227_000,
            rate: 1.0,
            can: [true; 3],
            paused: 0,
        }),
        uses: Uses { microphone: Some("Zoom".into()), camera: None },
        news: None,
        battery: Some(76),
        own: vec![],
        messages: Vec::new(),
    }
}

/// The same with an agent that waits, and a window to go back to.
fn waits(now: Now) -> Now {
    Now { agents: crate::claude::invented(now.time, 2, 1, 1), back: Some(crate::now::Back { window: 1, owner: [1; 2], title: "Letter to the landlord".into(), since: now.time }), ..now }
}

/// How it stands on the screen at rest.
fn pill(artist: &Artist, face: Face, form: Form) -> Picture {
    let mut stage = Stage::new(artist.px(100.0) as f32 / 100.0);
    let (w, h) = (face.picture.w, face.picture.h);
    stage.show(0.0, Some(face), None, false);
    let mut p = Picture::new(stage.w, stage.h);
    stage.draw(1.0, &mut p);
    let ([left, top], tiny) = (stage.hit(1.0, 0.0, 0.0).1, matches!(form, Form::Tiny(_) | Form::Line | Form::Brief(..)));
    // What is thin hangs a little below the edge of the screen: that stays in the picture.
    let mut cut = Picture::new(w + if tiny { artist.px(24.0) } else { 2 }, h + 2 + if tiny { top as i32 } else { 0 });
    cut.lay(&p, (cut.w - w) / 2 - left as i32, if tiny { 0 } else { 1 - top as i32 }, 1.0);
    cut
}

fn state(artist: &Artist, now: &Now, form: Form, press: Press) -> Picture {
    pill(artist, artist.main(form, now, press).unwrap(), form)
}

/// Every state in this size, one below the other, on a grey ground.
#[test]
#[ignore]
fn states() {
    use News::*;
    for scale in [1.0, 1.5, 2.0] {
        let artist = Artist::new(scale).unwrap();
        let px = |v: f32| artist.px(v);
        let things = [Thing::Needs, Thing::Back, Thing::Call, Thing::Meeting, Thing::Timer, Thing::Privacy];
        let mut now = waits(full());
        let mut small: Vec<Picture> = things.iter().map(|t| state(&artist, &now, Form::Small(*t, None), None)).collect();
        let tiny: Vec<Picture> = things.iter().map(|t| state(&artist, &now, Form::Tiny(*t), None)).collect();
        let round: Vec<Picture> = things.iter().map(|t| pill(&artist, artist.beside(*t, &now), Form::Small(*t, None))).collect();
        let mut large: Vec<Picture> = things.iter().map(|t| state(&artist, &now, Form::Large(*t), Some((Act::Play, false)))).collect();
        // The other ways in which some of them can look.
        now.call.as_mut().unwrap().muted = true;
        now.timer.as_mut().unwrap().paused = Some(252_000);
        now.music = Some(Music { title: "Rain on a tin roof, two hours of quiet for work and sleep".into(), artist: "Fieldnotes".into(), can: [false, true, false], ..Music::default() });
        now.meetings[0].title = "Quarterly planning with the whole Lisbon team".into();
        now.meetings[0].join = None;
        now.uses = Uses { microphone: Some("Camera".into()), camera: Some("Camera".into()) };
        for t in things.iter().skip(2) {
            small.push(state(&artist, &now, Form::Small(*t, None), None));
            large.push(state(&artist, &now, Form::Large(*t), Some((Act::Mute, true))));
        }
        now.timer = Some(Timer { end: TIME, paused: None, whole: 600_000, told: false });
        small.push(state(&artist, &now, Form::Small(Thing::Timer, None), None));
        large.push(state(&artist, &now, Form::Large(Thing::Timer), None));
        let news: Vec<Picture> = [Low(20), Low(10), TimeUp]
            .into_iter()
            .map(|n| {
                now.news = Some(n);
                state(&artist, &now, Form::News, None)
            })
            .collect();
        let mut all = Picture::new(px(1460.0), px(760.0));
        all.px.fill(0xff5d_6b7a);
        let mut column = |list: &[Picture], x: f32, gap: f32| {
            let mut y = px(20.0);
            for p in list {
                all.lay(p, px(x), y, 1.0);
                y += p.h + px(gap);
            }
        };
        column(&small, 20.0, 14.0);
        column(&news, 330.0, 14.0);
        column(&round, 580.0, 14.0);
        column(&tiny, 630.0, 42.0);
        column(&large[..6], 700.0, 14.0);
        let mut y = px(20.0);
        for p in &large[6..] {
            all.lay(p, px(700.0 + 20.0) + px(360.0), y, 1.0);
            y += p.h + px(14.0);
        }
        save(&format!("states-{}", (scale * 100.0) as i32), &all);
    }
}

/// One picture with every state, with a word above it.
#[test]
#[ignore]
fn overview() {
    use News::*;
    let artist = Artist::new(1.5).unwrap();
    let (pen, px) = (Pen::new().unwrap(), |v: f32| artist.px(v));
    let mut all = Picture::new(px(1400.0), px(800.0));
    // An evening sky, so that black can be judged on something real.
    for (i, c) in all.px.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % all.w) as f32 / all.w as f32, (i as i32 / all.w) as f32 / all.h as f32);
        let hill = |at: f32, high: f32, wave: f32, shift: f32| ((y - at + high * (x * wave + shift).sin()) * all.h as f32).clamp(0.0, 1.0);
        let mix = |a: u32, b: u32, t: f32| (0..3).fold(0xff00_0000, |c, i| c | (((a >> (i * 8) & 255) as f32 * (1.0 - t) + (b >> (i * 8) & 255) as f32 * t) as u32) << (i * 8));
        let sky = if y < 0.5 { mix(0x33_507e, 0x8a_86ad, y * 2.0) } else { mix(0x8a_86ad, 0xe9_b59a, y * 2.0 - 1.0) };
        let far = mix(sky, 0x6d_6b8f, hill(0.80, 0.05, 5.0, 0.6) * 0.85);
        *c = mix(mix(far, 0x47_4a70, hill(0.88, 0.04, 7.0, 2.4) * 0.95), 0x2a_2e4c, hill(0.95, 0.03, 9.0, 4.4));
    }
    let mut now = waits(full());
    let word = |all: &mut Picture, text: &str, x: f32, y: f32| pen.words(text, 13.0 * 1.5, 600, 900).draw(all, px(x), px(y), 0xe6ff_ffff);
    let small = |t, now: &Now| state(&artist, now, Form::Small(t, None), None);
    let large = |t, now: &Now| state(&artist, now, Form::Large(t), None);

    word(&mut all, "Small", 40.0, 40.0);
    let mut y = 62.0;
    for t in [Thing::Needs, Thing::Back, Thing::Call, Thing::Meeting, Thing::Timer, Thing::Privacy] {
        all.lay(&small(t, &now), px(40.0), px(y), 1.0);
        y += 50.0;
    }
    word(&mut all, "Two at a time", 40.0, 394.0);
    for (i, (first, second)) in [(Thing::Call, Thing::Privacy), (Thing::Timer, Thing::Needs)].into_iter().enumerate() {
        all.lay(&state(&artist, &now, Form::Small(first, Some(second)), None), px(40.0 + 170.0 * i as f32), px(416.0), 1.0);
    }
    word(&mut all, "Short news", 330.0, 40.0);
    let mut y = 62.0;
    for n in [Low(20), TimeUp] {
        now.news = Some(n);
        all.lay(&state(&artist, &now, Form::News, None), px(330.0), px(y), 1.0);
        y += 50.0;
    }
    word(&mut all, "Over a maximised window", 40.0, 510.0);
    for (i, t) in [Thing::Timer, Thing::Needs].into_iter().enumerate() {
        let window = [px(40.0 + 270.0 * i as f32) as f32, px(532.0) as f32, px(250.0) as f32, px(120.0) as f32];
        all.round_box(window, px(4.0) as f32, 0xfff3_f3f5);
        all.round_box([window[0], window[1], window[2], px(32.0) as f32], px(4.0) as f32, 0xffdf_e1e8);
        let tiny = state(&artist, &now, Form::Tiny(t), None);
        all.lay(&tiny, (window[0] + window[2] / 2.0) as i32 - tiny.w / 2, window[1] as i32, 1.0);
    }
    word(&mut all, "Large, under the mouse", 600.0, 40.0);
    let mut y = [62.0, 62.0];
    for (i, t) in [(0, Thing::Music), (0, Thing::Call), (1, Thing::Meeting), (1, Thing::Timer), (1, Thing::Privacy)] {
        let p = large(t, &now);
        all.lay(&p, px(600.0 + 380.0 * i as f32), px(y[i]), 1.0);
        y[i] += p.h as f32 / 1.5 + 16.0;
    }
    now.call.as_mut().unwrap().muted = true;
    all.lay(&large(Thing::Call, &now), px(600.0), px(y[0]), 1.0);
    save("overview", &all);
}

/// Everything hangs from the edge, the time beside music and microphone, and the quick tools.
#[test]
#[ignore]
fn slice_3() {
    let artist = Artist::new(1.5).unwrap();
    let px = |v: f32| artist.px(v);
    let mut now = full();
    now.week = Some((18, u64::MAX));
    now.timer = None;
    let mut list = vec![state(&artist, &now, Form::Small(Thing::Music, None), None), state(&artist, &now, Form::Small(Thing::Privacy, None), None), state(&artist, &now, Form::Tools, None)];
    list.push(state(&artist, &now, Form::Large(Thing::Music), None));
    (now.muted, now.timer) = (true, full().timer);
    list.push(state(&artist, &now, Form::Line, None));
    list.push(state(&artist, &now, Form::Small(Thing::Music, None), None));
    list.push(state(&artist, &now, Form::Tools, None));
    (now.muted, now.timer, now.music, now.week) = (false, None, None, None);
    now.meetings.clear();
    list.push(state(&artist, &now, Form::Tools, None));
    let mut all = Picture::new(px(460.0), list.iter().map(|p| p.h + px(24.0)).sum::<i32>() + px(12.0));
    all.px.fill(0xff9f_b0c4);
    let mut y = px(12.0);
    for p in &list {
        all.lay(p, (all.w - p.w) / 2, y, 1.0);
        y += p.h + px(24.0);
    }
    save("edge", &all);
}

/// The line at rest, in a call, and muted. Below the panel of a call in which the person muted in the app.
#[test]
#[ignore]
fn muted_line() {
    let artist = Artist::new(2.0).unwrap();
    let px = |v: f32| artist.px(v);
    let call = |quiet| crate::now::Call { app: "Microsoft Teams".into(), since: drift_common::now() - 3_725_000, quiet, ..Default::default() };
    let now = |quiet| Now { call: Some(call(quiet)), ..Now::default() };
    let lost = || Now { call: Some(crate::now::Call { app: "Google Meet".into(), lost: true, ..call(Some(true)) }), ..Now::default() };
    let list = [
        state(&artist, &Now::default(), Form::Line, None),
        state(&artist, &now(Some(false)), Form::Tiny(Thing::Call), None),
        state(&artist, &now(Some(true)), Form::Tiny(Thing::Call), None),
        state(&artist, &now(Some(true)), Form::Small(Thing::Call, None), None),
        state(&artist, &now(Some(true)), Form::Large(Thing::Call), None),
        state(&artist, &lost(), Form::Tiny(Thing::Call), None),
        state(&artist, &lost(), Form::Small(Thing::Call, None), None),
        state(&artist, &lost(), Form::Large(Thing::Call), None),
        state(&artist, &Now { call: Some(crate::now::Call { app: "Google Meet".into(), blind: true, ..call(None) }), ..Now::default() }, Form::Large(Thing::Call), None),
    ];
    let mut all = Picture::new(px(460.0), list.iter().map(|p| p.h + px(24.0)).sum::<i32>() + px(12.0));
    all.px.fill(0xff9f_b0c4);
    let mut y = px(12.0);
    for p in &list {
        all.lay(p, (all.w - p.w) / 2, y, 1.0);
        y += p.h + px(24.0);
    }
    save("muted", &all);
}

/// The line in real size with no agent, with 1, 2, 5, 6 and 20, in a call, and muted. Below over a window: a timer and a call, without agents and with 20.
#[test]
#[ignore]
fn line_real() {
    let artist = Artist::new(1.0).unwrap();
    let now = |[works, done, needs]: [usize; 3]| Now { time: TIME, agents: crate::claude::invented(TIME, works, done, needs), ..Now::default() };
    let call = || Some(crate::now::Call { app: "Microsoft Teams".into(), since: TIME - 754_000, quiet: Some(false), ..Default::default() });
    let timer = || Some(crate::now::Timer { end: TIME + 252_000, paused: None, whole: 600_000, told: false });
    let mut list: Vec<Picture> = [[0, 0, 0], [1, 0, 0], [1, 0, 1], [3, 1, 1], [3, 2, 1], [12, 5, 3]].map(|a| state(&artist, &now(a), Form::Line, None)).into();
    list.push(state(&artist, &Now { call: call(), ..now([3, 1, 1]) }, Form::Tiny(Thing::Call), None));
    list.push(state(&artist, &Now { muted: true, ..now([3, 1, 1]) }, Form::Line, None));
    for agents in [[0, 0, 0], [12, 5, 3]] {
        list.push(state(&artist, &Now { timer: timer(), ..now(agents) }, Form::Brief(Thing::Timer, None), None));
        list.push(state(&artist, &Now { call: call(), ..now(agents) }, Form::Brief(Thing::Call, None), None));
    }
    let mut all = Picture::new(200, 48 * list.len() as i32);
    all.px.fill(0xff9f_b0c4);
    for (i, p) in list.iter().enumerate() {
        all.lay(p, (all.w - p.w) / 2, 48 * i as i32 + (48 - p.h) / 2, 1.0);
    }
    save("line-real", &all);
}

/// The invented cover as a file, to try the island with a player.
#[test]
#[ignore]
fn cover_file() {
    save("cover", &cover());
}

/// The frames of a movement, one below the other in columns: 60 a second, every second one.
#[test]
#[ignore]
fn film() {
    let artist = Artist::new(1.0).unwrap();
    let (mut now, mut stage) = (full(), Stage::new(1.0));
    now.uses = Uses::default();
    let second = |form: Form, now: &Now| match form {
        Form::Small(Thing::Call | Thing::Timer, _) => None,
        Form::Small(_, Some(t)) => Some(artist.beside(t, now)),
        _ => None,
    };
    // When what comes, in frames.
    let story = [
        (0, Form::Small(Thing::Music, None)),
        (30, Form::Small(Thing::Call, Some(Thing::Music))),
        (60, Form::Large(Thing::Call)),
        (90, Form::Small(Thing::Call, Some(Thing::Music))),
        (120, Form::Small(Thing::Music, None)),
        (150, Form::Large(Thing::Music)),
        (156, Form::Small(Thing::Music, None)), // turned around on the way
        (180, Form::Tiny(Thing::Music)),
        (210, Form::Small(Thing::Music, None)),
        (240, Form::News),
        (270, Form::Away),
    ];
    let (cols, sheet) = (5, 30); // pictures side by side, and on one sheet
    let (mut p, mut all) = (Picture::new(stage.w, stage.h), Picture::new(0, 0));
    let mut spent = std::time::Duration::ZERO;
    for frame in 0..300 {
        let time = frame as f64 / 60.0;
        if let Some((_, form)) = story.iter().find(|(at, _)| *at == frame) {
            now.news = Some(News::TimeUp);
            stage.show(time, artist.main(*form, &now, None), second(*form, &now), true);
        }
        let start = std::time::Instant::now();
        stage.draw(time, &mut p);
        spent += start.elapsed();
        if frame % 2 == 0 {
            let n = frame / 2 % sheet;
            if n == 0 {
                all = Picture::new(cols * (stage.w + 8), sheet / cols * (stage.h + 8));
                all.px.fill(0xffc9_d3de);
            }
            let (x, y) = (n % cols * (stage.w + 8), n / cols * (stage.h + 8));
            all.round_box([x as f32, y as f32, stage.w as f32, stage.h as f32], 0.0, 0xff9f_b0c4);
            all.lay(&p, x, y, 1.0);
            if n == sheet - 1 {
                save(&format!("film-{}", frame / 2 / sheet + 1), &all);
            }
        }
    }
    println!("one frame takes {:.2} ms", spent.as_secs_f32() * 1000.0 / 300.0);
}

/// The button in the tools and the chart: some projects, one, none at work, and the worst case. And how long the largest takes.
#[test]
#[ignore]
fn team() {
    use crate::claude::{made_up, worst};
    for scale in [1.0, 1.5] {
        let mut artist = Artist::new(scale).unwrap();
        let name = |what: &str| format!("team-{what}-{}", (scale * 100.0) as i32);
        let mut now = Now { week: Some((38, u64::MAX)), team: Some(made_up(TIME)), ..full() };
        save(&name("tools"), &state(&artist, &now, Form::Tools, Some((Act::Chart, false))));
        let show = |artist: &Artist, now: &Now, what: &str| {
            let start = std::time::Instant::now();
            let face = artist.main(Form::Chart, now, None).unwrap();
            let made = start.elapsed();
            let (w, h) = (face.picture.w, face.picture.h);
            let mut stage = Stage::new(scale);
            stage.show(0.0, Some(face), None, false);
            let mut p = Picture::new(stage.w, stage.h);
            let start = std::time::Instant::now();
            stage.draw(1.0, &mut p);
            println!("{}: {w} x {h}, made in {made:?}, a frame in {:?}", name(what), start.elapsed());
            p.px.iter_mut().for_each(|c| *c = over(0xff8a_94a0, *c | 0xff00_0000, (*c >> 24) as f32 / 255.0));
            save(&name(what), &p);
        };
        show(&artist, &now, "chart");
        let quiet = |n: usize| made_up(TIME).into_iter().filter(|p| !p.leads).take(n).map(|mut p| { p.chats.clear(); p }).collect();
        now.team = Some(quiet(5));
        show(&artist, &now, "quiet");
        now.team = Some(made_up(TIME).into_iter().filter(|p| !p.leads).take(1).collect());
        show(&artist, &now, "one");
        now.team = Some(made_up(TIME).into_iter().filter(|p| !p.leads).take(2).collect());
        show(&artist, &now, "two");
        now.team = Some(worst(TIME));
        show(&artist, &now, "worst");
        artist.screen = [1880.0, 1000.0];
        show(&artist, &now, "worst-large-screen");
    }
}

/// The quick tools with own buttons: none, one, six, the worst names, the mouse on one, too much at once, and what the island says after a press.
#[test]
#[ignore = "writes pictures into design/out/island"]
fn own_buttons() {
    for (scale, name) in [(1.0, "own-100"), (1.5, "own-150")] {
        let artist = Artist::new(scale).unwrap();
        let px = |v: f32| artist.px(v);
        let mut list = vec![];
        let mut add = |now: &Now, press| list.push(state(&artist, now, Form::Tools, press));
        let mut now = full();
        add(&now, None);
        now.own = crate::own::invented(1);
        add(&now, None);
        now.own = crate::own::invented(6);
        now.own[1].icon = Some(cover());
        add(&now, Some((Act::Own(3), false)));
        now.week = Some((18, u64::MAX));
        for (tile, name) in now.own.iter_mut().zip(["WWWWWWWWWWWWWWWWWWWWWWWW", "i", "Besprechungsnotizen 2027", "\u{4f1a}\u{8bae}\u{8bb0}\u{5f55}\u{548c}\u{65e5}\u{7a0b}", "\u{645}\u{644}\u{627}\u{62d}\u{638}\u{627}\u{62a}", "Fotos \u{1f4f7}"]) {
            tile.name = name.into();
        }
        add(&now, Some((Act::Own(1), true)));
        // Too much for one row, and the longest name under the outer button.
        (now.clock, now.agents) = (false, crate::claude::invented(now.time, 3, 2, 1));
        add(&now, Some((Act::Own(0), false)));
        now.own.clear();
        add(&now, None);
        now.clock = true;
        add(&now, None);
        for (name, said, bad) in [("Backup", "Started", false), ("Backup", "Ended with an error", true), ("WWWWWWWWWWWWWWWWWWWWWWWW", "Not found. Was it moved or deleted?", true), ("Notes", "Not while Drift runs as administrator", true)] {
            now.news = Some(News::Own(name.into(), said, bad));
            list.push(state(&artist, &now, Form::News, None));
        }
        let mut all = Picture::new(px(480.0), list.iter().map(|p| p.h + px(20.0)).sum::<i32>() + px(20.0));
        all.px.fill(0xff9f_b0c4);
        let mut y = px(20.0);
        for p in &list {
            all.lay(p, (all.w - p.w) / 2, y, 1.0);
            y += p.h + px(20.0);
        }
        save(name, &all);
    }
}

/// The open island with everything, with the longest of everything, and with each part missing.
#[test]
#[ignore = "writes pictures into design/out/island"]
fn open_island() {
    for (scale, name) in [(1.0, "open-100"), (1.5, "open-150")] {
        let artist = Artist::new(scale).unwrap();
        let px = |v: f32| artist.px(v);
        let everything = || Now { week: Some((38, u64::MAX)), team: Some(crate::claude::made_up(TIME)), own: crate::own::invented(6), ..full() };
        let mut worst = Now { week: Some((20, u64::MAX)), team: Some(crate::claude::worst(TIME)), ..everything() };
        worst.own.iter_mut().for_each(|t| t.name = "WWWWWWWWWWWWWWWWWWWWWWWW".into());
        let list: Vec<Picture> = [
            everything(),
            worst,
            Now { own: vec![], ..everything() },
            Now { team: None, ..everything() },
            Now { week: None, ..everything() },
            Now { week: None, team: None, ..everything() },
            Now { time: TIME, ..Now::default() },
        ]
        .iter()
        .map(|now| state(&artist, now, Form::Tools, None))
        .collect();
        let mut all = Picture::new(px(480.0), list.iter().map(|p| p.h + px(20.0)).sum::<i32>() + px(20.0));
        all.px.fill(0xff9f_b0c4);
        let mut y = px(20.0);
        for p in &list {
            all.lay(p, (all.w - p.w) / 2, y, 1.0);
            y += p.h + px(20.0);
        }
        save(name, &all);
    }
}

/// Every opened card over the tabs of a browser, with its name, light and dark. The name of the file comes from CARDS.
#[test]
#[ignore = "writes pictures into design/out/island"]
fn cards() {
    let call = |c: Call| Now { call: Some(Call { app: "Google Meet".into(), since: TIME - 1_865_000, window: 1, ..c }), ..full() };
    let long = "Quarterly planning with the whole Lisbon team";
    let song = Music { title: "Rain on a tin roof, two hours of quiet for work and sleep".into(), artist: "Fieldnotes and the Long Weather".into(), ..full().music.unwrap() };
    let list = [
        ("Call", call(Call::default()), Thing::Call),
        ("Muted in the app", call(Call { quiet: Some(true), ..Call::default() }), Thing::Call),
        ("Was muted, not seen now", call(Call { quiet: Some(true), lost: true, ..Call::default() }), Thing::Call),
        ("Off for all apps", Now { muted: true, ..call(Call { muted: true, ..Call::default() }) }, Thing::Call),
        ("Meeting", full(), Thing::Meeting),
        ("Long title", Now { meetings: vec![Meeting { title: long.into(), start: TIME + 10 * MINUTE, ..full().meetings.remove(0) }], ..full() }, Thing::Meeting),
        ("Timer", full(), Thing::Timer),
        ("Time is up", Now { timer: Some(Timer { end: TIME, paused: None, whole: 600_000, told: false }), ..full() }, Thing::Timer),
        ("Music", full(), Thing::Music),
        ("Long title, no length", Now { music: Some(Music { length: 0, can: [false, true, false], ..song }), ..full() }, Thing::Music),
        ("Microphone in use", Now { uses: Uses { microphone: Some("Voice Recorder".into()), camera: None }, ..full() }, Thing::Privacy),
        ("Both in use", Now { uses: Uses { microphone: Some("Camera".into()), camera: Some("Camera".into()) }, ..full() }, Thing::Privacy),
    ];
    for (scale, size) in [(1.0, "100"), (1.5, "150")] {
        let artist = Artist::new(scale).unwrap();
        let (px, s, pen) = (|v: f32| artist.px(v), scale, Pen::new().unwrap());
        let (wide, high) = (560.0, 150.0);
        let mut all = Picture::new(px(2.0 * wide), px(high * list.len() as f32));
        for (column, [bar, tab, ink]) in [[0xffde_e1e6, 0xffff_ffff, 0xff3c_4043], [0xff20_2124, 0xff35_363a, 0xffe8_eaed]].into_iter().enumerate() {
            for (row, (what, now, thing)) in list.iter().enumerate() {
                let (left, top) = (column as f32 * wide * s, row as f32 * high * s);
                all.round_box([left, top, wide * s, 38.0 * s], 0.0, bar);
                all.round_box([left, top + 36.0 * s, wide * s, (high - 36.0) * s], 0.0, tab);
                for (i, tab_name) in ["Inbox", "Holiday plans", "Recipes for two", "Weather"].iter().enumerate() {
                    let x = left + (4.0 + 138.0 * i as f32) * s;
                    if i == 1 {
                        all.round_box([x, top + 6.0 * s, 134.0 * s, 34.0 * s], 8.0 * s, tab);
                    }
                    pen.words(tab_name, 12.0 * s, 400, px(110.0)).draw(&mut all, x as i32 + px(14.0), top as i32 + px(21.0), ink);
                }
                pen.words(what, 11.0 * s, 400, px(95.0)).draw(&mut all, left as i32 + px(6.0), top as i32 + px(138.0), ink);
                let p = state(&artist, now, Form::Large(*thing), None);
                all.lay(&p, left as i32 + (px(wide) - p.w) / 2, top as i32 + px(6.0), 1.0);
            }
        }
        save(&format!("cards-{}-{size}", std::env::var("CARDS").unwrap_or("now".into())), &all);
    }
}

/// What runs, in words over title bars with the tabs of a browser: every activity, two at once and the longest of each.
#[test]
#[ignore = "writes pictures into design/out/island"]
fn over_windows() {
    use Thing::{Back, Needs};
    let timer = |end, whole| Some(Timer { end: TIME + end, paused: None, whole, told: false });
    let muted = || Now { muted: true, call: Some(Call { muted: true, ..full().call.unwrap() }), ..full() };
    let lost = || Now { call: Some(Call { quiet: Some(true), lost: true, ..full().call.unwrap() }), ..full() };
    let tiny = Form::Tiny(Thing::Call);
    let list: [(Now, Form); 20] = [
        (lost(), Form::Brief(Thing::Call, None)),
        (lost(), Form::Brief(Thing::Timer, None)),
        (lost(), Form::Brief(Thing::Timer, Some(Thing::Call))),
        (full(), tiny),
        (muted(), tiny),
        (lost(), tiny),
        (full(), Form::Brief(Thing::Timer, None)),
        (full(), Form::Brief(Thing::Call, None)),
        (muted(), Form::Brief(Thing::Call, None)),
        (full(), Form::Brief(Thing::Meeting, None)),
        (full(), Form::Brief(Thing::Privacy, None)),
        (Now { uses: Uses { microphone: None, camera: Some("Camera".into()) }, ..full() }, Form::Brief(Thing::Privacy, None)),
        (waits(full()), Form::Small(Needs, None)),
        (Now { timer: timer(7_199_000, 7_200_000), ..full() }, Form::Brief(Thing::Timer, None)),
        (Now { timer: timer(0, 60_000), ..full() }, Form::Brief(Thing::Timer, None)),
        (Now { call: Some(Call { since: TIME - 7_199_000, ..full().call.unwrap() }), ..full() }, Form::Brief(Thing::Call, Some(Needs))),
        (waits(full()), Form::Small(Back, None)),
        (muted(), Form::Brief(Thing::Call, Some(Needs))),
        (Now { deaf: false, muted: true, call: None, ..full() }, Form::Brief(Thing::Timer, Some(Needs))),
        (Now::default(), Form::Line),
    ];
    for (scale, name) in [(1.0, "brief-100"), (1.5, "brief-150")] {
        let artist = Artist::new(scale).unwrap();
        let (px, s, pen) = (|v: f32| artist.px(v), scale, Pen::new().unwrap());
        let (wide, high) = (620.0, 52.0);
        let mut all = Picture::new(px(2.0 * wide), px(high * list.len() as f32));
        for (column, [bar, tab, ink]) in [[0xffde_e1e6, 0xffff_ffff, 0xff3c_4043], [0xff20_2124, 0xff35_363a, 0xffe8_eaed]].into_iter().enumerate() {
            for (row, (now, form)) in list.iter().enumerate() {
                let (left, top) = (column as f32 * wide * s, row as f32 * high * s);
                all.round_box([left, top, wide * s, 38.0 * s], 0.0, bar);
                all.round_box([left, top + 36.0 * s, wide * s, 16.0 * s], 0.0, tab);
                for (i, tab_name) in ["Inbox", "Holiday plans", "Recipes for two", "Weather"].iter().enumerate() {
                    let x = left + (10.0 + 140.0 * i as f32) * s;
                    if i == 1 {
                        all.round_box([x, top + 6.0 * s, 136.0 * s, 34.0 * s], 8.0 * s, tab);
                    }
                    pen.words(tab_name, 12.0 * s, 400, px(110.0)).draw(&mut all, x as i32 + px(14.0), top as i32 + px(21.0), ink);
                }
                let p = state(&artist, now, *form, None);
                all.lay(&p, left as i32 + (px(wide) - p.w) / 2, top as i32, 1.0);
            }
        }
        save(name, &all);
    }
}

/// The agents of Claude in every state: few and many, with a call, over light and dark tabs, with and without the time.
#[test]
#[ignore = "writes pictures into design/out/island"]
fn agents() {
    use Thing::{Back, Call, Needs, Timer};
    let some = |works, done, needs| Now { clock: true, agents: crate::claude::invented(TIME, works, done, needs), back: full_back(), ..full() };
    let long = || {
        let mut now = some(0, 0, 1);
        (now.agents[0].name, now.agents[0].since) = ("The very long name of a project that nobody would choose".into(), TIME - 26 * 60 * MINUTE);
        now.back = Some(crate::now::Back { window: 1, owner: [1; 2], title: "A letter to the landlord about the heating, the third one - Writer".into(), since: TIME });
        now
    };
    let muted = |now: Now| Now { muted: true, call: Some(crate::now::Call { muted: true, ..full().call.unwrap() }), ..now };
    let list: Vec<(Now, Form)> = vec![
        (some(0, 0, 0), Form::Line),
        (some(1, 0, 0), Form::Line),
        (some(2, 1, 1), Form::Line),
        (some(3, 1, 1), Form::Line),
        (some(3, 2, 1), Form::Line),
        (some(12, 7, 10), Form::Line),
        (muted(some(2, 1, 1)), Form::Line),
        (some(2, 1, 1), Form::Tools),
        (Now { clock: false, ..some(2, 1, 1) }, Form::Tools),
        (Now { clock: false, week: Some((20, u64::MAX)), ..some(12, 27, 10) }, Form::Tools),
        (Now { clock: false, ..some(0, 0, 0) }, Form::Tools),
        (Now { week: Some((15, u64::MAX)), ..some(1, 0, 0) }, Form::Tools),
        (some(2, 1, 1), Form::Small(Needs, None)),
        (some(2, 1, 3), Form::Small(Needs, Some(Timer))),
        (long(), Form::Small(Needs, None)),
        (some(2, 1, 0), Form::Small(Back, None)),
        (long(), Form::Small(Back, Some(Needs))),
        (some(2, 1, 1), Form::Small(Call, Some(Needs))),
        (muted(some(2, 1, 1)), Form::Small(Call, Some(Needs))),
        (some(2, 1, 1), Form::Brief(Call, Some(Needs))),
    ];
    for (scale, name) in [(1.0, "agents-100"), (1.5, "agents-150")] {
        let artist = Artist::new(scale).unwrap();
        let (px, s) = (|v: f32| artist.px(v), scale);
        let (wide, high) = (500.0, 62.0);
        let rows = list.len().div_ceil(2);
        let mut all = Picture::new(px(4.0 * wide), px(high * rows as f32));
        for (half, ground) in [0xffe9_ecf1, 0xff20_2124].into_iter().enumerate() {
            all.round_box([2.0 * wide * s * half as f32, 0.0, 2.0 * wide * s, high * s * rows as f32], 0.0, ground);
            for (i, (now, form)) in list.iter().enumerate() {
                let (left, top) = (px(wide * (2 * half + i / rows) as f32), px(high * (i % rows) as f32));
                let main = state(&artist, now, *form, None);
                let second = match form {
                    Form::Small(first, Some(t)) if !matches!(first, Call | Timer) => {
                        let f = artist.beside(*t, now);
                        let mut p = Picture::new(f.picture.w, f.picture.h);
                        p.round_box([0.0, 0.0, p.w as f32, p.h as f32], p.h as f32 / 2.0, 0xff00_0000);
                        p.lay(&f.picture, 0, 0, 1.0);
                        f.badge.iter().for_each(|(b, [x, y])| p.lay(b, *x, *y, 1.0));
                        Some(p)
                    }
                    _ => None,
                };
                let at = left + (px(wide) - main.w - second.as_ref().map_or(0, |p| p.w + px(8.0))) / 2;
                all.lay(&main, at, top, 1.0);
                if let Some(p) = second {
                    all.lay(&p, at + main.w + px(8.0), top + 1, 1.0);
                }
            }
        }
        save(name, &all);
    }
}

fn full_back() -> Option<crate::now::Back> {
    Some(crate::now::Back { window: 1, owner: [1; 2], title: "Harbour plan - Writer".into(), since: TIME })
}

#[path = "pictures_messages.rs"]
mod messages;
#[path = "pictures_versions.rs"]
mod versions;
#[path = "pictures_close.rs"]
mod close;
