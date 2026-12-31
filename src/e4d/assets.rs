//! What things look like, built from the game's data as it arrives and kept.

use super::anim::{Library, Moves};
use super::bytes::{Bad, Bytes, Res, check};
use super::cache::{CONFIG, Cache, FONTS, Got, INTERFACES, MAPS, MODELS, SOUNDS, SPRITES, TEXTURES, here};
use super::defs::{self, BarDef, FigureDef, Floor, HitDef, ItemDef, KitDef, ObjectDef, Sequence};
use super::flat::{self, Font, Sprite};
use super::hands;
use super::icons::{self, Style};
use super::layout::{self, Rule};
use super::maps::{self, Map};
use super::model::{Lit, Model};
use super::recording::{Look, Object};
use super::{synth, vorbis};
use crate::audio::RATE;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};

/// What a player wears is numbered from these: parts of the body, then items.
const PARTS: i32 = 256;
const ITEMS: i32 = 2048;
/// Which of what a player wears is in their hands.
const WEAPON: usize = 3;
const SHIELD: usize = 5;

/// The colours a player can choose, for each part of the body. The first is the one models have.
/// From Creator's Kit, as the ones after them (see THIRD-PARTY-NOTICES.txt).
const BODY: [&[i16]; 5] = [
    &[
        6798, 107, 10283, 16, 4797, 7744, 5799, 4634, -31839, 22433, 2983, -11343, 8, 5281, 10438, 3650, -27322, -21845, 200, 571, 908,
        21830, 28946, -15701, -14010, -22122, 937, 8130, -13422, 30385,
    ],
    &[
        8741, 12, -1506, -22374, 7735, 8404, 1701, -27106, 24094, 10153, -8915, 4783, 1341, 16578, -30533, 25239, 8, 5281, 10438, 3650,
        -27322, -21845, 200, 571, 908, 21830, 28946, -15701, -14010,
    ],
    &[
        25238, 8742, 12, -1506, -22374, 7735, 8404, 1701, -27106, 24094, 10153, -8915, 4783, 1341, 16578, -30533, 8, 5281, 10438, 3650,
        -27322, -21845, 200, 571, 908, 21830, 28946, -15701, -14010,
    ],
    &[4626, 11146, 6439, 12, 4758, 10270],
    &[4550, 4537, 5681, 5673, 5790, 6806, 8076, 4574, 17050, 0, 127, -31821, -17991, 916],
];
/// The second colours that go with the first two.
const ACCENTS: [(i16, &[i16]); 2] = [
    (
        -10304,
        &[
            6554, 115, 10304, 28, 5702, 7756, 5681, 4510, -31835, 22437, 2859, -11339, 16, 5157, 10446, 3658, -27314, -21965, 472, 580,
            784, 21966, 28950, -15697, -14002, -22116, 945, 8144, -13414, 30389,
        ],
    ),
    (
        9104,
        &[
            9104, 10275, 7595, 3610, 7975, 8526, 918, -26734, 24466, 10145, -6882, 5027, 1457, 16565, -30545, 25486, 24, 5392, 10429, 3673,
            -27335, -21957, 192, 687, 412, 21821, 28835, -15460, -14019,
        ],
    ),
];

/// A model with what's done to it after it's animated.
pub struct Thing {
    pub lit: Lit,
    /// quarter turns it was made with: animations are for the model before those
    pub quarter: i32,
    /// an eighth of a turn more
    pub eighth: bool,
    /// out of 128
    pub width: i32,
    pub height: i32,
    /// its own animation, or -1
    pub animation: i32,
    /// how far an effect is turned, 2048 to a turn
    pub turned: i32,
}

/// Things kept once they're built, or once they can't be.
struct Kept<K, V>(HashMap<K, Got<Arc<V>>>);

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Hash + Eq, V> Kept<K, V> {
    fn get(&self, key: &K) -> Option<Got<Arc<V>>> {
        self.0.get(key).cloned()
    }

    fn keep(&mut self, key: K, got: Got<V>) -> Got<Arc<V>> {
        let got = got.then(|v| Got::Here(Arc::new(v)));
        if !matches!(got, Got::Later) {
            self.0.insert(key, got.clone());
        }
        got
    }
}

