//! What a recording holds, and where everything in it is at a moment.

use super::camera::CYCLE;
use super::ground::Terrain;
use super::screen::Screen;
use super::sky::Sky;
use super::voice::Voice;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

/// The sky when a recording gives no colour for it.
const SKY: i32 = 0;
/// The most time and distance between two places someone is moved smoothly between.
const MAX_GAP: f64 = 1.2;
const MAX_STEP: f64 = 8.;
/// How long after they were last seen someone is still there.
const SEEN: f64 = 2.;
/// Rows closer together than this are of one cycle: the camera's comes just before everyone's places.
const NEAR: f64 = 0.001;
/// Rows farther apart than this have cycles between them that nothing was recorded in.
const HOLE: f64 = 0.035;
/// How long a game tick is, how close together rows are of the same one, and how far apart they are when none
/// was recorded in between: a tick can come late.
const TICK: f64 = 0.6;
const SAME_TICK: f64 = 0.05;
const NO_TICKS: f64 = 1.5;

#[derive(Default)]
pub struct Recording {
    pub duration: f64,
    /// which build of the game it's of
    pub revision: i32,
    /// when it was made, in seconds since 1970
    #[cfg_attr(not(test), allow(dead_code))]
    pub made: Option<i64>,
    pub sky: Vec<(f64, i32)>,
    /// the models around the camera in places that have one, or none
    pub domes: Vec<(f64, Option<Arc<Sky>>)>,
    pub scenes: Vec<Scene>,
    /// how each player looks, by name
    pub looks: HashMap<String, Vec<(f64, Look)>>,
    pub sounds: Vec<Heard>,
    pub voice: Voice,
    /// the game's volumes: everything, effects, and effects from a place
    pub volumes: Vec<(f64, [i32; 3])>,
    /// the game's interface
    pub screen: Screen,
}

/// Damage shown over someone.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: f64,
    pub end: f64,
    pub amount: i32,
    /// the game's number for how it looks, or -1
    pub kind: i32,
    /// settings that change that
    pub no_tint: i32,
    pub no_max: i32,
    /// which of the places for hits it takes
    pub place: usize,
}

/// Something said, shown over whoever said it.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// A sound effect that was played.
pub struct Heard {
    pub t: f64,
    pub id: i32,
    pub from: Option<From>,
}

/// Where a sound comes from, and how many tiles away it's heard.
#[derive(Clone, Copy)]
pub struct From {
    pub x: i32,
    pub y: i32,
    pub plane: i32,
    pub range: i32,
}

/// What a player wears, or the creature they've become.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub equipment: Vec<i32>,
    pub colours: Vec<i32>,
    pub female: bool,
    pub npc: i32,
}

/// Somewhere with its own ground and people: the recording moves to another when the game loads one.
pub struct Scene {
    pub start: f64,
    pub terrain: Terrain,
    pub actors: Vec<Actor>,
    pub names: HashMap<String, usize>,
    pub objects: Vec<Vec<Object>>,
    pub drops: Vec<Drop>,
    pub effects: Vec<Effect>,
    pub boats: Vec<Boat>,
    /// where it was seen from
    pub cameras: Vec<Seen>,
}

/// The game's own camera at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub t: f64,
    /// in tiles, and how high in the game's units
    pub at: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    /// how large something is, as a part of the picture's height
    pub zoom: f64,
}

pub struct Drop {
    pub start: f64,
    pub end: f64,
    pub x: i32,
    pub y: i32,
    pub plane: i32,
    pub id: i32,
    pub quantity: i32,
}

/// A piece of scenery, from `t` until the next in its list.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub t: f64,
    /// when its animation began: earlier than `t` if it's the same piece told of again
    pub animated: f64,
    pub x: i32,
    pub y: i32,
    pub plane: i32,
    pub id: i32,
    /// its place and shape, as the game numbers them: 0 to 9 walls, 10 and 11 things, 22 on the ground
    pub kind: i32,
    pub orientation: i32,
    /// 0 for things that take whole tiles, by their size
    pub layer: i32,
    pub animation: i32,
    pub present: bool,
}

#[derive(Default)]
pub struct Actor {
    pub name: String,
    pub npc: i32,
    /// where they were each game tick, and in between
    pub ticks: Vec<Sample>,
    pub moves: Vec<Sample>,
    pub present: Vec<(f64, bool)>,
    pub npcs: Vec<(f64, i32)>,
    pub hits: Vec<Hit>,
    pub said: Vec<Said>,
    /// sprites over them, and which of their pictures
    pub icons: Vec<(f64, Vec<(i32, i32)>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub t: f64,
    pub x: f64,
    pub y: f64,
    pub plane: i32,
    pub orientation: i32,
    pub animation: i32,
    pub frame: i32,
    /// the animation for standing or walking
    pub pose: i32,
    pub npc: i32,
    /// where they are in the game's list of who's on a tile, which is who it draws; -1 if unknown
    pub slot: i32,
    pub graphic: Option<Graphic>,
    /// how tall they are, and how much of their health bar is left, out of how much, if it shows
    pub height: i32,
    pub health: Option<(i32, i32)>,
    pub frame_start: f64,
    pub pose_start: f64,
    /// from `moves`
    pub fine: bool,
}

/// An effect on someone, such as a spell landing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Graphic {
    pub id: i32,
    pub height: i32,
    pub start: f64,
}

