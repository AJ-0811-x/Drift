//! Every piece with the cross it gets under the mouse: on the left at rest, on the right with the mouse on the cross.
//! cargo test -p drift-island --lib pictures::close -- --ignored
use super::*;

#[test]
#[ignore]
fn close() {
    use Thing::*;
    let now = |news| Now { clock: true, under: true, news, agents: crate::claude::invented(TIME, 2, 1, 1), back: full_back(), ..full() };
    let list: Vec<(Now, Form, Act)> = vec![
        (now(None), Form::Small(Needs, None), Act::Hide),
        (now(None), Form::Small(Back, None), Act::Hide),
        (now(None), Form::Large(Call), Act::Hide),
        (now(None), Form::Large(Meeting), Act::Hide),
        (now(None), Form::Large(Music), Act::Hide),
        (now(None), Form::Large(Privacy), Act::Hide),
        (now(None), Form::Large(Timer), Act::End),
        (Now { messages: super::messages::with(&[("Team", 3, Some(0xff8e_5bd6))]).messages, ..now(None) }, Form::Large(Messages), Act::Clear),
        (now(Some(News::Low(9))), Form::News, Act::Close),
        (now(Some(News::Version("1.3.0".into()))), Form::News, Act::Close),
    ];
    for scale in [1.0, 1.5] {
        let artist = Artist::new(scale).unwrap();
        let px = |v: f32| artist.px(v);
        let (wide, high) = (420.0, 100.0);
        let mut all = Picture::new(px(4.0 * wide), px(high * list.len() as f32));
        for (half, ground) in [0xffe9_ecf1, 0xff20_2124].into_iter().enumerate() {
            let left = 2.0 * wide * half as f32;
            all.round_box([px(left) as f32, 0.0, px(2.0 * wide) as f32, all.h as f32], 0.0, ground);
            for (i, (now, form, act)) in list.iter().enumerate() {
                for (k, press) in [None, Some((*act, false))].into_iter().enumerate() {
                    let p = state(&artist, now, *form, press);
                    all.lay(&p, px(left + wide * k as f32) + (px(wide) - p.w) / 2, px(high * i as f32 + 10.0), 1.0);
                }
            }
        }
        save(&format!("close-{}", (scale * 100.0) as i32), &all);
    }
}