/// Something that has a model of its own.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Object {
        id: i32,
        kind: i32,
        orientation: i32,
        /// how thick the wall it hangs on is
        thick: i32,
    },
    Npc(i32),
    Spot(i32),
    /// an item on the ground, and how many
    Item(i32, i32),
    /// a player, and what an animation puts in place of their weapon and shield (-1 for those)
    Player(Look, i32, i32),
}

pub struct Texture {
    /// `SIDE` by `SIDE`: red, green, blue and opacity
    pub pixels: Vec<[u8; 4]>,
    /// how far it moves each 50th of a second, as a part of its side
    pub flow: [f32; 2],
}

pub const SIDE: usize = 128;

/// How many things one thread makes before it's worth starting another.
pub const FEW: usize = 16;

pub struct Assets {
    pub cache: Cache,
    objects: Kept<i32, ObjectDef>,
    npcs: Kept<i32, FigureDef>,
    spots: Kept<i32, FigureDef>,
    items: Kept<i32, ItemDef>,
    kits: Kept<i32, KitDef>,
    sequences: Kept<i32, Sequence>,
    things: Kept<Key, Thing>,
    textures: Kept<i32, Texture>,
    hitsplats: Kept<i32, HitDef>,
    bars: Kept<i32, BarDef>,
    sprites: Kept<i32, Vec<Arc<Sprite>>>,
    fonts: Kept<i32, Font>,
    icons: Kept<(i32, Style), Sprite>,
    flipped: Kept<(i32, bool, bool), Sprite>,
    maps: Kept<u32, Map>,
    signs: Kept<i32, Option<i32>>,
    floors: Kept<i32, Floor>,
    unders: Kept<i32, i32>,
    /// how the parts of the game's windows are placed, by window and part
    rules: Kept<i32, HashMap<i32, Rule>>,
    library: Library,
    /// sound effects, ready to be mixed
    sounds: Kept<i32, Vec<f32>>,
    setups: HashMap<Vec<u8>, Arc<vorbis::Setup>>,
    /// what was needed and isn't there or can't be read, for whoever works on this
    unread: Mutex<BTreeSet<(&'static str, i32)>>,
}

macro_rules! definition {
    ($name:ident, $kept:ident, $group:expr, $read:path, $type:ty) => {
        pub fn $name(&mut self, id: i32) -> Got<Arc<$type>> {
            if let Some(d) = self.$kept.get(&id) {
                return d;
            }
            let got = u32::try_from(id).map_or(Got::Never, |file| self.cache.file(CONFIG, $group, file, $read));
            self.note(stringify!($name), id, &got);
            self.$kept.keep(id, got)
        }
    };
}

impl Assets {
    pub fn new(cache: Cache) -> Self {
        Self {
            cache,
            objects: Kept::default(),
            npcs: Kept::default(),
            spots: Kept::default(),
            items: Kept::default(),
            kits: Kept::default(),
            sequences: Kept::default(),
            things: Kept::default(),
            textures: Kept::default(),
            hitsplats: Kept::default(),
            bars: Kept::default(),
            sprites: Kept::default(),
            fonts: Kept::default(),
            icons: Kept::default(),
            flipped: Kept::default(),
            maps: Kept::default(),
            signs: Kept::default(),
            floors: Kept::default(),
            unders: Kept::default(),
            rules: Kept::default(),
            library: Library::default(),
            sounds: Kept::default(),
            setups: HashMap::new(),
            unread: Mutex::default(),
        }
    }

    definition!(object, objects, defs::OBJECT, defs::object, ObjectDef);
    definition!(npc, npcs, defs::NPC, defs::npc, FigureDef);
    definition!(spot, spots, defs::SPOT, defs::spot, FigureDef);
    definition!(item, items, defs::ITEM, defs::item, ItemDef);
    definition!(kit, kits, defs::KIT, defs::kit, KitDef);
    definition!(sequence, sequences, defs::SEQUENCE, defs::sequence, Sequence);

