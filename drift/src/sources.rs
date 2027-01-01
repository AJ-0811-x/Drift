//! Finds wallpapers: moving ones of at least 2560x1440 and still ones in 4K. Only official APIs.
use crate::{store::Item, talk::Kind};
use serde_json::Value;
use std::{
    collections::HashSet,
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const OFFLINE: &str = "No connection. Your own wallpapers still work.";
const BUSY: &str = "Wikimedia Commons is busy right now. Try again in a moment.";
pub const COMMONS: &str = "https://commons.wikimedia.org/w/api.php";

/// Wikimedia asks every app for a contact address or web page in this line.
/// Set DRIFT_CONTACT when building.
fn user_agent() -> String {
    format!("Drift/{} ({})", env!("CARGO_PKG_VERSION"), option_env!("DRIFT_CONTACT").unwrap_or("desktop wallpaper app"))
}

fn config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(20)))
        .user_agent(user_agent())
}

pub fn agent() -> ureq::Agent {
    config().build().into()
}

/// For one question that has to be over at this moment.
pub fn agent_until(end: Instant) -> ureq::Agent {
    config().timeout_global(Some(end.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)))).build().into()
}

/// One look at one source, in words that this source understands.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub kind: Kind,
    /// Empty: the best of everything.
    pub words: String,
    /// Counts from 0.
    pub page: u32,
    /// Upright instead of wide.
    pub tall: bool,
}

#[derive(Debug, Default)]
pub struct Page {
    pub items: Vec<Item>,
    /// There is another page.
    pub more: bool,
    /// Not what was asked for, only the best that could be had now. It is not remembered.
    pub poor: bool,
}

/// Wikimedia Commons works without a key. Its search is often too busy for a moment, so it is asked again until the time is up.
/// `category` holds files for a topic. It needs no search, so it is the way out while that stays busy.
/// shortcut: only its first 50 files, page through gcmcontinue if that feels short.
pub fn commons(api: &str, look: &Look, category: &str, end: Instant) -> Result<Page, String> {
    // Several questions at the same time and Wikimedia refuses them.
    static TURN: Mutex<()> = Mutex::new(());
    let still = look.kind == Kind::Still;
    let size = match (still, look.tall) {
        (true, false) => "filemime:jpeg filew:>3839 fileh:>2159",
        (true, true) => "filemime:jpeg fileh:>3839 filew:>2159 filew:<5000",
        (false, false) => "filetype:video filew:>2559",
        (false, true) => "filetype:video fileh:>2559 filew:<2200",
    };
    let mut lost = 0;
    for attempt in 0u32.. {
        let by_category = attempt >= 3 && look.page == 0 && !category.is_empty();
        let mut ask = vec![
            ("action", "query".to_string()),
            ("format", "json".into()),
            ("formatversion", "2".into()),
        ];
        ask.extend(if by_category {
            vec![("generator", "categorymembers".into()), ("gcmtype", "file".into()), ("gcmlimit", "50".into()), ("gcmtitle", format!("Category:{category}"))]
        } else {
            let search = format!("{size} {}", look.words);
            vec![("generator", "search".into()), ("gsrnamespace", "6".into()), ("gsrlimit", "50".into()), ("gsroffset", (look.page * 50).to_string()), ("gsrsearch", search)]
        });
        ask.extend(if still {
            vec![("prop", "imageinfo".into()), ("iiprop", "url|size|mime|extmetadata".into()), ("iiurlwidth", "1920".into()), ("iiextmetadatafilter", "Artist|LicenseShortName".into())]
        } else {
            vec![
                ("prop", "videoinfo".into()),
                ("viprop", "url|size|mime|derivatives|extmetadata".into()),
                ("viurlwidth", "960".into()),
                ("viextmetadatafilter", "Artist|LicenseShortName".into()),
            ]
        });
        let answer = {
            let _turn = TURN.lock().unwrap();
            if Instant::now() >= end {
                break;
            }
            agent_until(end).get(api).query_pairs(ask).call()
        };
        let mut wait = Duration::from_millis(700);
        match answer {
            Ok(mut res) if res.status() == 200 => {
                let body: Value = res.body_mut().with_config().limit(30 << 20).read_json().map_err(|_| OFFLINE)?;
                if body.get("error").is_none() {
                    let mut items = parse_commons(&body, look);
                    if by_category {
                        // A category knows nothing of the words that the search leaves out.
                        let not: Vec<String> = look.words.split_whitespace().filter_map(|w| w.strip_prefix('-')).map(str::to_lowercase).collect();
                        items.retain(|i| !not.iter().any(|w| i.title.to_lowercase().contains(w.as_str())));
                    }
                    // An empty category says nothing about what the search would find.
                    if !(by_category && items.is_empty()) {
                        return Ok(Page { items, more: !by_category && body["continue"]["gsroffset"].is_u64(), poor: by_category });
                    }
                }
            }
            Ok(res) => wait = Duration::from_secs(retry_after(&res).unwrap_or(2)),
            // Once can be a hiccup.
            Err(_) if lost > 0 => return Err(OFFLINE.into()),
            Err(_) => lost += 1,
        }
        if Instant::now() + wait >= end {
            break;
        }
        sleep(wait);
    }
    Err(BUSY.into())
}