/// The last of a list in order of time that's at or before `t`.
pub fn last_by<T>(list: &[T], t: f64, time: impl Fn(&T) -> f64) -> Option<usize> {
    list.partition_point(|x| time(x) <= t).checked_sub(1)
}

fn last<T>(list: &[(f64, T)], t: f64) -> Option<&(f64, T)> {
    last_by(list, t, |x| x.0).map(|i| &list[i])
}

impl Recording {
    pub fn sky_at(&self, t: f64) -> i32 {
        // the first is recorded a moment after the start
        let i = last_by(&self.sky, t, |s| s.0).unwrap_or(0);
        let Some(&(start, colour)) = self.sky.get(i) else { return SKY };
        // black while a place loads is the colour around it
        if colour == 0
            && let Some(&(next, after)) = self.sky.get(i + 1)
            && after != 0
        {
            if i == 0 && next <= 0.6 {
                return after;
            }
            if i > 0 && next - start <= 0.2 {
                return self.sky[i - 1].1;
            }
        }
        colour
    }

    pub fn dome_at(&self, t: f64) -> Option<&Arc<Sky>> {
        last(&self.domes, t)?.1.as_ref()
    }

    pub fn scene_at(&self, t: f64) -> usize {
        last_by(&self.scenes, t, |s| s.start).unwrap_or(0)
    }

    /// The times steps go to: the start, each of the game's cycles as it was recorded, and the end. The
    /// rows of positions and of the camera tell when those were, as one is written in each cycle that
    /// something moves in. Where there's none, it's every 20 ms.
    pub fn stops(&self) -> Vec<f64> {
        let mut all = vec![self.duration];
        for s in &self.scenes {
            all.extend(s.actors.iter().flat_map(|a| a.moves.iter().map(|m| m.t)));
            all.extend(s.boats.iter().flat_map(|b| b.poses.iter().map(|p| p.0)));
            all.extend(s.cameras.iter().map(|c| c.t));
        }
        self.spaced(all, NEAR, HOLE, CYCLE)
    }

    /// When the game's ticks were, with the start and the end: the rows of where everyone is are written on them.
    /// Where there's none, as while a place loads, it's every 0.6 s.
    pub fn ticks(&self) -> Vec<f64> {
        let mut all = vec![self.duration];
        all.extend(self.scenes.iter().flat_map(|s| &s.actors).flat_map(|a| a.ticks.iter().map(|s| s.t)));
        self.spaced(all, SAME_TICK, NO_TICKS, TICK)
    }

    /// Times in order from the start on, with those closer than `near` as one, and where they're more than `hole`
    /// apart, one every `every` in between.
    fn spaced(&self, mut all: Vec<f64>, near: f64, hole: f64, every: f64) -> Vec<f64> {
        // the start shows how it was at the opening
        let opening = self.scenes.first().map_or(0., Scene::opening);
        all.retain(|t| *t > opening);
        all.sort_by(f64::total_cmp);
        let (mut out, mut last) = (vec![0.], 0.);
        for t in all {
            if t - last >= near {
                if t - last > hole {
                    let from = last;
                    out.extend((1..).map(|i| from + f64::from(i) * every).take_while(|x| *x < t - every / 2.));
                }
                out.push(t);
            } else if let [_, .., end] = &mut out[..] {
                // the last of them has everything in it
                *end = t;
            } else {
                continue;
            }
            last = t;
        }
        out
    }

    /// Whether there's anything above the ground floor. An instance's roofs aren't known.
    pub fn has_roofs(&self) -> bool {
        let above = |s: &Scene, o: &Object| o.plane > 0 && !s.terrain.is_bridge(o.x, o.y);
        self.scenes.iter().any(|s| !s.terrain.instance && s.objects.iter().flatten().any(|o| above(s, o)))
    }

    pub fn look(&self, name: &str, t: f64) -> Option<&Look> {
        last(self.looks.get(name)?, t).map(|l| &l.1)
    }
}

