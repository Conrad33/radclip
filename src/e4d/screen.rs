//! The game's interface where it was recorded: its windows with what's in them, the chat, and clicks.
//! What isn't in a recording is left out: the minimap, the chat's own frame, and models other than items.
//!
//! Follows 3D Recorder's ReplayWidgets.java and ReplayScreen.java, and how things are drawn
//! embertide-blender's InterfacePainter.ts (see THIRD-PARTY-NOTICES.txt).

use super::assets::Assets;
use super::cache::Got;
use super::flat::{Piece, Sprite, made_sprite};
use super::json::{Json, array, flag, text, unsigned};
use super::read::plain;
use super::recording::last_by;
use super::signs::BOLD_FONT;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock};

const MAX_ROWS: usize = 25_000;
const MAX_UPDATES: usize = 150_000;
const MAX_PARTS: usize = 50_000;
const MAX_WINDOWS: usize = 512;
const MAX_CLICKS: usize = 20_000;
const MAX_LINES: usize = 4000;
const MAX_TEXT: usize = 160;
const MAX_SIDE: i32 = 16_384;
/// The most pieces in a picture, and windows in windows.
const MAX_PIECES: usize = 12_000;
const MAX_DEPTH: usize = 40;

/// The game's window when its size is fixed, and where the world is in it.
const FIXED: (i32, i32) = (765, 503);
const FIXED_VIEW: [i32; 4] = [4, 4, 512, 334];
/// The window with the chat: recordings only say where it is, and list its lines apart.
const CHAT: i32 = 162;
const CHAT_FONT: i32 = 495;
const CHAT_LINES: usize = 8;
const CHAT_LINE: i32 = 14;
const COUNT_FONT: i32 = 494;
/// Holes for the minimap and the compass, which aren't recorded.
const HOLES: [i32; 4] = [1178, 1179, 1183, 1184];

/// The kinds of parts a window has.
const LAYER: i32 = 0;
const RECTANGLE: i32 = 3;
const TEXT: i32 = 4;
const GRAPHIC: i32 = 5;
const MODEL: i32 = 6;
const TOOLTIP: i32 = 8;
const LINE: i32 = 9;

/// The tabs older recordings have the items of.
const INVENTORY: i32 = 3;
const EQUIPMENT: i32 = 4;

/// What's shown of the interface, or what there is of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    pub screen: bool,
    pub clicks: bool,
}

/// The game's window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    /// where the world is in it: left, top, width and height
    pub view: [i32; 4],
    /// parts are placed from the one they're in, not from the corner
    inner: bool,
}

#[cfg(test)]
impl Canvas {
    pub fn with(self, [w, h]: [i32; 2], view: [i32; 4]) -> Self {
        Self { w, h, view, ..self }
    }
}

/// A part of a window.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    /// its number, and that of the one it's in or -1
    number: i32,
    parent: i32,
    /// made by the game's scripts, after the others
    made: bool,
    kind: i32,
    hidden: bool,
    filled: bool,
    tiled: bool,
    shadow: bool,
    colour: i32,
    transparency: i32,
    sprite: i32,
    font: i32,
    at: [i32; 4],
    scroll: [i32; 2],
    /// which, how many, and when the number shows
    item: [i32; 3],
    flip: [i32; 2],
    /// across, down, and how far lines are apart
    align: [i32; 3],
    text: Arc<str>,
}

impl Default for Part {
    fn default() -> Self {
        Self {
            number: 0,
            parent: -1,
            made: false,
            kind: 0,
            hidden: false,
            filled: false,
            tiled: false,
            shadow: false,
            colour: 0,
            transparency: 0,
            sprite: -1,
            font: -1,
            at: [0; 4],
            scroll: [0; 2],
            item: [-1, 0, 0],
            flip: [0; 2],
            align: [0; 3],
            text: "".into(),
        }
    }
}

fn whole(v: &Json) -> Option<i32> {
    v.as_i64().and_then(|n| i32::try_from(n).ok())
}

fn set(to: &mut i32, p: &Json, key: &str) {
    *to = p.get(key).and_then(whole).unwrap_or(*to);
}

fn turn_on(to: &mut bool, p: &Json, key: &str) {
    if p.get(key).is_some() {
        *to = flag(p, key);
    }
}

