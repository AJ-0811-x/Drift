//! Which window? A panel above an icon with a live picture of each window of this app. Windows draws the pictures itself, right on the
//! screen (DwmRegisterThumbnail): nothing here ever reads, keeps or sends what is in them.
//!
//! Three windows lie on each other, because Windows draws its pictures in front of everything else in their window: the panel with the
//! names, the pictures, and above them the round corners and the cross.
use super::{sheet::Stage, *};
use crate::look::{Spring, FADES};
use windows_sys::Win32::{
    Foundation::SIZE,
    Graphics::Dwm::*,
    UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
};

/// The way out takes as long as its spring.
const BACK: Duration = Duration::from_millis((look::GOES[0] * 1000.0) as u64);
/// So long the mouse rests on a picture before the real window shows in its place.
const WAITS: Duration = Duration::from_millis(250);
const PEEKS: Duration = Duration::from_millis(150);
/// Room for the shadow.
const AROUND: f32 = 30.0;
/// Glass that grows out of something has done most of its way then, and the pictures come.
const SPREADS: Duration = Duration::from_millis(180);

/// What is useful of a title: no name of the app at its end, the place first, and never a mail address.
pub(super) fn shorten(title: &str, app: &str) -> String {
    let cut = |c: char| c.is_whitespace() || "<>()[],;\"'".contains(c);
    let no_mail = |part: &str| -> String {
        let one = |piece: &str| {
            let word = piece.trim_end_matches(cut);
            let mail = word.split_once('@').is_some_and(|(who, place)| !who.is_empty() && place.trim_matches('.').contains('.'));
            format!("{}{}", if mail { "…" } else { word }, &piece[word.len()..])
        };
        part.split_inclusive(cut).map(one).collect()
    };
    // Edge writes an unseen sign into its own name, and how many tabs there are.
    let title = title.replace('\u{200b}', "");
    let more = title.match_indices(" and ").map(|m| m.0).find(|&at| {
        let rest = title[at + 5..].trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < title.len() - at - 5 && rest.starts_with(" more page")
    });
    let title = more.map_or(title.clone(), |at| {
        let end = at + title[at..].find(" more page").unwrap_or(0) + 10;
        format!("{}{}", &title[..at], title[end..].trim_start_matches('s'))
    });
    let (mut parts, mut part): (Vec<String>, Vec<&str>) = (vec![], vec![]);
    for word in title.split_whitespace() {
        if matches!(word, "-" | "–" | "—" | "|" | "·" | "•") {
            parts.push(part.join(" "));
            part.clear();
        } else {
            part.push(word);
        }
    }
    parts.push(part.join(" "));
    parts.retain(|p| !p.is_empty());
    if parts.len() > 1 && parts.last().is_some_and(|last| last.to_lowercase() == app.to_lowercase()) {
        parts.pop();
    }
    let mut parts: Vec<String> = parts.iter().map(|p| no_mail(p)).collect();
    parts.retain(|p| !p.chars().all(|c| c == '…' || cut(c)));
    match parts.as_slice() {
        [] => app.into(),
        [first @ .., place] if !first.is_empty() && place.chars().count() <= 20 => format!("{place}: {}", first.join(" - ")),
        all => all.join(" - "),
    }
}

/// Where cards of these sizes stand, in rows that are at most so wide, each row in the middle. And how big that is together.
fn rows(cards: &[[i32; 2]], most: i32, gap: i32) -> (Vec<[i32; 4]>, [i32; 2]) {
    let mut rows: Vec<(usize, i32, i32)> = vec![]; // how many, how wide, how high
    for &[w, h] in cards {
        match rows.last_mut() {
            Some((many, wide, high)) if *wide + gap + w <= most => (*many, *wide, *high) = (*many + 1, *wide + gap + w, h.max(*high)),
            _ => rows.push((1, w, h)),
        }
    }
    let wide = rows.iter().map(|r| r.1).max().unwrap_or(0);
    let (mut places, mut y, mut left) = (vec![], 0, cards.iter());
    for (many, w, high) in rows {
        let mut x = (wide - w) / 2;
        for card in left.by_ref().take(many) {
            places.push([x, y, card[0], high]);
            x += card[0] + gap;
        }
        y += high + gap;
    }
    (places, [wide, (y - gap).max(0)])
}

/// The biggest piece of a window, from its upper left corner, that has the form of the place for it.
fn crop([w, h]: [i32; 2], [wide, high]: [i32; 2]) -> [i32; 2] {
    let part = wide as f32 / high.max(1) as f32;
    [((h as f32 * part).round() as i32).clamp(1, w.max(1)), ((w as f32 / part).round() as i32).clamp(1, h.max(1))]
}

/// Where the part of a window that is seen starts inside the whole window. Most windows have a clear edge to pull at, left, right and below,
/// and one that fills the screen has it on all sides. None when the two sizes do not belong together.
fn edge(whole: [i32; 2], seen: [i32; 2]) -> Option<[i32; 2]> {
    let side = (whole[0] - seen[0]) / 2;
    let start = [side, whole[1] - seen[1] - side];
    start.iter().all(|n| (0..=40).contains(n)).then_some(start)
}

/// The same for a real window. Windows starts a live picture at the whole window, but gives only the size of the part that is seen.
pub(super) fn start(w: isize, seen: [i32; 2]) -> [i32; 2] {
    let w = w as HWND;
    unsafe {
        let (mut r, mut place): (RECT, WINDOWPLACEMENT) = (zeroed(), zeroed());
        place.length = size_of::<WINDOWPLACEMENT>() as u32;
        let minimised = IsIconic(w) != 0 && GetWindowPlacement(w, &mut place) != 0;
        let fills = minimised && place.flags & WPF_RESTORETOMAXIMIZED != 0;
        GetWindowRect(w, &mut r);
        if minimised {
            r = place.rcNormalPosition;
        }
        edge([r.right - r.left, r.bottom - r.top], seen).filter(|_| !fills).unwrap_or_else(|| {
            // Minimized out of the whole screen or out of a half of it: the place that Windows remembers is another one.
            if !minimised || GetWindowLongPtrW(w, GWL_STYLE) as u32 & WS_THICKFRAME == 0 {
                return [0, 0];
            }
            let wide = [SM_CXSIZEFRAME, SM_CXPADDEDBORDER].iter().map(|what| GetSystemMetricsForDpi(*what, GetDpiForWindow(w).max(96))).sum::<i32>();
            if fills { [wide, wide] } else { [wide - 1, 0] }
        })
    }
}

fn inside([x, y, w, h]: [f32; 4], [mx, my]: [i32; 2]) -> bool {
    let (mx, my) = (mx as f32 + 0.5, my as f32 + 0.5);
    mx >= x && my >= y && mx < x + w && my < y + h
}

fn wider([x, y, w, h]: [f32; 4], by: f32) -> [f32; 4] {
    [x - by, y - by, w + 2.0 * by, h + 2.0 * by]
}

/// A window that wants to be in no picture of the screen, as password managers do. Also when Windows does not say it.
pub(super) fn hides(w: isize) -> bool {
    let mut how = 0;
    unsafe { GetWindowDisplayAffinity(w as HWND, &mut how) == 0 || how != WDA_NONE }
}

/// Process and thread. Windows can give the number of a closed window to a new one.
pub(super) fn owner(w: isize) -> [u32; 2] {
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(w as HWND, &mut process) };
    [process, thread]
}

/// A live picture of a window.
pub(super) struct Thumb {
    id: isize,
    pub(super) size: [i32; 2],
    start: [i32; 2],
    shown: Option<([i32; 4], u8)>,
}

impl Thumb {
    pub(super) fn new(on: HWND, of: isize) -> Option<Thumb> {
        let (mut id, mut size) = (0, SIZE { cx: 0, cy: 0 });
        unsafe {
            if DwmRegisterThumbnail(on, of as HWND, &mut id) != 0 {
                return None;
            }
            let thumb = |size: SIZE| Thumb { id, size: [size.cx, size.cy], start: start(of, [size.cx, size.cy]), shown: None };
            DwmQueryThumbnailSourceSize(id, &mut size);
            Some(thumb(size)).filter(|t| t.size[0] > 0 && t.size[1] > 0)
        }
    }

    /// The window has another size than when this was made.
    fn stale(&self) -> bool {
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe { DwmQueryThumbnailSourceSize(self.id, &mut size) == 0 && size.cx > 0 && size.cy > 0 && [size.cx, size.cy] != self.size }
    }

    pub(super) fn show(&mut self, to: [i32; 4], clear: f32) {
        self.part(to, [0, 0, to[2], to[3]], [to[2], to[3]], clear);
    }

    /// Only this part of a picture of that size.
    fn part(&mut self, [x, y, w, h]: [i32; 4], [left, top, ..]: [i32; 4], size: [i32; 2], clear: f32) {
        let new = Some(([x, y, w, h], (clear * 255.0).round() as u8));
        if new == self.shown {
            return;
        }
        let (of, from) = (crop(self.size, size), self.start);
        let at = |n: i32, k: usize| from[k] + (n as f32 * of[k] as f32 / size[k].max(1) as f32).round() as i32;
        let [l, t] = [at(left, 0), at(top, 1)];
        let how = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT { left: x, top: y, right: x + w, bottom: y + h },
            rcSource: RECT { left: l, top: t, right: at(left + w, 0).max(l + 1), bottom: at(top + h, 1).max(t + 1) },
            opacity: (clear * 255.0).round() as u8,
            fVisible: 1,
            fSourceClientAreaOnly: 0,
        };
        unsafe { DwmUpdateThumbnailProperties(self.id, &how) };
        self.shown = new;
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

/// The rows of a round corner that start equally far in: from which row, how many, and how far in.
fn bands(round: i32) -> Vec<[i32; 3]> {
    let (mut all, r): (Vec<[i32; 3]>, f32) = (vec![], round as f32);
    for y in 0..round {
        let d = r - (y as f32 + 0.5);
        let i = (r - (r * r - d * d).max(0.0).sqrt()).round() as i32;
        match all.last_mut() {
            Some(b) if b[2] == i => b[1] += 1,
            _ => all.push([y, 1, i]),
        }
    }
    all.retain(|b| b[2] > 0);
    all
}

/// The corner of each picture when a panel has so many. Every step of a corner is one more live picture for Windows (21 for one window at 125 %),
/// and above about a hundred of them the dock no longer runs evenly. So many windows get the small corner Windows itself uses.
fn picture_corner(many: usize) -> f32 {
    if many <= 4 { look::PICTURE } else { 4.0 }
}

/// A live picture with round corners. Windows does not cut live pictures, so this is one for the middle and a thin one for each step of the corners.
struct Round {
    strips: Vec<Thumb>,
    bands: Vec<[i32; 3]>,
}

impl Round {
    fn new(on: HWND, of: isize, round: i32) -> Option<Round> {
        let bands = bands(round);
        let strips = (0..2 * bands.len() + 1).map(|_| Thumb::new(on, of)).collect::<Option<Vec<_>>>()?;
        Some(Round { strips, bands })
    }

