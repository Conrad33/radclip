//! What a recording needs of the game's files, found by going through all of it once instead of drawing it,
//! so it can all be here before it plays. The world past what was recorded isn't part of it: that comes from
//! `Stage::look_ahead`.

use super::assets::{Assets, Key};
use super::cache::{CONFIG, CURVES, FRAMES, Got, SOUNDS, here};
use super::defs::{FLOOR, THICK};
use super::recording::{Actor, Hit, Look, Object, Recording, Sample, Scene, last_by};
use super::scene::{COMPASS, DOTS, LOADED, SCENES, holding, loaded};
use super::signs::{self, BOLD_FONT};
use super::{ground, maps};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

/// Something needed, which can lead to more.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Need {
    Group(u8, u32),
    /// a model, with its textures
    Thing(Key),
    /// how someone looks during an animation, which can put something in their hands
    Player(Look, i32),
    /// a piece of scenery, and an animation of its own or -1
    Object(Key, i32, i32),
    /// only the files of a piece of scenery: what it is, its kind, and an animation of its own or -1
    Files(i32, i32, i32),
    Moves(i32),
    Texture(i32),
    Sprite(i32),
    Font(i32),
    Item(i32, i32),
    Rules(i32),
    Map(usize, u32),
    /// its kind, the settings that change that, and whether it's 0
    Hit(i32, i32, i32, bool),
    /// out of how much it is
    Health(i32),
}

/// How getting it all goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Going {
    /// all of it is here that can be had
    Done,
    /// there's nothing to do until more arrives
    Waits,
    /// the time was up
    More,
}

pub struct Needs {
    rec: Arc<Recording>,
    /// it has the minimap
    map: bool,
    known: HashSet<Need>,
    /// those that aren't here yet, and which of them is next
    left: Vec<Need>,
    at: usize,
    /// how much had arrived when they were last gone through from the first
    began: u64,
}

impl Needs {
    /// `sounds` are the effects that are heard.
    pub fn new(rec: Arc<Recording>, sounds: impl Iterator<Item = i32>) -> Self {
        let mut n = Self { rec: rec.clone(), map: rec.screen.has_map(), known: HashSet::new(), left: vec![], at: 0, began: 0 };
        n.extend(sounds.filter_map(|id| Some(Need::Group(SOUNDS, u32::try_from(id).ok()?))));
        for (i, s) in rec.scenes.iter().enumerate() {
            n.scene(i, s);
        }
        n.screen();
        n
    }

    /// What the first picture needs of the recording's first moments. The files of all its scenery are only asked
    /// for, as a scene makes that itself, and how the interface's windows are placed isn't always needed.
    pub fn first(rec: Arc<Recording>) -> Self {
        let mut n = Self { rec: rec.clone(), map: rec.screen.has_map(), known: HashSet::new(), left: vec![], at: 0, began: 0 };
        if let Some(s) = rec.scenes.first() {
            let mut there: Vec<_> = s.objects.iter().filter_map(|all| all.first()).filter(|o| o.present).collect();
            // the last are looked at first: floors above the player's aren't always drawn
            there.sort_by_key(|o| std::cmp::Reverse(o.plane));
            n.passing(s);
            n.extend(there.into_iter().map(|o| Need::Files(o.id, o.kind, o.animation)));
        }
        n.screen();
        n.left.retain(|n| !matches!(n, Need::Rules(_)));
        n
    }

    fn extend(&mut self, all: impl IntoIterator<Item = Need>) {
        for n in all {
            if self.known.insert(n.clone()) {
                self.left.push(n);
            }
        }
    }

