//! The game's models: read in its four formats, put together, painted and lit.
//!
//! The formats and the lighting follow rs-map-viewer (see THIRD-PARTY-NOTICES.txt). Coordinates are the
//! game's: 128 to a tile, x east, y down and z north.

use super::bytes::{Bytes, Res, check};
use super::defs::Paint;
use super::quick::Quick;
use std::sync::LazyLock;

/// How a face is lit: smoothly over its corners, or flat.
const FLAT: u8 = 1;
/// Drawn black.
const BLACK: u8 = 3;
/// From this see-through, a face is only there to be clicked, or not at all.
pub const UNSEEN: u8 = 254;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub corners: [u16; 3],
    pub colour: u16,
    pub kind: u8,
    pub priority: u8,
    pub transparency: u8,
    /// which group animations move it by, or -1
    pub label: i16,
    pub texture: i16,
    /// the triangle in `Model::maps` its texture is laid out along, or -1 for itself
    pub map: i16,
}

#[derive(Clone, Default, Debug)]
pub struct Model {
    pub vertices: Vec<[i32; 3]>,
    /// which group animations move each vertex by, or -1
    pub labels: Vec<i16>,
    /// the bones each vertex follows and by how much of 255; empty if the model has none
    pub bones: Vec<Vec<(u8, u8)>>,
    pub faces: Vec<Face>,
    pub maps: Vec<[u16; 3]>,
}

/// Where each part of a model is in its data.
#[derive(Default)]
struct Parts {
    vertices: usize,
    faces: usize,
    maps: usize,
    priority: i32,
    vertex_flags: usize,
    face_flags: Option<usize>,
    order: usize,
    priorities: Option<usize>,
    face_labels: Option<usize>,
    vertex_labels: usize,
    has_vertex_labels: bool,
    has_bones: bool,
    alphas: Option<usize>,
    indices: usize,
    textures: Option<usize>,
    texture_maps: usize,
    colours: usize,
    map_corners: usize,
    axes: [usize; 3],
}

impl Model {
    pub fn read(data: &[u8]) -> Res<Self> {
        let end = data.len();
        check(end >= 18, "a short model")?;
        let format = if data[end - 2] == 255 { data[end - 1] } else { 0 };
        let p = match format {
            253 if end >= 26 => Self::parts(data, format)?,
            // the game has some of these with nothing in them, among the parts of others
            254 | 255 if end >= 23 => Self::parts(data, format)?,
            _ => Self::old_parts(data)?,
        };
        Self::build(data, &p, matches!(format, 253 | 255))
    }

    /// The two formats that keep a texture for each face.
    fn parts(data: &[u8], format: u8) -> Res<Parts> {
        if format == 254 {
            return Self::old_parts_with(data, 23, true);
        }
        let newest = format == 253;
        let mut b = Bytes::from(data, data.len() - if newest { 26 } else { 23 })?;
        let mut p = Parts { vertices: b.u16()? as usize, faces: b.u16()? as usize, maps: b.u8()? as usize, ..Parts::default() };
        let flags = b.u8()? & 1 == 1;
        p.priority = b.u8()?;
        let mut on = || b.u8().map(|v| v == 1);
        let (alphas, face_labels, textures) = (on()?, on()?, on()?);
        p.has_vertex_labels = on()?;
        p.has_bones = newest && on()?;
        let mut size = || b.u16().map(|v| v as usize);
        let axes = [size()?, size()?, size()?];
        let (indices, texture_maps) = (size()?, size()?);
        let labels = if newest { size()? } else { usize::from(p.has_vertex_labels) * p.vertices };

        let simple = data.get(..p.maps).map_or(0, |kinds| kinds.iter().map(|k| usize::from(*k == 0)).sum());
        let mut at = p.maps;
        let mut part = |size: usize| {
            at += size;
            at - size
        };
        let n = p.faces;
        p.vertex_flags = part(p.vertices);
        p.face_flags = flags.then(|| part(n));
        p.order = part(n);
        p.priorities = (p.priority == 255).then(|| part(n));
        p.face_labels = face_labels.then(|| part(n));
        p.vertex_labels = part(labels);
        p.alphas = alphas.then(|| part(n));
        p.indices = part(indices);
        p.textures = textures.then(|| part(n * 2));
        p.texture_maps = part(texture_maps);
        p.colours = part(n * 2);
        p.axes = axes.map(&mut part);
        p.map_corners = part(simple * 6);
        Ok(p)
    }

