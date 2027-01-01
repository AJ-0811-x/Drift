//! Short names for people. The sources write lists of tags ("sunset, mountain, cloud, Tyrol"), names of files with numbers and dates, or
//! whole sentences. A card has room for a few words.
use crate::store::{Item, DEFAULT};

const LONGEST: usize = 40;
/// They say nothing about what one sees.
const EMPTY: [&str; 32] = [
    "4k", "8k", "2k", "5k", "uhd", "hd", "full hd", "fullhd", "4k video", "hd video", "video", "videos", "footage", "stock footage", "stock video", "free", "free video",
    "royalty free", "wallpaper", "wallpapers", "4k wallpaper", "desktop wallpaper", "live wallpaper", "hd wallpaper", "background", "backgrounds", "video background",
    "free background", "loop", "seamless", "seamless loop", "screensaver",
];
/// True, but better words are mostly there too.
const PALE: [&str; 20] = [
    "nature", "landscape", "scenery", "view", "beautiful", "outdoors", "outdoor", "relax", "relaxing", "relaxation", "calm", "mood", "atmosphere", "scenic", "natural", "travel",
    "background image", "animation", "motion", "environment",
];
/// Words at the end of a file name that are about the file.
const ENDS: [&str; 20] = [
    "cropped", "crop", "copy", "edit", "edited", "hires", "hi-res", "bw", "srgb", "final", "raw", "full", "img", "dsc", "version", "retouched", "timelapse", "time-lapse", "drone", "aerial",
];
/// Nothing ends with one of these.
const SMALL: [&str; 58] = [
    "in", "on", "at", "of", "the", "and", "or", "with", "by", "from", "to", "for", "a", "an", "over", "near", "as", "into", "under", "during", "through", "across", "their", "his", "her",
    "its", "one", "de", "der", "die", "das", "dem", "den", "im", "am", "vom", "von", "und", "bei", "mit", "du", "des", "au", "aux", "la", "le", "les", "el", "en", "y", "et", "da", "do",
    "di", "desde", "van", "op", "lub",
];
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const ENDINGS: [&str; 12] = [".jpg", ".jpeg", ".png", ".webp", ".tif", ".tiff", ".webm", ".ogv", ".ogg", ".mp4", ".mov", ".gif"];

pub fn name(item: &Item) -> String {
    if item.id == DEFAULT {
        return "Ridgeline".into();
    }
    let title = item.title.replace('_', " ");
    if item.id.starts_with("file-") {
        // The person's own words, whatever they are: two files called 0017 and 0018 stay two.
        let own = short(&title.split_whitespace().collect::<Vec<_>>().join(" "));
        if !own.is_empty() {
            return large_first(&own);
        }
    }
    let made = match () {
        _ if item.id.starts_with("pixabay-") || tag_list(&title) => tags(&title),
        _ => file(&title, item.id.starts_with("own-")),
    };
    let made = made.trim_matches(|c: char| !in_word(c) && !"!?)".contains(c) && c != '\'').to_string();
    if made.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        let kind = if item.still() { "Picture" } else { "Video" };
        return if item.author.trim().is_empty() { kind.into() } else { short(&format!("{kind} by {}", item.author.trim())) };
    }
    large_first(&made)
}

/// Also the signs that Hindi, Tamil, Thai and other scripts put on their letters. Without them it is another word.
pub fn in_word(c: char) -> bool {
    c.is_alphanumeric() || ('\u{300}'..='\u{1FFF}').contains(&c)
}

fn large_first(text: &str) -> String {
    // "TAXI" shouts.
    let large = text.chars().filter(|c| c.is_uppercase()).count();
    let text = if large > 3 && text.chars().all(|c| !c.is_lowercase()) { text.to_lowercase() } else { text.into() };
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// At most 40 letters, and only whole words.
fn short(text: &str) -> String {
    if text.chars().count() <= LONGEST {
        return text.into();
    }
    // One more: a word that ends exactly there still fits.
    let cut: String = text.chars().take(LONGEST + 1).collect();
    let part = [", ", " - ", " and "].iter().find_map(|sign| cut.rfind(sign).filter(|at| *at >= 14)).or_else(|| cut.rfind(' '));
    match part {
        Some(at) => whole(&cut[..at]),
        None => cut.chars().take(LONGEST).collect(),
    }
}

/// Without a small word at its end that waits for another one.
fn whole(text: &str) -> String {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|w| bare(w).is_empty() || SMALL.contains(&bare(w).as_str())) {
        words.pop();
    }
    words.join(" ").trim_end_matches([',', ';', ':', '-', '.', ' ', '–']).into()
}