    fn scene(&mut self, index: usize, s: &Scene) {
        self.extend(s.terrain.textures().into_iter().map(Need::Texture));
        if !s.terrain.instance {
            let places = s.actor("player").into_iter().flat_map(|a| a.ticks.iter().chain(&a.moves));
            let bases: HashSet<[i32; 2]> = places.map(|p| loaded(&s.terrain, [p.x, p.y]).0).collect();
            // the corners of what was loaded, and what's between them
            let side = |v: i32| [v, v + LOADED / 2, v + LOADED - 1];
            let maps = bases.into_iter().flat_map(|[x, y]| side(x).into_iter().flat_map(move |x| side(y).map(|y| maps::number(x, y))));
            self.extend(maps.flatten().map(|n| Need::Map(index, n)));
        }
        self.extend(s.objects.iter().flatten().filter(|o| o.present).map(|o| scenery(o, None)));
        for b in &s.boats {
            self.extend(ground::textures(b.deck.tiles.iter().map(|t| &t.3[..])).into_iter().map(Need::Texture));
            self.extend(b.looks.iter().flat_map(|l| &l.1).map(|o| scenery(o, Some(THICK))));
        }
        self.passing(s);
    }

    fn passing(&mut self, s: &Scene) {
        self.extend(s.drops.iter().map(|d| Need::Thing(Key::Item(d.id, d.quantity))));
        self.extend(s.effects.iter().map(|e| Need::Thing(Key::Spot(e.id))));
        for a in &s.actors {
            self.actor(a);
        }
    }

    fn actor(&mut self, a: &Actor) {
        let rec = self.rec.clone();
        let looks = rec.looks.get(&a.name).map_or(&[][..], |l| l);
        let mut last = None;
        let mut add = |n: &mut Self, s: &Sample, t: f64| {
            let look = last_by(looks, t, |l| l.0);
            let shown = last_by(&a.npcs, t, |n| n.0).map_or(s.npc, |i| a.npcs[i].1);
            let is = (look, shown, s.animation, s.pose);
            if last.replace(is) == Some(is) {
                return;
            }
            let look = look.map(|i| &looks[i].1);
            let npc = look.map(|l| l.npc).filter(|n| *n >= 0).unwrap_or(if shown >= 0 { shown } else { a.npc });
            n.extend([s.animation, s.pose].into_iter().filter(|i| *i >= 0).map(Need::Moves));
            n.extend(if npc >= 0 { Some(Need::Thing(Key::Npc(npc))) } else { look.map(|l| Need::Player(l.clone(), s.animation)) });
        };
        for list in [&a.ticks, &a.moves] {
            for s in list {
                add(self, s, s.t);
            }
            // they can change between two of those
            for t in looks.iter().map(|l| l.0).chain(a.npcs.iter().map(|n| n.0)) {
                if let Some(s) = last_by(list, t, |s| s.t).map(|i| &list[i]).or(list.first()) {
                    add(self, s, t);
                }
            }
        }
        for s in &a.ticks {
            self.extend(s.graphic.map(|g| Need::Thing(Key::Spot(g.id))));
            self.extend(s.health.map(|h| Need::Health(h.1)));
        }
        self.extend(a.hits.iter().map(|h| Need::Hit(h.kind, h.no_tint, h.no_max, h.amount == 0)));
        self.extend((!a.said.is_empty()).then_some(Need::Font(BOLD_FONT)));
        self.extend(a.icons.iter().flat_map(|i| &i.1).map(|i| Need::Sprite(i.0)));
    }

    fn screen(&mut self) {
        let uses = self.rec.screen.uses();
        if uses.map {
            self.extend([Need::Sprite(DOTS), Need::Sprite(SCENES), Need::Group(CONFIG, FLOOR)]);
        }
        self.extend(uses.compass.then_some(Need::Sprite(COMPASS)));
        self.extend(uses.sprites.into_iter().map(Need::Sprite));
        self.extend(uses.fonts.into_iter().map(Need::Font));
        self.extend(uses.items.into_iter().map(|(id, n)| Need::Item(id, n)));
        self.extend(uses.windows.into_iter().map(Need::Rules));
    }

    /// How many of them aren't here yet, of those known so far.
    pub fn left(&self) -> usize {
        self.left.len()
    }

    /// Asks for what isn't here yet, and for what that turns out to need, until a moment. It has to be asked
    /// again until it's done, once more has arrived.
    pub fn get(&mut self, assets: &mut Assets, until: Instant) -> Going {
        if self.at == 0 {
            self.began = assets.cache.arrived();
        }
        while let Some(n) = self.left.get(self.at) {
            let n = n.clone();
            if let Got::Later = self.one(&n, assets) {
                self.at += 1;
            } else {
                self.left.swap_remove(self.at);
            }
            if Instant::now() > until {
                return Going::More;
            }
        }
        self.at = 0;
        if self.left.is_empty() {
            Going::Done
        } else if assets.cache.arrived() == self.began {
            Going::Waits
        } else {
            // it can be one of the first that came since
            Going::More
        }
    }

