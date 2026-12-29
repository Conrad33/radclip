//! What there is to draw at a moment of a recording: meshes, and where they go.

use super::anim::{self, At, Moves, frame_at};
use super::assets::{Assets, Key, Thing, eighth, quarter};
use super::cache::{Got, here};
use super::camera::{CYCLE, Camera, distance, least_pitch};
use super::defs::Sequence;
use super::flat::Piece;
use super::flat::Sign;
use super::ground::{self, SCENE, Terrain, Tile};
use super::maps;
use super::model::{UNSEEN, rgb};
use super::recording::{Afloat, Boat, Look, Object, Recording, Sample, Scene, Seen, last_by};
use super::screen::{Canvas, Show};
use super::signs::{self, Person};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The game's units along a tile.
pub const TILE: f64 = 128.;
/// How far away what isn't scenery is shown, in tiles.
const FAR: f64 = 32.;
/// How high the game's picture is taken to be when a recording doesn't have its window, in dots.
const GAME_HEIGHT: f32 = 540.;
/// More than the game has at once.
const MOST: usize = 2048;
/// For how many of its cycles where the camera was before still tells where it is.
const CYCLES: i32 = 400;
/// Tiles along a side of the squares the ground and scenery are kept in, and how many of those are shown
/// each way.
const SQUARE: i32 = 8;
const SQUARES: i32 = 4;
/// How many meshes to keep that may not be needed again.
const KEEP: usize = 4096;
/// On top of others by this much, for faces in the same place.
const LAYER: f32 = 0.6;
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
}

#[derive(Clone)]
pub struct Placed {
    pub mesh: Arc<Mesh>,
    pub at: [f64; 3],
    /// in the game's angles, 2048 to a turn
    pub yaw: i32,
    pub pitch: i32,
}

/// Everything at a moment, in the order it's drawn.
#[derive(Default)]
pub struct Picture {
    /// what the camera looks at
    pub focus: [f64; 3],
    pub sky: [u8; 3],
    pub floor: Vec<Placed>,
    /// under a bridge
    pub under: Vec<Placed>,
    pub people: Vec<Placed>,
    pub things: Vec<Placed>,
    /// what's flat, over everything else
    pub signs: Vec<Sign>,
    /// the game's interface, over that
    pub screen: Option<Shown>,
    /// something isn't here yet
    pub partial: bool,
    /// the game's own camera
    pub seen: Option<Seen>,
    /// where animated textures are, in 50ths of a second
    pub tick: f64,
}

/// The game's interface at a moment, in the dots of its window.
pub struct Shown {
    pub canvas: Canvas,
    pub pieces: Arc<Vec<Piece>>,
    pub rings: Vec<Piece>,
}

impl Shown {
    /// How large the window's dots are on a picture, and where its corner is: as large as fits.
    pub fn fit(&self, (w, h): (u32, u32)) -> (f32, [f32; 2]) {
        let (w, h, cw, ch) = (w as f32, h as f32, self.canvas.w as f32, self.canvas.h as f32);
        let scale = (w / cw).min(h / ch);
        (scale, [((w - cw * scale) / 2.).round(), ((h - ch * scale) / 2.).round()])
    }
}

/// A recording and the game's data, with what's been made of them so far.
pub struct Stage {
    pub rec: Arc<Recording>,
    pub assets: Assets,
    /// the scene `squares`, `floors` and `placed` are of
    scene: usize,
    /// lists of scenery by the plane it's shown with and its square
    squares: HashMap<(i32, i32, i32), Vec<usize>>,
    floors: HashMap<(i32, i32, i32), Arc<Mesh>>,
    /// scenery that never moves, by its list and place in it
    placed: HashMap<(usize, usize), Option<Placed>>,
    meshes: HashMap<Pose, Arc<Mesh>>,
    decks: HashMap<usize, Arc<Mesh>>,
    /// how high the highest ground around a tile is
    highs: HashMap<(i32, i32, i32), f32>,
    /// what the game's maps add: which of them are of the same build, scenery under bridges, and what
    /// shows from the planes above another, by square
    maps: HashMap<u32, bool>,
    added: Vec<Object>,
    above: HashMap<(i32, i32, i32), Vec<usize>>,
    /// what's shown of the interface, and how it looked last with the state it was in
    pub show: Show,
    screen: Option<(usize, Arc<Vec<Piece>>)>,
}

