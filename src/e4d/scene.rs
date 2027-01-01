//! What there is to draw at a moment of a recording: meshes, and where they go.

use super::anim::{self, At, Moves, frame_at};
use super::assets::{Assets, FEW, Key, Thing, eighth, quarter};
use super::beyond::{self, AROUND};
use super::cache::{Got, here};
use super::camera::{CYCLE, Camera, Room, ahead, distance, least_pitch};
use super::defs::{ObjectDef, Sequence, THICK};
use super::flat::{Anchor, Piece, Sign, Sprite};
use super::ground::{self, SCENE, Terrain, Tile};
use super::hands;
use super::maps::{self, Map};
use super::minimap::{self, Around, Ground, Mark};
use super::model::{UNSEEN, rgb};
use super::quick::Quick;
use super::recording::{Actor, Afloat, Boat, Drop, Look, Object, Recording, Sample, Scene, Seen, last_by};
use super::screen::{Drawn, Fit, Show};
use super::signs::{self, Person};
use super::sky::Sky;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::swap;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// The game's units along a tile.
pub const TILE: f64 = 128.;
/// How high the game's picture is taken to be when a recording doesn't have its window, in dots.
const GAME_HEIGHT: f32 = 540.;
/// More than the game has at once.
const MOST: usize = 2048;
/// For how many of its cycles where the camera was before still tells where it is.
const CYCLES: i32 = 400;
/// Tiles along a side of the squares the ground and scenery are kept in, and how many of those each way
/// have to be here before a picture is shown.
const SQUARE: i32 = 8;
const SQUARES: i32 = 6;
/// Tiles along a side of what the game has loaded, and how many past that the maps give: as many as
/// RuneLite can.
pub const LOADED: i32 = 104;
const PAST: i32 = 40;
/// How long a picture can take to make things that are far away, so playing goes on meanwhile.
const SLICE: Duration = Duration::from_millis(4);
/// Looking down this far or more, the game only minds a roof over the player.
const STEEP: f64 = 310.;
/// The farthest down it looks, and how far over the ground a camera away from the player stays.
const STEEPEST: f64 = 383.;
const OVER: f64 = 48.;
/// How many corners of meshes to keep (180 MB), and how many to make room for (9 MB) once there are more.
/// Those in this many of the last pictures stay.
const KEEP: usize = 5 << 20;
const SPARE: usize = 1 << 18;
const LATELY: u64 = 60;
/// The game's sprites on the minimap: the compass, dots (for items, creatures and players, in that order),
/// and what stands for scenery.
pub const COMPASS: i32 = 169;
pub const DOTS: i32 = 300;
pub const SCENES: i32 = 317;
/// How far from the middle of the minimap its edge can be, in dots.
const MAP_EDGE: f64 = 108.;
/// On top of others by this much, for faces in the same place.
pub const LAYER: f32 = 0.6;
const DECORATION: f32 = 2.;

/// A corner of a triangle, as the shader takes it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    /// east, north and up
    pub at: [f32; 3],
    /// red, green, blue and opacity
    pub colour: [u8; 4],
    pub uv: [f32; 2],
    /// one more than its texture, or 0 for none
    pub texture: u32,
    /// how much nearer it counts as when things are in the same place
    pub lift: f32,
}

/// Set in a vertex's texture if it's of something that comes and goes: it's drawn over what lies under it.
pub const PASSING: u32 = 1 << 31;
/// How far below what lies under it something can be, and still be drawn over it. The game paints a tile's
/// ground, and all floors below that one, before anyone or anything passing there, however high those are.
pub const UNDER: f32 = 16.;

pub struct Mesh {
    /// tells meshes apart
    pub id: u64,
    /// shown again as it is, so worth keeping on the graphics card
    pub still: bool,
    /// three to a triangle
    pub solid: Vec<Vertex>,
    pub clear: Vec<Vertex>,
    /// what's drawn over what, for people: by triangle, of the solid ones and then the clear ones
    pub order: Vec<u8>,
    about: OnceLock<About>,
}

/// What's worked out about a mesh once.
pub struct About {
    /// a ball around all of it: its middle and how far it reaches from there
    pub middle: [f32; 3],
    pub reach: f32,
    /// how high it is
    top: f32,
    /// as one more than each's number, each once
    pub textures: Vec<u32>,
}

impl Mesh {
    fn corners(&self) -> usize {
        self.solid.len() + self.clear.len()
    }

    /// Without room for more.
    fn made(mut self) -> Self {
        self.solid.shrink_to_fit();
        self.clear.shrink_to_fit();
        self.order.shrink_to_fit();
        self
    }

    pub fn about(&self) -> &About {
        self.about.get_or_init(|| {
            // this is done for everything in a scene before it shows, so it goes through each only twice
            let (mut least, mut most, mut textures) = ([f32::MAX; 3], [f32::MIN; 3], vec![]);
            for face in self.solid.as_chunks::<3>().0.iter().chain(self.clear.as_chunks::<3>().0) {
                for v in face {
                    for i in 0..3 {
                        (least[i], most[i]) = (least[i].min(v.at[i]), most[i].max(v.at[i]));
                    }
                }
                let t = face[0].texture;
                if t > 0 && textures.last() != Some(&t) {
                    textures.push(t);
                }
            }
            let middle: [f32; 3] = std::array::from_fn(|i| f32::midpoint(least[i], most[i]));
            let mut reach = 0f32;
            for v in self.solid.iter().chain(&self.clear) {
                let [x, y, z] = [v.at[0] - middle[0], v.at[1] - middle[1], v.at[2] - middle[2]];
                reach = reach.max(x * x + y * y + z * z);
            }
            textures.sort_unstable();
            textures.dedup();
            About { middle, reach: reach.sqrt(), top: most[2], textures }
        })
    }
}

#[derive(Clone)]
pub struct Placed {
    pub mesh: Arc<Mesh>,
    pub at: [f64; 3],
    /// in the game's angles, 2048 to a turn
    pub yaw: i32,
    pub pitch: i32,
    /// it's ground, or like it: the game paints it before anyone and anything passing there
    pub low: bool,
}

/// Everything at a moment, in the order it's drawn.
#[derive(Default)]
pub struct Picture {
    /// what the camera looks at
    pub focus: [f64; 3],
    pub sky: [u8; 3],
    /// a model around the camera, behind everything
    pub dome: Option<Arc<Sky>>,
    pub floor: Vec<Placed>,
    /// under a bridge
    pub under: Vec<Placed>,
    pub things: Vec<Placed>,
    pub people: Vec<Placed>,
    /// effects, projectiles and what's dropped
    pub passing: Vec<Placed>,
    /// more of what's under bridges and of things, by square
    pub sets: Vec<Arc<Set>>,
    /// what's flat, over everything else
    pub signs: Vec<Sign>,
    /// the game's interface, over that
    pub screen: Option<Shown>,
    /// the corners of the player's true tile, going around it, if that's shown
    pub tile: Option<[[f64; 3]; 4]>,
    /// how the game's window lies in the picture, shown or not, where that was recorded
    pub fit: Option<Fit>,
    /// something isn't here yet
    pub partial: bool,
    /// nor is something far away, which isn't waited for
    pub more: bool,
    /// it's shown without that
    pub anyway: bool,
    /// who is in it, as sampled
    #[cfg(test)]
    pub who: Vec<(String, Sample)>,
    /// the game's own camera
    pub seen: Option<Seen>,
    /// where animated textures are, in 50ths of a second
    pub tick: f64,
}

/// The game's interface at a moment, in the dots of its window.
pub struct Shown {
    pub fit: Fit,
    drawn: Arc<Drawn>,
    map: Option<Around>,
    compass: Option<Arc<Sprite>>,
    /// what shows through its holes, and which piece each is under
    holes: Vec<(usize, Piece)>,
    cross: Option<Piece>,
    /// around clicks in its windows
    rings: Vec<Piece>,
}

impl Shown {
    /// Turns the minimap and the compass to where the camera looks.
    fn look(&mut self, yaw: f64) {
        self.holes.clear();
        for h in &self.drawn.holes {
            let sprite = match (h.compass, &self.compass, &self.map) {
                (true, Some(c), _) => minimap::compass(c, &h.piece.sprite, yaw),
                (false, _, Some(m)) => m.picture(&h.piece.sprite, yaw),
                _ => continue,
            };
            self.holes.push((h.under, Piece { sprite: Arc::new(sprite), ..h.piece.clone() }));
        }
    }

    /// Everything in the order it's drawn.
    pub fn pieces(&self) -> Vec<&Piece> {
        let mut out = vec![];
        let mut from = 0;
        for (under, p) in &self.holes {
            out.extend(&self.drawn.pieces[from..*under]);
            out.push(p);
            from = *under;
        }
        out.extend(&self.drawn.pieces[from..]);
        out.extend(&self.rings);
        out.extend(&self.cross);
        out
    }
}

/// Where clicks in the game's windows are when those are laid out for a size. None for one that isn't shown.
#[derive(Default)]
struct Pressed {
    size: (i32, i32),
    at: HashMap<usize, Option<[f64; 2]>>,
}

/// A recording and the game's data, with what's been made of them so far.
pub struct Stage {
    /// the size of the pictures
    pub size: (u32, u32),
    /// only the files things need are wanted: models are left without their shapes
    pub bare: bool,
    /// how many tiles past what the game had loaded are shown, and how long a picture can take over what's far
    pub past: i32,
    pub slice: Duration,
    /// what the camera turns around, if that's not the player
    pub loose: Option<[f64; 3]>,
    /// it's seen as in the game
    pub own: bool,
    pub rec: Arc<Recording>,
    pub assets: Assets,
    /// the scene `squares`, `floors` and `placed` are of
    scene: usize,
    /// lists of scenery by the plane it's shown with and its square
    squares: Quick<(i32, i32, i32), Vec<usize>>,
    floors: Quick<(i32, i32, i32), Arc<Mesh>>,
    /// the ground of the planes above one that's always shown from there, by square
    tops: Quick<(i32, i32, i32), Arc<Mesh>>,
    /// scenery that never moves, by its list and place in it
    placed: Quick<(usize, usize), Option<Placed>>,
    /// models as they stand, with the picture each was last in, how many corners
    /// they have, and how many to keep for now
    meshes: HashMap<Pose, (Arc<Mesh>, u64)>,
    corners: usize,
    keep: usize,
    pictures: u64,
    decks: HashMap<usize, Arc<Mesh>>,
    /// how high the highest ground around a tile is
    highs: Quick<(i32, i32, i32), f32>,
    /// what the game's maps add: which of them are of the same build, scenery under bridges, and what
    /// shows from the planes above another, by square
    maps: HashMap<u32, bool>,
    added: Vec<Object>,
    above: Quick<(i32, i32, i32), Vec<usize>>,
    /// the ground past what the game had loaded, what it's made from, and which squares of it there are
    outer: Terrain,
    maker: beyond::Around,
    filled: Quick<(i32, i32), bool>,
    /// all the scenery of squares past what the game had loaded, by the plane the player is on: what stands
    /// still, what of that is under bridges, and what moves
    sets: Quick<(i32, Square), Arc<Set>>,
    /// scenery that moves
    moving: HashSet<usize>,
    /// until when what's far can be made in this picture, and whether some was left for the next
    until: Option<Instant>,
    pub unfinished: bool,
    /// whether something was made in this picture after its time was up
    over: bool,
    /// whether the last piece of scenery asked for only waits for the ground past what's recorded
    waits: bool,
    /// what was made for the scene before this one, while looking ahead goes to another and back
    aside: Option<(usize, Place)>,
    /// whether looking ahead last found that something far away isn't here
    pub more: bool,
    /// what's shown of the interface, and how it looked last with the state it was in
    pub show: Show,
    screen: Option<((usize, i32, i32), Arc<Drawn>)>,
    /// where clicks in its windows are, for a size of it
    pressed: Pressed,
    /// the minimap's ground, by what's on it
    chart: Option<(u64, Arc<Ground>)>,
}

/// A model at a moment of its animations: each sequence and its frame.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Pose {
    key: Key,
    action: Option<(i32, usize)>,
    movement: Option<(i32, usize)>,
}

/// What a stage keeps for a scene: its fields of the same names.
#[derive(Default)]
struct Place {
    squares: Quick<Square, Vec<usize>>,
    floors: Quick<Square, Arc<Mesh>>,
    tops: Quick<Square, Arc<Mesh>>,
    placed: Quick<(usize, usize), Option<Placed>>,
    decks: HashMap<usize, Arc<Mesh>>,
    highs: Quick<Square, f32>,
    maps: HashMap<u32, bool>,
    added: Vec<Object>,
    above: Quick<Square, Vec<usize>>,
    outer: Terrain,
    maker: beyond::Around,
    filled: Quick<(i32, i32), bool>,
    sets: Quick<(i32, Square), Arc<Set>>,
    moving: HashSet<usize>,
}

/// A plane, and a square on it.
type Square = (i32, i32, i32);

/// The scenery of a square that's all here, for as long as it stays the same.
pub struct Set {
    pub things: Vec<Placed>,
    pub under: Vec<Placed>,
    moving: Vec<usize>,
    /// from when until when
    time: [f64; 2],
    /// a ball around all of it: its middle in the world and how far it reaches from there
    pub middle: [f64; 3],
    pub reach: f32,
    /// each once
    textures: Vec<u32>,
}

impl Set {
    fn new() -> Self {
        let time = [f64::NEG_INFINITY, f64::INFINITY];
        Self { things: vec![], under: vec![], moving: vec![], time, middle: [0.; 3], reach: 0., textures: vec![] }
    }

    /// It's another from when something in it changes.
    fn until_change(&mut self, track: &[Object], shown: Option<usize>) {
        if let Some(j) = shown {
            self.time[0] = self.time[0].max(track[j].t);
        }
        if let Some(next) = track.get(shown.map_or(0, |j| j + 1)) {
            self.time[1] = self.time[1].min(next.t);
        }
    }

    /// Works out what's around all of it. None of it is turned.
    fn made(mut self) -> Self {
        let all = || self.things.iter().chain(&self.under);
        let ball = |p: &Placed| {
            let a = p.mesh.about();
            (std::array::from_fn::<_, 3, _>(|i| p.at[i] + f64::from(a.middle[i])), f64::from(a.reach))
        };
        let side = |i: usize| all().map(ball).fold([f64::MAX, f64::MIN], |[a, b], (m, r)| [a.min(m[i] - r), b.max(m[i] + r)]);
        let middle = [0, 1, 2].map(|i| side(i).iter().sum::<f64>() / 2.);
        let far = |(m, r): ([f64; 3], f64)| (0..3).map(|i| (m[i] - middle[i]).powi(2)).sum::<f64>().sqrt() + r;
        let reach = all().map(ball).map(far).fold(0., f64::max) as f32;
        let mut textures: Vec<u32> = all().flat_map(|p| p.mesh.about().textures.iter().copied()).collect();
        textures.sort_unstable();
        textures.dedup();
        (self.middle, self.reach, self.textures) = (middle, reach, textures);
        self
    }
}

/// A boat at a moment.
struct Moored<'a> {
    index: usize,
    boat: &'a Boat,
    at: Afloat,
    /// how high its keel is
    base: f64,
}

/// Someone at a moment, and what they look like: a creature's number, or -1, and how large that is.
struct Present<'a> {
    s: Sample,
    look: Option<&'a Look>,
    npc: i32,
    size: i32,
    /// drawn instead of players on its tile
    first: bool,
}

struct Moment<'a> {
    terrain: &'a Terrain,
    t: f64,
    centre: Sample,
    /// what's around here is shown, in tiles
    middle: [f64; 2],
    /// the south-west tile of what the game had loaded, or as much around the player if that isn't
    /// recorded, and how many tiles past that are shown
    base: [i32; 2],
    past: i32,
    scene: &'a Scene,
    boats: Vec<Moored<'a>>,
}

impl<'a> Moment<'a> {
    /// A moment in a scene, without its boats.
    fn new(rec: &'a Recording, scene: usize, t: f64, past: i32) -> Option<Self> {
        let scene = rec.scenes.get(scene)?;
        let t = t.max(scene.opening());
        let centre = scene.centre(t)?;
        let (base, known) = loaded(&scene.terrain, [centre.x, centre.y]);
        let past = if known && !scene.terrain.instance && base[0] % SQUARE == 0 && base[1] % SQUARE == 0 { past } else { 0 };
        Some(Self { terrain: &scene.terrain, t, middle: [centre.x, centre.y], base, past, centre, scene, boats: vec![] })
    }