    fn one(&mut self, n: &Need, assets: &mut Assets) -> Got<()> {
        match n {
            Need::Group(archive, group) => drop(here!(assets.cache.group(*archive, *group))),
            Need::Thing(key) => {
                let thing = here!(assets.thing(key));
                let textures: HashSet<i16> = thing.lit.model.faces.iter().map(|f| f.texture).filter(|t| *t >= 0).collect();
                self.extend(textures.into_iter().map(|t| Need::Texture(t.into())));
                self.extend((thing.animation >= 0).then_some(Need::Moves(thing.animation)));
            }
            Need::Player(look, animation) => {
                let (mut weapon, mut shield) = (-1, -1);
                if *animation >= 0 {
                    match assets.sequence(*animation) {
                        Got::Here(d) => (weapon, shield) = holding(&d),
                        Got::Later => return Got::Later,
                        Got::Never => {}
                    }
                }
                self.extend([Need::Thing(Key::Player(look.clone(), weapon, shield))]);
            }
            Need::Object(key, animation, kind) => {
                let Key::Object { id, .. } = key else { return Got::Never };
                let def = here!(assets.object(*id));
                self.extend([Need::Thing(key.clone())]);
                let animation = if *animation >= 0 { *animation } else { def.animation };
                self.extend((animation >= 0).then_some(Need::Moves(animation)));
                if *kind == 22 && def.sign >= 0 && self.map {
                    let sign = here!(assets.sign(def.sign));
                    self.extend(sign.map(Need::Sprite));
                }
            }
            Need::Files(id, kind, animation) => {
                let def = here!(assets.object(*id));
                assets.ask(&def, *kind);
                let animation = if *animation >= 0 { *animation } else { def.animation };
                self.extend((animation >= 0).then_some(Need::Moves(animation)));
            }
            Need::Moves(id) => {
                let s = here!(assets.sequence(*id));
                // all of its frames at once
                let (curves, frames) = (s.curves.iter().map(|f| (CURVES, f >> 16)), s.frames.iter().map(|f| (FRAMES, f >> 16)));
                let groups: HashSet<(u8, u32)> = curves.chain(frames).collect();
                let later = groups.into_iter().filter(|(a, g)| matches!(assets.cache.group(*a, *g), Got::Later)).count();
                if later > 0 {
                    return Got::Later;
                }
                drop(here!(assets.moves(*id, &s)));
            }
            Need::Texture(id) => drop(here!(assets.texture(*id))),
            Need::Sprite(id) => drop(here!(assets.sprites(*id))),
            Need::Font(id) => drop(here!(assets.font(*id))),
            Need::Item(id, count) => drop(here!(assets.icon(*id, *count))),
            Need::Rules(window) => drop(here!(assets.rules(*window))),
            Need::Map(scene, number) => {
                let map = here!(assets.map(*number));
                let rec = self.rec.clone();
                let scene = &rec.scenes[*scene];
                if map.fits(*number, scene) != Some(false) {
                    self.extend(map.under_bridges(scene).iter().map(|o| scenery(o, None)));
                }
            }
            Need::Hit(kind, no_tint, no_max, none) => {
                let amount = i32::from(!none);
                let h = Hit { start: 0., end: 0., amount, kind: *kind, no_tint: *no_tint, no_max: *no_max, place: 0 };
                drop(here!(signs::hit(assets, &h)));
            }
            Need::Health(whole) => drop(here!(signs::health(assets, 1, *whole))),
        }
        Got::Here(())
    }
}

/// A piece of scenery. How thick the wall behind it is changes nothing about what it needs.
fn scenery(o: &Object, thick: Option<i32>) -> Need {
    let thick = thick.unwrap_or(if matches!(o.kind, 5 | 6 | 8) { THICK } else { 0 });
    Need::Object(Key::Object { id: o.id, kind: o.kind, orientation: o.orientation, thick }, o.animation, o.kind)
}