    fn old_parts(data: &[u8]) -> Res<Parts> {
        Self::old_parts_with(data, 18, false)
    }

    /// The two formats where a face's colour can stand for a texture.
    fn old_parts_with(data: &[u8], tail: usize, newer: bool) -> Res<Parts> {
        check(data.len() >= tail, "a short model")?;
        let mut b = Bytes::from(data, data.len() - tail)?;
        let mut p = Parts { vertices: b.u16()? as usize, faces: b.u16()? as usize, maps: b.u8()? as usize, ..Parts::default() };
        let flags = b.u8()? == 1;
        p.priority = b.u8()?;
        let mut on = || b.u8().map(|v| v == 1);
        let (alphas, face_labels) = (on()?, on()?);
        p.has_vertex_labels = on()?;
        p.has_bones = newer && on()?;
        let mut size = || b.u16().map(|v| v as usize);
        let axes = [size()?, size()?, size()?];
        let indices = size()?;
        let labels = if newer { size()? } else { usize::from(p.has_vertex_labels) * p.vertices };

        let mut at = 0;
        let mut part = |size: usize| {
            at += size;
            at - size
        };
        let n = p.faces;
        p.vertex_flags = part(p.vertices);
        p.order = part(n);
        p.priorities = (p.priority == 255).then(|| part(n));
        p.face_labels = face_labels.then(|| part(n));
        p.face_flags = flags.then(|| part(n));
        p.vertex_labels = part(labels);
        p.alphas = alphas.then(|| part(n));
        p.indices = part(indices);
        p.colours = part(n * 2);
        p.map_corners = part(p.maps * 6);
        p.axes = axes.map(&mut part);
        Ok(p)
    }

    fn build(data: &[u8], p: &Parts, kinds_of_maps: bool) -> Res<Self> {
        let from = |at: usize| Bytes::from(data, at);
        let mut m = Self::default();

        let mut flags = from(p.vertex_flags)?;
        let [mut x, mut y, mut z] = [from(p.axes[0])?, from(p.axes[1])?, from(p.axes[2])?];
        let mut labels = from(p.vertex_labels)?;
        let mut v = [0i32; 3];
        for _ in 0..p.vertices {
            let f = flags.u8()?;
            for (i, axis) in [&mut x, &mut y, &mut z].into_iter().enumerate() {
                if f >> i & 1 == 1 {
                    v[i] += axis.smart()?;
                }
            }
            m.vertices.push(v);
            m.labels.push(if p.has_vertex_labels { labels.u8()? as i16 } else { -1 });
        }
        if p.has_bones {
            let pair = |b: &mut Bytes| Ok((b.u8()? as u8, b.u8()? as u8));
            for _ in 0..p.vertices {
                m.bones.push((0..labels.u8()?).map(|_| pair(&mut labels)).collect::<Res<_>>()?);
            }
        }

        // the kinds of texture triangle other than corners of the model aren't used by the game's own models
        let mut at = from(p.map_corners)?;
        for kind in data.iter().take(p.maps) {
            let simple = !kinds_of_maps || *kind == 0;
            m.maps.push(if simple { [at.u16()? as u16, at.u16()? as u16, at.u16()? as u16] } else { [u16::MAX; 3] });
        }

        let part = |at: Option<usize>| at.map(from).transpose();
        let (mut flags, mut priorities, mut alphas) = (part(p.face_flags)?, part(p.priorities)?, part(p.alphas)?);
        let (mut labels, mut textures) = (part(p.face_labels)?, part(p.textures)?);
        let (mut colours, mut texture_maps) = (from(p.colours)?, from(p.texture_maps)?);
        let (mut order, mut indices) = (from(p.order)?, from(p.indices)?);
        let next = |b: &mut Option<Bytes>, or: i32| b.as_mut().map_or(Ok(or), Bytes::u8);
        let (mut corners, mut last) = ([0i32; 3], 0);
        for _ in 0..p.faces {
            let mut face = Face {
                corners: [0; 3],
                colour: colours.u16()? as u16,
                kind: 0,
                priority: next(&mut priorities, p.priority)? as u8,
                transparency: next(&mut alphas, 0)? as u8,
                label: next(&mut labels, -1)? as i16,
                texture: -1,
                map: -1,
            };
            let flags = next(&mut flags, 0)?;
            if kinds_of_maps {
                face.kind = flags as u8;
                if let Some(t) = &mut textures {
                    face.texture = (t.u16()? - 1) as i16;
                    if face.texture != -1 && p.maps > 0 {
                        face.map = (texture_maps.u8()? - 1) as i16;
                    }
                }
            } else {
                face.kind = (flags & 1) as u8;
                if flags & 2 == 2 {
                    (face.texture, face.colour, face.map) = (face.colour as i16, 127, (flags >> 2) as i16);
                }
            }
            // faces share corners with the one before: which, by how they're joined
            match order.u8()? {
                1 => {
                    corners[0] = last + indices.smart()?;
                    corners[1] = corners[0] + indices.smart()?;
                    corners[2] = corners[1] + indices.smart()?;
                }
                joined @ 2..=4 => {
                    match joined {
                        2 => corners[1] = corners[2],
                        3 => corners[0] = corners[2],
                        _ => corners.swap(0, 1),
                    }
                    corners[2] = last + indices.smart()?;
                }
                _ => {}
            }
            last = corners[2];
            check(corners.iter().all(|c| (0..p.vertices as i32).contains(c)), "a face's corners")?;
            face.corners = corners.map(|c| c as u16);
            let mapped = m.maps.get(face.map as usize).is_some_and(|t| t.iter().all(|c| usize::from(*c) < p.vertices));
            if !mapped {
                face.map = -1;
            }
            m.faces.push(face);
        }
        Ok(m)
    }