/// In small letters, without what stands around it.
fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !in_word(c)).to_lowercase()
}

/// A source of one's own can give tags too.
fn tag_list(title: &str) -> bool {
    let parts: Vec<&str> = title.split(',').collect();
    parts.len() > 2 && parts.iter().all(|p| p.split_whitespace().count() <= 2 && !p.chars().any(|c| c.is_uppercase() || c.is_ascii_digit()))
}

/// "moon" and "full moon", "wave" and "waves".
fn alike(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.split(' ').any(|w| w == short) || (long.starts_with(&short) && long.len() - short.len() <= 2)
}

/// The first two that say something: "Sunset, mountain".
fn tags(title: &str) -> String {
    let all: Vec<&str> = title.split(',').map(str::trim).filter(|t| (2..=24).contains(&t.chars().count())).collect();
    let good = |weak: bool| all.iter().copied().filter(move |t| !EMPTY.contains(&t.to_lowercase().as_str()) && (weak || !PALE.contains(&t.to_lowercase().as_str())));
    let mut two: Vec<&str> = vec![];
    for tag in good(false).chain(good(true)) {
        match two.iter().position(|t| alike(t, tag)) {
            Some(at) if tag.contains(' ') && tag.len() > two[at].len() => two[at] = tag, // the longer one says more
            Some(_) => {}
            None if two.len() < 2 => two.push(tag),
            None => break,
        }
    }
    match two.as_slice() {
        [a, b] if a.chars().count() + b.chars().count() + 2 <= LONGEST => format!("{a}, {b}"),
        [a, ..] => a.to_string(),
        [] => String::new(),
    }
}

/// "2016", "2016,"
fn year(word: &str) -> bool {
    let word = bare(word);
    word.len() == 4 && (word.starts_with("19") || word.starts_with("20")) && word.bytes().all(|b| b.is_ascii_digit())
}

/// A number, a date or the code of a camera: "0813", "2016-04-28,", "IMG", "DSC00935".
fn code(word: &str) -> bool {
    let word = bare(word);
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    digits > 0 && (letters == 0 || digits >= 3 || ["img", "dsc", "dd", "img-", "mov"].iter().any(|c| word.starts_with(c)))
}