fn set_all<const N: usize>(to: &mut [i32; N], p: &Json, key: &str) {
    let all = array(p, key);
    if all.len() == N {
        to.iter_mut().zip(all).for_each(|(t, v)| *t = whole(v).unwrap_or(*t));
    }
}

impl Part {
    fn change(&mut self, p: &Json, no_text: bool) {
        for (to, key) in [
            (&mut self.kind, "type"),
            (&mut self.colour, "color"),
            (&mut self.transparency, "alpha"),
            (&mut self.sprite, "sprite"),
            (&mut self.font, "font"),
        ] {
            set(to, p, key);
        }
        if !self.made {
            set(&mut self.parent, p, "parent");
            if self.parent == self.number {
                self.parent = -1;
            }
        }
        for (to, key) in
            [(&mut self.hidden, "hidden"), (&mut self.filled, "filled"), (&mut self.tiled, "tile"), (&mut self.shadow, "shadow")]
        {
            turn_on(to, p, key);
        }
        set_all(&mut self.at, p, "at");
        set_all(&mut self.scroll, p, "scroll");
        set_all(&mut self.item, p, "item");
        set_all(&mut self.flip, p, "flip");
        set_all(&mut self.align, p, "align");
        self.transparency &= 255;
        if let Some(t) = p.get("text").and_then(Json::as_str).filter(|t| !no_text && t.len() <= MAX_TEXT * 4) {
            self.text = t.into();
        }
    }

    fn shows(&self) -> bool {
        !self.hidden
            && self.transparency < 255
            && match self.kind {
                RECTANGLE | LINE => true,
                TEXT | TOOLTIP => !self.text.is_empty(),
                GRAPHIC => self.item[0] >= 0 || self.sprite >= 0 && !HOLES.contains(&self.sprite),
                MODEL => self.item[0] >= 0,
                _ => false,
            }
    }
}

type Track<T> = Vec<(f64, T)>;

fn now<T>(track: &Track<T>, t: f64) -> Option<&T> {
    last_by(track, t, |x| x.0).map(|i| &track[i].1)
}

/// A window while it's open.
#[derive(Debug, Default)]
struct Window {
    number: i32,
    /// the part it's in: a window's number and the part's, or -1
    parent: i32,
    no_text: bool,
    parts: BTreeMap<i32, Track<Option<Part>>>,
}

type Slots = Vec<(i32, i32)>;

/// All of the interface in a recording.
#[derive(Debug, Default)]
pub struct Screen {
    windows: BTreeMap<i32, Track<Option<Window>>>,
    inventory: Track<Slots>,
    equipment: Track<Slots>,
    canvases: Track<Canvas>,
    /// the tab that's open, or `None` when the interface stopped being recorded
    tabs: Track<Option<i32>>,
    chat: Track<String>,
    chat_in: Track<Option<i32>>,
    clicks: Track<([i32; 2], Canvas)>,
    /// when any of it changed
    changes: Vec<f64>,
    /// the size of the world's part of the window, by the camera
    view: (i32, i32),
    rows: usize,
    updates: usize,
    parts: usize,
    /// some of a window can be seen
    windowed: bool,
}

fn slots(p: &Json, key: &str, n: usize) -> Option<Slots> {
    let all = array(p, key);
    let one = |s: &Json| {
        let s = s.as_array().filter(|s| s.len() == 2)?;
        Some((whole(&s[0]).filter(|i| (-1..=0xffff).contains(i))?, unsigned(s.get(1), i32::MAX)?))
    };
    all.iter().map(one).collect::<Option<Slots>>().filter(|s| s.len() == n)
}

impl Screen {
    /// The size of the world's part of the window, from a row of the camera's.
    pub fn seen(&mut self, w: f64, h: f64) {
        let fits = |v: f64| (1. ..=f64::from(MAX_SIDE)).contains(&v);
        if fits(w) && fits(h) {
            self.view = (w as i32, h as i32);
        }
    }

    /// How high the world's part of the window is. One too high for it to matter if that isn't known.
    pub fn view_height(&self) -> f64 {
        f64::from(if self.view.1 > 0 { self.view.1 } else { 540 })
    }

