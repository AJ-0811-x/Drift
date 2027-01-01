use super::*;
use crate::window::buttons::Do;
use drift_island::own::{keep_icon, Lost, Own, What as Does, ICON, MOST};

fn own(name: &str, what: Does) -> Own {
    Own { name: name.into(), what, sign: None, icon: None }
}

fn site(n: usize) -> Own {
    own(&format!("Page {n}"), Does::Site(format!("https://page{n}.example")))
}

fn script(with: &str) -> Does {
    Does::Script { file: r"C:\Example\Scripts\backup.ps1".into(), with: with.into(), hidden: true }
}

fn press(w: &mut Window, win: &mut Nowhere, all: impl IntoIterator<Item = Do>) {
    all.into_iter().for_each(|what| w.update(Msg::Own(what), win));
}

fn apps() -> Vec<(String, String)> {
    ["Calculator", "Camera", "Clock", "Files", "Maps", "Music", "Notes", "Paint"].map(|n| (n.to_string(), format!("Example.{n}!App"))).into()
}

#[test]
fn a_file_of_an_unknown_kind_is_asked_about_and_a_picture_is_not() {
    let (mut w, mut win, heard, told) = page(now("glass"));
    press(&mut w, &mut win, vec![Do::Add, Do::Kind(2), Do::Target(r"C:\x\a.never-heard-of".into()), Do::Save]);
    assert!(w.draft.as_ref().unwrap().asking == Some(true) && told.lock().unwrap().is_empty(), "nothing before the yes");
    press(&mut w, &mut win, vec![Do::Allow(false), Do::Target(r"C:\x\a.png".into()), Do::Save]);
    settle(&mut w, &mut win, &heard);
    assert!(matches!(&told.lock().unwrap()[..], [Tell::Buttons(all, _)] if all.len() == 1));
}

#[test]
fn while_the_list_cannot_be_read_nothing_is_saved_over_it() {
    let (mut w, mut win, heard, told) = page(Now { lost: Some(Lost::Busy), ..now("glass") });
    press(&mut w, &mut win, vec![Do::Add, Do::Kind(1), Do::Target("example.com".into()), Do::Save]);
    assert!(told.lock().unwrap().is_empty() && w.draft.as_ref().unwrap().problem.contains("Try again"));
    w.now.lost = None;
    press(&mut w, &mut win, vec![Do::Save]);
    settle(&mut w, &mut win, &heard);
    assert_eq!(told.lock().unwrap().len(), 1, "the button that was typed is still there");
}