/// "Dülmen, Kirchspiel -- 2021 -- 8871-7", "Brown thrasher in CP (02147)", "2013-06-17 22-53-41-lightnings".
/// In a source of one's own a small number at the end stays: "Film 1" and "Film 2" can differ in nothing else.
fn file(title: &str, own: bool) -> String {
    let mut title = title.trim();
    title = title.strip_prefix("File:").unwrap_or(title);
    let small = title.to_lowercase();
    if let Some(end) = ENDINGS.iter().find(|e| small.ends_with(**e) && title.is_char_boundary(title.len() - e.len())) {
        title = &title[..title.len() - end.len()];
    }
    // "A rainy day - Flickr - Ann", "Ink&dye439 Flickr macro photo by Ann", "Pod of dolphins Video by Ann": the rest is about where it comes from.
    title = title.split(" - Flickr").next().and_then(|t| t.split(" Flickr ").next()).and_then(|t| t.split(" Video by ").next()).filter(|t| !t.trim().is_empty()).unwrap_or(title);
    if let Some(number) = title.split(" - ").next().and_then(|t| t.strip_prefix("Ink&dye")).filter(|n| !n.is_empty() && n.len() < 5 && n.chars().all(|c| c.is_ascii_digit())) {
        return format!("Ink & dye {number}"); // the series behind the topic Abstract
    }
    // "Sonoma Creek - October 2022 - Ann 04": the date and who made it.
    let date = |part: &str| {
        let words: Vec<&str> = part.split_whitespace().collect();
        words.len() < 4 && words.iter().any(|w| year(w)) && !words.iter().any(|w| w.chars().all(char::is_uppercase))
    };
    if let Some((at, _)) = title.match_indices(" - ").find(|(at, _)| date(title[at + 3..].split(" - ").next().unwrap_or_default())) {
        title = &title[..at];
    }
    let text = |s: &str| s.chars().any(char::is_alphabetic);
    title = title.split(" -- ").find(|part| text(part)).unwrap_or(title);
    let mut plain = without_brackets(title);
    if !text(&plain) {
        plain = title.replace(['(', ')', '[', ']'], " ");
    }
    // "Lac-de-Lovenex", and "2020-04-03 nuages-Belfort"
    let mut names = plain.split_whitespace().filter(|w| !code(w));
    if !plain.trim().contains(' ') || (names.next().is_some_and(|w| w.contains('-')) && names.next().is_none()) {
        plain = plain.replace('-', " ");
    }
    plain = plain.replace(" ,", ",");
    let mut words: Vec<&str> = plain.split_whitespace().collect();
    // "22-53-41-lightnings" has its number in front of the word.
    for w in &mut words {
        let rest = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-');
        if w[..w.len() - rest.len()].ends_with('-') && rest.chars().filter(|c| c.is_alphabetic()).count() > 3 && !rest.chars().any(|c| c.is_ascii_digit()) {
            *w = rest;
        }
        // "Lucim-01"
        let rest = w.trim_end_matches(|c: char| c.is_ascii_digit());
        if rest.len() < w.len() && rest.ends_with('-') && rest.chars().filter(|c| c.is_alphabetic()).count() > 2 {
            *w = rest.trim_end_matches('-');
        }
    }
    let all = words.clone();
    let quiet = |w: &str| bare(w).is_empty() && w != "-" && w != "&";
    let mut number = false;
    while let Some(last) = words.last() {
        let word = bare(last);
        if own && word.len() < 4 && word.bytes().all(|b| b.is_ascii_digit()) && !word.is_empty() {
            break;
        }
        let initials = number && word.len() <= 3 && last.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase); // "DD 06", "MMB 77"
        let month = number && MONTHS.contains(&word.as_str());
        if !(word.is_empty() || code(last) || initials || month || ENDS.contains(&word.as_str()) || EMPTY.contains(&word.as_str())) {
            break;
        }
        number |= code(last);
        words.pop();
    }
    while words.first().is_some_and(|w| bare(w).is_empty() || (code(w) && bare(w).chars().all(|c| !c.is_alphabetic()))) {
        words.remove(0);
    }
    // In the middle only what is surely not a name: "NGC 2014" and "Route 66" stay, "July 2016" goes.
    let mut at = 0;
    while at < words.len() {
        let word = bare(words[at]);
        let after_letters = at > 0 && words[at - 1].chars().all(|c| c.is_uppercase());
        let year = year(&word) && !after_letters;
        let number = code(&word) && (word.len() >= 5 || word.starts_with('0') || word.chars().any(char::is_alphabetic));
        if !(year || number || quiet(words[at]) || ["4k", "8k", "uhd"].contains(&word.as_str())) {
            at += 1;
            continue;
        }
        words.remove(at);
        if year && at > 0 && MONTHS.contains(&bare(words[at - 1]).as_str()) {
            at -= 1;
            words.remove(at);
        }
    }
    if words.is_empty() && all.iter().any(|w| !code(w) && !ENDS.contains(&bare(w).as_str())) {
        words = all; // "NGC 281" is all there is
    }
    let made = words.join(" ").replace("- - ", "- ");
    whole(&short(&whole(&made)))
}