    fn show(&mut self, [x, y, w, h]: [i32; 4], clear: f32) {
        let end = self.bands.last().map_or(0, |b| b[0] + b[1]);
        let corners = self.bands.iter().flat_map(|&[b, n, i]| [[i, b, w - 2 * i, n], [i, h - b - n, w - 2 * i, n]]);
        let parts = std::iter::once([0, end, w, h - 2 * end]).chain(corners);
        for (strip, part) in self.strips.iter_mut().zip(parts) {
            strip.part([x + part[0], y + part[1], part[2], part[3]], part, [w, h], clear);
        }
    }
}

/// The real window, shown in its own place without touching it. Nobody can click it, and it goes with this value, so it never stays behind.
pub(super) struct Peek {
    of: isize,
    window: HWND,
    thumb: Option<Thumb>,
    size: [i32; 2],
    fade: Move,
}

impl Peek {
    fn new(of: isize, now: Instant) -> Option<Peek> {
        let mut r: RECT = unsafe { zeroed() };
        if unsafe { DwmGetWindowAttribute(of as HWND, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut RECT as _, size_of::<RECT>() as u32) } != 0 {
            return None;
        }
        let size = [r.right - r.left, r.bottom - r.top];
        let window = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT, [r.left, r.top, size[0], size[1]], "Drift preview");
        let mut peek = Peek { of, window, thumb: None, size, fade: Move::new_at(0.0, now) };
        peek.thumb = Some(Thumb::new(window, of)?);
        unsafe {
            for (what, value) in [(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32), (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE)] {
                DwmSetWindowAttribute(window, what as u32, &value as *const u32 as _, 4);
            }
            // In front of the windows of the person, but behind the dock and everything else that is always in front.
            SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        Some(peek)
    }

    /// False when it is gone.
    fn step(&mut self, now: Instant) -> bool {
        let clear = self.fade.look_at(now)[0];
        if let Some(thumb) = &mut self.thumb {
            thumb.show([0, 0, self.size[0], self.size[1]], clear);
        }
        clear > 0.0 || self.fade.runs_at(now) || self.fade.to > 0.0
    }
}

impl Drop for Peek {
    fn drop(&mut self) {
        self.thumb = None;
        unsafe { DestroyWindow(self.window) };
    }
}

struct Card {
    window: isize,
    owner: [u32; 2],
    minimised: bool,
    hidden: bool,
    name: String,
    note: &'static str,
    thumb: Option<Round>,
    /// The picture, in the window. And when it starts to come.
    at: [f32; 4],
    came: Instant,
    lift: Move,
    /// Its name on the sheet.
    text: [i32; 4],
}

impl Card {
    /// The window is no longer as this card shows it, or is another one with the same number.
    fn stale(&self) -> bool {
        let minimised = unsafe { IsIconic(self.window as HWND) } != 0;
        owner(self.window) != self.owner || minimised != self.minimised || hides(self.window) != self.hidden || self.thumb.as_ref().is_some_and(|t| t.strips[0].stale())
    }
}

/// The pictures of so many windows in their panel, and the panel on the screen: above a place with a left side, a width and the upper edge of the dock.
fn places(s: &Screen, [spot, size, dock]: [i32; 3], many: usize) -> (Vec<[i32; 4]>, [i32; 4]) {
    let wide = s.px(look::PICTURE_WIDE[match many { 0 | 1 => 0, 2 => 1, 3 | 4 => 2, _ => 3 }]);
    let [gap, edge] = [look::SPACES[1], look::SPACES[2]].map(|v| s.px(v));
    let around = s.px(look::AROUND_PICTURE);
    let most = (s.area[2] - s.area[0] - 2 * edge).min(s.px(1240.0)) - 2 * around;
    let (mut all, [w, h]) = rows(&vec![[wide, (wide as f32 * look::PICTURE_FORM).round() as i32]; many], most, gap);
    all.iter_mut().for_each(|p| (p[0], p[1]) = (p[0] + around, p[1] + around));
    let ([w, h], first) = ([w + 2 * around, h + around + s.px(look::ROW)], s.area[0] + edge);
    let x = (spot + (size - w) / 2).clamp(first, (s.area[2] - edge - w).max(first));
    (all, [x, dock - gap - h, w, h])
}

/// Glass of any size out of one small picture of it: its corners, what is between them, and its middle.
fn nine([fx, fy, side, _]: [i32; 4], [x, y, w, h]: [f32; 4], [round, corner, around]: [f32; 3], clear: f32) -> Vec<Cut> {
    let c = (side - 6) / 2;
    let from = [(0, c), (c + 2, 2), (c + 6, c)];
    let out = around * corner / round;
    let to = |at: f32, size: f32| [at - out, at + corner, at + size - corner, at + size + out].map(f32::round);
    let (xs, ys) = (to(x, w), to(y, h));
    (0..9)
        .map(|n| (n % 3, n / 3))
        .map(|(i, j)| Cut { from: [fx + from[i].0, fy + from[j].0, from[i].1, from[j].1], to: [xs[i], ys[j], xs[i + 1] - xs[i], ys[j + 1] - ys[j]], clear })
        .filter(|c| c.to[2] > 0.0 && c.to[3] > 0.0)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    card: usize,
    cross: bool,
}

pub(super) struct Cards {
    who: Who,
    screen: Screen,
    moves: bool,
    icon: Arc<Tile>,
    app: String,
    cards: Vec<Card>,
    /// The corner of each picture, as the panel opened.
    round: f32,
    /// What the panel stands above: left side, width, and the upper edge of the dock.
    above: [i32; 3],
    /// The window on the screen, and in it the panel when it is at rest.
    canvas: [i32; 4],
    area: [f32; 4],
    /// The glass on its way: left side, foot, width, height and corner. In seconds since `born`.
    glass: [Spring; 5],
    born: Instant,
    layer: Layer,
    pictures: HWND,
    top: HWND,
    back: Stage,
    front: Stage,
    /// On the sheets.
    frame: [i32; 4],
    title: [i32; 4],
    mark: [i32; 4],
    plate: [i32; 4],
    ring: [i32; 4],
    sign: [i32; 4],
    cross: [i32; 4],
    /// How clear all of it is.
    grow: Move,
    /// The pictures stand still from then on, so a click can be meant for one.
    settled: Instant,
    /// The name in the line: of a card, or of the app after the last one. The one before it, since when, and how far from the middle.
    word: usize,
    old: Option<usize>,
    told: Instant,
    walk: Spring,
    leaving: bool,
    hover: Option<Hit>,
    since: Instant,
    mouse: Option<[i32; 2]>,
    down: Option<Hit>,
    /// Opened or used with the mouse, so it goes when the mouse goes. `near`: when it was last there.
    by_mouse: bool,
    /// Opened because the mouse rested on the icon, not by a click.
    rested: bool,
    near: Instant,
    /// Where it was before a window closed and made it smaller, until the mouse is on it again.
    was: Option<[f32; 4]>,
    /// When the windows were last looked at.
    looked: Instant,
    pub(super) peeks: Vec<Peek>,
    /// The window of the person in front when it opened.
    before: HWND,
    dirty: bool,
}

impl Cards {
    /// `from`: the glass on the screen that it grows out of, and its corner.
    fn new(dock: &Dock, i: usize, item: &Item, from: Option<([f32; 4], f32)>) -> Option<Cards> {
        let (screen, now, from) = (dock.screen, stage::now(), from.filter(|_| dock.moves));
        let (px, scale) = (|v: f32| screen.px(v), screen.scale);
        let order = apps::top_windows();
        let place = |w: &isize| order.iter().position(|o| *o as isize == *w).unwrap_or(usize::MAX);
        let mut windows = item.windows.clone();
        windows.sort_by_key(place);
        let [spot, size] = dock.seen.spots.items.get(i)?.map(|v| v.round() as i32);
        let above = [spot, size, dock.top()];
        let [x, y, w, h] = places(&screen, above, windows.len()).1;
        // shortcut: without room on the screen the old list of names stays, let the panel scroll when somebody has more windows than that.
        if 2 * h > screen.area[3] - screen.area[1] || y < screen.area[1] + px(8.0) {
            return None;
        }
        let [l, t, wide, high] = [x, y, w, h].map(|v| v as f32);
        let [kw, kh] = look::PICTURES_FROM;
        let alone = ([l + (1.0 - kw) / 2.0 * wide, t + (1.0 - kh) * high + look::PICTURES_DOWN * scale, kw * wide, kh * high], look::BIG * scale);
        let ([l, t, wide, high], corner) = from.unwrap_or(alone);
        // Everything fits in this window also when cards go.
        let mut all = [l.floor() as i32, t.floor() as i32, (l + wide).ceil() as i32, (t + high).ceil() as i32];
        for many in 1..=windows.len() {
            let [x, y, w, h] = places(&screen, above, many).1;
            all = [all[0].min(x), all[1].min(y), all[2].max(x + w), all[3].max(y + h)];
        }
        let around = px(AROUND);
        let canvas = [all[0] - around, all[1] - around, all[2] - all[0] + 2 * around, all[3] - all[1] + 2 * around];
        let see_through = |name| window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT, [screen.area[0], screen.area[1], 1, 1], name);
        let over = see_through("Drift dock");
        // From here on `layer` destroys the window when something below goes wrong.
        let layer = Layer { glass: None, over, still: None };
        let back = Stage::new(over as isize).ok()?;
        let top = see_through("Drift previews");
        let Ok(front) = Stage::new(top as isize) else {
            unsafe { DestroyWindow(top) };
            return None;
        };
        let pictures = see_through("Drift previews");
        let (left, upper) = (canvas[0] as f32, canvas[1] as f32);
        let mut new = Cards {
            who: item.who.clone(),
            screen,
            moves: dock.moves,
            icon: item.tile.clone(),
            app: item.name.clone(),
            cards: vec![],
            round: picture_corner(windows.len()),
            above,
            canvas,
            area: [0.0; 4],
            glass: [l - left, t + high - upper, wide, high, corner].map(Spring::at),
            born: now,
            layer,
            pictures,
            top,
            back,
            front,
            frame: [0; 4],
            title: [0; 4],
            mark: [0; 4],
            plate: [0; 4],
            ring: [0; 4],
            sign: [0; 4],
            cross: [0; 4],
            grow: Move::new_at(from.is_some() as u8 as f32, now),
            settled: now,
            word: windows.len(),
            old: None,
            told: now,
            walk: Spring::at(0.0),
            leaving: false,
            hover: None,
            since: now,
            mouse: None,
            down: None,
            by_mouse: false,
            rested: false,
            near: now,
            was: None,
            looked: now,
            peeks: vec![],
            before: stage::front(),
            dirty: true,
        };
        new.cards = windows.iter().enumerate().map(|(n, w)| new.card(*w, n == 0, item)).collect();
        new.arrange(now);
        let wait = match from.is_some() {
            true => SPREADS,
            false if new.moves => look::WORDS_WAIT,
            false => Duration::ZERO,
        };
        new.cards.iter_mut().for_each(|c| c.came = now + wait);
        new.aim(now, look::GROWS);
        for w in [new.layer.over, new.pictures, new.top] {
            unsafe { SetWindowPos(w, null_mut(), canvas[0], canvas[1], canvas[2], canvas[3], SWP_NOZORDER | SWP_NOACTIVATE) };
        }
        new.layer.glass = theme("EnableTransparency").then(|| piece(canvas, look::BIG * scale, colours().tint).ok()).flatten();
        new.sheets()?;
        new.grow.go_at(1.0, FADES, now);
        new.paint(now)?;
        new.layer.place([canvas[0], canvas[1]], [canvas[0], canvas[1]]);
        for w in [new.pictures, new.top] {
            unsafe { SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        }
        Some(new)
    }