    /// How high someone stands.
    fn height(&self, x: f64, y: f64) -> f64 {
        let deck = self.boats.iter().find_map(|b| b.boat.deck_height(b.at, self.t, x, y).map(|h| b.base + f64::from(h)));
        deck.unwrap_or_else(|| f64::from(self.terrain.height(x, y, self.centre.plane).unwrap_or(0.)))
    }

    /// Whether a tile is one the game had loaded, or at most so many past those.
    fn within(&self, x: i32, y: i32, past: i32) -> bool {
        [x - self.base[0], y - self.base[1]].iter().all(|v| (-past..LOADED + past).contains(v))
    }

    /// Whether a place is in what's shown.
    fn shows(&self, x: f64, y: f64) -> bool {
        self.within(x.floor() as i32, y.floor() as i32, self.past)
    }

    /// The squares that are shown, on some planes: those that a picture needs, and then the others, from
    /// the nearest on.
    fn squares(&self, planes: RangeInclusive<i32>) -> [Vec<(i32, i32, i32)>; 2] {
        let [x, y] = self.middle.map(|v| (v.floor() as i32).div_euclid(SQUARE));
        let side = |i: usize| (self.base[i] - self.past).div_euclid(SQUARE)..=(self.base[i] + LOADED + self.past - 1).div_euclid(SQUARE);
        let far = |s: &(i32, i32)| (s.0 - x).abs().max((s.1 - y).abs());
        let all = side(0).flat_map(|x| side(1).map(move |y| (x, y)));
        let (near, mut others): (Vec<_>, Vec<_>) = all.partition(|s| far(s) <= SQUARES && !self.is_past(*s));
        others.sort_by_key(far);
        [near, others].map(|l| planes.clone().flat_map(|p| l.iter().map(move |s| (p, s.0, s.1))).collect())
    }

    /// Whether a square is past what the game had loaded.
    fn is_past(&self, square: (i32, i32)) -> bool {
        self.past > 0 && !self.within(square.0 * SQUARE, square.1 * SQUARE, 0)
    }
}

impl Stage {
    pub fn new(rec: Arc<Recording>, assets: Assets) -> Self {
        let mut s = Self {
            size: (1280, 720),
            past: PAST,
            slice: SLICE,
            bare: false,
            loose: None,
            own: true,
            rec,
            assets,
            scene: usize::MAX,
            squares: Quick::default(),
            floors: Quick::default(),
            tops: Quick::default(),
            placed: Quick::default(),
            meshes: HashMap::new(),
            corners: 0,
            keep: KEEP,
            pictures: 0,
            decks: HashMap::new(),
            highs: Quick::default(),
            maps: HashMap::new(),
            added: vec![],
            above: Quick::default(),
            outer: Terrain::default(),
            maker: beyond::Around::default(),
            filled: Quick::default(),
            sets: Quick::default(),
            moving: HashSet::new(),
            until: None,
            over: false,
            waits: false,
            aside: None,
            unfinished: false,
            more: false,
            show: Show::default(),
            screen: None,
            pressed: Pressed::default(),
            chart: None,
        };
        s.enter(0);
        s
    }

    /// The same for all of a recording, when this one is of its first moments. Models stay, and what's in its place
    /// too if the first scene still has the same ground and the same scenery to begin with.
    pub fn go_on(self, rec: Arc<Recording>) -> Self {
        let same = |a: &Scene, b: &Scene| {
            let begins = |(a, b): (&Vec<Object>, &Vec<Object>)| b.starts_with(a);
            a.objects.len() <= b.objects.len() && a.objects.iter().zip(&b.objects).all(begins) && a.terrain == b.terrain
        };
        let same = self.scene == 0 && self.rec.scenes.first().zip(rec.scenes.first()).is_some_and(|(a, b)| same(a, b));
        let (meshes, corners, pictures) = (self.meshes, self.corners, self.pictures);
        let (mut floors, placed) = if same { (self.floors, self.placed) } else { <_>::default() };
        // what's past what was recorded comes from the maps, which are gone through again
        let now = Moment::new(&rec, 0, 0., self.past);
        floors.retain(|(_, x, y), _| now.as_ref().is_some_and(|now| !now.is_past((*x, *y))));
        drop(now);
        Self { floors, placed, meshes, corners, pictures, ..Self::new(rec, self.assets) }
    }

    fn enter(&mut self, scene: usize) {
        if scene == self.scene {
            return;
        }
        let had = self.aside.take().filter(|a| a.0 == scene);
        let known = had.is_some();
        let mut p = had.map_or_default(|a| a.1);
        swap(&mut self.squares, &mut p.squares);
        swap(&mut self.floors, &mut p.floors);
        swap(&mut self.tops, &mut p.tops);
        swap(&mut self.placed, &mut p.placed);
        swap(&mut self.decks, &mut p.decks);
        swap(&mut self.highs, &mut p.highs);
        swap(&mut self.maps, &mut p.maps);
        swap(&mut self.added, &mut p.added);
        swap(&mut self.above, &mut p.above);
        swap(&mut self.outer, &mut p.outer);
        swap(&mut self.maker, &mut p.maker);
        swap(&mut self.filled, &mut p.filled);
        swap(&mut self.sets, &mut p.sets);
        swap(&mut self.moving, &mut p.moving);
        self.aside = Some((std::mem::replace(&mut self.scene, scene), p));
        if known {
            return;
        }
        let Some(scene) = self.rec.scenes.get(scene) else { return };
        for (i, o) in scene.objects.iter().enumerate().filter_map(|(i, track)| Some((i, track.first()?))) {
            self.squares.entry(square(scene, o)).or_default().push(i);
        }
    }

    /// Lets go of what was made for another scene.
    pub fn settle(&mut self) {
        self.aside = None;
    }

    /// Where what the camera looks at can be at a moment.
    pub fn room(&mut self, t: f64, over: [f64; 2]) -> Option<Room> {
        let rec = self.rec.clone();
        self.enter(rec.scene_at(t));
        let now = self.moment(&rec, t)?;
        let c = [now.centre.x, now.centre.y];
        // no farther than there's ground
        let past = if self.filled.is_empty() || self.filled.values().any(|f| *f) { now.past } else { 0 };
        let from = now.base.map(|v| f64::from(v - past + 1) * TILE);
        let to = now.base.map(|v| f64::from(v + LOADED + past - 1) * TILE);
        let [x, y] = std::array::from_fn(|i| over[i].clamp(from[i], to[i]) / TILE);
        // a floor above the ground only counts where there is one
        let floor = |p: i32| {
            let (tx, ty) = (x.floor() as i32, y.floor() as i32);
            let land = self.land(&now, tx, ty);
            let stored = land.stored_plane(tx, ty, p);
            land.tile(tx, ty, stored).and_then(|_| land.stored_height(x, y, stored))
        };
        let ground =
            (0..=now.centre.plane).rev().find_map(floor).or_else(|| self.land(&now, x.floor() as i32, y.floor() as i32).height(x, y, 0));
        Some(Room { from, to, ground: ground.map_or_else(|| now.height(c[0], c[1]), f64::from) })
    }

    /// The ground at a tile: as recorded, or from the maps past that.
    fn land<'a>(&'a self, now: &Moment<'a>, x: i32, y: i32) -> &'a Terrain {
        if now.past == 0 || now.within(x, y, 0) { now.terrain } else { &self.outer }
    }

    /// How high the ground is at a point, on the plane it's stored on: at the edge of what's recorded, the
    /// maps say what's next to it.
    fn stored_height(&self, now: &Moment, x: f64, y: f64, plane: i32) -> Option<f32> {
        now.terrain.stored_height(x, y, plane).or_else(|| self.outer.stored_height(x, y, plane))
    }

