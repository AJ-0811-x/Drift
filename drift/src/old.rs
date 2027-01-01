//! Drift 0.4.0 put over this one, and then this one again. 0.4.0 knows only videos: its first save throws everything else out of library.json.
use crate::app::made_here;
use crate::store::{Item, Library};
use std::{fs, path::Path};

/// The library as this Drift saved it last, so that it finds again what 0.4.0 threw out.
pub const COPY: &str = "library.newest.json";

/// Every Drift since 1.0 writes this list, also an empty one.
pub fn before_1_0(text: &[u8]) -> bool {
    !text.windows(8).any(|w| w == b"\"stills\"")
}

/// After every save. Without the copy the pictures still come back, only without their names.
pub fn keep(library: &Path) {
    let new = library.with_file_name("library.newest.part");
    let _ = fs::copy(library, &new).and_then(|_| fs::rename(&new, library.with_file_name(COPY)));
}

/// Videos, history and what is on the screens are as 0.4.0 left them. The rest comes from the copy, and then from the picture files: 0.4.0 never touches those.
/// That folder can be a link to one with photos of the person, so only names that Drift makes count.
pub fn bring_back(lib: &mut Library, library: &Path) {
    let copy = fs::read(library.with_file_name(COPY)).ok().and_then(|text| serde_json::from_slice::<Library>(&text).ok());
    if let Some(copy) = copy {
        (lib.stills, lib.widgets, lib.lock, lib.past, lib.bin) = (copy.stills, copy.widgets, copy.lock, copy.past, copy.bin);
    }
    let mut found: Vec<Item> = fs::read_dir(library.with_file_name("pictures"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let file = f.path();
            let part = |p: Option<&std::ffi::OsStr>| p.and_then(|p| p.to_str()).map(String::from);
            // Changed at 0: whatever another computer knows about it is newer.
            Some(Item { id: part(file.file_stem())?, ext: part(file.extension())?, ..Default::default() })
        })
        .filter(|i| made_here(&i.id) && i.valid() && i.still() && !lib.stills.iter().any(|s| s.id == i.id))
        .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    lib.stills.extend(found);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Played;

    /// As the real 0.4.0 left an invented library on 1 January 2027, with one video that it added.
    const LEFT: &str = r#"{"items":[{"id":"file-2","title":"New","ext":"mp4"},{"id":"file-1","title":"Film","ext":"mp4"}],"history":[{"id":"commons-11","at":9}],
        "current":"commons-11","current_at":9,"battery_pause":false,"battery_at":3,"taskbar":"standard","autohide":false,"screens":{"wide":"file-3"},"per_screen":true}"#;

    #[test]
    fn nothing_is_lost_when_0_4_0_was_there_in_between() {
        let dir = std::env::temp_dir().join(format!("drift-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("pictures")).unwrap();
        let file = dir.join("library.json");
        let item = |id: &str, title: &str, ext: &str| Item { id: id.into(), title: title.into(), ext: ext.into(), updated: 5, ..Default::default() };
        let mut lib = Library { items: vec![item("file-1", "Film", "mp4")], stills: vec![item("commons-11", "Lake", "jpg"), item("file-3", "Mine", "png")], ..Default::default() };
        lib.stills.push(Item { removed: true, ..item("file-4", "Removed", "jpg") });
        lib.bin.push(Played { id: "file-4".into(), at: 1 });
        (lib.widgets.hidden, lib.lock.on) = (true, true);
        lib.was_on("wide", "commons-11");
        lib.save(&file).unwrap();
        for name in ["commons-11.jpg", "file-3.png", "file-4.jpg", "file-5.part", "not one of Drift.jpg", "DSC0001.jpg", "holiday.png", "file-holiday.jpg", "file-6.mp4"] {
            fs::write(dir.join("pictures").join(name), "x").unwrap();
        }

        fs::write(&file, LEFT).unwrap();
        let back = Library::load(&file).unwrap();
        assert_eq!((&back.stills, &back.widgets, &back.lock, &back.past, &back.bin), (&lib.stills, &lib.widgets, &lib.lock, &lib.past, &lib.bin));
        assert_eq!((back.items.len(), back.current.as_str(), back.battery_pause), (2, "commons-11", false), "what 0.4.0 changed stays");

        // A Drift from before 1.2 kept no copy: the files are all there is. One that was being removed comes back too, which is better than one too few.
        fs::remove_file(dir.join(COPY)).unwrap();
        fs::write(dir.join("pictures").join("pexels-photo-2.jpg"), "x").unwrap();
        let back = Library::load(&file).unwrap();
        let seen: Vec<_> = back.stills.iter().map(|i| (i.id.as_str(), i.ext.as_str(), i.removed)).collect();
        assert_eq!(seen, [("commons-11", "jpg", false), ("file-3", "png", false), ("file-4", "jpg", false), ("pexels-photo-2", "jpg", false)]);
        back.save(&file).unwrap();
        assert_eq!(Library::load(&file).unwrap(), back);

        // Saved by this Drift: a list without a file's picture is meant that way.
        Library::default().save(&file).unwrap();
        assert!(Library::load(&file).unwrap().stills.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