    /// Puts models together, with corners that are in the same place made one.
    pub fn merge(parts: &[Self]) -> Self {
        let mut out = Self::default();
        let bones = parts.iter().any(|p| !p.bones.is_empty());
        let mut known: Quick<[i32; 3], u16> = Quick::default();
        for p in parts {
            let mut index = |out: &mut Self, i: u16| {
                let at = usize::from(i);
                *known.entry(p.vertices[at]).or_insert_with(|| {
                    out.vertices.push(p.vertices[at]);
                    out.labels.push(p.labels[at]);
                    if bones {
                        out.bones.push(p.bones.get(at).cloned().unwrap_or_default());
                    }
                    (out.vertices.len() - 1) as u16
                })
            };
            let first = out.maps.len() as i16;
            for f in &p.faces {
                let corners = f.corners.map(|c| index(&mut out, c));
                out.faces.push(Face { corners, map: if f.map < 0 { -1 } else { f.map + first }, ..*f });
            }
            for t in &p.maps {
                let real = t.iter().all(|c| usize::from(*c) < p.vertices.len());
                let t = if real { t.map(|c| index(&mut out, c)) } else { [u16::MAX; 3] };
                out.maps.push(t);
            }
        }
        out
    }

    pub fn paint(&mut self, paint: &Paint) {
        for (from, to) in &paint.colours {
            self.recolour(*from, *to);
        }
        for (from, to) in &paint.textures {
            self.faces.iter_mut().filter(|f| f.texture as u16 == *from).for_each(|f| f.texture = *to as i16);
        }
        if let Some(c) = paint.all {
            self.faces.iter_mut().for_each(|f| f.colour = c);
        }
    }

    pub fn recolour(&mut self, from: u16, to: u16) {
        self.faces.iter_mut().filter(|f| f.colour == from).for_each(|f| f.colour = to);
    }

    /// Changes every vertex.
    pub fn each(&mut self, f: impl Fn([i32; 3]) -> [i32; 3]) {
        self.vertices.iter_mut().for_each(|v| *v = f(*v));
    }

    pub fn mirror(&mut self) {
        self.each(|[x, y, z]| [x, y, -z]);
        self.faces.iter_mut().for_each(|f| f.corners.swap(0, 2));
    }

    pub fn scale(&mut self, by: [i32; 3]) {
        if by != [128; 3] {
            self.each(|v| [v[0] * by[0] / 128, v[1] * by[1] / 128, v[2] * by[2] / 128]);
        }
    }

    pub fn shift(&mut self, by: [i32; 3]) {
        self.each(|v| [v[0] + by[0], v[1] + by[1], v[2] + by[2]]);
    }