    definition!(hitsplat, hitsplats, defs::HITSPLAT, defs::hitsplat, HitDef);
    definition!(bar, bars, defs::BAR, defs::bar, BarDef);
    definition!(sign, signs, defs::SIGN, defs::sign, Option<i32>);
    definition!(floor, floors, defs::FLOOR, defs::floor, Floor);
    definition!(under, unders, defs::UNDER, defs::under, i32);

    pub fn moves(&mut self, id: i32, s: &Sequence) -> Got<Moves> {
        let got = self.library.moves(&self.cache, id as u32, s);
        self.note("animation", id, &got);
        got
    }

    /// Everything that's drawn without is left out quietly, so it's kept here that it was.
    fn note<T>(&self, what: &'static str, id: i32, got: &Got<T>) {
        if id >= 0 && matches!(got, Got::Never) {
            self.unread.lock().unwrap_or_else(PoisonError::into_inner).insert((what, id));
        }
    }

    /// What was needed and isn't there or can't be read, each with its number.
    pub fn unread(&self) -> Vec<String> {
        self.unread.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(what, id)| format!("{what} {id}")).collect()
    }

    pub fn thing(&mut self, key: &Key) -> Got<Arc<Thing>> {
        if let Some(t) = self.things.get(key) {
            return t;
        }
        let got = match key {
            Key::Object { id, kind, orientation, thick } => self.object(*id).then(|d| self.build_object(&d, *kind, *orientation, *thick)),
            Key::Npc(id) => self.npc(*id).then(|d| self.figure(&d)),
            Key::Spot(id) => self.spot(*id).then(|d| self.figure(&d)),
            Key::Item(id, quantity) => self.build_item(*id, *quantity),
            Key::Player(look, weapon, shield) => self.build_player(look, *weapon, *shield),
        };
        self.things.keep(key.clone(), got.then(whole))
    }

    /// Makes those things whose files are here, all at once: `thing` then has them. The others are asked for, and
    /// given back.
    pub fn build(&mut self, all: Vec<Key>) -> HashSet<Key> {
        let (mut found, mut later) = (vec![], HashSet::new());
        for key in all {
            if self.things.get(&key).is_none()
                && let Key::Object { id, kind, orientation, thick } = key
                && let Got::Here(d) = self.object(id)
            {
                found.push((key, d, [kind, orientation, thick]));
            }
        }
        let made = hands::each(&found, found.len() / FEW, |(_, d, [kind, orientation, thick])| {
            self.build_object(d, *kind, *orientation, *thick).then(whole)
        });
        for ((key, ..), got) in found.into_iter().zip(made) {
            if matches!(got, Got::Later) {
                later.insert(key.clone());
            }
            self.things.keep(key, got);
        }
        later
    }

    /// Models put together as one, once all of them are here.
    fn merged(&self, ids: impl IntoIterator<Item = u32>) -> Got<Model> {
        // asks for all of them first, so they come together
        let ids: Vec<u32> = ids.into_iter().collect();
        let all: Vec<_> = ids.iter().map(|id| self.cache.group(MODELS, *id)).collect();
        let mut parts = vec![];
        for (id, g) in ids.iter().zip(all) {
            let model = g.then(|g| Got::from(g.numbers().min().and_then(|n| g.file(n)).ok_or(Bad("no model")).and_then(Model::read)));
            self.note("model", *id as i32, &model);
            parts.push(here!(model));
        }
        match parts.len() {
            0 => Got::Never,
            1 => Got::Here(parts.remove(0)),
            _ => Got::Here(Model::merge(&parts)),
        }
    }

