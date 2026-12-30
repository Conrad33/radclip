//! The game's own maps, for scenery that recordings leave out: what's under a bridge, and what's upstairs
//! but still shown from below. Follows 3D Recorder's SceneryLayers.java (see THIRD-PARTY-NOTICES.txt).

use super::beyond::hills;
use super::bytes::{Bad, Bytes, Res, check};
use super::recording::{Object, Scene};
use std::collections::HashSet;

/// Tiles along a side of a map.
const SIDE: i32 = 64;
const PLANE: usize = (SIDE * SIDE) as usize;
/// A tile with this setting is shown whichever plane the player is on.
const SHOWN: u8 = 8;
/// A tile with this setting is a bridge.
const BRIDGE: u8 = 2;
/// A tile with this setting is under a roof.
const ROOFED: u8 = 4;
const MOST: usize = 65_536;
/// How much of what's recorded has to be on the map for it to be of the same build of the game.
const SAME: f64 = 0.9;

/// A map: 64 by 64 tiles, on four planes.
pub struct Map {
    /// what's special about each tile
    settings: Vec<u8>,
    /// what's laid over the ground: one more than the number of a floor, or 0
    floors: Vec<u16>,
    /// its shape, and how that's turned
    shapes: Vec<(u8, u8)>,
    /// the ground itself: one more than the number of its colour, or 0
    unders: Vec<u16>,
    /// how high the south-west corners are, as the game counts: down
    heights: Vec<i32>,
    pub things: Vec<Object>,
}

/// The number of the map a tile is on, if there can be one.
pub fn number(x: i32, y: i32) -> Option<u32> {
    let fits = |v: i32| (0..256 * SIDE).contains(&v);
    (fits(x) && fits(y)).then_some(((x / SIDE) << 8 | (y / SIDE)) as u32)
}

fn within(plane: i32, x: i32, y: i32) -> usize {
    plane as usize * PLANE + ((x & (SIDE - 1)) * SIDE + (y & (SIDE - 1))) as usize
}

impl Map {
    /// Reads a map from its two files: the settings of its tiles, and what's on them.
    pub fn read(number: u32, tiles: &[u8], things: &[u8]) -> Res<Self> {
        let corner = ((number >> 8) as i32 * SIDE, (number & 255) as i32 * SIDE);
        let mut m = ground(tiles, corner)?;
        m.things = scenery(things, corner)?;
        Ok(m)
    }

    pub fn shown(&self, plane: i32, x: i32, y: i32) -> bool {
        self.set(plane, x, y, SHOWN)
    }

    pub fn roofed(&self, plane: i32, x: i32, y: i32) -> bool {
        self.set(plane, x, y, ROOFED)
    }

    fn set(&self, plane: i32, x: i32, y: i32, setting: u8) -> bool {
        (0..4).contains(&plane) && self.settings[within(plane, x, y)] & setting != 0
    }

    /// Whether the tile is a bridge: each of its planes is kept one higher.
    pub fn bridge(&self, x: i32, y: i32) -> bool {
        self.set(1, x, y, BRIDGE)
    }

    pub fn unders(&self) -> &[u16] {
        &self.unders
    }

    pub fn overs(&self) -> &[u16] {
        &self.floors
    }

    pub fn under(&self, plane: i32, x: i32, y: i32) -> u16 {
        self.unders[within(plane, x, y)]
    }

    /// What's laid over a tile, its shape, and how that's turned.
    pub fn over(&self, plane: i32, x: i32, y: i32) -> (u16, u8, u8) {
        let at = within(plane, x, y);
        (self.floors[at], self.shapes[at].0, self.shapes[at].1)
    }

    pub fn height(&self, plane: i32, x: i32, y: i32) -> i32 {
        self.heights[within(plane, x, y)]
    }

    /// The floor of a tile, by the plane it's stored on.
    pub fn floor(&self, plane: i32, x: i32, y: i32) -> Option<i32> {
        (0..4).contains(&plane).then(|| i32::from(self.floors[within(plane, x, y)]) - 1).filter(|f| *f >= 0)
    }

    /// Whether a scene is of the same build as this map: nearly all it started with on the ground is here.
    /// None if there's too little to tell.
    pub fn fits(&self, number: u32, scene: &Scene) -> Option<bool> {
        let place = |o: &Object| [o.x, o.y, o.plane, o.kind, o.orientation];
        let here: HashSet<[i32; 5]> = self.things.iter().map(place).collect();
        let (mut all, mut same) = (0u32, 0u32);
        for o in scene.objects.iter().filter_map(|t| t.first()) {
            if o.present && o.plane == 0 && o.t <= scene.start && self::number(o.x, o.y) == Some(number) {
                all += 1;
                same += u32::from(here.contains(&place(o)));
            }
        }
        (all >= 10).then(|| f64::from(same) >= f64::from(all) * SAME)
    }

