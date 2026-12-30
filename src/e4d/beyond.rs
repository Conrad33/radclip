//! The ground past what a recording has, made from the game's maps as the game does: how high it is, its
//! colours mixed with those around them, and the light and shade on it. Follows RuneLite's cache readers
//! and embertide-blender (see THIRD-PARTY-NOTICES.txt).

use super::assets::{Assets, Key};
use super::cache::Got;
use super::defs::Floor;
use super::ground::{FLAGS, HIDDEN, Terrain, Tiles, corners};
use super::maps::{Map, number};
use super::minimap::{hsl, parts};
use super::recording::Object;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A tile's colour is mixed from those this many tiles before it to one more after it.
const MIX: i32 = 4;
/// How far around some ground its maps have to be known.
pub const AROUND: i32 = 8;
/// Without any light or shade.
const PLAIN: i32 = 96;

/// The colour of plain ground, in parts that can be added up.
#[derive(Clone, Copy, Default)]
pub struct Under {
    hue: i32,
    saturation: i32,
    light: i32,
    weight: i32,
}

impl Under {
    pub fn new(colour: i32) -> Self {
        let [hue, saturation, light] = parts(colour);
        let part = |v: f64| ((v * 256.) as i32).clamp(0, 255);
        let strong = if light > 0.5 { 1. - light } else { light };
        let weight = ((512. * saturation * strong) as i32).max(1);
        Self { hue: (hue * f64::from(weight)) as i32, saturation: part(saturation), light: part(light), weight }
    }
}

/// What's needed to make some ground.
#[derive(Default)]
pub struct Around {
    pub maps: HashMap<u32, Arc<Map>>,
    pub under: HashMap<u16, Under>,
    pub over: HashMap<u16, Floor>,
    /// how dark walls and things make corners, by plane and place
    pub shade: HashMap<(i32, i32, i32), i32>,
    /// scenery that hasn't made its shade yet, by its square, and the grounds that aren't here
    casting: HashMap<(i32, i32), Vec<(u32, usize)>>,
    coming: HashSet<(bool, u16)>,
}

impl Around {
    /// Adds a map.
    pub fn add(&mut self, n: u32, map: Arc<Map>) {
        for (i, o) in map.things.iter().enumerate().filter(|(_, o)| matches!(o.kind, 0 | 1 | 3 | 10 | 11)) {
            self.casting.entry((o.x >> 3, o.y >> 3)).or_default().push((n, i));
        }
        self.coming.extend(map.unders().iter().filter(|n| **n > 0).map(|n| (true, *n)));
        self.coming.extend(map.overs().iter().filter(|n| **n > 0).map(|n| (false, *n)));
        self.maps.insert(n, map);
    }

