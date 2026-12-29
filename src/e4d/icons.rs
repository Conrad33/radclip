//! Pictures of items as they are in an inventory: their models, drawn dot by dot as the game does.
//! Follows embertide-blender's ItemIcons.ts and drawModel.ts (see THIRD-PARTY-NOTICES.txt).

use super::anim::sine;
use super::assets::{SIDE, Texture, Thing};
use super::defs::ItemDef;
use super::model::rgb;
use super::scene::painter;
use std::collections::HashMap;
use std::sync::Arc;

pub const WIDTH: usize = 36;
pub const HEIGHT: usize = 32;
/// Where the middle of the model is, from the left and the top.
const MIDDLE: i32 = 16;
/// Dots that something takes up at a distance as long as itself.
const SCALE: i64 = 512;
/// What's nearer isn't drawn.
const NEAR: i64 = 50;
/// Of a corner of a face with a texture.
const FULL_LIGHT: f32 = 126.;
/// To the lower right of an item.
const SHADOW: [u8; 4] = [0x30, 0x20, 0x20, 255];

pub type Dots = Vec<[u8; 4]>;

/// How an item is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Style {
    /// as in an inventory: with an outline and a shadow
    Usual,
    /// smaller, on the paper of a note
    Noted,
    /// behind a placeholder: only the item
    Bare,
}

fn turn(x: i64, y: i64, angle: i32) -> (i64, i64) {
    let (sin, cos) = sine(angle);
    ((y * sin + x * cos) >> 16, (y * cos - x * sin) >> 16)
}

/// Draws an item's model. `look` says how it's held.
pub fn model(thing: &Thing, look: &ItemDef, style: Style, textures: &HashMap<i16, Arc<Texture>>) -> Dots {
    let mut out = vec![[0; 4]; WIDTH * HEIGHT];
    let m = &thing.lit.model;
    let zoom = if style == Style::Noted { i64::from(look.zoom) * 3 / 2 } else { i64::from(look.zoom) };
    let tall = m.vertices.iter().map(|v| -v[1]).max().unwrap_or(0).max(0);
    let (sin, cos) = sine(look.turned[0]);
    let below = ((zoom * sin) >> 16) + i64::from(look.moved[1] + (tall >> 1));
    let away = ((zoom * cos) >> 16) + i64::from(look.moved[1]);
    let corners: Vec<(i32, i32, i64)> = m
        .vertices
        .iter()
        .map(|v| {
            let [x, y, z] = v.map(i64::from);
            let (x, y) = turn(x, y, look.turned[2]);
            let (x, z) = turn(x, z, look.turned[1]);
            let (down, depth) = turn(y + below, z + away, -look.turned[0]);
            if depth <= NEAR {
                return (0, 0, 0);
            }
            let across = (x + i64::from(look.moved[0])) * SCALE / depth;
            (across as i32 + MIDDLE, (down * SCALE / depth) as i32 + MIDDLE, depth)
        })
        .collect();
    let (mut all, mut order, mut far) = (vec![], vec![], vec![]);
    for (f, shades) in m.faces.iter().zip(&thing.lit.shades) {
        let Some(shades) = shades else { continue };
        let c = f.corners.map(|i| corners[usize::from(i)]);
        if c.iter().all(|c| c.2 > NEAR) && area(c) > 0 {
            order.push(f.priority);
            far.push((c.iter().map(|c| c.2).sum::<i64>() / 3) as f32);
            all.push((f, shades, c));
        }
    }
    for i in painter(&order, &far) {
        let (f, shades, c) = all[i as usize];
        let light = shades.map(f32::from);
        let opacity = 255 - f.transparency;
        if f.texture < 0 {
            fill(&mut out, c, opacity, |p| Some(rgb(mix(light, p) as u16).map(brighter)));
        } else if let Some(t) = textures.get(&f.texture) {
            let uv = thing.lit.uv(f);
            fill(&mut out, c, opacity, |p| {
                // straight lines in the texture stay straight when seen from the side
                let near: [f32; 3] = std::array::from_fn(|i| p[i] / c[i].2 as f32);
                let whole: f32 = near.iter().sum();
                let at = |k: usize| ((mix(uv.map(|c| c[k]), near) / whole).rem_euclid(1.) * SIDE as f32) as usize % SIDE;
                let [r, g, b, a] = t.pixels[at(1) * SIDE + at(0)];
                let light = (mix(light, p) / FULL_LIGHT).min(1.);
                (a > 0).then(|| [r, g, b].map(|c| (f32::from(brighter(c)) * light) as u8))
            });
        }
    }
    out
}

/// The game's own setting for how bright models are.
fn brighter(c: u8) -> u8 {
    (255. * (f32::from(c) / 255.).powf(0.8)) as u8
}

fn mix(v: [f32; 3], parts: [f32; 3]) -> f32 {
    v[0] * parts[0] + v[1] * parts[1] + v[2] * parts[2]
}