    /// Lights the model from a direction. What animations move keeps the light it had.
    pub fn light(self, ambient: i32, contrast: i32, from: [i32; 3]) -> Lit {
        let mut normals = vec![[0i32; 4]; self.vertices.len()];
        let mut flat = vec![[0i32; 3]; self.faces.len()];
        for (f, flat) in self.faces.iter().zip(&mut flat) {
            let [a, b, c] = f.corners.map(|c| self.vertices[usize::from(c)]);
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let cross = |i: usize, j: usize| i64::from(u[i]) * i64::from(v[j]) - i64::from(v[i]) * i64::from(u[j]);
            let mut n = [cross(1, 2), cross(2, 0), cross(0, 1)];
            while n.iter().any(|n| n.abs() > 8192) {
                n = n.map(|n| n >> 1);
            }
            let length = ((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]) as f64).sqrt().max(1.) as i64;
            let n = n.map(|n| (n * 256 / length) as i32);
            if f.kind == 0 {
                for c in f.corners {
                    let sum = &mut normals[usize::from(c)];
                    *sum = [sum[0] + n[0], sum[1] + n[1], sum[2] + n[2], sum[3] + 1];
                }
            }
            *flat = n;
        }
        let length = f64::from(from[0] * from[0] + from[1] * from[1] + from[2] * from[2]).sqrt() as i32;
        let strength = (length * contrast) >> 8;
        let lit = |n: [i32; 3], by: i32| {
            let dot = n[0] * from[0] + n[1] * from[1] + n[2] * from[2];
            ambient + dot / if by == 0 { 1 } else { by }
        };
        let shades = self.faces.iter().zip(&flat).map(|(f, n)| {
            let shade = |light: i32| if f.texture == -1 { dim(f.colour, light) } else { light.clamp(2, 126) as u16 };
            match f.kind {
                _ if f.transparency >= UNSEEN => None,
                0 => Some(f.corners.map(|c| {
                    let [x, y, z, count] = normals[usize::from(c)];
                    shade(lit([x, y, z], strength * count))
                })),
                FLAT => Some([shade(lit(*n, (strength >> 1) + strength)); 3]),
                BLACK if f.texture == -1 => Some([128; 3]),
                _ => None,
            }
        });
        let shades = shades.collect();
        let labelled = |labels: &mut dyn Iterator<Item = i16>| {
            let mut out: Vec<Vec<u16>> = vec![];
            for (i, l) in labels.enumerate() {
                if let Ok(l) = usize::try_from(l) {
                    out.resize_with(out.len().max(l + 1), Vec::new);
                    out[l].push(i as u16);
                }
            }
            out
        };
        let vertex_groups = labelled(&mut self.labels.iter().copied());
        let face_groups = labelled(&mut self.faces.iter().map(|f| f.label));
        Lit { model: self, shades, vertex_groups, face_groups }
    }
}

/// A colour with its lightness changed by a light out of 128.
fn dim(colour: u16, light: i32) -> u16 {
    let lightness = ((i32::from(colour & 127) * light) >> 7).clamp(2, 126);
    (colour & 0xff80) + lightness as u16
}

/// A model that's ready to be drawn or animated.
pub struct Lit {
    pub model: Model,
    /// each face's colours at its corners, or only lightness if it has a texture; `None` isn't drawn
    pub shades: Vec<Option<[u16; 3]>>,
    pub vertex_groups: Vec<Vec<u16>>,
    pub face_groups: Vec<Vec<u16>>,
}

impl Lit {
    /// Where on its texture each corner of a face is.
    pub fn uv(&self, f: &Face) -> [[f32; 2]; 3] {
        let at = |i: u16| self.model.vertices[usize::from(i)].map(|v| v as f32);
        let along = usize::try_from(f.map).ok().and_then(|m| self.model.maps.get(m)).copied().unwrap_or(f.corners);
        on_texture(f.corners.map(at), along.map(at))
    }
}

