//! Moves models: animations made of frames that move groups of vertices, and ones made of curves that
//! move bones.
//!
//! Follows rs-map-viewer and, for when each frame shows, 3D Recorder (see THIRD-PARTY-NOTICES.txt).

use super::bytes::{Bad, Bytes, Res, check};
use super::cache::{BASES, CURVES, Cache, FRAMES, Got, here};
use super::defs::Sequence;
use super::model::Lit;
use std::collections::HashMap;
use std::sync::Arc;

/// What a frame does to a group.
const ORIGIN: u8 = 0;
const MOVE: u8 = 1;
const TURN: u8 = 2;
const SCALE: u8 = 3;
const FADE: u8 = 5;

/// The groups an animation's frames move, and its bones.
pub struct Base {
    kinds: Vec<u8>,
    labels: Vec<Vec<u8>>,
    bones: Vec<Bone>,
    /// the bones' numbers, each after the one it hangs from
    order: Vec<usize>,
}

type Mat = [f32; 16];

struct Bone {
    parent: Option<usize>,
    /// for each pose the bones can start from: where it is from its parent, and undoing where it is
    poses: Vec<Pose>,
}

struct Pose {
    turn: [f32; 3],
    shift: [f32; 3],
    scale: [f32; 3],
    undo: Mat,
}

pub struct Frame {
    base: Arc<Base>,
    /// the group, the group whose middle to turn around first, and by how much
    steps: Vec<(u8, Option<u8>, [i32; 3])>,
}

pub struct Curves {
    base: Arc<Base>,
    pose: usize,
    /// by bone: turns, places and scales along each axis
    bones: HashMap<usize, [Option<Curve>; 9]>,
    fades: HashMap<usize, Curve>,
}

struct Curve {
    /// whether the points' sides are weighted
    weighted: bool,
    points: Vec<Point>,
}

/// A time and a value, and the slopes before and after as steps along both.
struct Point {
    t: f32,
    v: f32,
    before: [f32; 2],
    after: [f32; 2],
}

fn multiply(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}

const SAME: Mat = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];

/// Undoes a matrix that turns, scales and moves.
fn invert(m: &Mat) -> Option<Mat> {
    let c = |i: usize, j: usize, k: usize, l: usize| m[i] * m[j] - m[k] * m[l];
    let adj = [
        c(5, 10, 6, 9),
        c(2, 9, 1, 10),
        c(1, 6, 2, 5),
        c(6, 8, 4, 10),
        c(0, 10, 2, 8),
        c(2, 4, 0, 6),
        c(4, 9, 5, 8),
        c(1, 8, 0, 9),
        c(0, 5, 1, 4),
    ];
    let det = m[0] * adj[0] + m[4] * adj[1] + m[8] * adj[2];
    if det == 0. || !det.is_finite() {
        return None;
    }
    let mut out = SAME;
    for col in 0..3 {
        for row in 0..3 {
            out[col * 4 + row] = adj[col * 3 + row] / det;
        }
    }
    for row in 0..3 {
        out[12 + row] = -(0..3).map(|k| out[k * 4 + row] * m[12 + k]).sum::<f32>();
    }
    Some(out)
}

impl Base {
    fn read(data: &[u8]) -> Res<Self> {
        let mut b = Bytes::new(data);
        let n = b.u8()? as usize;
        let kinds = b.take(n)?.iter().map(|k| if *k == 6 { TURN } else { *k }).collect();
        let sizes = b.take(n)?;
        let labels = sizes.iter().map(|s| b.take(usize::from(*s)).map(<[u8]>::to_vec)).collect::<Res<_>>()?;
        let mut base = Self { kinds, labels, bones: vec![], order: vec![] };
        if b.left() > 0 {
            let count = b.u16()? as usize;
            if count > 0 {
                base.read_bones(&mut b, count)?;
            }
        }
        Ok(base)
    }