    fn figure(&self, d: &FigureDef) -> Got<Thing> {
        let mut m = here!(self.merged(d.models.iter().copied()));
        m.paint(&d.paint);
        let lit = m.light(64 + d.ambient, 850 + d.contrast, [-30, -50, -30]);
        let turned = d.turned / 90 * 512;
        Got::Here(Thing { width: d.width, height: d.height, animation: d.animation, turned, ..thing(lit) })
    }

    fn build_item(&mut self, id: i32, quantity: i32) -> Got<Thing> {
        let (_, d) = here!(self.look(id, quantity));
        let mut m = here!(self.merged(u32::try_from(d.model)));
        m.scale(d.scale);
        m.paint(&d.paint);
        Got::Here(thing(m.light(64 + d.ambient, 768 + d.contrast, [-50, -10, -50])))
    }

    /// The item that so many of one look like, and the one whose model that has.
    fn look(&mut self, id: i32, quantity: i32) -> Got<(i32, Arc<ItemDef>)> {
        let mut id = id;
        let mut d = here!(self.item(id));
        if let Some(pile) = d.pile(quantity) {
            id = pile;
            d = here!(self.item(id));
        }
        let of = [d.note[1], d.bought[1], d.placeholder[1]].into_iter().find(|t| *t >= 0);
        Got::Here((id, if let Some(of) = of { here!(self.item(of)) } else { d }))
    }

    /// An item's picture as it is in an inventory, and whether its number always shows.
    pub fn icon(&mut self, id: i32, count: i32) -> Got<(Arc<Sprite>, bool)> {
        let d = here!(self.item(id));
        let icon = here!(self.styled(id, count, Style::Usual, 0));
        Got::Here((icon, d.stacks || d.note[1] >= 0))
    }

    fn styled(&mut self, id: i32, count: i32, style: Style, depth: usize) -> Got<Arc<Sprite>> {
        let (id, look) = here!(self.look(id, count));
        let key = (id, style);
        if let Some(i) = self.icons.get(&key) {
            return i;
        }
        let got = self.draw_icon(id, &look, count, style, depth);
        self.icons.keep(key, got)
    }

    fn draw_icon(&mut self, id: i32, look: &ItemDef, count: i32, style: Style, depth: usize) -> Got<Sprite> {
        // of items of items there are never more
        if depth > 3 {
            return Got::Never;
        }
        let (own, thing) = (here!(self.item(id)), here!(self.thing(&Key::Item(id, 1))));
        let used: BTreeSet<i16> = thing.lit.model.faces.iter().map(|f| f.texture).filter(|t| *t >= 0).collect();
        let mut textures = HashMap::new();
        for t in used {
            match self.texture(i32::from(t)) {
                Got::Here(p) => _ = textures.insert(t, p),
                Got::Later => return Got::Later,
                Got::Never => {}
            }
        }
        let mut dots = icons::model(&thing, look, style, &textures);
        if own.placeholder[1] >= 0 {
            dots = icons::cover(&here!(self.styled(own.placeholder[0], count, Style::Bare, depth + 1)).dots, &dots);
        }
        if own.bought[1] >= 0 {
            dots = icons::cover(&dots, &here!(self.styled(own.bought[0], count, style, depth + 1)).dots);
        }
        dots = icons::finish(&dots, style);
        if own.note[1] >= 0 {
            dots = icons::cover(&dots, &here!(self.styled(own.note[0], 10, Style::Noted, depth + 1)).dots);
        }
        Got::Here(flat::made_sprite(icons::WIDTH as i32, icons::HEIGHT as i32, dots))
    }

    /// A sprite's first picture, mirrored across or down.
    pub fn flipped(&mut self, id: i32, across: bool, down: bool) -> Got<Arc<Sprite>> {
        let first = here!(self.sprites(id)).first().cloned();
        let Some(s) = first else { return Got::Never };
        if !across && !down {
            return Got::Here(s);
        }
        let key = (id, across, down);
        if let Some(s) = self.flipped.get(&key) {
            return s;
        }
        self.flipped.keep(key, Got::Here(s.mirrored(across, down)))
    }