impl Scene {
    pub fn new(start: f64, place: &str) -> Self {
        let mut terrain = Terrain::default();
        terrain.instance = place.starts_with("osrs:instance");
        Self {
            start,
            terrain,
            actors: vec![],
            names: HashMap::new(),
            objects: vec![],
            drops: vec![],
            effects: vec![],
            boats: vec![],
            cameras: vec![],
        }
    }

    pub fn actor(&self, name: &str) -> Option<&Actor> {
        self.names.get(name).map(|i| &self.actors[*i])
    }

    /// The effects there are at `t`.
    pub fn effects_at(&self, t: f64) -> impl Iterator<Item = &Effect> {
        let mut flying = 0;
        self.effects.iter().filter(move |e| {
            let here = t >= e.start && t < e.end;
            flying += usize::from(here && e.flight.is_some());
            here && (e.flight.is_none() || flying <= MOST_FLYING)
        })
    }

    /// Where the game's camera was.
    pub fn seen(&self, t: f64) -> Option<Seen> {
        // one is written when it changes, so it moves only shortly before the next
        const MOVE: f64 = 0.1;
        let i = last_by(&self.cameras, t, |c| c.t).unwrap_or(0);
        // the first comes a little after the start
        self.cameras.get(i).filter(|c| c.t - t < 1.)?;
        let mut s = self.cameras[i];
        let Some(next) = self.cameras.get(i + 1).filter(|n| n.t > s.t) else { return Some(s) };
        let f = (1. - (next.t - t.max(s.t)) / (next.t - s.t).min(MOVE)).max(0.);
        let to = |a: f64, b: f64| a + (b - a) * f;
        // farther than it can turn or go at once
        let far = (next.at[0] - s.at[0]).hypot(next.at[1] - s.at[1]) > MAX_STEP;
        if !far {
            s.at = std::array::from_fn(|i| to(s.at[i], next.at[i]));
            s.yaw += ((next.yaw - s.yaw + 1024.).rem_euclid(2048.) - 1024.) * f;
            (s.pitch, s.zoom) = (to(s.pitch, next.pitch), to(s.zoom, next.zoom));
        }
        Some(s)
    }

    /// Where the camera looks: at the player who recorded, or where they were last while they aren't seen.
    pub fn centre(&self, t: f64) -> Option<Sample> {
        let player = self.actor("player");
        let near = |p: &Actor| p.place(t).or_else(|| p.moves.first().copied()).or_else(|| p.ticks.first().copied());
        player.and_then(near).or_else(|| self.actors.iter().find_map(|a| a.sample(t)))
    }

    /// When who's there is first known, a moment after the start. Until then it's shown as it is then.
    pub fn opening(&self) -> f64 {
        let first = self.actor("player").and_then(|p| p.ticks.first()).map(|s| s.t);
        first.filter(|t| *t > self.start && *t - self.start < 1.).unwrap_or(self.start)
    }
}

impl Actor {
    /// Where they are at `t`: on the way from tile to tile as the game draws them, up to a few
    /// tiles behind the one they're on.
    pub fn sample(&self, t: f64) -> Option<Sample> {
        let i = last_by(&self.ticks, t, |s| s.t)?;
        let tick = &self.ticks[i];
        let state = last(&self.present, t);
        let shown = last(&self.npcs, t);
        let gone = state.is_some_and(|(since, here)| !here || tick.t < *since) || shown.is_some_and(|(_, npc)| *npc < 0);
        if gone || t - tick.t > SEEN { None } else { self.place(t) }
    }

    /// The same, or if they aren't seen then, where they last were.
    fn place(&self, t: f64) -> Option<Sample> {
        let i = last_by(&self.ticks, t, |s| s.t)?;
        let tick = &self.ticks[i];
        let state = last(&self.present, t);
        let shown = last(&self.npcs, t);
        let fine = last_by(&self.moves, t, |s| s.t).filter(|m| {
            let m = &self.moves[*m];
            m.plane == tick.plane && state.is_none_or(|(since, here)| !here || m.t >= *since)
        });
        let mut s = match fine {
            Some(m) => self.between(&self.moves, m, t),
            None => self.between(&self.ticks, i, t),
        };
        s.npc = shown.map_or(tick.npc, |(_, npc)| *npc);
        (s.graphic, s.slot, s.fine) = (tick.graphic, tick.slot, fine.is_some());
        (s.height, s.health) = (tick.height, tick.health);
        Some(s)
    }

    pub fn hits_at(&self, t: f64) -> Vec<&Hit> {
        self.hits.iter().filter(|h| t >= h.start && t < h.end).collect()
    }

    pub fn says_at(&self, t: f64) -> Option<&str> {
        self.said.iter().rfind(|s| t >= s.start).filter(|s| t < s.end).map(|s| &s.text[..])
    }

    pub fn icons_at(&self, t: f64) -> &[(i32, i32)] {
        // those from before they last left don't count
        let since = last(&self.present, t).map_or(0., |p| p.0);
        last(&self.icons, t).filter(|i| i.0 >= since).map_or(&[], |i| &i.1)
    }