    fn canvas_of(&self, p: &Json) -> Option<Canvas> {
        let size = array(p, "canvas");
        let side = |i: usize| unsigned(size.get(i), MAX_SIDE).filter(|n| *n > 0);
        let (w, h) = (side(0)?, side(1)?);
        let free = if p.get("resizable").is_some() { flag(p, "resizable") } else { self.view != (FIXED_VIEW[2], FIXED_VIEW[3]) };
        Some(Canvas { w, h, view: if free { [0, 0, w, h] } else { FIXED_VIEW }, inner: flag(p, "rel") })
    }

    /// The window's size, for recordings that don't say.
    fn usual(&self) -> Canvas {
        let (w, h) = (FIXED.0.max(self.view.0), FIXED.1.max(self.view.1));
        let fixed = self.view == (FIXED_VIEW[2], FIXED_VIEW[3]);
        Canvas { w, h, view: if fixed { FIXED_VIEW } else { [0, 0, w, h] }, inner: false }
    }

    /// Reads one of its rows. What makes no sense is left out.
    pub fn read(&mut self, kind: &str, t: f64, p: &Json) {
        match kind {
            "osrs.click" => {
                let at = array(p, "at");
                let place = |i: usize| unsigned(at.get(i), MAX_SIDE);
                let canvas = self.canvas_of(p).or(now(&self.canvases, t).copied()).unwrap_or(self.usual());
                if let (Some(x), Some(y), true) = (place(0), place(1), self.clicks.len() < MAX_CLICKS)
                    && x < canvas.w
                    && y < canvas.h
                {
                    self.clicks.push((t, ([x, y], canvas)));
                }
                return;
            }
            "osrs.inventory" | "osrs.equipment" => {
                let (track, key, n) =
                    if kind == "osrs.inventory" { (&mut self.inventory, "items", 28) } else { (&mut self.equipment, "slots", 14) };
                let Some(s) = slots(p, key, n).filter(|_| track.len() < 12_000) else { return };
                track.push((t, s));
            }
            "osrs.interface" => self.tabs.push((t, (!flag(p, "closed")).then(|| unsigned(p.get("panel"), 255).unwrap_or(-1)))),
            "osrs.chatbox" => {
                let (name, words) = (text(p, "name", ""), text(p, "text", ""));
                if self.chat.len() >= MAX_LINES || words.is_empty() || words.len() > 2000 {
                    return;
                }
                // what someone says in a window can start with their name
                let words = plain(&words.replacen('|', ": ", usize::from(name.is_empty())));
                self.chat.push((t, if name.is_empty() { words } else { format!("{}: {words}", plain(name)) }));
            }
            "osrs.widgets" if p.get("canvas").is_some() => {
                let Some(c) = self.canvas_of(p) else { return };
                self.canvases.push((t, c));
            }
            "osrs.widgets" => self.window(t, p),
            _ => return,
        }
        if self.changes.last() != Some(&t) {
            self.changes.push(t);
        }
    }

    fn window(&mut self, t: f64, p: &Json) {
        let Some(number) = unsigned(p.get("group"), 32_767) else { return };
        self.rows += 1;
        if self.rows > MAX_ROWS || self.windows.len() >= MAX_WINDOWS && !self.windows.contains_key(&number) {
            return;
        }
        let parent = p.get("parent").and_then(whole).unwrap_or(-1);
        let track = self.windows.entry(number).or_default();
        let withheld = flag(p, "withheld");
        if number == CHAT && (withheld || flag(p, "closed")) {
            self.chat_in.push((t, withheld.then_some(parent)));
        }
        if withheld || flag(p, "closed") {
            track.push((t, None));
            return;
        }
        if flag(p, "whole") {
            track.push((t, Some(Window { number, parent, no_text: flag(p, "no_text"), ..Window::default() })));
        }
        let Some((_, Some(w))) = track.last_mut() else { return };
        for u in array(p, "c").iter().take(256) {
            self.updates += 1;
            if self.updates > MAX_UPDATES {
                return;
            }
            let (Some(k), made) = (unsigned(u.get("k"), 1499), unsigned(u.get("d"), 4094)) else { continue };
            if u.get("d").is_some() && made.is_none() {
                continue;
            }
            let key = k << 12 | made.map_or(0, |d| d + 1);
            let was = w.parts.get(&key).and_then(|x| x.last()).and_then(|x| x.1.as_ref());
            if flag(u, "gone") {
                if was.is_some() {
                    w.parts.entry(key).or_default().push((t, None));
                }
                continue;
            }
            // a new kind of part starts afresh
            let fresh = u.get("type").is_some();
            let mut part = match was.filter(|_| !fresh) {
                Some(p) => p.clone(),
                None if fresh => Part { number: k, made: made.is_some(), parent: if made.is_some() { k } else { -1 }, ..Part::default() },
                None => continue,
            };
            if !w.parts.contains_key(&key) {
                self.parts += 1;
                if self.parts > MAX_PARTS || w.parts.len() >= 4096 {
                    return;
                }
            }
            part.change(u, w.no_text);
            self.windowed |= part.shows();
            w.parts.entry(key).or_default().push((t, Some(part)));
        }
    }

