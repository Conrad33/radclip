//! The game's interface where it was recorded: its windows with what's in them, the chat, and clicks.
//! Recordings only say where the minimap (`minimap.rs`) and the chat are, so how those look is known here.
//! What isn't in a recording is left out, such as models other than items.
//!
//! Follows 3D Recorder's ReplayWidgets.java and ReplayScreen.java, and how things are drawn
//! embertide-blender's InterfacePainter.ts (see THIRD-PARTY-NOTICES.txt).

use super::assets::Assets;
use super::cache::{Got, here};
use super::flat::{Piece, Sprite, made_sprite};
use super::json::{Json, array, flag, text, unsigned};
use super::layout::moved;
use super::recording::last_by;
use super::signs::BOLD_FONT;
use std::collections::{BTreeMap, HashMap, HashSet};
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
const CHAT_LINE: i32 = 14;
const SMALL_FONT: i32 = 494;
/// The line over what's being typed.
const CHAT_RULE: i32 = 0x80_7660;
/// Its background, the bar along its bottom, and that bar's buttons with where they start.
const CHAT_BACK: i32 = 1017;
const CHAT_BAR: (i32, i32) = (1018, 23);
const CHAT_TAB: (i32, i32) = (3051, 56);
const CHAT_REPORT: (i32, i32) = (3057, 79);
const CHAT_TABS: [(i32, &str); 7] = [
    (3, "All"),
    (65, "Game<br> "),
    (127, "Public<br> "),
    (189, "Private<br> "),
    (251, "Channel<br> "),
    (313, "Clan<br> "),
    (375, "Trade<br> "),
];
/// The sprites that are holes for the minimap and the compass.
const MAP_HOLES: [i32; 2] = [1178, 1183];
const COMPASS_HOLES: [i32; 2] = [1179, 1184];
/// The crosses clicks in the world leave: four pictures for walking, and four for the rest.
const CROSSES: i32 = 299;
const CROSS_TIME: f64 = 0.1;
/// How many dots a tile takes on the minimap, if a recording doesn't say.
const MAP_ZOOM: f64 = 4.;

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

/// What's shown of a recording, or what there is of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    pub screen: bool,
    pub clicks: bool,
    /// shown where the game shows them
    pub roofs: bool,
    /// the tile the player is on for the game's server, as RuneLite's Tile Indicators plugin marks it
    pub tile: bool,
}

impl Default for Show {
    fn default() -> Self {
        Self { screen: true, clicks: true, roofs: true, tile: false }
    }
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

/// The game's window on a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// the window, larger than it was if there's room beside or below it
    pub canvas: Canvas,
    /// how high the world's part of it was, which is what the game's zoom is for
    pub high: i32,
    /// how large its dots are, and where its corner is
    pub scale: f32,
    pub at: [f32; 2],
}

impl Canvas {
    /// The window as large as fits on a picture. One that can change size takes all of the picture, as if
    /// it had been that shape, and one that can't is in the middle.
    fn fit(self, (w, h): (u32, u32), grows: bool) -> Fit {
        let (w, h, cw, ch) = (w as f32, h as f32, self.w as f32, self.h as f32);
        let scale = (w / cw).min(h / ch);
        let (canvas, at) = if grows {
            let long = |v: f32, least: i32| ((v / scale + 0.01) as i32).clamp(least, MAX_SIDE);
            let (w, h) = (long(w, self.w), long(h, self.h));
            (Self { w, h, view: [0, 0, w, h], ..self }, [0.; 2])
        } else {
            (self, [((w - cw * scale) / 2.).round(), ((h - ch * scale) / 2.).round()])
        };
        Fit { canvas, high: self.view[3], scale, at }
    }

    /// The middle of the world's part.
    fn middle(&self) -> [f64; 2] {
        let [x, y, w, h] = self.view.map(f64::from);
        [x + w / 2., y + h / 2.]
    }
}

/// A hole in the interface that something shows through.
pub struct Hole {
    /// the compass rather than the minimap
    pub compass: bool,
    /// its sprite, and which piece it's under
    pub piece: Piece,
    pub under: usize,
}

/// The interface as it's drawn.
#[derive(Default)]
pub struct Drawn {
    pub pieces: Vec<Piece>,
    pub holes: Vec<Hole>,
    /// something isn't here yet
    pub later: bool,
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

    /// Whether it's a hole, and if so for the compass rather than the minimap.
    fn hole(&self) -> Option<bool> {
        let compass = COMPASS_HOLES.contains(&self.sprite);
        (self.kind == GRAPHIC && self.item[0] < 0 && (compass || MAP_HOLES.contains(&self.sprite))).then_some(compass)
    }

