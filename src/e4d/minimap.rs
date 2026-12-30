//! The game's minimap: recordings don't have it, so it's drawn as the game does, from the ground, the
//! scenery on it and who's around.

use super::flat::{Sprite, changing_sprite};
use super::ground::Tile;
use super::recording::Object;
use std::sync::Arc;

/// Dots along a side of a tile.
const DOTS: i32 = 4;
/// Sprites farther than this from the middle aren't drawn, in dots.
const FAR: f64 = 80.;
const WALL: [u8; 3] = [0xee; 3];
const DOOR: [u8; 3] = [0xee, 0, 0];

type Rgb = [u8; 3];

/// The ground and what's built on it, with north up.
pub struct Ground {
    /// its south-west tile, and how many there are along a side
    west: i32,
    south: i32,
    side: i32,
    /// from the north-west
    dots: Vec<Rgb>,
    /// the signs of places
    pub icons: Vec<Mark>,
}

/// A small picture around a place, in tiles.
#[derive(Clone)]
pub struct Mark {
    pub at: [f64; 2],
    pub sprite: Arc<Sprite>,
}

/// Everything on the minimap at a moment.
pub struct Around {
    pub ground: Arc<Ground>,
    pub marks: Vec<Mark>,
    pub centre: [f64; 2],
    /// how many of the screen's dots a tile takes
    pub zoom: f64,
}

fn middle(all: impl Iterator<Item = Rgb>) -> Rgb {
    let (mut sum, mut n) = ([0u32; 3], 0);
    for c in all {
        (0..3).for_each(|i| sum[i] += u32::from(c[i]));
        n += 1;
    }
    sum.map(|v| (v / n.max(1)) as u8)
}

impl Ground {
    pub fn new(west: i32, south: i32, side: i32) -> Self {
        Self { west, south, side, dots: vec![[0; 3]; (side * side * DOTS * DOTS) as usize], icons: vec![] }
    }

    /// Where a dot is: `right` and `down` from the north-west one of a tile.
    fn place(&self, x: i32, y: i32, right: i32, down: i32) -> Option<usize> {
        let long = self.side * DOTS;
        let (across, along) = ((x - self.west) * DOTS + right, (self.side - 1 - y + self.south) * DOTS + down);
        ((0..long).contains(&across) && (0..long).contains(&along)).then_some((along * long + across) as usize)
    }

    fn put(&mut self, x: i32, y: i32, right: i32, down: i32, c: Rgb) {
        if let Some(i) = self.place(x, y, right, down) {
            self.dots[i] = c;
        }
    }

    /// A tile, by what colour a texture (or -1) has at the colour of a corner. `own` is the colour its
    /// floor has here, if that's known.
    pub fn tile(&mut self, t: &Tile, own: Option<Rgb>, mut colour: impl FnMut(i32, i32) -> Rgb) {
        let mut faces: Vec<([[f32; 2]; 3], Rgb)> = vec![];
        t.faces(|corners, texture| {
            let at = corners.map(|c| [c.at[0] - t.x as f32 * 128., c.at[1] - t.y as f32 * 128.]);
            faces.push((at, middle(corners.iter().map(|c| colour(texture, c.colour)))));
        });
        if t.is_flat() {
            let one = middle(faces.iter().map(|f| f.1));
            for f in &mut faces {
                f.1 = one;
            }
        }
        for i in 0..DOTS * DOTS {
            let (right, down) = (i % DOTS, i / DOTS);
            let p = [right as f32 * 32. + 16., 112. - down as f32 * 32.];
            let face = faces.iter().find(|(at, _)| holds(at, p)).map(|f| f.1);
            // the faces of a floor that isn't drawn in the world are missing
            if let Some(c) = if t.is_flat() { own.or(face) } else { face.or(own) } {
                self.put(t.x, t.y, right, down, c);
            }
        }
    }

    /// A wall, or a door or something else that can be used.
    pub fn wall(&mut self, o: &Object, used: bool) {
        let c = if used { DOOR } else { WALL };
        let end = DOTS - 1;
        // the west, north, east and south sides, each from the corner its number starts at
        let side = |turn: i32, i: i32| match turn & 3 {
            0 => (0, end - i),
            1 => (i, 0),
            2 => (end, i),
            _ => (end - i, end),
        };
        let mut put = |(right, down)| self.put(o.x, o.y, right, down, c);
        match o.kind {
            0 => (0..DOTS).for_each(|i| put(side(o.orientation, i))),
            2 => (0..DOTS).for_each(|i| {
                put(side(o.orientation, i));
                put(side(o.orientation + 1, i));
            }),
            3 => put(side(o.orientation + 1, 0)),
            9 => (0..DOTS).for_each(|i| put((i, if o.orientation & 1 == 0 { end - i } else { i }))),
            _ => {}
        }
    }