    /// What there is to show.
    pub fn has(&self) -> Show {
        let screen = self.windowed || !self.inventory.is_empty() || !self.equipment.is_empty() || !self.chat.is_empty();
        Show { screen, clicks: !self.clicks.is_empty() }
    }

    /// Whether the game's own windows are there at a time, with what they say about it.
    pub fn windowed(&self, t: f64) -> bool {
        self.windowed && !matches!(now(&self.tabs, t), Some(None))
    }

    pub fn canvas(&self, t: f64) -> Canvas {
        now(&self.canvases, t).copied().unwrap_or(self.usual())
    }

    /// Which of its states it's in at a time.
    pub fn state(&self, t: f64) -> Option<usize> {
        last_by(&self.changes, t, |c| *c).filter(|_| !matches!(now(&self.tabs, t), Some(None)))
    }

    /// Rings around where clicks were, for a moment after each.
    pub fn rings(&self, t: f64) -> Vec<Piece> {
        /// Rings from the smallest to the largest, black with a yellow line in it, and a dot in the middle.
        static RINGS: LazyLock<Vec<Arc<Sprite>>> = LazyLock::new(|| (5..=11).map(ring).collect());
        const SHOWN: f64 = 0.4;
        let to = self.canvas(t);
        let last = last_by(&self.clicks, t, |c| c.0).map_or(0, |i| i + 1);
        let new = self.clicks[..last].iter().rev().take(8).take_while(|c| t < c.0 + SHOWN);
        new.map(|(at, ([x, y], from))| {
            let s = &RINGS[(((t - at) * 16.) as usize).min(RINGS.len() - 1)];
            // the window may have been resized since
            let (x, y) = (x * to.w / from.w, y * to.h / from.h);
            Piece::new(s, x - s.size.0 / 2, y - s.size.1 / 2)
        })
        .collect()
    }

    /// Everything but the clicks, in the window's own dots, and whether something isn't here yet.
    pub fn pieces(&self, assets: &mut Assets, t: f64) -> (Vec<Piece>, bool) {
        let canvas = self.canvas(t);
        let clip = [0, 0, canvas.w, canvas.h];
        let mut d = Drawing { screen: self, assets, t, inner: canvas.inner, inside: HashMap::new(), out: vec![], later: false };
        for w in self.windows.values().filter_map(|w| now(w, t)?.as_ref()) {
            d.inside.entry(w.parent).or_default().push(w);
        }
        if self.windowed(t) {
            d.windows(-1, [0, 0], clip, 0);
        } else {
            d.side(canvas);
            // where the chat is in most layouts
            d.chat([0, canvas.h - 165, 519, 142], clip);
        }
        (d.out, d.later)
    }
}

fn ring(radius: i32) -> Arc<Sprite> {
    let side = 28;
    let dot = |i: i32| {
        let far = f64::from(i % side - 14).hypot(f64::from(i / side - 14));
        let off = (far - f64::from(radius)).abs();
        if off <= 1. || far <= 2. {
            [255, 200, 65, 255]
        } else if off <= 2. {
            [0, 0, 0, 255]
        } else {
            [0; 4]
        }
    };
    Arc::new(made_sprite(side, side, (0..side * side).map(dot).collect()))
}