    /// Gives each hit a place. If all are taken, it goes where one would leave first.
    pub fn place_hits(&mut self) {
        let mut places = [None::<usize>; 4];
        for i in 0..self.hits.len() {
            let start = self.hits[i].start;
            let end = |p: &Option<usize>| p.map_or(f64::MIN, |h| self.hits[h].end);
            let free = places.iter().position(|p| end(p) <= start);
            let place = free.unwrap_or_else(|| (0..4).min_by(|a, b| end(&places[*a]).total_cmp(&end(&places[*b]))).unwrap_or(0));
            if let Some(old) = places[place].replace(i) {
                self.hits[old].end = self.hits[old].end.min(start);
            }
            self.hits[i].place = place;
        }
    }

    /// Place `i` of `list`, moved towards the next by how far `t` is to it.
    fn between(&self, list: &[Sample], i: usize, t: f64) -> Sample {
        let mut s = list[i];
        let Some(next) = list.get(i + 1) else { return s };
        let gap = next.t - s.t;
        let changes = self.present.get(self.present.partition_point(|p| p.0 <= s.t));
        let same = changes.is_none_or(|p| p.0 > next.t);
        if same && gap > 0. && gap <= MAX_GAP && s.plane == next.plane && (next.x - s.x).hypot(next.y - s.y) <= MAX_STEP {
            let f = ((t - s.t) / gap).clamp(0., 1.);
            s.x += (next.x - s.x) * f;
            s.y += (next.y - s.y) * f;
            let turn = ((next.orientation.wrapping_sub(s.orientation).wrapping_add(1024)) & 2047) - 1024;
            s.orientation = (s.orientation.wrapping_add((f64::from(turn) * f).round() as i32)) & 2047;
        }
        s
    }
}

/// Something shown for a while that isn't scenery: a spell on the ground, or a shot flying to someone.
pub struct Effect {
    pub id: i32,
    pub start: f64,
    pub end: f64,
    /// where its animation was, and for how long it had run, when it was first seen
    pub frame: i32,
    pub ran: f64,
    pub from: End,
    pub height: f64,
    pub flight: Option<Flight>,
}

pub struct Flight {
    pub to: End,
    pub height: f64,
    /// how steeply it leaves, and how far from its start it appears (128 to a tile)
    pub slope: f64,
    pub lead: f64,
}

/// An end of a shot: whoever it is, or a place.
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    pub actor: Option<String>,
    pub x: f64,
    pub y: f64,
    pub plane: i32,
}

/// Where an effect is and how it's turned, in the game's angles (2048 to a turn).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub height: f64,
    pub yaw: i32,
    pub pitch: i32,
}

/// The game's angles from radians.
pub fn angle(radians: f64) -> i32 {
    (radians * 1024. / PI).round() as i32
}

/// The most shots shown at once, more than the game has: each one's path is worked out for every picture.
const MOST_FLYING: usize = 256;
/// How many times a second the game moves things.
const CYCLES: f64 = 50.;

