//! The ground: its tiles and heights as a recording gives them, and the triangles they make.

use super::bytes::{Bad, Res, check};
use super::json::{Json, array, number};
use super::quick::Quick;
use std::collections::HashSet;

/// Tiles along a side of what the game has loaded.
pub const SCENE: usize = 104;
/// A face with this colour isn't drawn.
pub const HIDDEN: i32 = 12_345_678;
const MAX_TILES: usize = 600_000;
const MAX_BLOCKS: usize = 1024;
/// Tiles along a side of the squares the ground is kept in.
const BLOCK: i32 = 64;
const UNKNOWN: i32 = i32::MIN;

/// A tile's shape, colours and textures, as numbers: 0, the colours of its corners from the south-west
/// around, and a texture; or its shape, how it's turned, and for each face three colours and a texture.
type Entry = Box<[i32]>;

#[derive(PartialEq)]
struct Block {
    tiles: Vec<Option<Entry>>,
    heights: Vec<i32>,
    bridge: Vec<bool>,
    /// what's under a bridge isn't in the recording
    lacks: Vec<bool>,
}

/// Where rows of ground go: the world's, or a boat's deck.
pub trait Tiles {
    fn tile(&mut self, plane: i32, x: i32, y: i32, entry: Option<Entry>);
    fn corner(&mut self, plane: i32, x: i32, y: i32, height: i32);
    /// A bridge, and whether what's under it is in the recording.
    fn bridge(&mut self, x: i32, y: i32, whole: bool);
}

#[derive(Default, PartialEq)]
pub struct Terrain {
    pub instance: bool,
    pub base: (i32, i32),
    /// heights of an instance's corners, by plane, for tiles that give none
    pub instance_heights: [Vec<Vec<i32>>; 4],
    blocks: Quick<(i32, i32, i32), Block>,
    count: usize,
}

/// One tile, ready to be drawn: its numbers and the heights of its corners (up is positive).
pub struct Tile<'a> {
    pub x: i32,
    pub y: i32,
    pub entry: &'a [i32],
    pub heights: [f32; 4],
}

fn within(x: i32, y: i32) -> usize {
    ((x & (BLOCK - 1)) * BLOCK + (y & (BLOCK - 1))) as usize
}

impl Terrain {
    fn block(&self, plane: i32, x: i32, y: i32) -> Option<&Block> {
        self.blocks.get(&(plane, x >> 6, y >> 6))
    }

    fn block_mut(&mut self, plane: i32, x: i32, y: i32) -> Option<&mut Block> {
        let key = (plane, x >> 6, y >> 6);
        if self.blocks.len() >= MAX_BLOCKS && !self.blocks.contains_key(&key) {
            return None;
        }
        let empty = || {
            let n = (BLOCK * BLOCK) as usize;
            Block { tiles: (0..n).map(|_| None).collect(), heights: vec![UNKNOWN; n], bridge: vec![false; n], lacks: vec![false; n] }
        };
        Some(self.blocks.entry(key).or_insert_with(empty))
    }

    /// Whether the tile is a bridge: what's on its plane is drawn one higher.
    pub fn is_bridge(&self, x: i32, y: i32) -> bool {
        self.block(1, x, y).is_some_and(|b| b.bridge[within(x, y)])
    }

    /// Whether what's under a bridge there isn't in the recording.
    pub fn lacks_under(&self, x: i32, y: i32) -> bool {
        self.block(1, x, y).is_some_and(|b| b.lacks[within(x, y)])
    }

    /// There's something recorded under a bridge there.
    pub fn has_under(&mut self, x: i32, y: i32) {
        if self.is_bridge(x, y)
            && let Some(b) = self.block_mut(1, x, y)
        {
            b.lacks[within(x, y)] = false;
        }
    }

    /// The plane a tile is stored on.
    pub fn stored_plane(&self, x: i32, y: i32, plane: i32) -> i32 {
        plane + i32::from(plane < 3 && self.is_bridge(x, y))
    }

