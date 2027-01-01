//! Brings a file from the internet to the disk: only with room for it, on again after a short loss of the network, and never half of one.
use crate::sources::{agent, allowed, retry_after, OFFLINE};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};

type Res<T> = Result<T, String>;

pub const CANCELLED: &str = "Cancelled";
/// So long it tries again when nothing comes any more.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 60 });
/// A wallpaper of two minutes in 4K has far less, so more is a mistake of the source.
const MOST: u64 = if cfg!(test) { 4 << 20 } else { 4 << 30 };
const LARGE: &str = "This wallpaper is larger than 4 GB. Drift doesn't load files that large. Try another one.";
/// So much stays free on the disk.
const SPARE: u64 = 300 << 20;

fn disk(e: std::io::Error) -> String {
    format!("The wallpaper could not be saved. Check that the disk has free space. ({e})")
}

/// The first bytes tell what a file is, whatever its name says.
pub fn kind(file: &Path) -> Option<&'static str> {
    let mut head = [0; 12];
    File::open(file).ok()?.read_exact(&mut head).ok()?;
    match (&head[..4], &head[4..8], &head[8..]) {
        ([0xFF, 0xD8, 0xFF, _], ..) => Some("jpg"),
        (b"\x89PNG", ..) => Some("png"),
        (b"RIFF", _, b"WEBP") => Some("webp"),
        ([0x1A, 0x45, 0xDF, 0xA3], ..) => Some("webm"),
        (_, b"ftyp", b"heic" | b"heix" | b"mif1" | b"msf1" | b"avif" | b"avis" | b"crx ") => None, // pictures of other kinds
        (_, b"ftyp", b"qt  ") | (_, b"moov" | b"wide" | b"mdat" | b"free" | b"skip", _) => Some("mov"),
        (_, b"ftyp", _) => Some("mp4"),
        _ => None,
    }
}

/// Is there room for so many bytes beside this file?
pub fn room(file: &Path, bytes: u64) -> Res<()> {
    let mut free = 0;
    let dir = HSTRING::from(file.parent().unwrap_or(file));
    match unsafe { GetDiskFreeSpaceExW(&dir, Some(&mut free), None, None) } {
        Ok(()) if free < bytes.saturating_add(SPARE) => {
            Err(format!("Not enough free space. This wallpaper needs {} MB. Free up some space on the disk, then try again.", bytes.div_ceil(1 << 20)))
        }
        _ => Ok(()),
    }
}

/// A virus scanner can hold a new file for a moment. Without a second try the whole download would be lost.
pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..50 {
        match fs::rename(from, to) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
    fs::rename(from, to)
}

/// How often the disk is looked at while a file of unknown size comes in.
const PIECE: u64 = 64 << 20;

