//! Makes a `Recording` of a file's rows. Rows that aren't drawn, or that a newer version of the plugin
//! writes, are skipped.

use super::bytes::{Bad, Res, check};
use super::ground;
use super::json::{Json, array, at, flag, float, int, number, text, unsigned};
use super::old::Cell;
use super::recording::*;
use super::rows::{self, Move};
use super::signs;
use std::collections::{HashMap, HashSet};
use std::io::Read;

const MAX_SCENES: usize = 128;
const MAX_TIME: f64 = 10_800.;
const MAX_ACTORS: usize = 16_384;
const MAX_POSITIONS: usize = 1_000_000;
const MAX_OBJECTS: usize = 2_000_000;
const MAX_SCENE_OBJECTS: usize = 100_000;
const MAX_LOOKS: usize = 40_000;
const MAX_GROUND: usize = 40_000_000;
const MAX_DROPS: usize = 50_000;
/// how many can be on the ground at once
const MAX_OPEN_DROPS: usize = 256;
const MAX_SHOTS: usize = 20_000;
const MAX_SPOTS: usize = 10_000;
const MAX_CELLS: usize = 100_000;
const MAX_SOUNDS: usize = 100_000;
const MAX_CAMERAS: usize = 1_000_000;
/// how many hits, lines said and changes of icons there can be
const MAX_SIGNS: usize = 200_000;
const MAX_BOATS: usize = 64;

/// Reads a whole recording. `go_on` is asked now and then, and stops it by saying no.
pub fn recording(file: impl Read, mut go_on: impl FnMut() -> bool) -> Res<Recording> {
    let mut rows = rows::open(file)?;
    let first = rows.next()?.ok_or(Bad("an empty recording"))?.json;
    let field = |k| text(&first, k, "");
    let known = field("type") == "mccr.header" && field("game") == "osrs" && field("format") == "mccr/0.1";
    check(known, "not a recording of the game")?;
    let mut scene = Scene::new(0., first.get("spatial").map_or("", |s| text(s, "dimension", "")));
    scene.terrain.instance |= first.get("osrs").is_some_and(|o| flag(o, "instance"));
    let revision = first.get("osrs").map_or(Ok(0), |o| int(o, "cache_revision", 0))?;
    let mut r = Reader { out: Recording { scenes: vec![scene], revision, ..Recording::default() }, ..Reader::default() };
    for n in 0usize.. {
        if n.is_multiple_of(64) {
            check(go_on(), "stopped")?;
        }
        let Some(row) = rows.next()? else { break };
        r.row(&row.json, &row.moves)?;
    }
    check(r.positions > 0, "no one is in the recording")?;
    Ok(r.finish())
}

#[derive(Default)]
struct Reader {
    out: Recording,
    /// how much of each limited thing there's been
    actors: usize,
    positions: usize,
    objects: usize,
    looks: usize,
    ground: usize,
    cells: usize,
    drops: usize,
    shots: usize,
    spots: usize,
    signs: usize,
    cameras: usize,
    /// for the scene now: pieces of scenery by what tells them apart, drops that are still there, effects
    /// that haven't ended by their numbers, boats by name, and who was in the last batch
    placed: HashMap<[i32; 7], usize>,
    scene_objects: usize,
    open_drops: Vec<usize>,
    open_spots: HashMap<i32, usize>,
    boats: HashMap<String, usize>,
    crowd: HashSet<usize>,
    /// each actor's last place, to tell whether an animation goes on
    last: HashMap<usize, Sample>,
}

fn plane(p: i32) -> Res<i32> {
    check((0..=3).contains(&p), "a plane").map(|()| p)
}

impl Reader {
    fn scene(&mut self) -> &mut Scene {
        self.out.scenes.last_mut().expect("there's always a scene")
    }