    fn shows(&self) -> bool {
        !self.hidden
            && self.transparency < 255
            && match self.kind {
                RECTANGLE | LINE => true,
                TEXT | TOOLTIP => !self.text.is_empty(),
                GRAPHIC => self.item[0] >= 0 || self.sprite >= 0 && self.hole().is_none(),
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

/// What all of the interface is drawn with.
#[derive(Default)]
pub struct Uses {
    pub sprites: HashSet<i32>,
    pub fonts: HashSet<i32>,
    /// items and how many
    pub items: HashSet<(i32, i32)>,
    /// windows whose parts can move in a picture of another shape
    pub windows: HashSet<i32>,
    pub map: bool,
    pub compass: bool,
}

type Slots = Vec<(i32, i32)>;

/// A line of the chat: whose it is, if the game puts that before it, and what it says.
#[derive(Debug, PartialEq)]
struct Said {
    who: String,
    words: String,
}

impl Said {
    /// As the game's script 84 has them, in the colours of its usual chat.
    fn new(p: &Json) -> Self {
        let (name, words) = (text(p, "name", ""), text(p, "text", ""));
        // some kinds have something before a bar: who says it, or what a click on the line is for
        let split = || words.split_once('|').unwrap_or(("", words));
        let (who, words, colour) = match (text(p, "type", ""), text(p, "kind", "")) {
            ("dialog", _) => (split().0, split().1, "004a23"),
            ("npc_say", _) => (split().0, split().1, "0000ff"),
            ("didyouknow", _) => ("", words, "006600"),
            ("gamemessage" | "levelupmessage", _) => ("", split().1, ""),
            (_, "own") => ("", words, "0000ff"),
            _ => ("", words, ""),
        };
        let who = if who.is_empty() { name } else { who };
        let words = if colour.is_empty() { words.into() } else { format!("<col={colour}>{words}") };
        let who = if who.is_empty() { String::new() } else { format!("{who}:") };
        Self { who, words }
    }
}

/// A click the game leaves a cross at.
#[derive(Debug)]
struct Click {
    at: [i32; 2],
    canvas: Canvas,
    walk: bool,
}

/// A click the game shows nothing for: on what's in its windows.
#[derive(Debug)]
struct Press {
    at: [i32; 2],
    canvas: Canvas,
    /// the window it was in, if that's known
    window: Option<i32>,
}

/// How long the ring around such a click shows, and in how many pictures.
const RING_TIME: f64 = 0.4;
const RINGS: usize = 8;
/// How many of its dots make one of the interface's, and how many of those it's wide.
const FINE: i32 = 4;
const RING: i32 = 18;

/// The pictures of the ring, each with its opacity. It gets smaller, and is yellow with a dark edge.
static RING_PICTURES: LazyLock<[(Arc<Sprite>, u8); RINGS]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let left = 1. - (i as f64 + 0.5) / RINGS as f64;
        let radius = 2.5 + 4. * left;
        let side = RING * FINE;
        let place = |v: i32| (f64::from(v) + 0.5) / f64::from(FINE) - f64::from(RING) / 2.;
        let dot = |j: i32| {
            let off = (place(j % side).hypot(place(j / side)) - radius).abs();
            let line = |wide: f64| (wide / 2. + 0.5 - off).clamp(0., 1.);
            let (yellow, black) = (line(1.5), line(3.) * 0.85);
            let all = yellow + black * (1. - yellow);
            let light = if all > 0. { (255. * yellow / all).round() as u8 } else { 0 };
            [light, light, 0, (255. * all).round() as u8]
        };
        let sprite = made_sprite(side, side, (0..side * side).map(dot).collect());
        (Arc::new(sprite), (255. * (0.35 + left).min(1.)).round() as u8)
    })
});

/// Whether the game leaves a cross where something was clicked, and if so whether it's the one for walking.
/// It leaves none for what's in its windows.
fn cross(action: &str) -> Option<bool> {
    const WORLD: [&str; 4] = ["game_object", "npc", "player", "ground_item"];
    let used_on = |a: &str| WORLD.contains(&a);
    let world = action.strip_suffix("_option").is_some_and(|a| WORLD.iter().any(|w| a.starts_with(w)))
        || action.strip_prefix("item_use_on_").is_some_and(used_on)
        || action.strip_prefix("widget_target_on_").is_some_and(used_on)
        || ["examine_object", "examine_npc", "examine_item_ground"].contains(&action);
    (world || action == "walk").then_some(!world)
}