fn without_brackets(text: &str) -> String {
    let (mut out, mut deep) = (String::new(), 0);
    for c in text.chars() {
        match c {
            '(' | '[' => deep += 1,
            ')' | ']' if deep > 0 => deep -= 1,
            _ if deep == 0 => out.push(c),
            _ => {}
        }
    }
    if deep > 0 { text.into() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(id: &str, title: &str) -> String {
        name(&Item { id: id.into(), title: title.into(), author: "Ann".into(), ext: "jpg".into(), ..Default::default() })
    }

    #[test]
    fn a_list_of_tags_becomes_two_words() {
        for (title, want) in [
            ("sunset, mountain, cloud, Tyrol, Austria, alps", "Sunset, mountain"),
            ("4k, nature, moon, full moon, night", "Full moon, night"),
            ("wave, waves, sea, ocean", "Wave, sea"),
            ("nature, landscape", "Nature, landscape"),
            ("nature, 4k video, waterfall", "Waterfall, nature"),
            ("background, wallpaper", "Video by Ann"),
            ("autumn", "Autumn"),
            ("", "Video by Ann"),
        ] {
            let item = Item { id: "pixabay-1".into(), title: title.into(), author: "Ann".into(), ext: "mp4".into(), ..Default::default() };
            assert_eq!(name(&item), want, "{title}");
        }
        assert_eq!(of("own-1", "neon, rain, street"), "Neon, rain");
        assert_eq!(of("own-1", "Rain in Paris, France"), "Rain in Paris, France");
        assert_eq!(of("own-1", "Own film number 12"), "Own film number 12", "it can be the only difference");
        assert_eq!(of("own-1", "DSC_1234.mp4"), "Picture by Ann");
    }

    #[test]
    fn a_file_name_loses_its_numbers_dates_and_codes() {
        for (title, want) in [
            ("Dülmen, Kirchspiel, Erdbeerfeld -- 2021 -- 8871-7", "Dülmen, Kirchspiel, Erdbeerfeld"),
            ("Waves of Luputhana 11", "Waves of Luputhana"),
            ("Ink&dye439 Flickr macro photo by Jane Miller", "Ink & dye 439"),
            ("Ink&dye38 - Jane Miller - Flickr", "Ink & dye 38"),
            ("Paper2 Flickr macro photo by Jane Miller", "Paper2"),
            ("A rainy day - Flickr - Al.B ^ Cy.D", "A rainy day"),
            ("Chimney Rock Trail Point Reyes December 2016 006", "Chimney Rock Trail Point Reyes"),
            ("2019 - Nationalpark Jasmund - 01", "Nationalpark Jasmund"),
            ("Nr Vorupoer 2013-12-29 1 cropped", "Nr Vorupoer"),
            ("Noctilucent-clouds-msu-6817", "Noctilucent clouds msu"),
            ("Brown thrasher in CP (02147)", "Brown thrasher in CP"),
            ("Yellow-headed caracara (Milvago chimachima) on capybara (Hydrochoeris hydrochaeris)", "Yellow-headed caracara on capybara"),
            ("Skyline de Chicago desde el centro, Illinois, Estados Unidos, 2012-10-20, DD 06", "Skyline de Chicago desde el centro"),
            ("E-burg asv2019-05 img46 view from Vysotsky", "E-burg view from Vysotsky"),
            ("2013-06-17 22-53-41-lightnings", "Lightnings"),
            ("Running Man Nebula (Sh 2-279) by Nancy Grace Roman", "Running Man Nebula by Nancy Grace Roman"),
            ("PacMan Nebula, NGC 281", "PacMan Nebula"),
            ("NGC 3372a-full", "NGC 3372a-full"),
            ("File:Night_sky_over_the_sea.JPG", "Night sky over the sea"),
            ("TAXI", "Taxi"),
            ("Cape Town (ZA), Table Mountain -- 2024 -- 2762", "Cape Town, Table Mountain"),
            ("Białystok 2023 022 Colourful Umbrellas", "Białystok Colourful Umbrellas"),
            ("Philadelphia from the Bridge July 2016 panorama 3", "Philadelphia from the Bridge panorama"),
            ("Zorza polarna, Lucim-01", "Zorza polarna, Lucim"),
            ("NGC 2014 and NGC 2020 in the sky", "NGC 2014 and NGC 2020 in the sky"),
            ("Clouds over the Alps 4K UHD", "Clouds over the Alps"),
            ("Time-lapse of clouds 4K video", "Time-lapse of clouds"),
            ("Water reflection of mountains, hut, green rice sheaves scattered in a paddy field", "Water reflection of mountains, hut"),
            ("Sunrise above the very long quiet valley of the river", "Sunrise above the very long quiet valley"),
            ("Faint aurora, a meteorite and some clouds over Tuntorp", "Faint aurora, a meteorite"),
            ("Water reflection of clouds and Luang Prabang mountains", "Water reflection of clouds"),
            ("Sonoma Creek - January 5 2023 - Anna Miller", "Sonoma Creek"),
            ("Seaside Beach - Octber 2022 - Anna Miller 04", "Seaside Beach"),
            ("Koayu river - summer day - 2024 July 28", "Koayu river - summer day"),
            ("Stars - NGC 2014 - Hubble", "Stars - NGC 2014 - Hubble"),
            ("Naturschutzgebiet Billudden lub 2025-07-14 mov02", "Naturschutzgebiet Billudden"),
            ("2020-04-03 timelapse-nuages-Belfort", "Timelapse nuages Belfort"),
            ("202 Svartifoss long exposure timelapse Video by John Miller", "Svartifoss long exposure"),
            ("BLED LAKE SLOVENIA DRONE FOOTAGE 4K", "Bled lake slovenia"),
            ("Timelapse", "Picture by Ann"),
            ("DSC_1234", "Picture by Ann"),
            ("(2) 017", "Picture by Ann"),
            ("Гора Асбестная", "Гора Асбестная"),
        ] {
            assert_eq!(of("commons-1", title), want, "{title}");
        }
    }

    #[test]
    fn a_file_of_ones_own_keeps_what_the_person_wrote() {
        assert_eq!(of("file-1", "trip_2019 (2)"), "Trip 2019 (2)");
        for own in ["0017", "20240101_120000", "NY", "\u{591C}\u{666F}", "\u{6D77}", "\u{1F30A}\u{1F30A}", "\u{0BA4}\u{0BAE}\u{0BBF}\u{0BB4}\u{0BCD}", "\u{202B}\u{062C}\u{0628}\u{0644} 4K"] {
            assert_eq!(of("file-1", own), own.replace('_', " "), "two of them would have the same name");
        }
        assert_eq!(of(DEFAULT, "x"), "Ridgeline");
    }

    /// Hindi, Tamil and Thai write some sounds as signs of their own, also at the end of a word.
    #[test]
    fn words_of_every_script_stay_whole() {
        for word in ["\u{0BA4}\u{0BAE}\u{0BBF}\u{0BB4}\u{0BCD}", "\u{092C}\u{0930}\u{094D}\u{092B}", "\u{0E41}\u{0E21}\u{0E48}\u{0E19}\u{0E49}\u{0E33}"] {
            assert_eq!(of("commons-1", word), word);
            assert_eq!(crate::search::clean(&format!("{word}!")), word);
        }
    }

    #[test]
    fn no_name_is_too_long_or_empty_whatever_comes() {
        for title in ["", " ", "-", "((((", ")", "ÄÖÜ".repeat(40).as_str(), &"word ".repeat(60), "a, b, c", "\u{1F600}\u{1F600}", "İİİİ.JPG", ", , ,", "() [] ()", "&", "-- --"] {
            for id in ["commons-1", "pixabay-1", "own-1", "file-1"] {
                let made = of(id, title);
                assert!((1..=LONGEST).contains(&made.chars().count()), "{id} {title:?} became {made:?}");
            }
        }
    }

    /// Prints the names for a list of real titles, to read them: DRIFT_TITLES=file cargo test names -- --ignored --nocapture
    #[test]
    #[ignore]
    fn show_names() {
        let titles = std::fs::read_to_string(std::env::var("DRIFT_TITLES").unwrap()).unwrap();
        for title in titles.lines() {
            println!("{:42} | {title}", of("commons-1", title));
        }
    }
}
