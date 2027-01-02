//! Reads calendar files (iCal), only as much of them as the next meetings need.
//! Strangers write into them: whoever sends an invitation. So nothing in here trusts a length, a number or a link.
use crate::now::Meeting;
use std::{
    collections::{HashMap, HashSet},
    mem::take,
    time::{Duration, Instant},
};

const DAY: i64 = 86_400;
/// More than a person can read in the title.
const TITLE: usize = 200;
/// A real time zone has far fewer changes of its rules.
const SEASONS: usize = 200;
/// Longer than any honest calendar needs. What comes after it is left out.
const PATIENCE: Duration = Duration::from_secs(2);

/// Meeting services, and what the way to a meeting has in it. Only such links are ever opened.
const SERVICES: [(&str, &[&str]); 9] = [
    ("meet.google.com", &["/lookup/"]), // and the codes, see link()
    ("zoom.us", &["/j/", "/my/", "/w/"]),
    ("zoomgov.com", &["/j/", "/my/", "/w/"]),
    ("teams.microsoft.com", &["/meetup-join/", "/meet/"]),
    ("teams.live.com", &["/meet/"]),
    ("webex.com", &["/j.php", "/meet/", "/join/", "/joinservice/"]),
    ("gotomeeting.com", &["/join/"]),
    ("meet.goto.com", &["/"]),
    ("meet.jit.si", &["/"]),
];