#[cfg(test)]
mod tests {
    use super::super::cache::tests::{Fake, later};
    use super::super::cache::{BASES, Cache, Groups, MODELS, SPRITES};
    use super::super::flat::tests::file as sprite;
    use super::super::mix::Mixer;
    use super::super::model::tests::square;
    use super::super::online::tests::real;
    use super::super::scene::Stage;
    use super::super::{defs, read};
    use super::*;
    use serde_json::{Value, json};
    use std::time::Duration;

    type Keys = HashSet<(u8, u32)>;

    /// What a recording is found to need.
    fn needed(rec: &Arc<Recording>, source: impl Groups + 'static) -> (Keys, Vec<String>) {
        let mut assets = Assets::new(Cache::new(source));
        let mut needs = Needs::new(rec.clone(), Mixer::new(rec).all());
        while needs.get(&mut assets, Instant::now() + Duration::from_millis(50)) != Going::Done {
            assets.cache.wait = Instant::now();
            std::thread::sleep(Duration::from_millis(1));
        }
        (assets.cache.asked(), assets.unread())
    }

    /// What drawing all of its frames asks for, without the world past it.
    fn drawn(rec: &Arc<Recording>, source: impl Groups + 'static, fps: f64) -> (Keys, Vec<String>) {
        let mut stage = Stage::new(rec.clone(), Assets::new(Cache::new(source)));
        (stage.past, stage.bare) = (0, true);
        let mixer = Mixer::new(rec);
        for i in 0..(rec.duration * fps) as i64 {
            let t = i as f64 / fps;
            // what's far away isn't waited for
            loop {
                stage.assets.cache.wait = later();
                let mut p = stage.at(t);
                stage.eye(&mut p, t, &crate::e4d::Camera::default(), true);
                for id in p.textures() {
                    let _ = stage.assets.texture(id as i32 - 1);
                }
                if !p.more && !p.partial {
                    break;
                }
            }
            // the window can be of another shape
            stage.size = if i % 2 == 0 { (1280, 720) } else { (700, 900) };
        }
        mixer.mix(&mut stage.assets, 0, (rec.duration * f64::from(crate::audio::RATE)) as usize);
        (stage.assets.cache.asked(), stage.assets.unread())
    }

    /// The last of it can come when only a part has been gone through.
    #[test]
    fn it_never_waits_for_what_has_arrived() {
        let mut fake = Fake::default();
        fake.add(SOUNDS, &[(0, &[&[0]]), (1, &[&[0]]), (2, &[&[0]])]);
        let mut assets = Assets::new(Cache::new(fake));
        let mut needs = Needs::new(Arc::default(), 0..3);
        needs.left.retain(|n| matches!(n, Need::Group(SOUNDS, _)));
        assert_eq!(needs.left.len(), 3);
        for g in 0..3 {
            let _ = assets.cache.group(SOUNDS, g);
        }
        // one at a time, and the first isn't here yet, as far as it knows
        needs.at = 1;
        assets.cache.wait = later();
        while !matches!(assets.cache.group(SOUNDS, 2), Got::Here(_)) {}
        // each can be here a little before it's counted
        assert!(assets.cache.more(0, later()));
        assert_eq!(needs.get(&mut assets, Instant::now() + Duration::from_secs(9)), Going::More);
        assert_eq!(needs.get(&mut assets, Instant::now() + Duration::from_secs(9)), Going::Done);
    }