    /// A tile by the plane it's stored on, if there is one with known heights.
    pub fn tile(&self, x: i32, y: i32, plane: i32) -> Option<Tile<'_>> {
        let entry = self.block(plane, x, y)?.tiles[within(x, y)].as_deref()?;
        let h = |dx, dy| self.corner_height(x + dx, y + dy, plane);
        Some(Tile { x, y, entry, heights: [h(0, 0)?, h(1, 0)?, h(1, 1)?, h(0, 1)?] })
    }

    /// The textures anywhere on it.
    pub fn textures(&self) -> HashSet<i32> {
        textures(self.blocks.values().flat_map(|b| b.tiles.iter().flatten().map(|t| &t[..])))
    }

    pub fn corner_height(&self, x: i32, y: i32, plane: i32) -> Option<f32> {
        if let Some(h) = self.kept(plane, x, y) {
            return Some(-h as f32);
        }
        let grid = self.instance.then(|| self.instance_heights.get(plane as usize)).flatten()?;
        let column = grid.get(usize::try_from(x - self.base.0).ok()?)?;
        column.get(usize::try_from(y - self.base.1).ok()?).map(|h| -h as f32)
    }

    /// A corner's height as it's kept, if there's one.
    pub fn kept(&self, plane: i32, x: i32, y: i32) -> Option<i32> {
        self.block(plane, x, y).map(|b| b.heights[within(x, y)]).filter(|h| *h != UNKNOWN)
    }

    /// How high the ground is at a point, on the plane it's stored on.
    pub fn stored_height(&self, x: f64, y: f64, plane: i32) -> Option<f32> {
        let (tx, ty) = (x.floor() as i32, y.floor() as i32);
        // nearly always all in one block
        let inside = |v: i32| v & (BLOCK - 1) < BLOCK - 1;
        let block = self.block(plane, tx, ty).filter(|_| inside(tx) && inside(ty));
        let h = |dx, dy| {
            let known = block.map(|b| b.heights[within(tx + dx, ty + dy)]).filter(|h| *h != UNKNOWN);
            known.map(|h| -h as f32).or_else(|| self.corner_height(tx + dx, ty + dy, plane))
        };
        Some(blend((x - f64::from(tx)) as f32, (y - f64::from(ty)) as f32, &[h(0, 0)?, h(1, 0)?, h(1, 1)?, h(0, 1)?]))
    }

    /// How high someone at a point stands.
    pub fn height(&self, x: f64, y: f64, plane: i32) -> Option<f32> {
        self.stored_height(x, y, self.stored_plane(x.floor() as i32, y.floor() as i32, plane))
    }
}

/// The textures of tiles, from their numbers.
pub fn textures<'a>(tiles: impl Iterator<Item = &'a [i32]>) -> HashSet<i32> {
    let mut all = HashSet::new();
    for entry in tiles {
        Tile { x: 0, y: 0, entry, heights: [0.; 4] }.faces(|_, t| _ = (t >= 0).then(|| all.insert(t)));
    }
    all
}

/// A height within a tile, from those of its corners.
pub fn blend(fx: f32, fy: f32, h: &[f32; 4]) -> f32 {
    (h[0] * (1. - fx) + h[1] * fx) * (1. - fy) + (h[3] * (1. - fx) + h[2] * fx) * fy
}

impl Tiles for Terrain {
    fn tile(&mut self, plane: i32, x: i32, y: i32, entry: Option<Entry>) {
        let full = self.count >= MAX_TILES;
        let Some(block) = self.block_mut(plane, x, y) else { return };
        let slot = &mut block.tiles[within(x, y)];
        let (had, has) = (slot.is_some(), entry.is_some());
        if has && !had && full {
            return;
        }
        *slot = entry;
        self.count = self.count + usize::from(has) - usize::from(had);
    }

    fn corner(&mut self, plane: i32, x: i32, y: i32, height: i32) {
        if let Some(b) = self.block_mut(plane, x, y) {
            b.heights[within(x, y)] = height;
        }
    }

    fn bridge(&mut self, x: i32, y: i32, whole: bool) {
        if let Some(b) = self.block_mut(1, x, y) {
            (b.bridge[within(x, y)], b.lacks[within(x, y)]) = (true, !whole);
        }
    }
}