    fn card(&self, window: isize, first: bool, item: &Item) -> Card {
        let minimised = unsafe { IsIconic(window as HWND) } != 0;
        let other = unsafe { IsWindow(window as HWND) } != 0 && screen_of(window) != self.screen.id;
        let note = match (first && !minimised, minimised, other) {
            (true, _, false) => "Last used",
            (true, _, true) => "Last used, other screen",
            (_, true, false) => "Minimized",
            (_, true, true) => "Minimized, other screen",
            (_, _, true) => "Other screen",
            _ => "",
        };
        let (hidden, now) = (hides(window), stage::now());
        let thumb = if hidden { None } else { Round::new(self.pictures, window, self.screen.px(self.round)) };
        Card { window, owner: owner(window), minimised, hidden, name: item.title(window), note, thumb, at: [0.0; 4], came: now, lift: Move::new_at(0.0, now), text: [0; 4] }
    }

    fn time(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.born).as_secs_f64()
    }

    /// The glass goes to its place.
    fn aim(&mut self, now: Instant, kind: look::Kind) {
        let (time, [x, y, w, h], moves) = (self.time(now), self.area, self.moves);
        for (g, goal) in self.glass.iter_mut().zip([x, y + h, w, h, look::BIG * self.screen.scale]) {
            if moves {
                g.to(time, goal, kind);
            } else {
                *g = Spring::at(goal);
            }
        }
    }

    /// Where the glass is now, on whole pixels, and its corner.
    fn shape(&self, now: Instant) -> ([f32; 4], f32) {
        let time = self.time(now);
        let [left, foot, wide, high, round] = self.glass.map(|g| if g.rests(time) { g.goal } else { g.now(time)[0] });
        let [x, y, r, b] = [left, foot - high, left + wide, foot].map(f32::round);
        ([x, y, r - x, b - y], round)
    }

    /// The places of the pictures, and the panel around them. One with a new place comes there again.
    fn arrange(&mut self, now: Instant) {
        let (all, [x, y, w, h]) = places(&self.screen, self.above, self.cards.len());
        let [left, top] = [x - self.canvas[0], y - self.canvas[1]];
        self.area = [left, top, w, h].map(|v| v as f32);
        for (card, place) in self.cards.iter_mut().zip(all) {
            let at = [left + place[0], top + place[1], place[2], place[3]].map(|v| v as f32);
            if at != card.at {
                (card.at, card.came) = (at, now);
            }
        }
    }

    /// Everything is drawn once, side by side. None when Windows does not take it.
    fn sheets(&mut self) -> Option<()> {
        let (s, c) = (self.screen, colours());
        let px = |v: f32| s.px(v);
        let wide = (self.area[2] as i32 + 2).max(px(300.0));
        let (mut back, mut front) = (Sheet::new(wide), Sheet::new(wide));
        let around = px(AROUND);
        let side = 2 * (around + px(look::BIG)) + 6;
        // Over glass as good as clear, but it catches the mouse.
        let ground = if self.layer.glass.is_some() { 0x0100_0000 } else { c.plain };
        self.frame = back.add(&frame(side, side, [around, around, side - 2 * around, side - 2 * around], look::BIG * s.scale, s.scale, |_, _| ground, c.edge));
        let most = self.area[2] as i32 - px(24.0);
        let mut word = |text: &str| {
            let text: String = text.chars().take(300).collect();
            let words = Words::new(&text, look::TEXT[0] * s.scale, most);
            let mut p = Picture::new(words.w.max(1), words.h.max(1));
            words.draw(&mut p, 0, 0, c.panel[0]);
            back.add(&p)
        };
        self.title = word(&self.app);
        for card in &mut self.cards {
            card.text = word(&card.name);
        }
        let [w, h] = self.cards.first().map(|c| [c.at[2] as i32, c.at[3] as i32])?;
        let (one, round) = (px(1.0), self.round * s.scale);
        let mut plate = Picture::new(w, h);
        plate.round_box([0, 0, w, h], round, |_| c.plate[0]);
        self.plate = back.add(&plate);
        let n = self.icon.rest.w.min(h * 3 / 5);
        self.mark = back.add(&self.icon.rest.sized([n; 2]));
        let (mut ring, mut hole) = (Picture::new(w, h), Picture::new(w, h));
        ring.round_box([0, 0, w, h], round, |_| 0xff00_0000);
        hole.round_box([one, one, w - 2 * one, h - 2 * one], round - one as f32, |_| 0xff00_0000);
        for (to, hole) in ring.px.iter_mut().zip(&hole.px) {
            *to = crate::draw::over(0, look::RIM, (*to >> 24) as f32 / 255.0 * (1.0 - (hole >> 24) as f32 / 255.0));
        }
        self.ring = front.add(&ring);
        self.sign = front.add(&self.icon.rest.sized([px(look::SIGN_ON_PICTURE); 2]));
        let d = px(look::CROSS_ON_PICTURE.0);
        let mut cross = Picture::new(d, d);
        cross.round_box([0, 0, d, d], d as f32 / 2.0, |_| look::CROSS_ON_PICTURE.1);
        let (mid, arm) = (d as f32 / 2.0, look::CROSS / 2.0 * s.scale);
        for side in [1.0, -1.0] {
            cross.line(&[[mid - arm, mid - arm * side], [mid + arm, mid + arm * side]], look::STROKE * s.scale, 0xffff_ffff);
        }
        self.cross = front.add(&cross);
        let [x, y, ..] = self.canvas;
        (self.back.take(&back.all, x, y).ok()?, self.front.take(&front.all, x, y).ok()?);
        self.dirty = true;
        Some(())
    }

    /// The picture of a card, lifted so far.
    fn lifted(&self, card: &Card, lift: f32) -> [f32; 4] {
        let [x, y, w, h] = card.at;
        [x, y - if self.moves { look::LIFTS * self.screen.scale * lift } else { 0.0 }, w, h]
    }

    fn cross_of(&self, [x, y, w, _]: [f32; 4]) -> [f32; 4] {
        let [d, edge] = [look::CROSS_ON_PICTURE.0, look::CROSS_EDGE].map(|v| v * self.screen.scale);
        [x + w - edge - d, y + edge, d, d]
    }

    /// The name of this card in the line, or of the app.
    fn say(&mut self, card: Option<usize>, now: Instant) {
        let word = card.unwrap_or(self.cards.len());
        if word == self.word {
            return;
        }
        (self.old, self.told, self.word) = (Some(self.word), now, word);
        // Below its picture, as far as it has room.
        let [x, _, w, _] = self.area;
        let goal = self.cards.get(word).map_or(0.0, |c| {
            let room = ((w - c.text[2] as f32) / 2.0 - look::SPACES[2] * self.screen.scale).max(0.0);
            (c.at[0] + c.at[2] / 2.0 - x - w / 2.0).clamp(-room, room)
        });
        let time = self.time(now);
        if self.moves {
            self.walk.to(time, goal, look::FOLLOWS);
        } else {
            self.walk = Spring::at(goal);
        }
    }

