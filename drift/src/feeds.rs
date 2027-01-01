//! Sources the user adds with a key: Pixabay, or any API that answers in JSON.
//! There is nothing to map by hand. Drift looks for the videos in the answer itself.
use crate::{
    google::encode,
    sources::{agent_until, pixabay, plain, wallpaper_size, Look, Page, OFFLINE},
    store::Item,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

/// Keys in the password store that hold a source. "own-" are the user's own addresses.
pub const SLOTS: [&str; 6] = ["pixabay", "own-1", "own-2", "own-3", "own-4", "own-5"];

/// Kept whole in the system's password store, as an address can hold a key too.
#[derive(Clone, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub address: String,
    pub key: String,
}

impl Source {
    pub fn known(id: &str, key: &str) -> Option<Source> {
        (id == "pixabay").then(|| Source { id: id.into(), name: "Pixabay".into(), address: "https://pixabay.com/api/videos/".into(), key: key.into() })
    }

    pub fn own(id: &str, address: &str, key: &str) -> Result<Source, String> {
        if !address.starts_with("https://") && !local(address) {
            return Err("The address must start with https://".into());
        }
        if !address.contains("{query}") {
            return Err("Put {query} in the address, in the place of the search word.".into());
        }
        if !key.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
            return Err("The key has characters that cannot be sent. Copy it again.".into());
        }
        let host = address.split('/').nth(2).unwrap_or_default();
        let host = host.rsplit('@').next().unwrap_or_default();
        let name = host.trim_start_matches("www.").trim_start_matches("api.");
        if name.is_empty() || name.contains(['{', '?']) {
            return Err("The address needs a website name, like https://api.example.com/".into());
        }
        Ok(Source { id: id.into(), name: name.into(), address: address.into(), key: key.into() })
    }

    /// What the password store keeps. The known one needs only its key.
    pub fn stored(&self) -> String {
        if Source::known(&self.id, "").is_some() { self.key.clone() } else { serde_json::json!(self).to_string() }
    }

    pub fn restore(id: &str, stored: &str) -> Option<Source> {
        Source::known(id, stored).or_else(|| serde_json::from_str(stored).ok())
    }

    /// Tells sources apart in the saved results, without giving the address away.
    pub fn mark(&self) -> String {
        format!("{}:{}", self.id, hash(&self.address))
    }

    /// Some answers have the key in their links. Those are never written into the memory of the searches.
    pub fn shown_in(&self, items: &[Item]) -> bool {
        let key = self.key.split_whitespace().last().unwrap_or_default(); // "X-Api-Key: abc", "Bearer abc" or "abc"
        let shown = |link: &String| link.contains(key) || link.contains(&encode(key));
        !key.is_empty() && items.iter().any(|i| [&i.url, &i.preview, &i.thumb, &i.page].into_iter().any(shown))
    }

    pub fn search(&self, look: &Look, end: Instant) -> Result<Page, String> {
        if self.id == "pixabay" {
            return pixabay(look, &self.key, end);
        }
        self.videos(look, end).map(|(page, _)| page)
    }

    /// One real search before the source is saved. Returns what to tell the user.
    pub fn try_out(&self) -> Result<String, String> {
        let (name, end) = (&self.name, Instant::now() + Duration::from_secs(15));
        let fine = Ok(format!("{name} is on"));
        let look = |words: &str| Look { words: words.into(), ..Look::default() };
        if self.id == "pixabay" {
            return pixabay(&look("sea"), &self.key, end).and(fine);
        }
        match self.videos(&look("nature"), end)? {
            (_, 0) => Err(format!("{name} answered, but Drift found no videos in the answer. Check the address.")),
            (page, _) if page.items.is_empty() => Ok(format!("{name} is on. Its first results had nothing in 2K, so some topics may stay empty.")),
            _ => fine,
        }
    }

    /// The wallpapers, and how many videos of any size the answer held.
    fn videos(&self, look: &Look, end: Instant) -> Result<(Page, usize), String> {
        let Some(body) = self.get(&self.address, look, end)? else { return Ok((Page::default(), 0)) };
        let list = videos(&body);
        let more = !list.is_empty() && self.address.contains("{page}");
        // The line to the window has a limit, and nobody looks through more on one page.
        Ok((Page { items: list.iter().filter_map(|v| self.item(v, look.tall)).take(200).collect(), more, poor: false }, list.len()))
    }

    /// The answer as JSON. None past the last page.
    fn get(&self, address: &str, look: &Look, end: Instant) -> Result<Option<Value>, String> {
        let name = &self.name;
        if look.page > 0 && !address.contains("{page}") {
            return Ok(None);
        }
        let url = address
            .replace("{key}", &encode(&self.key))
            .replace("{page}", &(look.page + 1).to_string())
            .replace("{shape}", if look.tall { "portrait" } else { "landscape" })
            .replace("{query}", &encode(if look.words.is_empty() { "nature" } else { &look.words }));
        let mut req = agent_until(end).get(&url).header("Accept", "application/json");
        if !self.key.is_empty() && !address.contains("{key}") {
            // "X-Api-Key: abc" names its own header.
            let (header, value) = self.key.split_once(": ").unwrap_or(("Authorization", &self.key));
            req = req.header(header, value.trim());
            // An answer can point to another website. `Authorization` is left out there, any other header would go along.
            if !header.eq_ignore_ascii_case("authorization") {
                req = req.config().max_redirects(0).build();
            }
        }
        let mut res = req.call().map_err(|e| match e {
            ureq::Error::Timeout(_) => format!("{name} did not answer. Try again in a moment."),
            _ => OFFLINE.into(),
        })?;
        match res.status().as_u16() {
            200..=299 => {}
            401 | 403 => return Err(format!("{name} did not accept the key. Check it in Settings.")),
            429 => return Err(format!("{name} is busy. Try again in a few minutes.")),
            _ if look.page > 0 => return Ok(None), // past the last page
            n => return Err(format!("{name} answered with error {n}. Check its address.")),
        }
        let body = res.body_mut().with_config().limit(20 << 20).read_json();
        body.map(Some).map_err(|_| format!("{name} did not answer with JSON, so Drift cannot read it."))
    }

    fn item(&self, v: &Value, tall: bool) -> Option<Item> {
        // Only a source on this computer may point at this computer.
        let trusted = |url: &str| url.starts_with("https://") || (local(url) && local(&self.address));
        let mut all = vec![];
        files(v, "", (0, 0), &mut all);
        all.retain(|f| trusted(f.url));
        let best = all
            .iter()
            .filter(|f| !f.small && wallpaper_size(f.width, f.height, tall))
            .max_by_key(|f| if f.long() <= 4096 { f.long() } else { 0 })?; // 8K only when there is nothing else
        // It moves on a card and fills the opened picture, so not the smallest one.
        let preview = all
            .iter()
            .filter(|f| f.url != best.url && (f.small || (480..=1280).contains(&f.long())))
            .min_by_key(|f| (!(900..=1300).contains(&f.long()), !f.small, f.long()));
        let seconds = match size(v, &["duration", "seconds", "length"]) {
            ms if ms >= 1000 => ms / 1000,
            s => s,
        };
        if seconds > 0 && !(5..=120).contains(&seconds) {
            return None;
        }
        let page = ["url", "page", "page_url", "pageURL", "html_url", "link"]
            .iter()
            .filter_map(|k| v[*k].as_str())
            .find(|u| u.starts_with("https://") && video_kind(u, None).is_none())
            .unwrap_or_default();
        let title = [words(v, &["title", "name", "description", "alt", "tags"]), slug(page)]
            .into_iter()
            .find(|t| !t.is_empty())
            .unwrap_or_else(|| format!("From {}", self.name));
        let own_id = match &v["id"] {
            Value::Null => best.url.split('?').next().unwrap_or_default().to_string(),
            id => id.to_string(),
        };
        Some(Item {
            id: format!("{}-{}", self.id.split('-').next()?, hash(&format!("{}|{own_id}", self.address))),
            title,
            author: words(v, &["user", "author", "creator", "photographer", "username", "artist"]),
            license: self.name.clone(),
            page: page.into(),
            url: best.url.into(),
            thumb: image(v).filter(|u| trusted(u)).unwrap_or_default().into(),
            preview: preview.map(|f| f.url).unwrap_or_default().into(),
            ext: best.ext.into(),
            width: best.width,
            height: best.height,
            seconds,
            ..Default::default()
        })
    }
}