    /// A moment as it's seen from here.
    fn moment<'a>(&self, rec: &'a Recording, t: f64) -> Option<Moment<'a>> {
        let mut now = Moment::new(rec, self.scene, t, self.past)?;
        if let Some(at) = self.loose {
            now.middle = [at[0] / TILE, at[1] / TILE];
        }
        Some(now)
    }

    pub fn at(&mut self, t: f64) -> Picture {
        let rec = self.rec.clone();
        (self.until, self.unfinished, self.over) = (None, false, false);
        self.pictures += 1;
        self.enter(rec.scene_at(t));
        let sky = rec.sky_at(t).to_be_bytes();
        let mut out = Picture { sky: [sky[1], sky[2], sky[3]], tick: (t * 50. + 1e-7).floor(), ..Picture::default() };
        out.dome = rec.dome_at(t).cloned();
        let Some(mut now) = self.moment(&rec, t) else { return out };
        let (scene, centre, t) = (now.scene, now.centre, now.t);
        for (index, boat) in scene.boats.iter().enumerate() {
            let Some(at) = boat.at(t).filter(|p| p.plane == centre.plane && now.shows(p.x, p.y)) else { continue };
            let sea = now.terrain.height(at.x, at.y, at.plane).unwrap_or(0.);
            let deck = boat.height(f64::from(boat.size.0) / 2., f64::from(boat.size.1) / 2., 0);
            now.boats.push(Moored { index, boat, at, base: f64::from(sea - deck) });
        }
        out.seen = scene.seen(t);
        out.focus = [centre.x * TILE, centre.y * TILE, now.height(centre.x, centre.y)];

        out.tile = self.show.tile.then(|| self.true_tile(&now)).flatten();

        self.people(&now, &rec, &mut out);
        self.drops(&now, &mut out);
        self.effects(&now, &mut out);
        self.ground(&now, 0..=centre.plane, &mut out);
        self.scenery(&now, 0..=centre.plane, &mut out);
        self.tops(&now, &mut out);
        self.on_boats(&now, &mut out);
        self.interface(&rec, &now, &mut out);
        out
    }

    /// The corners of the tile the player is on for the game's server: the one they were on at the last tick, which
    /// is ahead of where they're drawn. There's none on a boat: which of its tiles they're on isn't recorded, only
    /// where they're drawn.
    fn true_tile(&self, now: &Moment) -> Option<[[f64; 3]; 4]> {
        let player = now.scene.actor("player")?;
        player.sample(now.t)?;
        let s = &player.ticks[last_by(&player.ticks, now.t, |s| s.t)?];
        if now.boats.iter().any(|b| b.boat.deck_height(b.at, now.t, s.x, s.y).is_some()) {
            return None;
        }
        let (x, y) = (s.x.floor() as i32, s.y.floor() as i32);
        let plane = now.terrain.stored_plane(x, y, s.plane);
        let corner = |dx, dy| {
            let (x, y) = (x + dx, y + dy);
            let up = now.terrain.corner_height(x, y, plane).or_else(|| self.outer.corner_height(x, y, plane))?;
            Some([f64::from(x) * TILE, f64::from(y) * TILE, f64::from(up)])
        };
        Some([corner(0, 0)?, corner(1, 0)?, corner(1, 1)?, corner(0, 1)?])
    }

    fn interface(&mut self, rec: &Recording, now: &Moment, out: &mut Picture) {
        let has = rec.screen.has();
        if has == (false, false) {
            return;
        }
        // the world is as large as in the game, whatever is shown of the rest
        let fit = rec.screen.fit(now.t, self.size);
        out.fit = Some(fit);
        let (screen, clicks) = (self.show.screen && has.0, self.show.clicks && has.1);
        if !screen && !clicks {
            return;
        }
        let mut drawn = Arc::default();
        if let Some(state) = rec.screen.state(now.t).filter(|_| screen) {
            let key = (state, fit.canvas.w, fit.canvas.h);
            if let Some((_, d)) = self.screen.as_ref().filter(|s| s.0 == key) {
                drawn = d.clone();
            } else {
                drawn = Arc::new(rec.screen.draw(&mut self.assets, now.t, &fit.canvas));
                out.partial |= drawn.later;
                self.screen = (!drawn.later).then(|| (key, drawn.clone()));
            }
        }
        let mut have = |got: Got<Arc<Vec<Arc<Sprite>>>>| {
            out.partial |= matches!(got, Got::Later);
            got.here().and_then(|s| s.first().cloned())
        };
        let compass = drawn.holes.iter().any(|h| h.compass).then(|| have(self.assets.sprites(COMPASS))).flatten();
        let map = drawn.holes.iter().any(|h| !h.compass).then(|| self.around_map(now, rec, out));
        let mut cross = if clicks { rec.screen.cross(&mut self.assets, now.t, &fit) } else { Got::Never };
        out.partial |= matches!(cross, Got::Later);
        if !self.own
            && (self.loose.is_some() || out.seen.is_some())
            && let Got::Here(c) = &mut cross
        {
            // it stays with what was clicked, which isn't where it was in the picture
            let at = c.as_ref().and_then(|_| rec.screen.clicked(now.t)).and_then(|(t, to)| clicked(now, t, to));
            out.signs.extend(c.take().zip(at).map(|(p, at)| {
                let half = [p.sprite.size.0 / 2, p.sprite.size.1 / 2];
                Sign { anchor: Anchor::Over(at, 0.), pieces: vec![Piece::new(&p.sprite, -half[0], -half[1])] }
            }));
        }
        let rings = if screen && clicks {
            let size = (fit.canvas.w, fit.canvas.h);
            if self.pressed.size != size {
                self.pressed = Pressed { size, at: HashMap::new() };
            }
            rec.screen.rings(now.t, |i| {
                if let Some(at) = self.pressed.at.get(&i) {
                    return *at;
                }
                let at = rec.screen.pressed(&mut self.assets, i, &fit.canvas);
                out.partial |= matches!(at, Got::Later);
                if matches!(at, Got::Later) {
                    return None;
                }
                *self.pressed.at.entry(i).or_insert(at.here())
            })
        } else {
            vec![]
        };
        out.screen = Some(Shown { fit, drawn, map, compass, holes: vec![], cross: cross.here().flatten(), rings });
    }

    /// The minimap, before it's turned.
    fn around_map(&mut self, now: &Moment, rec: &Recording, out: &mut Picture) -> Around {
        let zoom = rec.screen.map_zoom(now.t);
        let mut marks = vec![];
        let dots = self.assets.sprites(DOTS);
        out.partial |= matches!(dots, Got::Later);
        if let Some(dots) = dots.here() {
            let mut put = |which: usize, x, y| marks.extend(dots.get(which).map(|s| Mark { at: [x, y], sprite: s.clone() }));
            for d in now.scene.drops.iter().filter(|d| now.t >= d.start && now.t < d.end && d.plane == now.centre.plane) {
                put(0, f64::from(d.x) + 0.5, f64::from(d.y) + 0.5);
            }
            let mut players = vec![];
            for a in &now.scene.actors {
                let Some(p) = self.standing(a, now, rec) else { continue };
                if p.npc < 0 {
                    players.extend((a.name != "player").then_some((p.s.x, p.s.y)));
                } else if p.look.is_some() || self.assets.npc(p.npc).here().is_some_and(|d| !d.unlisted) {
                    put(1, p.s.x, p.s.y);
                }
            }
            for (x, y) in players {
                put(2, x, y);
            }
        }
        Around { ground: self.chart(now, zoom, out), marks, centre: [now.centre.x, now.centre.y], zoom }
    }

    /// The minimap's ground, drawn again once something on it changes.
    fn chart(&mut self, now: &Moment, zoom: f64, out: &mut Picture) -> Arc<Ground> {
        let square = |v: f64| (v as i32).div_euclid(SQUARE);
        let reach = (MAP_EDGE / zoom / f64::from(SQUARE)).ceil() as i32;
        let (plane, west, south) = (now.centre.plane, square(now.centre.x) - reach, square(now.centre.y) - reach);
        let across = 2 * reach + 1;
        let mut things: Vec<Object> = vec![];
        let mut key = DefaultHasher::new();
        (self.scene, plane, west, south, across).hash(&mut key);
        for (x, y) in (west..west + across).flat_map(|x| (south..south + across).map(move |y| (x, y))) {
            let mut tracks = self.squares.get(&(plane, x, y)).cloned().unwrap_or_default();
            tracks.extend(self.above(now, (plane, x, y)));
            for i in tracks {
                let Some(track) = now.scene.objects.get(i) else { continue };
                let Some(j) = last_by(track, now.t, |o| o.t) else { continue };
                let o = &track[j];
                // what hangs on walls isn't on it
                if o.present && !(4..=8).contains(&o.kind) && !under_bridge(now.scene, o) {
                    (i, j).hash(&mut key);
                    things.push(o.clone());
                }
            }
        }
        let key = key.finish();
        if let Some((_, g)) = self.chart.as_ref().filter(|c| c.0 == key) {
            return g.clone();
        }
        let mut g = Ground::new(west * SQUARE, south * SQUARE, across * SQUARE);
        let mut later = false;
        let mut tints = HashMap::new();
        for (x, y) in (0..across * SQUARE).flat_map(|x| (0..across * SQUARE).map(move |y| (west * SQUARE + x, south * SQUARE + y))) {
            let map = maps::number(x, y).filter(|n| self.maps.get(n) == Some(&true)).and_then(|n| self.assets.map(n).here());
            let stored = now.terrain.stored_plane(x, y, plane);
            // what's above and shown from below is over it
            let above = plane + 1 + i32::from(now.terrain.is_bridge(x, y));
            let shown = above < 4 && map.as_ref().is_some_and(|m| m.shown(above, x, y));
            for p in [Some(stored), shown.then_some(above)].into_iter().flatten() {
                let Some(t) = now.terrain.tile(x, y, p) else { continue };
                let floor = map.as_ref().and_then(|m| m.floor(p, x, y)).map_or(Got::Never, |f| self.assets.floor(f));
                later |= matches!(floor, Got::Later);
                let own = floor.here().and_then(|f| f.mapped()).map(|f| rgb(minimap::floor(f)));
                g.tile(&t, own, |texture, colour| {
                    if texture < 0 {
                        return rgb(colour as u16);
                    }
                    let tint = *tints.entry(texture).or_insert_with(|| {
                        let got = self.assets.tint(texture);
                        later |= matches!(got, Got::Later);
                        got.here().unwrap_or_default()
                    });
                    let light = u16::from(grey(colour)[0]);
                    tint.map(|v| (u16::from(v) * light / 255) as u8)
                });
            }
        }
        let scenes = self.assets.sprites(SCENES);
        later |= matches!(scenes, Got::Later);
        let scenes = scenes.here();
        // the game has walls first, then things, and then what's on the ground
        things.sort_by_key(|o| match o.kind {
            0..=3 => 0,
            22 => 2,
            _ => 1,
        });
        for o in &things {
            let def = self.assets.object(o.id);
            later |= matches!(def, Got::Later);
            let Some(def) = def.here() else { continue };
            if let Some(s) = scenes.as_ref().and_then(|s| s.get(usize::try_from(def.scene).ok()?)) {
                g.scenery(o, def.size, s);
            } else if def.scene < 0 {
                g.wall(o, def.used);
            }
            if o.kind == 22 && def.sign >= 0 {
                let sign = self.assets.sign(def.sign).then(|s| s.map_or(Got::Never, |s| self.assets.flipped(s, false, false)));
                later |= matches!(sign, Got::Later);
                g.icons.extend(sign.here().map(|sprite| Mark { at: [f64::from(o.x) + 0.5, f64::from(o.y) + 0.5], sprite }));
            }
        }
        out.partial |= later;
        let g = Arc::new(g);
        self.chart = (!later).then(|| (key, g.clone()));
        g
    }

    /// Where a picture of a moment is seen from: the game's own camera if `recorded` and there is one, or
    /// one that turns around the player, or a point, as the game's does.
    pub fn eye(&mut self, p: &mut Picture, t: f64, camera: &Camera, recorded: bool) -> Eye {
        let height = self.rec.screen.view_height();
        let (yaw, pitch, eye) = if let Some(at) = self.loose {
            p.focus = at;
            let up = |pitch| Eye::new(camera.yaw, pitch, distance(pitch, height), camera.scale());
            // it looks down farther where a hill would be in its way
            let mut steps = (0..=255).map(|i| camera.pitch + f64::from(i)).take_while(|v| *v <= STEEPEST);
            let clear = steps.find(|v| self.over_ground(at, &up(*v)));
            let pitch = clear.unwrap_or(STEEPEST);
            (camera.yaw, pitch, up(pitch))
        } else if let Some(s) = p.seen.filter(|_| recorded) {
            p.focus = [s.at[0] * TILE, s.at[1] * TILE, s.at[2]];
            (s.yaw, s.pitch, Eye::new(s.yaw, s.pitch, 0., s.zoom))
        } else {
            let least = self.least_pitch(t);
            p.focus = p.looked_at(camera, height).unwrap_or([p.focus[0], p.focus[1], p.focus[2] + camera.above()]);
            let pitch = if least > least_pitch(0.) { camera.pitch.max(least) } else { camera.pitch };
            (camera.yaw, pitch, Eye::new(camera.yaw, pitch, distance(pitch, height), camera.scale()))
        };
        // where the camera is, on the ground
        let [x, y] = eye.ground();
        let from = [(p.focus[0] + f64::from(x)) / TILE, (p.focus[1] + f64::from(y)) / TILE];
        self.roofs(p, t, from, pitch);
        if let Some(s) = &mut p.screen {
            s.look(yaw);
        }
        match &p.fit {
            Some(fit) => eye.behind(fit, self.size),
            None => eye,
        }
    }

    /// Whether a camera that looks at a point is higher than the ground it's over.
    fn over_ground(&self, at: [f64; 3], eye: &Eye) -> bool {
        let [x, y, up] = eye.place().map(f64::from);
        let (x, y) = ((at[0] + x) / TILE, (at[1] + y) / TILE);
        let recorded = self.rec.scenes.get(self.scene).and_then(|s| s.terrain.height(x, y, 0));
        let ground = recorded.or_else(|| self.outer.height(x, y, 0));
        ground.is_none_or(|g| at[2] + up > f64::from(g) + OVER)
    }

    /// Adds what's above the player, unless there's a roof over them or in the camera's way: the game shows
    /// all of it or none.
    fn roofs(&mut self, p: &mut Picture, t: f64, from: [f64; 2], pitch: f64) {
        let rec = self.rec.clone();
        let Some(now) = self.moment(&rec, t) else { return };
        if self.show.roofs && !self.covered(&now, from, pitch, p) {
            self.upstairs(&now, p);
        }
    }

    fn upstairs(&mut self, now: &Moment, out: &mut Picture) {
        self.ground(now, now.centre.plane + 1..=3, out);
        self.scenery(now, now.centre.plane + 1..=3, out);
    }

    /// Whether the player is under a roof, or the camera would see one on the way to them. It is where
    /// that isn't known. With the camera around something else, that's what counts, as with
    /// the game's Oculus orb.
    fn covered(&mut self, now: &Moment, from: [f64; 2], pitch: f64, out: &mut Picture) -> bool {
        let mut to = [now.centre.x, now.centre.y];
        if let Some(at) = self.loose {
            to = [at[0] / TILE, at[1] / TILE];
        }
        let to = to.map(|v| v.floor() as i32);
        let mut way = vec![to];
        if pitch < STEEP {
            let from = from.map(|v| v.floor() as i32);
            let ([x, y], base) = (from, now.terrain.base);
            if !(0..LOADED).contains(&(x - base.0)) || !(0..LOADED).contains(&(y - base.1)) {
                return true;
            }
            way = line(from, to);
        }
        way.into_iter().any(|[x, y]| {
            let Some(n) = maps::number(x, y).filter(|n| self.maps.get(n) == Some(&true)) else { return true };
            match self.assets.map(n) {
                Got::Here(m) => m.roofed(now.centre.plane, x, y),
                Got::Later => {
                    out.partial = true;
                    true
                }
                Got::Never => true,
            }
        })
    }

    /// How far down the camera has to look at least, near high ground. It follows the player a little behind,
    /// by some of the way each cycle.
    fn least_pitch(&mut self, t: f64) -> f64 {
        let rec = self.rec.clone();
        let Some(scene) = rec.scenes.get(self.scene) else { return 0. };
        let mut least = None;
        for i in (0..CYCLES).rev() {
            let Some(p) = scene.centre(t - f64::from(i) * CYCLE) else { continue };
            let high = self.high(&scene.terrain, p.x.floor() as i32, p.y.floor() as i32, p.plane);
            let ground = scene.terrain.height(p.x, p.y, p.plane).unwrap_or(high);
            let need = least_pitch(f64::from(high - ground));
            least = Some(least.map_or(need, |v| v + (need - v) / if need > v { 24. } else { 80. }));
        }
        least.unwrap_or(0.)
    }

    /// How high the highest ground is, up to four tiles away.
    fn high(&mut self, terrain: &Terrain, x: i32, y: i32, plane: i32) -> f32 {
        *self.highs.entry((x, y, plane)).or_insert_with(|| {
            let near = (x - 4..=x + 4).flat_map(|x| (y - 4..=y + 4).map(move |y| (x, y)));
            let all = near.filter_map(|(x, y)| terrain.corner_height(x, y, terrain.stored_plane(x, y, plane)));
            all.fold(f32::MIN, f32::max)
        })
    }

    /// Asks for what's in the recording from `t` on, a little at a time, without waiting for it. Returns
    /// when to go on from, or None at the end, and whether something there isn't here yet: `more` is for what's far.
    pub fn look_ahead(&mut self, t: f64) -> (Option<f64>, bool) {
        self.assets.cache.wait = std::time::Instant::now();
        self.loose = None;
        let mut picture = self.at(t);
        if self.show.roofs {
            // the camera can be moved until then
            let rec = self.rec.clone();
            if let Some(now) = Moment::new(&rec, self.scene, t, self.past) {
                self.upstairs(&now, &mut picture);
            }
        }
        self.more = picture.more;
        let mut later = picture.partial;
        for id in picture.textures() {
            later |= matches!(self.assets.texture(id as i32), Got::Later);
        }
        // what's far away here is finished first
        let next = if self.unfinished { t } else { t + 0.2 };
        (Some(next).filter(|t| *t < self.rec.duration), later)
    }

    /// A model at a moment of its animations, which start at a frame and a time.
    fn mesh(&mut self, key: &Key, action: Option<(i32, usize)>, movement: Option<(i32, usize)>) -> Got<Arc<Mesh>> {
        let pose = Pose { key: key.clone(), action, movement };
        if let Some((m, used)) = self.meshes.get_mut(&pose) {
            *used = self.pictures;
            return Got::Here(m.clone());
        }
        // all of it is asked for before any of it is waited for
        let thing = self.assets.thing(key);
        let mut load = |a: Option<(i32, usize)>| {
            let Some((id, frame)) = a else { return Got::Here(None) };
            let sequence = here!(self.assets.sequence(id));
            // one that can't be read leaves the model as it stands
            match self.assets.moves(id, &sequence) {
                Got::Here(m) => Got::Here(Some((sequence, m, frame))),
                Got::Later => Got::Later,
                Got::Never => Got::Here(None),
            }
        };
        let (a, m) = (load(action), load(movement));
        let (thing, a, m) = (here!(thing), here!(a), here!(m));
        type Loaded = Option<(Arc<Sequence>, Moves, usize)>;
        fn at(a: &Loaded) -> Option<At<'_>> {
            a.as_ref().map(|(sequence, moves, frame)| At { sequence, moves, frame: *frame })
        }
        if self.bare {
            let mesh = Arc::new(bare(&thing));
            self.meshes.insert(pose, (mesh.clone(), 0));
            return Got::Here(mesh);
        }
        let mesh = Arc::new(standing(key, &thing, at(&a), at(&m)));
        self.keep(pose, mesh.clone());
        Got::Here(mesh)
    }

    fn keep(&mut self, pose: Pose, mesh: Arc<Mesh>) {
        self.corners += mesh.corners();
        self.meshes.insert(pose, (mesh, self.pictures));
        if self.corners > self.keep {
            self.forget();
        }
    }

    /// Lets go of the meshes used longest ago, a few at a time so memory stays even.
    fn forget(&mut self) {
        let all = self.meshes.values().map(|m| (m.1, m.0.corners())).collect();
        let until = forgotten(all, KEEP - SPARE, self.pictures.saturating_sub(LATELY));
        let old: Vec<_> = self.meshes.extract_if(|_, m| m.1 < until).collect();
        // that many take a while to free
        std::thread::spawn(move || drop(old));
        self.corners = self.meshes.values().map(|m| m.0.corners()).sum();
        // a crowd can need more
        self.keep = KEEP.max(self.corners + SPARE);
    }

    /// Which frame of an animation shows: `None` if there's no such animation, and `Never` if it's over.
    fn frame(&mut self, id: i32, start: i32, ran: f64, repeat: bool) -> Got<Option<(i32, usize)>> {
        if id < 0 {
            return Got::Here(None);
        }
        match self.assets.sequence(id) {
            Got::Here(s) => frame_at(&s, start, ran, repeat).map_or(Got::Never, |f| Got::Here(Some((id, f)))),
            Got::Later => Got::Later,
            Got::Never => Got::Here(None),
        }
    }

    /// Someone who's near, if they are.
    fn standing<'a>(&mut self, a: &Actor, now: &Moment, rec: &'a Recording) -> Option<Present<'a>> {
        let mut s = a.sample(now.t).filter(|s| s.plane == now.centre.plane && now.shows(s.x, s.y))?;
        let look = rec.look(&a.name, now.t);
        let npc = look.map(|l| l.npc).filter(|n| *n >= 0).unwrap_or(if s.npc >= 0 { s.npc } else { a.npc });
        let (size, first) = if npc < 0 { (1, false) } else { self.assets.npc(npc).here().map_or((1, false), |d| (d.size, d.first)) };
        if !s.fine {
            let off = f64::from(size - 1) / 2.;
            (s.x, s.y) = (s.x + off, s.y + off);
        }
        Some(Present { s, look, npc, size, first })
    }

    fn people(&mut self, now: &Moment, rec: &Recording, out: &mut Picture) {
        let mut all = vec![];
        for (i, a) in now.scene.actors.iter().enumerate() {
            let Some(Present { s, look, npc, size, first }) = self.standing(a, now, rec) else { continue };
            #[cfg(test)]
            out.who.extend(a.sample(now.t).map(|s| (a.name.clone(), s)));
            let person = Person {
                at: [s.x * TILE, s.y * TILE, now.height(s.x, s.y)],
                sample: s,
                hits: a.hits_at(now.t),
                says: a.says_at(now.t),
                icons: a.icons_at(now.t),
            };
            signs::over(&mut self.assets, &person, out);
            let order = turn(&a.name, npc, look.is_some(), first);
            let middle = |v: f64| (v * TILE).round() as i32;
            let tile = Some((middle(s.x), middle(s.y))).filter(|(x, y)| size == 1 && x & 127 == 64 && y & 127 == 64);
            all.push(((order, s.slot, i), tile, (s, npc, look)));
        }
        for (_, _, (s, npc, look)) in one_to_a_tile(all).into_iter().take(MOST) {
            let at = [s.x * TILE, s.y * TILE, now.height(s.x, s.y)];
            match self.person(&s, npc, look, now.t) {
                Got::Here(mesh) => out.people.push(Placed { mesh, at, yaw: s.orientation, pitch: 0, low: false }),
                Got::Later => out.partial = true,
                Got::Never => {}
            }
            let Some(g) = s.graphic else { continue };
            match self.spell(g.id, 0, now.t - g.start, false) {
                Got::Here((mesh, turned)) => {
                    let at = [at[0], at[1], at[2] + f64::from(g.height)];
                    out.pass(Got::Here(mesh), at, s.orientation + turned, 0);
                }
                Got::Later => out.partial = true,
                Got::Never => {}
            }
        }
    }

    fn size(&mut self, npc: i32) -> i32 {
        self.assets.npc(npc).here().map_or(1, |d| d.size)
    }

    fn person(&mut self, s: &Sample, npc: i32, look: Option<&Look>, t: f64) -> Got<Arc<Mesh>> {
        let action = here!(self.frame(s.animation, s.frame, t - s.frame_start, true));
        let movement = here!(self.frame(s.pose, 0, t - s.pose_start, true));
        let key = if npc >= 0 {
            Key::Npc(npc)
        } else {
            let Some(look) = look else { return Got::Never };
            // an animation can put a tool in their hands, or empty them
            let (mut weapon, mut shield) = (-1, -1);
            if let Some((id, _)) = action {
                let d = here!(self.assets.sequence(id));
                (weapon, shield) = holding(&d);
            }
            Key::Player(look.clone(), weapon, shield)
        };
        self.mesh(&key, action, movement)
    }

    /// An effect's mesh, and how far it's turned.
    fn spell(&mut self, id: i32, start: i32, ran: f64, repeat: bool) -> Got<(Arc<Mesh>, i32)> {
        let key = Key::Spot(id);
        let thing = here!(self.assets.thing(&key));
        let frame = here!(self.frame(thing.animation, start, ran, repeat));
        Got::Here((here!(self.mesh(&key, frame, None)), thing.turned))
    }

    fn drops(&mut self, now: &Moment, out: &mut Picture) {
        let mut piles: BTreeMap<(i32, i32), Vec<&Drop>> = BTreeMap::new();
        for d in now.scene.drops.iter().filter(|d| now.t >= d.start && now.t < d.end && d.plane == now.centre.plane) {
            let (x, y) = (f64::from(d.x) + 0.5, f64::from(d.y) + 0.5);
            if now.shows(x, y) {
                piles.entry((d.x, d.y)).or_default().push(d);
            }
        }
        for ((x, y), all) in piles {
            let mut dearest: Option<(i64, usize)> = None;
            for (i, d) in all.iter().enumerate() {
                let price = self.price(d);
                out.partial |= matches!(price, Got::Later);
                let Got::Here(price) = price else { continue };
                if dearest.is_none_or(|(most, _)| price > most) {
                    dearest = Some((price, i));
                }
            }
            let up = self.table(now, x, y);
            let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let at = [x * TILE, y * TILE, now.height(x, y) + f64::from(up)];
            for d in on_top(&all, dearest.map_or(0, |d| d.1), |d| d.id) {
                let mesh = self.mesh(&Key::Item(d.id, d.quantity), None, None);
                out.pass(mesh, at, 0, 0);
            }
        }
    }

    /// What the game goes by for which of the items on a tile are shown.
    fn price(&mut self, d: &Drop) -> Got<i64> {
        let own = here!(self.assets.item(d.id));
        let price = if own.note[1] >= 0 { here!(self.assets.item(own.note[0])).price } else { own.price };
        let stacks = own.stacks || own.note[1] >= 0;
        Got::Here(i64::from(price) * if stacks { i64::from(d.quantity) + 1 } else { 1 })
    }

    /// How high what's on a tile is, for something dropped on it.
    fn table(&mut self, now: &Moment, x: i32, y: i32) -> f32 {
        let mut up = 0f32;
        let (sx, sy) = (x.div_euclid(SQUARE), y.div_euclid(SQUARE));
        for key in (sx - 1..=sx).flat_map(|sx| (sy - 1..=sy).map(move |sy| (now.centre.plane, sx, sy))) {
            for i in self.squares.get(&key).cloned().unwrap_or_default() {
                let Some(track) = now.scene.objects.get(i) else { continue };
                let Some(o) = last_by(track, now.t, |o| o.t).map(|j| &track[j]) else { continue };
                if !o.present || !matches!(o.kind, 10 | 11) || o.x > x || o.y > y {
                    continue;
                }
                let Some(def) = self.assets.object(o.id).here().filter(|d| d.table) else { continue };
                let (cx, cy) = Assets::centre(&def, o);
                if f64::from(x) + 0.5 < 2. * cx - f64::from(o.x) && f64::from(y) + 0.5 < 2. * cy - f64::from(o.y) {
                    // what moves has no height
                    if let Some((p, false)) = self.object(now, o).here() {
                        up = up.max(p.mesh.about().top);
                    }
                }
            }
        }
        up
    }

    fn effects(&mut self, now: &Moment, out: &mut Picture) {
        let mut left = MOST;
        for e in now.scene.effects_at(now.t) {
            let Some(p) = e.at(now.scene, now.centre.plane, now.t, |npc| self.size(npc), |x, y| now.height(x, y)) else { continue };
            if !now.shows(p.x, p.y) || left == 0 {
                continue;
            }
            left -= 1;
            match self.spell(e.id, e.frame, now.t - e.start + e.ran, true) {
                Got::Here((mesh, turned)) => {
                    out.pass(Got::Here(mesh), [p.x * TILE, p.y * TILE, p.height], p.yaw + turned, p.pitch);
                }
                Got::Later => out.partial = true,
                Got::Never => {}
            }
        }
    }

    /// Goes through the squares that are shown. What the far ones lack isn't waited for.
    fn each(
        &mut self,
        now: &Moment,
        planes: RangeInclusive<i32>,
        out: &mut Picture,
        mut f: impl FnMut(&mut Self, (i32, i32, i32), bool, &mut Picture),
    ) {
        let [near, far] = now.squares(planes);
        for key in near {
            f(self, key, false, out);
        }
        let (partial, wait, ahead) = (out.partial, self.assets.cache.wait, self.assets.cache.ahead);
        (self.assets.cache.wait, self.assets.cache.ahead) = (Instant::now(), true);
        // a picture that lacks something isn't shown, unless the camera is loose: what it lacks comes first
        let slice = if out.partial && self.loose.is_none() { Duration::ZERO } else { self.slice };
        self.until.get_or_insert(self.assets.cache.wait + slice);
        out.partial = false;
        for key in far {
            f(self, key, true, out);
        }
        out.more |= out.partial;
        out.partial = partial;
        (self.assets.cache.wait, self.assets.cache.ahead) = (wait, ahead);
    }

    /// Whether there's no time left to make something far away in this picture. One thing always is, so it
    /// gets done on a slow computer too.
    fn late(&mut self, far: bool) -> bool {
        let late = far && self.until.is_some_and(|t| Instant::now() > t) && std::mem::replace(&mut self.over, true);
        self.unfinished |= late;
        late
    }

    /// Whether the textures of something far away are here.
    fn textured(&mut self, mesh: &Mesh) -> bool {
        let mut here = true;
        for t in &mesh.about().textures {
            here &= !matches!(self.assets.texture(*t as i32 - 1), Got::Later);
        }
        here
    }

    /// Adds the ground of a square, once it's made: `make` gives nothing if it can't be yet.
    fn put_floor(
        &mut self,
        (tops, low): (bool, bool),
        key: (i32, i32, i32),
        far: bool,
        out: &mut Picture,
        make: impl FnOnce(&mut Self) -> Option<Mesh>,
    ) {
        let kept = |s: &Self| if tops { s.tops.get(&key).cloned() } else { s.floors.get(&key).cloned() };
        let mesh = if let Some(m) = kept(self) {
            m
        } else {
            let mesh = if self.late(far) { None } else { make(self) };
            let Some(mesh) = mesh.filter(|m| !far || self.textured(m)) else {
                out.partial = true;
                return;
            };
            let mesh = Arc::new(mesh);
            if tops { &mut self.tops } else { &mut self.floors }.insert(key, mesh.clone());
            mesh
        };
        if !mesh.solid.is_empty() {
            let at = [f64::from(key.1 * SQUARE) * TILE, f64::from(key.2 * SQUARE) * TILE, 0.];
            out.floor.push(Placed { mesh, at, yaw: 0, pitch: 0, low });
        }
    }

    fn ground(&mut self, now: &Moment, planes: RangeInclusive<i32>, out: &mut Picture) {
        self.each(now, planes, out, |s, key @ (plane, sx, sy), far, out| {
            let (x0, y0) = (sx * SQUARE, sy * SQUARE);
            s.put_floor((false, plane <= now.centre.plane), key, far, out, |s| {
                if now.is_past((sx, sy)) && matches!(s.fill(now, (sx, sy)), Got::Later) {
                    return None;
                }
                let terrain = s.land(now, x0, y0);
                let mut tiles = vec![];
                for (x, y) in (x0..x0 + SQUARE).flat_map(|x| (y0..y0 + SQUARE).map(move |y| (x, y))) {
                    // a bridge's planes are each kept one higher
                    if plane == 3 && terrain.is_bridge(x, y) {
                        continue;
                    }
                    if plane == 0 && terrain.is_bridge(x, y) {
                        tiles.extend(terrain.tile(x, y, 0));
                    }
                    tiles.extend(terrain.tile(x, y, terrain.stored_plane(x, y, plane)));
                }
                Some(floor(&tiles, [x0, y0], true))
            });
        });
    }

    /// The ground from the planes above that the game shows from the player's too, whatever roofs do: the
    /// tops of walls, say.
    fn tops(&mut self, now: &Moment, out: &mut Picture) {
        self.each(now, now.centre.plane..=now.centre.plane, out, |s, key @ (plane, sx, sy), far, out| {
            let (x0, y0) = (sx * SQUARE, sy * SQUARE);
            let known = maps::number(x0, y0).is_some_and(|n| s.maps.get(&n) == Some(&true));
            if !known || (now.is_past((sx, sy)) && s.filled.get(&(sx, sy)) != Some(&true)) {
                return;
            }
            s.put_floor((true, false), key, far, out, |s| {
                let map = maps::number(x0, y0).and_then(|n| s.assets.map(n).here())?;
                let terrain = s.land(now, x0, y0);
                let mut tiles = vec![];
                for (x, y) in (x0..x0 + SQUARE).flat_map(|x| (y0..y0 + SQUARE).map(move |y| (x, y))) {
                    let above = terrain.stored_plane(x, y, plane) + 1..=3;
                    tiles.extend(above.filter(|p| map.shown(*p, x, y)).filter_map(|p| terrain.tile(x, y, p)));
                }
                Some(floor(&tiles, [x0, y0], true))
            });
        });
    }

    /// A map, if it's of the same build as the scene, with what it adds.
    fn fitting(&mut self, now: &Moment, n: u32) -> Got<Arc<Map>> {
        let known = self.maps.get(&n).copied();
        // it could have been looked at when nothing past what's recorded was shown
        if let Some(fits) = known.filter(|fits| !fits || now.past == 0 || self.maker.maps.contains_key(&n)) {
            return if fits { self.assets.map(n) } else { Got::Never };
        }
        let map = match self.assets.map(n) {
            Got::Later => return Got::Later,
            got => got.here(),
        };
        let mut fits = map.as_ref().map_or(Some(false), |m| m.fits(n, now.scene));
        if fits.is_none() && now.past > 0 {
            // there's nothing recorded on it to tell by, but there is on those next to it
            let ends = [0, LOADED / 2, LOADED - 1];
            let near = ends.iter().flat_map(|x| ends.map(|y| (now.base[0] + x, now.base[1] + y)));
            for n in near.filter_map(|(x, y)| maps::number(x, y)).collect::<HashSet<_>>() {
                let m = match self.assets.map(n) {
                    Got::Later => return Got::Later,
                    got => got.here(),
                };
                if m.is_some_and(|m| m.fits(n, now.scene) == Some(true)) {
                    fits = Some(true);
                }
            }
        }
        let map = map.filter(|_| fits == Some(true));
        self.maps.insert(n, map.is_some());
        let Some(map) = map else { return Got::Never };
        for o in map.under_bridges(now.scene).into_iter().filter(|_| known.is_none()) {
            self.squares.entry(square(now.scene, &o)).or_default().push(now.scene.objects.len() + self.added.len());
            self.added.push(o);
        }
        if now.past > 0 {
            for o in map.things.iter().filter(|o| !now.within(o.x, o.y, 0) && now.within(o.x, o.y, now.past)) {
                // what's under a bridge is kept on the top plane, and the rest of it one lower
                let plane = if map.bridge(o.x, o.y) { (o.plane + 3) % 4 } else { o.plane };
                let shown = if plane == 3 && map.bridge(o.x, o.y) { 0 } else { plane };
                let key = (shown, o.x.div_euclid(SQUARE), o.y.div_euclid(SQUARE));
                self.squares.entry(key).or_default().push(now.scene.objects.len() + self.added.len());
                self.added.push(Object { plane, ..o.clone() });
            }
            self.maker.add(n, map.clone());
        }
        Got::Here(map)
    }

    /// Makes the ground of a square past what's recorded.
    fn fill(&mut self, now: &Moment, square: (i32, i32)) -> Got<()> {
        if let Some(f) = self.filled.get(&square) {
            return if *f { Got::Here(()) } else { Got::Never };
        }
        let at = [square.0 * SQUARE, square.1 * SQUARE];
        let ends = [-AROUND, SQUARE - 1 + AROUND];
        let (mut own, mut later) = (false, false);
        for n in
            ends.iter().flat_map(|x| ends.map(|y| (at[0] + x, at[1] + y))).filter_map(|(x, y)| maps::number(x, y)).collect::<HashSet<_>>()
        {
            match self.fitting(now, n) {
                Got::Here(_) => own |= maps::number(at[0], at[1]) == Some(n),
                Got::Later => later = true,
                Got::Never => {}
            }
        }
        if later || (own && !self.maker.ready(&mut self.assets, square)) {
            return Got::Later;
        }
        if own {
            self.maker.fill(&mut self.outer, at, SQUARE, |plane, x, y| now.terrain.kept(plane, x, y));
        }
        self.filled.insert(square, own);
        if own { Got::Here(()) } else { Got::Never }
    }

    /// Reads the maps of what the game had loaded, for what the recording lacks from them.
    fn read_maps(&mut self, now: &Moment, out: &mut Picture) {
        if now.scene.terrain.instance {
            return;
        }
        let [near, _] = now.squares(0..=0);
        for n in near.into_iter().filter_map(|(_, x, y)| maps::number(x * SQUARE, y * SQUARE)).collect::<HashSet<_>>() {
            out.partial |= matches!(self.fitting(now, n), Got::Later);
        }
    }

    /// What the maps added: scenery under bridges, and what's shown from above.
    #[cfg(test)]
    pub fn added(&self) -> (Vec<[i32; 4]>, Vec<[i32; 3]>) {
        let above = self.above.values().flatten().filter_map(|i| self.rec.scenes[self.scene].objects.get(*i)?.first());
        (self.added.iter().map(|o| [o.id, o.x, o.y, o.plane]).collect(), above.map(|o| [o.x, o.y, o.plane]).collect())
    }

    /// Scenery from the planes above one that the game shows from there too, by its square.
    fn above(&mut self, now: &Moment, key: (i32, i32, i32)) -> Vec<usize> {
        let (plane, x, y) = key;
        let Some(n) = maps::number(x * SQUARE, y * SQUARE).filter(|n| self.maps.get(n) == Some(&true)) else { return vec![] };
        let Got::Here(map) = self.assets.map(n) else { return vec![] };
        let (squares, added, outer) = (&self.squares, &self.added, &self.outer);
        let terrain = if now.is_past((x, y)) { outer } else { now.terrain };
        let recorded = now.scene.objects.len();
        let find = || {
            let all = (plane + 1..=3).filter_map(|p| squares.get(&(p, x, y))).flatten().copied();
            let shown = |i: &usize| {
                let o =
                    if *i < recorded { now.scene.objects[*i].first() } else { added.get(*i - recorded).filter(|_| now.is_past((x, y))) };
                let Some(o) = o else { return false };
                let up = o.plane + i32::from(terrain.is_bridge(o.x, o.y));
                let ground = terrain.stored_height(f64::from(o.x), f64::from(o.y), up.min(3));
                map.shown(up, o.x, o.y) && ground.is_some()
            };
            all.filter(shown).collect()
        };
        if now.is_past((x, y)) && self.filled.get(&(x, y)) != Some(&true) {
            // its ground isn't made yet
            return vec![];
        }
        self.above.entry(key).or_insert_with(find).clone()
    }

    fn scenery(&mut self, now: &Moment, planes: RangeInclusive<i32>, out: &mut Picture) {
        self.read_maps(now, out);
        let [near, _] = now.squares(planes.clone());
        if self.prepare(now, &near) && self.loose.is_none() {
            // it's all been asked for, and there's no picture without it
            out.partial = true;
            return;
        }
        self.each(now, planes, out, |s, key, far, out| s.scenery_of(now, key, far, out));
    }

    /// Makes the scenery of some squares that stands still, on several threads: a scene has thousands of pieces
    /// when it's first shown. What moves is left to `object`, and so are a few that are new. True if some of it
    /// isn't here yet.
    fn prepare(&mut self, now: &Moment, squares: &[Square]) -> bool {
        if self.bare {
            return false;
        }
        let made = |s: &Self, k: &Square| s.sets.get(&(now.centre.plane, *k)).is_some_and(|s| s.time[0] <= now.t && now.t < s.time[1]);
        let mut new = vec![];
        for i in squares.iter().filter(|k| !made(self, k)).filter_map(|k| self.squares.get(k)).flatten() {
            let Some(track) = now.scene.objects.get(*i) else { continue };
            let Some(j) = last_by(track, now.t, |o| o.t).filter(|j| track[*j].present) else { continue };
            if !self.moving.contains(i) && !self.placed.contains_key(&(*i, j)) {
                new.push(((*i, j), &track[j]));
            }
        }
        if new.len() < 2 * FEW {
            return false;
        }
        if matches!(self.assets.object(new[0].1.id), Got::Later) {
            // no definitions are here yet
            return true;
        }
        let (mut found, mut waits) = (vec![], false);
        for (at, o) in new {
            let Got::Here(def) = self.assets.object(o.id) else { continue };
            let Got::Here(thick) = self.thick(now, o) else { continue };
            match self.scenery_frame(o, now.t, thick) {
                Got::Here((key, None)) => found.push((at, o, def, key)),
                Got::Later => waits = true,
                _ => {}
            }
        }
        let keys: HashSet<&Key> = found.iter().map(|f| &f.3).collect();
        let keys: Vec<Key> = keys.into_iter().cloned().collect();
        let later = self.assets.build(keys.clone());
        found.retain(|f| !later.contains(&f.3));

        // those that look the same wherever they are
        let pose = |key: Key| Pose { key, action: None, movement: None };
        let flat: HashSet<&Key> = found.iter().filter(|f| !f.2.contoured).map(|f| &f.3).collect();
        let still = keys.iter().filter(|k| flat.contains(k)).map(|k| pose(k.clone())).filter(|p| !self.meshes.contains_key(p));
        let still: Vec<Pose> = still.collect();
        let things: Vec<_> = still.into_iter().filter_map(|p| Some((self.assets.thing(&p.key).here()?, p))).collect();
        let meshes = hands::each(&things, things.len() / FEW, |(thing, p)| Arc::new(standing(&p.key, thing, None, None)));
        for ((_, p), mesh) in things.into_iter().zip(meshes) {
            self.keep(p, mesh);
        }

        // and those that follow the ground
        let mut lying = vec![];
        for (at, o, def, key) in found.into_iter().filter(|f| f.2.contoured) {
            let ([x, y], plane) = self.place(now, o, &def);
            if let (Got::Here(thing), Some(height)) = (self.assets.thing(&key), self.stored_height(now, x, y, plane)) {
                lying.push((at, thing, o.kind, [x, y], (plane, height)));
            }
        }
        let this = &*self;
        let meshes = hands::each(&lying, lying.len() / FEW, |(_, thing, kind, at, on)| {
            let (mesh, waits) = this.contoured(now, thing, *kind, *at, *on);
            mesh.about();
            (!waits).then(|| Arc::new(mesh))
        });
        for ((at, _, _, [x, y], (_, height)), mesh) in lying.into_iter().zip(meshes) {
            if let Some(mesh) = mesh {
                let middle = [x * TILE, y * TILE, f64::from(height)];
                self.placed.insert(at, Some(Placed { mesh, at: middle, yaw: 0, pitch: 0, low: false }));
            }
        }
        waits || !later.is_empty()
    }

    /// Where the middle of a piece of scenery is, and the plane its ground is stored on.
    fn place(&self, now: &Moment, o: &Object, def: &ObjectDef) -> ([f64; 2], i32) {
        let (x, y) = Assets::centre(def, o);
        ([x, y], if self.under(now, o) { 0 } else { self.land(now, o.x, o.y).stored_plane(o.x, o.y, o.plane) })
    }

    /// A thing that follows the ground, and whether some of that isn't made yet.
    fn contoured(&self, now: &Moment, thing: &Thing, kind: i32, [x, y]: [f64; 2], (plane, height): (i32, f32)) -> (Mesh, bool) {
        let posed = anim::pose(&thing.lit, thing.lit.model.vertices.clone(), None, None);
        let waits = Cell::new(false);
        let ground = |dx: f32, dy: f32| {
            let (x, y) = (x + f64::from(dx) / TILE, y + f64::from(dy) / TILE);
            self.stored_height(now, x, y, plane).map_or_else(
                || {
                    waits.set(waits.get() || self.waits_past(now, x, y));
                    0.
                },
                |h| h - height,
            )
        };
        let mesh = build(thing, &posed, true, lift(kind), ground);
        (mesh, waits.get())
    }

    fn scenery_of(&mut self, now: &Moment, key: (i32, i32, i32), far: bool, out: &mut Picture) {
        let (plane, x, y) = key;
        // it stands on the ground there
        if now.is_past((x, y)) && self.filled.get(&(x, y)) != Some(&true) {
            if !self.filled.contains_key(&(x, y)) && !self.late(far) {
                self.fill(now, (x, y));
            }
            out.partial |= !self.filled.contains_key(&(x, y));
            return;
        }
        if far && !now.is_past((x, y)) && !now.scene.terrain.instance {
            let n = maps::number(x * SQUARE, y * SQUARE);
            out.partial |= n.is_some_and(|n| matches!(self.fitting(now, n), Got::Later));
        }
        let set = (now.centre.plane, key);
        let kept = self.sets.get(&set).filter(|s| s.time[0] <= now.t && now.t < s.time[1]).cloned();
        out.sets.extend(kept.iter().filter(|s| !s.things.is_empty() || !s.under.is_empty()).cloned());
        let mut tracks = kept.as_ref().map_or_else(|| self.squares.get(&key).cloned().unwrap_or_default(), |s| s.moving.clone());
        // maps can add to it
        let known = now.scene.terrain.instance || maps::number(x * SQUARE, y * SQUARE).is_none_or(|n| self.maps.contains_key(&n));
        let mut whole = (kept.is_none() && known).then(Set::new);
        if kept.is_none() && plane >= now.centre.plane {
            let above = self.above(now, (now.centre.plane, x, y));
            if plane == now.centre.plane {
                tracks.extend(above);
            } else {
                // it's there already
                tracks.retain(|i| !above.contains(i));
            }
        }
        for i in tracks {
            let added;
            let (j, o) = if let Some(track) = now.scene.objects.get(i) {
                let shown = last_by(track, now.t, |o| o.t);
                if let Some(s) = &mut whole {
                    s.until_change(track, shown);
                }
                let Some(j) = shown else { continue };
                (j, &track[j])
            } else {
                added = self.added[i - now.scene.objects.len()].clone();
                (0, &added)
            };
            if !o.present {
                continue;
            }
            let placed = if let Some(p) = self.placed.get(&(i, j)) {
                p.clone()
            } else {
                if !self.moving.contains(&i) && self.late(far) {
                    (out.partial, whole) = (true, None);
                    continue;
                }
                match self.object(now, o) {
                    Got::Here((p, moves)) => {
                        if far && !self.textured(&p.mesh) {
                            (out.partial, whole) = (true, None);
                            continue;
                        }
                        if moves {
                            self.moving.insert(i);
                        } else {
                            self.placed.insert((i, j), Some(p.clone()));
                        }
                        Some(p)
                    }
                    Got::Later => {
                        whole = None;
                        // at the edge of what's recorded it waits for the ground past that
                        if self.waits {
                            out.more = true;
                        } else {
                            out.partial = true;
                        }
                        None
                    }
                    Got::Never => {
                        self.placed.insert((i, j), None);
                        None
                    }
                }
            };
            if let Some(mut p) = placed {
                let under = self.under(now, o);
                p.low = under || plane < now.centre.plane || lies(o.kind, &p.mesh);
                if let Some(s) = &mut whole {
                    if self.moving.contains(&i) {
                        s.moving.push(i);
                    } else {
                        if under { &mut s.under } else { &mut s.things }.push(p.clone());
                    }
                }
                if under { out.under.push(p) } else { out.things.push(p) }
            }
        }
        if let Some(s) = whole {
            self.sets.insert(set, Arc::new(s.made()));
        }
    }

    /// Whether a piece of scenery is really below a bridge.
    fn under(&self, now: &Moment, o: &Object) -> bool {
        o.plane == 3 && self.land(now, o.x, o.y).is_bridge(o.x, o.y)
    }

    /// Whether there's ground at a point that isn't made yet.
    fn waits_past(&self, now: &Moment, x: f64, y: f64) -> bool {
        let square = ((x.floor() as i32).div_euclid(SQUARE), (y.floor() as i32).div_euclid(SQUARE));
        now.is_past(square) && now.shows(x, y) && !self.filled.contains_key(&square)
    }

    /// How thick the wall is that something hangs on.
    fn thick(&mut self, now: &Moment, o: &Object) -> Got<i32> {
        if !matches!(o.kind, 5 | 6 | 8) {
            return Got::Here(0);
        }
        let shown = if self.under(now, o) { 0 } else { o.plane };
        let recorded = now.scene.objects.len();
        let near = self.squares.get(&(shown, o.x.div_euclid(SQUARE), o.y.div_euclid(SQUARE))).into_iter().flatten();
        let wall = near.filter_map(|i| {
            let Some(track) = now.scene.objects.get(*i) else { return self.added.get(*i - recorded) };
            last_by(track, now.t, |o| o.t).map(|j| &track[j])
        });
        let on = |w: &&Object| w.present && w.kind <= 3 && (w.x, w.y, w.plane) == (o.x, o.y, o.plane);
        let Some(id) = wall.filter(on).map(|w| w.id).next() else { return Got::Here(THICK) };
        match self.assets.object(id) {
            Got::Here(d) => Got::Here(d.thick),
            Got::Later => Got::Later,
            Got::Never => Got::Here(THICK),
        }
    }

    /// A piece of scenery in its place, and whether it moves.
    fn object(&mut self, now: &Moment, o: &Object) -> Got<(Placed, bool)> {
        self.waits = false;
        let def = here!(self.assets.object(o.id));
        let ([x, y], plane) = self.place(now, o, &def);
        let thick = here!(self.thick(now, o));
        let Some(height) = self.stored_height(now, x, y, plane) else {
            // nothing floats where there's no ground
            if !self.waits_past(now, x, y) {
                return Got::Never;
            }
            // its files are asked for now: they count as part of what's recorded
            let (key, frame) = here!(self.scenery_frame(o, now.t, thick));
            let mesh = here!(self.mesh(&key, frame, None));
            self.waits = self.textured(&mesh);
            return Got::Later;
        };
        let at = [x * TILE, y * TILE, f64::from(height)];
        let (key, frame) = here!(self.scenery_frame(o, now.t, thick));
        let mesh = if frame.is_none() && def.contoured && !self.bare {
            let thing = here!(self.assets.thing(&key));
            let (mesh, waits) = self.contoured(now, &thing, o.kind, [x, y], (plane, height));
            if waits {
                self.waits = self.textured(&mesh);
                return Got::Later;
            }
            Arc::new(mesh)
        } else {
            here!(self.mesh(&key, frame, None))
        };
        Got::Here((Placed { mesh, at, yaw: 0, pitch: 0, low: false }, frame.is_some()))
    }

    fn scenery_frame(&mut self, o: &Object, t: f64, thick: i32) -> Got<(Key, Option<(i32, usize)>)> {
        let own = here!(self.assets.object(o.id)).animation;
        let animation = if o.animation >= 0 { o.animation } else { own };
        let frame = here!(self.frame(animation, 0, t - o.animated, true));
        Got::Here((Key::Object { id: o.id, kind: o.kind, orientation: o.orientation, thick }, frame))
    }

    fn on_boats(&mut self, now: &Moment, out: &mut Picture) {
        for m in &now.boats {
            let yaw = -super::recording::angle(m.at.heading) & 2047;
            let (width, length) = (f64::from(m.boat.size.0), f64::from(m.boat.size.1));
            let deck = self.decks.entry(m.index).or_insert_with(|| {
                let h = |p: i32, x: i32, y: i32| m.boat.height(f64::from(x), f64::from(y), p);
                let tiles = m.boat.deck.tiles.iter().filter(|t| (0..=3).contains(&t.0)).map(|(p, x, y, entry)| {
                    let heights = [h(*p, *x, *y), h(*p, x + 1, *y), h(*p, x + 1, y + 1), h(*p, *x, y + 1)];
                    Tile { x: *x, y: *y, entry, heights }
                });
                let mut mesh = floor(&tiles.collect::<Vec<_>>(), [0, 0], false);
                for v in &mut mesh.solid {
                    v.at = [v.at[0] - (width / 2. * TILE) as f32, v.at[1] - (length / 2. * TILE) as f32, v.at[2]];
                }
                Arc::new(mesh)
            });
            let at = [m.at.x * TILE, m.at.y * TILE, m.base];
            out.floor.push(Placed { mesh: deck.clone(), at, yaw, pitch: 0, low: true });
            let Some(i) = last_by(&m.boat.looks, now.t, |l| l.0) else { continue };
            for o in &m.boat.looks[i].1 {
                let Some(def) = self.assets.object(o.id).here() else { continue };
                let (x, y) = Assets::centre(&def, o);
                let height = m.base + f64::from(m.boat.height(x, y, o.plane));
                let (x, y) = m.boat.place(m.at, x, y);
                let mesh = self.scenery_frame(o, now.t, THICK).then(|(key, frame)| self.mesh(&key, frame, None));
                match mesh {
                    Got::Here(mesh) => {
                        let low = lies(o.kind, &mesh);
                        out.things.push(Placed { mesh, at: [x * TILE, y * TILE, height], yaw, pitch: 0, low });
                    }
                    Got::Later => out.partial = true,
                    Got::Never => {}
                }
            }
        }
    }
}