    /// Gets what the ground of a square of 8 tiles is made from, and whether all of it is here.
    pub fn ready(&mut self, assets: &mut Assets, (x, y): (i32, i32)) -> bool {
        let (under, over) = (&mut self.under, &mut self.over);
        self.coming.retain(|(plain, n)| {
            let id = i32::from(*n) - 1;
            if *plain {
                let got = assets.under(id);
                let later = matches!(got, Got::Later);
                under.extend(got.here().map(|c| (*n, Under::new(*c))));
                later
            } else {
                let got = assets.floor(id);
                let later = matches!(got, Got::Later);
                over.extend(got.here().map(|f| (*n, *f)));
                later
            }
        });
        let mut whole = self.coming.is_empty();
        // what's large stands on the squares next to its own too
        for square in (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y))) {
            let left = self.casting.remove(&square).unwrap_or_default();
            let later = left
                .into_iter()
                .filter(|(n, i)| self.maps.get(n).cloned().is_some_and(|m| !self.darken(assets, &m.things[*i])))
                .collect::<Vec<_>>();
            if !later.is_empty() {
                whole = false;
                self.casting.insert(square, later);
            }
        }
        whole
    }

    /// Adds the shade of a piece of scenery, unless it's still on its way.
    fn darken(&mut self, assets: &mut Assets, o: &Object) -> bool {
        if !matches!(o.kind, 0 | 1 | 3 | 10 | 11) {
            return true;
        }
        let d = match assets.object(o.id) {
            Got::Here(d) if !d.bright => d,
            Got::Later => return false,
            _ => return true,
        };
        let mut wall = |corners: &[(i32, i32)]| {
            for (dx, dy) in corners {
                self.shade.insert((o.plane, o.x + dx, o.y + dy), 50);
            }
        };
        // the corners around a tile, from the south-west to the north and on
        let around = [(0, 0), (0, 1), (1, 1), (1, 0), (0, 0)];
        let turn = (o.orientation & 3) as usize;
        match o.kind {
            0 => wall(&around[turn..turn + 2]),
            1 | 3 => wall(&around[turn + 1..turn + 2]),
            _ => {
                let dark = if d.animation >= 0 || d.varies {
                    15
                } else {
                    match assets.thing(&Key::Object { id: o.id, kind: o.kind, orientation: o.orientation, thick: 0 }) {
                        Got::Here(t) => {
                            let far = t.lit.model.vertices.iter().map(|[x, _, z]| f64::from(*x).hypot(f64::from(*z))).fold(0., f64::max);
                            ((far + 0.99) as i32 / 4).min(30)
                        }
                        Got::Later => return false,
                        Got::Never => return true,
                    }
                };
                // more than that would only be in a damaged file
                let (w, l) = (d.size.0.min(32), d.size.1.min(32));
                let (w, l) = if o.orientation & 1 == 0 { (w, l) } else { (l, w) };
                for (dx, dy) in (0..=w).flat_map(|dx| (0..=l).map(move |dy| (dx, dy))) {
                    let s = self.shade.entry((o.plane, o.x + dx, o.y + dy)).or_default();
                    *s = dark.max(*s);
                }
            }
        }
        true
    }

    pub fn map(&self, x: i32, y: i32) -> Option<&Arc<Map>> {
        self.maps.get(&number(x, y)?)
    }

    /// How high a corner is, as the game counts: down.
    pub fn height(&self, plane: i32, x: i32, y: i32) -> Option<i32> {
        // where there's no map, the ground goes on as it was
        let near = [(0, 0), (-1, 0), (0, -1), (-1, -1), (1, 0), (0, 1), (1, 1), (1, -1), (-1, 1)];
        near.into_iter().find_map(|(dx, dy)| Some(self.map(x + dx, y + dy)?.height(plane, x + dx, y + dy)))
    }

    /// How light a corner is: what faces south-west is lighter.
    fn light(&self, plane: i32, x: i32, y: i32) -> i32 {
        let slope = |a: Option<i32>, b: Option<i32>| a.zip(b).map_or(0, |(a, b)| a - b);
        let east = slope(self.height(plane, x + 1, y), self.height(plane, x - 1, y));
        let north = slope(self.height(plane, x, y + 1), self.height(plane, x, y - 1));
        let long = f64::from(east * east + north * north + 65536).sqrt() as i32;
        let lit = ((east << 8) / long * -50 + (north << 8) / long * -50 + 65536 / long * -10) / 213 + PLAIN;
        let dark = |dx, dy| self.shade.get(&(plane, x + dx, y + dy)).copied().unwrap_or(0);
        lit - ((dark(-1, 0) >> 2) + (dark(0, -1) >> 2) + (dark(1, 0) >> 3) + (dark(0, 1) >> 3) + (dark(0, 0) >> 1))
    }

    /// The colour of plain ground on a tile, mixed with what's around it.
    fn mixed(&self, plane: i32, x: i32, y: i32) -> i32 {
        let (mut sum, mut n) = (Under::default(), 0);
        for (x, y) in (x - MIX..=x + MIX + 1).flat_map(|x| (y - MIX..=y + MIX + 1).map(move |y| (x, y))) {
            let Some(u) = self.map(x, y).and_then(|m| self.under.get(&m.under(plane, x, y))) else { continue };
            sum.hue += u.hue;
            sum.saturation += u.saturation;
            sum.light += u.light;
            sum.weight += u.weight;
            n += 1;
        }
        hsl(sum.hue * 256 / sum.weight.max(1), sum.saturation / n.max(1), sum.light / n.max(1))
    }

    /// A tile, as a recording would have it.
    pub fn tile(&self, plane: i32, x: i32, y: i32) -> Option<Box<[i32]>> {
        let map = self.map(x, y)?;
        let (under, (over, shape, turned)) = (map.under(plane, x, y), map.over(plane, x, y));
        if under == 0 && over == 0 {
            return None;
        }
        let light = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(dx, dy)| self.light(plane, x + dx, y + dy));
        let lit = |c: i32, l: i32| (c & 0xff80) + ((c & 127) * l / 128).clamp(2, 126);
        let plain = if under == 0 { [HIDDEN; 4] } else { light.map(|l| lit(self.mixed(plane, x, y), l)) };
        if over == 0 {
            return Some([0, plain[0], plain[1], plain[2], plain[3], -1].into());
        }
        let floor = self.over.get(&over).copied().unwrap_or_default();
        let covered = match floor.colour() {
            _ if floor.texture >= 0 => light.map(|l| l.clamp(2, 126)),
            None => [HIDDEN; 4],
            Some(c) => {
                let [hue, saturation, bright] = parts(c).map(|v| (v * 256.) as i32);
                light.map(|l| lit(hsl(hue, saturation.min(255), bright.min(255)), l))
            }
        };
        if shape == 0 {
            return Some([0, covered[0], covered[1], covered[2], covered[3], floor.texture].into());
        }
        let shape = usize::from(shape) + 1;
        let mut out = vec![shape as i32, i32::from(turned)];
        for (between, on) in corners(shape, turned).zip(FLAGS[shape].bytes()) {
            let (from, texture) = if on == b'1' { (&covered, floor.texture) } else { (&plain, -1) };
            // a point halfway along a side is halfway between its colours
            out.extend(between.map(|(a, b)| (from[usize::from(a)] + from[usize::from(b)]) >> 1));
            out.push(texture);
        }
        Some(out.into())
    }

    /// Makes the ground of a square of `side` tiles, and heights a little around it. What `known` gives is
    /// used instead of the maps' heights.
    pub fn fill(&self, to: &mut Terrain, [x0, y0]: [i32; 2], side: i32, known: impl Fn(i32, i32, i32) -> Option<i32>) {
        let far = AROUND / 2;
        for plane in 0..4 {
            for (x, y) in (x0 - far..=x0 + side + far).flat_map(|x| (y0 - far..=y0 + side + far).map(move |y| (x, y))) {
                if let Some(h) = known(plane, x, y).or_else(|| self.height(plane, x, y)) {
                    to.corner(plane, x, y, h);
                }
            }
            for (x, y) in (x0..x0 + side).flat_map(|x| (y0..y0 + side).map(move |y| (x, y))) {
                to.tile(plane, x, y, self.tile(plane, x, y));
                if plane == 1 && self.map(x, y).is_some_and(|m| m.bridge(x, y)) {
                    to.bridge(x, y, true);
                }
            }
        }
    }
}