/// All of the interface in a recording.
#[derive(Debug, Default)]
pub struct Screen {
    windows: BTreeMap<i32, Track<Option<Window>>>,
    inventory: Track<Slots>,
    equipment: Track<Slots>,
    canvases: Track<Canvas>,
    /// the tab that's open, or `None` when the interface stopped being recorded
    tabs: Track<Option<i32>>,
    chat: Track<Said>,
    chat_in: Track<Option<i32>>,
    clicks: Track<Click>,
    presses: Track<Press>,
    zooms: Track<f64>,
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
                let (Some(x), Some(y)) = (place(0), place(1)) else { return };
                let action = text(p, "action", "");
                if x >= canvas.w || y >= canvas.h || self.clicks.len() + self.presses.len() >= MAX_CLICKS || action.is_empty() {
                    return;
                }
                let at = [x, y];
                if let Some(walk) = cross(action) {
                    self.clicks.push((t, Click { at, canvas, walk }));
                } else {
                    self.presses.push((t, Press { at, canvas, window: unsigned(p.get("group"), 32_767) }));
                }
                return;
            }
            "osrs.inventory" | "osrs.equipment" => {
                let (track, key, n) =
                    if kind == "osrs.inventory" { (&mut self.inventory, "items", 28) } else { (&mut self.equipment, "slots", 14) };
                let Some(s) = slots(p, key, n).filter(|_| track.len() < 12_000) else { return };
                track.push((t, s));
            }
            "osrs.interface" => {
                self.tabs.push((t, (!flag(p, "closed")).then(|| unsigned(p.get("panel"), 255).unwrap_or(-1))));
                let zoom = p.get("minimap_zoom").and_then(Json::as_f64).filter(|z| (1. ..=16.).contains(z));
                self.zooms.extend(zoom.map(|z| (t, z)));
            }
            "osrs.chatbox" => {
                let words = text(p, "text", "");
                if self.chat.len() >= MAX_LINES || words.is_empty() || words.len() > 2000 {
                    return;
                }
                self.chat.push((t, Said::new(p)));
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
    /// Whether there's something of the game's windows, and of clicks.
    pub fn has(&self) -> (bool, bool) {
        let screen = self.windowed || !self.inventory.is_empty() || !self.equipment.is_empty() || !self.chat.is_empty();
        (screen, !self.clicks.is_empty() || self.windowed && !self.presses.is_empty())
    }

    /// Whether the game's own windows are there at a time, with what they say about it.
    pub fn windowed(&self, t: f64) -> bool {
        self.windowed && !matches!(now(&self.tabs, t), Some(None))
    }

    pub fn canvas(&self, t: f64) -> Canvas {
        now(&self.canvases, t).copied().unwrap_or(self.usual())
    }

    /// Whether the minimap is ever shown.
    pub fn has_map(&self) -> bool {
        self.shown().any(|(_, p)| p.hole() == Some(false))
    }

    /// Everything that's shown at some time, and the windows it's in.
    fn shown(&self) -> impl Iterator<Item = (i32, &Part)> {
        let open = self.windows.values().flatten().filter_map(|w| w.1.as_ref());
        open.flat_map(|w| w.parts.values().flatten().filter_map(|p| Some((w.number, p.1.as_ref()?)))).filter(|(_, p)| !p.hidden)
    }

    /// What's needed to draw it, at any time.
    pub fn uses(&self) -> Uses {
        let mut u = Uses::default();
        if !self.clicks.is_empty() {
            u.sprites.insert(CROSSES);
        }
        for (window, p) in self.shown().filter(|_| self.windowed) {
            if !p.made {
                u.windows.insert(window);
            }
            match p.hole() {
                Some(true) => u.compass = true,
                Some(false) => u.map = true,
                None if !p.shows() => continue,
                None => {}
            }
            match p.kind {
                RECTANGLE | LINE => {}
                TEXT | TOOLTIP => _ = u.fonts.insert(p.font),
                _ if p.item[0] >= 0 => _ = u.items.insert((p.item[0], p.item[1].max(1))),
                _ => _ = u.sprites.insert(p.sprite),
            }
        }
        if !self.windowed {
            let slots = self.inventory.iter().chain(&self.equipment).flat_map(|s| &s.1);
            u.items.extend(slots.filter(|s| s.0 >= 0).map(|s| (s.0, s.1.max(1))));
            u.fonts.extend((!self.inventory.is_empty() || !self.equipment.is_empty()).then_some(BOLD_FONT));
        }
        if !u.items.is_empty() {
            u.fonts.insert(SMALL_FONT);
        }
        let chat = if self.windowed { self.chat_in.iter().any(|c| c.1.is_some()) } else { !self.chat.is_empty() };
        if chat {
            u.sprites.extend([CHAT_BACK, CHAT_BAR.0, CHAT_TAB.0, CHAT_REPORT.0]);
            u.fonts.extend([SMALL_FONT, CHAT_FONT]);
        }
        u
    }

    /// Which of its states it's in at a time.
    pub fn state(&self, t: f64) -> Option<usize> {
        last_by(&self.changes, t, |c| *c).filter(|_| !matches!(now(&self.tabs, t), Some(None)))
    }

    /// How many dots a tile takes on the minimap.
    pub fn map_zoom(&self, t: f64) -> f64 {
        now(&self.zooms, t).copied().unwrap_or(MAP_ZOOM)
    }

    /// The game's window at a time, on a picture of a size.
    pub fn fit(&self, t: f64, size: (u32, u32)) -> Fit {
        let c = self.canvas(t);
        c.fit(size, c.view == [0, 0, c.w, c.h] && (c.inner || !self.windowed))
    }

    /// The cross where the last click in the world was, for a moment after it.
    pub fn cross(&self, assets: &mut Assets, t: f64, to: &Fit) -> Got<Option<Piece>> {
        let Some((at, click)) = last_by(&self.clicks, t, |c| c.0).map(|i| &self.clicks[i]) else { return Got::Here(None) };
        // a little more, as times in recordings are rounded
        let picture = ((t - at) / CROSS_TIME + 1e-6) as usize;
        if picture > 3 {
            return Got::Here(None);
        }
        let all = here!(assets.sprites(CROSSES));
        let Some(s) = all.get(picture + if click.walk { 0 } else { 4 }) else { return Got::Never };
        // what was clicked is as far from the middle of the world's part as it was then
        let (from, middle) = (click.canvas.middle(), to.canvas.middle());
        let by = f64::from(to.high) / f64::from(click.canvas.view[3]);
        let place = |i: usize| (middle[i] + (f64::from(click.at[i]) - from[i]) * by).round() as i32;
        Got::Here(Some(Piece::new(s, place(0) - s.size.0 / 2, place(1) - s.size.1 / 2)))
    }

    /// When the last click was, and how far to the right and up of the world's middle for each of what the
    /// game's zoom is for.
    pub fn clicked(&self, t: f64) -> Option<(f64, [f64; 2])> {
        let (at, click) = &self.clicks[last_by(&self.clicks, t, |c| c.0)?];
        let (middle, high) = (click.canvas.middle(), f64::from(click.canvas.view[3]));
        Some((*at, [(f64::from(click.at[0]) - middle[0]) / high, (middle[1] - f64::from(click.at[1])) / high]))
    }

    /// The clicks in the game's windows that show at a time: which, which picture of the ring, and where
    /// `place` says it is by now. That's asked for those whose window is still open.
    pub fn rings(&self, t: f64, mut place: impl FnMut(usize) -> Option<[f64; 2]>) -> Vec<Piece> {
        let last = last_by(&self.presses, t, |p| p.0).map_or(0, |i| i + 1);
        let shows = self.presses[..last].iter().rposition(|p| t - p.0 >= RING_TIME - 1e-6).map_or(0, |i| i + 1);
        let mut out = vec![];
        for (i, (at, press)) in self.presses.iter().enumerate().take(last).skip(shows) {
            let open = |t| press.window.and_then(|w| now(self.windows.get(&w)?, t)).is_some_and(Option::is_some);
            // a little more, as times in recordings are rounded
            let picture = ((t - at) / (RING_TIME / RINGS as f64) + 1e-6) as usize;
            let Some((sprite, opacity)) = RING_PICTURES.get(picture) else { continue };
            if !self.windowed(t) || open(*at) && !open(t) {
                continue;
            }
            let Some(at) = place(i) else { continue };
            let mut p = Piece::new(sprite, 0, 0);
            p.at = at.map(|v| (v - f64::from(RING) / 2.) as f32);
            (p.stretch, p.colour[3]) = ([1. / FINE as f32; 2], *opacity);
            out.push(p);
        }
        out
    }

    /// Where a click in the game's windows is once they're laid out for a window of another size: as far into
    /// what was clicked as it was then.
    pub fn pressed(&self, assets: &mut Assets, press: usize, to: &Canvas) -> Got<[f64; 2]> {
        let Some((t, press)) = self.presses.get(press) else { return Got::Never };
        let (was, at) = (&press.canvas, press.at);
        if (was.w, was.h) == (to.w, to.h) {
            // in the middle of the dot
            return Got::Here(at.map(|v| f64::from(v) + 0.5));
        }
        let mut lay = |to: &Canvas| {
            let mut d = Drawing::new(self, assets, *t, was.inner);
            d.places = Some(vec![]);
            d.windows(-1, Room::all(was, to), 0);
            (d.places.unwrap_or_default(), d.later)
        };
        let (old, _) = lay(was);
        let on = |p: &&Place| {
            let [x, y, w, h] = p.at;
            (x..x + w).contains(&at[0]) && (y..y + h).contains(&at[1]) && press.window.is_none_or(|w| w == p.window)
        };
        // the last of the smallest is on top
        let Some(clicked) = old.iter().rev().filter(on).min_by_key(|p| i64::from(p.at[2]) * i64::from(p.at[3])) else { return Got::Never };
        let (new, later) = lay(to);
        if later {
            return Got::Later;
        }
        let Some(is) = new.iter().find(|p| p.part == clicked.part) else { return Got::Never };
        let along = |i: usize| (f64::from(at[i] - clicked.at[i]) + 0.5) / f64::from(clicked.at[i + 2]);
        Got::Here([0, 1].map(|i| f64::from(is.at[i]) + along(i) * f64::from(is.at[i + 2])))
    }

    /// Everything but the clicks, in the window's own dots.
    pub fn draw(&self, assets: &mut Assets, t: f64, to: &Canvas) -> Drawn {
        let was = self.canvas(t);
        let all = Room::all(&was, to);
        let mut d = Drawing::new(self, assets, t, was.inner);
        if self.windowed(t) {
            d.windows(-1, all, 0);
        } else {
            d.side(*to);
            if last_by(&self.chat, t, |l| l.0).is_some() {
                // where the chat is in most layouts
                d.chat([0, to.h - 165, 519, 165], all.clip);
            }
        }
        Drawn { pieces: d.out, holes: d.holes, later: d.later }
    }
}