/// A whole number of at most `limit` either side of zero.
fn whole(v: Option<&Json>, limit: i32) -> Res<i32> {
    let v = match v {
        None | Some(Json::Null) => 0.,
        Some(v) => number(v)?,
    };
    check(v == v.round() && v.abs() <= f64::from(limit), "a ground number")?;
    Ok(v as i32)
}

/// Reads a row of ground: columns of tiles from the west, and the heights of their corners.
pub fn read(row: &Json, to: &mut impl Tiles, base: (i32, i32), size: (usize, usize)) -> Res<()> {
    let int = |k: &str| whole(row.get(k), 1 << 20);
    let (plane, x0) = (int("plane")?, int("x")?);
    let (tiles, heights, bridges) = (array(row, "tiles"), array(row, "heights"), array(row, "bridges"));
    let fits = x0 >= 0 && x0 as usize + tiles.len() <= size.0 && heights.len() <= tiles.len() + 1;
    let placed = (0..=20_000).contains(&base.0) && (0..=20_000).contains(&base.1) && (0..=3).contains(&plane);
    check(fits && placed && bridges.len().is_multiple_of(2) && bridges.len() <= 2 * SCENE * SCENE, "a ground row")?;
    for (x, column) in (base.0 + x0..).zip(tiles) {
        let column = column.as_array().filter(|c| c.len() == size.1).ok_or(Bad("a ground column"))?;
        for (y, e) in (base.1..).zip(column) {
            let entry = match e.as_array() {
                Some(e) => Some(entry(e)?),
                None => whole(Some(e), 0).map(|_| None)?,
            };
            to.tile(plane, x, y, entry);
        }
    }
    for (x, column) in (base.0 + x0..).zip(heights) {
        let column = column.as_array().filter(|c| c.len() <= size.1 + 1).ok_or(Bad("ground heights"))?;
        let mut height = 0;
        for (y, step) in (base.1..).zip(column) {
            height += whole(Some(step), 1 << 20)?;
            check(height.abs() <= 1 << 20, "a ground height")?;
            to.corner(plane, x, y, height);
        }
    }
    let recorded = plane == 1 && row.get("bridge_objects").and_then(Json::as_bool) == Some(true);
    for b in bridges.as_chunks::<2>().0 {
        let (x, y) = (whole(b.first(), SCENE as i32)?, whole(b.last(), SCENE as i32)?);
        check(x >= 0 && y >= 0 && (x as usize) < size.0 && (y as usize) < size.1, "a bridge")?;
        to.bridge(base.0 + x, base.1 + y, recorded);
    }
    Ok(())
}

/// Colours after the first are given as the difference from it.
fn entry(e: &[Json]) -> Res<Entry> {
    let colour = |i: usize| whole(e.get(i), 0xff_ffff);
    let texture = |i: usize| whole(e.get(i), 0xffff).and_then(|t| check(t >= -1, "a ground texture").map(|()| t));
    if whole(e.first().or(Some(&Json::Null)), 0xff_ffff)? >= 0 {
        check(e.len() == 4 || e.len() == 5, "a flat tile")?;
        let first = colour(0)?;
        let t = if e.len() == 5 { texture(4)? } else { -1 };
        return Ok([0, first, first + colour(1)?, first + colour(2)?, first + colour(3)?, t].into());
    }
    let (shape, turned) = (-whole(e.first(), 16)?, whole(e.get(1), 16)?);
    check((2..=12).contains(&shape) && (0..=3).contains(&turned), "a shaped tile")?;
    check(e.len() >= 6 && (e.len() - 2).is_multiple_of(4) && e.len() <= 26, "a shaped tile")?;
    let mut out = vec![shape, turned];
    for at in (2..e.len()).step_by(4) {
        let first = colour(at)?;
        out.extend([first, first + colour(at + 1)?, first + colour(at + 2)?, texture(at + 3)?]);
    }
    Ok(out.into())
}

/// Where a corner of a face is in its tile, out of 128, and the tile's corners its height is between.
#[derive(Clone, Copy)]
struct Point {
    x: u8,
    y: u8,
    between: (u8, u8),
}