/// A model at a moment of its animations: each sequence and its frame.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Pose {
    key: Key,
    action: Option<(i32, usize)>,
    movement: Option<(i32, usize)>,
}

/// A boat at a moment.
struct Moored<'a> {
    index: usize,
    boat: &'a Boat,
    at: Afloat,
    /// how high its keel is
    base: f64,
}

struct Moment<'a> {
    terrain: &'a Terrain,
    t: f64,
    centre: Sample,
    scene: &'a Scene,
    boats: Vec<Moored<'a>>,
}

impl Moment<'_> {
    /// How high someone stands.
    fn height(&self, x: f64, y: f64) -> f64 {
        let deck = self.boats.iter().find_map(|b| b.boat.deck_height(b.at, self.t, x, y).map(|h| b.base + f64::from(h)));
        deck.unwrap_or_else(|| f64::from(self.terrain.height(x, y, self.centre.plane).unwrap_or(0.)))
    }

    fn near(&self, x: f64, y: f64, tiles: f64) -> bool {
        (x - self.centre.x).abs() <= tiles && (y - self.centre.y).abs() <= tiles
    }
}

impl Stage {
    pub fn new(rec: Arc<Recording>, assets: Assets) -> Self {
        let mut s = Self {
            rec,
            assets,
            scene: usize::MAX,
            squares: HashMap::new(),
            floors: HashMap::new(),
            placed: HashMap::new(),
            meshes: HashMap::new(),
            decks: HashMap::new(),
            highs: HashMap::new(),
            maps: HashMap::new(),
            added: vec![],
            above: HashMap::new(),
            show: Show { screen: true, clicks: true },
            screen: None,
        };
        s.enter(0);
        s
    }

    fn enter(&mut self, scene: usize) {
        if scene == self.scene {
            return;
        }
        self.scene = scene;
        self.squares.clear();
        self.floors.clear();
        self.placed.clear();
        self.decks.clear();
        self.highs.clear();
        self.maps.clear();
        self.added.clear();
        self.above.clear();
        let Some(scene) = self.rec.scenes.get(scene) else { return };
        for (i, o) in scene.objects.iter().enumerate().filter_map(|(i, track)| Some((i, track.first()?))) {
            self.squares.entry(square(scene, o)).or_default().push(i);
        }
    }

    pub fn at(&mut self, t: f64) -> Picture {
        let rec = self.rec.clone();
        self.enter(rec.scene_at(t));
        let sky = rec.sky_at(t).to_be_bytes();
        let mut out = Picture { sky: [sky[1], sky[2], sky[3]], tick: (t * 50. + 1e-7).floor(), ..Picture::default() };
        let Some((scene, centre)) = rec.scenes.get(self.scene).and_then(|s| Some((s, s.centre(t)?))) else { return out };
        let mut now = Moment { terrain: &scene.terrain, t, centre, scene, boats: vec![] };
        for (index, boat) in scene.boats.iter().enumerate() {
            let Some(at) = boat.at(t).filter(|p| p.plane == centre.plane && now.near(p.x, p.y, 48.)) else { continue };
            let sea = now.terrain.height(at.x, at.y, at.plane).unwrap_or(0.);
            let deck = boat.height(f64::from(boat.size.0) / 2., f64::from(boat.size.1) / 2., 0);
            now.boats.push(Moored { index, boat, at, base: f64::from(sea - deck) });
        }
        out.seen = scene.seen(t);
        out.focus = [centre.x * TILE, centre.y * TILE, now.height(centre.x, centre.y)];

        self.people(&now, &rec, &mut out);
        self.drops(&now, &mut out);
        self.effects(&now, &mut out);
        self.ground(&now, &mut out);
        self.scenery(&now, &mut out);
        self.on_boats(&now, &mut out);
        self.interface(&rec, t, &mut out);
        // the game's windows have a bar of their own
        if let Some(b) = rec.boss_at(t).filter(|_| !(self.show.screen && rec.screen.windowed(t))) {
            signs::boss(&mut self.assets, b, &mut out);
        }
        out
    }