    /// The picture that stands for a piece of scenery, in the middle of the tiles it takes.
    pub fn scenery(&mut self, o: &Object, size: (i32, i32), s: &Sprite) {
        let (w, h) = (s.w as i32, s.h as i32);
        let from = ((size.0 * DOTS - w) / 2 + s.left, (size.1 * DOTS - h) / 2 + s.top);
        for (i, d) in (0..).zip(&s.dots).filter(|(_, d)| d[3] > 0) {
            self.put(o.x, o.y + size.1 - 1, from.0 + i % w, from.1 + i / w, [d[0], d[1], d[2]]);
        }
    }

    fn at(&self, x: f64, y: f64) -> Rgb {
        let (tx, ty) = (x.floor(), y.floor());
        let dot = |v: f64| (v * f64::from(DOTS)) as i32;
        self.place(tx as i32, ty as i32, dot(x - tx), DOTS - 1 - dot(y - ty)).map_or([0; 3], |i| self.dots[i])
    }
}

/// The colour of a floor on the minimap, which is as if some light fell on it: as the game writes it
/// (`model::rgb`), from its red, green and blue.
pub fn floor(colour: i32) -> u16 {
    let [hue, saturation, light] = parts(colour).map(|v| (v * 256.) as i32);
    let c = hsl(hue & 255, saturation.clamp(0, 255), light.clamp(0, 255));
    ((c & 0xff80) | (((c & 127) * 96) >> 7).clamp(2, 126)) as u16
}

/// A colour in the numbers the game writes it with, each up to 255.
pub fn hsl(hue: i32, saturation: i32, light: i32) -> i32 {
    // very light colours have less of the rest
    let saturation = saturation >> [179, 192, 217, 243].iter().filter(|l| light > **l).count();
    (hue / 4) << 10 | (saturation / 32) << 7 | (light / 2)
}

/// A colour's hue, saturation and lightness, from its red, green and blue.
pub fn parts(colour: i32) -> [f64; 3] {
    let [_, r, g, b] = colour.to_be_bytes().map(|v| f64::from(v) / 256.);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, range) = (f64::midpoint(most, least), most - least);
    let (hue, saturation) = if range > 0. {
        let hue = match () {
            () if most <= r => (g - b) / range,
            () if most <= g => (b - r) / range + 2.,
            () => (r - g) / range + 4.,
        };
        (hue / 6., range / if light < 0.5 { most + least } else { 2. - most - least })
    } else {
        (0., 0.)
    };
    [hue, saturation, light]
}

/// Whether a point is in a triangle whose corners go around to the left.
fn holds(t: &[[f32; 2]; 3], p: [f32; 2]) -> bool {
    (0..3).all(|i| {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= 0.
    })
}

/// Draws in the hole of a sprite: in each row, its first dots that are clear. `dot` gives a colour by how far
/// right and up from the middle it is.
fn fill(hole: &Sprite, compass: bool, mut dot: impl FnMut(f64, f64) -> [u8; 4]) -> Sprite {
    let (w, h) = hole.size;
    let clear = |x: i32, y: i32| {
        let (x, y) = (x - hole.left, y - hole.top);
        let within = x >= 0 && y >= 0 && (x as usize) < hole.w && (y as usize) < hole.h;
        !within || hole.dots[y as usize * hole.w + x as usize][3] == 0
    };
    let mut dots = vec![[0; 4]; (w * h) as usize];
    for y in 0..h {
        for x in (0..w).skip_while(|x| !clear(*x, y)).take_while(|x| clear(*x, y)) {
            dots[(y * w + x) as usize] = dot(f64::from(x - w / 2), f64::from(h / 2 - y));
        }
    }
    changing_sprite(compass, w, h, dots)
}

/// Turns what's right and up on the screen into east and north. `yaw` is the camera's, 2048 to a turn.
fn turned(right: f64, up: f64, yaw: f64) -> (f64, f64) {
    let (sin, cos) = (yaw * std::f64::consts::TAU / 2048.).sin_cos();
    (right * cos - up * sin, right * sin + up * cos)
}