    fn paint(&mut self, now: Instant) -> Option<()> {
        let (clear, scale, time) = (self.grow.look_at(now)[0], self.screen.scale, self.time(now));
        let ([x, y, w, h], corner) = self.shape(now);
        let mut back = nine(self.frame, [x, y, w, h], [look::BIG * scale, corner, self.screen.px(AROUND) as f32], clear);
        let (mut front, mut crosses, mut thumbs) = (vec![], vec![], vec![]);
        let (told, line) = (now.saturating_duration_since(self.told), self.screen.px(look::ROW) as f32);
        let middle = x + w / 2.0 + if self.walk.rests(time) { self.walk.goal } else { self.walk.now(time)[0] };
        let part = |since: Duration, all: Duration| (since.as_secs_f32() / all.as_secs_f32()).min(1.0);
        let come = if self.old.is_none() { 1.0 } else { part(told.saturating_sub(look::WORDS_WAIT), look::WORDS_COME) };
        let rise = if self.moves { look::WORDS_RISE * scale * (1.0 - come) * (1.0 - come) } else { 0.0 };
        for (word, seen, down) in [(self.old, 1.0 - part(told, look::WORDS_GO), 0.0), (Some(self.word), come, rise)] {
            let Some(word) = word.filter(|_| seen > 0.0) else { continue };
            let text = self.cards.get(word).map_or(self.title, |c| c.text);
            let [wide, high] = [text[2] as f32, text[3] as f32];
            back.push(Cut::fit(text, [(middle - wide / 2.0).round(), (y + h - (line + high) / 2.0).round() + down, wide, high], clear * seen));
        }
        // Then in few steps: every step of a live picture costs Windows time.
        let many = self.cards.len() > 6;
        for (n, card) in self.cards.iter().enumerate() {
            let (lift, come) = (card.lift.look_at(now)[0], part(now.saturating_duration_since(card.came), FADES));
            let clear = clear * if many { (come * 4.0).ceil() / 4.0 } else { come };
            let held = self.down.filter(|d| d.card == n && self.moves);
            let press = |[x, y, w, h]: [f32; 4], on: bool| {
                let k = if on { look::PRESSED } else { 1.0 };
                [x + w * (1.0 - k) / 2.0, y + h * (1.0 - k) / 2.0, w * k, h * k]
            };
            let [x, y, w, h] = press(self.lifted(card, lift), held.is_some_and(|d| !d.cross));
            let [x, y, right, bottom] = [x, y, x + w, y + h].map(f32::round);
            let place = [x, y, right - x, bottom - y];
            if card.thumb.is_none() {
                back.push(Cut::fit(self.plate, place, clear));
                let size = self.mark[2] as f32;
                back.push(Cut::fit(self.mark, [(x + (place[2] - size) / 2.0).round(), (y + (place[3] - size) / 2.0).round(), size, size], clear));
            }
            front.push(Cut::fit(self.ring, place, clear));
            if card.minimised {
                let (size, edge) = (self.sign[2] as f32, self.screen.px(look::SPACES[1]) as f32);
                front.push(Cut::fit(self.sign, [x + edge, bottom - edge - size, size, size], clear));
            }
            if lift > 0.0 {
                crosses.push(Cut::fit(self.cross, press(self.cross_of(place), held.is_some_and(|d| d.cross)), clear * lift));
            }
            thumbs.push((place.map(|v| v as i32), clear));
        }
        front.extend(crosses);
        for (card, (to, clear)) in self.cards.iter_mut().zip(thumbs) {
            if let Some(thumb) = &mut card.thumb {
                thumb.show(to, clear);
            }
        }
        if let Some(g) = &self.layer.glass {
            let r = Vector2 { X: corner, Y: corner };
            let clip = || -> windows::core::Result<()> {
                (g.clip.SetLeft(x)?, g.clip.SetRight(x + w)?, g.clip.SetTop(y)?, g.clip.SetBottom(y + h)?);
                (g.clip.SetTopLeftRadius(r)?, g.clip.SetTopRightRadius(r)?, g.clip.SetBottomLeftRadius(r)?, g.clip.SetBottomRightRadius(r)?);
                g.sprites.iter().try_for_each(|s| s.SetOpacity(clear))
            };
            let _ = clip();
        }
        (self.back.show(&back, [0.0; 2]).ok()?, self.front.show(&front, [0.0; 2]).ok()?);
        Some(())
    }

    /// The window of the panel and the middle of the picture of this window on the screen.
    #[cfg(test)]
    pub(super) fn middle_of(&self, window: isize) -> (HWND, [i32; 2]) {
        let [x, y, w, h] = self.on_screen(self.cards.iter().find(|c| c.window == window).expect("its card").at);
        (self.layer.over, [(x + w / 2.0) as i32, (y + h / 2.0) as i32])
    }

    /// The windows it shows, as long as it stays.
    #[cfg(test)]
    pub(super) fn windows(&self) -> Vec<isize> {
        self.cards.iter().filter(|_| !self.leaving).map(|c| c.window).collect()
    }