impl Picture {
    /// What the camera was around, for one that turns around that to see the same: `camera` as it was given
    /// to `eye`.
    pub fn around(&self, eye: &Eye, camera: Camera, height: f64) -> [f64; 3] {
        let far = distance(camera.pitch, height) - f64::from(eye.distance);
        let ([x, y], (sin, cos)) = (ahead(camera.yaw), Camera::radians(camera.pitch).sin_cos());
        [self.focus[0] + x * cos * far, self.focus[1] + y * cos * far, self.focus[2] - sin * far]
    }

    /// What the game's own camera looks at, a little behind the player as they move, for a camera with
    /// another zoom. `None` if it's somewhere else, as in a scene that moves it.
    fn looked_at(&self, camera: &Camera, height: f64) -> Option<[f64; 3]> {
        let (s, own) = (self.seen?, self.orbit()?);
        let ((sin_yaw, cos_yaw), (sin_pitch, cos_pitch)) = (Camera::radians(s.yaw).sin_cos(), Camera::radians(s.pitch).sin_cos());
        let far = distance(s.pitch, height);
        let (x, y) = (s.at[0] * TILE - far * cos_pitch * sin_yaw, s.at[1] * TILE + far * cos_pitch * cos_yaw);
        let up = s.at[2] - far * sin_pitch;
        let near = (x - self.focus[0]).hypot(y - self.focus[1]) < 500. && (up - self.focus[2] - own.above()).abs() < 250.;
        near.then_some([x, y, up + camera.above() - own.above()])
    }