    /// What's under bridges, where a scene lacks it, as the game keeps it while it's loaded.
    pub fn under_bridges(&self, scene: &Scene) -> Vec<Object> {
        let lacks = |o: &&Object| o.plane == 0 && scene.terrain.lacks_under(o.x, o.y);
        let found = self.things.iter().filter(lacks);
        found.map(|o| Object { t: scene.start, animated: scene.start, plane: 3, ..o.clone() }).collect()
    }
}

/// What a map has for each tile, without what's on it.
fn ground(data: &[u8], corner: (i32, i32)) -> Res<Map> {
    let mut b = Bytes::new(data);
    let all = 4 * PLANE;
    let mut m = Map {
        settings: vec![0; all],
        floors: vec![0; all],
        shapes: vec![(0, 0); all],
        unders: vec![0; all],
        heights: vec![0; all],
        things: vec![],
    };
    for i in 0..all {
        let below = i.checked_sub(PLANE).map(|i| m.heights[i]);
        m.heights[i] = loop {
            match b.u16()? {
                0 => {
                    let (x, y) = ((i % PLANE) as i32 / SIDE, i as i32 % SIDE);
                    break below.map_or_else(|| -8 * hills(corner.0 + x, corner.1 + y), |h| h - 240);
                }
                1 => {
                    let up = b.u8()?;
                    break below.unwrap_or(0) - 8 * if up == 1 { 0 } else { up };
                }
                n @ 2..=49 => {
                    m.floors[i] = b.u16()? as u16;
                    m.shapes[i] = ((n - 2) as u8 / 4, (n - 2) as u8 % 4);
                }
                n @ 50..=81 => m.settings[i] = (n - 49) as u8,
                n => m.unders[i] = (n - 81) as u16,
            }
        };
    }
    Ok(m)
}

/// Scenery, by what it is and then by where it is, each as the difference from the one before.
fn scenery(data: &[u8], corner: (i32, i32)) -> Res<Vec<Object>> {
    let mut b = Bytes::new(data);
    let (mut out, mut id) = (vec![], -1i32);
    loop {
        let mut step = b.unsigned_smart()?;
        if step == 0 {
            check(b.left() == 0, "more after a map's scenery").map(|()| out.shrink_to_fit())?;
            return Ok(out);
        }
        while step == 32_767 {
            id += step;
            step = b.unsigned_smart()?;
        }
        id += step;
        check(id <= 1_000_000, "a number of scenery")?;
        let mut at = 0;
        loop {
            let step = b.unsigned_smart()?;
            if step == 0 {
                break;
            }
            at += step - 1;
            let look = b.u8()?;
            let (plane, kind) = (at >> 12, look >> 2);
            check(plane < 4 && kind <= 22 && out.len() < MOST, "a map's scenery")?;
            let layer = match kind {
                0..=3 => 1,
                4..=8 => 3,
                22 => 2,
                _ => 0,
            };
            let (x, y) = (corner.0 + (at >> 6 & 63), corner.1 + (at & 63));
            out.push(Object { t: 0., animated: 0., x, y, plane, id, kind, orientation: look & 3, layer, animation: -1, present: true });
        }
    }
}