    /// The window of the panel, and where a hand goes in it.
    #[cfg(test)]
    pub(super) fn places(&self, n: usize) -> (HWND, [(&'static str, [i32; 2]); 5]) {
        let middle = |r: [f32; 4]| {
            let [x, y, w, h] = self.on_screen(r);
            [(x + w / 2.0) as i32, (y + h / 2.0) as i32]
        };
        let (at, [x, y, w, h], line) = (self.cards[n].at, self.area, look::ROW * self.screen.scale);
        let gap = look::SPACES[1] * self.screen.scale;
        (self.layer.over, [("picture", middle(at)), ("cross", middle(self.cross_of(self.lifted(&self.cards[n], 1.0)))), ("name", middle([x, y + h - line, w, line])), ("edge", middle([x, y, w, gap])), ("gap", middle([x, y + h, w, gap]))])
    }

    fn on_screen(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        [x + self.canvas[0] as f32, y + self.canvas[1] as f32, w, h]
    }

    /// The small gap to the dock belongs to it.
    pub(super) fn contains(&self, mouse: [i32; 2]) -> bool {
        let [x, y, w, h] = self.on_screen(self.area);
        !self.leaving && inside([x, y, w, h + self.screen.px(look::SPACES[1]) as f32], mouse)
    }

    /// The mouse keeps it open. A smaller panel can have gone away from under a mouse that did not move.
    fn holds(&self, mouse: [i32; 2]) -> bool {
        self.contains(mouse) || !self.leaving && self.was.is_some_and(|was| inside(was, mouse))
    }

    /// Nothing until the pictures stand still: what is seen before is not yet what would be hit.
    fn hit(&self, mouse: [i32; 2]) -> Option<Hit> {
        if stage::now() < self.settled {
            return None;
        }
        let (half, more) = (look::SPACES[1] / 2.0 * self.screen.scale, 3.0 * self.screen.scale);
        let card = self.cards.iter().position(|c| inside(self.on_screen(wider(c.at, half)), mouse))?;
        let cross = self.cross_of(self.lifted(&self.cards[card], 1.0));
        Some(Hit { card, cross: inside(wider(self.on_screen(cross), more), mouse) })
    }

    /// Nobody can mean what is not seen yet: a picture that still comes, or a cross that is not half there.
    fn seen(&self, hit: Hit, now: Instant) -> bool {
        let card = &self.cards[hit.card];
        now >= card.came + FADES && (!hit.cross || card.lift.look_at(now)[0] >= 0.5)
    }

    /// Another card is the one that is meant.
    fn point(&mut self, hit: Option<Hit>, now: Instant) {
        if hit == self.hover {
            return;
        }
        if hit.map(|h| h.card) != self.hover.map(|h| h.card) {
            self.since = now;
        }
        self.hover = hit;
        let name = hit.map_or("Drift dock".into(), |h| {
            let Card { name, note, .. } = &self.cards[h.card];
            match (h.cross, note.is_empty()) {
                (true, _) => format!("Close {name}"),
                (_, true) => name.clone(),
                _ => format!("{name}, {note}"),
            }
        });
        self.layer.name(&name);
        if !self.leaving {
            self.say(hit.map(|h| h.card), now);
        }
        for (n, card) in self.cards.iter_mut().enumerate() {
            card.lift.go_at(hit.is_some_and(|h| h.card == n) as u8 as f32, if self.moves { look::LIFT_TIME } else { FADES }, now);
        }
    }

    fn leave(&mut self, now: Instant) {
        if !std::mem::replace(&mut self.leaving, true) {
            self.down = None;
            self.point(None, now);
            self.layer.catch(false);
            self.grow.go_at(0.0, if self.moves { BACK } else { FADES }, now);
            if self.moves {
                let (time, high) = (self.time(now), self.area[3] * look::PICTURES_LEAVE);
                self.glass[3].to(time, high, look::GOES);
            }
        }
    }

    /// Another panel stands in its place now.
    fn replaced(&mut self, now: Instant) {
        self.leave(now);
        // From where it is, but quicker than it leaves by itself.
        self.grow = Move::new_at(self.grow.look_at(now)[0], now);
        self.grow.go_at(0.0, look::WORDS_GO, now);
    }

    fn back_again(&mut self, now: Instant) {
        (self.leaving, self.rested, self.before, self.near, self.mouse) = (false, false, stage::front(), now, None);
        self.grow.go_at(1.0, FADES, now);
        self.aim(now, look::GROWS);
        self.say(None, now);
    }

    /// Only the windows of these items are still there, and the cards show them as they are.
    fn keep(&mut self, items: &[&Item], now: Instant) {
        let item = |w: isize| items.iter().find(|i| i.windows.contains(&w)).copied();
        let look = now >= self.looked + Duration::from_millis(LOOKS);
        if look {
            self.looked = now;
            // Windows can be too busy to give a picture at first. It takes the place of the icon, and a click on its way still counts.
            for c in self.cards.iter_mut().filter(|c| c.thumb.is_none() && !c.stale() && !c.hidden) {
                c.thumb = Round::new(self.pictures, c.window, self.screen.px(self.round));
                self.dirty |= c.thumb.is_some();
            }
        }
        // A closed window keeps its card as it is, until the list lets it go.
        let stale = self.cards.iter().filter(|c| look && unsafe { IsWindow(c.window as HWND) } != 0 && c.stale()).map(|c| c.window).collect::<Vec<_>>();
        if stale.is_empty() && self.cards.iter().all(|c| item(c.window).is_some()) {
            return;
        }
        let many = self.cards.len();
        self.cards.retain(|c| item(c.window).is_some());
        self.peeks.retain(|p| item(p.of).is_some() && !stale.contains(&p.of));
        for n in 0..self.cards.len() {
            let Card { window, note, at, .. } = self.cards[n];
            if let Some(item) = item(window).filter(|_| stale.contains(&window)) {
                self.cards[n] = Card { at, ..self.card(window, note.starts_with("Last used"), item) };
            }
        }
        (self.down, self.hover, self.mouse) = (None, None, None);
        self.cards.iter_mut().for_each(|c| c.lift.go_at(0.0, if self.moves { look::LIFT_TIME } else { FADES }, now));
        // One window needs no choice: its name is enough.
        if self.cards.len() < 2 {
            return self.leave(now);
        }
        if self.cards.len() != many {
            let wait = if self.moves { SETTLE } else { Duration::ZERO };
            (self.word, self.old, self.walk, self.settled) = (self.cards.len(), None, Spring::at(0.0), now + wait);
            self.was = self.was.or(Some(self.on_screen(self.area)));
        }
        self.arrange(now);
        self.aim(now, look::GROWS);
        if self.sheets().is_none() {
            self.leave(now);
        }
    }

    /// The real window in its place, for the card that is meant.
    fn peek(&mut self, now: Instant) {
        let front = stage::front() as isize;
        let card = self.hover.filter(|h| !self.leaving && !h.cross).and_then(|h| self.cards.get(h.card));
        let of = card.filter(|c| !c.minimised && c.window != front && c.thumb.is_some()).map(|c| c.window);
        // Once one is there the next one comes at once.
        let of = of.filter(|_| now >= self.since + WAITS || self.peeks.iter().any(|p| p.fade.to > 0.0));
        // On the cross, what is there stays.
        let of = of.or_else(|| self.peeks.iter().find(|p| p.fade.to > 0.0 && self.hover.is_some_and(|h| h.cross && !self.leaving && self.cards[h.card].window == p.of)).map(|p| p.of));
        if let Some(w) = of.filter(|w| !self.peeks.iter().any(|p| p.of == *w)) {
            // Asked again right before: it can have changed since the last look.
            let same = self.cards.iter().any(|c| c.window == w && !c.stale());
            self.peeks.extend(same.then(|| Peek::new(w, now)).flatten());
        }
        for p in &mut self.peeks {
            let on = of == Some(p.of);
            p.fade.go_at(on as u8 as f32, if on { PEEKS } else { FADES }, now);
        }
        self.peeks.retain_mut(|p| p.step(now));
    }

    /// False when it is gone.
    fn step(&mut self, mouse: Option<[i32; 2]>, now: Instant, busy: &mut bool) -> bool {
        if !self.leaving {
            self.layer.catch(self.down.is_some() || mouse.is_some_and(|m| self.contains(m)));
            if mouse != self.mouse && now >= self.settled {
                self.point(mouse.and_then(|m| self.hit(m)), now);
                self.mouse = mouse;
            }
        }
        self.peek(now);
        let time = self.time(now);
        let glides = self.glass.iter().chain([&self.walk]).any(|g| !g.rests(time));
        let fades = now < self.told + look::WORDS_WAIT + look::WORDS_COME || self.cards.iter().any(|c| c.lift.runs_at(now) || now < c.came + FADES);
        let moving = self.grow.runs_at(now) || glides || fades;
        if moving || self.dirty {
            // The picture after the last one that moves is the one that stays.
            self.dirty = moving;
            if self.paint(now).is_none() {
                return false;
            }
        }
        *busy |= moving || now < self.settled || self.peeks.iter().any(|p| p.fade.runs_at(now));
        !self.leaving || self.grow.runs_at(now) || !self.peeks.is_empty()
    }
}

impl Drop for Cards {
    fn drop(&mut self) {
        self.cards.clear(); // the pictures before their window
        unsafe {
            DestroyWindow(self.pictures);
            DestroyWindow(self.top);
        }
    }
}

/// Where the mouse rests on the dock.
#[derive(Default)]
pub(super) struct Rest {
    on: Option<(usize, Who)>,
    since: Option<Instant>,
    /// A panel came for it, or a button was pressed: then none comes by itself any more.
    used: bool,
    moved: bool,
    last: Option<[i32; 2]>,
    /// When the mouse last went up.
    up: Option<Instant>,
}

impl Dock {
    pub(super) fn cards_open(&self) -> bool {
        self.cards.iter().any(|c| !c.leaving)
    }

    /// A panel is open that keeps the dock on a screen where it hides. One that came by itself does so only while the mouse is on it.
    pub(super) fn cards_hold(&self, mouse: Option<[i32; 2]>) -> bool {
        self.cards.iter().any(|c| !c.leaving && (!c.rested || c.down.is_some() || mouse.is_some_and(|m| c.holds(m))))
    }

    /// The window of the open panel and where it stands.
    #[cfg(test)]
    pub(super) fn cards_shown(&self) -> Option<(HWND, [i32; 4])> {
        self.cards.iter().find(|c| !c.leaving).map(|c| (c.layer.over, c.on_screen(c.area).map(|v| v as i32)))
    }

    /// The icon that an open panel belongs to.
    pub(super) fn cards_item(&self) -> Option<usize> {
        let who = &self.cards.iter().find(|c| !c.leaving)?.who;
        self.items.iter().position(|i| i.kind == Kind::App && i.who == *who || i.more.iter().any(|m| m.who == *who))
    }

    pub(super) fn close_cards(&mut self) {
        let now = stage::now();
        self.cards.iter_mut().for_each(|c| c.leave(now));
    }

    /// The open panel came because the mouse rests on this icon, not by a click.
    pub(super) fn cards_rest(&self, target: Option<usize>) -> bool {
        target.is_some() && self.cards.iter().any(|c| !c.leaving && c.rested) && self.cards_item() == target
    }

    /// No panel is open that holds the icons as they are. One that came by itself does not: they keep growing under the mouse, or another one would come below it.
    pub(super) fn cards_let_grow(&self) -> bool {
        self.cards.iter().all(|c| c.leaving || c.rested)
    }

    /// The pictures of the windows of `item` above icon `i`. Without them the list of their names.
    /// When none of them is open, a click opens the one that went last, as on a Mac.
    pub(super) fn show_windows(&mut self, i: Option<usize>, item: &Item) {
        let now = stage::now();
        if let Some(w) = apps::went_last(&item.windows) {
            grow::bring(w);
            self.close_list();
            return self.close_cards();
        }
        if let Some(open) = self.cards.iter_mut().find(|c| !c.leaving && c.rested && c.who == item.who) {
            // Came by itself while the finger went down: the click wanted it. When it was there before, the click closes it.
            if now >= open.born + look::PICTURES_YES {
                return self.close_cards();
            }
            (open.rested, self.opened) = (false, true);
            return;
        }
        let from = i.and_then(|i| self.grows_from(i, now));
        self.close_list();
        if let Some(old) = self.cards.iter_mut().find(|c| c.who == item.who && c.cards.len() == item.windows.len()) {
            self.opened = true;
            return old.back_again(now);
        }
        if !i.is_some_and(|i| self.open_cards(i, item, from)) {
            self.show_list(i, item.list());
        }
    }

    /// The glass that the panel above this icon grows out of: an open panel, or the name of the icon.
    fn grows_from(&self, i: usize, now: Instant) -> Option<([f32; 4], f32)> {
        if let Some(open) = self.cards.iter().find(|c| !c.leaving) {
            let (at, corner) = open.shape(now);
            return Some((open.on_screen(at), corner));
        }
        let [x, y, w, h] = self.name_of(self.seen.hover.filter(|h| *h == i)?)?;
        Some(([x, y, w, h], look::NAME * self.screen.scale))
    }

    fn open_cards(&mut self, i: usize, item: &Item, from: Option<([f32; 4], f32)>) -> bool {
        let (now, Some(new)) = (stage::now(), Cards::new(self, i, item, from)) else { return false };
        self.cards.iter_mut().for_each(|c| c.replaced(now));
        self.cards.push(new);
        self.opened = true;
        true
    }

    /// The mouse rests on an icon: the pictures of its windows come, when there are at least two. One window is what the icon stands for. `free`: nothing else is open or held. `pressed`: a button or Esc.
    pub(super) fn rest_cards(&mut self, target: Option<usize>, mouse: Option<[i32; 2]>, free: bool, pressed: bool, busy: &mut bool) {
        let (now, open) = (stage::now(), self.cards.iter().position(|c| !c.leaving));
        let on = target.filter(|t| self.items[*t].kind != Kind::Line).map(|t| (t, self.items[t].who.clone()));
        let rest = &mut self.rest;
        if mouse != rest.last {
            if let (Some(m), Some(last)) = (mouse, rest.last) {
                rest.up = if m[1] < last[1] { Some(now) } else { rest.up };
            }
            (rest.last, rest.moved) = (mouse, true);
        }
        // Icons also move by themselves below a mouse that rests. That means nothing while a panel is open.
        if on != rest.on && (rest.moved || open.is_none()) {
            (rest.on, rest.since, rest.used) = (on, Some(now), false);
        }
        rest.used |= pressed;
        let (Some((i, who)), Some(since)) = (&rest.on, rest.since) else { return };
        if !free || rest.used || target.is_none() || open.is_some_and(|o| !self.cards[o].by_mouse) {
            return;
        }
        let ready = match open {
            None => now >= since + look::PICTURES_WAIT,
            Some(_) => rest.up.is_none_or(|up| now >= up + look::WAY_UP),
        };
        if !ready {
            *busy = true;
            return;
        }
        rest.used = true;
        let i = *i;
        if open.is_some_and(|o| self.cards[o].who == *who) {
            return;
        }
        let Some(item) = self.items.get(i).filter(|t| t.kind == Kind::App && t.windows.len() > 1).cloned() else {
            return self.close_cards();
        };
        let from = self.grows_from(i, now);
        if self.open_cards(i, &item, from) {
            if let Some(new) = self.cards.last_mut() {
                (new.by_mouse, new.rested) = (true, true);
            }
            self.rest.moved = false;
        } else {
            self.close_cards(); // the pictures of the app before do not belong to this icon
        }
    }

    /// True when this click was for a panel with pictures.
    pub(super) fn press_cards(&mut self, message: u32, window: isize, at: [i32; 2]) -> bool {
        let Some(panel) = self.cards.iter_mut().find(|c| c.layer.over as isize == window) else { return false };
        if panel.leaving {
            return true;
        }
        match message {
            WM_LBUTTONDOWN => (panel.down, panel.dirty) = (panel.hit(at).filter(|h| panel.seen(*h, stage::now())), true),
            WM_LBUTTONUP => {
                let (down, up) = (panel.down.take(), panel.hit(at));
                panel.dirty = true;
                if let Some(Hit { card, cross }) = up.filter(|_| up == down) {
                    let Card { window, owner, .. } = panel.cards[card];
                    if !cross {
                        self.open_window(window, owner);
                    } else if self::owner(window) == owner {
                        apps::close(window); // it can still ask to save, and its card goes when it is gone
                    }
                }
            }
            _ => {}
        }
        true
    }

    fn open_window(&mut self, w: isize, of: [u32; 2]) {
        if owner(w) == of {
            grow::bring(w);
        }
        self.close_cards();
    }

    /// One look. `over`: the mouse is on the dock. `button`: one of the mouse is down.
    pub(super) fn step_cards(&mut self, mouse: Option<[i32; 2]>, esc: bool, over: bool, button: bool, clicks: &[Click], busy: &mut bool) {
        if self.cards.is_empty() {
            return;
        }
        let (now, front) = (stage::now(), stage::front());
        for panel in self.cards.iter_mut().filter(|c| !c.leaving) {
            let all = self.items.iter().flat_map(|i| std::iter::once(i).chain(&i.more));
            panel.keep(&all.filter(|i| i.who == panel.who).collect::<Vec<_>>(), now);
            let own = panel.layer.over as isize;
            if panel.down.is_some() && stage::captured() != panel.layer.over {
                (panel.down, panel.dirty) = (None, true);
            }
            if front != panel.before && !front.is_null() {
                // The window in front was closed here, so another one came to the front by itself.
                if unsafe { IsWindowVisible(panel.before) } == 0 {
                    panel.before = front;
                } else {
                    panel.leave(now);
                }
            }
            let pressed = stage::captured() == panel.layer.over || clicks.iter().any(|c| c.1 == own);
            panel.by_mouse |= !clicks.is_empty();
            let on = over || pressed || mouse.is_some_and(|m| panel.contains(m));
            if on {
                panel.was = None;
            }
            if on || mouse.is_some_and(|m| panel.holds(m)) {
                panel.near = now;
            }
            if esc || button && !on || panel.by_mouse && now >= panel.near + look::GLASS_STAYS {
                panel.leave(now);
            }
        }
        self.cards.retain_mut(|c| c.step(mouse, now, busy));
    }
}

#[cfg(test)]
pub(super) mod real;
#[cfg(test)]
mod tests {
    use super::{super::pinned::tests::{script, Rig}, *};
    use crate::apps::invented;

    #[test]
    fn a_live_picture_starts_where_the_window_is_seen() {
        assert_eq!(edge([1000, 680], [986, 673]), Some([7, 0]), "an ordinary window");
        assert_eq!(edge([2576, 1456], [2560, 1440]), Some([8, 8]), "one that fills the screen");
        assert_eq!(edge([800, 600], [800, 600]), Some([0, 0]), "one without an edge");
        assert_eq!(edge([1000, 680], [1280, 1400]), None, "the remembered place is another one");
        assert_eq!(edge([1000, 680], [640, 673]), None);
    }

    #[test]
    fn names_start_with_the_useful_side_and_show_no_mail_address() {
        let long = "[Codeyard] Please confirm the new sign-in from your laptop in the kitchen";
        for (title, name) in [
            ("Your repositories - Codeyard - Browser", "Codeyard: Your repositories"),
            (&format!("{long} - bartholomew.fitzgerald@northwind-industries.example.com - Mail - Browser"), &format!("Mail: {long}")),
            ("Budget 2027 - Browser", "Budget 2027"),
            ("jo@example.com - Browser", "Browser"),
            ("Invoice for <jo@example.com>, May - Browser", "Invoice for <…>, May"),
            ("Trip and 3 more pages - \u{200b}Browser", "Trip"),
            ("Salt and pepper", "Salt and pepper"),
            ("Salt and pepper and 3 more pages - Browser", "Salt and pepper"),
            ("well-known – A|B", "A|B: well-known"),
            ("Browser", "Browser"),
            ("", "Browser"),
            ("X", "X"),
        ] {
            assert_eq!(shorten(title, "Browser"), name, "{title}");
        }
    }

    #[test]
    fn rows_stay_narrow_and_leave_no_empty_strip() {
        let (places, size) = rows(&[[100, 50], [100, 60], [100, 50]], 210, 4);
        assert_eq!(places, [[0, 0, 100, 60], [104, 0, 100, 60], [52, 64, 100, 50]]);
        assert_eq!(size, [204, 114]);
        assert_eq!(crop([1000, 2000], [70, 100]), [1000, 1429], "a tall window shows its upper part");
        assert_eq!(crop([3000, 1000], [178, 100]), [1780, 1000]);
    }

    #[test]
    fn a_round_picture_is_cut_out_of_strips_that_leave_no_gap() {
        for round in [4, 5, 6, 8, 14, 18, 21, 28] {
            let bands = bands(round);
            assert!(bands[0][0] == 0 && bands.len() <= 16, "{round}: {bands:?}");
            assert!(bands.windows(2).all(|b| b[0][0] + b[0][1] == b[1][0] && b[0][2] > b[1][2]), "{round}: {bands:?}");
            assert!(bands.last().is_some_and(|b| b[0] + b[1] <= round && b[2] >= 1), "{round}: {bands:?}");
        }
    }

    #[test]
    fn many_windows_get_small_corners_so_that_the_dock_runs_evenly() {
        for scale in [1.0, 1.25, 1.5] {
            for many in 1..=33 {
                let strips = many * (2 * bands((picture_corner(many) * scale).round() as i32).len() + 1);
                assert!(strips <= if many <= 20 { 140 } else { 231 }, "{many} windows at {scale}: {strips}");
            }
        }
    }

    /// A dock with these windows of one app, the mouse just now on its icon.
    fn on_icon(windows: &[isize], scale: f32, moves: bool) -> (Rig, [i32; 2]) {
        let mut rig = Rig::new(scale, moves);
        invented::open(&windows.iter().map(|w| ("App", *w, 1)).collect::<Vec<_>>());
        let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
        rig.run(1000, edge);
        let dock = &rig.glass.docks[0];
        let i = dock.items.iter().position(|i| i.name == "App").expect("the app");
        let [x, w] = dock.seen.spots.items[i];
        let at = [(x + w / 2.0) as i32, dock.top() + 40];
        (rig, at)
    }

    #[test]
    fn pictures_come_when_the_mouse_rests_and_grow_out_of_the_name() {
        let (mut rig, at) = on_icon(&[101, 102, 103], 1.0, true);
        rig.run(200, at);
        assert!(!rig.glass.docks[0].cards_open(), "not at once");
        let dock = &rig.glass.docks[0];
        let name = dock.seen.hover.and_then(|i| dock.name_of(i)).expect("its name is seen");
        rig.run(40, at);
        let dock = &rig.glass.docks[0];
        let panel = dock.cards.first().expect("the pictures");
        let first = panel.on_screen(panel.shape(panel.born).0);
        assert!(first.iter().zip(name).all(|(a, b)| (a - b).abs() <= 2.0), "{first:?} {name:?}");
        assert!(panel.rested && panel.grow.look()[0] == 1.0, "glass all the way");
        let over = dock.base.layer.over;
        rig.run(400, at);
        rig.click(over, at);
        assert!(rig.glass.docks[0].cards_open(), "the click only says yes");
        rig.run(600, at);
        rig.click(over, at);
        assert!(!rig.glass.docks[0].cards_open(), "the next one closes");
        rig.run(2000, at);
        assert!(!rig.glass.docks[0].cards_open(), "and it does not come back by itself");
    }

    #[test]
    fn one_window_shows_only_the_name_of_its_app() {
        let (mut rig, at) = on_icon(&[101], 1.0, true);
        let named = |rig: &Rig| rig.glass.docks[0].seen.hover.and_then(|i| rig.glass.docks[0].name_of(i)).is_some();
        rig.run(1500, at);
        assert!(rig.glass.docks[0].cards.is_empty() && named(&rig), "no picture, its name");
        invented::open(&[("App", 101, 1), ("App", 102, 1), ("Other", 103, 1)]);
        rig.run(400, at);
        let middle = |rig: &Rig, name: &str| {
            let dock = &rig.glass.docks[0];
            let [x, w] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == name).expect("the app")];
            [(x + w / 2.0) as i32, dock.top() + 40]
        };
        let away = rig.away(0);
        rig.run(20, away);
        let two = middle(&rig, "App");
        rig.run(600, two);
        assert!(rig.glass.docks[0].cards_open(), "two have pictures");
        let one = middle(&rig, "Other");
        rig.run(1000, one);
        assert!(rig.glass.docks[0].cards.is_empty() && named(&rig), "the pictures of the app before go");
    }