    fn read_bones(&mut self, b: &mut Bytes, count: usize) -> Res<()> {
        let poses = b.u8()? as usize;
        check(count * (2 + poses * 76) <= b.left(), "an animation's bones")?;
        let mut locals: Vec<Vec<Mat>> = vec![];
        let mut parents = vec![];
        for _ in 0..count {
            let parent = match b.i16()? {
                -1 => None,
                p => Some(usize::try_from(p).ok().filter(|p| *p < count).ok_or(Bad("a bone's parent"))?),
            };
            parents.push(parent);
            let mut each = vec![];
            for _ in 0..poses {
                let mut m = SAME;
                for v in &mut m {
                    *v = b.f32()?;
                }
                b.skip(12)?;
                each.push(m);
            }
            locals.push(each);
        }
        self.order = parents_first(&parents)?;
        // where each bone is, for each pose
        let mut wholes: Vec<Vec<Mat>> = vec![vec![]; count];
        for i in &self.order {
            let from = parents[*i].map(|p| &wholes[p]);
            wholes[*i] = locals[*i].iter().enumerate().map(|(p, m)| from.map_or(*m, |f| multiply(&f[p], m))).collect();
        }
        for ((parent, each), wholes) in parents.into_iter().zip(&locals).zip(&wholes) {
            let poses = each.iter().zip(wholes).map(|(local, whole)| {
                let length = |c: usize| (local[c].powi(2) + local[c + 1].powi(2) + local[c + 2].powi(2)).sqrt();
                Pose {
                    turn: turned(&invert(local).unwrap_or(SAME)),
                    shift: [local[12], local[13], local[14]],
                    scale: [length(0), length(4), length(8)],
                    undo: invert(whole).unwrap_or(SAME),
                }
            });
            self.bones.push(Bone { parent, poses: poses.collect() });
        }
        Ok(())
    }
}

/// Bones' numbers with each after the one it hangs from, which the game lists in any order.
fn parents_first(parents: &[Option<usize>]) -> Res<Vec<usize>> {
    let mut order = Vec::with_capacity(parents.len());
    let mut placed = vec![false; parents.len()];
    for i in 0..parents.len() {
        // up to one that's placed, or that hangs from none
        let (from, mut next) = (order.len(), Some(i));
        while let Some(b) = next.filter(|b| !placed[*b]) {
            check(order.len() < parents.len(), "bones that hang from each other")?;
            order.push(b);
            next = parents[b];
        }
        order[from..].reverse();
        order[from..].iter().for_each(|b| placed[*b] = true);
    }
    Ok(order)
}

/// The turns around x, y and z in a matrix.
fn turned(m: &Mat) -> [f32; 3] {
    let x = -m[6].clamp(-1., 1.).asin();
    if x.cos().abs() > 0.005 {
        [x, m[2].atan2(m[10]), m[4].atan2(m[5])]
    } else {
        let y = m[1].atan2(m[0]);
        [x, if m[6] < 0. { y } else { -y }, 0.]
    }
}

/// Turns around z, then x, then y, scales, and moves.
fn place(turn: [f32; 3], shift: [f32; 3], scale: [f32; 3]) -> Mat {
    let around = |axis: usize| {
        let (s, c) = turn[axis].sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut m = SAME;
        m[a * 4 + a] = c;
        m[a * 4 + b] = s;
        m[b * 4 + a] = -s;
        m[b * 4 + b] = c;
        m
    };
    let mut m = multiply(&around(1), &multiply(&around(0), &around(2)));
    for col in 0..3 {
        for row in 0..3 {
            m[col * 4 + row] *= scale[row];
        }
    }
    m[12..15].copy_from_slice(&shift);
    m
}

impl Frame {
    fn read(data: &[u8], base: Arc<Base>) -> Res<Self> {
        let mut flags = Bytes::new(data);
        flags.skip(2)?;
        let n = flags.u8()? as usize;
        check(n <= base.kinds.len(), "a frame's groups")?;
        let mut values = Bytes::from(data, 3 + n)?;
        let mut steps = vec![];
        let (mut origin, mut used) = (None, None);
        for (i, kind) in base.kinds.iter().copied().enumerate().take(n) {
            if kind == ORIGIN {
                origin = Some(i as u8);
            }
            let f = flags.u8()?;
            if f == 0 {
                continue;
            }
            if kind == ORIGIN {
                used = Some(i as u8);
            }
            let mut by = [if kind == SCALE || kind == 10 { 128 } else { 0 }; 3];
            for (axis, v) in by.iter_mut().enumerate() {
                if f >> axis & 1 == 1 {
                    *v = values.smart()?;
                }
            }
            let mut around = None;
            if matches!(kind, MOVE | TURN | SCALE) && origin > used {
                (around, used) = (origin, origin);
            }
            steps.push((i as u8, around, by));
        }
        Ok(Self { base, steps })
    }
}