impl Effect {
    /// Where it is at `t`, or `None` if it isn't shown on `plane` then. `size` gives a
    /// creature's, and `ground` how high the ground is at a point. What flies goes from the ground where
    /// it starts to the ground where it lands, whatever is under it in between.
    pub fn at(
        &self,
        scene: &Scene,
        plane: i32,
        t: f64,
        mut size: impl FnMut(i32) -> i32,
        ground: impl Fn(f64, f64) -> f64,
    ) -> Option<Place> {
        if !(t >= self.start && t < self.end) {
            return None;
        }
        let mut place = |e: &End, t: f64| {
            let actor = e.actor.as_ref().and_then(|a| scene.actor(a));
            actor.and_then(|a| Some((a, a.sample(t)?))).map_or((e.x, e.y, e.plane), |(a, s)| {
                let npc = if s.npc >= 0 { s.npc } else { a.npc };
                let off = if npc < 0 || s.fine { 0. } else { f64::from(size(npc) - 1) * 0.5 };
                (s.x + off, s.y + off, s.plane)
            })
        };
        let Some(flight) = &self.flight else {
            let shown = self.from.plane == plane;
            return shown.then_some(Place { x: self.from.x, y: self.from.y, height: self.height, yaw: 0, pitch: 0 });
        };
        let ((ax, ay, ap), (_, _, bp)) = (place(&self.from, self.start), place(&flight.to, t));
        if ap != plane || bp != plane {
            return None;
        }
        // As the game does it: each cycle it aims again at where the target is by then, for the cycles that
        // are left, and keeps its place and how fast it rises. All of it is done again for each picture, so
        // a seek shows what playing does.
        let cycles = ((self.end - self.start) * CYCLES).round().max(1.);
        let (now, mut cycle) = ((t - self.start) * CYCLES, 0.);
        let (mut x, mut y, mut z) = (ax * 128., ay * 128., ground(ax, ay) + self.height);
        let mut rises = None;
        loop {
            let (bx, by, _) = place(&flight.to, self.start + cycle / CYCLES);
            let (dx, dy, dz) = (bx * 128. - x, by * 128. - y, ground(bx, by) + flight.height - z);
            let (mut dx, mut dy) = (dx, dy);
            if cycle == 0. {
                let away = dx.hypot(dy);
                let lead = if away > 0. { flight.lead / away } else { 0. };
                (x, y, dx, dy) = (x + dx * lead, y + dy * lead, dx * (1. - lead), dy * (1. - lead));
            }
            let left = (cycles + 1. - cycle).max(1.);
            let (east, north) = (dx / left, dy / left);
            let speed = east.hypot(north);
            let up = rises.unwrap_or(speed * (flight.slope * PI / 128.).tan());
            let more = 2. * (dz - up * left) / (left * left);
            let part = (now - cycle).min(1.);
            (x, y, z) = (x + east * part, y + north * part, z + up * part + more * part * part / 2.);
            let up = up + more * part;
            if part < 1. || cycle > cycles {
                let turned = |a: f64, b: f64| if a == 0. && b == 0. { 0 } else { angle(a.atan2(b)) };
                let (yaw, pitch) = ((1024 + turned(east, north)) & 2047, turned(up, speed));
                return (z.abs() <= 1e6).then_some(Place { x: x / 128., y: y / 128., height: z, yaw, pitch });
            }
            (rises, cycle) = (Some(up), cycle + 1.);
        }
    }
}

/// A boat: a deck with things on it, that moves over the world.
pub struct Boat {
    pub start: f64,
    pub end: f64,
    pub size: (i32, i32),
    pub deck: Deck,
    pub looks: Vec<(f64, Vec<Object>)>,
    /// place, plane and heading
    pub poses: Vec<(f64, [f64; 2], i32, f64)>,
}

#[derive(Default)]
pub struct Deck {
    pub tiles: Vec<(i32, i32, i32, Box<[i32]>)>,
    /// each plane's corners, as columns from the west
    pub heights: [HashMap<(i32, i32), i32>; 4],
}

impl super::ground::Tiles for Deck {
    fn tile(&mut self, plane: i32, x: i32, y: i32, entry: Option<Box<[i32]>>) {
        self.tiles.extend(entry.map(|e| (plane, x, y, e)));
    }

    fn corner(&mut self, plane: i32, x: i32, y: i32, height: i32) {
        self.heights[plane as usize].insert((x, y), -height);
    }

    fn bridge(&mut self, _: i32, _: i32, _: bool) {}
}

/// Where a boat is, to put what's on it in the world.
#[derive(Clone, Copy)]
pub struct Afloat {
    pub x: f64,
    pub y: f64,
    pub plane: i32,
    pub heading: f64,
}

impl Boat {
    pub fn at(&self, t: f64) -> Option<Afloat> {
        let first = self.poses.first().filter(|_| t >= self.start && t < self.end)?;
        let place = |p: &(f64, [f64; 2], i32, f64)| Afloat { x: p.1[0], y: p.1[1], plane: p.2, heading: p.3 };
        let Some(i) = last_by(&self.poses, t, |p| p.0) else {
            return (first.0 - t <= MAX_GAP).then(|| place(first));
        };
        let a = &self.poses[i];
        let mut at = place(a);
        if let Some(b) = self.poses.get(i + 1).filter(|b| b.2 == a.2 && b.0 - a.0 <= MAX_GAP && b.0 > a.0) {
            let f = (t - a.0) / (b.0 - a.0);
            at.x += (b.1[0] - at.x) * f;
            at.y += (b.1[1] - at.y) * f;
            let turn = (b.3 - a.3 + PI).rem_euclid(TAU) - PI;
            at.heading += turn * f;
        }
        Some(at)
    }

    /// A point on the deck, in the world.
    pub fn place(&self, at: Afloat, x: f64, y: f64) -> (f64, f64) {
        let (x, y) = (x - f64::from(self.size.0) / 2., y - f64::from(self.size.1) / 2.);
        let (sin, cos) = at.heading.sin_cos();
        (at.x + cos * x - sin * y, at.y + sin * x + cos * y)
    }