    #[test]
    fn the_way_up_to_the_pictures_crosses_the_next_icon() {
        let mut rig = Rig::new(1.0, true);
        invented::open(&[("App", 101, 1), ("App", 102, 1), ("Other", 103, 1), ("Other", 104, 1)]);
        let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
        rig.run(1000, edge);
        let of = |rig: &Rig, name: &str| {
            let dock = &rig.glass.docks[0];
            let i = dock.items.iter().position(|i| i.name == name).expect("the app");
            let [x, w] = dock.seen.spots.items[i];
            [(x + w / 2.0) as i32, dock.top() + 40]
        };
        let app = |rig: &Rig| rig.glass.docks[0].cards.iter().find(|c| !c.leaving).map(|c| c.app.clone());
        let at = of(&rig, "App");
        rig.run(600, at);
        assert_eq!(app(&rig).as_deref(), Some("App"));
        let [x, y] = of(&rig, "Other");
        rig.run(100, [x, y - 10]);
        assert_eq!(app(&rig).as_deref(), Some("App"), "on its way up");
        rig.run(100, [x, y - 10]);
        assert_eq!(app(&rig).as_deref(), Some("Other"), "it stays there");
        let away = rig.away(0);
        rig.run(600, away);
        assert!(rig.glass.docks.iter().all(|d| d.cards.is_empty()), "and goes with the mouse");
    }