/// The compass, as it shows through its hole.
pub fn compass(s: &Sprite, hole: &Sprite, yaw: f64) -> Sprite {
    let (cx, cy) = (f64::from(s.size.0 / 2), f64::from(s.size.1 / 2));
    fill(hole, true, |right, up| {
        let (x, y) = turned(right, up, yaw);
        let (x, y) = ((cx + x).round() as i32 - s.left, (cy - y).round() as i32 - s.top);
        let within = x >= 0 && y >= 0 && (x as usize) < s.w && (y as usize) < s.h;
        if within { s.dots[y as usize * s.w + x as usize] } else { [0; 4] }
    })
}

impl Around {
    /// The map, as it shows through its hole.
    pub fn picture(&self, hole: &Sprite, yaw: f64) -> Sprite {
        let mut out = fill(hole, false, |right, up| {
            let (x, y) = turned(right, up, yaw);
            let [r, g, b] = self.ground.at(self.centre[0] + x / self.zoom, self.centre[1] + y / self.zoom);
            [r, g, b, 255]
        });
        let (w, h) = out.size;
        let mut put = |x: i32, y: i32, c: [u8; 4]| {
            if (0..w).contains(&x) && (0..h).contains(&y) {
                let d = &mut out.dots[(y * w + x) as usize];
                // what isn't in the hole stays clear
                if c[3] > 0 && d[3] > 0 {
                    *d = [c[0], c[1], c[2], 255];
                }
            }
        };
        for m in self.ground.icons.iter().chain(&self.marks) {
            let (x, y) = ((m.at[0] - self.centre[0]) * self.zoom, (m.at[1] - self.centre[1]) * self.zoom);
            if x.hypot(y) > FAR {
                continue;
            }
            // the other way around from `turned`
            let (right, up) = turned(x, y, -yaw);
            let s = &m.sprite;
            let (left, top) = (w / 2 + right.round() as i32 - s.size.0 / 2 + s.left, h / 2 - up.round() as i32 - s.size.1 / 2 + s.top);
            for (i, c) in (0..).zip(&s.dots) {
                put(left + i % s.w as i32, top + i / s.w as i32, *c);
            }
        }
        // the player
        for i in 0..9 {
            put(w / 2 - 1 + i % 3, h / 2 - 1 + i / 3, [255; 4]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::flat::made_sprite;
    use super::*;

    fn object(kind: i32, orientation: i32) -> Object {
        Object { t: 0., animated: 0., x: 11, y: 21, plane: 0, id: 1, kind, orientation, layer: 1, animation: -1, present: true }
    }

    /// The dots of the tile in the middle of three by three.
    fn drawn(f: impl FnOnce(&mut Ground)) -> Vec<String> {
        let mut g = Ground::new(10, 20, 3);
        f(&mut g);
        let dot = |right, down| match g.dots[g.place(11, 21, right, down).unwrap()] {
            [0, 0, 0] => '.',
            WALL => '#',
            DOOR => 'D',
            _ => 'o',
        };
        (0..4).map(|down| (0..4).map(|right| dot(right, down)).collect()).collect()
    }

    #[test]
    fn walls_are_on_their_side_of_the_tile() {
        let wall = |kind, turned| drawn(|g| g.wall(&object(kind, turned), false));
        assert_eq!(wall(0, 0), ["#...", "#...", "#...", "#..."]);
        assert_eq!(wall(0, 1), ["####", "....", "....", "...."]);
        assert_eq!(wall(0, 2), ["...#", "...#", "...#", "...#"]);
        assert_eq!(wall(2, 0), ["####", "#...", "#...", "#..."]);
        assert_eq!(wall(2, 3), ["#...", "#...", "#...", "####"]);
        assert_eq!(
            [wall(3, 0)[0].clone(), wall(3, 1)[0].clone(), wall(3, 2)[3].clone(), wall(3, 3)[3].clone()],
            ["#...", "...#", "...#", "#..."]
        );
        assert_eq!(wall(9, 0), ["...#", "..#.", ".#..", "#..."]);
        assert_eq!(wall(9, 1), ["#...", ".#..", "..#.", "...#"]);
        assert_eq!(drawn(|g| g.wall(&object(0, 3), true))[3], "DDDD");
        assert_eq!(wall(4, 0), wall(1, 0), "decorations aren't on it");
    }

    #[test]
    fn tiles_have_one_colour_or_their_shape() {
        let colour = |_, c| if c == 1 { [9; 3] } else { WALL };
        let with = |entry: &[i32], own| drawn(|g| g.tile(&Tile { x: 11, y: 21, entry, heights: [0.; 4] }, own, colour));
        let tile = |entry: &[i32]| with(entry, None);
        assert_eq!(tile(&[0, 1, 1, 1, 1, -1]), ["oooo"; 4]);
        assert_eq!(with(&[0, 1, 1, 1, 1, -1], Some(DOOR)), ["DDDD"; 4]);
        const HIDDEN: i32 = 12_345_678;
        assert_eq!(tile(&[0, HIDDEN, HIDDEN, HIDDEN, HIDDEN, -1]), ["...."; 4]);
        let part = with(&[2, 0, 1, 1, 1, -1, HIDDEN, 7, 7, -1], Some(DOOR)).concat();
        assert!(part.contains('o') && part.contains('D') && !part.contains('.'), "{part}");
        let halves = tile(&[2, 0, 1, 1, 1, -1, 7, 7, 7, -1]).concat();
        let count = |c| halves.chars().filter(|x| *x == c).count();
        assert!(count('o') >= 6 && count('#') >= 6 && count('.') == 0, "{halves}");
    }

    #[test]
    fn floors_keep_their_hue_and_are_darker() {
        use super::super::model::rgb;
        assert_eq!(floor(0x80_8080), 48);
        let [r, g, b] = rgb(floor(0x20_a020));
        assert!(g > 90 && g < 0xa0 && r < 50 && b < 50, "{r} {g} {b}");
        let [r, _, b] = rgb(floor(0xff_0010));
        assert!(r > 150 && b < 40, "red is at both ends of the hues");
        assert_eq!((floor(0), floor(0xff_ffff) & 127), (2, 95));
    }

    #[test]
    fn scenery_is_in_the_middle_of_its_tiles() {
        let s = made_sprite(2, 2, vec![[1, 2, 3, 255]; 4]);
        assert_eq!(drawn(|g| g.scenery(&object(10, 0), (1, 1), &s)), ["....", ".oo.", ".oo.", "...."]);
        // two tiles along each side, to the north and east
        assert_eq!(drawn(|g| g.scenery(&object(10, 0), (2, 2), &s)), ["...o", "....", "....", "...."]);
    }

    #[test]
    fn the_map_turns_with_the_camera_and_stays_in_its_hole() {
        // a hole of 21 by 21 with a side of one
        let edge = |i: usize| i % 23 == 0 || i % 23 == 22 || i / 23 == 0 || i / 23 == 22;
        let hole = made_sprite(23, 23, (0..23 * 23).map(|i| [0, 0, 0, if edge(i) { 255 } else { 0 }]).collect());
        let red = Arc::new(made_sprite(1, 1, vec![[255, 0, 0, 255]]));
        let ground = Arc::new(Ground::new(0, 0, 8));
        let north = Mark { at: [4., 6.], sprite: red.clone() };
        let past = Mark { at: [4., 14.], sprite: red };
        let map = Around { ground, marks: vec![north, past], centre: [4., 4.], zoom: 4. };
        let reds = |yaw| {
            let s = map.picture(&hole, yaw);
            let all = s.dots.iter().enumerate().filter(|(_, d)| **d == [255, 0, 0, 255]);
            assert!(s.dots.iter().enumerate().all(|(i, d)| (d[3] == 0) == edge(i)));
            assert_eq!(s.dots[11 * 23 + 11], [255; 4], "the player");
            all.map(|(i, _)| (i % 23, i / 23)).collect::<Vec<_>>()
        };
        assert_eq!(reds(0.), [(11, 3)], "north is up");
        // the camera looks west with a quarter turn, so north is to the right
        assert_eq!(reds(512.), [(19, 11)]);
        let needle = made_sprite(23, 23, (0..23 * 23).map(|i| if i == 11 + 23 * 3 { [255; 4] } else { [0; 4] }).collect());
        let at = |yaw| compass(&needle, &hole, yaw).dots.iter().position(|d| d[3] > 0).unwrap();
        assert_eq!((at(0.), at(512.)), (11 + 23 * 3, 19 + 23 * 11), "the compass turns with it");
    }
}