/// `offered`: a source that the person added has just listed this very address.
/// `progress` gets (done, total) and returns false to cancel. A total of 0 is not known.
pub fn download(url: &str, to: &Path, offered: bool, mut progress: impl FnMut(u64, u64) -> bool) -> Res<()> {
    if !offered && !allowed(url) {
        return Err("This wallpaper comes from a website that is not on this computer. Add the website in Settings, then search for it again.".into());
    }
    // A cancelled one can still wait for its source while the next one for the same file runs.
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let part = to.with_extension(format!("{}.part", NUMBER.fetch_add(1, SeqCst)));
    let still = |ext: &str| ["jpg", "png", "webp"].contains(&ext);
    let result = bring(url, &part, &mut progress).and_then(|_| {
        // A page that says "not found" is no wallpaper.
        let wanted = to.extension().unwrap_or_default().to_string_lossy().to_string();
        if kind(&part).is_none_or(|k| still(k) != still(&wanted)) {
            return Err("The website sent something else than a wallpaper. Try another one.".into());
        }
        rename(&part, to).map_err(disk)
    });
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

/// How one try ended.
enum End {
    Done,
    /// Try again, but not before this time. Zero: the line broke. More: the source answered that it is busy.
    Later(Duration),
    Never(String),
}

fn bring(url: &str, part: &Path, progress: &mut impl FnMut(u64, u64) -> bool) -> Res<()> {
    let mut file = File::create(part).map_err(disk)?;
    let (mut done, mut total, mut mark) = (0, 0, String::new());
    let (mut lost, mut tries) = (Duration::ZERO, 0);
    loop {
        let (before, start) = (done, Instant::now());
        let end = one_try(url, part, &mut file, &mut done, &mut total, &mut mark, progress);
        // The clock goes on while the computer sleeps. A try that takes longer than its 30 s has slept, and that is not time without a network.
        lost += start.elapsed().min(Duration::from_secs(30));
        if done > before {
            (lost, tries) = (Duration::ZERO, 0);
        }
        let wait = match end {
            End::Done => return file.sync_all().map_err(disk),
            End::Never(why) => return Err(why),
            End::Later(wait) if lost + wait > PATIENCE => {
                return Err(if wait.is_zero() { OFFLINE.into() } else { format!("The website is busy. Try again in {} minutes.", wait.as_secs().div_ceil(60).max(2)) });
            }
            End::Later(wait) => wait.max(Duration::from_secs([1, 2, 4, 8][tries.min(3)])),
        };
        tries += 1;
        lost += wait;
        let end = Instant::now() + wait;
        while Instant::now() < end {
            if !progress(done, total) {
                return Err(CANCELLED.into());
            }
            sleep(Duration::from_millis(200));
        }
    }
}

fn one_try(url: &str, part: &Path, file: &mut File, done: &mut u64, total: &mut u64, mark: &mut String, progress: &mut impl FnMut(u64, u64) -> bool) -> End {
    let again = End::Later(Duration::ZERO);
    let mut ask = agent().get(url).header("Accept-Encoding", "identity");
    if *done > 0 {
        ask = ask.header("Range", format!("bytes={done}-"));
        if !mark.is_empty() {
            ask = ask.header("If-Range", mark.as_str()); // only when it is still the same file
        }
    }
    let Ok(mut res) = ask.call() else { return again };
    let head = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    match res.status().as_u16() {
        // "bytes 100-199/200": the rest of the same file.
        206 if head("content-range").strip_prefix("bytes ").is_some_and(|r| r.starts_with(&format!("{done}-")) && (*total == 0 || r.ends_with(&format!("/{total}")))) => {}
        200 => {
            // From the start, also when only the rest was asked for.
            if let Err(e) = file.set_len(0).and_then(|_| file.seek(SeekFrom::Start(0))) {
                return End::Never(disk(e));
            }
            *done = 0;
            *total = res.body().content_length().unwrap_or(0);
            // In pieces ("chunked") the end is marked. Without that and without a size, a broken line looks like the end.
            if *total == 0 && !head("transfer-encoding").to_lowercase().contains("chunked") {
                return End::Never("This website does not say how large the wallpaper is, so Drift can't tell if all of it arrives. Try another one.".into());
            }
            if *total > MOST {
                return End::Never(LARGE.into());
            }
            *mark = Some(head("etag")).filter(|e| e.starts_with('"')).unwrap_or_else(|| head("last-modified"));
            if let Err(e) = room(part, *total) {
                return End::Never(e);
            }
        }
        206 | 416 => {
            *done = 0; // not what was asked for, so all of it again
            return again;
        }
        429 | 500.. => return End::Later(Duration::from_secs(retry_after(&res).unwrap_or(5).max(1))),
        _ => return End::Never("This wallpaper is no longer on its website. Try another one.".into()),
    }
    let mut body = res.body_mut().as_reader();
    let mut some = vec![0; 256 << 10];
    loop {
        match body.read(&mut some) {
            Ok(0) if *total > 0 && *done != *total => return again,
            Ok(0) => return End::Done,
            Ok(n) => {
                if let Err(e) = file.write_all(&some[..n]) {
                    return End::Never(disk(e));
                }
                *done += n as u64;
                if *done > MOST {
                    return End::Never(LARGE.into());
                }
                if *total == 0 && *done / PIECE > (*done - n as u64) / PIECE && room(part, PIECE).is_err() {
                    return End::Never("Not enough free space. Free up some space on the disk, then try again.".into());
                }
                if !progress(*done, *total) {
                    return End::Never(CANCELLED.into());
                }
            }
            Err(_) => return again,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        path::PathBuf,
        sync::{atomic::AtomicBool, mpsc::channel, Arc},
        thread,
    };

    fn film(n: usize) -> Vec<u8> {
        let mut film = b"\0\0\0\x20ftypisom".to_vec();
        film.extend((0..n).map(|i| (i % 251) as u8));
        film
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("drift-load-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A source that breaks off after so many bytes, once for each number. Then it sends the rest. `ranges`: it knows how to go on.
    fn source(film: Vec<u8>, breaks: Vec<usize>, ranges: bool) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/film.mp4", listener.local_addr().unwrap());
        let work = thread::spawn(move || {
            let mut asked = vec![];
            for turn in 0..=breaks.len() {
                let (mut stream, _) = listener.accept().unwrap();
                let lines: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).take_while(|l| !l.is_empty()).collect();
                let range = lines.iter().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
                asked.push(range.map_or("all".into(), |r| r.to_string()));
                let from = range.filter(|_| ranges).unwrap_or(0);
                let rest = &film[from..];
                let head = if from > 0 { format!("206 Partial\r\nContent-Range: bytes {from}-{}/{}", film.len() - 1, film.len()) } else { "200 OK".into() };
                write!(stream, "HTTP/1.1 {head}\r\nETag: \"one\"\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", rest.len()).unwrap();
                let much = breaks.get(turn).copied().unwrap_or(rest.len()).min(rest.len());
                let _ = stream.write_all(&rest[..much]);
            }
            asked
        });
        (address, work)
    }

    #[test]
    fn it_goes_on_where_the_network_was_lost() {
        let dir = folder("on");
        let whole = film(900_000);
        let (url, asked) = source(whole.clone(), vec![300_000, 200_000], true);
        let to = dir.join("a.mp4");
        let mut most = 0;
        download(&url, &to, true, |done, total| {
            assert!(total == 0 || total == whole.len() as u64);
            most = most.max(done);
            true
        })
        .unwrap();
        assert!(fs::read(&to).unwrap() == whole && most == whole.len() as u64);
        assert_eq!(asked.join().unwrap(), ["all", "300000", "500000"], "only the rest");
        let (url, asked) = source(whole.clone(), vec![300_000], false);
        download(&url, &dir.join("b.mp4"), true, |_, _| true).unwrap();
        assert!(fs::read(dir.join("b.mp4")).unwrap() == whole, "a source that cannot go on sends all of it again");
        assert_eq!(asked.join().unwrap().len(), 2);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "nothing else is left");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A bad source would fill the whole disk.
    #[test]
    fn a_giant_download_ends_with_a_sentence() {
        let (dir, mut most) = (folder("giant"), 0);
        let mut load = |url: &str| {
            most = 0;
            let end = download(url, &dir.join("a.mp4"), true, |done, _| {
                most = done.max(most);
                most < 3 * MOST
            });
            (end.unwrap_err(), most)
        };
        let (url, _) = source(film(MOST as usize), vec![], true);
        let (why, loaded) = load(&url);
        assert!(why.starts_with("This wallpaper is larger than 4 GB.") && loaded == 0, "it tells its size: {why}, {loaded} bytes loaded");
        // In pieces, and nobody knows how many.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/film.mp4", listener.local_addr().unwrap());
        thread::spawn(move || {
            let mut stream = listener.accept().unwrap().0;
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
            let piece = film(1 << 20);
            while write!(stream, "{:x}\r\n", piece.len()).and_then(|_| stream.write_all(&piece)).and_then(|_| stream.write_all(b"\r\n")).is_ok() {}
        });
        let (why, loaded) = load(&url);
        assert!(why.starts_with("This wallpaper is larger than 4 GB.") && loaded <= MOST + (1 << 20), "without an end: {why}, {loaded} bytes loaded");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "nothing of it is left");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Like a program that looks for viruses in everything new.
    #[test]
    fn a_new_file_that_another_program_holds_for_a_moment_is_not_lost() {
        use std::os::windows::fs::OpenOptionsExt;
        let (dir, whole) = (folder("held"), film(100_000));
        let (url, asked) = source(whole.clone(), vec![], true);
        let mut free = None;
        let end = download(&url, &dir.join("a.mp4"), true, |done, total| {
            if done == total && total > 0 {
                let part = fs::read_dir(&dir).unwrap().flatten().next().unwrap().path();
                let held = fs::OpenOptions::new().read(true).share_mode(3).open(part).unwrap(); // others may read and write it, but not rename it
                free = Some(thread::spawn(move || {
                    thread::sleep(Duration::from_millis(700));
                    drop(held);
                }));
            }
            true
        });
        assert_eq!(end, Ok(()));
        free.unwrap().join().unwrap();
        asked.join().unwrap();
        assert!(fs::read(dir.join("a.mp4")).unwrap() == whole);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The clock goes on while the computer sleeps, so hours can lie between two tries.
    #[test]
    fn a_sleep_in_the_middle_does_not_end_a_download() {
        let (dir, whole) = (folder("sleep"), film(900_000));
        // The line breaks, the computer falls asleep, and right after waking there is no network yet.
        let (url, asked) = source(whole.clone(), vec![300_000, 0], true);
        let mut waits = 0;
        let end = download(&url, &dir.join("a.mp4"), true, |done, _| {
            waits += (done == 300_000) as u32;
            if waits == 2 {
                thread::sleep(PATIENCE + Duration::from_secs(1));
            }
            true
        });
        assert_eq!(end, Ok(()));
        assert!(fs::read(dir.join("a.mp4")).unwrap() == whole);
        assert_eq!(asked.join().unwrap(), ["all", "300000", "300000"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cancelled_download_that_hangs_does_not_spoil_the_next_one() {
        let (dir, whole) = (folder("hangs"), film(900_000));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (url, to) = (format!("http://{}/film.mp4", listener.local_addr().unwrap()), dir.join("a.mp4"));
        let film = whole.clone();
        let source = thread::spawn(move || {
            let next = || {
                let (mut stream, _) = listener.accept().unwrap();
                BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).find(String::is_empty);
                write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", film.len()).unwrap();
                stream
            };
            let mut first = next();
            first.write_all(&film[..300_000]).unwrap();
            let mut second = next();
            second.write_all(&film[..500_000]).unwrap();
            // Now the first one wakes up, in the middle of the second.
            let _ = first.write_all(&film[300_000..]);
            thread::sleep(Duration::from_millis(200));
            second.write_all(&film[500_000..]).unwrap();
        });
        let (stop, (tell, hear)) = (Arc::new(AtomicBool::new(false)), channel());
        let (stop_too, url_too, to_too) = (stop.clone(), url.clone(), to.clone());
        let first = thread::spawn(move || {
            download(&url_too, &to_too, true, |done, _| {
                let _ = tell.send(done);
                !stop_too.load(SeqCst)
            })
        });
        while hear.recv().unwrap() < 300_000 {}
        stop.store(true, SeqCst);
        download(&url, &to, true, |_, _| true).unwrap();
        assert_eq!(first.join().unwrap().unwrap_err(), CANCELLED);
        source.join().unwrap();
        assert!(fs::read(&to).unwrap() == whole);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "nothing else is left");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_source_that_refuses_is_busy_and_not_out_of_reach() {
        let dir = folder("busy");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/film.mp4", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).find(String::is_empty);
                write!(stream, "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 2\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
            }
        });
        assert_eq!(download(&url, &dir.join("a.mp4"), true, |_, _| true).unwrap_err(), "The website is busy. Try again in 2 minutes.");
        let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap(); // closed again at once
        assert_eq!(download(&format!("http://{nobody}/film.mp4"), &dir.join("a.mp4"), true, |_, _| true).unwrap_err(), OFFLINE);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_a_size_the_end_must_be_marked() {
        let dir = folder("size");
        let send = |head: &'static str, body: Vec<u8>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/film.mp4", listener.local_addr().unwrap());
            thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).find(String::is_empty);
                write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n{head}\r\n").unwrap();
                let _ = stream.write_all(&body);
            });
            url
        };
        let why = download(&send("", film(1000)), &dir.join("a.mp4"), true, |_, _| true).unwrap_err();
        assert!(why.starts_with("This website does not say how large"), "{why}");
        let mut pieces = format!("{:x}\r\n", film(1000).len()).into_bytes();
        pieces.extend(film(1000));
        pieces.extend(b"\r\n0\r\n\r\n");
        download(&send("Transfer-Encoding: chunked\r\n", pieces), &dir.join("b.mp4"), true, |_, total| total == 0).unwrap();
        assert!(fs::read(dir.join("b.mp4")).unwrap() == film(1000));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn half_a_file_or_something_else_never_becomes_a_wallpaper() {
        let dir = folder("half");
        let to = dir.join("a.mp4");
        let (url, asked) = source(film(900_000), vec![], true);
        let mut seen = 0;
        let end = download(&url, &to, true, |done, _| {
            seen = done;
            done < 100_000
        });
        assert_eq!(end.unwrap_err(), CANCELLED);
        assert!(seen < 900_000);
        asked.join().unwrap();
        let (url, asked) = source(b"<html>Not found, but the answer is fine</html>".to_vec(), vec![], true);
        assert!(download(&url, &to, true, |_, _| true).unwrap_err().contains("something else"));
        asked.join().unwrap();
        let (url, asked) = source(film(10), vec![], true);
        assert!(download(&url, &dir.join("a.jpg"), true, |_, _| true).is_err(), "a film is no picture");
        asked.join().unwrap();
        for url in ["http://upload.wikimedia.org/a", "https://upload.wikimedia.org.evil.com/a", "file:///c:/x"] {
            assert!(download(url, &to, false, |_, _| true).unwrap_err().contains("website"), "{url}");
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_full_disk_is_told_before_anything_is_loaded() {
        let here = std::env::temp_dir().join("x.mp4");
        assert!(room(&here, 1000).is_ok());
        let text = room(&here, u64::MAX / 2).unwrap_err();
        assert!(text.starts_with("Not enough free space. This wallpaper needs "), "{text}");
    }

    #[test]
    fn the_first_bytes_tell_what_a_file_is() {
        let dir = folder("kind");
        let file = dir.join("x");
        for (bytes, want) in [
            (&b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\0"[..], Some("jpg")),
            (b"\x89PNG\r\n\x1a\n\0\0\0\0", Some("png")),
            (b"RIFF\0\0\0\0WEBPVP8 ", Some("webp")),
            (b"RIFF\0\0\0\0WAVEfmt ", None),
            (b"\x1A\x45\xDF\xA3\0\0\0\0\0\0\0\0", Some("webm")),
            (b"\0\0\0\x20ftypisom", Some("mp4")),
            (b"\0\0\0\x20ftypqt  ", Some("mov")),
            (b"\0\0\0\x20ftypheic", None),
            (b"MZ", None),
        ] {
            fs::write(&file, bytes).unwrap();
            assert_eq!(kind(&file), want, "{bytes:?}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