    /// A height on the deck, from the boat's keel.
    pub fn height(&self, x: f64, y: f64, plane: i32) -> f32 {
        let corners = &self.deck.heights[plane as usize];
        let (x, y) = (x.clamp(0., f64::from(self.size.0)), y.clamp(0., f64::from(self.size.1)));
        let (ix, iy) = ((x as i32).min(self.size.0 - 1), (y as i32).min(self.size.1 - 1));
        let h = |dx, dy| corners.get(&(ix + dx, iy + dy)).copied().unwrap_or(0) as f32;
        let (fx, fy) = ((x - f64::from(ix)) as f32, (y - f64::from(iy)) as f32);
        super::ground::blend(fx, fy, &[h(0, 0), h(1, 0), h(1, 1), h(0, 1)])
    }

    /// How high the deck is under a point of the world, from the keel, if the point is on it.
    pub fn deck_height(&self, at: Afloat, t: f64, x: f64, y: f64) -> Option<f32> {
        let deck = self.deck.tiles.iter().map(|t| t.0).filter(|p| *p > 0).min()?;
        let things = &self.looks[last_by(&self.looks, t, |l| l.0)?].1;
        let (dx, dy) = (x - at.x, y - at.y);
        let (sin, cos) = at.heading.sin_cos();
        let x = f64::from(self.size.0) / 2. + cos * dx + sin * dy;
        let y = f64::from(self.size.1) / 2. - sin * dx + cos * dy;
        let within = |v: f64, axis: fn(&Object) -> i32| {
            let (low, high) = (things.iter().map(axis).min(), things.iter().map(axis).max());
            low.zip(high).is_some_and(|(low, high)| v >= f64::from(low) && v < f64::from(high + 1))
        };
        (within(x, |o| o.x) && within(y, |o| o.y)).then(|| self.height(x, y, deck))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample(t: f64, x: f64) -> Sample {
        Sample {
            t,
            x,
            y: 0.,
            plane: 0,
            orientation: 0,
            animation: -1,
            frame: -1,
            pose: -1,
            npc: -1,
            slot: -1,
            graphic: None,
            height: 200,
            health: None,
            frame_start: t,
            pose_start: t,
            fine: false,
        }
    }

    fn walker() -> Actor {
        Actor { ticks: vec![sample(0., 1.), sample(0.6, 2.), sample(1.2, 20.)], npc: -1, ..Actor::default() }
    }

    #[test]
    fn people_move_smoothly_but_not_when_they_jump_or_leave() {
        let mut a = walker();
        let x = |a: &Actor, t| a.sample(t).map(|s| s.x);
        assert_eq!((x(&a, -0.1), x(&a, 0.3), x(&a, 0.9), x(&a, 1.3)), (None, Some(1.5), Some(2.), Some(20.)));
        assert_eq!((x(&a, 3.2), x(&a, 3.3)), (Some(20.), None), "gone when not seen for two seconds");
        a.present = vec![(0.5, false)];
        assert_eq!((x(&a, 0.3), x(&a, 0.55)), (Some(1.), None), "stays put until they leave");
        a.present.push((0.6, true));
        assert_eq!(x(&a, 0.6), Some(2.));
    }

    #[test]
    fn the_camera_stays_where_the_player_was_last() {
        let mut scene = Scene::new(0., "");
        scene.names.insert("player".into(), 0);
        scene.actors.push(walker());
        let x = |s: &Scene, t| s.centre(t).map(|s| s.x);
        assert_eq!((x(&scene, -1.), x(&scene, 0.3), x(&scene, 60.)), (Some(1.), Some(1.5), Some(20.)));
        // where they were drawn, a little behind their tile
        scene.actors[0].moves = vec![sample(0., 1.), sample(1.2, 19.5)];
        assert_eq!((x(&scene, 3.), x(&scene, 60.)), (Some(19.5), Some(19.5)));
        scene.actors[0].present = vec![(2., false)];
        assert_eq!(x(&scene, 2.5), Some(19.5));
    }

    #[test]
    fn steps_stop_at_each_cycle_as_it_was_recorded() {
        let near = |a: &[f64], b: &[f64]| assert!(a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9), "{a:?}");
        let mut scene = Scene::new(0., "");
        scene.names.insert("player".into(), 0);
        // it's shown as it is at 0.004 until then
        let moves = [0.004, 0.0262, 0.0403, 0.0415, 0.0722, 0.1522];
        let moves = moves.iter().enumerate().map(|(i, t)| sample(*t, i as f64)).collect();
        scene.actors.push(Actor { ticks: vec![sample(0.004, 1.)], moves, npc: -1, ..Actor::default() });
        // in the same cycles, or where nobody moved
        let seen = |t| Seen { t, at: [0.; 3], yaw: 0., pitch: 0., zoom: 1. };
        scene.cameras = [0.0261, 0.0717, 0.1522, 0.1712].map(seen).into();
        let mut r = Recording { duration: 0.2, scenes: vec![scene], ..Recording::default() };
        let all = r.stops();
        near(&all, &[0., 0.0262, 0.0403, 0.0415, 0.0722, 0.0922, 0.1122, 0.1322, 0.1522, 0.1712, 0.2]);
        let x = |t| r.scenes[0].actors[0].sample(t).unwrap().x;
        assert_eq!([x(all[1]), x(all[2]), x(all[3]), x(all[8])], [1., 2., 3., 5.], "exactly as recorded");
        // the last cycle right at the end
        r.duration = 0.1717;
        near(&r.stops()[9..], &[0.1717]);
        // no two are so close that a step skips one
        r.scenes[0].cameras = [0.03, 0.0306, 0.0312, 0.0322].map(seen).into();
        r.scenes[0].actors[0].moves = vec![];
        r.duration = 0.05;
        near(&r.stops(), &[0., 0.0312, 0.0322, 0.05]);
        // an older recording, with neither
        (r.scenes[0].actors[0].moves, r.scenes[0].cameras) = (vec![], vec![]);
        r.duration = 0.069;
        near(&r.stops(), &[0., 0.02, 0.04, 0.069]);
        near(&Recording::default().stops(), &[0.]);
    }