/// Twice a triangle's area, above 0 for one with its front to the camera.
fn area([a, b, c]: [(i32, i32, i64); 3]) -> i64 {
    let of = |p: i32, q: i32| i64::from(p) - i64::from(q);
    of(a.0, b.0) * of(c.1, b.1) - of(a.1, b.1) * of(c.0, b.0)
}

/// Fills a triangle, with a colour by how much of each corner is in it.
fn fill(out: &mut Dots, c: [(i32, i32, i64); 3], opacity: u8, colour: impl Fn([f32; 3]) -> Option<[u8; 3]>) {
    let whole = area(c) as f64;
    let side = |a: usize, b: usize, x: i32, y: i32| {
        let (right, down) = (f64::from(c[b].0) - f64::from(c[a].0), f64::from(c[b].1) - f64::from(c[a].1));
        let far = (f64::from(x) + 0.5 - f64::from(c[a].0)) * down - (f64::from(y) + 0.5 - f64::from(c[a].1)) * right;
        // what's on the line between two is only in one of them
        (far > 0. || far == 0. && (down > 0. || down == 0. && right > 0.)).then_some((far / whole) as f32)
    };
    let range = |v: [i32; 3], most: usize| {
        let (from, to) = (v.iter().min().copied().unwrap_or(0), v.iter().max().copied().unwrap_or(0));
        from.clamp(0, most as i32)..to.clamp(0, most as i32)
    };
    for y in range(c.map(|c| c.1), HEIGHT) {
        for x in range(c.map(|c| c.0), WIDTH) {
            let (Some(p), Some(q), Some(r)) = (side(1, 2, x, y), side(2, 0, x, y), side(0, 1, x, y)) else { continue };
            if let Some(new) = colour([p, q, r]) {
                let dot = &mut out[y as usize * WIDTH + x as usize];
                let front = f32::from(opacity) / 255.;
                let back = f32::from(dot[3]) / 255. * (1. - front);
                let total = (front + back).max(1e-6);
                let blend = |i: usize| ((f32::from(new[i]) * front + f32::from(dot[i]) * back) / total).round() as u8;
                *dot = [blend(0), blend(1), blend(2), (total * 255.).round() as u8];
            }
        }
    }
}

/// Puts the outline and the shadow round an item.
pub fn finish(dots: &Dots, style: Style) -> Dots {
    if style == Style::Bare {
        return dots.clone();
    }
    let solid = |d: &Dots, x: i32, y: i32| {
        let inside = (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y);
        inside && d[y as usize * WIDTH + x as usize][3] > 0
    };
    let each = |d: &Dots, near: &[(i32, i32)], colour: [u8; 4]| -> Dots {
        let place = |i: usize| ((i % WIDTH) as i32, (i / WIDTH) as i32);
        let one = |(i, dot): (usize, &[u8; 4])| {
            let (x, y) = place(i);
            if dot[3] == 0 && near.iter().any(|n| solid(d, x + n.0, y + n.1)) { colour } else { *dot }
        };
        d.iter().enumerate().map(one).collect()
    };
    let outlined = each(dots, &[(-1, 0), (1, 0), (0, -1), (0, 1)], [0, 0, 1, 255]);
    if style == Style::Noted { outlined } else { each(&outlined, &[(-1, -1)], SHADOW) }
}

/// Puts one in front of another.
pub fn cover(behind: &Dots, front: &Dots) -> Dots {
    behind.iter().zip(front).map(|(b, f)| if f[3] > 0 { *f } else { *b }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_fills_its_own_dots_once() {
        let mut out = vec![[0; 4]; WIDTH * HEIGHT];
        let (a, b, c, d) = ((2, 2, 100), (2, 6, 100), (6, 6, 100), (6, 2, 100));
        assert!(area([a, c, b]) < 0 || area([a, b, c]) < 0);
        for t in [[a, b, c], [a, c, d]] {
            let t = if area(t) > 0 { t } else { [t[0], t[2], t[1]] };
            fill(&mut out, t, 128, |p| {
                assert!((p.iter().sum::<f32>() - 1.).abs() < 1e-4);
                Some([200, 0, 0])
            });
        }
        let filled: Vec<_> = out.iter().filter(|d| d[3] > 0).collect();
        assert!(filled.len() == 16 && filled.iter().all(|d| **d == [200, 0, 0, 128]), "{filled:?}");
    }

    #[test]
    fn items_get_an_outline_and_a_shadow() {
        let mut d = vec![[0; 4]; WIDTH * HEIGHT];
        d[5 * WIDTH + 5] = [9, 9, 9, 255];
        let at = |d: &Dots, x: usize, y: usize| d[y * WIDTH + x];
        let u = finish(&d, Style::Usual);
        assert_eq!([at(&u, 5, 5), at(&u, 4, 5), at(&u, 6, 6), at(&u, 4, 4)], [[9, 9, 9, 255], [0, 0, 1, 255], SHADOW, [0; 4]]);
        assert_eq!(at(&finish(&d, Style::Noted), 6, 6), [0; 4]);
        assert_eq!(finish(&d, Style::Bare), d);
        assert_eq!(cover(&u, &d), u);
    }
}