    /// The game's own camera as one that turns around the player.
    pub fn orbit(&self) -> Option<Camera> {
        self.seen.map(|s| Camera { yaw: s.yaw.rem_euclid(2048.), pitch: s.pitch, zoom: Camera::zoom_of(s.zoom) })
    }

    fn pass(&mut self, mesh: Got<Arc<Mesh>>, at: [f64; 3], yaw: i32, pitch: i32) {
        match mesh {
            Got::Here(mesh) => self.passing.push(Placed { mesh, at, yaw, pitch, low: false }),
            Got::Later => self.partial = true,
            Got::Never => {}
        }
    }

    /// All things and what's under bridges, with those by square.
    #[cfg(test)]
    pub fn scenery(&self) -> [Vec<&Placed>; 2] {
        let sets = &self.sets;
        [sets.iter().flat_map(|s| &s.things).chain(&self.things).collect(), sets.iter().flat_map(|s| &s.under).chain(&self.under).collect()]
    }

    /// The textures it needs, as one more than each's number.
    pub fn textures(&self) -> HashSet<u32> {
        let mut all = self.textures_of([&self.floor, &self.under, &self.things, &self.people, &self.passing].into_iter().flatten());
        all.extend(self.sets.iter().flat_map(|s| &s.textures));
        all
    }

    /// The textures some of it needs, with what's around everything.
    pub fn textures_of<'a>(&self, all: impl Iterator<Item = &'a Placed>) -> HashSet<u32> {
        let dome = self.dome.iter().flat_map(|d| d.corners.iter().step_by(3)).map(|v| v.texture).filter(|t| *t > 0);
        all.flat_map(|p| p.mesh.about().textures.iter().copied()).chain(dome).collect()
    }
}

/// Where in the world something was clicked, from where the game's camera was then: `to` is how far that
/// is to the right and up for each unit away, before the camera's zoom.
fn clicked(now: &Moment, t: f64, to: [f64; 2]) -> Option<[f64; 3]> {
    const STEP: f64 = 16.;
    let s = now.scene.seen(t)?;
    let from = [s.at[0] * TILE, s.at[1] * TILE, s.at[2]];
    let ([x, y], (sin, cos)) = (ahead(s.yaw), Camera::radians(s.pitch).sin_cos());
    let (right, up) = (to[0] / s.zoom, to[1] / s.zoom);
    let on = cos + up * sin;
    let way = [x * on + y * right, y * on - x * right, up * cos - sin];
    (1..600)
        .map(|i| std::array::from_fn(|k| from[k] + way[k] * STEP * f64::from(i)))
        .find(|p: &[f64; 3]| now.terrain.height(p[0] / TILE, p[1] / TILE, now.centre.plane).is_some_and(|h| p[2] <= f64::from(h)))
}

/// When it's someone's turn, as in the game's client: the player, creatures that go before others, other
/// players, and the rest. `dressed` is for a player, who can look like a creature.
fn turn(name: &str, npc: i32, dressed: bool, first: bool) -> i32 {
    match () {
        () if name == "player" => 0,
        () if first && !dressed => 1,
        () if npc < 0 || dressed => 2,
        () => 3,
    }
}