    fn build_player(&mut self, look: &Look, weapon: i32, shield: i32) -> Got<Thing> {
        let mut worn = look.equipment.clone();
        for (slot, held) in [(WEAPON, weapon), (SHIELD, shield)] {
            if let Some(w) = worn.get_mut(slot).filter(|_| held >= 0) {
                *w = held;
            }
        }
        let (mut parts, mut later) = (vec![], false);
        for w in worn.into_iter().filter(|w| *w >= PARTS) {
            let part = if w >= ITEMS { self.worn(w - ITEMS, look.female) } else { self.part(w - PARTS) };
            match part {
                Got::Here(p) => parts.extend(p),
                Got::Later => later = true,
                // better without it than no one
                Got::Never => {}
            }
        }
        if later {
            return Got::Later;
        }
        let mut m = Model::merge(&parts);
        for (i, choice) in look.colours.iter().enumerate() {
            let Ok(choice) = usize::try_from(*choice) else { continue };
            if let Some((base, to)) = BODY.get(i).and_then(|b| Some((b[0], *b.get(choice)?))) {
                m.recolour(base as u16, to as u16);
            }
            if let Some((base, to)) = ACCENTS.get(i).and_then(|(base, a)| Some((*base, *a.get(choice)?))) {
                m.recolour(base as u16, to as u16);
            }
        }
        Got::Here(thing(m.light(64, 850, [-30, -50, -30])))
    }

    fn worn(&mut self, id: i32, female: bool) -> Got<Option<Model>> {
        let d = here!(self.item(id));
        let (models, down) = if female { (d.female, d.female_offset) } else { (d.male, d.male_offset) };
        if models[0] < 0 {
            return Got::Here(None);
        }
        let mut m = here!(self.merged(models.into_iter().filter_map(|m| u32::try_from(m).ok())));
        m.shift([0, down, 0]);
        m.paint(&d.paint);
        Got::Here(Some(m))
    }

    fn part(&mut self, id: i32) -> Got<Option<Model>> {
        let d = here!(self.kit(id));
        if d.models.is_empty() {
            return Got::Here(None);
        }
        let mut m = here!(self.merged(d.models.iter().copied()));
        m.paint(&d.paint);
        Got::Here(Some(m))
    }

    /// Asks for the files a piece of scenery is made from.
    pub fn ask(&self, d: &ObjectDef, kind: i32) {
        for id in models(d, kind).into_iter().filter(|_| !d.varies) {
            let _ = self.cache.group(MODELS, id);
        }
    }

    fn build_object(&self, d: &ObjectDef, kind: i32, orientation: i32, thick: i32) -> Got<Thing> {
        let ids = models(d, kind);
        if d.varies || ids.is_empty() {
            return Got::Never;
        }
        let whole = here!(self.merged(ids));
        // 4 and up are turned in a way that needs the model mirrored
        let o = orientation & 3;
        let parts: &[i32] = match kind {
            2 | 8 => &[o + 4, if kind == 2 { (o + 1) & 3 } else { ((o + 2) & 3) + 4 }],
            6 | 11 => &[o + 4],
            7 => &[((o + 2) & 3) + 4],
            _ => &[o],
        };
        let mut parts: Vec<Model> = parts.iter().map(|o| part_of(&whole, d, shape(kind), *o)).collect();
        parts[0].shift(on_wall(kind, o, thick));
        let m = if parts.len() == 1 { parts.remove(0) } else { Model::merge(&parts) };
        let lit = m.light(64 + d.ambient, 768 + d.contrast, [-50, -10, -50]);
        Got::Here(Thing { quarter: o, eighth: kind == 11, animation: d.animation, ..thing(lit) })
    }

    pub fn texture(&mut self, id: i32) -> Got<Arc<Texture>> {
        if let Some(t) = self.textures.get(&id) {
            return t;
        }
        let Ok(file) = u32::try_from(id) else { return Got::Never };
        let got = self.cache.file(TEXTURES, 0, file, texture).then(|(sprite, flow)| {
            let g = here!(self.cache.group(SPRITES, sprite));
            let first = g.numbers().min().and_then(|n| g.file(n));
            Got::from(first.ok_or(Bad("no picture")).and_then(picture).map(|pixels| Texture { pixels, flow }))
        });
        self.note("texture", id, &got);
        self.textures.keep(id, got)
    }