    fn row(&mut self, row: &Json, moves: &[Move]) -> Res<()> {
        let t = float(row, "elapsed_s", self.out.duration)?;
        check(t >= self.out.duration && t <= MAX_TIME, "a row's time")?;
        self.out.duration = t;
        let who = text(row, "user_id", "player");
        let empty = Json::Null;
        let p = row.get("payload").unwrap_or(&empty);
        match text(row, "type", "") {
            "mccr.scene" => {
                check(self.out.scenes.len() < MAX_SCENES, "too many places")?;
                self.out.scenes.push(Scene::new(t, text(p, "dimension", "")));
                self.placed.clear();
                self.scene_objects = 0;
                self.open_drops.clear();
                self.open_spots.clear();
                self.boats.clear();
                self.crowd.clear();
                self.last.clear();
            }
            "osrs.motion" => self.motion(t, p, moves)?,
            "osrs.environment" => {
                if let Some(c) = unsigned(p.get("sky_color"), 0xff_ffff) {
                    self.out.sky.push((t, c));
                }
            }
            "osrs.region" => {
                let base = (int(p, "base_x", 0)?, int(p, "base_y", 0)?);
                let terrain = &mut self.scene().terrain;
                (terrain.instance, terrain.base) = (flag(p, "instance"), base);
            }
            "osrs.ground" => {
                self.ground += array(p, "tiles").len() * ground::SCENE;
                if self.ground <= MAX_GROUND {
                    let base = (int(p, "base_x", 0)?, int(p, "base_y", 0)?);
                    ground::read(p, &mut self.scene().terrain, base, (ground::SCENE, ground::SCENE))?;
                }
            }
            "mccr.spatial_snapshot" => array(p, "cells").iter().try_for_each(|c| self.cell(c))?,
            "osrs.instance_heights" => self.instance_heights(p)?,
            "presence" => {
                let a = self.actor(who)?;
                self.scene().actors[a].npc = int(p, "npc_id", -1)?;
                self.npc(who, t, p)?;
            }
            "osrs.npc_variant" => self.npc(who, t, p)?,
            "mccr.actor_lifecycle" => {
                let a = self.actor(text(p, "actor_id", who))?;
                self.scene().actors[a].present.push((t, text(p, "state", "") != "left"));
            }
            "osrs.appearance" => {
                self.looks += 1;
                check(self.looks <= MAX_LOOKS, "too many looks")?;
                let look = Look {
                    equipment: list(p, "equipment_ids", 12)?,
                    colours: list(p, "colors", 5)?,
                    female: flag(p, "female"),
                    npc: int(p, "transformed_npc_id", -1)?,
                };
                self.out.looks.entry(who.into()).or_default().push((t, look));
            }
            "player.position" => self.position(who, t, p)?,
            "osrs.poses" => self.poses(t, p)?,
            "osrs.ground_items" => self.items(t, p)?,
            "osrs.projectile" => self.shot(t, p),
            "osrs.graphics" => self.graphics(t, p),
            "osrs.object" => {
                let scope = text(p, "scope", "baseline");
                array(p, "objects").iter().try_for_each(|o| self.object(t, scope, o))?;
            }
            "osrs.sound" => self.sound(t, p),
            "osrs.microphone" => self.out.voice.read(t, p),
            "osrs.audio" => {
                let n = |k| int(p, k, 0);
                self.out.volumes.push((t, [n("master")?, n("sounds")?, n("area_sounds")?]));
            }
            "osrs.hit" => self.hit(t, text(p, "target", who), p)?,
            "chat.message" => self.said(t, who, p)?,
            "osrs.head_icons" => array(p, "icons").iter().try_for_each(|i| self.icons(t, i))?,
            "osrs.boss_hp" => {
                let boss = Boss { npc: int(p, "npc_id", -1)?, hp: int(p, "hp", 0)?, max: int(p, "max", 0)? };
                self.out.bosses.push((t, Some(boss).filter(|b| flag(p, "shown") && b.max > 0)));
            }
            "osrs.camera" => self.camera(t, array(p, "camera"))?,
            "osrs.boat" => self.boat(t, p)?,
            kind => self.out.screen.read(kind, t, p),
        }
        Ok(())
    }

    fn actor(&mut self, name: &str) -> Res<usize> {
        if let Some(i) = self.scene().names.get(name) {
            return Ok(*i);
        }
        self.actors += 1;
        check(name.len() <= 256 && self.actors <= MAX_ACTORS, "too many actors")?;
        let scene = self.scene();
        scene.actors.push(Actor { name: name.into(), npc: -1, ..Actor::default() });
        scene.names.insert(name.into(), scene.actors.len() - 1);
        Ok(scene.actors.len() - 1)
    }

    fn npc(&mut self, who: &str, t: f64, p: &Json) -> Res<()> {
        if p.get("shown_npc_id").is_some_and(|v| !v.is_null()) {
            let (a, id) = (self.actor(who)?, int(p, "shown_npc_id", -1)?);
            self.scene().actors[a].npcs.push((t, id));
        }
        Ok(())
    }

    /// Whether someone was there without a break from `was` to `now`.
    fn goes_on(&mut self, actor: usize, was: &Sample, now: &Sample) -> bool {
        let state = self.scene().actors[actor].present.last();
        was.plane == now.plane && now.t - was.t < 2. && state.is_none_or(|s| was.t >= s.0)
    }

    fn add(&mut self, actor: usize, mut s: Sample, tick: bool) -> Res<()> {
        self.positions += 1;
        check(self.positions <= MAX_POSITIONS, "too many positions")?;
        check(s.x.abs() <= 100_000. && s.y.abs() <= 100_000., "a position")?;
        if let Some(was) = self.last.get(&actor).copied()
            && self.goes_on(actor, &was, &s)
        {
            if was.pose == s.pose {
                s.pose_start = was.pose_start;
            }
            if was.animation == s.animation && was.frame == s.frame {
                s.frame_start = was.frame_start;
            }
        }
        self.last.insert(actor, s);
        let a = &mut self.scene().actors[actor];
        if tick {
            a.ticks.push(s);
        } else {
            a.moves.push(s);
        }
        Ok(())
    }