    #[test]
    fn no_click_reaches_a_picture_or_a_cross_before_it_is_seen() {
        let of = window(0, [20100, 20100, 300, 200], "Invented window");
        unsafe { ShowWindow(of, SW_SHOWNOACTIVATE) };
        let told = || unsafe { PeekMessageW(&mut zeroed(), of, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE) } != 0;
        for (moves, on_cross) in [(true, false), (true, true), (false, false), (false, true)] {
            let mut rig = Rig::new(1.0, moves);
            invented::open(&[("App", 101, 1), ("App", 102, 1), ("Other", of as isize, 1), ("Other", 104, 1)]);
            let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
            rig.run(1000, edge);
            let middle = |rig: &Rig, name: &str| {
                let dock = &rig.glass.docks[0];
                let i = dock.items.iter().position(|i| i.name == name).expect("the app");
                let [x, w] = dock.seen.spots.items[i];
                [(x + w / 2.0) as i32, dock.top() + 40]
            };
            let at = middle(&rig, "App");
            rig.run(700, at);
            let (first, at) = (rig.glass.docks[0].cards[0].layer.over, middle(&rig, "Other"));
            while rig.glass.docks[0].cards.iter().all(|c| c.app != "Other") {
                rig.step(10, at);
            }
            let panel = rig.glass.docks[0].cards.last().unwrap();
            let (own, [x, y, w, h]) = (panel.layer.over, panel.on_screen(panel.lifted(&panel.cards[0], 1.0)));
            let [cx, cy, cw, ch] = panel.on_screen(panel.cross_of(panel.lifted(&panel.cards[0], 1.0)));
            let goal = if on_cross { [cx + cw / 2.0, cy + ch / 2.0] } else { [x + w / 2.0, y + h / 2.0] }.map(|v| v as i32);
            let mut early = 0;
            loop {
                let panel = rig.glass.docks[0].cards.last().unwrap();
                // A click is answered with the next look, 10 ms on.
                let (now, card) = (stage::now() + Duration::from_millis(10), &panel.cards[0]);
                let clear = (now.saturating_duration_since(card.came).as_secs_f32() / FADES.as_secs_f32()).min(1.0) * if on_cross { card.lift.look_at(now)[0] } else { 1.0 };
                if clear >= if on_cross { 0.5 } else { 1.0 } {
                    break;
                }
                early += 1;
                // The button goes down on what is not seen, and up a little later.
                script(|s| s.mouse = Some(goal));
                for w in [first, own] {
                    unsafe { SendMessageW(w, WM_LBUTTONDOWN, 0, 0) };
                }
                for w in [first, own] {
                    unsafe { SendMessageW(w, WM_LBUTTONUP, 0, 0) };
                }
                rig.step(10, goal);
                assert!(!told(), "{moves} {on_cross}: nothing closed");
                assert!(rig.glass.docks[0].cards_open(), "{moves} {on_cross}: nothing opened");
            }
            assert!(early >= 5, "{moves} {on_cross}: {early}");
            rig.run(300, goal);
            rig.click(own, goal);
            assert_eq!(told(), on_cross, "once it is seen the cross closes");
            assert_eq!(rig.glass.docks[0].cards_open(), on_cross, "and the picture opens its window");
        }
        unsafe { DestroyWindow(of) };
    }