/// What a part or a window is in.
#[derive(Clone, Copy)]
struct Room {
    /// where what's in it is placed from
    at: [i32; 2],
    /// what shows of it: left, top, right and bottom
    clip: [i32; 4],
    /// its width and height, in the recording and now
    was: [i32; 2],
    is: [i32; 2],
}

impl Room {
    fn all(was: &Canvas, to: &Canvas) -> Self {
        Self { at: [0; 2], clip: [0, 0, to.w, to.h], was: [was.w, was.h], is: [to.w, to.h] }
    }
}

/// Where a part of a window is: left, top, width and height.
struct Place {
    window: i32,
    /// only to tell which it is
    part: *const Part,
    at: [i32; 4],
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
    holes: Vec<Hole>,
    /// where all of it is, if that's what it's for
    places: Option<Vec<Place>>,
    later: bool,
}

impl<'a> Drawing<'a> {
    fn new(screen: &'a Screen, assets: &'a mut Assets, t: f64, inner: bool) -> Self {
        let mut inside: HashMap<i32, Vec<&'a Window>> = HashMap::new();
        for w in screen.windows.values().filter_map(|w| now(w, t)?.as_ref()) {
            inside.entry(w.parent).or_default().push(w);
        }
        Self { screen, assets, t, inner, inside, out: vec![], holes: vec![], places: None, later: false }
    }