fn meet(a: [i32; 4], b: [i32; 4]) -> Option<[i32; 4]> {
    let m = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (m[0] < m[2] && m[1] < m[3]).then_some(m)
}

struct Drawing<'a> {
    screen: &'a Screen,
    assets: &'a mut Assets,
    t: f64,
    inner: bool,
    /// open windows by the part they're in
    inside: HashMap<i32, Vec<&'a Window>>,
    out: Vec<Piece>,
    later: bool,
}

impl<'a> Drawing<'a> {
    fn have<T>(&mut self, got: Got<T>) -> Option<T> {
        self.later |= matches!(got, Got::Later);
        got.here()
    }

    /// The windows in a part.
    fn windows(&mut self, part: i32, from: [i32; 2], clip: [i32; 4], depth: usize) {
        for w in self.inside.remove(&part).unwrap_or_default() {
            let mut within: HashMap<i32, Vec<&'a Part>> = HashMap::new();
            for p in w.parts.values().filter_map(|p| now(p, self.t)?.as_ref()).filter(|p| !p.hidden) {
                within.entry(p.parent).or_default().push(p);
            }
            // those made by scripts come after the others
            for l in within.values_mut() {
                l.sort_by_key(|p| p.made);
            }
            self.parts(w.number, &mut within, -1, from, clip, depth);
        }
    }

    fn parts(&mut self, window: i32, within: &mut HashMap<i32, Vec<&'a Part>>, parent: i32, from: [i32; 2], clip: [i32; 4], depth: usize) {
        for p in within.remove(&parent).unwrap_or_default() {
            let from = if self.inner { from } else { [0; 2] };
            let [x, y, mut w, mut h] = p.at;
            if p.kind == LINE {
                (w, h) = (w.max(1), h.max(1));
            }
            let fits = |v: i32| (1..=MAX_SIDE).contains(&v);
            let near = |v: i32| v.abs() <= MAX_SIDE;
            if !fits(w) || !fits(h) || !near(x) || !near(y) || self.out.len() > MAX_PIECES {
                continue;
            }
            let (x, y) = (from[0].saturating_add(x), from[1].saturating_add(y));
            let bounds = [x, y, x.saturating_add(w), y.saturating_add(h)];
            let Some(inside) = meet(bounds, clip) else { continue };
            if p.kind == LAYER && !p.made {
                if depth < MAX_DEPTH {
                    let to = [x.saturating_sub(p.scroll[0]), y.saturating_sub(p.scroll[1])];
                    self.parts(window, within, p.number, to, inside, depth + 1);
                    let number = window << 16 | p.number;
                    if now(&self.screen.chat_in, self.t) == Some(&Some(number)) {
                        self.chat([x, y, w, h], inside);
                    }
                    self.windows(number, [x, y], inside, depth + 1);
                }
            } else if p.shows() {
                let first = self.out.len();
                self.part(p, [x, y, w, h]);
                let opacity = 255 - p.transparency as u8;
                for piece in &mut self.out[first..] {
                    piece.colour[3] = opacity;
                    piece.clip = Some(inside.map(|v| v as f32));
                }
            }
        }
    }

    fn part(&mut self, p: &Part, [x, y, w, h]: [i32; 4]) {
        match p.kind {
            RECTANGLE if p.filled => self.out.push(Piece::area(x, y, w, h, p.colour)),
            RECTANGLE => {
                let sides =
                    [(x, y, w, 1), (x, y + h - 1, w, (h - 1).min(1)), (x, y + 1, 1, h - 2), (x + w - 1, y + 1, (w - 1).min(1), h - 2)];
                self.out.extend(sides.into_iter().filter(|s| s.2 > 0 && s.3 > 0).map(|(x, y, w, h)| Piece::area(x, y, w, h, p.colour)));
            }
            LINE => {
                let steps = w.max(h).min(2048);
                let along = |v: i32, i: i32| v * i / steps;
                if w == 1 || h == 1 {
                    self.out.push(Piece::area(x, y, w, h, p.colour));
                } else {
                    self.out.extend((0..steps).map(|i| Piece::area(x + along(w, i), y + along(h, i), 1, 1, p.colour)));
                }
            }
            TEXT | TOOLTIP => {
                let font = self.assets.font(p.font);
                if let Some(f) = self.have(font) {
                    f.paragraph(&mut self.out, &p.text, [x, y, w, h], p.align, p.colour, p.shadow);
                }
            }
            _ if p.item[0] >= 0 => self.item(p.item, [x, y, w, h]),
            _ => {
                let sprite = self.assets.flipped(p.sprite, p.flip[0] == 1, p.flip[1] == 1);
                let Some(s) = self.have(sprite).filter(|s| s.size.0 > 0 && s.size.1 > 0) else { return };
                if !p.tiled {
                    self.out.push(stretched(&s, [x, y, w, h]));
                    return;
                }
                for y in (y..y + h).step_by(s.size.1 as usize) {
                    for x in (x..x + w).step_by(s.size.0 as usize) {
                        if self.out.len() > MAX_PIECES {
                            return;
                        }
                        self.out.push(Piece::new(&s, x, y));
                    }
                }
            }
        }
    }