    fn interface(&mut self, rec: &Recording, t: f64, out: &mut Picture) {
        let has = rec.screen.has();
        let (screen, clicks) = (self.show.screen && has.screen, self.show.clicks && has.clicks);
        if !screen && !clicks {
            return;
        }
        let mut pieces = Arc::default();
        if let Some(state) = rec.screen.state(t).filter(|_| screen) {
            if let Some((_, p)) = self.screen.as_ref().filter(|s| s.0 == state) {
                pieces = p.clone();
            } else {
                let (all, later) = rec.screen.pieces(&mut self.assets, t);
                pieces = Arc::new(all);
                out.partial |= later;
                self.screen = (!later).then(|| (state, pieces.clone()));
            }
        }
        let rings = if clicks { rec.screen.rings(t) } else { vec![] };
        out.screen = Some(Shown { canvas: rec.screen.canvas(t), pieces, rings });
    }

    /// Where a picture of a moment is seen from: the game's own camera if `recorded` and there is one, or
    /// one that turns around the player as the game's does.
    pub fn eye(&mut self, p: &mut Picture, t: f64, camera: &Camera, recorded: bool, size: (u32, u32)) -> Eye {
        let eye = if let Some(s) = p.seen.filter(|_| recorded) {
            p.focus = [s.at[0] * TILE, s.at[1] * TILE, s.at[2]];
            Eye::new(s.yaw, s.pitch, 0., s.zoom)
        } else {
            let least = self.least_pitch(t);
            let height = self.rec.screen.view_height();
            p.focus = p.looked_at(camera, height).unwrap_or([p.focus[0], p.focus[1], p.focus[2] + camera.above()]);
            let pitch = if least > least_pitch(0.) { camera.pitch.max(least) } else { camera.pitch };
            Eye::new(camera.yaw, pitch, distance(pitch, height), camera.scale())
        };
        match &p.screen {
            Some(s) => eye.behind(s, size),
            None => eye,
        }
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
    /// when to go on from, or None at the end, and whether something there isn't here yet.
    pub fn look_ahead(&mut self, t: f64) -> (Option<f64>, bool) {
        self.assets.cache.wait = std::time::Instant::now();
        let picture = self.at(t);
        let mut later = picture.partial;
        for id in picture.textures() {
            later |= matches!(self.assets.texture(id as i32), Got::Later);
        }
        (Some(t + 0.2).filter(|t| *t < self.rec.duration), later)
    }

    /// A model at a moment of its animations, which start at a frame and a time.
    fn mesh(&mut self, key: &Key, action: Option<(i32, usize)>, movement: Option<(i32, usize)>) -> Got<Arc<Mesh>> {
        let pose = Pose { key: key.clone(), action, movement };
        if let Some(m) = self.meshes.get(&pose) {
            return Got::Here(m.clone());
        }
        let thing = here!(self.assets.thing(key));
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
        let (a, m) = (here!(load(action)), here!(load(movement)));
        type Loaded = Option<(Arc<Sequence>, Moves, usize)>;
        fn at(a: &Loaded) -> Option<At<'_>> {
            a.as_ref().map(|(sequence, moves, frame)| At { sequence, moves, frame: *frame })
        }
        let still = a.is_none() && m.is_none();
        let turn = |v: &Vec<[i32; 3]>, by| v.iter().map(|v| quarter(*v, by)).collect();
        let vertices = turn(&thing.lit.model.vertices, -thing.quarter);
        let mut posed = anim::pose(&thing.lit, vertices, at(&a), at(&m));
        posed.vertices = turn(&posed.vertices, thing.quarter);
        let lift = if matches!(key, Key::Object { kind: 22, .. }) { DECORATION } else { 0. };
        let mesh = Arc::new(build(&thing, &posed, still, lift, |_, _| 0.));
        if self.meshes.len() >= KEEP {
            self.meshes.clear();
        }
        self.meshes.insert(pose, mesh.clone());
        Got::Here(mesh)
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

    fn people(&mut self, now: &Moment, rec: &Recording, out: &mut Picture) {
        let mut all = vec![];
        for (i, a) in now.scene.actors.iter().enumerate() {
            let Some(mut s) = a.sample(now.t).filter(|s| s.plane == now.centre.plane && now.near(s.x, s.y, FAR)) else { continue };
            let look = rec.look(&a.name, now.t);
            let npc = look.map(|l| l.npc).filter(|n| *n >= 0).unwrap_or(if s.npc >= 0 { s.npc } else { a.npc });
            let (size, first) = if npc < 0 { (1, false) } else { self.assets.npc(npc).here().map_or((1, false), |d| (d.size, d.first)) };
            if !s.fine {
                let off = f64::from(size - 1) / 2.;
                (s.x, s.y) = (s.x + off, s.y + off);
            }
            let person = Person {
                at: [s.x * TILE, s.y * TILE, now.height(s.x, s.y)],
                sample: s,
                hits: a.hits_at(now.t),
                says: a.says_at(now.t),
                icons: a.icons_at(now.t),
            };
            signs::over(&mut self.assets, &person, out);
            let order = match () {
                () if first && look.is_none() => 0,
                () if a.name == "player" => 1,
                () if npc < 0 || look.is_some() => 2,
                () => 3,
            };
            let middle = |v: f64| (v * TILE).round() as i32;
            let tile = Some((middle(s.x), middle(s.y))).filter(|(x, y)| size == 1 && x & 127 == 64 && y & 127 == 64);
            all.push(((order, s.slot, i), tile, (s, npc, look)));
        }
        for (_, _, (s, npc, look)) in one_to_a_tile(all).into_iter().take(MOST) {
            let at = [s.x * TILE, s.y * TILE, now.height(s.x, s.y)];
            match self.person(&s, npc, look, now.t) {
                Got::Here(mesh) => out.people.push(Placed { mesh, at, yaw: s.orientation, pitch: 0 }),
                Got::Later => out.partial = true,
                Got::Never => {}
            }
            let Some(g) = s.graphic else { continue };
            match self.spell(g.id, 0, now.t - g.start, false) {
                Got::Here((mesh, turned)) => {
                    let at = [at[0], at[1], at[2] + f64::from(g.height)];
                    out.things.push(Placed { mesh, at, yaw: s.orientation + turned, pitch: 0 });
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
                let held = |v: i32| if v >= 512 { v - 512 + 2048 } else { v };
                (weapon, shield) = (held(d.weapon), held(d.shield));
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
        for d in now.scene.drops.iter().filter(|d| now.t >= d.start && now.t < d.end && d.plane == now.centre.plane) {
            let (x, y) = (f64::from(d.x) + 0.5, f64::from(d.y) + 0.5);
            if now.near(x, y, FAR) {
                let mesh = self.mesh(&Key::Item(d.id, d.quantity), None, None);
                out.put(mesh, [x * TILE, y * TILE, now.height(x, y)], 0, 0);
            }
        }
    }

    fn effects(&mut self, now: &Moment, out: &mut Picture) {
        let mut left = MOST;
        for e in &now.scene.effects {
            let Some(p) = e.at(now.scene, now.centre.plane, now.t, |npc| self.size(npc)) else { continue };
            if !now.near(p.x, p.y, FAR) || left == 0 {
                continue;
            }
            left -= 1;
            let from = if e.flight.is_some() { now.height(p.x, p.y) } else { 0. };
            match self.spell(e.id, e.frame, now.t - e.start + e.ran, true) {
                Got::Here((mesh, turned)) => {
                    out.put(Got::Here(mesh), [p.x * TILE, p.y * TILE, from + p.height], p.yaw + turned, p.pitch);
                }
                Got::Later => out.partial = true,
                Got::Never => {}
            }
        }
    }

    /// The squares around the camera's middle, on the planes up to the player's.
    fn around(now: &Moment) -> impl Iterator<Item = (i32, i32, i32)> + use<> {
        let square = |v: f64| (v as i32).div_euclid(SQUARE);
        let (x, y) = (square(now.centre.x), square(now.centre.y));
        let each = -SQUARES..=SQUARES;
        (0..=now.centre.plane).flat_map(move |p| each.clone().flat_map(move |dx| (-SQUARES..=SQUARES).map(move |dy| (p, x + dx, y + dy))))
    }

    fn ground(&mut self, now: &Moment, out: &mut Picture) {
        let terrain = now.terrain;
        for key @ (plane, sx, sy) in Self::around(now) {
            let (x0, y0) = (sx * SQUARE, sy * SQUARE);
            let mesh = self.floors.entry(key).or_insert_with(|| {
                let mut tiles = vec![];
                for (x, y) in (x0..x0 + SQUARE).flat_map(|x| (y0..y0 + SQUARE).map(move |y| (x, y))) {
                    if plane == 0 && terrain.is_bridge(x, y) {
                        tiles.extend(terrain.tile(x, y, 0));
                    }
                    tiles.extend(terrain.tile(x, y, terrain.stored_plane(x, y, plane)));
                }
                Arc::new(floor(&tiles, [x0, y0], true))
            });
            if !mesh.solid.is_empty() {
                let at = [f64::from(x0) * TILE, f64::from(y0) * TILE, 0.];
                out.floor.push(Placed { mesh: mesh.clone(), at, yaw: 0, pitch: 0 });
            }
        }
    }

    /// Reads the maps around the camera's middle, for what the recording lacks from them.
    fn read_maps(&mut self, now: &Moment, out: &mut Picture) {
        if now.scene.terrain.instance {
            return;
        }
        let numbers: HashSet<u32> = Self::around(now).filter_map(|(_, x, y)| maps::number(x * SQUARE, y * SQUARE)).collect();
        for n in numbers {
            if self.maps.contains_key(&n) {
                continue;
            }
            let fits = match self.assets.map(n) {
                Got::Here(m) => m.fits(n, now.scene).then_some(m),
                Got::Later => {
                    out.partial = true;
                    continue;
                }
                Got::Never => None,
            };
            self.maps.insert(n, fits.is_some());
            for o in fits.iter().flat_map(|m| m.under_bridges(now.scene)) {
                self.squares.entry(square(now.scene, &o)).or_default().push(now.scene.objects.len() + self.added.len());
                self.added.push(o);
            }
        }
    }

    /// What the maps added: scenery under bridges, and what's shown from above.
    #[cfg(test)]
    pub fn added(&self) -> (Vec<[i32; 4]>, Vec<[i32; 3]>) {
        let above = self.above.values().flatten().map(|i| &self.rec.scenes[self.scene].objects[*i][0]);
        (self.added.iter().map(|o| [o.id, o.x, o.y, o.plane]).collect(), above.map(|o| [o.x, o.y, o.plane]).collect())
    }

    /// Scenery from the planes above one that the game shows from there too, by its square.
    fn above(&mut self, now: &Moment, key: (i32, i32, i32)) -> Vec<usize> {
        let (plane, x, y) = key;
        let Some(n) = maps::number(x * SQUARE, y * SQUARE).filter(|n| self.maps.get(n) == Some(&true)) else { return vec![] };
        let Got::Here(map) = self.assets.map(n) else { return vec![] };
        let squares = &self.squares;
        let find = || {
            let all = (plane + 1..=3).filter_map(|p| squares.get(&(p, x, y))).flatten().copied();
            let shown = |i: &usize| {
                let Some(o) = now.scene.objects.get(*i).and_then(|t| t.first()) else { return false };
                let up = o.plane + i32::from(now.terrain.is_bridge(o.x, o.y));
                let ground = now.terrain.stored_height(f64::from(o.x), f64::from(o.y), up.min(3));
                map.shown(up, o.x, o.y) && ground.is_some()
            };
            all.filter(shown).collect()
        };
        self.above.entry(key).or_insert_with(find).clone()
    }

    fn scenery(&mut self, now: &Moment, out: &mut Picture) {
        self.read_maps(now, out);
        for key in Self::around(now) {
            let mut tracks = self.squares.get(&key).cloned().unwrap_or_default();
            if key.0 == now.centre.plane {
                tracks.extend(self.above(now, key));
            }
            for i in tracks {
                let added;
                let (j, o) = if let Some(track) = now.scene.objects.get(i) {
                    let Some(j) = last_by(track, now.t, |o| o.t) else { continue };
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
                    match self.object(now, o) {
                        Got::Here((p, moves)) => {
                            if !moves {
                                self.placed.insert((i, j), Some(p.clone()));
                            }
                            Some(p)
                        }
                        Got::Later => {
                            out.partial = true;
                            None
                        }
                        Got::Never => {
                            self.placed.insert((i, j), None);
                            None
                        }
                    }
                };
                if let Some(p) = placed {
                    if under_bridge(now.scene, o) { out.under.push(p) } else { out.things.push(p) }
                }
            }
        }
    }

    /// A piece of scenery in its place, and whether it moves.
    fn object(&mut self, now: &Moment, o: &Object) -> Got<(Placed, bool)> {
        let def = here!(self.assets.object(o.id));
        let (x, y) = Assets::centre(&def, o);
        let terrain = now.terrain;
        let plane = if under_bridge(now.scene, o) { 0 } else { terrain.stored_plane(o.x, o.y, o.plane) };
        let height = terrain.stored_height(x, y, plane).unwrap_or(0.);
        let at = [x * TILE, y * TILE, f64::from(height)];
        let (key, frame) = here!(self.scenery_frame(o, now.t));
        let mesh = if frame.is_none() && def.contoured {
            let thing = here!(self.assets.thing(&key));
            let posed = anim::pose(&thing.lit, thing.lit.model.vertices.clone(), None, None);
            let lift = if o.kind == 22 { DECORATION } else { 0. };
            let ground = |dx: f32, dy: f32| {
                let (x, y) = (x + f64::from(dx) / TILE, y + f64::from(dy) / TILE);
                terrain.stored_height(x, y, plane).map_or(0., |h| h - height)
            };
            Arc::new(build(&thing, &posed, true, lift, ground))
        } else {
            here!(self.mesh(&key, frame, None))
        };
        Got::Here((Placed { mesh, at, yaw: 0, pitch: 0 }, frame.is_some()))
    }

    fn scenery_frame(&mut self, o: &Object, t: f64) -> Got<(Key, Option<(i32, usize)>)> {
        let own = here!(self.assets.object(o.id)).animation;
        let animation = if o.animation >= 0 { o.animation } else { own };
        let frame = here!(self.frame(animation, 0, t - o.animated, true));
        Got::Here((Key::Object { id: o.id, kind: o.kind, orientation: o.orientation }, frame))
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
            out.floor.push(Placed { mesh: deck.clone(), at, yaw, pitch: 0 });
            let Some(i) = last_by(&m.boat.looks, now.t, |l| l.0) else { continue };
            for o in &m.boat.looks[i].1 {
                let Some(def) = self.assets.object(o.id).here() else { continue };
                let (x, y) = Assets::centre(&def, o);
                let height = m.base + f64::from(m.boat.height(x, y, o.plane));
                let (x, y) = m.boat.place(m.at, x, y);
                let mesh = self.scenery_frame(o, now.t).then(|(key, frame)| self.mesh(&key, frame, None));
                out.put(mesh, [x * TILE, y * TILE, height], yaw, 0);
            }
        }
    }
}

impl Picture {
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

    fn put(&mut self, mesh: Got<Arc<Mesh>>, at: [f64; 3], yaw: i32, pitch: i32) {
        match mesh {
            Got::Here(mesh) => self.things.push(Placed { mesh, at, yaw, pitch }),
            Got::Later => self.partial = true,
            Got::Never => {}
        }
    }

    /// The textures it needs, as one more than each's number.
    pub fn textures(&self) -> std::collections::HashSet<u32> {
        let all = [&self.floor, &self.under, &self.people, &self.things].into_iter().flatten();
        all.flat_map(|p| p.mesh.solid.iter().chain(&p.mesh.clear).step_by(3)).map(|v| v.texture).filter(|t| *t > 0).collect()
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

/// Which square a piece of scenery is in, and the plane it's shown with.
fn square(scene: &Scene, o: &Object) -> (i32, i32, i32) {
    let plane = if under_bridge(scene, o) { 0 } else { o.plane };
    (plane, o.x.div_euclid(SQUARE), o.y.div_euclid(SQUARE))
}

/// Scenery the game keeps on the top plane while it's really below a bridge.
fn under_bridge(scene: &Scene, o: &Object) -> bool {
    o.plane == 3 && scene.terrain.is_bridge(o.x, o.y)
}

fn new_mesh(still: bool) -> Mesh {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    Mesh { id, still, solid: vec![], clear: vec![], order: vec![] }
}

/// Lightness of a textured face as a grey to multiply its texture by.
fn grey(light: i32) -> [u8; 3] {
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
    mesh
}

/// Makes a model's triangles. `ground` gives how much higher the ground is so far east and north.
fn build(thing: &Thing, posed: &anim::Posed, still: bool, lift: f32, ground: impl Fn(f32, f32) -> f32) -> Mesh {
    let mut mesh = new_mesh(still);
    let model = &thing.lit.model;
    let lowest = model.faces.iter().map(|f| f.priority).min().unwrap_or(0);
    let (width, height) = (thing.width as f32 / 128., thing.height as f32 / 128.);
    let place = |i: u16| {
        let v = posed.vertices[usize::from(i)];
        let [x, y, z] = if thing.eighth { eighth(v) } else { v }.map(|v| v as f32);
        [x * width, z * width, ground(x * width, z * width) - y * height]
    };
    let mut clear_order = vec![];
    for (i, (f, shades)) in model.faces.iter().zip(&thing.lit.shades).enumerate() {
        let transparency = posed.transparency[i];
        let Some(shades) = shades.filter(|_| transparency < UNSEEN) else { continue };
        let uv = if f.texture < 0 { [[0.; 2]; 3] } else { thing.lit.uv(f) };
        let opacity = 255 - transparency;
        let corners = std::array::from_fn::<_, 3, _>(|k| {
            let [r, g, b] = if f.texture < 0 { rgb(shades[k]) } else { grey(i32::from(shades[k])) };
            Vertex {
                at: place(f.corners[k]),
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
    mesh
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

    /// Lines what it sees up with the game's window.
    pub fn behind(self, s: &Shown, size: (u32, u32)) -> Self {
        let (scale, _) = s.fit(size);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let ([x, y, vw, vh], cw, ch) = (s.canvas.view.map(|v| v as f32), s.canvas.w as f32, s.canvas.h as f32);
        Self {
            focal: self.focal * vh * scale / h,
            shift: [(2. * x + vw - cw) * scale / w, (ch - 2. * y - vh) * scale / h],
            dot: scale / h,
            ..self
        }
    }

    /// How far a point, from the focus, is to the right, up, and away.
    pub fn see(&self, [x, y, up]: [f32; 3]) -> [f32; 3] {
        let (right, away) = (x * self.cos_yaw + y * self.sin_yaw, y * self.cos_yaw - x * self.sin_yaw);
        let distance = self.distance + away * self.cos_pitch - up * self.sin_pitch;
        [right, away * self.sin_pitch + up * self.cos_pitch, distance]
    }
}

/// The order to draw someone's triangles in, as the game does: by priority, farthest first in each, with
/// the last two priorities put between the others by how far they are. `far` is each triangle's distance.
pub fn painter(order: &[u8], far: &[f32]) -> Vec<u32> {
    let mut groups: [Vec<u32>; 12] = Default::default();
    for (i, p) in order.iter().enumerate() {
        groups[usize::from(*p).min(11)].push(i as u32);
    }
    let at = |i: u32| far[i as usize];
    for g in &mut groups {
        g.sort_by(|a, b| at(*b).total_cmp(&at(*a)));
    }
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
mod tests {
    use super::*;

    #[test]
    fn people_are_painted_by_priority_then_distance() {
        assert_eq!(painter(&[1, 0, 1, 0], &[5., 1., 9., 2.]), [3, 1, 2, 0]);
        // a held thing in front of the body comes after it, and one behind before
        assert_eq!(painter(&[1, 10], &[5., 9.]), [1, 0]);
        assert_eq!(painter(&[1, 10], &[5., 2.]), [0, 1]);
    }

    #[test]
    fn one_of_those_on_a_tile_is_shown() {
        let shown = |all: &[Standing<i32, &'static str>]| one_to_a_tile(all.to_vec()).iter().map(|p| p.2).collect::<Vec<_>>();
        let (here, there) = (Some((64, 64)), Some((192, 64)));
        assert_eq!(shown(&[(3, here, "cat"), (1, here, "player"), (2, there, "other")]), ["player", "other"]);
        assert_eq!(shown(&[(1, here, "player"), (0, here, "banker"), (3, None, "giant")]), ["banker", "giant"]);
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
    fn the_world_lines_up_with_the_games_window() {
        let at = |canvas: [i32; 2], view, size| {
            let canvas = super::super::screen::Screen::default().canvas(0.).with(canvas, view);
            let s = Shown { canvas, pieces: Arc::default(), rings: vec![] };
            let e = Eye::new(0., 290., 1000., 1.).behind(&s, size);
            (s.fit(size), e.focal, e.shift)
        };
        // the whole window, narrower than the picture and then wider
        assert_eq!(at([1000, 1000], [0, 0, 1000, 1000], (2000, 1000)), ((1., [500., 0.]), 2., [0.; 2]));
        assert_eq!(at([2000, 500], [0, 0, 2000, 500], (1000, 1000)), ((0.5, [0., 375.]), 0.5, [0.; 2]));
        // a part of it: its middle is 100 left of the window's, and 50 above
        let (_, focal, shift) = at([800, 400], [100, 50, 400, 200], (800, 400));
        assert_eq!((focal, shift), (1., [-0.25, 0.25]));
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
                let all = [&p.floor, &p.under, &p.people, &p.things].into_iter().flatten();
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