/// The corners, middles of the sides, and points inside a tile that faces use, numbered from 1.
const POINTS: [(u8, u8); 16] = [
    (0, 0),
    (64, 0),
    (128, 0),
    (128, 64),
    (128, 128),
    (64, 128),
    (0, 128),
    (0, 64),
    (64, 32),
    (96, 64),
    (64, 96),
    (32, 64),
    (32, 32),
    (96, 32),
    (96, 96),
    (32, 96),
];

/// Each shape's faces, as places in a list of its points: the four corners, then the extra ones.
const SHAPES: [(&str, &[u8]); 13] = [
    ("123 013", &[]),
    ("123 013", &[]),
    ("123 013", &[]),
    ("012 024 043", &[6]),
    ("014 043 124", &[6]),
    ("043 012 024", &[6]),
    ("124 014 043", &[6]),
    ("412 425 045 053", &[2, 6]),
    ("412 423 435 045", &[2, 8]),
    ("045 412 423 435", &[2, 8]),
    ("015 145 124 053 543 423", &[11, 12]),
    ("015 145 124 053 543 423", &[11, 12]),
    ("054 015 043 453 523 125", &[13, 14]),
];

/// Which of each shape's faces are of what's laid over the ground, and not of the ground itself.
pub const FLAGS: [&str; 13] = ["00", "11", "01", "001", "001", "011", "011", "0011", "0001", "0111", "000111", "111000", "110000"];

/// The corners of a tile that each corner of a shape's faces is between.
pub fn corners(shape: usize, turned: u8) -> impl Iterator<Item = [(u8, u8); 3]> {
    faces(shape, turned).map(|f| f.map(|p| p.between))
}

fn faces(shape: usize, turned: u8) -> impl Iterator<Item = [Point; 3]> {
    let (faces, extra) = SHAPES[shape];
    let point = move |digit: u8| {
        let i = digit - b'0';
        let i = if i < 4 { (i.wrapping_sub(turned)) & 3 } else { i };
        let code = if i < 4 { 2 * i + 1 } else { extra[usize::from(i) - 4] };
        let code = match code {
            2 | 4 | 6 | 8 => ((code.wrapping_sub(2 * turned + 1)) & 7) + 1,
            9..=12 => ((code - 9).wrapping_sub(turned) & 3) + 9,
            13.. => ((code - 13).wrapping_sub(turned) & 3) + 13,
            _ => code,
        };
        let (corner, middle) = match code {
            1..=8 => ((code - 1) / 2, code & 1 == 0),
            9..=12 => (code - 9, true),
            _ => (code - 13, false),
        };
        let (x, y) = POINTS[usize::from(code) - 1];
        Point { x, y, between: (corner, if middle { (corner + 1) & 3 } else { corner }) }
    };
    faces.split(' ').map(move |f| {
        let f = f.as_bytes();
        [point(f[0]), point(f[1]), point(f[2])]
    })
}

/// A corner of a face of the ground, in the game's units (128 to a tile), with its colour as the game
/// writes it (hue, saturation, lightness), or only lightness where there's a texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: [f32; 3],
    pub uv: [f32; 2],
    pub colour: i32,
}