#[test]
fn a_button_gets_the_name_of_its_app_or_page_or_the_typed_one() {
    let (mut w, mut win, heard, _) = page(now("glass"));
    press(&mut w, &mut win, [Do::Add, Do::Apps(apps()), Do::Target("Example.Clock!App".into()), Do::Save]);
    settle(&mut w, &mut win, &heard);
    press(&mut w, &mut win, [Do::Add, Do::Kind(1), Do::Target("www.example.com/a?b=c".into()), Do::Save, Do::Save]);
    settle(&mut w, &mut win, &heard);
    press(&mut w, &mut win, [Do::Add, Do::Kind(3), Do::Target("ctrl+shift+m".into()), Do::Name("  Mute  ".into()), Do::Save]);
    settle(&mut w, &mut win, &heard);
    assert!(w.draft.is_none());
    assert_eq!(w.now.buttons.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Clock", "example.com", "Mute"], "pressed twice is saved once");
    assert_eq!(w.now.buttons[1].what, Does::Site("https://www.example.com/a?b=c".into()));
}

#[test]
fn a_script_runs_or_is_kept_only_after_a_yes_to_exactly_this_script() {
    let (mut w, mut win, heard, told) = page(Now { buttons: vec![own("Backup", script("-Fast"))], ..now("glass") });
    press(&mut w, &mut win, [Do::Change(0), Do::Try]);
    settle(&mut w, &mut win, &heard);
    assert_eq!(*told.lock().unwrap(), [Tell::Try(script("-Fast"))], "it was allowed when it was saved");
    press(&mut w, &mut win, [Do::With("-All".into()), Do::Try]);
    assert!(w.draft.as_ref().unwrap().asking.is_some() && w.asked.is_empty(), "other words, another question");
    press(&mut w, &mut win, [Do::Allow(false), Do::Save]);
    assert!(w.draft.as_ref().unwrap().asking.is_some() && w.asked.is_empty(), "a no is no yes for later");
    press(&mut w, &mut win, [Do::Allow(true)]);
    settle(&mut w, &mut win, &heard);
    assert_eq!(w.now.buttons, [own("Backup", script("-All"))]);
    assert_eq!(told.lock().unwrap().len(), 2);
}

#[test]
fn what_cannot_be_a_button_is_never_sent() {
    let (mut w, mut win, _, told) = page(now("glass"));
    let bad = [(1, "file:///C:/Windows/notepad.exe"), (1, "javascript:alert(1)"), (2, r"C:\Example\tool.exe"), (2, "notes.txt"), (3, "M"), (4, r"C:\Example\a.vbs")];
    for (kind, target) in bad {
        press(&mut w, &mut win, [Do::Add, Do::Kind(kind), Do::Target(target.into()), Do::Try, Do::Save]);
        assert!(!w.draft.as_ref().unwrap().problem.is_empty() && w.asked.is_empty(), "{target}");
    }
    press(&mut w, &mut win, [Do::Add, Do::Save, Do::Try]);
    assert!(w.asked.is_empty() && told.lock().unwrap().is_empty());
}

#[test]
fn there_are_six_at_most_and_they_can_be_moved_and_removed() {
    let (mut w, mut win, heard, _) = page(Now { buttons: (0..MOST).map(site).collect(), ..now("glass") });
    press(&mut w, &mut win, [Do::Add, Do::Kind(1), Do::Target("one.more.example".into()), Do::Save]);
    assert!(w.asked.is_empty(), "no seventh");
    press(&mut w, &mut win, [Do::Close, Do::Up(5), Do::Up(0), Do::Up(9)]);
    assert_eq!(w.seen().buttons[4], site(5), "it does not wait for the dock");
    settle(&mut w, &mut win, &heard);
    press(&mut w, &mut win, [Do::Change(0), Do::Remove]);
    settle(&mut w, &mut win, &heard);
    assert_eq!(w.now.buttons, [1, 2, 3, 5, 4].map(site));
}

#[test]
fn a_problem_keeps_the_sheet_and_a_late_answer_does_not_touch_another_one() {
    let (mut w, mut win, heard, _) = page(now("glass"));
    press(&mut w, &mut win, [Do::Add, Do::Kind(1), Do::Target("gone.example".into()), Do::Save]);
    settle(&mut w, &mut win, &heard);
    assert_eq!(w.draft.as_ref().unwrap().problem, "Not found. Was it moved or deleted?");
    press(&mut w, &mut win, [Do::Target("a.example".into()), Do::Try, Do::Target("b.example".into())]);
    settle(&mut w, &mut win, &heard);
    assert!(w.draft.as_ref().unwrap().problem.is_empty());
    press(&mut w, &mut win, [Do::Icon(1, "a.example".into(), Some(7)), Do::Save]);
    settle(&mut w, &mut win, &heard);
    assert_eq!(w.now.buttons[0].icon, None, "the icon of what was chosen before");
    // Closed before the dock answered: the next sheet stays open, and nothing throws the new button away.
    press(&mut w, &mut win, [Do::Add, Do::Kind(1), Do::Target("c.example".into()), Do::Save, Do::Close, Do::Change(0), Do::Remove]);
    assert!(w.draft.is_some());
    settle(&mut w, &mut win, &heard);
    assert!(w.draft.as_ref().is_some_and(|d| d.problem.is_empty()) && w.now.buttons.len() == 2);
}

/// Pictures of the list and the sheet: `design\out\dock\buttons`.
#[test]
fn the_buttons_can_be_drawn() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let (out, icons) = (root.join(r"design\out\dock\buttons"), std::env::temp_dir().join("drift-made-up-icons"));
    std::fs::create_dir_all(&out).unwrap();
    // A round made-up icon, to see that its corners are clear.
    let round = |x: usize, y: usize| if (x as i32 - 24).pow(2) + (y as i32 - 24).pow(2) < 500 { 0xffff_8c50u32 } else { 0 };
    let icon = keep_icon(&icons, &(0..ICON * ICON).map(|n| round(n as usize % ICON as usize, n as usize / ICON as usize)).collect::<Vec<_>>());
    assert!(icon.is_some());
    let long = |kind: &str| format!(r"C:\Example\A folder with a long name for the projects of this year\{}{kind}", "AndAWordWithoutAnyPlaceToBreakIt".repeat(3));
    let all = vec![
        Own { icon, ..own("Notes", Does::App("Example.Notes!App".into())) },
        own("Wwwwwwwwwwwwwwwwwwwwwwww", Does::Site(format!("https://example.com/{}", "very-long-".repeat(20)))),
        Own { sign: Some(drift_island::own::SIGNS[2].0), ..own("作業フォルダー", Does::Path(long(""))) },
        own("M", Does::Keys("Ctrl+Shift+M".into())),
        own("Backup", Does::Script { file: long(".ps1"), with: format!("-To \"D:\\Example backup\" {}", "-Word ".repeat(30)), hidden: true }),
    ];
    let states: [(&str, usize, Option<Lost>, Vec<Do>); 12] = [
        ("empty", 0, None, vec![]),
        ("list", 5, None, vec![]),
        ("lost", 0, Some(Lost::Foreign), vec![]),
        ("busy", 0, Some(Lost::Busy), vec![]),
        ("askfile", 5, None, vec![Do::Add, Do::Kind(2), Do::Target(r"C:\Users\me\Documents\Reports and plans\Quarterly numbers for everybody.xlsm".into()), Do::Save]),
        ("apps", 0, None, vec![Do::Add, Do::Apps(apps())]),
        ("app", 5, None, vec![Do::Change(0), Do::Apps(apps())]),
        ("site", 5, None, vec![Do::Change(1)]),
        ("file", 5, None, vec![Do::Change(2)]),
        ("keys", 5, None, vec![Do::Add, Do::Kind(3), Do::Target("M".into()), Do::Save]),
        ("script", 5, None, vec![Do::Change(4), Do::With("-All".into())]),
        ("ask", 5, None, vec![Do::Change(4), Do::Hidden(false), Do::Save]),
    ];
    for (name, many, lost, all_do) in states {
        let (mut w, mut win, ..) = page(Now { buttons: all[..many].to_vec(), lost, ..now("glass") });
        w.desktop = root.join(r"design\img\sky.jpg").display().to_string();
        w.at = At::Island;
        press(&mut w, &mut win, all_do);
        w.now.dir = Some(icons.clone());
        for (width, height, scale, colours) in [(880.0, 660.0, 1.0, Colours::Dark), (880.0, 1400.0, 1.0, Colours::Light), (560.0, 480.0, 1.5, Colours::Dark), (880.0, 1400.0, 1.0, Colours::Contrast)] {
            shoot(&w, &out.join(format!("{name}-{width}-{}-{colours:?}.png", (scale * 100.0) as u32)), width, height, scale, colours, None).unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(&icons);
}