    fn have<T>(&mut self, got: Got<T>) -> Option<T> {
        self.later |= matches!(got, Got::Later);
        got.here()
    }

    /// The windows in a part.
    fn windows(&mut self, part: i32, room: Room, depth: usize) {
        for w in self.inside.remove(&part).unwrap_or_default() {
            let mut within: HashMap<i32, Vec<&'a Part>> = HashMap::new();
            for p in w.parts.values().filter_map(|p| now(p, self.t)?.as_ref()).filter(|p| !p.hidden) {
                within.entry(p.parent).or_default().push(p);
            }
            // those made by scripts come after the others
            for l in within.values_mut() {
                l.sort_by_key(|p| p.made);
            }
            self.parts(w.number, &mut within, -1, room, depth);
        }
    }

    fn parts(&mut self, window: i32, within: &mut HashMap<i32, Vec<&'a Part>>, parent: i32, room: Room, depth: usize) {
        let grown = room.was != room.is;
        for p in within.remove(&parent).unwrap_or_default() {
            let from = if self.inner { room.at } else { [0; 2] };
            let rules = if grown && !p.made { self.assets.rules(window) } else { Got::Never };
            let rules = self.have(rules);
            let [x, y, mut w, mut h] = moved(rules.as_ref().and_then(|r| r.get(&p.number)), p.at, room.was, room.is);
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
            let Some(inside) = meet(bounds, room.clip) else { continue };
            if let Some(all) = &mut self.places {
                all.push(Place { window, part: p, at: [x, y, w, h] });
                if p.kind != LAYER || p.made {
                    continue;
                }
            }
            if p.kind == LAYER && !p.made {
                if depth < MAX_DEPTH {
                    let room = Room { at: [x, y], clip: inside, was: [p.at[2], p.at[3]], is: [w, h] };
                    let scrolled = [x.saturating_sub(p.scroll[0]), y.saturating_sub(p.scroll[1])];
                    self.parts(window, within, p.number, Room { at: scrolled, ..room }, depth + 1);
                    let number = window << 16 | p.number;
                    if self.places.is_none() && now(&self.screen.chat_in, self.t) == Some(&Some(number)) {
                        self.chat([x, y, w, h], inside);
                    }
                    self.windows(number, room, depth + 1);
                }
            } else if let Some(compass) = p.hole() {
                let sprite = self.assets.flipped(p.sprite, false, false);
                if let Some(s) = self.have(sprite).filter(|s| s.size.0 > 0 && s.size.1 > 0) {
                    let piece = stretched(&s, [x, y, w, h]).clipped(inside.map(|v| v as f32));
                    self.holes.push(Hole { compass, piece, under: self.out.len() });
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
        let font = self.assets.font(SMALL_FONT);
        if let Some(f) = self.have(font).filter(|_| shown) {
            let (text, colour) = amount(count);
            f.write(&mut self.out, &text, at[0], at[1] + 9, colour, true);
        }
    }

    /// The chat as the game has it, with its last lines from the bottom up. Which of its tabs is open and
    /// what's being typed aren't recorded.
    fn chat(&mut self, [x, y, w, h]: [i32; 4], clip: [i32; 4]) {
        let first = self.out.len();
        let bar = y + h - CHAT_BAR.1;
        let tabs = CHAT_TABS.iter().map(|(at, _)| (CHAT_TAB, x + at));
        let report = (CHAT_REPORT, x + w - 3 - CHAT_REPORT.1);
        let buttons = tabs.chain([report]).map(|((s, w), x)| (s, [x, bar, w, CHAT_BAR.1 - 1]));
        for (sprite, at) in [(CHAT_BACK, [x, y, w, bar - y]), (CHAT_BAR.0, [x, bar, w, CHAT_BAR.1])].into_iter().chain(buttons) {
            let sprite = self.assets.flipped(sprite, false, false);
            let s = self.have(sprite).filter(|s| s.size.0 > 0 && s.size.1 > 0);
            self.out.extend(s.map(|s| stretched(&s, at)));
        }
        let font = self.assets.font(SMALL_FONT);
        if let Some(f) = self.have(font) {
            let names = CHAT_TABS.iter().map(|(at, name)| (x + at, CHAT_TAB.1, *name)).chain([(report.1, CHAT_REPORT.1, "Report")]);
            for (x, w, name) in names {
                f.paragraph(&mut self.out, name, [x, bar, w, CHAT_BAR.1 - 1], [1, 1, 0], 0xff_ffff, true);
            }
        }
        let font = self.assets.font(CHAT_FONT);
        if let Some(f) = self.have(font) {
            // the line at the bottom is for typing
            let bottom = bar - 6 - 16;
            self.out.push(Piece::area(x + 7, bottom, w - 14, 1, CHAT_RULE));
            let most = ((bottom - y - 8).max(0) / CHAT_LINE) as usize;
            let last = last_by(&self.screen.chat, self.t, |l| l.0).map_or(0, |i| i + 1);
            // more lines of the same go under what's said, not under who says it
            let all = self.screen.chat[..last].iter().rev().flat_map(|(_, l)| {
                let who = f.lines(&l.who, i32::MAX).swap_remove(0);
                let from = if who.is_empty() { 0 } else { f.long(&who) + 3 };
                let mut lines: Vec<_> = f.lines(&l.words, w - 33 - from).into_iter().map(|l| (vec![], from, l)).collect();
                lines[0].0 = who;
                lines.into_iter().rev()
            });
            for (i, (who, from, l)) in (0..).zip(all.take(most)) {
                let y = bottom - 2 - (i + 1) * CHAT_LINE + f.ascent;
                f.line(&mut self.out, &who, x + 10, y, 0, false, 0.);
                f.line(&mut self.out, &l, x + 10 + from, y, 0, false, 0.);
            }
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
    use super::super::cache::{Cache, FONTS, INTERFACES, SPRITES};
    use super::super::flat::tests::file;
    use super::super::layout::tests::file as layout_file;
    use super::*;
    use serde_json::json;

    fn fake() -> Fake {
        let mut fake = Fake::default();
        let letters = file(256, 2, 2, [255; 3]);
        let sizes = [vec![4; 256], vec![9]].concat();
        let fonts = [494u16, 495, 496];
        let one = [&sizes[..]];
        fake.add(FONTS, &fonts.map(|f| (f, &one[..])));
        let sprite = file(1, 10, 10, [1, 2, 3]);
        let crosses = file(8, 16, 16, [9; 3]);
        fake.add(
            SPRITES,
            &[
                (5, &[&sprite]),
                (299, &[&crosses]),
                (494, &[&letters]),
                (495, &[&letters]),
                (496, &[&letters]),
                (1017, &[&sprite]),
                (1018, &[&sprite]),
                (1178, &[&sprite]),
                (3051, &[&sprite]),
                (3057, &[&sprite]),
            ],
        );
        fake
    }

    fn assets() -> Assets {
        with(fake())
    }

    fn with(fake: Fake) -> Assets {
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
        assert_eq!(s.has(), (true, false));
        assert_eq!((s.canvas(1.).view, s.state(0.5), s.state(2.2)), (FIXED_VIEW, None, Some(1)));
        let mut a = assets();
        let mut at = |t| {
            let d = s.draw(&mut a, t, &s.canvas(t));
            assert!(!d.later);
            assert_eq!(d.holes.len(), usize::from(t < 3.), "the minimap's");
            d.pieces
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
        s.read("osrs.chatbox", 1.5, &json!({"kind": "npc", "type": "dialog", "name": null, "text": "Bob|Hi"}));
        s.read("osrs.chatbox", 1.6, &json!({"kind": "game", "type": "gamemessage", "text": "ID:1|@mes_hl_red@Done</col>"}));
        s.read("osrs.chatbox", 1.7, &json!({"kind": "own", "text": "Hello"}));
        let said: Vec<_> = s.chat.iter().map(|c| (&c.1.who[..], &c.1.words[..])).collect();
        assert_eq!(said, [("Bob:", "<col=004a23>Hi"), ("", "@mes_hl_red@Done</col>"), ("", "<col=0000ff>Hello")]);
        let mut a = assets();
        // the back, the bar, its eight buttons with a letter's shadow and the letter for each of theirs, and a line
        let names = "AllGamePublicPrivateChannelClanTradeReport".len();
        let frame = 2 + 8 + names * 2 + 1;
        let before = s.draw(&mut a, 1., &s.canvas(1.)).pieces;
        assert_eq!((before.len(), before[0].shown().unwrap()[0]), (frame + 1, [0., 400., 519., 542.]));
        assert_eq!(before[1].shown().unwrap()[0], [0., 542., 519., 565.]);
        assert_eq!([before[2].at, before[9].at], [[3., 542.], [437., 542.]]);
        let all = s.draw(&mut a, 2., &s.canvas(2.)).pieces;
        let said = &all[frame..all.len() - 1];
        // the last line is above the one for typing
        let lines: Vec<_> = said.iter().map(|p| (p.at[1], p.colour)).collect();
        assert_eq!((said.len(), lines[0], lines[5]), ("HelloDoneBob:Hi".len(), (504., [0, 0, 255, 255]), (490., [224, 10, 25, 255])));
        assert_eq!((lines[9], said[0].at[0]), ((476., [0, 0, 0, 255]), 10.));
        // what's said starts 3 after who says it
        assert_eq!((lines[13], said[13].at[0]), ((476., [0, 74, 35, 255]), 10. + 4. * 4. + 3.));
        assert_eq!(s.canvas(1.).view, [0, 0, 800, 600]);
        s.read("osrs.interface", 3., &json!({"closed": true}));
        assert_eq!(s.state(3.), None);
    }

    #[test]
    fn chat_has_the_games_colours_and_wraps() {
        let said = |kind: &str, of: &str, words: &str| {
            let s = Said::new(&json!({"kind": of, "type": kind, "text": words}));
            (s.who, s.words)
        };
        let is = |who: &str, words: &str| (who.to_owned(), words.to_owned());
        assert_eq!(said("npc_say", "npc", "Bob|Hi"), is("Bob:", "<col=0000ff>Hi"));
        assert_eq!(said("dialog", "npc", "Hi"), is("", "<col=004a23>Hi"));
        assert_eq!(said("didyouknow", "game", "a|b"), is("", "<col=006600>a|b"));
        assert_eq!(said("levelupmessage", "game", "5|Well done"), is("", "Well done"));
        assert_eq!(said("spam", "game", "a|b"), is("", "a|b"));
        let mut s = Screen::default();
        let words = "word ".repeat(200);
        s.read("osrs.chatbox", 1., &json!({"kind": "npc", "type": "npc_say", "text": format!("Bob|{words}")}));
        let d = s.draw(&mut assets(), 1., &s.canvas(1.)).pieces;
        let mut at: Vec<_> = d.iter().filter(|p| p.colour == [0, 0, 255, 255]).map(|p| (p.at[1], p.at[0])).collect();
        at.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let rows = at.chunk_by(|a, b| a.0 == b.0);
        let starts: Vec<_> = rows.map(|r| r[0]).collect();
        // eight lines, each under the first word, from the top of the chat; the start of it is cut off
        assert_eq!(starts, (0..8).map(|i| (338. + 6. + f64::from(i) as f32 * 14., 29.)).collect::<Vec<_>>());
    }

    #[test]
    fn windows_keep_to_the_edges_of_a_wider_picture() {
        let mut s = Screen::default();
        s.read("osrs.widgets", 1., &json!({"canvas": [800, 500], "resizable": true, "rel": true}));
        s.read(
            "osrs.widgets",
            1.,
            &window(&json!([
                {"k": 0, "type": 0, "at": [0, 0, 800, 500]},
                {"k": 1, "type": 0, "parent": 0, "at": [590, 0, 210, 200]},
                {"k": 2, "type": 5, "parent": 1, "at": [20, 5, 10, 10], "sprite": 1178},
                {"k": 3, "type": 3, "parent": 1, "at": [0, 0, 5, 5]},
                {"k": 4, "type": 3, "parent": 0, "at": [100, 450, 50, 50], "filled": true},
            ])),
        );
        // a part whose rule says the middle, though it's nearer the left
        let middle = layout_file(3, [-275, 0], [50, 50], [0, 0], [1, 2]);
        let all = layout_file(0, [0, 0], [0, 0], [1, 1], [0, 0]);
        let mut fake = fake();
        fake.add(INTERFACES, &[(548, &[&all, b"", b"", b"", &middle])]);
        let mut a = with(fake);
        let fit = s.fit(1., (2000, 1000));
        assert_eq!((fit.canvas.w, fit.canvas.h, fit.scale, fit.at, fit.high), (1000, 500, 2., [0.; 2], 500));
        let d = s.draw(&mut a, 1., &fit.canvas);
        assert!(!d.later);
        let hole = &d.holes[0];
        assert_eq!((d.holes.len(), hole.compass, hole.under, hole.piece.at), (1, false, 0, [810., 5.]));
        assert_eq!(d.pieces[0].at, [790., 0.]);
        assert_eq!(d.pieces.last().unwrap().at, [200., 450.]);
        // in its own shape it's as recorded
        let d = s.draw(&mut a, 1., &s.canvas(1.));
        assert_eq!((d.holes[0].piece.at, d.pieces.last().unwrap().at), ([610., 5.], [100., 450.]));
    }

    #[test]
    fn clicks_in_the_world_leave_the_games_crosses() {
        let mut s = Screen::default();
        let click = |at: [i32; 2], action: &str| json!({"at": at, "canvas": [800, 600], "resizable": true, "action": action});
        s.read("osrs.click", 1., &click([100, 50], "walk"));
        s.read("osrs.click", 2., &click([800, 50], "walk"));
        s.read("osrs.click", 2., &json!({"action": "walk"}));
        s.read("osrs.click", 2., &click([1, 1], "cc_op"));
        s.read("osrs.click", 3., &click([400, 300], "npc_first_option"));
        assert_eq!(s.has(), (false, true));
        s.read("osrs.widgets", 0., &json!({"canvas": [800, 600], "resizable": true, "rel": true}));
        let mut a = assets();
        let all = a.sprites(CROSSES).here().unwrap();
        let mut at = |t, size| {
            let p = s.cross(&mut a, t, &s.fit(t, size)).here().unwrap()?;
            Some((all.iter().position(|s| s.id == p.sprite.id).unwrap(), p.at))
        };
        let own = (800, 600);
        assert_eq!([at(0.9, own), at(1., own), at(1.4, own), at(2., own)], [None, Some((0, [92., 42.])), None, None]);
        assert_eq!([at(1.1, own), at(1.39, own), at(3.25, own)].map(|p| p.unwrap().0), [1, 3, 6]);
        // on a wider picture it's as far from the middle as it was
        assert_eq!([at(1., (1000, 600)), at(3., (1000, 600))].map(|p| p.unwrap().1), [[192., 42.], [492., 292.]]);
    }

    #[test]
    fn clicks_in_the_games_windows_have_a_ring() {
        let mut s = Screen::default();
        s.read("osrs.widgets", 0.5, &json!({"canvas": [800, 500], "resizable": true, "rel": true}));
        let parts = json!([
            {"k": 0, "type": 0, "at": [0, 0, 800, 500]},
            {"k": 1, "type": 0, "parent": 0, "at": [590, 0, 210, 200]},
            {"k": 2, "type": 3, "parent": 1, "at": [10, 20, 40, 40], "filled": true},
            {"k": 4, "type": 3, "parent": 0, "at": [100, 450, 50, 50], "filled": true},
        ]);
        s.read("osrs.widgets", 0.5, &window(&parts));
        let click = |at: [i32; 2]| json!({"at": at, "canvas": [800, 500], "resizable": true, "action": "cc_op", "group": 548});
        s.read("osrs.click", 1., &click([610, 30]));
        s.read("osrs.click", 1.1, &click([110, 460]));
        s.read("osrs.click", 1.1, &click([900, 460]));
        s.read("osrs.click", 2.9, &click([110, 460]));
        s.read("osrs.widgets", 3., &json!({"group": 548, "closed": true}));
        assert_eq!(s.has(), (true, true));
        // the second is kept in the middle by its rule, and the first is in what stays at the right
        let middle = layout_file(3, [-275, 0], [50, 50], [0, 0], [1, 2]);
        let all = layout_file(0, [0, 0], [0, 0], [1, 1], [0, 0]);
        let mut fake = fake();
        fake.add(INTERFACES, &[(548, &[&all, b"", b"", b"", &middle])]);
        let mut a = with(fake);
        let mut at = |t, size| {
            let to = s.fit(t, size).canvas;
            let rings = s.rings(t, |i| s.pressed(&mut a, i, &to).here());
            rings.iter().map(|p| ([0, 1].map(|i| p.at[i] + RING as f32 / 2.), p.colour[3])).collect::<Vec<_>>()
        };
        let own = (800, 500);
        assert_eq!(at(0.99, own), []);
        assert_eq!(at(1., own), [([610.5, 30.5], 255)]);
        assert_eq!(at(1.15, own).iter().map(|p| p.0).collect::<Vec<_>>(), [[610.5, 30.5], [110.5, 460.5]], "both show");
        assert_eq!(at(1.4, own).iter().map(|p| p.0).collect::<Vec<_>>(), [[110.5, 460.5]]);
        assert_eq!(at(1.5, own), []);
        assert!(at(1.45, own)[0].1 < 130, "it fades");
        assert_eq!(at(1.15, (2000, 1000)).iter().map(|p| p.0).collect::<Vec<_>>(), [[810.5, 30.5], [210.5, 460.5]]);
        assert_eq!((at(2.95, own).len(), at(3., own).len()), (1, 0), "its window closed");
    }

    #[test]
    fn the_ring_gets_smaller() {
        let far = |i: usize| {
            let dots = &RING_PICTURES[i].0.dots;
            let side = (RING * FINE) as usize;
            // along a line from the middle to the right
            let line = &dots[side / 2 * side + side / 2..(side / 2 + 1) * side];
            let bright = |d: &[u8; 4]| d[0] == 255 && d[3] == 255;
            assert!(line.last().unwrap()[3] == 0 && line.iter().any(|d| d[0] == 0 && d[3] > 120), "a dark edge");
            line.iter().position(bright).unwrap()
        };
        let all: Vec<_> = (0..RINGS).map(far).collect();
        assert!(all.is_sorted_by(|a, b| a > b), "{all:?}");
    }

    #[test]
    fn only_some_clicks_have_a_cross() {
        for (action, walk) in [
            ("walk", Some(true)),
            ("game_object_second_option", Some(false)),
            ("ground_item_third_option", Some(false)),
            ("player_first_option", Some(false)),
            ("widget_target_on_npc", Some(false)),
            ("examine_object", Some(false)),
            ("widget_target_on_widget", None),
            ("cc_op", None),
            ("cancel", None),
            ("", None),
        ] {
            assert_eq!(cross(action), walk, "{action}");
        }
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
        assert_eq!(s.draw(&mut a, 1., &s.canvas(1.)).pieces.len(), 1 + "Inventory".len() * 2 + 28);
        s.read("osrs.interface", 3., &json!({"panel": 6}));
        assert!(s.draw(&mut a, 3., &s.canvas(3.)).pieces.is_empty());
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
        assert!(s.draw(&mut assets(), 2., &s.canvas(2.)).pieces.is_empty());
        assert_eq!([amount(5).0, amount(99_999).0, amount(100_000).0, amount(12_000_000).0], ["5", "99999", "100K", "12M"]);
    }
}