    /// An item, and how many there are.
    fn item(&mut self, [id, count, numbers]: [i32; 3], at: [i32; 4]) {
        let icon = self.assets.icon(id, count.max(1));
        let Some((icon, stacks)) = self.have(icon) else { return };
        self.out.push(stretched(&icon, at));
        let shown = numbers == 1 || numbers == 2 && (count != 1 || stacks);
        let font = self.assets.font(COUNT_FONT);
        if let Some(f) = self.have(font).filter(|_| shown) {
            let (text, colour) = amount(count);
            f.write(&mut self.out, &text, at[0], at[1] + 9, colour, true);
        }
    }

    /// The last lines of the chat, from the bottom up. Its frame and tabs aren't recorded.
    fn chat(&mut self, [x, y, w, h]: [i32; 4], clip: [i32; 4]) {
        let last = last_by(&self.screen.chat, self.t, |l| l.0).map_or(0, |i| i + 1);
        let font = self.assets.font(CHAT_FONT);
        let Some(f) = self.have(font).filter(|_| last > 0) else { return };
        let most = CHAT_LINES.min((h - 8).max(0) as usize / CHAT_LINE as usize);
        let mut lines = vec![];
        for (_, l) in self.screen.chat[..last].iter().rev() {
            if lines.len() >= most {
                break;
            }
            lines.extend(f.lines(l, w - 12).into_iter().rev());
        }
        lines.truncate(most);
        let first = self.out.len();
        let high = lines.len() as i32 * CHAT_LINE + 8;
        let mut back = Piece::area(x, y + h - high, w, high, 0);
        back.colour[3] = 120;
        self.out.push(back);
        for (i, l) in lines.iter().enumerate() {
            f.line(&mut self.out, l, x + 6, y + h - 8 - i as i32 * CHAT_LINE, 0xff_ffff, true, 0.);
        }
        for p in &mut self.out[first..] {
            p.clip = Some(clip.map(|v| v as f32));
        }
    }

    /// Older recordings only have the items in a tab at the side.
    fn side(&mut self, canvas: Canvas) {
        let tab = now(&self.screen.tabs, self.t).copied().flatten();
        let (worn, held) = (now(&self.screen.equipment, self.t), now(&self.screen.inventory, self.t));
        let (name, slots) = match tab.unwrap_or(if held.is_some() { INVENTORY } else { EQUIPMENT }) {
            INVENTORY => ("Inventory", held),
            EQUIPMENT => ("Equipment", worn),
            _ => return,
        };
        let Some(slots) = slots else { return };
        let (x, y) = (canvas.w - 200, canvas.h - 296);
        let mut back = Piece::area(x, y, 194, 288, 0x2b_251f);
        back.colour[3] = 230;
        self.out.push(back);
        let font = self.assets.font(BOLD_FONT);
        if let Some(f) = self.have(font) {
            f.write(&mut self.out, name, x + 14, y + 20, 0xff_c85c, true);
        }
        for (i, (id, count)) in (0..).zip(slots) {
            let at = [x + 16 + i % 4 * 42, y + 30 + i / 4 * 36, 36, 32];
            self.out.push(Piece::area(at[0], at[1], at[2], at[3], 0x5c_5041));
            if *id >= 0 {
                self.item([*id, *count, 2], at);
            }
        }
    }
}