/// How high the ground is where a map doesn't say: hills that come from the numbers of the tile alone.
pub fn hills(x: i32, y: i32) -> i32 {
    let (x, y) = (x + 932_731, y + 556_238);
    let v = smooth(x + 45_365, y + 91_923, 4) - 128 + ((smooth(x + 10_294, y + 37_821, 2) - 128) >> 1) + ((smooth(x, y, 1) - 128) >> 2);
    ((0.3 * f64::from(v)) as i32 + 35).clamp(10, 60)
}

fn smooth(x: i32, y: i32, size: i32) -> i32 {
    let (cx, cy, dx, dy) = (x / size, y / size, x & (size - 1), y & (size - 1));
    let between = |a: i32, b: i32, d: i32| {
        let turn = f64::from(d * 1024 / size) * std::f64::consts::TAU / 2048.;
        let by = (65536 - (65536. * turn.cos()) as i32) >> 1;
        (((65536 - by) * a) >> 16) + ((by * b) >> 16)
    };
    let row = |y: i32| between(soft(cx, y), soft(cx + 1, y), dx);
    between(row(cy), row(cy + 1), dy)
}

fn soft(x: i32, y: i32) -> i32 {
    let at = |dx: i32, dy: i32| {
        let n = x + dx + (y + dy).wrapping_mul(57);
        let n = n << 13 ^ n;
        let n = n.wrapping_mul(n.wrapping_mul(n).wrapping_mul(15_731).wrapping_add(789_221)).wrapping_add(1_376_312_589);
        (n & i32::MAX) >> 19 & 255
    };
    let ends = at(-1, -1) + at(1, -1) + at(-1, 1) + at(1, 1);
    let sides = at(-1, 0) + at(1, 0) + at(0, -1) + at(0, 1);
    ends / 16 + sides / 8 + at(0, 0) / 4
}

