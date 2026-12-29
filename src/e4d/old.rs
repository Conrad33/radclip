//! The ground of older recordings, which say only what kind each tile is: its colours, blended with those
//! around it, and its light are worked out here as the game does. Follows 3D Recorder's
//! SnapshotTerrain.java (see THIRD-PARTY-NOTICES.txt).

use super::cache::Got;
use super::defs::FloorDef;
use super::ground::{Terrain, Tiles};
use std::collections::HashMap;
use std::sync::Arc;

/// How far around a tile colours are blended.
const BLEND: i32 = 5;

/// A tile: whether it's of the kind that lies over others, its number, and how high it is, in the
/// game's own way (up is negative).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub over: bool,
    pub id: i32,
    pub height: i32,
}

/// By plane, and then east and north.
pub type Cells = HashMap<(i32, i32, i32), Cell>;

/// Corners of a tile, from the south-west around.
const CORNERS: [(i32, i32); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

/// Makes the ground, once what all kinds look like is here. `floor` gives that, by whether it lies over
/// others and its number.
pub fn ground(cells: &Cells, mut floor: impl FnMut(bool, i32) -> Got<Arc<FloorDef>>) -> Got<Terrain> {
    let (mut floors, mut later) = (HashMap::new(), false);
    for c in cells.values() {
        floors.entry((c.over, c.id)).or_insert_with(|| {
            let got = floor(c.over, c.id);
            later |= matches!(got, Got::Later);
            got.here()
        });
    }
    if later {
        return Got::Later;
    }
    let mut heights = HashMap::new();
    for (p, x, y) in cells.keys() {
        for (dx, dy) in CORNERS {
            let at = (*p, x + dx, y + dy);
            heights.entry(at).or_insert_with(|| corner(cells, at));
        }
    }
    let mut out = Terrain::default();
    for ((p, x, y), h) in &heights {
        out.corner(*p, *x, *y, *h);
    }
    for (at, c) in cells {
        let def = |c: &Cell| floors.get(&(c.over, c.id)).and_then(Option::as_ref);
        let Some(own) = def(c).filter(|d| !d.hidden()) else { continue };
        let colour = match (c.over, own.texture) {
            (true, 0..) => None,
            (true, _) => Some(packed(own.hue, own.saturation, own.lightness)),
            _ => Some(blended(cells, *at, def)),
        };
        let light = |(dx, dy): (i32, i32)| shade(colour, light(&heights, (at.0, at.1 + dx, at.2 + dy)));
        let [a, b, c, d] = CORNERS.map(light);
        Tiles::tile(&mut out, at.0, at.1, at.2, Some([0, a, b, c, d, own.texture].into()));
    }
    Got::Here(out)
}

/// A corner's height: its own tile's, or between those that share it.
fn corner(cells: &Cells, (p, x, y): (i32, i32, i32)) -> i32 {
    if let Some(c) = cells.get(&(p, x, y)) {
        return c.height;
    }
    let near = CORNERS.iter().filter_map(|(dx, dy)| cells.get(&(p, x - dx, y - dy))).map(|c| c.height);
    let (sum, n) = near.fold((0i64, 0), |(sum, n), h| (sum + i64::from(h), n + 1));
    if n == 0 { 0 } else { (sum as f32 / n as f32).round() as i32 }
}

fn blended<'a>(cells: &Cells, (p, x, y): (i32, i32, i32), def: impl Fn(&Cell) -> Option<&'a Arc<FloorDef>>) -> i32 {
    let mut sum = [0i64; 5];
    for (dx, dy) in (-BLEND..=BLEND).flat_map(|dx| (-BLEND..=BLEND).map(move |dy| (dx, dy))) {
        if let Some(d) = cells.get(&(p, x + dx, y + dy)).filter(|c| !c.over).and_then(&def) {
            let part = [d.hue * d.weight / 256, d.weight, d.saturation, d.lightness, 1];
            (0..5).for_each(|i| sum[i] += i64::from(part[i]));
        }
    }
    let [hue, weight, saturation, lightness, n] = sum;
    let n = n.max(1);
    packed((hue * 256 / weight.max(1)) as i32, (saturation / n) as i32, (lightness / n) as i32)
}

type Heights = HashMap<(i32, i32, i32), i32>;

/// How light the ground is at a corner, by how it slopes.
fn light(heights: &Heights, (p, x, y): (i32, i32, i32)) -> i32 {
    let here = heights.get(&(p, x, y)).copied().unwrap_or(0);
    let h = |x, y| heights.get(&(p, x, y)).copied().unwrap_or(here);
    let (dx, dy) = (h(x + 1, y) - h(x - 1, y), h(x, y + 1) - h(x, y - 1));
    let length = f64::from(dx).hypot(f64::from(dy)).hypot(256.) as i32;
    let part = |v: i32| i64::from(v) * 256 / i64::from(length);
    ((part(dx) * -50 + part(256) * -10 + part(dy) * -50) / 213) as i32 + 96
}

/// A colour as the game packs them.
fn packed(hue: i32, saturation: i32, lightness: i32) -> i32 {
    let less = [179, 192, 217, 243].iter().filter(|l| lightness > **l).count();
    hue / 4 * 1024 + (saturation >> less) / 32 * 128 + lightness / 2
}

/// A colour in some light, or only the light for a texture.
fn shade(colour: Option<i32>, light: i32) -> i32 {
    let Some(c) = colour else { return light.clamp(2, 126) };
    (c & 0xff80) + ((c & 127) * light / 128).clamp(2, 126)
}

#[cfg(test)]
mod tests {
    use super::super::defs;
    use super::*;

    #[test]
    fn older_ground_is_coloured_by_its_kind() {
        let green = Arc::new(defs::underlay(&[1, 0, 200, 0, 0]).unwrap());
        let stone = Arc::new(defs::overlay(&[1, 0, 0, 0, 2, 7, 5, 0]).unwrap());
        let none = Arc::new(defs::overlay(&[1, 255, 0, 255, 0]).unwrap());
        let cell = |over, id, height| Cell { over, id, height };
        let cells: Cells = [((0, 5, 5), cell(false, 1, -128)), ((0, 6, 5), cell(true, 2, 0)), ((0, 7, 5), cell(true, 3, 0))].into();
        let floor = |over, id| {
            Got::Here(match (over, id) {
                (false, _) => green.clone(),
                (true, 2) => stone.clone(),
                _ => none.clone(),
            })
        };
        let Got::Here(t) = ground(&cells, floor) else { panic!("not here") };
        assert!(matches!(ground(&cells, |_, _| Got::Later), Got::Later));
        let of = |x| t.tile(x, 5, 0).map(|t| (t.entry.to_vec(), t.heights));
        let (grass, heights) = of(5).unwrap();
        assert_eq!((heights, grass[5]), ([128., 0., 64., 128.], -1));
        assert!(grass[1..5].iter().all(|c| c >> 10 == 21 && c >> 7 & 7 == 7), "green: {grass:?}");
        let (stone, _) = of(6).unwrap();
        assert!(stone[5] == 7 && stone[1..5].iter().all(|c| (2..=126).contains(c)));
        assert!(of(7).is_none(), "a kind that isn't shown");
        // flat ground, by the light the game has
        assert_eq!((light(&HashMap::new(), (0, 0, 0)), packed(256, 255, 200)), (84, (64 << 10) + (1 << 7) + 100));
    }
}