    fn motion(&mut self, t: f64, p: &Json, moves: &[Move]) -> Res<()> {
        for m in moves {
            let a = self.actor(&m.actor)?;
            self.add(a, sample(t, [m.x, m.y], plane(m.plane)?, [m.orientation, m.animation, m.frame, m.pose, -1]), false)?;
        }
        for s in array(p, "samples") {
            let s = s.as_array().filter(|s| s.len() >= 8).ok_or(Bad("a short position"))?;
            let a = self.actor(s[0].as_str().ok_or(Bad("an actor's name"))?)?;
            let n = |i| at(s, i).map(|v| v as i32);
            self.add(a, sample(t, [at(s, 1)?, at(s, 2)?], plane(n(3)?)?, [n(4)?, n(5)?, n(6)?, n(7)?, -1]), false)?;
        }
        for b in array(p, "boats").iter().filter_map(Json::as_array).filter(|b| b.len() >= 6) {
            let Some(i) = b[0].as_str().and_then(|id| self.boats.get(id).copied()) else { continue };
            let (x, y, dx, dy) = (at(b, 1)?, at(b, 2)?, at(b, 4)?, at(b, 5)?);
            let p = plane(at(b, 3)? as i32)?;
            if x.abs() <= 100_000. && y.abs() <= 100_000. && dx.hypot(dy) >= 0.5 {
                self.positions += 1;
                check(self.positions <= MAX_POSITIONS, "too many positions")?;
                self.scene().boats[i].poses.push((t, [x, y], p, dy.atan2(dx)));
            }
        }
        Ok(())
    }

    fn position(&mut self, who: &str, t: f64, p: &Json) -> Res<()> {
        let Some(o) = p.get("osrs").filter(|o| o.get("world_x").is_some() && o.get("world_y").is_some()) else { return Ok(()) };
        let a = self.actor(who)?;
        let npc = self.scene().actors[a].npc;
        let at = [float(o, "world_x", 0.)? + 0.5, float(o, "world_y", 0.)? + 0.5];
        let n = |k: &str| int(o, k, -1);
        let state = [int(o, "orientation", 0)?, n("animation")?, n("animation_frame")?, n("pose_animation")?, int(o, "npc_id", npc)?];
        let mut s = sample(t, at, plane(int(p, "plane", 0)?)?, state);
        (s.height, s.health) = tall(int(o, "logical_height", 200)?, n("health_ratio")?, n("health_scale")?);
        self.graphic(a, &mut s, n("graphic")?, int(o, "graphic_height", 0)?);
        self.add(a, s, true)
    }

    fn poses(&mut self, t: f64, p: &Json) -> Res<()> {
        let mut here = HashSet::new();
        for e in array(p, "poses") {
            let e = e.as_array().filter(|e| e.len() >= 11).ok_or(Bad("a short pose"))?;
            let name = e[0].as_str().ok_or(Bad("an actor's name"))?;
            let a = self.actor(name)?;
            if name != "player" && here.insert(a) && !self.crowd.contains(&a) {
                self.scene().actors[a].present.push((t, true));
            }
            let n = |i| at(e, i).map(|v| v as i32);
            let or = |i: usize, or| if e.get(i).is_none_or(Json::is_null) { Ok(or) } else { n(i) };
            let mut s = sample(t, [at(e, 1)? + 0.5, at(e, 2)? + 0.5], plane(n(3)?)?, [n(5)?, n(6)?, n(8)?, n(7)?, n(10)?]);
            s.slot = or(12, -1)?;
            (s.height, s.health) = tall(or(13, 200)?, or(14, -1)?, or(15, -1)?);
            self.graphic(a, &mut s, or(9, -1)?, or(11, 0)?);
            self.add(a, s, true)?;
        }
        for gone in std::mem::replace(&mut self.crowd, here.clone()).difference(&here) {
            self.scene().actors[*gone].present.push((t, false));
        }
        Ok(())
    }

    /// Gives someone an effect, which goes on if they already had it.
    fn graphic(&mut self, actor: usize, s: &mut Sample, id: i32, height: i32) {
        if !(0..=0xffff).contains(&id) {
            return;
        }
        let was = self.scene().actors[actor].ticks.last().copied();
        let had = was.filter(|w| self.goes_on(actor, w, s)).and_then(|w| w.graphic).filter(|g| g.id == id);
        s.graphic = Some(Graphic { id, height, start: had.map_or(s.t, |g| g.start) });
    }

    /// A tile of older recordings, in another game's way: east, up (8 to a plane), south, and its kind.
    fn cell(&mut self, c: &Json) -> Res<()> {
        let c = c.as_array().filter(|c| c.len() >= 4).ok_or(Bad("a short ground tile"))?;
        let kind = c[3].as_str().unwrap_or_default();
        let (over, id) = match (kind.strip_prefix("osrs:underlay:"), kind.strip_prefix("osrs:overlay:")) {
            (Some(id), _) => (false, id),
            (_, Some(id)) => (true, id),
            _ => return Ok(()),
        };
        self.cells += 1;
        check(self.cells <= MAX_CELLS, "too much ground")?;
        let id = id.parse::<i32>().ok().filter(|i| (0..=0xffff).contains(i)).ok_or(Bad("a kind of ground"))?;
        let (x, up, y) = (at(c, 0)? as i32, at(c, 1)? as i32, -(at(c, 2)? as i32));
        let plane = plane(up.div_euclid(8))?;
        // numbered from 1
        if id > 0 && x.abs() <= 100_000 && y.abs() <= 100_000 {
            self.scene().cells.insert((plane, x, y), Cell { over, id: id - 1, height: -up.rem_euclid(8) * 128 });
        }
        Ok(())
    }