/// Where on a texture each corner of a triangle is: `along` has its start, and the ends of its two sides.
pub fn on_texture(corners: [[f32; 3]; 3], [o, p, q]: [[f32; 3]; 3]) -> [[f32; 2]; 3] {
    let less = |a: [f32; 3]| [a[0] - o[0], a[1] - o[1], a[2] - o[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (u, v) = (less(p), less(q));
    let (uu, vv, uv) = (dot(u, u), dot(v, v), dot(u, v));
    let det = uu * vv - uv * uv;
    if det.abs() < 0.001 {
        return [[0., 0.], [1., 0.], [0., 1.]];
    }
    corners.map(|c| {
        let d = less(c);
        let (du, dv) = (dot(d, u), dot(d, v));
        [(du * vv - dv * uv) / det, (dv * uu - du * uv) / det]
    })
}

/// The game's colours: six bits of hue, three of saturation and seven of lightness.
pub fn rgb(colour: u16) -> [u8; 3] {
    static ALL: LazyLock<Vec<[u8; 3]>> = LazyLock::new(|| (0..=u16::MAX).map(mixed).collect());
    ALL[usize::from(colour)]
}

fn mixed(colour: u16) -> [u8; 3] {
    let hue = (f32::from(colour >> 10) + 0.5) * 6. / 64.;
    let saturation = (f32::from(colour >> 7 & 7) + 0.5) / 8.;
    let light = f32::from(colour & 127) / 128.;
    let c = (1. - (2. * light - 1.).abs()) * saturation;
    let x = c * (1. - (hue % 2. - 1.).abs());
    let (r, g, b) = match hue as u8 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    [r, g, b].map(|v| (255. * (v + light - c / 2.)).clamp(0., 255.) as u8)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A model of two faces that share a side, in the oldest format.
    pub fn square() -> Vec<u8> {
        let mut d = vec![0, 1, 4, 1]; // which axes each vertex moves along
        d.extend([1, 2]); // how the faces are joined
        d.extend([7, 8]); // labels of the vertices' groups come after the face labels
        d.extend([1, 1, 2, 2]);
        d.extend([64, 65, 65, 65]); // corners: 0, 1, 2, then 3
        d.extend([0x12, 0x34, 0x12, 0x40]); // colours
        d.extend([64 + 50, 64 - 50]); // x of vertices 1 and 3
        d.push(64 + 50); // z of vertex 2
        d.extend([0, 4, 0, 2, 0, 0, 3, 0, 1, 1, 0, 2, 0, 0, 0, 1, 0, 4]);
        d
    }

    #[test]
    fn reads_the_oldest_format() {
        let m = Model::read(&square()).unwrap();
        assert_eq!(m.vertices, [[0, 0, 0], [50, 0, 0], [50, 0, 50], [0, 0, 50]]);
        assert_eq!(m.labels, [1, 1, 2, 2]);
        assert_eq!(m.faces.iter().map(|f| f.corners).collect::<Vec<_>>(), [[0, 1, 2], [0, 2, 3]]);
        assert_eq!((m.faces[0].colour, m.faces[1].label, m.faces[0].priority), (0x1234, 8, 3));
    }

    #[test]
    fn damaged_models_never_panic() {
        let whole = square();
        for i in 0..whole.len() {
            for v in [0, 1, 127, 255] {
                let mut d = whole.clone();
                d[i] = v;
                if let Ok(m) = Model::read(&d) {
                    let lit = m.light(64, 768, [-50, -10, -50]);
                    for f in &lit.model.faces {
                        let _ = lit.uv(f);
                    }
                }
            }
            let _ = Model::read(&whole[i..]);
        }
        for format in [253, 254, 255] {
            let mut d = vec![1; 60];
            d.extend([255, format]);
            let _ = Model::read(&d);
        }
    }

    #[test]
    fn merging_joins_corners_and_keeps_faces() {
        let a = Model::read(&square()).unwrap();
        let mut b = a.clone();
        b.shift([50, 0, 0]);
        let m = Model::merge(&[a, b]);
        assert_eq!((m.vertices.len(), m.faces.len()), (6, 4), "a side of two corners is shared");
        assert_eq!(m.faces[2].corners.map(|c| m.vertices[usize::from(c)]), [[50, 0, 0], [100, 0, 0], [100, 0, 50]]);
    }

    #[test]
    fn faces_towards_the_light_are_brighter() {
        let light = |up: bool| {
            let mut m = Model::read(&square()).unwrap();
            if up {
                m.faces.iter_mut().for_each(|f| f.corners.swap(0, 2));
            }
            m.light(64, 768, [-50, -10, -50]).shades[0].unwrap()[0] & 127
        };
        assert_ne!(light(true), light(false));
    }

    #[test]
    fn colours_match_their_hue() {
        assert_eq!(rgb(0), [0, 0, 0]);
        let [r, g, b] = rgb(7 << 7 | 64);
        assert!(r > 200 && g < 40 && b < 40, "{r} {g} {b}");
        let [r, g, b] = rgb(21 << 10 | 7 << 7 | 64);
        assert!(g > 200 && r < 60 && b < 60, "{r} {g} {b}");
    }
}
