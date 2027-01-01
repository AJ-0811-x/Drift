//! Small pictures from the internet. They stay in the folder `thumbs` for a month, so a page that was open before is there at once.
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        LazyLock, Mutex,
    },
    thread::sleep,
    time::Duration,
};

/// More bytes than this are not a small picture.
const LARGEST: u64 = 8 << 20;
/// All of them together.
const FULL: u64 = 100 << 20;
const MONTH: Duration = Duration::from_secs(30 * 24 * 3600);

/// The bytes of a picture. Called on other threads.
pub fn fetch(url: &str) -> Result<Vec<u8>, String> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let dir = drift_common::data_dir().ok_or("No folder for small pictures")?.join("thumbs");
    let n = COUNT.fetch_add(1, Relaxed);
    if n % 200 == 0 {
        tidy(&dir, FULL);
    }
    let name: String = Sha256::digest(url).iter().take(16).map(|b| format!("{b:02x}")).collect();
    let file = dir.join(&name);
    if let Ok(bytes) = fs::read(&file) {
        return Ok(bytes);
    }
    // At most two at a time from Wikimedia: `upload` refuses more, `thumb` would give four (measured), but we are guests there.
    static TWO: [Mutex<()>; 2] = [Mutex::new(()), Mutex::new(())];
    let turn = url.split('/').nth(2).is_some_and(|host| host.ends_with(".wikimedia.org")).then(|| TWO[n % 2].lock());
    let bytes = get(url)?;
    drop(turn);
    // Two threads can want the same one: each writes its own file, and the last one takes the name.
    let new = dir.join(format!("{name}.{n}"));
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(&new, &bytes).and_then(|_| fs::rename(&new, &file)).map_err(|_| fs::remove_file(&new));
    Ok(bytes)
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(crate::sources::agent);
    for _ in 0..3 {
        let mut answer = AGENT.get(url).config().https_only(true).timeout_global(Some(Duration::from_secs(10))).build().call().map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            200 => return answer.body_mut().with_config().limit(LARGEST).read_to_vec().map_err(|e| e.to_string()),
            429 | 503 => sleep(Duration::from_secs(crate::sources::retry_after(&answer).unwrap_or(2).min(10))),
            code => return Err(format!("The answer was {code}")),
        }
    }
    Err("Too busy".into())
}

/// Deletes what is older than a month, as the answers of a search do, then the oldest ones until the rest fits.
fn tidy(dir: &Path, full: u64) {
    let Ok(list) = fs::read_dir(dir) else { return };
    let mut all: Vec<_> = list.flatten().filter_map(|f| f.metadata().ok().map(|m| (m.modified().and_then(|t| t.elapsed().map_err(std::io::Error::other)).unwrap_or_default(), m.len(), f.path()))).collect();
    all.sort_by_key(|f| f.0);
    let mut sum = 0;
    for (age, size, file) in all {
        sum += size;
        if age > MONTH || sum > full {
            let _ = fs::remove_file(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_ones_go_first_and_only_https_is_asked() {
        let dir = std::env::temp_dir().join(format!("drift-thumbs-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, days: u64| {
            let file = fs::File::create(dir.join(name)).unwrap();
            file.set_len(10).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 24 * 3600)).unwrap();
        };
        [("new", 0), ("day", 1), ("two", 2), ("old", 8)].iter().for_each(|(n, d)| make(n, *d));
        tidy(&dir, 25);
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).collect();
        left.sort();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, ["day", "new"]);
        assert!(get("http://127.0.0.1:9/x.jpg").is_err_and(|e| e.contains("https")), "a plain address is refused before anything is sent");
    }
}