/// A server on this very computer, the only kind that may go without https.
fn local(url: &str) -> bool {
    ["http://localhost:", "http://127.0.0.1:"].iter().any(|h| {
        url.strip_prefix(h).and_then(|rest| rest.split('/').next()).is_some_and(|port| port.parse::<u16>().is_ok())
    })
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

struct File<'a> {
    url: &'a str,
    ext: &'static str,
    width: u32,
    height: u32,
    small: bool,
}

impl File<'_> {
    fn long(&self) -> u32 {
        self.width.max(self.height)
    }
}

/// The outermost list whose entries hold video files.
fn videos(v: &Value) -> &[Value] {
    let holds = |x: &Value| {
        let mut found = vec![];
        files(x, "", (0, 0), &mut found);
        x.is_object() && !found.is_empty()
    };
    match v {
        Value::Array(a) if a.iter().any(holds) => a,
        Value::Array(a) => a.iter().map(videos).find(|l| !l.is_empty()).unwrap_or_default(),
        Value::Object(o) => o.values().map(videos).find(|l| !l.is_empty()).unwrap_or_default(),
        _ => &[],
    }
}

/// Every video address below `v`. A file without its own size has the size of what holds it.
fn files<'a>(v: &'a Value, name: &str, outer: (u32, u32), out: &mut Vec<File<'a>>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| files(x, name, outer, out)),
        Value::Object(o) => {
            let own = (size(v, &["width", "w", "max_width"]), size(v, &["height", "h", "max_height"]));
            let (width, height) = if own.0 > 0 && own.1 > 0 { own } else { outer };
            let mime = o.values().filter_map(Value::as_str).find_map(|t| match t {
                "video/mp4" => Some("mp4"),
                "video/webm" => Some("webm"),
                "video/quicktime" => Some("mov"),
                _ => None,
            });
            for (k, x) in o {
                let name = format!("{name} {}", k.to_lowercase());
                let Some(url) = x.as_str() else {
                    files(x, &name, (width, height), out);
                    continue;
                };
                let link = ["url", "link", "src", "href", "file", "download"].contains(&k.as_str());
                if let Some(ext) = video_kind(url, mime.filter(|_| link)) {
                    let small = ["preview", "tiny", "small", "thumb", "sample", "low"].iter().any(|w| name.contains(w));
                    out.push(File { url, ext, width, height, small });
                }
            }
        }
        _ => {}
    }
}