    /// Everything here is of its own model, animation or picture, and most of it shows only for a moment.
    #[test]
    fn drawing_a_recording_asks_for_nothing_it_wasnt_found_to_need() {
        let mut fake = Fake::default();
        let model = square();
        let one: &[&[u8]] = &[&model];
        fake.add(MODELS, &std::array::from_fn::<_, 14, _>(|i| (i as u16, one)));
        let nothing: &[u8] = &[0];
        // a frame of its own for each animation, and the last puts item 2 in a hand
        let animation = |g: u8| vec![1, 0, 1, 0, 4, 0, 0, 0, g, 0];
        let holds = vec![1, 0, 1, 0, 4, 0, 0, 0, 5, 6, 2, 2, 0];
        // and one is made of curves
        let curves = vec![13, 0, 7, 0, 0, 15, 0, 0, 0, 9, 0];
        let animations = [animation(0), animation(1), animation(2), curves, animation(4), holds];
        let animations: Vec<&[u8]> = animations.iter().map(|a| &a[..]).collect();
        fake.add(
            CONFIG,
            &[
                (defs::KIT as u16, &[&[2, 1, 0, 1, 0]]),
                (defs::OBJECT as u16, &[&[5, 1, 0, 2, 0], &[5, 1, 0, 3, 24, 0, 1, 0], &[5, 1, 0, 13, 0]]),
                (defs::NPC as u16, &[&[1, 1, 0, 4, 0], &[1, 1, 0, 5, 0]]),
                (defs::ITEM as u16, &[&[1, 0, 6, 0], &[23, 0, 7, 0, 0], &[23, 0, 8, 0, 0], &[1, 0, 9, 0]]),
                (defs::SEQUENCE as u16, &animations),
                (defs::SPOT as u16, &[&[1, 0, 10, 2, 0, 2, 0], &[1, 0, 11, 0], &[1, 0, 12, 0]]),
            ],
        );
        let frame: &[&[u8]] = &[&[0, 0, 0]];
        fake.add(FRAMES, &[0, 1, 2, 4, 5].map(|g| (g, frame)));
        fake.add(CURVES, &[(7, &[&[1, 0, 9, 0, 0, 0, 9, 0, 0, 0]])]);
        fake.add(BASES, &[(0, &[&[0]]), (9, &[&[0]])]);
        let picture = sprite(3, 4, 4, [9; 3]);
        let one: &[&[u8]] = &[&picture];
        fake.add(SPRITES, &[20, 21, 440].map(|g| (g, one)));
        fake.add(SOUNDS, &[(3, &[nothing])]);
        let row = |kind: &str, t: f64, p: Value| json!({"type": kind, "elapsed_s": t, "payload": p});
        let object = |x: i32, id: i32, present: bool| json!({"x": x, "y": 3202, "plane": 0, "id": id, "type": 10, "orientation": 0, "present": present});
        // one of those on the same tile isn't drawn
        let pose = |who: &str, moves: i32, stands: i32, spot: i32, npc: i32| {
            json!([who, if npc < 0 { 3200 } else { 3202 }, 3203, 0, 0, 0, moves, stands, 0, spot, npc])
        };
        let window = |p: Value| json!({"group": 161, "whole": true, "parent": -1, "c": [p]});
        let mut look =
            row("osrs.appearance", 0.1, json!({"equipment_ids": [256, 0, 0, 2049, 0, 0, 0, 0, 0, 0, 0, 0], "colors": [0, 0, 0, 0, 0]}));
        look["user_id"] = json!("player");
        let ground = json!({"base_x": 3192, "base_y": 3192, "plane": 0, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20], "heights": vec![vec![0; 105]; 21]});
        let shot = json!({"graphic": 2, "source": "player", "from": [3200, 3203, 0], "target": "npc:cat", "to": [3202, 3203, 0],
            "start_in": 0.01, "end_in": 0.04, "start_height": 100, "end_height": 100});
        let rows = [
            row("osrs.region", 0., json!({"base_x": 3192, "base_y": 3192})),
            row("osrs.ground", 0., ground.clone()),
            look,
            row("osrs.object", 0.1, json!({"scope": "baseline", "objects": [object(3201, 0, true)]})),
            row("osrs.object", 1.02, json!({"scope": "spawned", "objects": [object(3204, 1, true)]})),
            row("osrs.object", 1.05, json!({"scope": "despawned", "objects": [object(3204, 1, false)]})),
            row("osrs.poses", 0.6, json!({"poses": [pose("npc:cat", -1, 0, -1, 0), pose("player", 5, -1, -1, -1)]})),
            row("osrs.poses", 1.2, json!({"poses": [pose("npc:cat", 3, 4, 0, 1), pose("player", -1, -1, 1, -1)]})),
            row("osrs.poses", 1.23, json!({"poses": [pose("npc:cat", -1, 0, -1, 0), pose("player", -1, -1, -1, -1)]})),
            row("osrs.ground_items", 1.41, json!({"scope": "spawned", "items": [[3203, 3200, 0, 0, 1]]})),
            row("osrs.ground_items", 1.44, json!({"scope": "despawned", "items": [[3203, 3200, 0, 0, 1]]})),
            row("osrs.widgets", 0.1, json!({"canvas": [100, 60], "resizable": true, "rel": true})),
            row("osrs.widgets", 1.62, window(json!({"k": 0, "type": 5, "at": [0, 0, 36, 32], "item": [3, 1, 1]}))),
            row("osrs.widgets", 1.65, window(json!({"k": 0, "type": 5, "at": [0, 0, 4, 4], "sprite": 20}))),
            row("osrs.widgets", 1.68, window(json!({"k": 0, "type": 5, "at": [0, 0, 4, 4], "sprite": 21}))),
            row("osrs.hit", 1.7, json!({"target": "player", "amount": 12, "hitsplat_type": 0})),
            row("osrs.head_icons", 1.7, json!({"icons": [["player", 2, -1]]})),
            row("osrs.projectile", 1.3, shot),
            // somewhere else for the last moment
            row("mccr.scene", 1.9, json!({})),
            row("osrs.region", 1.9, json!({"base_x": 3192, "base_y": 3192})),
            row("osrs.ground", 1.9, ground.clone()),
            row("osrs.object", 1.9, json!({"scope": "baseline", "objects": [object(3201, 2, true)]})),
            row("player.position", 1.9, json!({"plane": 0, "osrs": {"world_x": 3200, "world_y": 3200, "orientation": 0}})),
            row("osrs.sound", 1.8, json!({"sound": 3})),
        ];
        let rec = Arc::new(read::recording(&read::tests::file(2, &rows)[..], || true).unwrap());
        let ((needed, _), (drawn, _)) = (needed(&rec, fake.clone()), drawn(&rec, fake, 60.));
        let missed: Vec<_> = drawn.difference(&needed).collect();
        assert!(missed.is_empty(), "{missed:?}");
        for (archive, all) in [
            (MODELS, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13][..]),
            (FRAMES, &[0, 1, 2, 4, 5]),
            (CURVES, &[7]),
            (BASES, &[0, 9]),
            (SPRITES, &[20, 21, 440]),
            (SOUNDS, &[3]),
        ] {
            assert!(all.iter().all(|g| drawn.contains(&(archive, *g))), "{archive}: {drawn:?}");
        }
    }

    /// The same with each of `RADCLIP_E4D`'s recordings, and what's found that isn't drawn.
    #[test]
    #[ignore = "needs recordings, and downloads from the archive"]
    fn real_recordings_ask_for_nothing_more() {
        let mut wrong = false;
        for (i, path) in std::env::var("RADCLIP_E4D").unwrap().split(';').enumerate() {
            let rec = Arc::new(read::recording(std::fs::File::open(path).unwrap(), || true).unwrap());
            let start = Instant::now();
            let made = Needs::new(rec.clone(), Mixer::new(&rec).all()).left.len();
            println!("{i}: {:.1} s, {made} needs at first, worked out in {:?}", rec.duration, start.elapsed());
            let source = || real(rec.revision, rec.made);
            let (needed, unread) = needed(&rec, source());
            println!("  {} groups, here after {:?}", needed.len(), start.elapsed());
            let again = Instant::now();
            self::needed(&rec, source());
            println!("  from the disk in {:?}", again.elapsed());
            let (drawn, undrawn) = drawn(&rec, source(), 60.);
            let kinds = |of: &Keys, not: &Keys| {
                let mut all: Vec<_> = of.difference(not).copied().collect();
                all.sort_unstable();
                all
            };
            let (missed, extra) = (kinds(&drawn, &needed), kinds(&needed, &drawn));
            println!("  drawn {}, missed {missed:?}", drawn.len());
            println!("  {} not drawn: {extra:?}", extra.len());
            println!("  not read: {unread:?}, and while drawing: {undrawn:?}");
            wrong |= !missed.is_empty() || !unread.is_empty() || !undrawn.is_empty();
        }
        assert!(!wrong);
    }
}