impl Curve {
    fn read(b: &mut Bytes) -> Res<Self> {
        let n = b.u16()? as usize;
        b.skip(3)?; // what for, and how it goes on before and after: the game leaves those out
        let weighted = b.u8()? != 0;
        check(n * 22 <= b.left(), "a curve's points")?;
        let point = |b: &mut Bytes| {
            let t = b.i16()? as f32;
            Ok(Point { t, v: b.f32()?, before: [b.f32()?, b.f32()?], after: [b.f32()?, b.f32()?] })
        };
        Ok(Self { weighted, points: (0..n).map(|_| point(b)).collect::<Res<_>>()? })
    }

    fn at(&self, t: f32) -> f32 {
        let i = self.points.partition_point(|p| p.t <= t);
        let Some(p) = i.checked_sub(1).map(|i| &self.points[i]) else { return 0. };
        let Some(next) = self.points.get(i) else { return if p.t == t { p.v } else { 0. } };
        if p.after == [0.; 2] {
            return p.v;
        }
        if p.after == [f32::MAX; 2] {
            return if p.t == t { p.v } else { next.v };
        }
        let (dt, dv) = (next.t - p.t, next.v - p.v);
        if !self.weighted {
            let slope = |[t, v]: [f32; 2]| if t == 0. { 0. } else { v / t };
            let (a, b) = (slope(p.after) * dt, slope(next.before) * dt);
            let u = (t - p.t) / dt;
            return p.v + u * (a + u * ((3. * dv - 2. * a - b) + u * (a + b - 2. * dv)));
        }
        // a Bézier curve: find where along it the time is, as time only goes on
        let bezier = |s: f32, a: f32, b: f32, end: f32| {
            let r = 1. - s;
            3. * r * r * s * a + 3. * r * s * s * b + s * s * s * end
        };
        let (mut a, mut b) = ([p.after[0] / 3. / dt, p.after[1] / 3.], [1. - next.before[0] / 3. / dt, dv - next.before[1] / 3.]);
        if a[0] > 1. {
            a = [1., a[1] / a[0]];
        }
        if b[0] < 0. {
            b = [0., dv - (dv - b[1]) / (1. - b[0])];
        }
        let u = (t - p.t) / dt;
        let (mut low, mut high) = (0., 1.);
        for _ in 0..20 {
            let middle = f32::midpoint(low, high);
            if bezier(middle, a[0], b[0], 1.) < u { low = middle } else { high = middle }
        }
        p.v + bezier(f32::midpoint(low, high), a[1], b[1], dv)
    }
}