/// "https://a.b/c.MP4?x=1" ends in "mp4".
fn ending(url: &str) -> Option<String> {
    let last = url.split(['?', '#']).next()?.rsplit('/').next()?;
    last.rsplit_once('.').map(|e| e.1.to_lowercase())
}

/// The address decides. Its given type counts only when the address has no ending.
fn video_kind(url: &str, mime: Option<&'static str>) -> Option<&'static str> {
    if !url.starts_with("http") {
        return None;
    }
    match ending(url).as_deref() {
        Some("mp4") => Some("mp4"),
        Some("webm") => Some("webm"),
        Some("mov") => Some("mov"),
        Some(_) => None,
        None => mime,
    }
}

/// The first picture, but never the face of whoever made the video.
fn image(v: &Value) -> Option<&str> {
    match v {
        Value::Array(a) => a.iter().find_map(image),
        Value::Object(o) => {
            let picture = |(k, x): (&String, &'_ Value)| {
                let url = x.as_str().filter(|u| u.starts_with("http"))?;
                let ending = ending(url);
                let named = ["thumb", "image", "poster", "picture", "cover"].iter().any(|w| k.to_lowercase().contains(w));
                let is = match ending.as_deref() {
                    Some("jpg" | "jpeg" | "png" | "webp" | "avif") => true,
                    None => named,
                    _ => false,
                };
                is.then(|| k.clone())
            };
            let person = |k: &str| ["user", "author", "creator", "avatar", "photographer", "artist"].iter().any(|w| k.to_lowercase().contains(w));
            let here = o.iter().filter(|(k, _)| !person(k)).find_map(picture);
            here.and_then(|k| o[&k].as_str())
                .or_else(|| o.iter().filter(|(k, _)| !person(k)).find_map(|(_, x)| image(x)))
        }
        _ => None,
    }
}

fn number(v: &Value) -> u32 {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).unwrap_or(0.0) as u32
}