/// Someone: what they're ordered by, and the tile they're in the middle of.
type Standing<K, T> = (K, Option<(i32, i32)>, T);

/// Everyone in the order the game draws them in. Of those in the middle of the same tile it only shows the
/// first.
fn one_to_a_tile<K: Ord + Copy, T>(mut all: Vec<Standing<K, T>>) -> Vec<Standing<K, T>> {
    all.sort_by_key(|p| p.0);
    let mut taken = HashSet::new();
    all.retain(|p| p.1.is_none_or(|tile| taken.insert(tile)));
    all
}

/// Of what's on a tile, oldest first, what the game shows: the dearest and at most two others that aren't
/// the same. It's drawn last.
fn on_top<T: Copy>(all: &[T], dearest: usize, id: impl Fn(T) -> i32) -> Vec<T> {
    let Some(first) = all.get(dearest).copied() else { return vec![] };
    let mut shown: Vec<T> = vec![];
    for one in all.iter().copied() {
        if shown.len() < 2 && id(one) != id(first) && shown.iter().all(|s| id(*s) != id(one)) {
            shown.push(one);
        }
    }
    shown.push(first);
    shown
}

/// The tiles from one to another, the way the game looks for roofs between them.
fn line(from: [i32; 2], to: [i32; 2]) -> Vec<[i32; 2]> {
    let (mut at, mut out) = (from, vec![from]);
    let by = [to[0] - from[0], to[1] - from[1]];
    let far = by.map(i32::abs);
    let (long, short) = if far[0] > far[1] { (0, 1) } else { (1, 0) };
    if far[long] == 0 {
        return out;
    }
    let step = far[short] * 65_536 / far[long];
    let mut part = 32_768;
    while at[long] != to[long] {
        at[long] += by[long].signum();
        out.push(at);
        part += step;
        if part >= 65_536 {
            part -= 65_536;
            at[short] += (to[short] - at[short]).signum();
            out.push(at);
        }
    }
    out
}

/// Which square a piece of scenery is in, and the plane it's shown with.
fn square(scene: &Scene, o: &Object) -> (i32, i32, i32) {
    let plane = if under_bridge(scene, o) { 0 } else { o.plane };
    (plane, o.x.div_euclid(SQUARE), o.y.div_euclid(SQUARE))
}

/// Scenery the game keeps on the top plane while it's really below a bridge.
fn under_bridge(scene: &Scene, o: &Object) -> bool {
    o.plane == 3 && scene.terrain.is_bridge(o.x, o.y)
}

/// The south-west tile of what the game had loaded, and whether that's recorded: if not, it's as much around
/// the player.
pub fn loaded(terrain: &Terrain, player: [f64; 2]) -> ([i32; 2], bool) {
    let (at, base) = (player.map(|v| v.floor() as i32), <[i32; 2]>::from(terrain.base));
    let known = [0, 1].iter().all(|i| (0..LOADED).contains(&(at[*i] - base[*i])));
    (if known { base } else { at.map(|v| (v - LOADED / 2).div_euclid(SQUARE) * SQUARE) }, known)
}

/// What an animation puts in someone's hands in place of their weapon and shield, or -1.
pub fn holding(s: &Sequence) -> (i32, i32) {
    let held = |v: i32| if v >= 512 { v - 512 + 2048 } else { v };
    (held(s.weapon), held(s.shield))
}

fn new_mesh(still: bool) -> Mesh {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    Mesh { id, still, solid: vec![], clear: vec![], order: vec![], about: OnceLock::new() }
}