/// A sprite as large as what it's for.
fn stretched(s: &Arc<Sprite>, [x, y, w, h]: [i32; 4]) -> Piece {
    Piece { stretch: [w as f32 / s.size.0 as f32, h as f32 / s.size.1 as f32], ..Piece::new(s, x, y) }
}

/// How the game writes how many there are of an item, and its colour.
fn amount(n: i32) -> (String, i32) {
    match n {
        10_000_000.. => (format!("{}M", n / 1_000_000), 0x00_ff80),
        100_000.. => (format!("{}K", n / 1000), 0xff_ffff),
        _ => (n.to_string(), 0xff_ff00),
    }
}

#[cfg(test)]
mod tests {
    use super::super::cache::tests::{Fake, later};
    use super::super::cache::{Cache, FONTS, SPRITES};
    use super::super::flat::tests::file;
    use super::*;
    use serde_json::json;

    fn assets() -> Assets {
        let mut fake = Fake::default();
        let letters = file(256, 2, 2, [255; 3]);
        let sizes = [vec![4; 256], vec![9]].concat();
        let fonts = [494u16, 495, 496];
        let one = [&sizes[..]];
        fake.add(FONTS, &fonts.map(|f| (f, &one[..])));
        let sprite = file(1, 10, 10, [1, 2, 3]);
        fake.add(SPRITES, &[(5, &[&sprite]), (494, &[&letters]), (495, &[&letters]), (496, &[&letters])]);
        let mut c = Cache::new(fake);
        c.wait = later();
        Assets::new(c)
    }

    fn window(more: &Json) -> Json {
        let mut p = json!({"group": 548, "whole": true, "parent": -1, "mode": 0});
        p["c"] = more.clone();
        p
    }

    #[test]
    fn windows_are_drawn_as_they_were_at_a_time() {
        let mut s = Screen::default();
        s.read("osrs.widgets", 1., &json!({"canvas": [765, 503], "resizable": false, "rel": true}));
        s.read(
            "osrs.widgets",
            1.,
            &window(&json!([
                {"k": 0, "type": 0, "at": [100, 50, 200, 100], "scroll": [0, 10]},
                {"k": 1, "type": 3, "parent": 0, "at": [5, 10, 20, 20], "color": 0xff0000, "filled": true, "alpha": 55},
                {"k": 2, "type": 5, "parent": 0, "at": [190, 20, 20, 10], "sprite": 5},
                {"k": 0, "d": 0, "type": 4, "at": [0, 20, 100, 20], "font": 495, "text": "a<br>b", "color": 255},
                {"k": 3, "type": 5, "at": [0, 0, 9, 9], "sprite": 1178},
            ])),
        );
        s.read("osrs.widgets", 2., &json!({"group": 548, "c": [{"k": 1, "hidden": true}, {"k": 2, "gone": true}]}));
        s.read(
            "osrs.widgets",
            2.5,
            &json!({"group": 7, "whole": true, "parent": 548 << 16, "c": [{"k": 0, "type": 3, "at": [1, 1, 5, 5]}]}),
        );
        s.read("osrs.widgets", 3., &json!({"group": 548, "closed": true}));
        assert_eq!(s.has(), Show { screen: true, clicks: false });
        assert_eq!((s.canvas(1.).view, s.state(0.5), s.state(2.2)), (FIXED_VIEW, None, Some(1)));
        let mut a = assets();
        let mut at = |t| {
            let (all, later) = s.pieces(&mut a, t);
            assert!(!later);
            all
        };
        let first = at(1.);
        // the red box, the sprite cut off by the layer, and two letters
        assert_eq!(first.len(), 4);
        assert_eq!((first[0].at, first[0].stretch, first[0].colour), ([105., 50.], [20., 20.], [255, 0, 0, 200]));
        assert_eq!((first[1].stretch, first[1].shown().unwrap()[0]), ([2., 1.], [290., 60., 300., 70.]));
        assert!(first[3].at[1] > first[2].at[1]);
        assert_eq!((at(2.).len(), at(2.6).len(), at(3.).len()), (2, 6, 0));
        assert!(at(2.6)[2].at == [101., 51.], "a window in a layer doesn't scroll with it");
    }