/// The first link in a text that leads to a meeting of a known service.
pub fn link(text: &str) -> Option<String> {
    text.match_indices("https://").find_map(|(at, _)| {
        let end = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`');
        let link = text[at..].split(end).next()?.trim_end_matches(['.', ',', ';', ')', ']']);
        let rest = &link["https://".len().min(link.len())..];
        let (host, way) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        // Without this "https://evil.example\.zoom.us/j/" would lead a browser somewhere else than us.
        let plain = host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        let host = host.to_ascii_lowercase();
        let path = way.split(['?', '#']).next()?;
        // Another page of Google Meet sends the browser on to any address, so there it has to be a code like abc-defg-hij.
        let code = host == "meet.google.com" && path.trim_matches('/').split('-').map(str::len).eq([3, 4, 3]);
        let known = SERVICES.iter().any(|(service, ways)| {
            host.strip_suffix(service).is_some_and(|before| before.is_empty() || before.ends_with('.')) && ways.iter().any(|w| path.contains(w))
        });
        // A link to a meeting has no other address in it.
        let onward = ["://", "%3a%2f", "%3a//"].iter().any(|a| rest.to_ascii_lowercase().contains(a));
        (plain && (known || code) && !onward && link.is_ascii() && link.len() < 2000).then(|| link.replace("&amp;", "&"))
    })
}

/// Days since 1970 of a date. The month may be above 12, that is one of the next years.
pub(crate) fn day_of(year: i64, month: i64, day: i64) -> i64 {
    // Counted from March on, so that the day of a leap year is the last one.
    let (y, m) = (year + (month - 3).div_euclid(12), (month - 3).rem_euclid(12));
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 719_469
}

/// Year, month and day of a day since 1970.
fn date_of(day: i64) -> [i64; 3] {
    let mut year = 1970 + if day < 0 { day.div_euclid(365) } else { day / 366 }; // never too late
    while day_of(year + 1, 1, 1) <= day {
        year += 1;
    }
    let month = (1..=12).rev().find(|m| day_of(year, *m, 1) <= day).unwrap_or(1);
    [year, month, day - day_of(year, month, 1) + 1]
}

/// 0 is Monday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// The n-th of them, or the n-th from the end when it is negative.
fn nth(all: &[i64], n: i64) -> Option<i64> {
    let i = if n < 0 { all.len() as i64 + n } else { n - 1 };
    all.get(usize::try_from(i).ok()?).copied()
}

/// What a clock on the wall shows, as seconds since 1970, and in which time zone it hangs.
#[derive(Clone, Default)]
struct Clock {
    at: i64,
    /// "Z" is the time of the world, and empty the time of this computer.
    zone: String,
    /// Only a date.
    whole: bool,
}

impl Clock {
    fn read(value: &str, about: &str) -> Option<Clock> {
        let value = value.trim();
        let n = |from: usize, to: usize| value.get(from..to).filter(|t| t.bytes().all(|b| b.is_ascii_digit()))?.parse::<i64>().ok();
        let day = day_of(n(0, 4)?, n(4, 6)?, n(6, 8)?) * DAY;
        if !value[8..].starts_with('T') {
            return Some(Clock { at: day, zone: String::new(), whole: true });
        }
        let named = about.split(';').find_map(|p| p.strip_prefix("TZID=")).unwrap_or_default().trim_matches('"');
        let zone = if value.ends_with('Z') { "Z" } else { named };
        Some(Clock { at: day + n(9, 11)? * 3600 + n(11, 13)? * 60 + n(13, 15).unwrap_or(0), zone: zone.into(), whole: false })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Every {
    Day,
    Week,
    Month,
    Year,
}

struct Rule {
    every: Every,
    interval: i64,
    count: Option<u64>,
    until: Option<Clock>,
    /// Weekdays, each with its number in the month: the second Tuesday. 0 is every one.
    weekdays: Vec<(i64, i64)>,
    dates: Vec<i64>,
    months: Vec<i64>,
    /// Which of the days that are left count: Outlook writes "the second of all Tuesdays".
    places: Vec<i64>,
    /// The first day of the week.
    first: i64,
}

impl Rule {
    /// None for a rule that is not needed for meetings, like one for every hour.
    fn read(value: &str) -> Option<Rule> {
        let weekday = |name: &str| ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|d| *d == name).map(|i| i as i64);
        let part = |name: &str| value.split(';').find_map(|p| p.trim().strip_prefix(name)?.strip_prefix('='));
        let numbers = |name: &str| part(name).into_iter().flat_map(|v| v.split(',')).filter_map(|n| n.parse().ok()).filter(|n| (-1000..1000).contains(n)).collect::<Vec<i64>>();
        Some(Rule {
            every: match part("FREQ")? {
                "DAILY" => Every::Day,
                "WEEKLY" => Every::Week,
                "MONTHLY" => Every::Month,
                "YEARLY" => Every::Year,
                _ => return None,
            },
            interval: numbers("INTERVAL").first().map_or(1, |n| (*n).max(1)),
            count: part("COUNT").and_then(|n| n.parse().ok()),
            until: part("UNTIL").and_then(|v| Clock::read(v, "")),
            weekdays: part("BYDAY").into_iter().flat_map(|v| v.split(',')).filter_map(|d| {
                let (n, name) = d.split_at_checked(d.len().checked_sub(2)?)?;
                Some((if n.is_empty() { 0 } else { n.parse().ok()? }, weekday(name)?))
            }).collect(),
            dates: numbers("BYMONTHDAY"),
            months: numbers("BYMONTH"),
            places: numbers("BYSETPOS"),
            first: part("WKST").and_then(weekday).unwrap_or(0),
        })
    }

    /// Its days in one month. `date` is the one of the first time.
    fn month(&self, year: i64, month: i64, date: i64) -> Vec<i64> {
        let (first, next) = (day_of(year, month, 1), day_of(year, month + 1, 1));
        if self.weekdays.is_empty() {
            let dates = if self.dates.is_empty() { &[date][..] } else { &self.dates };
            return dates.iter().map(|d| if *d < 0 { next.saturating_add(*d) } else { first.saturating_add(d - 1) }).filter(|d| (first..next).contains(d)).collect();
        }
        self.weekdays.iter().flat_map(|(n, day)| {
            let all: Vec<i64> = (first..next).filter(|d| weekday(*d) == *day).collect();
            if *n == 0 { all } else { nth(&all, *n).into_iter().collect() }
        }).collect()
    }

    /// The days on which it falls, from one day until another one. `start` is the first time.
    fn days(&self, start: i64, from: i64, to: i64) -> Vec<i64> {
        let ([year, month, date], week) = (date_of(start), start - (weekday(start) - self.first).rem_euclid(7));
        let long = match self.every { Every::Day => 1, Every::Week => 7, Every::Month => 31, Every::Year => 366 };
        // With a number of times all of them have to be counted. Otherwise the long past is left out.
        let mut n = if self.count.is_some() { 0 } else { ((from - start) / (long * self.interval) - 1).max(0) };
        let (mut all, mut count) = (vec![], 0);
        loop {
            let step = n * self.interval;
            let (first, mut days) = match self.every {
                Every::Day => (start + step, vec![start + step]),
                Every::Week => {
                    let on = if self.weekdays.is_empty() { vec![(0, weekday(start))] } else { self.weekdays.clone() };
                    (week + 7 * step, on.iter().map(|(_, day)| week + 7 * step + (day - self.first).rem_euclid(7)).collect())
                }
                Every::Month => (day_of(year, month + step, 1), self.month(year, month + step, date)),
                Every::Year => {
                    let months = if self.months.is_empty() { &[month][..] } else { &self.months };
                    (day_of(year + step, 1, 1), months.iter().filter(|m| (1..=12).contains(*m)).flat_map(|m| self.month(year + step, *m, date)).collect())
                }
            };
            if first > to {
                return all;
            }
            if self.every == Every::Day && !self.weekdays.is_empty() {
                days.retain(|d| self.weekdays.iter().any(|(_, day)| *day == weekday(*d)));
            }
            if self.every != Every::Year && !self.months.is_empty() {
                days.retain(|d| self.months.contains(&date_of(*d)[1]));
            }
            days.sort_unstable();
            if !self.places.is_empty() {
                days = self.places.iter().filter_map(|p| nth(&days, *p)).collect();
                days.sort_unstable();
            }
            for day in days.into_iter().filter(|day| *day >= start) {
                count += 1;
                if self.count.is_some_and(|c| count > c) {
                    return all;
                }
                if (from..=to).contains(&day) {
                    all.push(day);
                }
            }
            n += 1;
        }
    }
}

/// Summer or winter time in one zone: when it begins, and how many seconds it is ahead of the time of the world.
#[derive(Default)]
struct Season {
    starts: Vec<i64>,
    rule: Option<Rule>,
    ahead: i64,
}

impl Season {
    fn read(&mut self, name: &str, value: &str) {
        match name {
            "DTSTART" | "RDATE" => self.starts.extend(value.split(',').filter_map(|v| Clock::read(v, "")).map(|c| c.at)),
            // How often is not counted here, so that nobody can make us count for ever.
            "RRULE" => self.rule = Rule::read(value).map(|r| Rule { count: None, ..r }),
            "TZOFFSETTO" => {
                let n = |from: usize, to: usize| value.trim().get(from..to)?.parse::<i64>().ok();
                let ahead = n(1, 3).unwrap_or(0) * 3600 + n(3, 5).unwrap_or(0) * 60;
                self.ahead = if value.trim().starts_with('-') { -ahead } else { ahead };
            }
            _ => {}
        }
    }

    /// When it began for the last time before `at`.
    fn began(&self, at: i64) -> Option<i64> {
        let by_rule = self.rule.as_ref().and_then(|rule| {
            let first = *self.starts.first()?;
            let days = rule.days(first.div_euclid(DAY), at.div_euclid(DAY) - 400, at.div_euclid(DAY));
            days.into_iter().map(|d| d * DAY + first.rem_euclid(DAY)).filter(|t| *t <= at && rule.until.as_ref().is_none_or(|u| *t <= u.at + DAY)).last()
        });
        self.starts.iter().copied().filter(|t| *t <= at).max().max(by_rule)
    }
}

#[derive(Default)]
struct Event {
    id: String,
    title: String,
    start: Option<Clock>,
    end: Option<Clock>,
    rule: Option<Rule>,
    except: Vec<Clock>,
    /// It takes the place of that one in a row of meetings.
    instead: Option<Clock>,
    cancelled: bool,
    /// The link that says of itself that it is one, the one from the place, and the one from the text.
    join: [Option<String>; 3],
}

impl Event {
    fn read(&mut self, name: &str, about: &str, value: &str) {
        match name {
            "UID" => self.id = value.into(),
            "SUMMARY" => self.title = plain(value).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE).collect(),
            "DTSTART" => self.start = Clock::read(value, about),
            "DTEND" => self.end = Clock::read(value, about),
            "RRULE" => self.rule = Rule::read(value),
            "EXDATE" => self.except.extend(value.split(',').filter_map(|v| Clock::read(v, about))),
            "RECURRENCE-ID" => self.instead = Clock::read(value, about),
            "STATUS" => self.cancelled = value.trim().eq_ignore_ascii_case("CANCELLED"),
            "X-GOOGLE-CONFERENCE" | "X-MICROSOFT-SKYPETEAMSMEETINGURL" => self.join[0] = link(&plain(value)),
            "LOCATION" => self.join[1] = link(&plain(value)),
            "DESCRIPTION" => self.join[2] = link(&plain(value)),
            _ => {}
        }
    }
}

/// A text as it was before it went into the file.
fn plain(value: &str) -> String {
    let (mut text, mut letters) = (String::with_capacity(value.len()), value.chars());
    while let Some(c) = letters.next() {
        text.extend(match c {
            '\\' => letters.next().map(|c| if c == 'n' || c == 'N' { '\n' } else { c }),
            c => Some(c),
        });
    }
    text
}

/// The lines, put together again. Long ones go on in the next line after a space, also in the middle of a letter.
fn lines(body: &[u8]) -> impl Iterator<Item = String> + '_ {
    let mut rest = body.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l)).peekable();
    std::iter::from_fn(move || {
        let mut line = rest.next()?.to_vec();
        while let Some(more) = rest.next_if(|l| matches!(l.first(), Some(b' ' | b'\t'))) {
            line.extend(&more[1..]);
        }
        Some(String::from_utf8_lossy(&line).into_owned())
    })
}

/// The name of a line, what is said about it, and its value.
fn split(line: &str) -> Option<(String, &str, &str)> {
    let mut quoted = false;
    let colon = line.bytes().position(|b| {
        quoted ^= b == b'"';
        b == b':' && !quoted
    })?;
    let (name, about) = line[..colon].split_once(';').unwrap_or((&line[..colon], ""));
    Some((name.to_ascii_uppercase(), about, &line[colon + 1..]))
}

/// The meetings that start in this time (ms since 1970), the next one first. Whole days are none.
/// `here` turns a time of this computer into the time of the world, in seconds.
pub fn meetings(body: &[u8], from: u64, to: u64, here: &dyn Fn(i64) -> i64) -> Vec<Meeting> {
    let (began, from, to) = (Instant::now(), (from / 1000) as i64, (to / 1000) as i64);
    // No zone is further away than a day.
    let near = |c: &Clock| c.at > from - 2 * DAY && c.at < to + 2 * DAY;
    let (mut zones, mut events): (HashMap<String, Vec<Season>>, Vec<Event>) = Default::default();
    let (mut inside, mut name_of_zone, mut seasons, mut season, mut event) = (vec![], String::new(), vec![], Season::default(), Event::default());
    for line in lines(body) {
        let Some((name, about, value)) = split(&line) else { continue };
        match (name.as_str(), inside.last().map(String::as_str)) {
            ("BEGIN", _) => inside.push(value.trim().to_ascii_uppercase()),
            ("END", part) => {
                match part {
                    Some("STANDARD" | "DAYLIGHT") if seasons.len() < SEASONS => seasons.push(take(&mut season)),
                    Some("VTIMEZONE") => _ = zones.insert(take(&mut name_of_zone), take(&mut seasons)),
                    Some("VEVENT") => {
                        // Most of a calendar is the past.
                        let e = take(&mut event);
                        if e.rule.is_some() || e.start.iter().chain(&e.instead).any(near) {
                            events.push(e);
                        }
                    }
                    _ => {}
                }
                inside.pop();
            }
            ("TZID", Some("VTIMEZONE")) => name_of_zone = value.into(),
            (name, Some("STANDARD" | "DAYLIGHT")) => season.read(name, value),
            (name, Some("VEVENT")) => event.read(name, about, value),
            _ => {}
        }
    }
    let world = |c: &Clock| match zones.get(&c.zone) {
        _ if c.zone == "Z" => c.at,
        Some(seasons) if !seasons.is_empty() => {
            let now = seasons.iter().filter_map(|s| Some((s.began(c.at)?, s.ahead))).max();
            c.at - now.map_or(seasons[0].ahead, |(_, ahead)| ahead)
        }
        // shortcut: a zone that the file does not explain is taken for the one of this computer. Google, Outlook and Apple explain all of them.
        _ => here(c.at),
    };
    let moved: HashSet<(&str, i64)> = events.iter().filter_map(|e| Some((e.id.as_str(), world(e.instead.as_ref()?)))).collect();
    let mut all = vec![];
    for e in &events {
        let Some(start) = e.start.as_ref().filter(|s| !s.whole && !e.cancelled) else { continue };
        if began.elapsed() > PATIENCE {
            break;
        }
        let zoned = |at: i64| world(&Clock { at, zone: start.zone.clone(), whole: false });
        let long = e.end.as_ref().map_or(0, |end| world(end) - zoned(start.at)).clamp(0, 30 * DAY);
        let rule = e.rule.as_ref().filter(|_| e.instead.is_none());
        let times = match rule {
            Some(rule) => rule.days(start.at.div_euclid(DAY), from.div_euclid(DAY) - 2, to.div_euclid(DAY) + 2).into_iter().map(|d| d * DAY + start.at.rem_euclid(DAY)).collect(),
            None => vec![start.at],
        };
        let until = rule.and_then(|r| r.until.as_ref()).map(|u| if u.whole { zoned(u.at + DAY - 1) } else if u.zone == "Z" { u.at } else { zoned(u.at) });
        let except: Vec<(i64, bool)> = e.except.iter().map(|c| if c.whole { (c.at, true) } else { (world(c), false) }).collect();
        for clock in times {
            let at = zoned(clock);
            let gone = except.contains(&(at, false)) || except.contains(&(clock - clock.rem_euclid(DAY), true)) || until.is_some_and(|u| at > u);
            if !gone && at >= from && at < to && (rule.is_none() || !moved.contains(&(e.id.as_str(), at))) {
                let title = if e.title.is_empty() { "Meeting".into() } else { e.title.clone() };
                all.push(Meeting { title, start: at as u64 * 1000, end: (at + long) as u64 * 1000, join: e.join.iter().flatten().next().cloned() });
            }
        }
    }
    all.sort_by_key(|m| m.start);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Berlin as Google and Apple write it, New York as Outlook does, and Delhi without a summer time.
    const ZONES: &str = "BEGIN:VTIMEZONE
TZID:Europe/Berlin
BEGIN:DAYLIGHT
TZOFFSETFROM:+0100
TZOFFSETTO:+0200
DTSTART:19810329T020000
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU
END:DAYLIGHT
BEGIN:STANDARD
TZOFFSETFROM:+0200
TZOFFSETTO:+0100
DTSTART:19961027T030000
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU
END:STANDARD
END:VTIMEZONE
BEGIN:VTIMEZONE
TZID:Eastern Standard Time
BEGIN:STANDARD
DTSTART:16010101T020000
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010101T020000
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VTIMEZONE
TZID:Asia/Kolkata
BEGIN:STANDARD
TZOFFSETFROM:+0530
TZOFFSETTO:+0530
DTSTART:19700101T000000
END:STANDARD
END:VTIMEZONE
";

    /// ms since 1970 of a time of the world, written as 2026-12-27 09:30.
    fn at(text: &str) -> u64 {
        Clock::read(&format!("{}Z", text.replace(['-', ':'], "").replace(' ', "T")), "").unwrap().at as u64 * 1000
    }

    /// The meetings between two times, each as its start and its title. This computer is two hours ahead of the world.
    fn all(events: &str, from: &str, to: &str) -> Vec<String> {
        let file = format!("BEGIN:VCALENDAR\nVERSION:2.0\n{ZONES}{events}END:VCALENDAR\n").replace('\n', "\r\n");
        let show = |m: Meeting| {
            let t = (m.start / 1000) as i64;
            let [y, mo, d] = date_of(t.div_euclid(DAY));
            format!("{y}-{mo:02}-{d:02} {:02}:{:02} {}", t % DAY / 3600, t % 3600 / 60, m.title)
        };
        meetings(file.as_bytes(), at(from), at(to), &|t| t - 7200).into_iter().map(show).collect()
    }

    /// One meeting that comes again and again.
    fn row(start: &str, rest: &str, from: &str, to: &str) -> Vec<String> {
        let event = format!("BEGIN:VEVENT\nUID:1\nSUMMARY:A\nDTSTART{start}\n{rest}\nEND:VEVENT\n");
        all(&event, from, to).into_iter().map(|m| m.trim_end_matches(" A").to_owned()).collect()
    }

    #[test]
    fn a_day_and_its_date_belong_together() {
        assert_eq!((day_of(1970, 1, 1), day_of(2000, 3, 1), day_of(2026, 14, 1)), (0, 11_017, day_of(2027, 2, 1)));
        assert_eq!((weekday(0), weekday(day_of(2026, 12, 27))), (3, 6), "a Thursday and a Sunday");
        for day in (-1_000_000..3_000_000).step_by(173) {
            let [y, m, d] = date_of(day);
            assert!(day_of(y, m, d) == day && (1..=12).contains(&m) && (1..=31).contains(&d), "{day}");
        }
    }

    #[test]
    fn the_clock_of_another_zone_is_right_in_summer_and_in_winter() {
        let one = |start: &str| row(start, "", "2026-01-01 00:00", "2027-01-01 00:00").join("");
        assert_eq!(one(":20260706T093000Z"), "2026-07-06 09:30");
        assert_eq!(one(";TZID=Europe/Berlin:20260706T093000"), "2026-07-06 07:30");
        assert_eq!(one(";TZID=Europe/Berlin:20261206T093000"), "2026-12-06 08:30");
        assert_eq!(one(";TZID=Europe/Berlin:20261025T015900"), "2026-10-24 23:59", "an hour before the clock goes back");
        assert_eq!(one(";TZID=Europe/Berlin:20260329T030000"), "2026-03-29 01:00", "the first minute of the summer time");
        assert_eq!(one(";TZID=\"Eastern Standard Time\":20260706T093000"), "2026-07-06 13:30");
        assert_eq!(one(";TZID=Eastern Standard Time:20261206T093000"), "2026-12-06 14:30");
        assert_eq!(one(";TZID=Asia/Kolkata:20261206T093000"), "2026-12-06 04:00");
        assert_eq!(one(":20260706T093000"), "2026-07-06 07:30", "without a zone it is the time of this computer");
        assert_eq!(one(";TZID=Mars/Olympus:20260706T093000"), "2026-07-06 07:30", "and also with one that nobody explains");
        assert_eq!(one(";VALUE=DATE:20260706"), "", "a whole day is no meeting");
    }

    #[test]
    fn meetings_come_again_as_their_rule_says() {
        let days = |rule: &str, start: &str| row(&format!(":{start}T080000Z"), &format!("RRULE:{rule}"), "2026-12-01 00:00", "2027-01-31 00:00").iter().map(|t| t[5..10].to_owned()).collect::<Vec<_>>().join(" ");
        assert_eq!(days("FREQ=DAILY;INTERVAL=20", "20261130"), "12-20 01-09 01-29");
        assert_eq!(days("FREQ=DAILY;COUNT=3", "20261130"), "12-01 12-02", "the first one was before");
        assert_eq!(days("FREQ=DAILY;BYDAY=SA,SU;UNTIL=20261213T080000Z", "20261201"), "12-05 12-06 12-12 12-13");
        assert_eq!(days("FREQ=WEEKLY;UNTIL=20261222", "20191203"), "12-01 12-08 12-15 12-22", "a day as the end belongs to it");
        assert_eq!(days("FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH;INTERVAL=2", "20261201"), "12-01 12-03 12-15 12-17 12-29 12-31 01-12 01-14 01-26 01-28");
        assert_eq!(days("FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO", "20261130"), "12-06 12-14 12-20 12-28 01-03 01-11 01-17 01-25", "its week begins on Monday");
        assert_eq!(days("FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO;WKST=SU", "20261130"), "12-13 12-14 12-27 12-28 01-10 01-11 01-24 01-25", "its week begins on Sunday");
        assert_eq!(days("FREQ=MONTHLY", "20260131"), "12-31", "only months that have this day, and the 31st of January at 8 is too late");
        assert_eq!(days("FREQ=MONTHLY;BYMONTHDAY=15,-1", "20200115"), "12-15 12-31 01-15");
        assert_eq!(days("FREQ=MONTHLY;BYDAY=2TU", "20250114"), "12-08 01-12");
        assert_eq!(days("FREQ=MONTHLY;BYDAY=-1FR", "20250131"), "12-25 01-29");
        assert_eq!(days("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "20250131"), "12-31 01-29", "the last working day");
        assert_eq!(days("FREQ=MONTHLY;INTERVAL=3;COUNT=8", "20250305"), "12-05", "the eighth time");
        assert_eq!(days("FREQ=MONTHLY;INTERVAL=3;COUNT=7", "20250305"), "");
        assert_eq!(days("FREQ=YEARLY;BYMONTH=12;BYDAY=1MO", "20201207"), "12-07");
        assert_eq!(days("FREQ=YEARLY", "20200229"), "", "no such day in 2027");
        assert_eq!(days("FREQ=HOURLY", "20261202"), "12-02", "a rule we do not know: only the first time");
    }

    #[test]
    fn a_meeting_at_nine_stays_at_nine_when_the_clocks_change() {
        let times = row(";TZID=Europe/Berlin:20260907T090000", "RRULE:FREQ=WEEKLY;BYDAY=MO", "2026-10-18 00:00", "2026-11-03 00:00");
        assert_eq!(times, ["2026-10-19 07:00", "2026-10-26 08:00", "2026-11-02 08:00"]);
    }

    #[test]
    fn some_of_a_row_are_left_out_moved_or_cancelled() {
        let events = "BEGIN:VEVENT
UID:row
SUMMARY:Standup
DTSTART;TZID=Europe/Berlin:20261201T090000
RRULE:FREQ=DAILY
EXDATE;TZID=Europe/Berlin:20261202T090000,20261203T090000
EXDATE;VALUE=DATE:20261204
END:VEVENT
BEGIN:VEVENT
UID:row
RECURRENCE-ID;TZID=Europe/Berlin:20261205T090000
SUMMARY:Standup later
DTSTART;TZID=Europe/Berlin:20261205T110000
END:VEVENT
BEGIN:VEVENT
UID:row
RECURRENCE-ID:20261206T080000Z
STATUS:CANCELLED
DTSTART:20261206T080000Z
END:VEVENT
BEGIN:VEVENT
UID:other
SUMMARY:Never
STATUS:CANCELLED
DTSTART:20261207T080000Z
END:VEVENT
";
        let found = all(events, "2026-12-01 00:00", "2026-12-08 00:00");
        assert_eq!(found, ["2026-12-01 08:00 Standup", "2026-12-05 10:00 Standup later", "2026-12-07 08:00 Standup"]);
    }

    #[test]
    fn long_lines_and_signs_come_back_as_they_were() {
        let file = b"BEGIN:VEVENT\r\nSUMMARY:Caf\xc3\r\n \xa9 with M\r\n\tina\\, 2\\;3\\nand more\r\nDTSTART:20261201T080000Z\r\nDTEND:20261201T083000Z\r\nBEGIN:VALARM\r\nSUMMARY:Alarm\r\nDESCRIPTION:https://zoom.us/j/1\r\nEND:VALARM\r\nEND:VEVENT\r\n";
        let found = meetings(file, at("2026-12-01 00:00"), at("2026-12-02 00:00"), &|t| t);
        assert_eq!(found, [Meeting { title: "Caf\u{e9} with Mina, 2;3 and more".into(), start: at("2026-12-01 08:00"), end: at("2026-12-01 08:30"), join: None }], "and an alarm is no part of it");
    }

    #[test]
    fn only_links_of_known_meeting_services_can_be_joined() {
        let good = [
            ("Join: https://meet.google.com/abc-defg-hij.", "https://meet.google.com/abc-defg-hij"),
            ("<a href=\"https://us02web.zoom.us/j/123?pwd=a.b&amp;x=1\">Join</a>", "https://us02web.zoom.us/j/123?pwd=a.b&x=1"),
            ("https://zoom.us/u/numbers\nhttps://ZOOM.us/j/5", "https://ZOOM.us/j/5"),
            ("Help: https://example.org (https://teams.microsoft.com/l/meetup-join/19%3a/0?context=%7b%7d)", "https://teams.microsoft.com/l/meetup-join/19%3a/0?context=%7b%7d"),
            ("https://firm.webex.com/firm/j.php?MTID=m1", "https://firm.webex.com/firm/j.php?MTID=m1"),
            ("https://meet.google.com/lookup/a1b2?authuser=0", "https://meet.google.com/lookup/a1b2?authuser=0"),
        ];
        for (text, right) in good {
            assert_eq!(link(text).as_deref(), Some(right));
        }
        let bad = [
            "http://zoom.us/j/1", "https://meet.google.com.evil.example/abc", "https://evilzoom.us/j/1", "https://zoom.us@evil.example/j/1", "https://evil.example\\.zoom.us/j/1",
            "https://evil.example/?a=.zoom.us/j/1", "https://zoom.us:99/j/1", "https://teams.microsoft.com/meetingOptions/?id=1", "https://", "https:///j/1", "file://zoom.us/j/1", "https://zo\u{43e}m.us/j/1",
            // These services send the browser on to a page that anybody chose.
            "https://meet.google.com/linkredirect?dest=https://evil.example/", "https://meet.google.com/linkredirect?dest=evil.example/abc-defg-hij", "https://zoom.us/signin?next=/j/1",
            "https://meet.jit.si/go?to=https%3A%2F%2Fevil.example",
        ];
        for text in bad {
            assert_eq!(link(text), None, "{text}");
        }
        assert_eq!(link(&format!("https://zoom.us/j/{}", "1".repeat(3000))), None);
        let one = |lines: &str| meetings(format!("BEGIN:VEVENT\nDTSTART:20261201T080000Z\n{lines}\nEND:VEVENT").as_bytes(), at("2026-12-01 00:00"), at("2026-12-02 00:00"), &|t| t).remove(0).join;
        assert_eq!(one("DESCRIPTION:https://zoom.us/j/3\nLOCATION:https://zoom.us/j/2\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij"), Some("https://meet.google.com/abc-defg-hij".into()));
        assert_eq!(one("DESCRIPTION:https://zoom.us/j/3\nLOCATION:Room 2"), Some("https://zoom.us/j/3".into()));
    }

    #[test]
    fn a_broken_or_bad_file_does_no_harm() {
        let bad = format!("{ZONES}BEGIN:VEVENT\nUID:1\nSUMMARY:{}\nDTSTART;TZID=Europe/Berlin:20261201T090000\nRRULE:FREQ=MONTHLY;INTERVAL=0;COUNT=99999999999;BYDAY=-9223372036854775808MO,\u{e9}O,1TU;BYMONTHDAY=9223372036854775807;BYSETPOS=0,-1,400\nEXDATE:,,x\nDTEND:00000000T000000Z\nEND:VEVENT\nEND:END\n", "x".repeat(300));
        let (from, to) = (at("2026-12-01 00:00"), at("2026-12-02 00:00"));
        let found = meetings(bad.as_bytes(), from, to, &|t| t);
        assert!(found.len() == 1 && found[0].title.len() == TITLE && found[0].end == found[0].start, "{found:?}");
        for cut in 0..bad.len() {
            // It may find anything, but it comes back.
            meetings(&bad.as_bytes()[cut..], from, to, &|t| t);
            meetings(&bad.as_bytes()[..cut], from, to, &|t| t);
        }
        // Many rules that all have to be counted from the year 0 on.
        let many = "BEGIN:VEVENT\nDTSTART:00000101T000000Z\nRRULE:FREQ=DAILY;COUNT=9999999999\nEND:VEVENT\n".repeat(20_000);
        let began = Instant::now();
        meetings(many.as_bytes(), from, to, &|t| t);
        assert!(began.elapsed() < 3 * PATIENCE, "{:?}", began.elapsed());
    }
}