    pub fn map(&mut self, number: u32) -> Got<Arc<Map>> {
        if let Some(m) = self.maps.get(&number) {
            return m;
        }
        let got = self.cache.group(MAPS, number).then(|g| Got::from(maps::files(|n| g.file(n)).and_then(|(t, o)| Map::read(number, t, o))));
        self.maps.keep(number, got)
    }

    /// How the parts of one of the game's windows are placed.
    pub fn rules(&mut self, window: i32) -> Got<Arc<HashMap<i32, Rule>>> {
        if let Some(r) = self.rules.get(&window) {
            return r;
        }
        let got = u32::try_from(window).map_or(Got::Never, |g| self.cache.group(INTERFACES, g)).then(|g| {
            let one = |n: u32| Some((n as i32, layout::rule(g.file(n)?).ok()?));
            Got::Here(g.numbers().filter_map(one).collect())
        });
        self.rules.keep(window, got)
    }

    /// The colour a texture has from afar.
    pub fn tint(&mut self, texture: i32) -> Got<[u8; 3]> {
        self.texture(texture).then(|t| {
            let seen = || t.pixels.iter().filter(|p| p[3] > 0);
            let n = seen().count().max(1) as u32;
            Got::Here(std::array::from_fn(|i| (seen().map(|p| u32::from(p[i])).sum::<u32>() / n) as u8))
        })
    }

    /// All of a sprite's pictures.
    pub fn sprites(&mut self, id: i32) -> Got<Arc<Vec<Arc<Sprite>>>> {
        if let Some(s) = self.sprites.get(&id) {
            return s;
        }
        let got = u32::try_from(id).map_or(Got::Never, |g| self.cache.group(SPRITES, g)).then(|g| {
            let first = g.numbers().min().and_then(|n| g.file(n));
            Got::from(first.ok_or(Bad("no picture")).and_then(flat::sprites))
        });
        self.note("sprite", id, &got);
        self.sprites.keep(id, got)
    }

    pub fn font(&mut self, id: i32) -> Got<Arc<Font>> {
        if let Some(f) = self.fonts.get(&id) {
            return f;
        }
        let letters = self.sprites(id);
        let sizes = u32::try_from(id).map_or(Got::Never, |g| self.cache.group(FONTS, g));
        let got = sizes.then(|g| {
            let letters = here!(letters);
            let first = g.numbers().min().and_then(|n| g.file(n));
            Got::from(first.ok_or(Bad("no font")).and_then(|s| Font::new(s, letters)))
        });
        self.fonts.keep(id, got)
    }

    /// A sound effect. Older ones are a recipe, and newer ones a recording that comes with its tables.
    pub fn sound(&mut self, id: i32) -> Got<Arc<Vec<f32>>> {
        if let Some(s) = self.sounds.get(&id) {
            return s;
        }
        let got = u32::try_from(id).map_or(Got::Never, |g| self.cache.group(SOUNDS, g)).then(|g| {
            let mut numbers: Vec<u32> = g.numbers().collect();
            numbers.sort_unstable();
            let files: Vec<&[u8]> = numbers.iter().filter_map(|n| g.file(*n)).collect();
            // a new one can come with an empty recipe, for older games
            let recorded = files.iter().find(|f| f.get(6..9) == Some(b"BCV"));
            Got::from(match (recorded, files.first()) {
                (Some(f), _) => self.recorded(f),
                (None, Some(f)) => synth::sound(f).map(|s| resample(synth::RATE, &s)),
                _ => Err(Bad("no sound")),
            })
        });
        self.note("sound", id, &got);
        self.sounds.keep(id, got)
    }