/// The two files of a map, by their numbers.
pub fn files<'a>(file: impl Fn(u32) -> Option<&'a [u8]>) -> Res<(&'a [u8], &'a [u8])> {
    file(0).zip(file(1)).ok_or(Bad("a map"))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A map's settings, with one tile shown from below that has floor 8.
    pub fn tiles(plane: i32, x: i32, y: i32) -> Vec<u8> {
        with(plane, x, y, SHOWN)
    }

    /// A map's settings, with some tiles shown from below.
    pub fn all_shown(at: &[(i32, i32, i32)]) -> Vec<u8> {
        let shown = |i: usize| at.iter().any(|(p, x, y)| within(*p, *x, *y) == i);
        (0..4 * PLANE).flat_map(|i| if shown(i) { vec![0, 49 + SHOWN, 0, 0] } else { vec![0, 0] }).collect()
    }

    /// A map's settings, with one roofed tile that has floor 8.
    pub fn roofed(plane: i32, x: i32, y: i32) -> Vec<u8> {
        with(plane, x, y, ROOFED)
    }

    fn with(plane: i32, x: i32, y: i32, setting: u8) -> Vec<u8> {
        let mut out = vec![];
        for i in 0..4 * PLANE {
            if i == within(plane, x, y) {
                out.extend([0, 2, 0, 9, 0, 49 + setting]);
            }
            out.extend([0, 0]);
        }
        out
    }

    const NUMBER: u32 = 50 * 256 + 51;

    #[test]
    fn maps_say_what_is_where() {
        // 300 at 1, 2 upstairs turned once, and 301 twice
        let things = [0x81, 45, 0x90, 67, 10 << 2 | 1, 0, 1, 1, 0, 2, 22 << 2, 0, 0];
        let m = Map::read(NUMBER, &tiles(1, 5, 6), &things).unwrap();
        let seen: Vec<_> = m.things.iter().map(|o| (o.id, o.x, o.y, o.plane, o.kind, o.orientation)).collect();
        assert_eq!(seen, [(300, 3201, 3266, 1, 10, 1), (301, 3200, 3264, 0, 0, 0), (301, 3200, 3265, 0, 22, 0)]);
        assert!(m.shown(1, 5, 6) && !m.shown(0, 5, 6) && !m.shown(1, 6, 5) && !m.shown(4, 5, 6));
        let roof = Map::read(NUMBER, &roofed(0, 5, 6), &things).unwrap();
        assert!(roof.roofed(0, 5, 6) && !roof.shown(0, 5, 6) && !roof.roofed(0, 6, 6) && !m.roofed(1, 5, 6));
        for i in 0..things.len() {
            assert!(scenery(&things[..i], (0, 0)).is_err());
        }
        assert!(ground(&[0; 9], (0, 0)).is_err());
        assert_eq!((m.floor(1, 5, 6), m.floor(1, 5, 7), m.floor(4, 5, 6)), (Some(8), None, None));
        assert_eq!((number(3201, 3266), number(-1, 5), number(20_000, 5)), (Some(NUMBER), None, None));
    }

    #[test]
    fn what_a_recording_lacks_comes_from_a_map_of_its_build() {
        use super::super::cache::tests::{Fake, later};
        use super::super::{assets::Assets, cache, read, scene::Stage};
        use serde_json::json;
        // ten pieces of scenery in a row, then one under a bridge at 3220, 3280, all of the same kind
        let mut things = vec![11];
        for i in 0..10u16 {
            things.extend([if i == 0 { 1 } else { 65 }, 10 << 2]);
        }
        let under = (20 * 64 + 16 - 9 * 64 + 1) | 0x8000u16;
        things.extend(under.to_be_bytes());
        things.extend([10 << 2, 0, 0]);
        let number = 50 * 256 + 51;
        let mut fake = Fake::default();
        // settings for the tile above at 3202, 3264
        fake.add(cache::MAPS, &[(number, &[&tiles(1, 2, 0), &things])]);
        let recorded = |id: i32, missing: bool| {
            let o = |i: i32, plane: i32| json!({"x": 3200 + i, "y": 3264, "plane": plane, "id": id, "type": 10, "orientation": 0});
            let mut all: Vec<_> = (0..10).map(|i| o(i, 0)).collect();
            all.extend([o(2, 1), o(3, 1)]);
            let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0., "payload": p});
            let ground = |plane: i32| {
                let mut p = json!({"base_x": 3200, "base_y": 3264, "plane": plane, "x": 0});
                p["tiles"] = json!(vec![vec![0; 104]; 21]);
                p["heights"] = json!(vec![vec![0; 105]; 22]);
                if plane == 1 {
                    p["bridges"] = json!([20, 16]);
                    p["bridge_objects"] = json!(!missing);
                }
                row("osrs.ground", p)
            };
            let rows = [
                row("osrs.region", json!({"base_x": 3200, "base_y": 3264})),
                ground(0),
                ground(1),
                row("osrs.object", json!({"objects": all})),
            ];
            let text = String::from_utf8(read::tests::file(1, &rows)).unwrap().replace("\"world_y\":3200", "\"world_y\":3270");
            read::recording(text.as_bytes(), || true).unwrap()
        };
        let found = |rec| {
            let mut c = cache::Cache::new(fake.clone());
            c.wait = later();
            let mut s = Stage::new(std::sync::Arc::new(rec), Assets::new(c));
            s.at(0.5);
            s.added()
        };
        assert_eq!(found(recorded(10, true)), (vec![[10, 3220, 3280, 3]], vec![[3202, 3264, 1]]));
        assert_eq!(found(recorded(10, false)), (vec![], vec![[3202, 3264, 1]]), "it has what's under the bridge");
        let mut moved = recorded(10, true);
        moved.scenes[0].objects.iter_mut().take(5).for_each(|t| t[0].y += 1);
        assert_eq!(found(moved), (vec![], vec![]), "a map of another build isn't used");
    }

    #[test]
    fn the_tops_of_walls_stay_without_roofs() {
        use super::super::cache::tests::{Fake, later};
        use super::super::{assets::Assets, cache, camera::Camera, read, scene::Stage};
        use serde_json::json;
        let mut things = vec![11];
        (0..10).for_each(|i| things.extend([if i == 0 { 1 } else { 65 }, 10 << 2]));
        things.extend([0, 0]);
        let object = |i: i32| json!({"x": 3200 + i, "y": 3264, "plane": 0, "id": 10, "type": 10, "orientation": 0});
        let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0., "payload": p});
        let ground = |plane: i32| {
            let mut p = json!({"base_x": 3200, "base_y": 3264, "plane": plane, "x": 0});
            p["tiles"] = json!(vec![vec![json!([23_484, 0, 0, 0]); 104]; 20]);
            p["heights"] = json!(vec![vec![0; 105]; 21]);
            row("osrs.ground", p)
        };
        let rows = [
            row("osrs.region", json!({"base_x": 3200, "base_y": 3264})),
            ground(1),
            ground(2),
            row("osrs.object", json!({"objects": (0..10).map(object).collect::<Vec<_>>()})),
        ];
        let text = String::from_utf8(read::tests::file(1, &rows)).unwrap().replace("\"world_y\":3200", "\"world_y\":3270");
        let rec = std::sync::Arc::new(read::recording(text.as_bytes(), || true).unwrap());
        let faces = |shown: &[(i32, i32, i32)]| {
            let mut fake = Fake::default();
            fake.add(cache::MAPS, &[(NUMBER as u16, &[&all_shown(shown), &things])]);
            let mut c = cache::Cache::new(fake);
            c.wait = later();
            let mut s = Stage::new(rec.clone(), Assets::new(c));
            s.show.roofs = false;
            let mut p = s.at(0.5);
            s.eye(&mut p, 0.5, &Camera::default(), false);
            p.floor.iter().map(|f| f.mesh.solid.len()).sum::<usize>()
        };
        let one = faces(&[(1, 3, 4)]);
        assert!(one > 0);
        assert_eq!((faces(&[]), faces(&[(1, 3, 4), (2, 3, 4), (1, 9, 9)])), (0, 3 * one));
    }

    #[test]
    fn roofs_go_when_theyre_in_the_way() {
        use super::super::cache::tests::{Fake, later};
        use super::super::{assets::Assets, cache, camera::Camera, read, scene::Stage};
        use serde_json::json;
        // ten pieces of scenery in a row
        let mut things = vec![11];
        (0..10).for_each(|i| things.extend([if i == 0 { 1 } else { 65 }, 10 << 2]));
        things.extend([0, 0]);
        let object = |i: i32| json!({"x": 3200 + i, "y": 3264, "plane": 0, "id": 10, "type": 10, "orientation": 0});
        let row = |kind: &str, p| json!({"type": kind, "elapsed_s": 0., "payload": p});
        // the only ground is upstairs
        let ground = json!({"base_x": 3200, "base_y": 3264, "plane": 1, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 20], "heights": vec![vec![0; 105]; 21]});
        let rows = [
            row("osrs.region", json!({"base_x": 3200, "base_y": 3264})),
            row("osrs.ground", ground),
            row("osrs.object", json!({"objects": (0..10).map(object).collect::<Vec<_>>()})),
        ];
        // the player is at 3200, 3270
        let text = String::from_utf8(read::tests::file(1, &rows)).unwrap().replace("\"world_y\":3200", "\"world_y\":3270");
        let rec = std::sync::Arc::new(read::recording(text.as_bytes(), || true).unwrap());
        let shown = |roof: i32, [yaw, pitch]: [f64; 2], on: bool| {
            let mut fake = Fake::default();
            fake.add(cache::MAPS, &[(NUMBER as u16, &[&roofed(0, 0, roof), &things])]);
            let mut c = cache::Cache::new(fake);
            c.wait = later();
            let mut s = Stage::new(rec.clone(), Assets::new(c));
            s.show.roofs = on;
            let mut p = s.at(0.5);
            assert!(p.floor.is_empty());
            s.eye(&mut p, 0.5, &Camera { yaw, pitch, zoom: 512. }, false);
            !p.floor.is_empty()
        };
        // from the north, 8 tiles or so away
        let (low, high) = ([1024., 290.], [1024., 383.]);
        assert!(shown(30, low, true) && shown(30, high, true));
        assert!(!shown(30, low, false), "switched off");
        assert!(!shown(6, low, true) && !shown(6, high, true), "over the player");
        assert!(!shown(10, low, true), "on the way to them");
        assert!(shown(10, high, true), "only what's over them counts from high up");
        assert!(!shown(30, [0., 290.], true), "the camera is outside what the game has loaded");
    }
}