/// Lightness of a textured face as a grey to multiply its texture by.
pub fn grey(light: i32) -> [u8; 3] {
    [((light & 127) * 2) as u8; 3]
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

fn floor(tiles: &[Tile], [x0, y0]: [i32; 2], still: bool) -> Mesh {
    let mut mesh = new_mesh(still);
    let origin = [(x0 * 128) as f32, (y0 * 128) as f32];
    for t in tiles {
        t.faces(|corners, texture| {
            mesh.solid.extend(corners.map(|c: ground::Corner| Vertex {
                at: [c.at[0] - origin[0], c.at[1] - origin[1], c.at[2]],
                colour: opaque(if texture < 0 { rgb(c.colour as u16) } else { grey(c.colour) }),
                uv: c.uv,
                texture: (texture + 1) as u32,
                lift: 0.,
            }));
        });
    }
    mesh.made()
}

/// A thing as it stands in its animations, on flat ground.
fn standing(key: &Key, thing: &Thing, action: Option<At>, movement: Option<At>) -> Mesh {
    let still = action.is_none() && movement.is_none();
    let turn = |v: &Vec<[i32; 3]>, by| v.iter().map(|v| quarter(*v, by)).collect();
    let mut posed = anim::pose(&thing.lit, turn(&thing.lit.model.vertices, -thing.quarter), action, movement);
    posed.vertices = turn(&posed.vertices, thing.quarter);
    let lift = if let Key::Object { kind, .. } = key { lift(*kind) } else { 0. };
    let mesh = build(thing, &posed, still, lift, |_, _| 0.);
    mesh.about();
    mesh
}

/// A model without its shape: a face for each texture it has.
fn bare(thing: &Thing) -> Mesh {
    let textures: HashSet<_> = thing.lit.model.faces.iter().map(|f| f.texture).filter(|t| *t >= 0).collect();
    let corner = |t: i16| Vertex { at: [0.; 3], colour: [255; 4], uv: [0.; 2], texture: t as u32 + 1, lift: 0. };
    Mesh { solid: textures.into_iter().flat_map(|t| [corner(t); 3]).collect(), ..new_mesh(true) }
}

/// How much what's flat on something else is in front of it.
fn lift(kind: i32) -> f32 {
    match kind {
        22 => DECORATION,
        4..=8 => LAYER,
        _ => 0.,
    }
}

/// Whether scenery is on the ground, or as flat as that.
fn lies(kind: i32, mesh: &Mesh) -> bool {
    kind == 22 || matches!(kind, 10 | 11) && mesh.about().top <= UNDER
}

/// Until when meshes were last used that have to go, so no more than `most` corners are left: `all` is when
/// each was used and how many it has. Those used from `before` on stay.
fn forgotten(mut all: Vec<(u64, usize)>, most: usize, before: u64) -> u64 {
    all.sort_unstable();
    let (mut left, mut until) = (all.iter().map(|m| m.1).sum::<usize>(), 0);
    for (used, corners) in all {
        if left <= most || used >= before {
            break;
        }
        (left, until) = (left - corners, used + 1);
    }
    until
}

/// Makes a model's triangles. `ground` gives how much higher the ground is so far east and north.
fn build(thing: &Thing, posed: &anim::Posed, still: bool, lift: f32, ground: impl Fn(f32, f32) -> f32) -> Mesh {
    let mut mesh = new_mesh(still);
    let model = &thing.lit.model;
    let lowest = model.faces.iter().map(|f| f.priority).min().unwrap_or(0);
    let (width, height) = (thing.width as f32 / 128., thing.height as f32 / 128.);
    let place = |i: usize| {
        let v = posed.vertices[i];
        let [x, y, z] = if thing.eighth { eighth(v) } else { v }.map(|v| v as f32);
        [x * width, z * width, ground(x * width, z * width) - y * height]
    };
    // most corners are shared by several faces
    let places: Vec<[f32; 3]> = (0..posed.vertices.len()).map(place).collect();
    let mut clear_order = vec![];
    let solid = |(s, t): (&Option<_>, &u8)| s.is_some() && *t == 0;
    mesh.solid.reserve_exact(thing.lit.shades.iter().zip(&posed.transparency).filter(|f| solid(*f)).count() * 3);
    mesh.order.reserve_exact(model.faces.len());
    for (i, (f, shades)) in model.faces.iter().zip(&thing.lit.shades).enumerate() {
        let transparency = posed.transparency[i];
        let Some(shades) = shades.filter(|_| transparency < UNSEEN) else { continue };
        let uv = if f.texture < 0 { [[0.; 2]; 3] } else { thing.lit.uv(f) };
        let opacity = 255 - transparency;
        let corners = std::array::from_fn::<_, 3, _>(|k| {
            let [r, g, b] = if f.texture < 0 { rgb(shades[k]) } else { grey(i32::from(shades[k])) };
            Vertex {
                at: places[usize::from(f.corners[k])],
                colour: [r, g, b, opacity],
                uv: uv[k],
                texture: (i32::from(f.texture) + 1).max(0) as u32,
                lift: lift + LAYER * f32::from(f.priority - lowest),
            }
        });
        if opacity == 255 {
            mesh.solid.extend(corners);
            mesh.order.push(f.priority);
        } else {
            mesh.clear.extend(corners);
            clear_order.push(f.priority);
        }
    }
    mesh.order.extend(clear_order);
    mesh.made()
}

/// Where the camera is, to put points on the screen.
#[derive(Clone, Copy)]
pub struct Eye {
    /// how large something is, as a part of half the picture's height
    pub focal: f32,
    pub sin_yaw: f32,
    pub cos_yaw: f32,
    pub sin_pitch: f32,
    pub cos_pitch: f32,
    pub distance: f32,
    /// where its middle is, from the picture's in halves of its sides, right and up
    pub shift: [f32; 2],
    /// the size of one of the game's dots, as a part of the picture's height
    pub dot: f32,
}

impl Eye {
    /// `scale` is how large something is at a distance of 1, as a part of the picture's height.
    pub fn new(yaw: f64, pitch: f64, distance: f64, scale: f64) -> Self {
        let [(sin_yaw, cos_yaw), (sin_pitch, cos_pitch)] = [yaw, pitch].map(|a| Camera::radians(a).sin_cos());
        Self {
            focal: 2. * scale as f32,
            sin_yaw: sin_yaw as f32,
            cos_yaw: cos_yaw as f32,
            sin_pitch: sin_pitch as f32,
            cos_pitch: cos_pitch as f32,
            distance: distance as f32,
            shift: [0.; 2],
            dot: 1. / GAME_HEIGHT,
        }
    }

    /// How far down it looks, 2048 to a turn.
    pub fn pitch(&self) -> f64 {
        f64::from(self.sin_pitch).atan2(f64::from(self.cos_pitch)) * 1024. / std::f64::consts::PI
    }

    /// Lines what it sees up with the game's window.
    pub fn behind(self, fit: &Fit, size: (u32, u32)) -> Self {
        let (scale, high) = (fit.scale, fit.high as f32);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let ([x, y, vw, vh], cw, ch) = (fit.canvas.view.map(|v| v as f32), fit.canvas.w as f32, fit.canvas.h as f32);
        Self {
            focal: self.focal * high * scale / h,
            shift: [(2. * x + vw - cw) * scale / w, (ch - 2. * y - vh) * scale / h],
            dot: scale / h,
            ..self
        }
    }

    /// Where it is from the focus, east and north.
    fn ground(&self) -> [f32; 2] {
        let back = self.distance * self.cos_pitch;
        [back * self.sin_yaw, -back * self.cos_yaw]
    }

    /// Where it is, from the focus.
    pub fn place(&self) -> [f32; 3] {
        let [x, y] = self.ground();
        [x, y, self.distance * self.sin_pitch]
    }

    /// How far a point, from the focus, is to the right, up, and away.
    pub fn see(&self, [x, y, up]: [f32; 3]) -> [f32; 3] {
        let (right, away) = (x * self.cos_yaw + y * self.sin_yaw, y * self.cos_yaw - x * self.sin_yaw);
        let distance = self.distance + away * self.cos_pitch - up * self.sin_pitch;
        [right, away * self.sin_pitch + up * self.cos_pitch, distance]
    }

    /// Whether some of a ball, with its middle at a point from the focus, can be in a picture `wide` times
    /// as wide as it's high.
    pub fn shows(&self, middle: [f32; 3], reach: f32, wide: f32) -> bool {
        let [right, up, far] = self.see(middle);
        // how far it is past a side of the picture
        let past = |v: f32, scale: f32, shift: f32| {
            let side = |way: f32| {
                let to = 1. - way * shift;
                (way * v * scale - to * far) / scale.hypot(to)
            };
            side(1.).max(side(-1.))
        };
        let out = past(right, self.focal / wide, self.shift[0]).max(past(up, self.focal, self.shift[1])).max(-far);
        // and a little, as it's rounded
        out <= reach + 1.
    }
}

/// The order to draw someone's triangles in, as the game does: by priority, farthest first in each, with
/// the last two priorities put between the others by how far they are. `far` is each triangle's distance.
pub fn painter(order: &[u8], far: &[f32]) -> Vec<u32> {
    let at = |i: u32| far[i as usize];
    let mut keys: [Vec<u64>; 12] = Default::default();
    for (i, (p, far)) in order.iter().zip(far).enumerate() {
        // greater for one that's nearer, and then for one that comes later
        let bits = far.to_bits();
        let near = if bits >> 31 == 0 { !bits & 0x7fff_ffff } else { bits };
        keys[usize::from(*p).min(11)].push(u64::from(near) << 32 | i as u64);
    }
    let groups = keys.map(|mut g| {
        g.sort_unstable();
        g.into_iter().map(|k| k as u32).collect::<Vec<_>>()
    });
    let average = |a: usize, b: usize| {
        let both = groups[a].iter().chain(&groups[b]);
        both.clone().map(|i| at(*i)).sum::<f32>() / (both.count().max(1)) as f32
    };
    let marks = [(0, average(1, 2)), (3, average(3, 4)), (5, average(6, 8))];
    let mut late = groups[10].iter().chain(&groups[11]).copied().peekable();
    let mut out = Vec::with_capacity(order.len());
    for (p, g) in groups[..10].iter().enumerate() {
        if let Some((_, mark)) = marks.iter().find(|m| m.0 == p) {
            while let Some(i) = late.next_if(|i| at(*i) > *mark) {
                out.push(i);
            }
        }
        out.extend(g);
    }
    out.extend(late);
    out
}

const _: () = assert!(SCENE as i32 % SQUARE == 0);

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A mesh that stays where it is, of some triangles.
    pub fn mesh(solid: &[Vertex]) -> Mesh {
        Mesh { solid: solid.to_vec(), order: vec![0; solid.len() / 3], ..new_mesh(true) }
    }

    #[test]
    fn only_what_cant_be_seen_is_left_out() {
        let wide = 16. / 9.;
        let mut eye = Eye::new(300., 200., 900., 0.8);
        eye.shift = [0.2, -0.1];
        let (mut shown, mut left_out) = (0, 0);
        for i in 0..40i16 {
            for (j, k) in (0..40i16).flat_map(|j| (0..10i16).map(move |k| (j, k))) {
                let p = [f32::from(i - 20) * 150., f32::from(j - 20) * 150., f32::from(k) * 90.];
                let [right, up, far] = eye.see(p);
                let on = |v: f32, scale: f32, shift: f32| (v * scale / far + shift).abs() <= 1.;
                let seen = far > 0. && on(right, eye.focal / wide, eye.shift[0]) && on(up, eye.focal, eye.shift[1]);
                shown += i32::from(seen);
                assert!(!seen || eye.shows(p, 0., wide));
                // something around it reaches as far as it
                assert!(!seen || eye.shows([p[0] + 300., p[1], p[2]], 300., wide));
                left_out += i32::from(!eye.shows(p, 100., wide));
            }
        }
        assert!(shown > 500 && left_out > 5000, "{shown} {left_out}");
    }

    #[test]
    fn people_are_painted_by_priority_then_distance() {
        assert_eq!(painter(&[1, 0, 1, 0], &[5., 1., 9., 2.]), [3, 1, 2, 0]);
        // a held thing in front of the body comes after it, and one behind before
        assert_eq!(painter(&[1; 5], &[1., -2., 1., -0.5, 3.]), [4, 0, 2, 3, 1], "as they come when they're as far");
        assert_eq!(painter(&[1, 10], &[5., 9.]), [1, 0]);
        assert_eq!(painter(&[1, 10], &[5., 2.]), [0, 1]);
    }

    #[test]
    fn one_of_those_on_a_tile_is_shown() {
        let shown = |all: &[Standing<i32, &'static str>]| one_to_a_tile(all.to_vec()).iter().map(|p| p.2).collect::<Vec<_>>();
        let (here, there) = (Some((64, 64)), Some((192, 64)));
        assert_eq!(shown(&[(3, here, "cat"), (0, here, "player"), (2, there, "other")]), ["player", "other"]);
        assert_eq!(shown(&[(2, here, "other"), (1, here, "banker"), (3, None, "giant")]), ["banker", "giant"]);
    }

    #[test]
    fn the_player_shows_first_then_creatures_that_go_before_others() {
        // a creature that goes first, the player, one that doesn't, and another player who looks like one
        let all = [("npc:1", 7, false, true), ("player", -1, true, false), ("npc:2", 8, false, false), ("other", 9, true, true)];
        let shown = |here: &[usize]| {
            let one = |i: &usize| {
                let (name, npc, dressed, first) = all[*i];
                (turn(name, npc, dressed, first), Some((64, 64)), name)
            };
            one_to_a_tile(here.iter().map(one).collect()).iter().map(|p| p.2).collect::<Vec<_>>()
        };
        assert_eq!(shown(&[0, 1, 2, 3]), ["player"], "over their own followers too");
        assert_eq!(shown(&[2, 3, 0]), ["npc:1"]);
        assert_eq!(shown(&[2, 3]), ["other"]);
        assert_eq!(shown(&[2]), ["npc:2"]);
    }

    #[test]
    fn whats_dropped_on_a_table_lies_on_it() {
        use super::super::cache::tests::{Fake, later};
        use super::super::cache::{CONFIG, Cache, MODELS};
        use super::super::defs::{ITEM, OBJECT};
        use super::super::{model, read};
        use serde_json::json;
        let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0., "payload": p});
        let ground = json!({"base_x": 3192, "base_y": 3192, "plane": 0, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20], "heights": vec![vec![0; 105]; 21]});
        let object = |x: i32, id: i32, kind: i32| json!({"x": x, "y": 3200, "plane": 0, "id": id, "type": kind, "orientation": 0});
        // a table of two tiles, one that doesn't hold anything, something flat, and something on the ground
        let all = [object(3200, 0, 10), object(3203, 1, 10), object(3205, 2, 10), object(3207, 3, 22)];
        let items: Vec<_> = [3200, 3201, 3202, 3203, 3205].iter().map(|x| json!([x, 3200, 0, 0, 1])).collect();
        let rows = [
            row("osrs.region", json!({"base_x": 3192, "base_y": 3192})),
            row("osrs.ground", ground),
            row("osrs.object", json!({"scope": "baseline", "objects": all})),
            row("osrs.ground_items", json!({"scope": "spawned", "items": items})),
        ];
        let mut fake = Fake::default();
        let up = [71, 0xff, 0xce];
        let table = [&[1, 1, 0, 0, 10, 14, 2][..], &up, &[0]].concat();
        let holds_none = [&[1, 1, 0, 0, 10, 75, 0][..], &up, &[0]].concat();
        let objects: [&[u8]; 4] = [&table, &holds_none, &[1, 1, 0, 0, 10, 0], &[1, 1, 0, 0, 22, 0]];
        fake.add(CONFIG, &[(OBJECT as u16, &objects), (ITEM as u16, &[&[1, 0, 0, 12, 0, 0, 0, 5, 0]])]);
        fake.add(MODELS, &[(0, &[&model::tests::square()])]);
        let rec = read::recording(&read::tests::file(1, &rows)[..], || true).unwrap();
        let mut cache = Cache::new(fake);
        cache.wait = later();
        let p = Stage::new(Arc::new(rec), Assets::new(cache)).at(0.5);
        let mut high: Vec<_> = p.passing.iter().map(|d| ((d.at[0] / TILE) as i32, d.at[2] as i32)).collect();
        high.sort_unstable();
        assert_eq!(high, [(3200, 50), (3201, 50), (3202, 0), (3203, 0), (3205, 0)]);
        // only what's flat is like the ground
        let [things, _] = p.scenery();
        let mut low: Vec<_> = things.iter().map(|t| ((t.at[0] / TILE) as i32, t.low)).collect();
        low.sort_unstable();
        assert_eq!(low, [(3201, false), (3203, false), (3205, true), (3207, true)]);
        assert!(p.floor.iter().all(|f| f.low));
    }

    #[test]
    fn the_dearest_things_dropped_on_a_tile_show() {
        let shown = |all: &[(i32, char)], dearest| on_top(all, dearest, |d| d.0).iter().map(|d| d.1).collect::<String>();
        assert_eq!(shown(&[(1, 'a')], 0), "a");
        assert_eq!(shown(&[(1, 'a'), (2, 'b'), (3, 'c'), (4, 'd')], 2), "abc");
        assert_eq!(shown(&[(1, 'a'), (1, 'b'), (2, 'c'), (2, 'd'), (3, 'e')], 1), "ceb", "one of each");
        assert_eq!(shown(&[], 0), "");
    }

    #[test]
    fn turning_starts_from_the_recorded_camera() {
        let seen = Seen { t: 0., at: [3201., 3190., 1100.], yaw: 100., pitch: 420., zoom: 2. };
        let from = |up| Picture {
            seen: Some(Seen { at: [seen.at[0], seen.at[1], up], ..seen }),
            focus: [3200. * TILE, 3200. * TILE, 0.],
            ..Picture::default()
        };
        // where that camera looks, put back as far away as the game has it
        let mut p = from(0.);
        let own = p.orbit().unwrap();
        assert!((own.scale() - 2.).abs() < 1e-9 && own.pitch == 420., "past the game's limit, and kept");
        assert!(p.looked_at(&own, 540.).is_none(), "it's far from the player");
        let far = distance(420., 540.);
        let (pitch, yaw) = (Camera::radians(420.), Camera::radians(100.));
        let back = far * pitch.cos();
        p.seen = Some(Seen { at: [3200. + back * yaw.sin() / TILE, 3200. - back * yaw.cos() / TILE, far * pitch.sin() + 80.], ..seen });
        let at = p.looked_at(&own, 540.).unwrap();
        assert!(at.iter().zip([3200. * TILE, 3200. * TILE, 80.]).all(|(a, b)| (a - b).abs() < 1e-6), "{at:?}");
        let mut closer = own;
        closer.zoom -= 256.;
        assert!((p.looked_at(&closer, 540.).unwrap()[2] - 55.).abs() < 1e-6, "zoomed out it looks lower");
    }

    #[test]
    fn scenery_made_together_is_the_same_as_made_alone() {
        use super::super::cache::tests::{Fake, later};
        use super::super::cache::{CONFIG, Cache, MODELS};
        use super::super::defs::OBJECT;
        use super::super::{model, read};
        use serde_json::{Value, json};
        let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0., "payload": p});
        let heights: Vec<Vec<i32>> = (0..21).map(|x| (0..105).map(|y| -(x * 7 + y * 3) % 50 * 8).collect()).collect();
        let ground = json!({"base_x": 3192, "base_y": 3192, "plane": 0, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20], "heights": heights});
        // every other one follows the ground
        let object =
            |i: i32| json!({"x": 3194 + i % 16, "y": 3196 + i / 16, "plane": 0, "id": i % 2, "type": 10, "orientation": i / 2 % 4});
        let shown = |objects: Vec<Value>| {
            let rows = [
                row("osrs.region", json!({"base_x": 3192, "base_y": 3192})),
                row("osrs.ground", ground.clone()),
                row("osrs.object", json!({"scope": "baseline", "objects": objects})),
            ];
            let mut fake = Fake::default();
            fake.add(CONFIG, &[(OBJECT as u16, &[&[1, 1, 0, 0, 10, 0], &[1, 1, 0, 0, 10, 21, 0]])]);
            fake.add(MODELS, &[(0, &[&model::tests::square()])]);
            let mut cache = Cache::new(fake);
            cache.wait = later();
            let rec = read::recording(&read::tests::file(1, &rows)[..], || true).unwrap();
            let p = Stage::new(Arc::new(rec), Assets::new(cache)).at(0.5);
            let [things, _] = p.scenery();
            let corners = |m: &Mesh| m.solid.iter().map(|v| (v.at, v.colour, v.texture)).collect::<Vec<_>>();
            things.iter().map(|t| format!("{:?} {} {:?}", t.at, t.low, corners(&t.mesh))).collect::<Vec<_>>()
        };
        let all = 2 * FEW as i32 + 8;
        let mut together = shown((0..all).map(object).collect());
        let mut alone: Vec<_> = (0..all).flat_map(|i| shown(vec![object(i)])).collect();
        together.sort_unstable();
        alone.sort_unstable();
        assert_eq!(together.len(), all as usize);
        assert_eq!(together, alone);
    }

    #[test]
    fn going_on_from_the_first_moments_shows_the_same() {
        use super::super::cache::tests::{Fake, later};
        use super::super::cache::{CONFIG, Cache, MODELS};
        use super::super::defs::OBJECT;
        use super::super::{model, read};
        use serde_json::json;
        let row = |kind: &str, t: f64, p| json!({"type": kind, "elapsed_s": t, "payload": p});
        let ground = |up: i32| {
            json!({"base_x": 3192, "base_y": 3192, "plane": 0, "x": 0, "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20],
                "heights": (0..21).map(|x| (0..105).map(|y| -(x * 7 + y * 3) % 50 * up).collect()).collect::<Vec<Vec<i32>>>()})
        };
        let object = |i: i32| json!({"x": 3194 + i % 16, "y": 3196 + i / 16, "plane": 0, "id": i % 2, "type": 10, "orientation": 0});
        let objects = |scope: &str, all: std::ops::Range<i32>| json!({"scope": scope, "objects": all.map(object).collect::<Vec<_>>()});
        let begins = [
            row("osrs.region", 0., json!({"base_x": 3192, "base_y": 3192})),
            row("osrs.ground", 0., ground(8)),
            row("osrs.object", 0., objects("baseline", 0..50)),
        ];
        let file = |more: &[serde_json::Value]| {
            let mut rows = begins.to_vec();
            rows.extend(more.iter().cloned());
            read::tests::file(5, &rows)
        };
        let assets = || {
            let mut fake = Fake::default();
            fake.add(CONFIG, &[(OBJECT as u16, &[&[1, 1, 0, 0, 10, 0], &[1, 1, 0, 0, 10, 21, 0]])]);
            fake.add(MODELS, &[(0, &[&model::tests::square()])]);
            let mut cache = Cache::new(fake);
            cache.wait = later();
            Assets::new(cache)
        };
        let shown = |s: &mut Stage, t: f64| {
            let p = s.at(t);
            let [things, _] = p.scenery();
            let corners = |m: &Mesh| m.solid.iter().map(|v| (v.at, v.colour)).collect::<Vec<_>>();
            let mut all: Vec<_> =
                things.iter().copied().chain(&p.floor).map(|t| format!("{:?} {} {:?}", t.at, t.low, corners(&t.mesh))).collect();
            all.sort_unstable();
            all
        };
        let quiet = row("osrs.object", 3., objects("spawned", 50..60));
        let hills = row("osrs.ground", 3., ground(16));
        let other = row(
            "osrs.object",
            0.5,
            json!({"scope": "baseline", "objects": [
            {"x": 3210, "y": 3205, "plane": 0, "id": 0, "type": 10, "orientation": 0}]}),
        );
        for (more, kept) in [(vec![], true), (vec![quiet.clone()], true), (vec![quiet, hills], false), (vec![other], true)] {
            let file = file(&more);
            let mut early = Stage::new(Arc::new(read::opening(&file[..], 1., || true).unwrap()), assets());
            shown(&mut early, 0.);
            assert!(!early.placed.is_empty() && !early.floors.is_empty());
            let all = Arc::new(read::recording(&file[..], || true).unwrap());
            let mut on = early.go_on(all.clone());
            assert_eq!(!on.placed.is_empty() && !on.floors.is_empty(), kept);
            let mut new = Stage::new(all, assets());
            on.assets.cache.wait = later();
            // however slow this computer is
            (on.slice, new.slice) = (Duration::from_secs(60), Duration::from_secs(60));
            for t in [0., 4.] {
                let (a, b) = (shown(&mut on, t), shown(&mut new, t));
                let other = a.iter().zip(&b).find(|(a, b)| a != b).map(|(a, b)| [a, b].map(|s| s.chars().take(200).collect::<String>()));
                assert!(a == b, "{} and {} at {t}, {other:?}", a.len(), b.len());
            }
        }
    }

    #[test]
    fn the_world_lines_up_with_the_games_window() {
        let at = |resizable: bool, canvas: [i32; 2], size| {
            let mut screen = super::super::screen::Screen::default();
            let row = serde_json::json!({"canvas": canvas, "resizable": resizable, "rel": true});
            screen.read("osrs.widgets", 0., &row);
            let fit = screen.fit(0., size);
            let e = Eye::new(0., 290., 1000., 1.).behind(&fit, size);
            ((fit.canvas.w, fit.canvas.h), fit.scale, fit.at, e.focal, e.shift)
        };
        // one that can be any size, narrower than the picture and then wider: the world is as large as it was
        assert_eq!(at(true, [1000, 1000], (2000, 1000)), ((2000, 1000), 1., [0.; 2], 2., [0.; 2]));
        assert_eq!(at(true, [2000, 500], (1000, 1000)), ((2000, 2000), 0.5, [0.; 2], 0.5, [0.; 2]));
        assert_eq!(at(true, [765, 513], (1280, 720)).0, (912, 513));
        // one that can't: the world's part is above and left of its middle
        let (canvas, scale, corner, focal, shift) = at(false, [765, 503], (1530, 1106));
        assert_eq!((canvas, scale, corner), ((765, 503), 2., [0., 50.]));
        assert!((focal - 2. * 668. / 1106.).abs() < 1e-6, "{focal}");
        assert!((shift[0] + 245. * 2. / 1530.).abs() < 1e-6 && (shift[1] - 161. * 2. / 1106.).abs() < 1e-6, "{shift:?}");
    }

    #[test]
    fn meshes_used_longest_ago_are_forgotten() {
        let all = vec![(9, 10), (2, 10), (5, 10), (7, 10)];
        assert_eq!(forgotten(all.clone(), 40, 100), 0);
        assert_eq!(forgotten(all.clone(), 25, 100), 6);
        assert_eq!(forgotten(all, 0, 7), 6, "what's still in use stays");
    }

    #[test]
    fn what_hangs_on_a_wall_is_in_front_of_it() {
        use super::super::cache::tests::{Fake, later};
        use super::super::cache::{CONFIG, Cache, MODELS};
        use super::super::{model, read};
        use serde_json::json;
        let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0., "payload": p});
        let ground = json!({"base_x": 3192, "base_y": 3192, "plane": 0, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20], "heights": vec![vec![0; 105]; 21]});
        let object = |x: i32, id: i32, kind: i32| json!({"x": x, "y": 3200, "plane": 0, "id": id, "type": kind, "orientation": 0});
        // on a wall that says how thick it is, on one that doesn't, and on none
        let all = [object(3200, 0, 0), object(3200, 2, 5), object(3202, 1, 0), object(3202, 2, 5), object(3204, 2, 5), object(3206, 2, 4)];
        let rows = [
            row("osrs.region", json!({"base_x": 3192, "base_y": 3192})),
            row("osrs.ground", ground),
            row("osrs.object", json!({"scope": "baseline", "objects": all})),
            json!({"type": "osrs.object", "elapsed_s": 2., "payload": {"scope": "despawned", "objects": [object(3206, 2, 4)]}}),
        ];
        let mut fake = Fake::default();
        let objects: [&[u8]; 3] = [&[28, 30, 0], &[0], &[1, 1, 0, 0, 4, 0]];
        fake.add(CONFIG, &[(super::super::defs::OBJECT as u16, &objects)]);
        fake.add(MODELS, &[(0, &[&model::tests::square()])]);
        let rec = read::recording(&read::tests::file(4, &rows)[..], || true).unwrap();
        let mut cache = Cache::new(fake);
        cache.wait = later();
        let mut stage = Stage::new(Arc::new(rec), Assets::new(cache));
        let p = stage.at(0.5);
        let west = |t: &Placed| t.mesh.solid.iter().map(|v| v.at[0] as i32).min().unwrap();
        let mut found: Vec<_> = p.things.iter().map(|t| ((t.at[0] / TILE) as i32, west(t))).collect();
        found.sort_unstable();
        let plain = found[3].1;
        assert_eq!(found, [(3200, plain + 30), (3202, plain + 16), (3204, plain + 16), (3206, plain)]);
        assert!(p.things.iter().all(|t| t.mesh.solid.iter().all(|v| v.lift == LAYER)));
        // what's kept of a square is only used while it's the same, wherever it's played from
        assert_eq!([1., 1.5, 3., 3.5, 1., 1.5].map(|t| stage.at(t).scenery()[0].len()), [4, 4, 3, 3, 4, 4]);
        assert!(stage.at(1.6).things.is_empty());
    }

    #[test]
    fn the_minimap_shows_through_its_hole() {
        use super::super::cache::tests::{Fake, later};
        use super::super::cache::{CONFIG, Cache, SPRITES};
        use super::super::flat::tests::file as sprite;
        use super::super::read;
        use serde_json::json;
        let hole = |side: u16| {
            let mut d = sprite(1, side, side, [1; 3]);
            d[1..=usize::from(side * side)].fill(0);
            d
        };
        let (map, compass, needle, dots) = (hole(21), hole(9), sprite(1, 51, 51, [0, 0, 200]), sprite(3, 1, 1, [255, 0, 0]));
        let scenes = sprite(1, 8, 8, [9; 3]);
        let mut fake = Fake::default();
        let sprites: [(u16, &[&[u8]]); 5] = [(169, &[&needle]), (300, &[&dots]), (317, &[&scenes]), (1178, &[&map]), (1179, &[&compass])];
        fake.add(SPRITES, &sprites);
        // a wall that can't be used
        let wall: &[u8] = &[1, 1, 0, 5, 0, 0];
        fake.add(CONFIG, &[(super::super::defs::OBJECT as u16, &[wall])]);
        let row = |kind: &str, t: f64, p| json!({"type": kind, "elapsed_s": t, "payload": p});
        let ground = json!({"base_x": 3192, "base_y": 3192, "plane": 0, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20], "heights": vec![vec![0; 105]; 21]});
        let object = |present| json!({"x": 3201, "y": 3200, "plane": 0, "id": 0, "type": 0, "orientation": 2, "present": present});
        let parts = json!([
            {"k": 0, "type": 5, "at": [50, 10, 21, 21], "sprite": 1178}, {"k": 1, "type": 5, "at": [20, 10, 9, 9], "sprite": 1179},
            {"k": 2, "type": 3, "at": [0, 0, 9, 9], "filled": true},
        ]);
        let rows = [
            row("osrs.region", 0., json!({"base_x": 3192, "base_y": 3192})),
            row("osrs.ground", 0., ground),
            row("osrs.object", 0.1, json!({"scope": "baseline", "objects": [object(true)]})),
            row("osrs.ground_items", 0.1, json!({"scope": "spawned", "items": [[3200, 3202, 0, 5, 1]]})),
            row("osrs.widgets", 0.1, json!({"canvas": [100, 60], "resizable": true, "rel": true})),
            row("osrs.widgets", 0.1, json!({"group": 161, "whole": true, "parent": -1, "c": parts})),
        ];
        let rec = read::recording(&read::tests::file(1, &rows)[..], || true).unwrap();
        let mut cache = Cache::new(fake);
        cache.wait = later();
        let mut stage = Stage::new(Arc::new(rec), Assets::new(cache));
        stage.size = (200, 120);
        let mut p = stage.at(0.5);
        stage.eye(&mut p, 0.5, &Camera { yaw: 0., pitch: 300., zoom: 512. }, false);
        let pieces = p.screen.as_ref().unwrap().pieces();
        let places: Vec<_> = pieces.iter().map(|p| (p.at, p.sprite.w)).collect();
        assert_eq!(places, [([50., 10.], 21), ([20., 10.], 9), ([0., 0.], 1)]);
        let dot = |x: usize, y: usize| <[u8; 3]>::try_from(&pieces[0].sprite.dots[y * 21 + x][..3]).unwrap();
        let [r, g, b] = dot(2, 10);
        assert!(g > r && g > b, "the ground is green");
        // the player is in the middle of a tile, so the east side of the next one is 5 to the right
        assert_eq!((dot(10, 10), dot(15, 10), dot(10, 2)), ([255; 3], [0xee; 3], [255, 0, 0]), "and an item to the north");
        assert_eq!(pieces[1].sprite.dots[0], [0, 0, 200, 255]);
    }

    #[test]
    fn whats_on_top_does_not_move_the_world() {
        use super::super::{cache::Cache, read};
        let row = |kind: &str, t: f64, p: serde_json::Value| serde_json::json!({"type": kind, "elapsed_s": t, "payload": p});
        for (canvas, free) in [([765, 503], false), ([1600, 900], true), ([900, 1100], true)] {
            let rows = [
                row("osrs.camera", 0.1, serde_json::json!({"camera": [3200.5, 3192.5, 600, 0, 200, 1026, 765, 513]})),
                row("osrs.widgets", 0.1, serde_json::json!({"canvas": canvas, "resizable": free, "rel": true})),
                row("osrs.chatbox", 0.1, serde_json::json!({"kind": "game", "text": "Hello"})),
                row("osrs.click", 0.4, serde_json::json!({"action": "walk", "at": [100, 100], "canvas": canvas})),
            ];
            let rec = Arc::new(read::recording(&read::tests::file(1, &rows)[..], || true).unwrap());
            let mut stage = Stage::new(rec, Assets::new(Cache::new(super::super::cache::tests::Fake::default())));
            for size in [(1920, 1080), (1000, 1000), (2560, 1080), (640, 900)] {
                stage.size = size;
                for recorded in [true, false] {
                    let mut seen = |screen, clicks| {
                        (stage.show.screen, stage.show.clicks) = (screen, clicks);
                        let mut p = stage.at(0.5);
                        let e = stage.eye(&mut p, 0.5, &Camera::default(), recorded);
                        assert_eq!(p.screen.is_some(), screen || clicks);
                        (e.focal, e.shift, e.distance, p.focus)
                    };
                    let all = seen(true, true);
                    assert_eq!([seen(false, false), seen(true, false), seen(false, true)], [all; 3]);
                }
            }
        }
    }

    #[test]
    fn a_loose_camera_stays_over_the_hills() {
        let mut s = floored();
        let rec = Arc::get_mut(&mut s.rec).unwrap();
        // it goes up to the south, steeper than the camera does; each height is from the one before
        let rows: Vec<Vec<i32>> = vec![(0..105).map(|y| if y == 0 { -3200 } else { 100 * i32::from(y <= 32) }).collect(); 105];
        let tiles = vec![vec![serde_json::json!([23_484, 0, 0, 0]); 104]; 104];
        let hill = serde_json::json!({"plane": 0, "x": 0, "tiles": tiles, "heights": rows});
        ground::read(&hill, &mut rec.scenes[0].terrain, (3168, 3168), (104, 104)).unwrap();
        s.loose = Some([3200. * TILE, 3200. * TILE, 0.]);
        let given = |yaw| Camera { yaw, pitch: 128., zoom: 400. };
        let mut pitch = |yaw| {
            let mut p = s.at(0.5);
            let eye = s.eye(&mut p, 0.5, &given(yaw), false);
            let [_, y, up] = eye.place().map(f64::from);
            assert!(up > -y / TILE * 100., "{y} {up}");
            eye.pitch()
        };
        let (north, south) = (pitch(1024.), pitch(0.));
        assert!((north - 128.).abs() < 0.01 && south > 200., "{north} {south}");
    }

    /// A recording with a floor all over what's loaded, the game's camera, and a click.
    fn floored() -> Stage {
        use super::super::{cache::Cache, read};
        let row = |kind: &str, t: f64, p: serde_json::Value| serde_json::json!({"type": kind, "elapsed_s": t, "payload": p});
        let ground = serde_json::json!({"base_x": 3168, "base_y": 3168, "plane": 0, "x": 0,
            "tiles": vec![vec![serde_json::json!([23_484, 0, 0, 0]); 104]; 104], "heights": vec![vec![0; 105]; 105]});
        let rows = [
            row("osrs.region", 0., serde_json::json!({"base_x": 3168, "base_y": 3168})),
            row("osrs.ground", 0., ground),
            row("osrs.camera", 0.1, serde_json::json!({"camera": [3200.5, 3192.5, 600, 0, 200, 1026, 765, 513]})),
            row("osrs.click", 0.4, serde_json::json!({"action": "walk", "at": [400, 300], "canvas": [765, 513]})),
        ];
        let rec = Arc::new(read::recording(&read::tests::file(1, &rows)[..], || true).unwrap());
        Stage::new(rec, Assets::new(Cache::new(super::super::cache::tests::Fake::default())))
    }

    /// Where a point of the world is in a picture.
    fn seen_at(p: &Picture, eye: &Eye, at: [f64; 3]) -> [f32; 3] {
        let [x, y, far] = eye.see(std::array::from_fn(|i| (at[i] - p.focus[i]) as f32));
        [eye.focal * x / far, eye.focal * y / far, far]
    }

    #[test]
    fn the_true_tile_is_ahead_of_the_player() {
        let mut s = floored();
        let scene = &mut Arc::get_mut(&mut s.rec).unwrap().scenes[0];
        let i = scene.names["player"];
        let first = scene.actors[i].ticks[0];
        let at = |t, x| Sample { t, x, ..first };
        // they ran two tiles east, and are drawn on the way
        scene.actors[i].ticks = vec![at(0., 3200.5), at(0.5, 3202.5)];
        scene.actors[i].moves = vec![at(0.5, 3200.5), at(0.9, 3202.1)];
        assert!(s.at(0.5).tile.is_none(), "it's off, as in RuneLite");
        s.show.tile = true;
        let mut west = |t| {
            let p = s.at(t);
            let (tile, drawn) = (p.tile.unwrap(), p.focus[0] / TILE);
            let [x, y, _] = tile[0];
            assert_eq!(tile, [[x, y, 0.], [x + TILE, y, 0.], [x + TILE, y + TILE, 0.], [x, y + TILE, 0.]]);
            assert_eq!(y, 3200. * TILE);
            (x / TILE, drawn)
        };
        assert_eq!(west(0.49).0, 3200.);
        assert_eq!(west(0.5), (3202., 3200.5));
        // once they left there's none
        let scene = &mut Arc::get_mut(&mut s.rec).unwrap().scenes[0];
        scene.actors[i].present = vec![(0.6, false)];
        assert!(s.at(0.7).tile.is_none());
    }

    #[test]
    fn a_camera_comes_loose_where_it_was() {
        let mut s = floored();
        let height = s.rec.screen.view_height();
        for recorded in [true, false] {
            (s.loose, s.own) = (None, recorded);
            let given = Camera { yaw: 300., pitch: 250., zoom: 400. };
            let mut p = s.at(0.5);
            let eye = s.eye(&mut p, 0.5, &given, recorded);
            let camera = if recorded { p.orbit().unwrap() } else { given };
            let at = p.around(&eye, camera, height);
            s.loose = Some(at);
            let mut q = s.at(0.5);
            let loose = s.eye(&mut q, 0.5, &camera, false);
            for point in [[3200.5 * TILE, 3200.5 * TILE, 0.], [3190. * TILE, 3215. * TILE, 90.]] {
                let (a, b) = (seen_at(&p, &eye, point), seen_at(&q, &loose, point));
                assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01), "{recorded}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_loose_camera_sees_all_thats_loaded() {
        let mut s = floored();
        // what's far away comes once what's needed is here
        s.assets.cache.wait = super::super::cache::tests::later();
        let west = |s: &mut Stage| s.at(0.5).floor.iter().map(|p| (p.at[0] / TILE) as i32).min();
        let near = west(&mut s).unwrap();
        s.loose = Some([3264. * TILE, 3200. * TILE, 0.]);
        assert_eq!((near, west(&mut s)), (3168, Some(3168)), "from anywhere");
        // it stays within what's loaded, on the ground
        let room = s.room(0.5, [3400. * TILE, 3200. * TILE]).unwrap();
        assert_eq!((room.from, room.to), ([3169. * TILE; 2], [3271. * TILE; 2]));
        assert_eq!(room.keep([3300. * TILE, 3200. * TILE, -50.]), Some([3271. * TILE, 3200. * TILE, -50.]));
        assert_eq!(room.keep([3200. * TILE, 3200. * TILE, -500.]), Some([3200. * TILE, 3200. * TILE, -TILE]));
        assert_eq!(room.keep([3400. * TILE, 3200. * TILE, 0.]), None);
    }

    #[test]
    fn a_click_is_found_in_the_world() {
        let mut s = floored();
        let rec = s.rec.clone();
        s.enter(0);
        let now = s.moment(&rec, 0.5).unwrap();
        let (t, to) = rec.screen.clicked(0.5).unwrap();
        let at = clicked(&now, t, to).unwrap();
        assert!(at[2] <= 0. && at[2] > -20., "{at:?}");
        // seen from the game's camera it's where it was clicked
        let mut p = s.at(0.5);
        let eye = s.eye(&mut p, 0.5, &Camera::default(), true);
        let [x, y, _] = seen_at(&p, &eye, at);
        assert!((f64::from(x) / 2. - to[0]).abs() < 1e-3 && (f64::from(y) / 2. - to[1]).abs() < 1e-3, "{x} {y} {to:?}");
    }

    #[test]
    fn roofs_are_looked_for_along_a_line() {
        assert_eq!(line([5, 5], [5, 5]), [[5, 5]]);
        assert_eq!(line([0, 0], [3, 1]), [[0, 0], [1, 0], [2, 0], [2, 1], [3, 1]]);
        assert_eq!(line([2, 2], [0, 0]), [[2, 2], [2, 1], [1, 1], [1, 0], [0, 0]]);
    }

    #[test]
    fn the_camera_looks_north_and_down() {
        let eye = Eye::new(0., 256., 1000., 1.);
        assert_eq!(eye.see([0.; 3]), [0., 0., 1000.]);
        assert!(eye.see([0., 100., 0.])[2] > 1000., "north is farther");
        assert!(eye.see([0., 0., 100.])[2] < 1000., "up is nearer");
        assert_eq!(eye.see([100., 0., 0.])[0], 100., "east is right");
    }
}

