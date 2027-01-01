//! Messages in the island, as the real code draws them. All names are invented.
//! cargo test -p drift-island --lib pictures::messages -- --ignored
use super::*;

const GROUND: [(u32, u32); 2] = [(0xffe9_eef5, 0xff2b_3440), (0xff25_2f42, 0xffd5_dbe6)];

fn with(list: &[(&str, u32, Option<u32>)]) -> Now {
    let messages = list
        .iter()
        .map(|(name, number, colour)| {
            let icon = colour.map(|c| {
                let mut p = Picture::new(64, 64);
                p.round_box([0.0, 0.0, 64.0, 64.0], 16.0, c);
                Arc::new(p)
            });
            Waiting { id: (*name).into(), name: (*name).into(), icon, number: *number }
        })
        .collect();
    Now { messages, ..full() }
}

fn came(from: &str, place: &str, whom: &str, now: &Now) -> Now {
    Now { news: Some(News::Message(Arrived { id: from.into(), place: place.into(), from: whom.into() })), messages: now.messages.clone(), ..full() }
}

#[test]
#[ignore]
fn messages() {
    let (one, two) = (with(&[("Team", 1, Some(0xff8e_5bd6))]), with(&[("Team", 3, Some(0xff8e_5bd6)), ("Letters", 1, Some(0xff3f_7ee8))]));
    let worst = with(&[("The long name of a program that never ends", 12_345, None), ("Öffentliche Nachrichten", 100, Some(0xff3f_7ee8)), ("日本語", 99, None), ("B", 7, None), ("C", 400, None)]);
    for scale in [1.0, 1.5] {
        let (artist, pen) = (Artist::new(scale).unwrap(), Pen::new().unwrap());
        let px = |v: f32| artist.px(v);
        let small = |now: &Now| state(&artist, now, Form::Small(Thing::Messages, None), None);
        let news = |now: &Now| state(&artist, now, Form::News, None);
        let pair = |now: &Now| {
            let (a, b) = (state(&artist, now, Form::Small(Thing::Music, None), None), pill(&artist, artist.beside(Thing::Messages, now), Form::Small(Thing::Messages, None)));
            let mut both = a.wider(a.w + px(8.0) + b.w);
            both.lay(&b, a.w + px(8.0), (a.h - b.h) / 2, 1.0);
            both
        };
        let left: Vec<(&str, Picture)> = vec![
            ("A message comes, for 5 seconds", news(&came("Team", "#harbour", "Mina", &two))),
            ("", news(&came("Letters", "Mina", "", &two))),
            ("Then the number stays", small(&one)),
            ("", small(&two)),
            ("With music", pair(&two)),
            ("Worst case", news(&came("B", "Quarterly planning with the whole Lisbon team", "Maximiliana-Alexandra", &worst))),
            ("", news(&came("日本語", "港の計画 🚢", "", &worst))),
            ("", small(&worst)),
            ("", pair(&worst)),
        ];
        let brief = |now: &Now, first, second| state(&artist, now, Form::Brief(first, second), None);
        let runs = Bit::Runs;
        let right: Vec<(&str, Picture)> = vec![
            ("Under the mouse", state(&artist, &two, Form::Large(Thing::Messages), Some((Act::Open(0), false)))),
            ("", state(&artist, &one, Form::Large(Thing::Messages), None)),
            ("", state(&artist, &with(&[("The long name of a program that never ends", 12_345, None)]), Form::Large(Thing::Messages), None)),
            ("", state(&artist, &worst, Form::Large(Thing::Messages), None)),
            ("Over a window, for 5 seconds", brief(&came("Team", "#harbour", "Mina", &two), runs(Thing::Messages), None)),
            ("", brief(&came("B", "Quarterly planning with the whole Lisbon team", "Maximiliana-Alexandra", &worst), runs(Thing::Messages), None)),
            ("Then, also behind a timer or a question", brief(&two, runs(Thing::Messages), None)),
            ("", brief(&worst, runs(Thing::Messages), None)),
            ("", brief(&two, runs(Thing::Timer), Some(runs(Thing::Messages)))),
            ("", brief(&two, Bit::Needs, Some(runs(Thing::Messages)))),
            ("Without details", state(&artist, &two, Form::Tiny(Thing::Messages), None)),
        ];
        let mut all = Picture::new(px(1680.0), px(640.0));
        for (half, (ground, ink)) in GROUND.into_iter().enumerate() {
            let x0 = half as f32 * 840.0;
            all.round_box([px(x0) as f32, 0.0, px(840.0) as f32, all.h as f32], 0.0, ground);
            for (x, list) in [(30.0, &left), (430.0, &right)] {
                let mut y = px(20.0);
                for (text, p) in list {
                    if !text.is_empty() {
                        pen.words(text, 13.0 * scale, 600, px(360.0)).draw(&mut all, px(x0 + x), y + px(8.0), ink);
                        y += px(24.0);
                    }
                    all.lay(p, px(x0 + x), y, 1.0);
                    y += p.h + px(16.0);
                }
            }
        }
        save(&format!("messages-{}", (scale * 100.0) as i32), &all);
    }
}
