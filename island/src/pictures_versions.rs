//! "A new version is out", as the real code draws it.
//! cargo test -p drift-island --lib pictures::versions -- --ignored
use super::*;

#[test]
#[ignore]
fn versions() {
    for scale in [1.0, 1.5] {
        let artist = Artist::new(scale).unwrap();
        let px = |v: f32| artist.px(v);
        let pill = |version: &str, press| state(&artist, &Now { news: Some(News::Version(version.into())), ..full() }, Form::News, press);
        let list = [pill("1.3.0", None), pill("1.3.0", Some((Act::Close, false))), pill("999.999.999", None), state(&artist, &Now { news: Some(News::Finished("Drift".into())), ..full() }, Form::News, None)];
        let mut all = Picture::new(px(600.0), px(230.0));
        for (half, ground) in [0xffe9_eef5, 0xff25_2f42].into_iter().enumerate() {
            let x = half as f32 * 300.0;
            all.round_box([px(x) as f32, 0.0, px(300.0) as f32, all.h as f32], 0.0, ground);
            for (i, p) in list.iter().enumerate() {
                all.lay(p, px(x + 20.0), px(20.0 + i as f32 * 50.0), 1.0);
            }
        }
        save(&format!("version-{}", (scale * 100.0) as i32), &all);
    }
}

/// The first button that fits is the one that is pressed, and the page lies under the whole pill.
#[test]
fn the_cross_goes_before_the_page() {
    let now = Now { news: Some(News::Version("1.3.0".into())), ..full() };
    let f = Artist::new(1.0).unwrap().main(Form::News, &now, None).unwrap();
    assert_eq!(f.buttons.iter().map(|b| b.act).collect::<Vec<_>>(), [Act::Close, Act::Newest]);
}