fn size(v: &Value, names: &[&str]) -> u32 {
    names.iter().map(|k| number(&v[*k])).find(|n| *n > 0).unwrap_or(0)
}

/// The first of these fields that says something: a text, a list of texts, or an object with a name.
fn words(v: &Value, names: &[&str]) -> String {
    let say = |x: &Value| match x {
        Value::String(s) if !s.starts_with("http") => plain(s),
        Value::Array(a) => plain(&a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")),
        Value::Object(_) => plain(["name", "username", "title"].iter().find_map(|k| x[*k].as_str()).unwrap_or_default()),
        _ => String::new(),
    };
    names.iter().map(|k| say(&v[*k])).find(|t| !t.is_empty()).unwrap_or_default()
}

/// ".../video/waves-at-night-1234/" becomes "Waves at night".
fn slug(page: &str) -> String {
    let last = page.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let last = last.split(['?', '#']).next().unwrap_or_default();
    let text = last.split('-').filter(|w| !w.bytes().all(|b| b.is_ascii_digit())).collect::<Vec<_>>().join(" ");
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).take(80).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(s: &Source, body: &Value, tall: bool) -> (Vec<Item>, usize) {
        let list = videos(body);
        (list.iter().filter_map(|v| s.item(v, tall)).collect(), list.len())
    }

    #[test]
    fn a_key_never_goes_on_to_another_website() {
        use std::{io::{BufRead, BufReader, Write}, net::TcpListener, time::Duration};
        let (there, other) = (TcpListener::bind("127.0.0.1:0").unwrap(), TcpListener::bind("127.0.0.1:0").unwrap());
        let (here, away) = (there.local_addr().unwrap(), other.local_addr().unwrap());
        let work = std::thread::spawn(move || {
            let (mut stream, _) = there.accept().unwrap();
            let lines: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).take_while(|l| !l.is_empty()).collect();
            write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://{away}/api\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
            lines
        });
        let s = Source::own(SLOTS[1], &format!("http://{here}/api?q={{query}}"), "X-Api-Key: secret").unwrap();
        let why = s.videos(&Look::default(), Instant::now() + Duration::from_secs(5)).unwrap_err();
        assert!(why.ends_with("answered with error 302. Check its address."), "{why}");
        assert!(work.join().unwrap().iter().any(|l| l.eq_ignore_ascii_case("x-api-key: secret")), "its own website gets the key");
        other.set_nonblocking(true).unwrap();
        assert!(other.accept().is_err(), "the other website was never asked");
    }

    #[test]
    fn of_many_sizes_the_right_ones_are_taken() {
        let s = Source::own("own-1", "https://api.example.com/find?q={query}", "k").unwrap();
        let file = |w: Value, h: Value, name: &str| json!({"id": 1, "quality": "uhd", "file_type": "video/mp4", "width": w, "height": h, "link": format!("https://videos.example.com/video-files/9/{name}")});
        let body = json!({"page": 1, "per_page": 80, "url": "https://www.example.com/videos/", "videos": [{
            "id": 9, "width": 3840, "height": 2160, "duration": 14, "url": "https://www.example.com/video/waves-at-night-1234/",
            "image": "https://images.example.com/videos/9/free.jpeg?w=500",
            "user": {"id": 2, "name": "Ann", "url": "https://www.example.com/@ann"},
            "video_files": [file(json!(640), json!(360), "tiny.mp4"), file(json!(960), json!(540), "sd.mp4"), file(json!(3840), json!(2160), "uhd.mp4"),
                file(json!(1920), json!(1080), "hd.mp4"), file(Value::Null, Value::Null, "list.m3u8")],
            "video_pictures": [{"id": 3, "picture": "https://images.example.com/videos/9/p.jpg", "nr": 0}]}]});
        let (items, seen) = read(&s, &body, false);
        assert_eq!((items.len(), seen), (1, 1));
        let i = &items[0];
        assert_eq!(i.url, "https://videos.example.com/video-files/9/uhd.mp4");
        assert_eq!(i.preview, "https://videos.example.com/video-files/9/sd.mp4");
        assert_eq!(i.thumb, "https://images.example.com/videos/9/free.jpeg?w=500");
        assert_eq!((i.title.as_str(), i.author.as_str(), i.license.as_str()), ("Waves at night", "Ann", "example.com"));
        assert_eq!((i.width, i.seconds), (3840, 14));
        assert!(i.valid() && i.id.starts_with("own-"));
        assert!(read(&s, &body, true).0.is_empty(), "wide is not for an upright screen");
    }

    #[test]
    fn reads_an_api_it_has_never_seen() {
        let s = Source::own("own-1", "https://api.example.com/find?q={query}", "").unwrap();
        assert_eq!(s.name, "example.com");
        let body = json!({"meta": {"total": "2"}, "data": {"results": [
            {"id": "abc", "title": "Neon <b>rain</b>", "author": {"username": "bo", "avatar": "https://x.com/face.png"},
             "max_width": "2560", "max_height": "1440", "duration": 9000,
             "poster": "https://x.com/poster/1", "urls": {"mp4": "https://x.com/v.mp4?sig=1", "mp4_preview": "https://x.com/p.mp4"}},
            {"id": "small", "width": 1920, "height": 1080, "file": "https://x.com/s.webm"}]}});
        let (items, seen) = read(&s, &body, false);
        assert_eq!((items.len(), seen), (1, 2), "1080p is out");
        let i = &items[0];
        assert_eq!((i.url.as_str(), i.preview.as_str()), ("https://x.com/v.mp4?sig=1", "https://x.com/p.mp4"));
        assert_eq!((i.thumb.as_str(), i.title.as_str(), i.author.as_str(), i.seconds), ("https://x.com/poster/1", "Neon rain", "bo", 9));
        assert!(i.valid() && i.id.starts_with("own-"));
        assert_eq!(read(&s, &json!({"error": "no"}), false).1, 0);
    }

    /// Longer than what goes to the window in one piece, it closed the window.
    #[test]
    fn a_giant_answer_is_cut() {
        let film = |n: u32| json!({"id": n, "width": 3840, "height": 2160, "url": format!("https://x.com/{n}.mp4")});
        let (address, _) = crate::sources::tests::answers(vec![(200, json!((0..1000).map(film).collect::<Vec<_>>()).to_string())]);
        let s = Source::own("own-1", &format!("{address}?q={{query}}"), "").unwrap();
        let (page, all) = s.videos(&Look::default(), Instant::now() + std::time::Duration::from_secs(5)).unwrap();
        assert_eq!((page.items.len(), all), (200, 1000));
    }

    #[test]
    fn a_far_source_cannot_point_at_this_computer() {
        let far = Source::own("own-1", "https://api.example.com/{query}", "").unwrap();
        let near = Source::own("own-1", "http://127.0.0.1:80/{query}", "").unwrap();
        for url in ["http://127.0.0.1:80/v.mp4", "http://x.com/v.mp4"] {
            let body = json!([{"width": 3840, "height": 2160, "url": url}]);
            assert!(read(&far, &body, false).0.is_empty(), "{url}");
            assert_eq!(read(&near, &body, false).0.len(), url.contains("127") as usize);
        }
    }

    #[test]
    fn wrong_addresses_are_explained() {
        for bad in ["http://x.com/{query}", "https://x.com/", "ftp://x/{query}", "http://localhost:1@x.com/{query}", "https://{query}"] {
            assert!(Source::own("own-1", bad, "").is_err(), "{bad}");
        }
        assert!(Source::own("own-1", "https://x.com/{query}", "two\nlines").is_err());
    }

    #[test]
    fn a_source_survives_the_password_store() {
        let own = Source::own("own-2", "https://x.com/{query}?k=SECRET", "abc").unwrap();
        let back = Source::restore("own-2", &own.stored()).unwrap();
        assert_eq!((back.address, back.key), (own.address.clone(), own.key.clone()));
        assert!(!own.mark().contains("SECRET") && !own.name.contains("SECRET"));
        assert_eq!(Source::known("pixabay", "abc").unwrap().stored(), "abc", "as earlier versions saved it");
    }
}