    fn recorded(&mut self, data: &[u8]) -> Res<Vec<f32>> {
        let mut b = Bytes::new(data);
        let size = b.i32()? as usize;
        let tables = b.take(size)?;
        let setup = if let Some(s) = self.setups.get(tables) {
            s.clone()
        } else {
            let s = Arc::new(vorbis::Setup::read(tables)?);
            self.setups.insert(tables.to_vec(), s.clone());
            s
        };
        let (rate, s) = vorbis::sound(&setup, b.take(b.left())?)?;
        Ok(resample(rate, &s))
    }

    /// How a piece of scenery is centred: things on the ground take as many tiles as their size.
    pub fn centre(d: &ObjectDef, o: &Object) -> (f64, f64) {
        let (w, l) = match (o.layer, o.orientation & 1) {
            (0, 0) => d.size,
            (0, _) => (d.size.1, d.size.0),
            _ => (1, 1),
        };
        (f64::from(o.x) + f64::from(w) / 2., f64::from(o.y) + f64::from(l) / 2.)
    }
}

/// A sound at the rate it's played at.
fn resample(rate: u32, s: &[f32]) -> Vec<f32> {
    let n = s.len() as u64 * u64::from(RATE) / u64::from(rate);
    let at = |i: u64| {
        let x = i as f64 * f64::from(rate) / f64::from(RATE);
        let (a, b) = (s[x as usize], s.get(x as usize + 1).copied().unwrap_or(0.));
        a + (b - a) * x.fract() as f32
    };
    (0..n).map(at).collect()
}

/// A thing, unless there's nothing of it to see.
fn whole(t: Thing) -> Got<Thing> {
    if t.lit.model.faces.is_empty() { Got::Never } else { Got::Here(t) }
}

fn thing(lit: Lit) -> Thing {
    Thing { lit, quarter: 0, eighth: false, width: 128, height: 128, animation: -1, turned: 0 }
}

/// Turns a vertex by quarters, as scenery is.
pub fn quarter([x, y, z]: [i32; 3], turns: i32) -> [i32; 3] {
    match turns & 3 {
        1 => [z, y, -x],
        2 => [-x, y, -z],
        3 => [-z, y, x],
        _ => [x, y, z],
    }
}

/// Turns a vertex by an eighth.
pub fn eighth([x, y, z]: [i32; 3]) -> [i32; 3] {
    const HALF: i32 = 46_340; // the sine of an eighth of a turn, out of 65,536
    [(HALF * z + HALF * x) >> 16, y, (HALF * z - HALF * x) >> 16]
}

/// A piece of scenery's model as it's put in its place.
/// Things on the ground turned an eighth, and decorations on walls, share models with others.
fn shape(kind: i32) -> i32 {
    match kind {
        11 => 10,
        5..=8 => 4,
        k => k,
    }
}

/// The models a piece of scenery of a kind is put together from.
fn models(d: &ObjectDef, kind: i32) -> Vec<u32> {
    let shape = shape(kind);
    if d.kinds.is_empty() {
        d.models.iter().copied().filter(|_| shape == 10).collect()
    } else {
        d.models.iter().zip(&d.kinds).filter(|(_, k)| **k == shape).map(|(m, _)| *m).collect()
    }
}

fn part_of(whole: &Model, d: &ObjectDef, shape: i32, orientation: i32) -> Model {
    let mut m = whole.clone();
    if d.mirrored != (orientation > 3) {
        m.mirror();
    }
    if shape == 4 && orientation > 3 {
        m.each(eighth);
        m.shift([45, 0, -45]);
    }
    m.each(|v| quarter(v, orientation));
    m.paint(&d.paint);
    m.scale([d.scale[0], d.scale[1], d.scale[2]]);
    m.shift(d.offset);
    m
}