#[cfg(test)]
mod measure {
    use super::super::bytes::Res;
    use super::super::cache::{Cache, Groups, Want};
    use super::super::online::Files;
    use super::super::online::tests::{all_here, real};
    use super::super::read::recording;
    use super::*;
    use std::sync::Mutex;

    /// The game's files, writing down what's asked of them.
    struct Counted(Files, Arc<Mutex<HashMap<(u8, u32), usize>>>);

    impl Groups for Counted {
        fn fetch(&mut self, wants: &[Want]) -> Vec<Res<Vec<u8>>> {
            let all = self.0.fetch(wants);
            let sizes = wants.iter().zip(&all).map(|(w, raw)| ((w.archive, w.group), raw.as_ref().map_or(0, Vec::len)));
            self.1.lock().unwrap().extend(sizes);
            all
        }
    }

    /// How much of the game's data each of `RADCLIP_E4D`'s recordings (separated by ;) needs.
    #[test]
    #[ignore = "needs recordings, and downloads from the archive"]
    fn game_data_needed() {
        let paths = std::env::var("RADCLIP_E4D").expect("RADCLIP_E4D");
        let mut both = HashMap::new();
        for (n, path) in paths.split(';').enumerate() {
            let counts = Arc::new(Mutex::new(HashMap::new()));
            let start = std::time::Instant::now();
            let rec = Arc::new(recording(std::fs::File::open(path).unwrap(), || true).unwrap());
            let read = start.elapsed();
            let cache = Cache::new(Counted(real(rec.revision, rec.made), counts.clone()));
            let mut stage = Stage::new(rec.clone(), Assets::new(cache));
            all_here(&mut stage);
            stage.assets.cache.wait = super::super::cache::tests::later();
            let mut t = 0.;
            let (mut most, mut first) = (0, None);
            while t <= rec.duration {
                let p = stage.at(t);
                assert!(!p.partial);
                for id in p.textures() {
                    let _ = stage.assets.texture(id as i32 - 1);
                }
                first.get_or_insert_with(|| (start.elapsed(), counts.lock().unwrap().values().sum::<usize>()));
                let all = p.scenery().into_iter().flatten().chain(&p.floor).chain(&p.people);
                most = most.max(all.map(|p| (p.mesh.solid.len() + p.mesh.clear.len()) / 3).sum());
                t += 0.1;
            }
            let counts = counts.lock().unwrap();
            println!("recording {n}: {:.1} s, read in {read:?}, first picture and bytes {first:?}", rec.duration);
            println!("  all in {:?}, at most {most} triangles", start.elapsed());
            let sum = |f: &dyn Fn(&(u8, u32)) -> bool| {
                let each: Vec<_> = counts.iter().filter(|(k, _)| f(k)).map(|(_, v)| *v).collect();
                (each.len(), each.iter().sum::<usize>())
            };
            for archive in [255, 2, 7, 0, 1, 8, 9] {
                println!("  archive {archive}: {:?}", sum(&|k| k.0 == archive));
            }
            println!("  shared (tables and configuration): {:?}", sum(&|k| k.0 == 255 || k.0 == 2));
            println!("  total: {:?}, not found: {}", sum(&|_| true), counts.values().filter(|v| **v == 0).count());
            both.extend(counts.iter().map(|(k, v)| (*k, *v)));
            let never: Vec<_> =
                stage.placed.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| rec.scenes[stage.scene].objects[k.0][k.1].id).collect();
            println!("  scenery with no model: {} of {}", never.len(), stage.placed.len());
        }
        println!("both: {} groups, {} bytes", both.len(), both.values().sum::<usize>());
    }
}