    #[test]
    fn chat_is_where_its_window_is() {
        let mut s = Screen::default();
        s.read("osrs.widgets", 1., &json!({"canvas": [800, 600], "resizable": true, "rel": true}));
        s.read(
            "osrs.widgets",
            1.,
            &window(&json!([{"k": 9, "type": 0, "at": [0, 400, 519, 165]}, {"k": 10, "type": 3, "at": [0, 0, 1, 1]}])),
        );
        s.read("osrs.widgets", 1., &json!({"group": 162, "whole": true, "withheld": true, "parent": 548 << 16 | 9}));
        s.read("osrs.chatbox", 1.5, &json!({"kind": "npc", "name": null, "text": "Bob|Hi"}));
        s.read("osrs.chatbox", 1.6, &json!({"kind": "game", "text": "<col=ff0000>Done</col>"}));
        assert_eq!((&s.chat[0].1[..], &s.chat[1].1[..]), ("Bob: Hi", "Done"));
        let mut a = assets();
        assert_eq!(s.pieces(&mut a, 1.).0.len(), 1, "nothing was said yet");
        let (all, _) = s.pieces(&mut a, 2.);
        let back = all[0].shown().unwrap()[0];
        assert_eq!(back, [0., 565. - 36., 519., 565.]);
        assert_eq!(s.canvas(1.).view, [0, 0, 800, 600]);
        s.read("osrs.interface", 3., &json!({"closed": true}));
        assert_eq!(s.state(3.), None);
    }

    #[test]
    fn clicks_show_for_a_moment_wherever_the_window_is() {
        let mut s = Screen::default();
        s.seen(512., 334.);
        s.read("osrs.click", 1., &json!({"at": [100, 50], "canvas": [765, 503]}));
        s.read("osrs.click", 1.1, &json!({"at": [765, 50], "canvas": [765, 503]}));
        s.read("osrs.click", 1.1, &json!({"option": "Walk"}));
        assert_eq!(s.has(), Show { screen: false, clicks: true });
        assert_eq!(s.canvas(0.).view, FIXED_VIEW);
        let at = |t| s.rings(t).iter().map(|p| p.at).collect::<Vec<_>>();
        assert_eq!((at(0.9), at(1.), at(1.39).len(), at(1.41).len()), (vec![], vec![[86., 36.]], 1, 0));
    }

    #[test]
    fn older_recordings_show_the_open_tab() {
        let mut s = Screen::default();
        let mut items = vec![json!([-1, 0]); 28];
        s.read("osrs.inventory", 1., &json!({"items": items}));
        items.pop();
        s.read("osrs.inventory", 2., &json!({"items": items}));
        assert_eq!(s.inventory.len(), 1);
        let mut a = assets();
        assert_eq!(s.pieces(&mut a, 1.).0.len(), 1 + "Inventory".len() * 2 + 28);
        s.read("osrs.interface", 3., &json!({"panel": 6}));
        assert!(s.pieces(&mut a, 3.).0.is_empty());
    }

    #[test]
    fn nonsense_is_left_out() {
        let mut s = Screen::default();
        for p in [json!(null), json!({"group": -1}), json!({"group": 5, "c": [{"k": 1}]}), json!({"canvas": [0, 5]}), json!({"canvas": 1})]
        {
            s.read("osrs.widgets", 1., &p);
        }
        // parts that are in each other
        s.read("osrs.widgets", 1., &window(&json!([
            {"k": 1, "type": 0, "parent": 2, "at": [0, 0, 9, 9]}, {"k": 2, "type": 0, "parent": 1, "at": [0, 0, 9, 9]},
            {"k": 3, "type": 0, "at": [2_147_483_647, -2_147_483_648i64, 9, 9]}, {"k": 9999, "type": 3}, {"k": 4, "type": 3, "at": ["a", 1, 5]},
        ])));
        s.read("osrs.widgets", 1., &json!({"group": 548, "whole": true, "parent": 548 << 16, "c": []}));
        assert!(s.pieces(&mut assets(), 2.).0.is_empty());
        assert_eq!([amount(5).0, amount(99_999).0, amount(100_000).0, amount(12_000_000).0], ["5", "99999", "100K", "12M"]);
    }
}