    fn instance_heights(&mut self, p: &Json) -> Res<()> {
        let base = (int(p, "base_x", 0)?, int(p, "base_y", 0)?);
        let side = ground::SCENE + 1;
        let columns = array(p, "heights");
        check(base == self.scene().terrain.base && columns.len() == side, "an instance's heights")?;
        let column = |c: &Json| {
            let c = c.as_array().filter(|c| c.len() == side).ok_or(Bad("an instance's heights"))?;
            c.iter().map(|h| number(h).and_then(|h| check(h.abs() <= 32_768., "a height").map(|()| h as i32))).collect()
        };
        let grid = columns.iter().map(column).collect::<Res<Vec<Vec<i32>>>>()?;
        let plane = plane(int(p, "plane", 0)?)?;
        self.scene().terrain.instance_heights[plane as usize] = grid;
        Ok(())
    }

    fn items(&mut self, t: f64, p: &Json) -> Res<()> {
        let scope = text(p, "scope", "");
        if scope == "scene" {
            // a list of everything on the ground follows, instead of what was there
            let (x, y, size) = (int(p, "base_x", -1)?, int(p, "base_y", -1)?, int(p, "size", 0)?);
            let mut open = std::mem::take(&mut self.open_drops);
            let drops = &mut self.scene().drops;
            open.retain(|i| {
                let d = &mut drops[*i];
                let inside = d.x >= x && d.x - x < size && d.y >= y && d.y - y < size;
                if inside {
                    d.end = t;
                }
                !inside
            });
            self.open_drops = open;
        } else if !["despawned", "baseline", "spawned"].contains(&scope) {
            return Ok(());
        }
        for e in array(p, "items").iter().filter_map(Json::as_array).filter(|e| e.len() == 5) {
            self.drops += 1;
            if self.drops > MAX_DROPS {
                break;
            }
            let n = |i: usize, max| unsigned(e.get(i), max);
            let all = (n(0, 0xffff), n(1, 0xffff), n(2, 3), n(3, 0xffff), n(4, i32::MAX));
            let (Some(x), Some(y), Some(plane), Some(id), Some(quantity)) = all else { continue };
            if scope == "despawned" {
                let mut open = std::mem::take(&mut self.open_drops);
                let drops = &mut self.scene().drops;
                let same = |d: &Drop| (d.x, d.y, d.plane, d.id, d.quantity) == (x, y, plane, id, quantity);
                if let Some(i) = open.iter().position(|i| same(&drops[*i])) {
                    drops[open.swap_remove(i)].end = t;
                }
                self.open_drops = open;
            } else if quantity > 0 && self.open_drops.len() < MAX_OPEN_DROPS {
                let i = self.scene().drops.len();
                self.open_drops.push(i);
                self.scene().drops.push(Drop { start: t, end: f64::INFINITY, x, y, plane, id, quantity });
            }
        }
        Ok(())
    }

    fn shot(&mut self, t: f64, p: &Json) {
        let n = |k: &str| p.get(k).and_then(Json::as_f64);
        let end = |who: &str, place: &str| {
            let actor = p.get(who).and_then(Json::as_str).filter(|a| !a.is_empty() && a.len() <= 256).map(String::from);
            let at = array(p, place);
            let whole = |i: usize, max| unsigned(at.get(i), max);
            match (whole(0, 0xffff), whole(1, 0xffff), whole(2, 3)) {
                (Some(x), Some(y), Some(plane)) if at.len() == 3 => {
                    Some(End { actor, x: f64::from(x) + 0.5, y: f64::from(y) + 0.5, plane })
                }
                _ => actor.map(|a| End { actor: Some(a), x: 0., y: 0., plane: -1 }),
            }
        };
        let (Some(id), Some(from), Some(to)) = (unsigned(p.get("graphic"), 0xffff), end("source", "from"), end("target", "to")) else {
            return;
        };
        let (Some(a), Some(b)) = (n("start_in"), n("end_in")) else { return };
        let or = |k| n(k).unwrap_or(0.);
        let (h0, h1, slope, lead) = (or("start_height"), or("end_height"), or("slope"), or("start_pos"));
        let fair = b > a && b - a < 30. && a.abs() < 30. && h0.abs() <= 65_535. && h1.abs() <= 65_535.;
        if fair && slope.abs() <= 255. && (0. ..=65_535.).contains(&lead) && self.shots < MAX_SHOTS {
            self.shots += 1;
            let flight = Some(Flight { to, height: h1, slope, lead });
            self.scene().effects.push(Effect { id, start: t + a, end: t + b, frame: 0, ran: 0., from, height: h0, flight });
        }
    }