    #[test]
    fn a_dragged_icon_closes_the_pictures() {
        let mut rig = Rig::new(1.0, true);
        rig.glass.apps = invented::apps(&["App", "Other"]);
        invented::open(&[("App", 101, 1), ("App", 102, 1)]);
        let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
        rig.run(1000, edge);
        let dock = &rig.glass.docks[0];
        let [x, w] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == "App").expect("the app")];
        let (at, over) = ([(x + w / 2.0) as i32, dock.top() + 40], dock.base.layer.over);
        rig.run(700, at);
        assert!(rig.glass.docks[0].cards_open());
        script(|s| s.captured = Some(over as isize));
        unsafe { SendMessageW(over, WM_LBUTTONDOWN, 0, 0) };
        rig.run(100, [at[0] + 3, at[1]]);
        assert!(rig.glass.docks[0].cards_open(), "a hand that trembles drags nothing");
        rig.run(20, [at[0] + 12, at[1]]);
        assert!(rig.glass.docks[0].drag.is_some() && !rig.glass.docks[0].cards_open());
        rig.run(600, [at[0] + 12, at[1]]);
        assert!(rig.glass.docks[0].cards.is_empty(), "and they stay away while it is held");
    }

    /// Presses the icon of an app with two windows, does this while the button is down, and lets go. Did the click open its pictures?
    fn held(then: impl FnOnce(&mut Rig, [i32; 2])) -> bool {
        let mut rig = Rig::new(1.0, true);
        rig.glass.apps = invented::apps(&["App", "Other"]);
        invented::open(&[("App", 101, 1), ("App", 102, 1)]);
        let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
        rig.run(1000, edge);
        let dock = &rig.glass.docks[0];
        let [x, w] = dock.seen.spots.items[dock.items.iter().position(|i| i.name == "App").expect("the app")];
        let (at, over) = ([(x + w / 2.0) as i32, dock.top() + 40], dock.base.layer.over);
        rig.run(40, at);
        script(|s| s.captured = Some(over as isize));
        unsafe { SendMessageW(over, WM_LBUTTONDOWN, 0, 0) };
        then(&mut rig, at);
        unsafe { SendMessageW(over, WM_LBUTTONUP, 0, 0) };
        script(|s| s.captured = None);
        rig.run(20, at);
        assert!(rig.glass.docks[0].drag.is_none() && rig.glass.docks[0].down.is_none());
        rig.glass.docks[0].cards_open()
    }

    #[test]
    fn no_click_gets_lost() {
        assert!(held(|rig, at| rig.run(40, at)));
        assert!(held(|rig, [x, y]| {
            rig.run(40, [x + 8, y]);
            assert!(rig.glass.docks[0].drag.is_some());
        }), "a hand that slips");
        assert!(held(|rig, at| {
            let many = rig.glass.docks[0].items.len();
            invented::open(&[("App", 101, 1), ("App", 102, 1), ("Third", 103, 1)]);
            rig.run(1200, at);
            assert_eq!(rig.glass.docks[0].items.len(), many, "nothing changes its place under a button that is down");
        }), "another app that opens meanwhile");
    }

    /// Drags the first icon past its neighbour, and then the hand goes up so far with the button still down.
    fn dragged(up: i32, then: impl FnOnce(&mut Rig, [i32; 2])) {
        let mut rig = Rig::new(1.0, true);
        rig.glass.apps = invented::apps(&["App", "Other"]);
        let names = |rig: &Rig| rig.glass.docks[0].items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        let edge = [rig.s[0].area[0] + 500, rig.s[0].area[3] - 1];
        rig.run(1000, edge);
        let dock = &rig.glass.docks[0];
        let [[x, w], [to, _]] = ["App", "Other"].map(|n| dock.seen.spots.items[dock.items.iter().position(|i| i.name == n).expect("the app")]);
        let (from, to, y, over) = ((x + w / 2.0) as i32, (to + w) as i32, dock.top() + 40, dock.base.layer.over);
        rig.run(40, [from, y]);
        script(|s| s.captured = Some(over as isize));
        unsafe { SendMessageW(over, WM_LBUTTONDOWN, 0, 0) };
        (1..=10).for_each(|n| rig.run(20, [from + (to - from) * n / 10, y]));
        let was = names(&rig);
        assert!(was[1..3] == ["Other", "App"] && rig.glass.docks[0].drag.is_some(), "{was:?}"); // after Start
        invented::open(&[("App", 101, 1), ("Third", 103, 1)]);
        rig.run(1200, [to, y - up]);
        assert_eq!(rig.glass.docks.len(), 1, "the dock stays below the hand that holds its icon");
        assert_eq!(names(&rig), was, "nothing changes its place in a drag");
        assert!(rig.glass.docks[0].drag.is_some_and(|d| was[d.0] == "App"), "the same icon is in the hand");
        unsafe { SendMessageW(over, WM_LBUTTONUP, 0, 0) };
        script(|s| s.captured = None);
        rig.run(20, [to, y - up]);
        assert!(rig.glass.docks[0].drag.is_none());
        let kept = drift_common::saved_pins(&std::env::temp_dir().join("drift-invented")).expect("the order");
        assert_eq!(kept.iter().map(|p| &*p.name).collect::<Vec<_>>(), ["Other", "App"]);
        then(&mut rig, [to, y - up]);
    }

    #[test]
    fn a_drag_keeps_the_dock_while_the_hand_is_above_it() {
        dragged(400, |rig, at| {
            rig.run(1500, at);
            assert!(rig.glass.docks.is_empty(), "and then it goes");
        });
    }

    #[test]
    fn a_drag_keeps_every_icon_in_its_place_while_an_app_opens() {
        dragged(0, |rig, at| {
            rig.run(1200, at);
            assert!(rig.glass.docks[0].items.iter().any(|i| i.name == "Third"), "and then it comes");
        });
    }

    /// A dock with an app that has so many windows, its panel open and at rest.
    fn open(many: isize, scale: f32, moves: bool) -> (Rig, [i32; 2]) {
        open_of(&(101..101 + many).collect::<Vec<_>>(), scale, moves)
    }

    fn open_of(windows: &[isize], scale: f32, moves: bool) -> (Rig, [i32; 2]) {
        let (mut rig, at) = on_icon(windows, scale, moves);
        // Clicked before the pictures come by themselves.
        rig.run(150, at);
        rig.click(rig.glass.docks[0].base.layer.over, at);
        (rig, at)
    }

    #[test]
    fn several_windows_open_as_cards_and_rest_without_work() {
        for (many, scale, moves) in [(2, 1.0, true), (5, 1.5, true), (20, 1.0, false)] {
            let (mut rig, at) = open(many, scale, moves);
            assert!(rig.glass.docks[0].cards_open(), "{many}");
            rig.run(1500, at);
            let dock = &rig.glass.docks[0];
            let panel = &dock.cards[0];
            assert_eq!(panel.cards.len(), many as usize);
            assert!(panel.grow.look()[0] == 1.0 && !panel.dirty);
            let [x, y, w, h] = panel.on_screen(panel.area);
            let s = rig.s[0].area.map(|v| v as f32);
            assert!(x >= s[0] && y >= s[1] && x + w <= s[2] && (y + h) as i32 <= dock.top(), "on its screen and above the dock");
            if many == 2 {
                assert!((x + w / 2.0 - at[0] as f32).abs() < 40.0, "above its icon");
            }
        }
    }

    #[test]
    fn three_quick_clicks_end_open_and_a_gone_window_takes_its_card_along() {
        let (mut rig, at) = open(4, 1.0, true);
        let over = rig.glass.docks[0].base.layer.over;
        rig.run(50, at);
        rig.click(over, at);
        assert!(!rig.glass.docks[0].cards_open(), "the second click closes");
        rig.run(50, at);
        let half = rig.glass.docks[0].cards[0].grow.look()[0];
        rig.click(over, at);
        let dock = &rig.glass.docks[0];
        assert!(dock.cards_open() && dock.cards.len() == 1, "the same panel turns round");
        assert!((dock.cards[0].grow.look()[0] - half).abs() < 0.05, "from where it was");
        invented::open(&[("App", 101, 1), ("App", 103, 1)]);
        rig.run(310, at);
        let panel = &rig.glass.docks[0].cards[0];
        assert!(panel.cards.len() == 2 && stage::now() < panel.settled, "the two move together");
        let on = panel.on_screen(panel.cards[1].at);
        let on = [(on[0] + on[2] / 2.0) as i32, (on[1] + on[3] / 2.0) as i32];
        assert_eq!(panel.hit(on), None, "a quick second click hits nothing while they move");
        rig.run(800, on);
        assert_eq!(rig.glass.docks[0].cards[0].hover.map(|h| h.card), Some(1), "the mouse that lies there counts again");
        rig.run(20, at);
        assert_eq!(rig.glass.docks[0].cards[0].cards.iter().map(|c| c.window).collect::<Vec<_>>(), [101, 103]);
        invented::open(&[("App", 103, 1)]);
        rig.run(800, at);
        assert!(rig.glass.docks[0].cards.is_empty(), "one window needs no choice");
    }

    /// A dock whose app has this real window of ours and one that is not there. The panel is open and the mouse lies on the first card.
    fn on_card(of: HWND) -> (Rig, [i32; 2]) {
        unsafe { ShowWindow(of, SW_SHOWNOACTIVATE) };
        let (mut rig, at) = open_of(&[of as isize, 102], 1.0, false);
        rig.run(300, at);
        let panel = &rig.glass.docks[0].cards[0];
        let n = panel.cards.iter().position(|c| c.window == of as isize).expect("its card");
        let [x, y, w, h] = panel.on_screen(panel.cards[n].at);
        let card = [(x + w / 2.0) as i32, (y + h / 2.0) as i32];
        rig.run(600, card);
        (rig, card)
    }

    fn card_of(rig: &Rig, of: HWND) -> &Card {
        rig.glass.docks[0].cards[0].cards.iter().find(|c| c.window == of as isize).expect("its card")
    }

    fn peeks(rig: &Rig) -> usize {
        rig.glass.docks[0].cards.first().map_or(0, |c| c.peeks.len())
    }

    #[test]
    fn a_window_that_hides_from_pictures_shows_only_its_icon() {
        let hide = |w, how| assert!(unsafe { SetWindowDisplayAffinity(w, how) } != 0);
        let of = window(0, [20100, 20100, 300, 200], "Invented secrets");
        let (mut rig, card) = on_card(of);
        assert!(card_of(&rig, of).thumb.is_some() && peeks(&rig) == 1, "an open one is shown");
        for how in [WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR] {
            hide(of, how);
            rig.run(310, card);
            assert!(card_of(&rig, of).thumb.is_none() && peeks(&rig) == 0, "hidden while the panel is open");
            rig.run(1000, card);
            assert!(rig.glass.docks[0].cards_open() && peeks(&rig) == 0);
            hide(of, WDA_NONE);
            rig.run(1000, card);
            let c = card_of(&rig, of);
            assert!(c.thumb.is_some() && peeks(&rig) == 1, "and back: {} {} {} {}", c.thumb.is_some(), peeks(&rig), c.hidden, hides(of as isize));
        }
        // Windows can be too busy to give a picture. It is asked again.
        rig.glass.docks[0].cards[0].cards.iter_mut().for_each(|c| c.thumb = None);
        rig.run(1000, card);
        assert!(card_of(&rig, of).thumb.is_some() && peeks(&rig) == 1, "a picture that did not come");
        // Between two looks: the question right before is the one that counts.
        let panel = &mut rig.glass.docks[0].cards[0];
        panel.peeks.clear();
        panel.looked = stage::now() + Duration::from_secs(60);
        hide(of, WDA_EXCLUDEFROMCAPTURE);
        rig.run(600, card);
        assert!(card_of(&rig, of).thumb.is_some() && peeks(&rig) == 0);
        drop(rig);
        let (rig, _) = on_card(of);
        assert!(card_of(&rig, of).thumb.is_none() && peeks(&rig) == 0, "hidden from the start");
        unsafe { DestroyWindow(of) };
    }

    #[test]
    fn a_card_changes_with_its_window() {
        let of = window(0, [20100, 20100, 300, 200], "Invented window");
        let (mut rig, card) = on_card(of);
        let size = |rig: &Rig| card_of(rig, of).thumb.as_ref().map(|t| t.strips[0].size);
        let before = size(&rig);
        unsafe { SetWindowPos(of, null_mut(), 0, 0, 200, 260, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) };
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(25)); // Windows tells the new size a little later
            rig.run(50, card);
        }
        assert_ne!(size(&rig), before, "the picture is the one of the new size");
        unsafe { ShowWindow(of, SW_SHOWMINNOACTIVE) };
        rig.run(1000, card);
        assert!(card_of(&rig, of).minimised && card_of(&rig, of).note.starts_with("Minimized") && peeks(&rig) == 0);
        unsafe { DestroyWindow(of) };
        rig.run(1000, card);
        assert_ne!(card_of(&rig, of).owner, [0, 0], "closed, but still in the list: no new card for it");
    }

    #[test]
    fn a_new_window_with_the_number_of_an_old_one_is_left_alone() {
        let of = window(0, [20100, 20100, 300, 200], "Invented window");
        let (mut rig, card) = on_card(of);
        let own = rig.glass.docks[0].cards[0].layer.over;
        let panel = &mut rig.glass.docks[0].cards[0];
        panel.peeks.clear();
        panel.looked = stage::now() + Duration::from_secs(60);
        panel.cards.iter_mut().find(|c| c.window == of as isize).expect("its card").owner[0] += 4;
        rig.run(600, card);
        assert_eq!(peeks(&rig), 0, "not shown");
        let panel = &rig.glass.docks[0].cards[0];
        let [x, y, w, _] = panel.on_screen(card_of(&rig, of).at);
        let cross = (0..w as i32).flat_map(|a| (0..40).map(move |b| [x as i32 + a, y as i32 + b])).find(|at| panel.hit(*at).is_some_and(|h| h.cross)).expect("the cross");
        rig.run(100, cross);
        rig.click(own, cross);
        let mut m: MSG = unsafe { zeroed() };
        assert_eq!(unsafe { PeekMessageW(&mut m, of, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE) }, 0, "not closed");
        rig.glass.docks[0].cards[0].looked = stage::now();
        rig.run(1000, card);
        assert!(peeks(&rig) == 1, "the next look makes its own card");
        rig.run(100, cross);
        rig.click(own, cross);
        assert_ne!(unsafe { PeekMessageW(&mut m, of, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE) }, 0, "its own cross closes it");
        unsafe { DestroyWindow(of) };
    }

    #[test]
    fn without_the_mouse_the_panel_closes() {
        let of = window(0, [20100, 20100, 300, 200], "Invented window");
        let (mut rig, _) = on_card(of);
        let away = rig.away(0);
        rig.run(150, away);
        assert!(rig.glass.docks[0].cards_open(), "a short way out does nothing");
        rig.run(60, away);
        assert!(!rig.glass.docks[0].cards_open());
        rig.run(600, away);
        assert_eq!(rig.glass.docks.iter().map(|d| d.cards.len()).sum::<usize>(), 0);
        unsafe { DestroyWindow(of) };
    }

    #[test]
    fn a_panel_opened_without_the_mouse_stays_until_it_is_told() {
        for end in ["Esc", "elsewhere"] {
            let (mut rig, at) = open(3, 1.0, true);
            rig.click(rig.glass.docks[0].base.layer.over, at);
            rig.run(400, at);
            let dock = &mut rig.glass.docks[0];
            assert!(dock.cards.is_empty());
            let i = dock.items.iter().position(|i| i.name == "App").expect("the app");
            let item = dock.items[i].clone();
            dock.show_windows(Some(i), &item);
            let away = rig.away(0);
            rig.run(5000, away);
            assert!(rig.glass.docks[0].cards_open(), "{end}");
            crate::glass::pinned::tests::script(|s| s.keys = Some(vec![if end == "Esc" { VK_ESCAPE } else { VK_LBUTTON }]));
            rig.step(10, away);
            assert!(!rig.glass.docks[0].cards_open(), "{end}");
        }
    }

    #[test]
    fn a_panel_on_another_screen_is_the_only_one() {
        let mut rig = Rig::new(1.0, true);
        invented::open(&(0..4).map(|n| ("App", 101 + n, 1 + n / 2)).collect::<Vec<_>>());
        for n in [0, 1] {
            let [x, .., y] = rig.s[n].area;
            rig.run(1000, [x + 500, y - 1]);
            // Called, not clicked: a click elsewhere alone would close the first one.
            let dock = rig.glass.docks.iter_mut().find(|d| d.screen.id == rig.s[n].id).expect("a dock");
            dock.shows.on = true;
            let i = dock.items.iter().position(|i| i.name == "App").expect("the app");
            let item = dock.items[i].clone();
            dock.show_windows(Some(i), &item);
            rig.step(10, [x + 500, y - 1]);
            let open = rig.glass.docks.iter().filter(|d| d.cards_open()).map(|d| d.screen.id).collect::<Vec<_>>();
            assert_eq!(open, [rig.s[n].id]);
        }
    }

    #[test]
    fn a_peek_never_stays_behind() {
        let of = window(0, [20100, 20100, 300, 200], "Invented window");
        unsafe { ShowWindow(of, SW_SHOWNOACTIVATE) };
        let now = Instant::now();
        let mut peek = Peek::new(of as isize, now).expect("a live picture");
        let own = peek.window;
        peek.fade.go_at(1.0, PEEKS, now);
        assert!(peek.step(now + PEEKS) && unsafe { IsWindowVisible(own) } != 0);
        peek.fade.go_at(0.0, FADES, now + PEEKS);
        assert!(!peek.step(now + PEEKS + FADES), "faded out");
        drop(peek);
        assert_eq!(unsafe { IsWindow(own) }, 0);
        unsafe { DestroyWindow(of) };
    }
}