impl Tile<'_> {
    /// One colour or texture, without a shape.
    pub fn is_flat(&self) -> bool {
        self.entry.first() == Some(&0) && self.entry.len() == 6
    }

    /// The tile's visible faces, each with its texture or -1.
    pub fn faces(&self, mut each: impl FnMut([Corner; 3], i32)) {
        let flat = self.is_flat();
        let shaped = self.entry.first().is_some_and(|s| (2..=12).contains(s));
        if !flat && !shaped {
            return;
        }
        let (shape, turned) = if flat { (0, 0) } else { (self.entry[0] as usize, self.entry[1] as u8) };
        for (i, points) in faces(shape, turned).enumerate() {
            let at = 2 + i * 4;
            if !flat && at + 4 > self.entry.len() {
                return;
            }
            let colours: [i32; 3] = std::array::from_fn(|k| self.entry[if flat { 1 + usize::from(points[k].between.0) } else { at + k }]);
            if colours[0] == HIDDEN || flat && colours.contains(&HIDDEN) {
                continue;
            }
            let corner = |k: usize| {
                let p = points[k];
                let height = f32::midpoint(self.heights[usize::from(p.between.0)], self.heights[usize::from(p.between.1)]);
                let (x, y) = (f32::from(p.x), f32::from(p.y));
                Corner { at: [self.x as f32 * 128. + x, self.y as f32 * 128. + y, height], uv: [x / 128., y / 128.], colour: colours[k] }
            };
            each([corner(0), corner(1), corner(2)], if flat { self.entry[5] } else { self.entry[at + 3] });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(tiles: &Json, heights: &Json) -> Json {
        json!({"plane": 0, "x": 0, "tiles": tiles, "heights": heights})
    }

    #[test]
    fn a_flat_tile_has_two_faces_with_its_corners_colours_and_heights() {
        let mut t = Terrain::default();
        let r = row(&json!([[[100, 1, 2, 3], 0], [0, 0]]), &json!([[-8, -8, 0], [0, 0, 0]]));
        read(&r, &mut t, (3200, 3200), (2, 2)).unwrap();
        let mut seen = vec![];
        t.tile(3200, 3200, 0).unwrap().faces(|c, texture| seen.push((c, texture)));
        assert_eq!(seen.len(), 2);
        let all: Vec<_> = seen.iter().flat_map(|(c, _)| c).map(|c| (c.uv, c.colour, c.at[2])).collect();
        assert!(all.contains(&([0., 0.], 100, 8.)) && all.contains(&([1., 1.], 102, 0.)) && all.contains(&([0., 1.], 103, 16.)));
        assert!(seen.iter().all(|(_, t)| *t == -1));
        assert_eq!(t.height(3200.5, 3200.5, 0), Some(6.));
        assert!(t.tile(3201, 3200, 0).is_none());
    }

    #[test]
    fn every_shape_and_turn_covers_its_tile_once() {
        for shape in 0..SHAPES.len() {
            for turned in 0..4 {
                let area = |p: [Point; 3]| {
                    let v = |i: usize| (i32::from(p[i].x), i32::from(p[i].y));
                    let (a, b, c) = (v(0), v(1), v(2));
                    (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)
                };
                let areas: Vec<i32> = faces(shape, turned).map(area).collect();
                assert_eq!(areas.iter().sum::<i32>(), 2 * 128 * 128, "shape {shape} turned {turned}: {areas:?}");
                assert!(areas.iter().all(|a| *a > 0), "shape {shape} turned {turned}: {areas:?}");
            }
        }
    }

    #[test]
    fn bridges_raise_what_is_on_them() {
        let mut t = Terrain::default();
        read(&row(&json!([[[1, 0, 0, 0]]]), &json!([[0, 0], [0, 0]])), &mut t, (0, 0), (1, 1)).unwrap();
        let mut up = row(&json!([[[1, 0, 0, 0]]]), &json!([[-100, 0], [-100, 0]]));
        up["plane"] = json!(1);
        up["bridges"] = json!([0, 0]);
        read(&up, &mut t, (0, 0), (1, 1)).unwrap();
        assert_eq!((t.height(0.5, 0.5, 0), t.stored_height(0.5, 0.5, 0)), (Some(100.), Some(0.)));
    }

    #[test]
    fn bad_rows_fail() {
        let mut t = Terrain::default();
        let mut bad = |tiles: Json, heights: Json| read(&row(&tiles, &heights), &mut t, (0, 0), (1, 1)).is_err();
        assert!(bad(json!([[1]]), json!([])));
        assert!(bad(json!([[[]]]), json!([])) || bad(json!([[[1, 2]]]), json!([])));
        assert!(bad(json!([[[-13, 0, 1, 1, 1, -1]]]), json!([])));
        assert!(bad(json!([[[-2, 0, 1, 1, 1, -2]]]), json!([])));
        assert!(bad(json!([[0, 0]]), json!([])));
        assert!(bad(json!([[0]]), json!([[0], [0], [0]])));
        assert!(bad(json!([[0]]), json!([[1.5]])));
        assert!(bad(json!([[0]]), json!([[2_000_000]])));
    }
}