    fn sound(&mut self, t: f64, p: &Json) {
        let n = |v: Option<&Json>, max| unsigned(v, max);
        let Some(id) = n(p.get("sound"), 0xffff).filter(|_| self.out.sounds.len() < MAX_SOUNDS) else { return };
        // counted in 50ths of a second
        let t = t + f64::from(n(p.get("delay"), 0xffff).unwrap_or(0)) / 50.;
        let mut from = None;
        if p.get("at").is_some() || p.get("range").is_some() {
            let at = array(p, "at");
            let place = (n(at.first(), 0xffff), n(at.get(1), 0xffff), n(at.get(2), 3), n(p.get("range"), 255));
            let (Some(x), Some(y), Some(plane), Some(range)) = place else { return };
            from = Some(From { x, y, plane, range });
        }
        self.out.sounds.push(Heard { t, id, from });
    }

    /// East, north, up, yaw, pitch, how large a tile a tile away is in pixels, and the view's size.
    fn camera(&mut self, t: f64, c: &[Json]) -> Res<()> {
        self.cameras += 1;
        if self.cameras <= MAX_CAMERAS && c.len() >= 8 {
            let v = (0..8).map(|i| at(c, i)).collect::<Res<Vec<f64>>>()?;
            self.out.screen.seen(v[6], v[7]);
            let there = v[0].abs() <= 100_000. && v[1].abs() <= 100_000. && v[2].abs() <= 100_000.;
            let zoom = v[5] / v[7];
            if there && (0.05..=100.).contains(&zoom) {
                self.scene().cameras.push(Seen { t, at: [v[0], v[1], v[2]], yaw: v[3], pitch: v[4], zoom });
            }
        }
        Ok(())
    }

    /// Counts something shown over someone. False once there's been too much.
    fn sign(&mut self) -> bool {
        self.signs += 1;
        self.signs <= MAX_SIGNS
    }

    fn hit(&mut self, t: f64, who: &str, p: &Json) -> Res<()> {
        if !self.sign() {
            return Ok(());
        }
        let n = |k, or| int(p, k, or);
        let hit = Hit {
            start: t,
            end: t + float(p, "hitsplat_remaining", 1.4)?.clamp(0., 5.),
            amount: n("amount", 0)?,
            kind: n("hitsplat_type", -1)?,
            no_tint: n("hitsplat_tint_disabled", 0)?,
            no_max: n("hitsplat_maxhit_disabled", 0)?,
            place: 0,
        };
        let a = self.actor(who)?;
        self.scene().actors[a].hits.push(hit);
        Ok(())
    }

    fn said(&mut self, t: f64, who: &str, p: &Json) -> Res<()> {
        let text = plain(text(p, "text", ""));
        if !text.is_empty() && self.sign() {
            let end = t + float(p, "overhead_remaining", 3.)?.clamp(0., 10.);
            let a = self.actor(who)?;
            self.scene().actors[a].said.push(Said { start: t, end, text });
        }
        Ok(())
    }

    /// An actor, a prayer and a skull, and then sprites with which of their pictures.
    fn icons(&mut self, t: f64, i: &Json) -> Res<()> {
        let Some((Some(who), rest)) = i.as_array().and_then(|i| i.split_first()).map(|(w, r)| (w.as_str(), r)) else { return Ok(()) };
        let all = (0..rest.len().min(32)).map(|i| at(rest, i).map(|n| n as i32)).collect::<Res<Vec<i32>>>()?;
        if let [prayer, skull, others @ ..] = &all[..]
            && self.sign()
        {
            let others: Vec<_> = others.as_chunks::<2>().0.iter().map(|[a, b]| (*a, *b)).collect();
            let a = self.actor(who)?;
            self.scene().actors[a].icons.push((t, signs::icons(*skull, *prayer, &others)));
        }
        Ok(())
    }

    fn graphics(&mut self, t: f64, p: &Json) {
        let ran = array(p, "ran");
        for (i, e) in array(p, "spawn").iter().enumerate() {
            let Some(e) = e.as_array().filter(|e| e.len() == 7 && self.spots < MAX_SPOTS) else { continue };
            let whole = |i: usize, max| unsigned(e.get(i), max);
            let n = |i: usize| e[i].as_f64().filter(|n| n.is_finite());
            let numbers = (whole(0, i32::MAX), whole(1, 0xffff), whole(4, 3), whole(6, 0xffff), n(2), n(3), n(5));
            let (Some(key), Some(id), Some(plane), Some(frame), Some(x), Some(y), Some(height)) = numbers else { continue };
            let ran = ran.get(i).map_or(Some(0.), Json::as_f64).filter(|r| (0. ..=MAX_TIME).contains(r));
            let there = (0. ..=65_535.).contains(&x) && (0. ..=65_535.).contains(&y) && height.abs() <= 1e6;
            let (true, Some(ran)) = (there && key > 0 && !self.open_spots.contains_key(&key), ran) else { continue };
            self.spots += 1;
            let index = self.scene().effects.len();
            self.open_spots.insert(key, index);
            let from = End { actor: None, x, y, plane };
            self.scene().effects.push(Effect { id, start: t, end: f64::INFINITY, frame, ran, from, height, flight: None });
        }
        for key in array(p, "end") {
            if let Some(i) = unsigned(Some(key), i32::MAX).and_then(|k| self.open_spots.get(&k).copied()) {
                let e = &mut self.scene().effects[i];
                e.end = e.end.min(t);
            }
        }
    }