impl Curves {
    fn read(data: &[u8], base: Arc<Base>) -> Res<Self> {
        let mut b = Bytes::new(data);
        b.skip(7)?; // the version, the base, and the times it's for
        let pose = b.u8()? as usize;
        let mut out = Self { base, pose, bones: HashMap::new(), fades: HashMap::new() };
        for _ in 0..b.u16()? {
            let (what, at, axis) = (b.u8()?, b.smart()?, b.u8()?);
            let curve = Curve::read(&mut b)?;
            let Ok(at) = usize::try_from(at) else { continue };
            match (what, axis) {
                (1, 1..=9) => out.bones.entry(at).or_default()[axis as usize - 1] = Some(curve),
                (4, _) => _ = out.fades.insert(at, curve),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Where a bone's curves put it from its parent.
    fn bone(&self, i: usize, bone: &Bone, t: f32) -> Mat {
        let Some(p) = bone.poses.get(self.pose) else { return SAME };
        let curves = self.bones.get(&i);
        let value = |k: usize, or: f32| curves.and_then(|c| c[k].as_ref()).map_or(or, |c| c.at(t));
        let three = |k: usize, or: [f32; 3]| [value(k, or[0]), value(k + 1, or[1]), value(k + 2, or[2])];
        place(three(0, p.turn), three(3, p.shift), three(6, p.scale))
    }
}

/// An animation that's ready to move a model.
#[derive(Clone)]
pub enum Moves {
    Frames(Vec<Arc<Frame>>),
    Curves(Arc<Curves>),
}

/// The parts of animations that have been read.
#[derive(Default)]
pub struct Library {
    bases: HashMap<u32, Got<Arc<Base>>>,
    sets: HashMap<u32, Got<Moves>>,
}

impl Library {
    fn base(&mut self, cache: &Cache, id: u32) -> Got<Arc<Base>> {
        if let Some(b) = self.bases.get(&id) {
            return b.clone();
        }
        let got = cache.group(BASES, id).then(|g| {
            let first = g.numbers().min().and_then(|n| g.file(n));
            Got::from(first.ok_or(Bad("no base")).and_then(Base::read).map(Arc::new))
        });
        if !matches!(got, Got::Later) {
            self.bases.insert(id, got.clone());
        }
        got
    }

    /// What an animation needs. `id` is the sequence's own number.
    pub fn moves(&mut self, cache: &Cache, id: u32, s: &Sequence) -> Got<Moves> {
        if let Some(m) = self.sets.get(&id) {
            return m.clone();
        }
        let got = self.load(cache, s);
        if !matches!(got, Got::Later) {
            self.sets.insert(id, got.clone());
        }
        got
    }

    fn load(&mut self, cache: &Cache, s: &Sequence) -> Got<Moves> {
        let mut file = |archive: u8, id: u32, base_at: usize| {
            let group = here!(cache.group(archive, id >> 16));
            let Some(data) = group.file(id & 0xffff) else { return Got::Never };
            let base = here!(Got::from(Bytes::from(data, base_at).and_then(|mut b| b.u16())));
            Got::Here((data.to_vec(), here!(self.base(cache, base as u32))))
        };
        if let Some(id) = s.curves {
            let (data, base) = here!(file(CURVES, id, 1));
            return Got::from(Curves::read(&data, base).map(|c| Moves::Curves(Arc::new(c))));
        }
        // all of them are asked for, so they come together, and what they move too
        let all: Vec<_> = s.frames.iter().map(|id| file(FRAMES, *id, 0)).collect();
        let mut frames = vec![];
        for got in all {
            let (data, base) = here!(got);
            frames.push(here!(Got::from(Frame::read(&data, base).map(Arc::new))));
        }
        Got::Here(Moves::Frames(frames))
    }
}

/// Which frame shows when `ran` seconds have passed since `start` did, going back to repeat. `None` once
/// one that doesn't repeat is over.
pub fn frame_at(s: &Sequence, start: i32, ran: f64, repeat: bool) -> Option<usize> {
    let ticks = (ran * 50. + 1e-7).clamp(0., 1e12) as i64;
    let first_again = |n: i64| if s.step > 0 && i64::from(s.step) <= n { n - i64::from(s.step) } else { 0 };
    if s.curves.is_some() {
        let n = i64::from(s.end - s.start);
        if n <= 0 {
            return Some(0);
        }
        let at = i64::from(start).clamp(0, n - 1) + ticks;
        let back = first_again(n);
        return match at {
            _ if at < n => Some(at as usize),
            _ if !repeat => None,
            _ => Some((back + (at - n) % (n - back)) as usize),
        };
    }
    let n = s.lengths.len();
    if n == 0 || s.lengths.iter().any(|l| *l <= 0) {
        return Some(0);
    }
    let start = (start.max(0) as usize).min(n - 1);
    let total = |from: usize| s.lengths[from..].iter().map(|l| i64::from(*l)).sum::<i64>();
    let (mut from, mut left) = (start, ticks);
    if left > total(start) {
        if !repeat {
            return None;
        }
        from = first_again(n as i64) as usize;
        left = 1 + (left - total(start) - 1) % total(from);
    }
    for (i, l) in s.lengths.iter().enumerate().skip(from) {
        if left <= i64::from(*l) {
            return Some(i);
        }
        left -= i64::from(*l);
    }
    Some(n - 1)
}

/// An animation at one of its frames.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub sequence: &'a Sequence,
    pub moves: &'a Moves,
    pub frame: usize,
}

/// A model's vertices and how see-through its faces are, moved by an animation.
#[derive(Default)]
pub struct Posed {
    pub vertices: Vec<[i32; 3]>,
    pub transparency: Vec<u8>,
}

/// Moves a model, from `vertices`, by what someone is doing, over how they stand or walk where that's left
/// to it.
pub fn pose(lit: &Lit, vertices: Vec<[i32; 3]>, action: Option<At>, movement: Option<At>) -> Posed {
    let mut p = Posed { vertices, transparency: lit.model.faces.iter().map(|f| f.transparency).collect() };
    let all = |_: usize| true;
    match (action, movement) {
        (Some(a), Some(m)) => match (a.moves, m.moves) {
            (Moves::Frames(fa), Moves::Frames(fm)) if !a.sequence.left_out.is_empty() => {
                let left = |g: usize| a.sequence.left_out.contains(&(g as u8));
                p.frame(lit, fa.get(a.frame), |g| !left(g));
                p.frame(lit, fm.get(m.frame), left);
            }
            (Moves::Curves(ca), Moves::Curves(cm)) if !a.sequence.curves_left_out.is_empty() => {
                let left = |b: usize| a.sequence.curves_left_out.contains(&(b as u8));
                p.curves(lit, (ca, a), Some((cm, m)), left);
            }
            _ => p.one(lit, a, all),
        },
        (Some(a), None) | (None, Some(a)) => p.one(lit, a, all),
        (None, None) => {}
    }
    p
}

pub fn sine(angle: i32) -> (i64, i64) {
    let a = f64::from(angle) * std::f64::consts::PI / 1024.;
    ((65536. * a.sin()) as i64, (65536. * a.cos()) as i64)
}

impl Posed {
    fn one(&mut self, lit: &Lit, at: At, keep: impl Fn(usize) -> bool) {
        match at.moves {
            Moves::Frames(f) => self.frame(lit, f.get(at.frame), keep),
            Moves::Curves(c) => self.curves(lit, (c, at), None, |_| false),
        }
    }

    /// Applies a frame's steps to the groups `keep` allows.
    fn frame(&mut self, lit: &Lit, frame: Option<&Arc<Frame>>, keep: impl Fn(usize) -> bool) {
        let Some(frame) = frame else { return };
        let base = &frame.base;
        let mut origin = [0i32; 3];
        let vertices = |g: u8| base.labels[usize::from(g)].iter().filter_map(|l| lit.vertex_groups.get(usize::from(*l))).flatten();
        for (g, around, by) in &frame.steps {
            let kind = base.kinds[usize::from(*g)];
            if kind != ORIGIN && !keep(usize::from(*g)) {
                continue;
            }
            let middle = |v: &[[i32; 3]], g: u8, by: [i32; 3]| {
                let (mut sum, mut n) = ([0i32; 3], 0);
                for i in vertices(g) {
                    let v = v[usize::from(*i)];
                    sum = [sum[0].wrapping_add(v[0]), sum[1].wrapping_add(v[1]), sum[2].wrapping_add(v[2])];
                    n += 1;
                }
                let n = n.max(1);
                [by[0] + sum[0] / n, by[1] + sum[1] / n, by[2] + sum[2] / n]
            };
            if let Some(a) = around {
                origin = middle(&self.vertices, *a, [0; 3]);
            }
            match kind {
                ORIGIN => origin = middle(&self.vertices, *g, *by),
                MOVE => {
                    for i in vertices(*g) {
                        let v = &mut self.vertices[usize::from(*i)];
                        *v = [v[0] + by[0], v[1] + by[1], v[2] + by[2]];
                    }
                }
                TURN => {
                    let [x, y, z] = by.map(|a| sine((a & 255) * 8));
                    for i in vertices(*g) {
                        let v = &mut self.vertices[usize::from(*i)];
                        let mut p: [i64; 3] = std::array::from_fn(|k| i64::from(v[k] - origin[k]));
                        let mut turn = |a: usize, b: usize, (sin, cos): (i64, i64)| {
                            (p[a], p[b]) = ((sin * p[b] + cos * p[a]) >> 16, (cos * p[b] - sin * p[a]) >> 16);
                        };
                        turn(0, 1, z);
                        turn(2, 1, x);
                        turn(0, 2, y);
                        *v = std::array::from_fn(|k| p[k] as i32 + origin[k]);
                    }
                }
                SCALE => {
                    for i in vertices(*g) {
                        let v = &mut self.vertices[usize::from(*i)];
                        *v = std::array::from_fn(|k| by[k].wrapping_mul(v[k] - origin[k]) / 128 + origin[k]);
                    }
                }
                FADE => {
                    let faces = base.labels[usize::from(*g)].iter().filter_map(|l| lit.face_groups.get(usize::from(*l)));
                    for f in faces.flatten() {
                        let a = &mut self.transparency[usize::from(*f)];
                        *a = (i32::from(*a) + by[0] * 8).clamp(0, 255) as u8;
                    }
                }
                _ => {}
            }
        }
    }

    /// Moves bones by an animation's curves, or by the other's for the bones that are `left` to it.
    fn curves(&mut self, lit: &Lit, (c, at): (&Curves, At), other: Option<(&Curves, At)>, left: impl Fn(usize) -> bool) {
        let time = |a: At| (a.sequence.start + a.frame as i32) as f32;
        let mut whole = vec![SAME; c.base.bones.len()];
        let mut moved = whole.clone();
        for i in c.base.order.iter().copied() {
            let bone = &c.base.bones[i];
            let local = match other {
                Some((o, oat)) if left(i) => o.bone(i, bone, time(oat)),
                _ => c.bone(i, bone, time(at)),
            };
            whole[i] = bone.parent.map_or(local, |p| multiply(&whole[p], &local));
            moved[i] = multiply(&whole[i], bone.poses.get(c.pose).map_or(&SAME, |p| &p.undo));
        }
        for (v, bones) in self.vertices.iter_mut().zip(&lit.model.bones).filter(|(_, b)| !b.is_empty()) {
            // bones have y up and z the other way
            let p = [v[0] as f32, -v[1] as f32, -v[2] as f32, 1.];
            let mut out = [0f32; 3];
            for (b, weight) in bones {
                let Some(m) = moved.get(usize::from(*b)) else { continue };
                for (k, out) in out.iter_mut().enumerate() {
                    *out += (0..4).map(|c| m[c * 4 + k] * p[c]).sum::<f32>() * f32::from(*weight) / 255.;
                }
            }
            *v = [out[0].round() as i32, -out[1].round() as i32, -out[2].round() as i32];
        }
        for (g, curve) in c.fades.iter().filter(|(g, _)| c.base.kinds.get(**g) == Some(&FADE)) {
            let by = curve.at(time(at)) * 255.;
            for f in c.base.labels[*g].iter().filter_map(|l| lit.face_groups.get(usize::from(*l))).flatten() {
                let a = &mut self.transparency[usize::from(*f)];
                *a = (f32::from(*a) + by).clamp(0., 255.) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{Model, tests::square};
    use super::*;

    fn sequence(lengths: &[i32], step: i32) -> Sequence {
        Sequence { lengths: lengths.to_vec(), step, ..Sequence::default() }
    }

    #[test]
    fn frames_show_for_their_length_and_go_back() {
        let s = sequence(&[5, 10, 5], 2);
        let at = |ran| frame_at(&s, 0, ran, true);
        assert_eq!([0., 0.1, 0.12, 0.3, 0.32, 0.4].map(at), [Some(0), Some(0), Some(1), Some(1), Some(2), Some(2)]);
        assert_eq!(at(0.42), Some(1), "goes back two frames");
        assert_eq!(frame_at(&s, 2, 0., true), Some(2), "starts where it was");
        assert_eq!(frame_at(&s, 0, 0.42, false), None);
        assert_eq!(frame_at(&sequence(&[], -1), 0, 1., true), Some(0));
    }

    #[test]
    fn curves_count_time_in_ticks() {
        let s = Sequence { curves: Some(1), start: 10, end: 14, step: -1, ..Sequence::default() };
        assert_eq!([0., 0.06, 0.08].map(|r| frame_at(&s, 0, r, true)), [Some(0), Some(3), Some(0)]);
        assert_eq!(frame_at(&s, 0, 0.08, false), None);
    }

    fn base() -> Arc<Base> {
        // turn around the middle of label 1, then move label 2; nothing for bones
        Arc::new(Base::read(&[3, 0, 2, 1, 1, 1, 1, 1, 1, 2]).unwrap())
    }

    #[test]
    fn a_frame_turns_and_moves_groups() {
        let lit = Model::read(&square()).unwrap().light(64, 768, [-50, -10, -50]);
        // flags for each group, then a half turn around y, and 10 along x
        let frame = Frame::read(&[0, 0, 3, 0, 2, 1, 0xc0, 0x80, 64 + 10], base()).unwrap();
        assert_eq!(frame.steps, [(1, Some(0), [0, 128, 0]), (2, None, [10, 0, 0])]);
        let mut p = Posed { vertices: lit.model.vertices.clone(), transparency: vec![0; 2] };
        p.frame(&lit, Some(&Arc::new(frame)), |_| true);
        assert_eq!(p.vertices, [[50, 0, 0], [0, 0, 0], [60, 0, 50], [10, 0, 50]]);
    }

    /// A base of only bones, each with its parent and where it is from that.
    fn bones(of: &[(i16, [f32; 3])]) -> Vec<u8> {
        let mut d = vec![0];
        d.extend((of.len() as u16).to_be_bytes());
        d.push(1);
        for (parent, shift) in of {
            d.extend(parent.to_be_bytes());
            let mut m = SAME;
            m[12..15].copy_from_slice(shift);
            d.extend(m.iter().flat_map(|v| v.to_be_bytes()));
            d.extend([0; 12]);
        }
        d
    }

    #[test]
    fn a_bone_can_come_before_the_one_it_hangs_from() {
        // a hand on an arm on a body, and the same from the body on
        let hand_first = [(1, [0., 0., 10.]), (2, [30., 0., 0.]), (-1, [0., 50., 0.])];
        let body_first = [(-1, [0., 50., 0.]), (0, [30., 0., 0.]), (1, [0., 0., 10.])];
        let vertices = |of: &[(i16, [f32; 3])], body: u8, hand: u8| {
            let base = Arc::new(Base::read(&bones(of)).unwrap());
            // the body goes from 0 to 20 along x
            let mut d = vec![1, 0, 0, 0, 0, 0, 9, 0, 0, 1, 1, 64 + body, 4, 0, 1, 0, 0, 0, 0, 0, 0];
            for v in [20f32, 0., 0., 0., 0.] {
                d.extend(v.to_be_bytes());
            }
            let moves = Moves::Curves(Arc::new(Curves::read(&d, base).unwrap()));
            let mut lit = Model::read(&square()).unwrap().light(64, 768, [-50, -10, -50]);
            lit.model.bones = vec![vec![(hand, 255)], vec![(1, 255)], vec![(body, 255)], vec![]];
            let s = Sequence { curves: Some(0), end: 9, ..Sequence::default() };
            let before = lit.model.vertices.clone();
            let p = pose(&lit, before.clone(), Some(At { sequence: &s, moves: &moves, frame: 0 }), None);
            before.iter().zip(&p.vertices).map(|(a, b)| [0, 1, 2].map(|k| b[k] - a[k])).collect::<Vec<_>>()
        };
        let all = [[20, 0, 0], [20, 0, 0], [20, 0, 0], [0; 3]];
        assert_eq!(vertices(&body_first, 0, 2), all);
        assert_eq!(vertices(&hand_first, 2, 0), all, "the arm and the hand go with the body");
    }

    #[test]
    fn bones_have_to_end_somewhere() {
        let read = |parents: &[i16]| Base::read(&bones(&parents.iter().map(|p| (*p, [0.; 3])).collect::<Vec<_>>())).map(|b| b.order);
        assert_eq!(read(&[2, 0, -1, -1]), Ok(vec![2, 0, 1, 3]));
        for bad in [&[1, 2, 0][..], &[0], &[-1, 2, 1], &[-1, 2], &[-1, -2], &[-1, i16::MIN], &[1, i16::MAX]] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
        // the longest there can be, last first
        let long: Vec<i16> = (1..2000).chain([-1]).collect();
        assert_eq!(read(&long).unwrap(), (0..2000).rev().collect::<Vec<_>>());
    }

    #[test]
    fn matrices_undo_themselves() {
        let m = place([0.3, -1.1, 2.], [5., 6., 7.], [1., 2., 0.5]);
        let same = multiply(&m, &invert(&m).unwrap());
        assert!(same.iter().zip(SAME).all(|(a, b)| (a - b).abs() < 1e-4), "{same:?}");
        let turn = turned(&invert(&place([0.3, -1.1, 2.], [0.; 3], [1.; 3])).unwrap());
        assert!(turn.iter().zip([0.3, -1.1, 2.]).all(|(a, b): (&f32, f32)| (a - b).abs() < 1e-4), "{turn:?}");
    }

    #[test]
    fn curves_go_through_their_points() {
        let p = |t, v, slope: f32| Point { t, v, before: [1., slope], after: [1., slope] };
        for weighted in [false, true] {
            let c = Curve { weighted, points: vec![p(0., 1., 1.), p(10., 11., 1.)] };
            for (t, v) in [(0., 1.), (5., 6.), (10., 11.), (11., 0.), (-1., 0.)] {
                assert!((c.at(t) - v).abs() < 0.01, "{weighted} {t}: {}", c.at(t));
            }
        }
    }
}