    #[test]
    fn ticks_are_when_everyones_places_were_recorded() {
        let mut scene = Scene::new(0., "");
        scene.names.insert("player".into(), 0);
        let actor = |ticks: &[f64]| Actor { ticks: ticks.iter().map(|t| sample(*t, 1.)).collect(), npc: -1, ..Actor::default() };
        // the others' come just after the player's, and one tick came late
        scene.actors = vec![actor(&[0.1, 0.7, 1.9, 2.3]), actor(&[0.101, 0.702, 1.901]), actor(&[5.3])];
        let r = Recording { duration: 5.32, scenes: vec![scene], ..Recording::default() };
        let (got, right) = (r.ticks(), [0., 0.101, 0.702, 1.901, 2.3, 2.9, 3.5, 4.1, 4.7, 5.32]);
        assert!(got.len() == right.len() && got.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-9), "{got:?}");
        assert_eq!(Recording::default().ticks(), [0.]);
    }

    #[test]
    fn turning_goes_the_short_way() {
        let mut a = walker();
        a.ticks[0].orientation = 2000;
        a.ticks[1].orientation = 48;
        assert_eq!(a.sample(0.3).unwrap().orientation, 0);
    }

    #[test]
    fn the_sky_ignores_black_while_loading() {
        let r = Recording { sky: vec![(0., 0), (0.3, 5), (2., 0), (2.1, 6), (4., 0), (9., 7)], ..Recording::default() };
        assert_eq!([0.1, 1., 2.05, 3., 5.].map(|t| r.sky_at(t)), [5, 5, 5, 6, 0]);
        assert_eq!(Recording::default().sky_at(1.), SKY);
        // the first can come later, black or not
        let r = Recording { sky: vec![(0.12, 0), (0.18, 5)], ..Recording::default() };
        assert_eq!([0., 0.13, 1.].map(|t| r.sky_at(t)), [5; 3]);
        let r = Recording { sky: vec![(0.05, 5)], ..Recording::default() };
        assert_eq!(r.sky_at(0.), 5);
        let r = Recording { sky: vec![(0.1, 0), (3., 5)], ..Recording::default() };
        assert_eq!([0., 1.].map(|t| r.sky_at(t)), [0; 2]);
    }

    fn end(x: f64) -> End {
        End { actor: None, x, y: 0.5, plane: 0 }
    }

    fn shot(to: End, slope: f64) -> Effect {
        let flight = Some(Flight { to, height: 110., slope, lead: 128. });
        Effect { id: 1, start: 0., end: 1.5, frame: 0, ran: 0., from: end(0.5), height: 430., flight }
    }

    /// Where a shot is each 1/100 s, over some ground.
    fn path(shot: &Effect, scene: &Scene, ground: impl Fn(f64, f64) -> f64) -> Vec<Place> {
        (0..150).map(|i| shot.at(scene, 0, f64::from(i) / 100., |_| 1, &ground).unwrap()).collect()
    }

    /// The most that one step differs from the one before it, along each axis.
    fn jump(path: &[Place]) -> f64 {
        let steps: Vec<[f64; 3]> =
            path.windows(2).map(|w| [(w[1].x - w[0].x) * 128., (w[1].y - w[0].y) * 128., w[1].height - w[0].height]).collect();
        let change = |w: &[[f64; 3]]| (0..3).map(|i| (w[1][i] - w[0][i]).abs()).fold(0., f64::max);
        steps.windows(2).map(change).fold(0., f64::max)
    }

    #[test]
    fn a_shot_flies_from_one_height_to_another() {
        let flight = Some(Flight { to: end(4.5), height: 20., slope: 0., lead: 128. });
        let shot = Effect { id: 1, start: 1., end: 2., frame: 0, ran: 0., from: end(0.5), height: 100., flight };
        let scene = Scene::new(0., "");
        let at = |t| shot.at(&scene, 0, t, |_| 1, |_, _| 0.);
        assert_eq!((at(0.9), at(2.)), (None, None));
        let p = at(1.).unwrap();
        assert_eq!((p.x, p.y, p.height, p.yaw), (1.5, 0.5, 100., 1536), "a tile from its start, facing east");
        // the game has it arrive a cycle after it's last shown
        let (p, all) = (at(1.999_999).unwrap(), 50. / 51.);
        assert!((p.x - (1.5 + 3. * all)).abs() < 1e-3 && (p.height - (100. - 80. * all * all)).abs() < 1e-2, "{p:?}");
        assert!(shot.at(&scene, 1, 1.5, |_| 1, |_, _| 0.).is_none());
    }

    #[test]
    fn a_shot_doesnt_follow_the_ground_under_it() {
        let scene = Scene::new(0., "");
        let shot = shot(end(8.5), 20.);
        let flat = path(&shot, &scene, |_, _| 0.);
        assert!(jump(&flat) < 1.);
        // a pit, and a ridge
        for between in [-500., 700.] {
            assert_eq!(path(&shot, &scene, |x, _| if (3. ..5.).contains(&x) { between } else { 0. }), flat);
        }
        // from a pool onto a rock, and back down
        for (low, high) in [(88., 248.), (248., 88.)] {
            let up = path(&shot, &scene, |x, _| if x < 3. { low } else { high });
            assert!(jump(&up) < 1. && (up[0].height - low - 430.).abs() < 0.01, "{:?}", up[0]);
            assert!((up[149].height - high - 110.).abs() < 30., "{:?}", up[149]);
        }
    }

    #[test]
    fn only_so_many_shots_fly_at_once() {
        let mut scene = Scene::new(0., "");
        let over = |start: f64| Effect { start, end: start + 1., ..shot(end(8.5), 20.) };
        // those that aren't in the air don't count
        scene.effects.extend((0..2 * MOST_FLYING).map(|_| over(0.)));
        scene.effects.extend((0..2 * MOST_FLYING).map(|_| over(5.)));
        scene.effects.push(Effect { flight: None, ..over(5.) });
        scene.effects.push(over(7.));
        assert_eq!([0.5, 5.5, 7.5, 9.].map(|t| scene.effects_at(t).count()), [MOST_FLYING, MOST_FLYING + 1, 1, 0]);
    }

    #[test]
    fn a_shot_bends_after_who_its_for() {
        let mut scene = Scene::new(0., "");
        // stands for a while, then runs north up a slope
        let samples = (0..=50).map(|i| Sample { y: (f64::from(i) - 25.).max(0.) * 0.08, ..sample(f64::from(i) * 0.03, 6.) }).collect();
        scene.names.insert("x".into(), 0);
        scene.actors.push(Actor { ticks: samples, npc: -1, ..Actor::default() });
        let shot = shot(End { actor: Some("x".into()), ..end(6.) }, 20.);
        let all = path(&shot, &scene, |_, y| y * 60.);
        assert!(jump(&all) < 2., "{}", jump(&all));
        let (first, last) = (&all[0], &all[149]);
        assert!(last.y > 1.65 && (last.x - 6.).abs() < 0.2 && (last.height - 230.).abs() < 25., "{last:?}");
        // until the target moves it goes straight at it, and then it turns
        assert!((all[70].yaw - first.yaw).abs() <= 1 && (last.yaw - first.yaw).abs() > 100, "{first:?} {last:?}");
    }

    #[test]
    fn a_shot_starts_and_ends_on_bridges() {
        let mut scene = Scene::new(0., "");
        let row = |plane: i32, up: i32, bridges: serde_json::Value| {
            // each is how much it changes from the one before
            let heights = vec![[vec![-up], vec![0; 9]].concat(); 10];
            serde_json::json!({"plane": plane, "x": 0, "tiles": vec![vec![0; 9]; 9], "heights": heights, "bridges": bridges})
        };
        super::super::ground::read(&row(0, 100, serde_json::json!([])), &mut scene.terrain, (0, 0), (9, 9)).unwrap();
        super::super::ground::read(&row(1, 200, serde_json::json!([6, 0])), &mut scene.terrain, (0, 0), (9, 9)).unwrap();
        let shot = shot(end(6.5), 0.);
        let all = path(&shot, &scene, |x, y| f64::from(scene.terrain.height(x, y, 0).unwrap()));
        assert!((all[0].height - 530.).abs() < 0.01 && (all[149].height - 310.).abs() < 15., "{:?}", all[149]);
    }
}