#[cfg(test)]
mod tests {
    use super::super::cache::tests::Fake;
    use super::super::scene::{Picture, Stage};
    use super::super::{cache, defs, model, read};
    use super::*;

    /// How high the ground is in some places without a height, in eighths.
    const HILLS: [i32; 3] = [38, 35, 26];

    /// A map's ground: all of it has the first colour, and one tile is a bridge if `bridge` says which.
    fn plain(bridge: Option<(usize, usize)>) -> Vec<u8> {
        let tile = |i: usize| match i {
            0..4096 => vec![0, 82, 0, 0],
            _ if bridge.is_some_and(|(x, y)| i == 4096 + x * 64 + y) => vec![0, 51, 0, 0],
            _ => vec![0, 0],
        };
        (0..4 * 4096).flat_map(tile).collect()
    }

    /// Scenery of one kind, with where each is on its map: plane, east and north.
    fn things(id: u8, at: &[(u16, u16, u16)]) -> Vec<u8> {
        let (mut out, mut last) = (vec![id + 1], 0);
        for (plane, x, y) in at {
            let at = plane << 12 | x << 6 | y;
            out.extend(((at - last + 1) | 0x8000).to_be_bytes());
            out.push(10 << 2);
            last = at;
        }
        out.extend([0, 0]);
        out
    }

    /// A recording at the west edge of a map, with the maps to the west and the east: one in the middle
    /// that's of another build if `other`.
    fn stage(other: bool, east: bool) -> Stage {
        stage_at(other, east, &[0.])
    }

    /// The same, loaded again at some times.
    fn stage_at(other: bool, east: bool, times: &[f64]) -> Stage {
        use serde_json::json;
        let object = |x: i32, y: i32, id: i32| json!({"x": x, "y": y, "plane": 0, "id": id, "type": 10, "orientation": 0});
        let mut all: Vec<_> = (0..10).map(|i| object(3200 + i, 3264 + i32::from(other), 10)).collect();
        // its middle is just past what's recorded
        all.push(object(3300, 3270, 11));
        let ground = json!({"base_x": 3200, "base_y": 3264, "plane": 0, "x": 0,
            "tiles": vec![vec![json!([23_484, 0, 0, 0]); 104]; 104], "heights": vec![vec![-80; 105]; 105]});
        let rows = times.iter().flat_map(|t| {
            let row = |kind: &str, p| json!({"type": kind, "elapsed_s": t, "payload": p});
            let region = json!({"base_x": 3200, "base_y": 3264});
            [
                row("mccr.scene", json!({})),
                row("osrs.region", region),
                row("osrs.ground", ground.clone()),
                row("osrs.object", json!({"objects": all})),
            ]
        });
        let text =
            String::from_utf8(read::tests::file(1, &rows.collect::<Vec<_>>())).unwrap().replace("\"world_y\":3200", "\"world_y\":3270");
        let rec = Arc::new(read::recording(text.as_bytes(), || true).unwrap());
        let mut fake = Fake::default();
        let (bridged, ground) = (plain(Some((54, 6))), plain(None));
        let west = things(10, &[(0, 54, 6), (0, 59, 6), (1, 54, 6)]);
        let middle = things(10, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(|x| (0, x, 0)));
        let mut maps: Vec<(u16, &[&[u8]])> = vec![];
        let files: [[&[u8]; 2]; 3] = [[&bridged, &west], [&ground, &middle], [&ground, &[0]]];
        maps.extend([49, 50, 51].iter().zip(&files).take(if east { 3 } else { 2 }).map(|(x, f)| (x * 256 + 51, &f[..])));
        fake.add(cache::MAPS, &maps);
        let nothing: &[u8] = &[0];
        let mut objects = vec![nothing; 10];
        objects.extend([&[1u8, 1, 0, 0, 10, 0][..], &[1, 1, 0, 0, 10, 14, 8, 0]]);
        fake.add(cache::CONFIG, &[(defs::UNDER as u16, &[&[1, 80, 120, 40, 0]]), (defs::OBJECT as u16, &objects)]);
        fake.add(cache::MODELS, &[(0, &[&model::tests::square()])]);
        let mut c = cache::Cache::new(fake);
        c.wait = cache::tests::later();
        Stage::new(rec, Assets::new(c))
    }