/// At most an hour, whatever a source sends: a giant number would be too much for the clock.
pub fn retry_after(res: &ureq::http::Response<ureq::Body>) -> Option<u64> {
    res.headers().get("retry-after")?.to_str().ok()?.parse().ok().map(|s: u64| s.min(3600))
}

pub fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

pub fn num(v: &Value) -> u32 {
    v.as_f64().unwrap_or(0.0) as u32
}

/// "<a href=..>Ann &amp; Bo</a>" becomes "Ann & Bo".
pub fn plain(html: &str) -> String {
    strip(html).chars().take(80).collect()
}

pub fn strip(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn no_query(url: &str) -> String {
    url.split('?').next().unwrap_or_default().to_string()
}

/// 16:10 to 17:9, or the same turned upright. A shape of 2:1 is a 360 degree video or a map, not a wallpaper.
pub fn wallpaper_size(w: u32, h: u32, tall: bool) -> bool {
    let (long, short) = if tall { (h, w) } else { (w, h) };
    long >= 2560 && short >= 1440 && long * 100 >= short * 155 && long * 100 <= short * 195
}

/// Shapes that fill a screen without losing much: 5:4 to 12:5, or turned upright. And enough pixels: 4K, or an upright one that fills a
/// screen of 1440x2560.
pub fn picture_size(w: u32, h: u32, tall: bool) -> bool {
    let (long, short) = if tall { (h, w) } else { (w, h) };
    let enough = if tall { long >= 2560 && short >= 1440 } else { long >= 3840 && short >= 2160 };
    enough && long * 100 >= short * 125 && long * 100 <= short * 240 && long as u64 * short as u64 <= 50_000_000
}

/// Clips made to explain something, not to look at.
fn explains(title: &str) -> bool {
    let title = title.to_lowercase();
    ["svs", "promo", "interview", "visualization", "simulation", "tutorial", "lecture", "trailer", "news", "how to", "forecast", "hubblecast", "esocast"]
        .iter()
        .any(|w| title.contains(w))
}

fn parse_commons(body: &Value, look: &Look) -> Vec<Item> {
    let mut pages: Vec<&Value> = body["query"]["pages"].as_array().into_iter().flatten().collect();
    pages.sort_by_key(|p| p["index"].as_u64().unwrap_or(u64::MAX));
    let read = if look.kind == Kind::Still { commons_still } else { commons_item };
    let mut items: Vec<Item> = pages.into_iter().filter_map(|p| read(p, look.tall)).collect();
    if look.kind == Kind::Live {
        // Of "Beach mov01", "Beach mov02" and "Beach mov03" the first one is enough.
        let mut seen = HashSet::new();
        items.retain(|i| seen.insert(crate::names::name(i).trim_end_matches(|c: char| !c.is_alphabetic()).to_lowercase()));
    }
    items
}

/// Commons makes smaller copies of a picture in a few widths: 960, 1920 and 3840 are some of them.
fn commons_still(page: &Value, tall: bool) -> Option<Item> {
    let v = &page["imageinfo"][0];
    let (w, h, bytes) = (num(&v["width"]), num(&v["height"]), v["size"].as_f64()?);
    let preview = no_query(&text(&v["thumburl"]));
    if v["mime"] != "image/jpeg" || w == 0 || !preview.contains("/1920px-") {
        return None;
    }
    let copy = |width: u32| (w > width).then(|| (preview.replace("/1920px-", &format!("/{width}px-")), width, ((h as u64 * width as u64 + w as u64 / 2) / w as u64) as u32));
    let original = |limit: f64| (bytes < limit).then(|| (no_query(&text(&v["url"])), w, h));
    // A copy is made for screens and much smaller than the file from the camera. For an upright screen the original is the only one in 4K.
    let choice = if tall { [original(15e6), copy(1920), copy(3840)] } else { [copy(3840), original(25e6), None] };
    let (url, width, height) = choice.into_iter().flatten().find(|(url, w, h)| allowed(url) && picture_size(*w, *h, tall))?;
    Some(Item { url, thumb: copy(960)?.0, preview, ext: "jpg".into(), width, height, ..about(page, v)? })
}

/// Who made it, and how it may be used.
fn about(page: &Value, v: &Value) -> Option<Item> {
    let title = text(&page["title"]);
    let title = title.strip_prefix("File:").unwrap_or(&title);
    Some(Item {
        id: format!("commons-{}", page["pageid"].as_u64()?),
        title: title.rsplit_once('.').map_or(title, |t| t.0).replace('_', " "),
        author: plain(&text(&v["extmetadata"]["Artist"]["value"])),
        license: plain(&text(&v["extmetadata"]["LicenseShortName"]["value"])),
        page: text(&v["descriptionurl"]),
        ..Default::default()
    })
}

fn commons_item(page: &Value, tall: bool) -> Option<Item> {
    let v = &page["videoinfo"][0];
    let seconds = v["duration"].as_f64()?;
    let mbit = v["size"].as_f64()? * 8.0 / seconds.max(1.0) / 1e6;
    if !wallpaper_size(num(&v["width"]), num(&v["height"]), tall) || !(5.0..=120.0).contains(&seconds) || mbit < 4.0 {
        return None;
    }
    // VP9 plays on both systems and is much smaller than most original uploads.
    let vp9: Vec<&Value> = v["derivatives"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["transcodekey"].as_str().is_some_and(|k| k.ends_with(".vp9.webm")))
        .collect();
    let best = vp9
        .iter()
        .filter(|d| wallpaper_size(num(&d["width"]), num(&d["height"]), tall))
        .max_by_key(|d| num(&d["height"]));
    // Their own copies mostly stop at 1080p, so 2K and 4K usually means the original.
    // Not when it is huge, or in VP8, which graphics chips do not play.
    let heavy = v["size"].as_f64()? > 250e6
        || v["derivatives"].as_array().into_iter().flatten().any(|d| {
            d["transcodekey"].is_null() && d["type"].as_str().is_some_and(|t| t.contains("vp8"))
        });
    let best = best.filter(|d| heavy || num(&d["height"]) >= num(&v["height"]));
    let (url, width, height, ext) = match best {
        None if heavy => return None,
        Some(d) => (text(&d["src"]), num(&d["width"]), num(&d["height"]), "webm"),
        None => {
            let ext = match v["mime"].as_str()? {
                "video/webm" => "webm",
                "video/mp4" => "mp4",
                _ => return None,
            };
            (text(&v["url"]), num(&v["width"]), num(&v["height"]), ext)
        }
    };
    // It moves on a card and fills the opened picture, so not the smallest one.
    let preview = vp9
        .iter()
        .filter(|d| (240..=720).contains(&num(&d["height"]).min(num(&d["width"]))))
        .min_by_key(|d| num(&d["height"]).min(num(&d["width"])).abs_diff(540))
        .map(|d| no_query(&text(&d["src"])))
        .unwrap_or_default();
    let item = Item {
        url: no_query(&url),
        thumb: no_query(&text(&v["thumburl"])),
        preview,
        ext: ext.into(),
        width,
        height,
        seconds: seconds as u32,
        ..about(page, v)?
    };
    (allowed(&item.url) && !explains(&item.title)).then_some(item)
}

/// Only videos: without a permission of their own, pictures come from here in 1280 pixels, which is not 4K.
pub fn pixabay(look: &Look, key: &str, end: Instant) -> Result<Page, String> {
    // Wide 4K is 2160 high, so a minimum height of 2560 leaves only upright videos.
    let (width, height) = if look.tall { ("1440", "2560") } else { ("2560", "1440") };
    let ask = agent_until(end)
        .get("https://pixabay.com/api/videos/")
        .query("key", key)
        .query("page", (look.page + 1).to_string())
        .query("per_page", "50")
        .query("min_width", width)
        .query("min_height", height)
        .query("safesearch", "true");
    let ask = if look.words.is_empty() { ask.query("editors_choice", "true") } else { ask.query("q", look.words.chars().take(100).collect::<String>()) };
    let mut res = ask.call().map_err(|_| OFFLINE)?;
    match res.status().as_u16() {
        200 => {}
        429 => return Err("Pixabay is busy right now. Try again in a minute.".into()),
        _ if look.page > 0 => return Ok(Page::default()), // past the last page
        _ => return Err("Pixabay did not accept the key. Check it in Settings.".into()),
    }
    let body: Value = res.body_mut().read_json().map_err(|_| OFFLINE)?;
    let more = body["totalHits"].as_u64().unwrap_or(0) > (look.page as u64 + 1) * 50;
    Ok(Page { items: parse_pixabay(&body, look.tall), more, poor: false })
}

fn parse_pixabay(body: &Value, tall: bool) -> Vec<Item> {
    let hits = body["hits"].as_array().into_iter().flatten();
    hits.filter_map(|h| {
        let v = ["large", "medium"].iter().map(|s| &h["videos"][s]).find(|v| {
            allowed(v["url"].as_str().unwrap_or_default()) && wallpaper_size(num(&v["width"]), num(&v["height"]), tall)
        })?;
        let small = ["small", "tiny"].iter().map(|s| &h["videos"][s]).find(|v| v["url"].as_str().is_some_and(allowed)).unwrap_or(&Value::Null);
        let seconds = num(&h["duration"]);
        (5..=120).contains(&seconds).then(|| Item {
            id: format!("pixabay-{}", h["id"].as_u64().unwrap_or_default()),
            title: text(&h["tags"]),
            author: text(&h["user"]),
            license: "Pixabay".into(),
            page: text(&h["pageURL"]),
            url: text(&v["url"]),
            thumb: text(&small["thumbnail"]),
            preview: text(&small["url"]),
            ext: "mp4".into(),
            width: num(&v["width"]),
            height: num(&v["height"]),
            seconds,
            ..Default::default()
        })
    })
    .collect()
}

/// Pexels is no source any more, its two are only for wallpapers that are in a library already.
/// A synced file could name any address, so only the known hosts are used. Wikimedia has two: the second one makes the copies in other sizes.
pub fn allowed(url: &str) -> bool {
    ["https://upload.wikimedia.org/", "https://thumb.wikimedia.org/", "https://cdn.pixabay.com/", "https://videos.pexels.com/", "https://images.pexels.com/"]
        .iter()
        .any(|h| url.starts_with(h))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    fn page(w: u32, h: u32, seconds: f64, size: u64) -> Value {
        json!({"pageid": 7, "index": 1, "title": "File:Night_sky.webm", "videoinfo": [{
            "width": w, "height": h, "duration": seconds, "size": size, "mime": "video/webm",
            "url": "https://upload.wikimedia.org/a/orig.webm?utm=1",
            "extmetadata": {"Artist": {"value": "<a href='x'>Ann &amp; Bo</a>"}},
            "derivatives": [
                {"src": "https://upload.wikimedia.org/a/orig.webm", "width": w, "height": h},
                {"src": "https://upload.wikimedia.org/a/360.webm?x", "width": 640, "height": 360, "transcodekey": "360p.vp9.webm"},
                {"src": "https://upload.wikimedia.org/a/1080.webm?x", "width": 1920, "height": 1080, "transcodekey": "1080p.vp9.webm"}
            ]}]})
    }

    fn parse(p: Value) -> Vec<Item> {
        parse_commons(&json!({"query": {"pages": [p]}}), &Look::default())
    }

    /// Since December 2026 the copies have an address of their own.
    const COPY: &str = "https://thumb.wikimedia.org/wikipedia/commons/thumb/a/ab/Sea.jpg";

    /// A picture on Commons as it answers for copies of 1920 pixels.
    fn picture(w: u32, h: u32, size: u64, tall: bool) -> Option<Item> {
        let name = "https://upload.wikimedia.org/wikipedia/commons";
        let thumb = if w > 1920 { format!("{COPY}/1920px-Sea.jpg?utm_source=x") } else { format!("{name}/a/ab/Sea.jpg") };
        let page = json!({"pageid": 8, "index": 1, "title": "File:Sea.jpg", "imageinfo": [{
            "width": w, "height": h, "size": size, "mime": "image/jpeg", "url": format!("{name}/a/ab/Sea.jpg?utm_source=x"), "thumburl": thumb,
            "descriptionurl": "https://commons.wikimedia.org/wiki/File:Sea.jpg",
            "extmetadata": {"Artist": {"value": "<b>Ann</b>"}, "LicenseShortName": {"value": "CC BY-SA 4.0"}}}]});
        parse_commons(&json!({"query": {"pages": [page]}}), &Look { kind: Kind::Still, tall, ..Default::default() }).pop()
    }

    #[test]
    fn a_still_is_really_4k_and_says_who_made_it() {
        let i = picture(6000, 4000, 20 << 20, false).unwrap();
        assert_eq!((i.width, i.height), (3840, 2560), "the copy, not the file from the camera");
        assert_eq!([&i.url, &i.thumb], [&format!("{COPY}/3840px-Sea.jpg"), &format!("{COPY}/960px-Sea.jpg")]);
        assert!(i.preview.ends_with("/1920px-Sea.jpg") && i.valid() && i.still());
        assert_eq!((i.title.as_str(), i.author.as_str(), i.license.as_str()), ("Sea", "Ann", "CC BY-SA 4.0"));
        assert_eq!(i.page, "https://commons.wikimedia.org/wiki/File:Sea.jpg");
        assert_eq!(picture(3840, 2160, 5 << 20, false).unwrap().url, "https://upload.wikimedia.org/wikipedia/commons/a/ab/Sea.jpg", "exactly 4K is the original");
        let wide = picture(6000, 2600, 9 << 20, false).unwrap();
        assert_eq!((wide.width, wide.height), (6000, 2600), "a copy of 3840 would be only 1664 high");
        for (w, h, size) in [(3839, 2160, 1), (3840, 2159, 1), (6000, 2600, 30 << 20), (8000, 3000, 1), (4000, 3800, 1), (12000, 8000, 60 << 20)] {
            let found = picture(w, h, size, false);
            assert!(found.is_none() || (w, found.as_ref().unwrap().width) == (12000, 3840), "{w}x{h}");
        }
    }

    #[test]
    fn an_upright_still_fills_an_upright_screen() {
        let i = picture(4000, 6000, 12 << 20, true).unwrap();
        assert_eq!((i.width, i.height), (4000, 6000), "the original is the only one in 4K");
        let i = picture(4000, 6000, 40 << 20, true).unwrap();
        assert_eq!((i.width, i.height), (1920, 2880), "too heavy, and the copy fills 1440x2560");
        let i = picture(4600, 5800, 40 << 20, true).unwrap();
        assert_eq!((i.width, i.height), (3840, 4842), "the smaller copy would be only 2420 high");
        assert!(picture(6000, 4000, 1 << 20, true).is_none() && picture(4000, 6000, 1 << 20, false).is_none());
    }

    /// Answers one after another, each to one question. Gives its address, and the questions at the end.
    pub fn answers(all: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/api", listener.local_addr().unwrap());
        let work = std::thread::spawn(move || {
            all.into_iter()
                .map(|(code, text)| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap);
                    let first = lines.next().unwrap();
                    lines.find(String::is_empty);
                    write!(stream, "HTTP/1.1 {code} X\r\nRetry-After: 1\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
                    first
                })
                .collect()
        });
        (address, work)
    }

    #[test]
    fn nobody_can_make_it_wait_for_ever() {
        let answer = |wait: &str| ureq::http::Response::builder().header("retry-after", wait).body(ureq::Body::builder().data("")).unwrap();
        assert_eq!(retry_after(&answer("7")), Some(7));
        assert_eq!(retry_after(&answer("18446744073709551615")), Some(3600), "a giant number ended Drift");
        assert_eq!(retry_after(&answer("Wed, 21 Oct 2026 07:28:00 GMT")), None);
    }

    #[test]
    fn of_films_with_the_same_name_the_first_one_is_enough() {
        let films = |kind: Kind, titles: &[&str]| {
            let page = |(n, title): (usize, &&str)| {
                let mut page = page(3840, 2160, 20.0, 60 << 20);
                (page["pageid"], page["index"], page["title"]) = (json!(n + 1), json!(n), json!(format!("File:{title}.webm")));
                page
            };
            let body = json!({"query": {"pages": titles.iter().enumerate().map(page).collect::<Vec<_>>()}});
            parse_commons(&body, &Look { kind, ..Default::default() }).into_iter().map(|i| i.id).collect::<Vec<_>>()
        };
        let ids = films(Kind::Live, &["Warnem\u{fc}nde Beach mov01", "Warnem\u{fc}nde Beach mov02", "2020-04-03 Clouds over Belfort", "2020-04-29 Clouds over Belfort", "Waves"]);
        assert_eq!(ids, ["commons-1", "commons-3", "commons-5"]);
    }

    #[test]
    fn a_busy_search_is_asked_again_and_then_its_category() {
        let busy = || (200, r#"{"error":{"code":"cirrussearch-too-busy-error"}}"#.to_string());
        let good = json!({"continue": {"gsroffset": 50}, "query": {"pages": [page(3840, 2160, 20.0, 60 << 20)]}}).to_string();
        // Long, because other tests can hold the turn for some seconds.
        let end = || Instant::now() + Duration::from_secs(30);
        let look = Look { words: "clouds".into(), page: 1, ..Default::default() };
        let (api, asked) = answers(vec![busy(), (429, String::new()), (200, good.clone())]);
        let found = commons(&api, &look, "Clouds", end()).unwrap();
        assert!(found.items.len() == 1 && found.more && !found.poor);
        assert!(asked.join().unwrap().iter().all(|q| q.contains("gsroffset=50") && q.contains("clouds")));
        let (api, asked) = answers(vec![busy(), busy(), busy(), (200, good)]);
        let found = commons(&api, &Look { page: 0, ..look.clone() }, "Clouds", end()).unwrap();
        assert!(found.items.len() == 1 && found.poor && !found.more);
        assert!(asked.join().unwrap()[3].contains("gcmtitle=Category%3AClouds"));
        let (api, asked) = answers(vec![busy()]);
        let start = Instant::now();
        assert_eq!(commons(&api, &look, "", start + Duration::from_millis(600)).unwrap_err(), BUSY);
        assert!(start.elapsed() < Duration::from_secs(1), "the time is up");
        asked.join().unwrap();
        assert_eq!(commons("http://127.0.0.1:9/", &look, "", end()).unwrap_err(), OFFLINE);
    }

    #[test]
    fn an_upright_screen_gets_only_upright_clips() {
        let tall = |p: Value| parse_commons(&json!({"query": {"pages": [p]}}), &Look { tall: true, ..Default::default() });
        let found = tall(page(2160, 3840, 20.0, 60 << 20));
        assert_eq!((found[0].width, found[0].height), (2160, 3840));
        assert_eq!(found[0].preview, "https://upload.wikimedia.org/a/360.webm");
        assert_eq!(tall(page(1440, 2560, 20.0, 60 << 20)).len(), 1, "exactly 2K is in");
        assert!(tall(page(1080, 1920, 20.0, 60 << 20)).is_empty(), "1080p is out");
        assert!(tall(page(3840, 2160, 20.0, 60 << 20)).is_empty(), "wide is out");
        let hit = json!({"hits": [{"id": 5, "duration": 12, "tags": "sea", "user": "Ann", "videos": {
            "large": {"url": "https://cdn.pixabay.com/l.mp4", "width": 2160, "height": 3840}}}]});
        assert_eq!(parse_pixabay(&hit, true).len(), 1);
        assert!(parse_pixabay(&hit, false).is_empty());
    }

    #[test]
    fn keeps_2k_clips_and_labels_the_file_that_is_downloaded() {
        let found = parse(page(3840, 2160, 20.0, 60 << 20));
        assert_eq!(found.len(), 1);
        let i = &found[0];
        assert_eq!((i.width, i.height), (3840, 2160), "the original, not the 1080p copy");
        assert_eq!(i.url, "https://upload.wikimedia.org/a/orig.webm");
        assert_eq!(i.preview, "https://upload.wikimedia.org/a/360.webm");
        assert_eq!((i.title.as_str(), i.author.as_str()), ("Night sky", "Ann & Bo"));
        assert!(i.valid());
        assert_eq!(parse(page(2560, 1440, 20.0, 60 << 20)).len(), 1, "exactly 2K is in");
        // A huge original gives way to a 2K copy, and is dropped when there is none.
        let mut huge = page(3840, 2160, 60.0, 400 << 20);
        assert!(parse(huge.clone()).is_empty());
        huge["videoinfo"][0]["derivatives"][2] = json!({"src": "https://upload.wikimedia.org/a/1440.webm?x",
            "width": 2560, "height": 1440, "transcodekey": "1440p.vp9.webm"});
        assert_eq!((parse(huge.clone())[0].width, parse(huge)[0].height), (2560, 1440), "the label is the real download size");
        let mut old = page(3840, 2160, 20.0, 60 << 20);
        old["videoinfo"][0]["derivatives"][0]["type"] = json!("video/webm; codecs=\"vp8, vorbis\"");
        assert!(parse(old).is_empty());
    }

    #[test]
    fn drops_small_portrait_long_and_low_quality_clips() {
        assert!(parse(page(1920, 1080, 20.0, 60 << 20)).is_empty(), "1080p is out");
        assert!(parse(page(2559, 1439, 20.0, 60 << 20)).is_empty());
        assert!(parse(page(2160, 3840, 20.0, 60 << 20)).is_empty());
        assert!(parse(page(4096, 2048, 20.0, 60 << 20)).is_empty(), "360 degree video");
        let mut talk = page(3840, 2160, 20.0, 60 << 20);
        talk["title"] = json!("File:Interview about the sea.webm");
        assert!(parse(talk).is_empty());
        assert!(parse(page(3840, 2160, 900.0, 900 << 20)).is_empty());
        assert!(parse(page(2560, 1440, 60.0, 5 << 20)).is_empty(), "too few bits for its size");
        assert!(parse(json!({"pageid": 1, "title": "File:x.webm"})).is_empty());
    }

    #[test]
    fn pixabay_skips_empty_and_small_files() {
        let hit = |lw: u32, lurl: &str, mw: u32| {
            json!({"id": 5, "duration": 12, "tags": "sea", "user": "Ann", "videos": {
                "large": {"url": lurl, "width": lw, "height": lw * 9 / 16},
                "medium": {"url": "https://cdn.pixabay.com/m.mp4", "width": mw, "height": mw * 9 / 16}}})
        };
        let one = |h: Value| parse_pixabay(&json!({"hits": [h]}), false);
        assert_eq!(one(hit(3840, "https://cdn.pixabay.com/l.mp4", 1920))[0].width, 3840);
        assert_eq!(one(hit(0, "", 2560))[0].width, 2560);
        assert!(one(hit(0, "", 1920)).is_empty());
    }

    #[test]
    fn only_known_hosts_are_downloaded() {
        for host in ["upload.wikimedia.org", "thumb.wikimedia.org", "cdn.pixabay.com", "videos.pexels.com", "images.pexels.com"] {
            assert!(allowed(&format!("https://{host}/a")));
            for url in [format!("http://{host}/a"), format!("https://{host}.evil.com/a"), format!("https://{host}@evil.com/a"), format!("https://evil.com/{host}/a"), format!("https://x{host}/a")] {
                assert!(!allowed(&url), "{url}");
            }
        }
        assert!(!allowed("file:///c:/x") && !allowed("https://commons.wikimedia.org/a") && !allowed("https://evil.wikimedia.org/a"));
    }
}