/// How far what hangs on a wall is moved to be on the wall's other side: by how thick that is, or half of it
/// for one across the tile.
fn on_wall(kind: i32, orientation: i32, thick: i32) -> [i32; 3] {
    let (by, [x, z]) = match kind {
        5 => (thick, [[1, 0], [0, -1], [-1, 0], [0, 1]][orientation as usize & 3]),
        6 | 8 => (thick / 2, [[1, -1], [-1, -1], [-1, 1], [1, 1]][orientation as usize & 3]),
        _ => (0, [0; 2]),
    };
    [by * x, 0, by * z]
}

/// A texture's picture and how it moves.
fn texture(data: &[u8]) -> Res<(u32, [f32; 2])> {
    let mut b = Bytes::new(data);
    let sprite;
    if data.len() == 7 {
        sprite = b.u16()?;
        b.skip(3)?;
    } else {
        b.skip(3)?;
        let n = b.u8()? as usize;
        check(n > 0, "a texture with no picture")?;
        sprite = b.u16()?;
        b.skip((n - 1) * 2 + (n - 1) * 2 + n * 4)?;
    }
    let (direction, speed) = (b.u8()?, b.u8()? as f32 / SIDE as f32);
    let flow = match direction {
        1 => [0., -speed],
        2 => [-speed, 0.],
        3 => [0., speed],
        4 => [speed, 0.],
        _ => [0.; 2],
    };
    Ok((sprite as u32, flow))
}

/// A picture as a texture.
fn picture(data: &[u8]) -> Res<Vec<[u8; 4]>> {
    let all = flat::sprites(data)?;
    let s = &all[0];
    let (width, height) = (s.size.0 as usize, s.size.1 as usize);
    check((1..=512).contains(&width) && (1..=512).contains(&height), "a picture's size")?;
    let dot = |x: usize, y: usize| {
        let (x, y) = (x.checked_sub(s.left as usize)?, y.checked_sub(s.top as usize)?);
        let [r, g, b, _] = *s.dots.get(y * s.w + x).filter(|d| x < s.w && d[3] > 0)?;
        Some([r, g, b, 255])
    };
    Ok((0..SIDE * SIDE).map(|i| dot(i % SIDE * width / SIDE, i / SIDE * height / SIDE).unwrap_or_default()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_back_undoes_a_turn() {
        for turns in 0..4 {
            assert_eq!(quarter(quarter([1, 2, 3], turns), -turns), [1, 2, 3]);
        }
        assert_eq!(quarter([1, 2, 3], 1), [3, 2, -1]);
    }

    #[test]
    fn whats_on_a_wall_is_on_its_outside() {
        // the wall is on the west, north, east and south of the tile in turn
        assert_eq!([0, 1, 2, 3].map(|o| on_wall(5, o, 20)), [[20, 0, 0], [0, 0, -20], [-20, 0, 0], [0, 0, 20]]);
        assert_eq!((on_wall(6, 0, 16), on_wall(8, 3, 9)), ([8, 0, -8], [4, 0, 4]));
        assert_eq!([4, 7, 10].map(|k| on_wall(k, 1, 16)), [[0; 3]; 3]);
    }

    #[test]
    fn pictures_are_made_the_size_of_a_texture() {
        // two by two, by columns, with one colour, whose top right dot is clear
        let mut d = vec![1, 1, 1, 0, 1, 10, 20, 30, 0, 2, 0, 2, 1];
        d.extend([0, 0, 0, 0, 0, 2, 0, 2, 0, 1]);
        let p = picture(&d).unwrap();
        assert_eq!((p[0], p[SIDE - 1], p[SIDE * SIDE - 1]), ([10, 20, 30, 255], [0; 4], [10, 20, 30, 255]));
        for i in 0..d.len() {
            assert!(picture(&d[..i]).is_err() || i > 0);
        }
    }

    #[test]
    fn textures_say_how_they_move() {
        assert_eq!(texture(&[0, 5, 0, 0, 1, 3, 2]).unwrap(), (5, [0., 2. / 128.]));
        assert_eq!(texture(&[0, 0, 1, 1, 0, 9, 0, 0, 0, 0, 0, 0]).unwrap(), (9, [0.; 2]));
        assert!(texture(&[0, 0, 1]).is_err());
    }
}