    fn object(&mut self, t: f64, scope: &str, o: &Json) -> Res<()> {
        self.objects += 1;
        self.scene_objects += 1;
        check(self.objects <= MAX_OBJECTS && self.scene_objects <= MAX_SCENE_OBJECTS, "too much scenery")?;
        let first = scope == "baseline";
        let start = self.scene().start;
        let mut new = object(o, if first { start } else { t }, scope != "despawned")?;
        let key = [new.x, new.y, new.plane, new.layer, int(o, "id", new.id)?, new.kind, new.orientation];
        let scene = self.out.scenes.last_mut().expect("there's always a scene");
        let i = *self.placed.entry(key).or_insert_with(|| {
            scene.objects.push(vec![]);
            scene.objects.len() - 1
        });
        let track = &mut scene.objects[i];
        if first && let Some(was) = track.last() {
            if was.present && was.id == new.id {
                return Ok(());
            }
            (new.t, new.animated) = (t, t);
        }
        track.push(new);
        Ok(())
    }

    fn boat(&mut self, t: f64, p: &Json) -> Res<()> {
        let id = text(p, "boat", "");
        check(!id.is_empty() && id.len() <= 64, "a boat's name")?;
        let t = if t < 0.05 { self.scene().start } else { t };
        let known = self.boats.get(id).copied();
        match text(p, "scope", "") {
            "gone" => {
                if let Some(i) = self.boats.remove(id) {
                    self.scene().boats[i].end = t;
                }
            }
            "scene" => {
                let size = (int(p, "size_x", 0)?, int(p, "size_y", 0)?);
                let fits = |n: i32| (1..=ground::SCENE as i32).contains(&n);
                check(fits(size.0) && fits(size.1), "a boat's size")?;
                let same = known.filter(|i| self.scene().boats[*i].size == size);
                let i = if let Some(i) = same {
                    i
                } else {
                    if let Some(i) = known {
                        self.scene().boats[i].end = t;
                    }
                    check(self.boats.len() < MAX_BOATS && self.scene().boats.len() < 1024, "too many boats")?;
                    let boat = Boat { start: t, end: f64::INFINITY, size, deck: Deck::default(), looks: vec![], poses: vec![] };
                    let scene = self.scene();
                    scene.boats.push(boat);
                    let i = scene.boats.len() - 1;
                    self.boats.insert(id.into(), i);
                    i
                };
                let things = array(p, "objects");
                self.objects += things.len();
                check(things.len() <= 1024 && self.objects <= MAX_OBJECTS, "too much on a boat")?;
                let mut things = things.iter().map(|o| object(o, t, true)).collect::<Res<Vec<Object>>>()?;
                things.retain(|o| o.id >= 0 && (0..size.0).contains(&o.x) && (0..size.1).contains(&o.y));
                let looks = &mut self.scene().boats[i].looks;
                // what's there already goes on with its animation
                if let Some((_, had)) = looks.last() {
                    for o in &mut things {
                        let same = had.iter().find(|h| Object { t: o.t, animated: o.animated, ..(*h).clone() } == *o);
                        o.animated = same.map_or(o.animated, |h| h.animated);
                    }
                }
                looks.push((t, things));
            }
            "ground" => {
                if let Some(i) = known {
                    self.ground += array(p, "tiles").len() * ground::SCENE;
                    check(self.ground <= MAX_GROUND, "too much ground")?;
                    let boat = &mut self.scene().boats[i];
                    ground::read(p, &mut boat.deck, (0, 0), (boat.size.0 as usize, boat.size.1 as usize))?;
                    check(boat.deck.tiles.len() <= 16_384, "too large a deck")?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(mut self) -> Recording {
        for scene in &mut self.out.scenes {
            scene.actors.iter_mut().for_each(Actor::place_hits);
            for o in scene.objects.iter().filter_map(|t| t.first()).filter(|o| o.plane == 3) {
                scene.terrain.has_under(o.x, o.y);
            }
            for track in &mut scene.objects {
                track.sort_by(|a, b| a.t.total_cmp(&b.t));
                for i in 1..track.len() {
                    if track[i - 1].present && track[i].present && track[i - 1].id == track[i].id {
                        track[i].animated = track[i - 1].animated;
                    }
                }
            }
        }
        self.out
    }
}

/// `state` is orientation, animation, frame, pose and creature.
fn sample(t: f64, [x, y]: [f64; 2], plane: i32, [orientation, animation, frame, pose, npc]: [i32; 5]) -> Sample {
    let (graphic, frame_start, pose_start) = (None, t, t);
    Sample {
        t,
        x,
        y,
        plane,
        orientation,
        animation,
        frame,
        pose,
        npc,
        slot: -1,
        graphic,
        frame_start,
        pose_start,
        fine: false,
        height: 200,
        health: None,
    }
}

/// How tall someone is, and their health bar if they have one.
fn tall(height: i32, left: i32, whole: i32) -> (i32, Option<(i32, i32)>) {
    (height.clamp(0, 10_000), (left >= 0 && whole > 0).then_some((left, whole)))
}

/// Text without the tags that colour it.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find('>').filter(|e| !rest[1..*e].contains('<')) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        out.push_str(match &rest[1..end] {
            "lt" => "<",
            "gt" => ">",
            "br" => " ",
            _ => "",
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out.replace('\u{a0}', " ").trim().chars().take(200).collect()
}

fn object(o: &Json, t: f64, present: bool) -> Res<Object> {
    let n = |k: &str, or| int(o, k, or);
    Ok(Object {
        t,
        animated: t,
        x: n("anchor_x", n("x", 0)?)?,
        y: n("anchor_y", n("y", 0)?)?,
        plane: plane(n("plane", 0)?)?,
        id: n("impostor_id", n("id", -1)?)?,
        kind: n("type", 10)?,
        orientation: n("orientation", 0)? & 3,
        layer: n("kind", 0)?,
        animation: Some(n("animation", -1)?).filter(|a| (0..=0xffff).contains(a)).unwrap_or(-1),
        present,
    })
}

fn list(p: &Json, key: &str, max: usize) -> Res<Vec<i32>> {
    let a = array(p, key);
    check(a.len() <= max, "a long list")?;
    (0..a.len()).map(|i| at(a, i).map(|n| n as i32)).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// A recording as JSON lines, with a header and a player standing at 3200, 3200 for `seconds`.
    pub fn file(seconds: usize, rows: &[Json]) -> Vec<u8> {
        let mut out = json!({"type": "mccr.header", "game": "osrs", "format": "mccr/0.1", "osrs": {}}).to_string();
        let mut rows: Vec<Json> = rows.to_vec();
        for i in 0..=seconds * 2 {
            let o = json!({"world_x": 3200, "world_y": 3200, "orientation": 0});
            rows.push(json!({"type": "player.position", "elapsed_s": i as f64 / 2., "payload": {"plane": 0, "osrs": o}}));
        }
        let t = |r: &Json| r["elapsed_s"].as_f64().unwrap_or(0.);
        rows.sort_by(|a, b| t(a).total_cmp(&t(b)));
        for r in rows {
            out.push('\n');
            out.push_str(&r.to_string());
        }
        out.into_bytes()
    }

    /// Something standing near them, which needs the game's files.
    pub fn object() -> Json {
        let o = json!({"x": 3202, "y": 3202, "plane": 0, "id": 10, "impostor_id": 10, "type": 10, "orientation": 0});
        row("osrs.object", 0.1, json!({"scope": "baseline", "objects": [o]}))
    }

    fn read(rows: &[Json]) -> Res<Recording> {
        recording(&file(2, rows)[..], || true)
    }

    fn row(kind: &str, t: f64, payload: Json) -> Json {
        json!({"type": kind, "elapsed_s": t, "payload": payload})
    }

    #[test]
    fn reads_where_the_player_is() {
        let r = read(&[]).unwrap();
        let c = r.scenes[0].centre(1.2).unwrap();
        assert_eq!((r.duration, c.x, c.y), (2., 3200.5, 3200.5));
    }

    #[test]
    fn people_not_in_a_batch_have_left() {
        let pose = |id: &str| json!([id, 1, 2, 0, 0, 512, -1, 808, -1, null, -1]);
        let r = read(&[
            row("osrs.poses", 0.1, json!({"poses": [pose("a"), pose("b")]})),
            row("osrs.poses", 0.7, json!({"poses": [pose("b")]})),
        ])
        .unwrap();
        let there = |id: &str, t| r.scenes[0].actor(id).unwrap().sample(t).is_some();
        assert_eq!((there("a", 0.5), there("a", 0.8), there("b", 0.8)), (true, false, true));
        assert_eq!(r.scenes[0].actor("b").unwrap().sample(0.8).unwrap().pose_start, 0.1, "goes on standing");
    }

    #[test]
    fn scenery_changes_and_goes() {
        let door = |id| json!({"objects": [{"x": 5, "y": 6, "plane": 0, "id": 10, "impostor_id": id, "type": 0, "orientation": 5}]});
        let scoped = |scope: &str, id| {
            let mut p = door(id);
            p["scope"] = json!(scope);
            p
        };
        let r = read(&[
            row("osrs.object", 0.5, scoped("baseline", 11)),
            row("osrs.object", 1., scoped("spawned", 12)),
            row("osrs.object", 1.5, scoped("despawned", 12)),
        ])
        .unwrap();
        let track = &r.scenes[0].objects[0];
        let seen: Vec<_> = track.iter().map(|o| (o.t, o.id, o.present, o.orientation)).collect();
        assert_eq!(seen, [(0., 11, true, 1), (1., 12, true, 1), (1.5, 12, false, 1)]);
    }

    #[test]
    fn items_stay_until_taken() {
        let item = |scope: &str| json!({"scope": scope, "items": [[5, 6, 0, 995, 10], [5, 6, 0, 995, 0], ["x", 6, 0, 995, 1]]});
        let r = read(&[row("osrs.ground_items", 0.5, item("spawned")), row("osrs.ground_items", 1.5, item("despawned"))]).unwrap();
        let d = &r.scenes[0].drops;
        assert_eq!((d.len(), d[0].start, d[0].end, d[0].id), (1, 0.5, 1.5, 995));
    }

    #[test]
    fn unknown_rows_are_skipped_and_bad_ones_fail() {
        assert!(read(&[row("osrs.something_new", 0.5, json!([1]))]).is_ok());
        assert!(read(&[row("osrs.poses", 0.5, json!({"poses": [["a", 1]]}))]).is_err());
        assert!(read(&[row("osrs.motion", 0.5, json!({"samples": [["a", 1, 1, 9, 0, 0, 0, 0]]}))]).is_err());
        assert!(recording(&b"not a recording"[..], || true).is_err());
        assert!(recording(&b""[..], || true).is_err());
        assert!(recording(&br#"{"type": "mccr.header", "game": "osrs", "format": "mccr/0.1"}"#[..], || true).is_err(), "no one in it");
        assert_eq!(recording(&file(2, &[])[..], || false).err(), Some(Bad("stopped")));
    }

    #[test]
    fn hits_take_places_and_words_replace_others() {
        let hit = |t, amount: i32| {
            row("osrs.hit", t, json!({"target": "player", "amount": amount, "hitsplat_type": 16, "hitsplat_remaining": 1.}))
        };
        let mut rows: Vec<Json> = (0..5).map(|i| hit(0.5 + f64::from(i) / 10., i)).collect();
        rows.push(hit(1.75, 9));
        rows.push(row("chat.message", 0.5, json!({"text": "<col=ff0000>one</col> <lt>3 <3", "overhead_remaining": 1.})));
        rows.push(row("chat.message", 1., json!({"text": "two", "overhead_remaining": 0.5})));
        rows.push(row("osrs.head_icons", 0.5, json!({"icons": [["player", 2, -1, 9, 1], [5], ["player"]]})));
        rows.push(row("osrs.boss_hp", 0.5, json!({"shown": true, "npc_id": 3, "hp": 5, "max": 10})));
        rows.push(row("osrs.boss_hp", 1., json!({"shown": false, "npc_id": 3, "hp": 5, "max": 10})));
        let r = read(&rows).unwrap();
        let a = r.scenes[0].actor("player").unwrap();
        let shown = |t| a.hits_at(t).iter().map(|h| (h.amount, h.place)).collect::<Vec<_>>();
        assert_eq!(shown(0.85), [(0, 0), (1, 1), (2, 2), (3, 3)]);
        assert_eq!(shown(0.95), [(1, 1), (2, 2), (3, 3), (4, 0)], "the fifth goes where the first was");
        assert_eq!(shown(1.8), [(4, 0), (9, 1)]);
        assert_eq!([0.6, 1.2, 1.5].map(|t| a.says_at(t)), [Some("one <3 <3"), Some("two"), None]);
        assert_eq!((a.icons_at(0.4), a.icons_at(0.6)), (&[][..], &[(440, 2), (9, 1)][..]));
        assert_eq!([0.6, 1.].map(|t| r.boss_at(t).map(|b| b.hp)), [Some(5), None]);
    }

    #[test]
    fn the_games_camera_stays_until_it_moves() {
        let camera = |t: f64, x: f64, yaw: f64| row("osrs.camera", t, json!({"camera": [x, 3200., 500, yaw, 160., 1026, 765, 513]}));
        let r = read(&[
            camera(0.1, 3200., 2040.),
            camera(1.1, 3201., 8.),
            camera(1.2, 3300., 8.),
            row("osrs.camera", 1.3, json!({"camera": [1]})),
        ]);
        let r = r.unwrap();
        let s = |t| r.scenes[0].seen(t).unwrap();
        assert_eq!(s(0.05).at[0], 3200., "the first comes a little late");
        assert_eq!((s(0.9).at[0], s(0.9).yaw, s(0.9).zoom), (3200., 2040., 2.));
        assert!((s(1.05).at[0] - 3200.5).abs() < 1e-6 && (s(1.05).yaw - 2048.).abs() < 1e-6, "turns the short way");
        assert_eq!((s(1.19).at[0], s(1.5).at[0]), (3201., 3300.), "jumps when it's far");
    }

    #[test]
    fn older_ground_is_kept_by_its_kind() {
        let cells =
            json!([[3200, 9, -3201, "osrs:underlay:5"], [3200, 0, -3202, "osrs:overlay:1"], [1, 0, -1, "osrs:ground"], [1, 0, -1, "air"]]);
        let r = read(&[row("mccr.spatial_snapshot", 0.1, json!({"cells": cells}))]).unwrap();
        let c = &r.scenes[0].cells;
        assert_eq!(c.len(), 2);
        assert_eq!(c[&(1, 3200, 3201)], Cell { over: false, id: 4, height: -128 });
        assert_eq!(c[&(0, 3200, 3202)], Cell { over: true, id: 0, height: 0 });
    }

    #[test]
    fn a_spell_on_the_ground_ends_when_told() {
        let r = read(&[
            row("osrs.graphics", 0.5, json!({"spawn": [[7, 100, 3200.5, 3201.5, 0, 50, 2]], "ran": [0.2]})),
            row("osrs.graphics", 1., json!({"end": [7, 8]})),
        ])
        .unwrap();
        let e = &r.scenes[0].effects[0];
        assert_eq!((e.id, e.start, e.end, e.frame, e.ran), (100, 0.5, 1., 2, 0.2));
    }
}