    /// The picture once nothing is left to come.
    fn done(s: &mut Stage) -> Picture {
        loop {
            let p = s.at(0.5);
            if !p.more {
                return p;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn west(p: &Picture) -> i32 {
        p.floor.iter().map(|f| (f.at[0] / 128.) as i32).min().unwrap()
    }

    #[test]
    fn the_world_goes_on_past_whats_recorded() {
        let mut s = stage(false, true);
        // what's recorded doesn't wait for it
        s.slice = std::time::Duration::ZERO;
        let first = s.at(0.5);
        assert!(!first.partial && first.more);
        assert_eq!(west(&first), 3200);
        s.slice = std::time::Duration::from_secs(1);
        let p = done(&mut s);
        assert_eq!(west(&p), 3160, "40 tiles");
        // scenery there, with what's on a bridge one lower and what's under it on the top plane
        let (mut added, _) = s.added();
        added.sort_unstable();
        assert_eq!(added, [[10, 3190, 3270, 0], [10, 3190, 3270, 3], [10, 3195, 3270, 0]]);
        assert_eq!(p.scenery()[1].len(), 1);
        // the ground meets at the edge
        let heights = |x0: i32| {
            let square = p.floor.iter().find(|f| f.at[0] as i32 == x0 * 128 && f.at[1] as i32 == 3264 * 128).unwrap();
            let edge = square.mesh.solid.iter().filter(|v| square.at[0] as f32 + v.at[0] == 3200. * 128.);
            edge.map(|v| (v.at[1] as i32, v.at[2] as i32)).collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(heights(3192), heights(3200));
        assert_eq!(heights(3200), (0..9).map(|y| (y * 128, 80 * (y + 1))).collect());
        // the camera can go there too, but not to the end
        let room = s.room(0.5, [0., 3270. * 128.]).unwrap();
        assert_eq!((room.from[0], room.to[0]), (3161. * 128., 3343. * 128.));
    }

    #[test]
    fn looking_ahead_to_another_scene_undoes_nothing() {
        let mut s = stage_at(false, true, &[0., 0.6]);
        assert_ne!(s.rec.scene_at(0.3), s.rec.scene_at(0.9));
        // one thing at a time
        s.slice = std::time::Duration::ZERO;
        let mut left = [true; 2];
        for _ in 0..5000 {
            left = [0.3, 0.9].map(|t| s.at(t).more);
            if left == [false; 2] {
                break;
            }
        }
        assert_eq!(left, [false; 2]);
        // it stays where it is until all of a place is there
        let mut s = stage_at(false, true, &[0., 0.6]);
        s.slice = std::time::Duration::ZERO;
        while s.look_ahead(0.3).1 || s.more {}
        assert_eq!(west(&s.at(0.3)), 3160);
    }

    #[test]
    fn nothing_floats_where_theres_no_ground() {
        let edge = |east: bool| done(&mut stage(false, east)).scenery()[0].iter().filter(|t| t.at[0] == 3304. * 128.).count();
        assert_eq!((edge(true), edge(false)), (1, 0));
    }

    #[test]
    fn maps_of_another_build_arent_gone_on_with() {
        let mut s = stage(true, true);
        assert_eq!(west(&done(&mut s)), 3200);
        assert_eq!(s.room(0.5, [0.; 2]).unwrap().from[0], 3201. * 128.);
    }

    #[test]
    fn colours_mix_and_slopes_are_lit() {
        assert_eq!([(3200, 3264), (3000, 3000), (2441, 3090)].map(|(x, y)| hills(x, y)), HILLS);
        let map = |heights: &dyn Fn(usize) -> u8| {
            let ground: Vec<u8> = (0..4 * 4096).flat_map(|i| if i < 4096 { vec![0, 82, 0, 1, heights(i)] } else { vec![0, 0] }).collect();
            let mut a = Around::default();
            a.maps.insert(number(3200, 3264).unwrap(), Arc::new(Map::read(number(3200, 3264).unwrap(), &ground, &[0]).unwrap()));
            a.under.insert(1, Under::new(0x50_7828));
            a
        };
        let (flat, east, west) = (map(&|_| 10), map(&|i| (i / 64) as u8 * 2), map(&|i| 130 - (i / 64) as u8 * 2));
        let light = |a: &Around| a.tile(0, 3230, 3290).unwrap()[1] & 127;
        assert!(light(&east) > light(&flat) && light(&flat) > light(&west), "{} {} {}", light(&east), light(&flat), light(&west));
        let mut shaded = map(&|_| 10);
        shaded.shade.insert((0, 3230, 3290), 50);
        let tile = shaded.tile(0, 3230, 3290).unwrap();
        assert!(tile[1] < tile[3] && tile[3] == flat.tile(0, 3230, 3290).unwrap()[3]);
    }

    #[test]
    #[ignore = "needs RADCLIP_E4D: how the maps' ground differs from what was recorded"]
    fn ground_is_as_recorded() {
        for path in std::env::var("RADCLIP_E4D").expect("RADCLIP_E4D").split(';') {
            let rec = super::super::read::recording(std::fs::File::open(path).unwrap(), || true).unwrap();
            let mut cache = super::super::cache::Cache::new(super::super::online::tests::real(rec.revision, rec.made));
            cache.wait = super::super::cache::tests::later();
            let mut assets = Assets::new(cache);
            let scene = &rec.scenes[0];
            let (x0, y0) = scene.terrain.base;
            let squares = (x0 / 64 - 1..=(x0 + 104) / 64 + 1).flat_map(|x| (y0 / 64 - 1..=(y0 + 104) / 64 + 1).map(move |y| (x, y)));
            let maps: Vec<_> =
                squares.filter_map(|(x, y)| Some((number(x * 64, y * 64)?, assets.map(number(x * 64, y * 64)?).here()?))).collect();
            assets.cache.wait = std::time::Instant::now();
            let until = assets.cache.wait + std::time::Duration::from_secs(50);
            let mut a = Around::default();
            for (n, m) in maps {
                a.add(n, m);
            }
            let squares: Vec<_> = (x0 / 8 - 1..x0 / 8 + 14).flat_map(|x| (y0 / 8 - 1..y0 / 8 + 14).map(move |y| (x, y))).collect();
            let whole = loop {
                let mut whole = true;
                for s in &squares {
                    whole &= a.ready(&mut assets, *s);
                }
                if whole || std::time::Instant::now() > until {
                    break whole;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            println!(
                "{x0}, {y0}: {} maps, all here {whole}, fits {:?}",
                a.maps.len(),
                a.maps.iter().map(|(n, m)| (*n, m.fits(*n, scene))).collect::<Vec<_>>()
            );
            for plane in 0..4 {
                let (mut tiles, mut missing, mut extra, mut shape, mut colour, mut worst, mut corners, mut high) = (0, 0, 0, 0, 0, 0, 0, 0);
                let mut shown = 0;
                for (x, y) in (x0..x0 + 104).flat_map(|x| (y0..y0 + 104).map(move |y| (x, y))) {
                    if let Some(h) = scene.terrain.kept(plane, x, y) {
                        corners += 1;
                        high += i32::from(a.height(plane, x, y) != Some(h));
                    }
                    let had = scene.terrain.tile(x, y, plane).map(|t| t.entry.to_vec());
                    let (had, has) = match (had, a.tile(plane, x, y)) {
                        (None, None) => continue,
                        (Some(_), None) => {
                            missing += 1;
                            continue;
                        }
                        (None, Some(_)) => {
                            extra += 1;
                            continue;
                        }
                        (Some(h), Some(t)) => (h, t),
                    };
                    tiles += 1;
                    if had[..] == has[..] {
                        continue;
                    }
                    if had.len() != has.len() || had[0] != has[0] {
                        shape += 1;
                    } else {
                        colour += 1;
                        worst = worst.max(had.iter().zip(&has).map(|(a, b)| (a - b).abs()).max().unwrap());
                    }
                    shown += 1;
                    if shown <= 6 {
                        println!("  {plane} {x},{y} recorded {had:?} made {has:?}");
                    }
                }
                println!(
                    "plane {plane}: {tiles} tiles in both, {colour} of other colours (most {worst}), {shape} of another shape, {missing} missing, {extra} extra; {high} of {corners} heights differ"
                );
            }
        }
    }
}
