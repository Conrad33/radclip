//! The game's newer sound effects: Vorbis with one channel and headers of the game's own.

use super::bytes::{Bad, Bytes, Res, check};
use std::f32::consts::PI;

/// The longest sound that's read, in samples.
const LONGEST: usize = 48_000 * 60;

/// Bits from the lowest up. Past the end they're zeros, which end a packet early; `over` says so.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> bool {
        let b = self.data.get(self.at / 8).copied().unwrap_or(0) >> (self.at % 8) & 1;
        self.at += 1;
        b == 1
    }

    fn get(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, i| v | u32::from(self.bit()) << i)
    }

    fn size(&mut self, n: u32) -> usize {
        self.get(n) as usize
    }

    fn over(&self) -> bool {
        self.at > self.data.len() * 8
    }
}

/// How many bits a number takes.
fn bits_of(v: usize) -> u32 {
    v.bit_width()
}

#[derive(Clone, Copy, Default)]
struct Node {
    kids: [u32; 2],
    entry: Option<u32>,
    /// nothing more fits under it
    full: bool,
}

struct Book {
    dims: usize,
    tree: Vec<Node>,
    /// each entry's values, one after another; empty for a book that only gives numbers
    values: Vec<f32>,
}

impl Book {
    fn read(b: &mut Bits) -> Res<Self> {
        check(b.get(24) == 0x56_4342, "a codebook's start")?;
        let (dims, entries) = (b.size(16), b.size(24));
        check(dims > 0 && entries > 0 && entries <= 1 << 16 && dims * entries <= 1 << 20, "a codebook's size")?;
        let mut lengths = vec![];
        if b.bit() {
            let mut length = b.get(5) + 1;
            while lengths.len() < entries {
                let n = b.size(bits_of(entries - lengths.len()));
                check(length <= 32 && n <= entries - lengths.len(), "a codebook's lengths")?;
                lengths.extend(std::iter::repeat_n(length, n));
                length += 1;
            }
        } else {
            let sparse = b.bit();
            lengths.extend((0..entries).map(|_| if sparse && !b.bit() { 0 } else { b.get(5) + 1 }));
        }
        let mut book = Self { dims, tree: vec![Node::default()], values: vec![] };
        for (entry, length) in lengths.into_iter().enumerate().filter(|(_, l)| *l > 0) {
            check(book.add(0, length, entry as u32), "a codebook's lengths")?;
        }
        let kind = b.get(4);
        check(kind <= 2, "a codebook's kind")?;
        if kind > 0 {
            let float = |v: u32| {
                let size = (v & 0x1f_ffff) as f32 * 2f32.powi((v >> 21 & 0x3ff) as i32 - 788);
                if v >> 31 == 1 { -size } else { size }
            };
            let (least, step) = (float(b.get(32)), float(b.get(32)));
            let (width, running) = (b.get(4) + 1, b.bit());
            let several = |n: usize| (0..dims).try_fold(1usize, |v, _| v.checked_mul(n)).is_some_and(|v| v <= entries);
            let n = if kind == 1 { (1..=entries).take_while(|n| several(*n)).last().unwrap_or(1) } else { dims * entries };
            let steps: Vec<f32> = (0..n).map(|_| b.get(width) as f32).collect();
            for entry in 0..entries {
                let (mut last, mut rest) = (0., entry);
                for d in 0..dims {
                    let i = if kind == 1 { rest % n } else { entry * dims + d };
                    rest /= n;
                    let v = steps[i] * step + least + last;
                    book.values.push(v);
                    if running {
                        last = v;
                    }
                }
            }
        }
        check(!b.over(), "a sound's tables end early")?;
        Ok(book)
    }

    /// Puts an entry at the first free place `depth` below a node.
    fn add(&mut self, node: usize, depth: u32, entry: u32) -> bool {
        if self.tree[node].full {
            return false;
        }
        if depth == 0 {
            let free = self.tree[node].kids == [0; 2];
            if free {
                (self.tree[node].entry, self.tree[node].full) = (Some(entry), true);
            }
            return free;
        }
        for side in 0..2 {
            if self.tree[node].kids[side] == 0 {
                self.tree.push(Node::default());
                self.tree[node].kids[side] = self.tree.len() as u32 - 1;
            }
            if self.add(self.tree[node].kids[side] as usize, depth - 1, entry) {
                let full = self.tree[node].kids.iter().all(|k| *k > 0 && self.tree[*k as usize].full);
                self.tree[node].full = full;
                return true;
            }
        }
        false
    }

    /// The next number, or `None` at the packet's end.
    fn entry(&self, b: &mut Bits) -> Option<usize> {
        let mut node = self.tree[0];
        while node.entry.is_none() {
            let kid = node.kids[usize::from(b.bit())];
            if kid == 0 || b.over() {
                return None;
            }
            node = self.tree[kid as usize];
        }
        node.entry.map(|e| e as usize)
    }

    fn vector(&self, b: &mut Bits) -> Option<&[f32]> {
        let i = self.entry(b)? * self.dims;
        self.values.get(i..i + self.dims)
    }
}

/// How loud each part of the spectrum is, as a line through points.
struct Floor {
    parts: Vec<usize>,
    classes: Vec<Class>,
    multiplier: usize,
    xs: Vec<usize>,
}

struct Class {
    dims: usize,
    bits: u32,
    main: usize,
    books: Vec<Option<usize>>,
}

impl Floor {
    fn read(b: &mut Bits) -> Res<Self> {
        check(b.get(16) == 1, "a sound's floor")?;
        let n = b.size(5);
        let parts: Vec<usize> = (0..n).map(|_| b.size(4)).collect();
        let count = parts.iter().max().map_or(0, |m| m + 1);
        let classes: Vec<Class> = (0..count)
            .map(|_| {
                let (dims, bits) = (b.size(3) + 1, b.get(2));
                let main = if bits > 0 { b.size(8) } else { 0 };
                Class { dims, bits, main, books: (0..1 << bits).map(|_| b.size(8).checked_sub(1)).collect() }
            })
            .collect();
        let (multiplier, range) = (b.size(2) + 1, b.get(4));
        let mut xs = vec![0, 1 << range];
        for p in &parts {
            xs.extend((0..classes[*p].dims).map(|_| b.size(range)));
        }
        let mut sorted = xs.clone();
        sorted.sort_unstable();
        sorted.dedup();
        check(sorted.len() == xs.len() && !b.over(), "a sound's floor")?;
        Ok(Self { parts, classes, multiplier, xs })
    }

    /// The line's points in this packet; `None` if it's silent.
    fn points(&self, b: &mut Bits, books: &[Book]) -> Option<Vec<(usize, i32)>> {
        if !b.bit() {
            return None;
        }
        let range = [256, 128, 86, 64][self.multiplier - 1];
        let bits = bits_of(range - 1);
        let mut ys = vec![b.get(bits) as i32, b.get(bits) as i32];
        for p in &self.parts {
            let c = &self.classes[*p];
            let mut which = if c.bits > 0 { books[c.main].entry(b)? } else { 0 };
            for _ in 0..c.dims {
                let book = c.books[which & ((1 << c.bits) - 1)];
                which >>= c.bits;
                ys.push(book.map_or(Some(0), |k| books[k].entry(b))? as i32);
            }
        }
        let mut used = vec![true; 2];
        for i in 2..ys.len() {
            let x = self.xs[i];
            let before = 0..i;
            let low = before.clone().filter(|j| self.xs[*j] < x).max_by_key(|j| self.xs[*j])?;
            let high = before.filter(|j| self.xs[*j] > x).min_by_key(|j| self.xs[*j])?;
            let (x0, y0, dy) = (self.xs[low], ys[low], ys[high] - ys[low]);
            let off = dy.abs() * (x - x0) as i32 / (self.xs[high] - x0) as i32;
            let guess = y0 + dy.signum() * off;
            let (above, below) = (range as i32 - guess, guess);
            let v = ys[i];
            used.push(v != 0);
            if v != 0 {
                (used[low], used[high]) = (true, true);
            }
            ys[i] = match v {
                0 => guess,
                _ if v >= above.min(below) * 2 => {
                    if above > below {
                        v
                    } else {
                        range as i32 - v - 1
                    }
                }
                _ if v & 1 == 1 => guess - (v + 1) / 2,
                _ => guess + v / 2,
            };
        }
        let mut points: Vec<(usize, i32)> =
            (0..ys.len()).filter(|i| used[*i]).map(|i| (self.xs[i], ys[i] * self.multiplier as i32)).collect();
        points.sort_unstable();
        Some(points)
    }

    fn shape(points: &[(usize, i32)], out: &mut [f32]) {
        // from the quietest to 1, in even steps of loudness
        let level = |y: i32| 10f32.powf(7. * (y.clamp(0, 255) + 1) as f32 / 256. - 7.);
        for w in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            let (dy, dx) = (y1 - y0, (x1 - x0) as i32);
            for (i, v) in out.iter_mut().skip(x0).take(x1 - x0).enumerate() {
                *v *= level(y0 + dy.signum() * (dy.abs() * i as i32 / dx));
            }
        }
        if let Some((x, y)) = points.last() {
            out.iter_mut().skip(*x).for_each(|v| *v *= level(*y));
        }
    }
}

/// The detail of the spectrum.
struct Residue {
    kind: u32,
    begin: usize,
    end: usize,
    part: usize,
    classes: usize,
    main: usize,
    /// the book for each class, for each of eight passes
    books: Vec<[Option<usize>; 8]>,
}

impl Residue {
    fn read(b: &mut Bits) -> Self {
        let (kind, begin, end) = (b.get(16), b.size(24), b.size(24));
        let (part, classes, main) = (b.size(24) + 1, b.size(6) + 1, b.size(8));
        let passes: Vec<u32> = (0..classes)
            .map(|_| {
                let low = b.get(3);
                if b.bit() { b.get(5) << 3 | low } else { low }
            })
            .collect();
        let books = passes.into_iter().map(|p| std::array::from_fn(|i| (p >> i & 1 == 1).then(|| b.size(8)))).collect();
        Self { kind, begin, end, part, classes, main, books }
    }

    /// Adds the packet's detail to `out`; it may end early.
    fn add(&self, out: &mut [f32], b: &mut Bits, books: &[Book]) -> Option<()> {
        let main = &books[self.main];
        let parts = self.end.min(out.len()).saturating_sub(self.begin) / self.part;
        let mut classes = vec![0; parts];
        for pass in 0..8 {
            for first in (0..parts).step_by(main.dims) {
                let group = first..(first + main.dims).min(parts);
                if pass == 0 {
                    let mut v = main.entry(b)?;
                    for i in (first..first + main.dims).rev() {
                        if let Some(c) = classes.get_mut(i) {
                            *c = v % self.classes;
                        }
                        v /= self.classes;
                    }
                }
                for p in group {
                    let Some(book) = self.books[classes[p]][pass] else { continue };
                    let from = self.begin + p * self.part;
                    let (to, book) = (&mut out[from..from + self.part], &books[book]);
                    let turns = self.part / book.dims;
                    for k in 0..turns {
                        for (d, v) in book.vector(b)?.iter().enumerate() {
                            to[if self.kind == 0 { k + d * turns } else { k * book.dims + d }] += v;
                        }
                    }
                }
            }
        }
        Some(())
    }
}

/// What a sound is decoded with. Nearly all of them have the same.
pub struct Setup {
    blocks: [usize; 2],
    books: Vec<Book>,
    floors: Vec<Floor>,
    residues: Vec<Residue>,
    /// each mode's block size, floor and residue
    modes: Vec<(bool, usize, usize)>,
}

impl Setup {
    pub fn read(data: &[u8]) -> Res<Self> {
        let b = &mut Bits::new(data);
        let blocks = [1 << b.get(4), 1 << b.get(4)];
        check(blocks[0] >= 64 && blocks[0] <= blocks[1] && blocks[1] <= 8192, "a sound's block size")?;
        let books = (0..=b.get(8)).map(|_| Book::read(b)).collect::<Res<Vec<_>>>()?;
        for _ in 0..=b.get(6) {
            b.get(16);
        }
        let floors = (0..=b.get(6)).map(|_| Floor::read(b)).collect::<Res<Vec<_>>>()?;
        let residues: Vec<_> = (0..=b.get(6)).map(|_| Residue::read(b)).collect();
        let maps: Vec<_> = (0..=b.get(6))
            .map(|_| {
                b.get(16);
                let submaps = if b.bit() { b.get(4) + 1 } else { 1 };
                if b.bit() {
                    b.get(8);
                }
                b.get(2);
                let used = if submaps > 1 { b.size(4) } else { 0 };
                let each: Vec<_> = (0..submaps).map(|_| (b.get(8), b.size(8), b.size(8))).collect();
                each.get(used).map(|(_, floor, residue)| (*floor, *residue))
            })
            .collect();
        let modes = (0..=b.get(6)).map(|_| {
            let long = b.bit();
            b.get(32);
            let (floor, residue) = maps.get(b.size(8)).copied().flatten().ok_or(Bad("a sound's modes"))?;
            Ok((long, floor, residue))
        });
        let modes = modes.collect::<Res<Vec<_>>>()?;
        let book = |i: &usize| *i < books.len();
        let floor = |f: &Floor| f.classes.iter().all(|c| (c.bits == 0 || book(&c.main)) && c.books.iter().flatten().all(book));
        let residue = |r: &Residue| book(&r.main) && r.books.iter().flatten().flatten().all(book) && r.end <= 1 << 20;
        let known = floors.iter().all(floor) && residues.iter().all(residue);
        let modes_known = modes.iter().all(|(_, f, r)| *f < floors.len() && *r < residues.len());
        check(known && modes_known && !b.over(), "a sound's tables")?;
        Ok(Self { blocks, books, floors, residues, modes })
    }

    /// A packet's block, windowed: its samples, and where its slopes start and end.
    fn block(&self, packet: &[u8]) -> Res<Block> {
        let b = &mut Bits::new(packet);
        check(!b.bit(), "a sound's packet")?;
        let mode = b.size(bits_of(self.modes.len() - 1));
        let (long, floor, residue) = *self.modes.get(mode).ok_or(Bad("a sound's mode"))?;
        let n = self.blocks[usize::from(long)];
        // a long block next to a short one has a slope as short as that one's
        let mut slope = || if long && !b.bit() { self.blocks[0] / 2 } else { n / 2 };
        let slopes = [slope(), slope()];
        let mut out = vec![0.; n];
        if let Some(points) = self.floors[floor].points(b, &self.books) {
            let mut spectrum = vec![0.; n / 2];
            // a packet may leave out the end of the detail
            let _ = self.residues[residue].add(&mut spectrum, b, &self.books);
            Floor::shape(&points, &mut spectrum);
            untransform(&spectrum, &mut out);
            let window = |i: usize, slope: usize| {
                let from = n / 4 - slope / 2;
                let t = ((i as f32 - from as f32 + 0.5) / slope as f32).clamp(0., 1.);
                (PI / 2. * (PI / 2. * t).sin().powi(2)).sin()
            };
            for i in 0..n / 2 {
                out[i] *= window(i, slopes[0]);
                out[n - 1 - i] *= window(i, slopes[1]);
            }
        }
        Ok(out)
    }
}

type Block = Vec<f32>;

/// The inverse of the transform the spectrum was made with, by way of a complex one half its size.
fn untransform(spectrum: &[f32], out: &mut [f32]) {
    let n = out.len();
    let quarter = n / 4;
    let turn = |k: f32| {
        let (s, c) = (-2. * PI * k / n as f32).sin_cos();
        (c, s)
    };
    let times = |a: (f32, f32), b: (f32, f32)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let mut z: Vec<(f32, f32)> =
        (0..quarter).map(|k| times((spectrum[2 * k], spectrum[n / 2 - 1 - 2 * k]), turn(k as f32 + 0.125))).collect();
    // in place, by halves, after putting them in the order of their reversed bits
    let bits = quarter.trailing_zeros();
    for i in 0..quarter {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            z.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= quarter {
        for part in z.chunks_exact_mut(size) {
            let (a, b) = part.split_at_mut(size / 2);
            for (k, (a, b)) in a.iter_mut().zip(b).enumerate() {
                let t = times(*b, turn((k * n / size) as f32));
                (*a, *b) = ((a.0 + t.0, a.1 + t.1), (a.0 - t.0, a.1 - t.1));
            }
        }
        size *= 2;
    }
    // a cosine transform of the spectrum, which the block's quarters mirror
    let mut half = vec![0.; n / 2];
    for (k, v) in z.into_iter().enumerate() {
        let (re, im) = times(v, turn(k as f32 + 0.125));
        half[2 * k] = re;
        half[n / 2 - 1 - 2 * k] = -im;
    }
    for i in 0..quarter {
        out[i] = half[quarter + i];
        out[quarter + i] = -half[n / 2 - 1 - i];
        out[n / 2 + i] = -half[quarter - 1 - i];
        out[n - quarter + i] = -half[i];
    }
}

/// Decodes a sound. Returns its samples a second too.
pub fn sound(setup: &Setup, data: &[u8]) -> Res<(u32, Vec<f32>)> {
    let mut b = Bytes::new(data);
    let (rate, length) = (b.i32()?, b.i32()? as usize);
    check((1000..=192_000).contains(&rate) && length <= LONGEST, "a sound's length")?;
    b.skip(8)?;
    let packets = b.i32()?;
    let mut out: Vec<f32> = Vec::with_capacity(length);
    let mut last: Block = vec![];
    for _ in 0..packets {
        let mut size = 0;
        loop {
            let more = b.u8()? as usize;
            size += more;
            if more < 255 {
                break;
            }
        }
        let block = setup.block(b.take(size)?)?;
        if !last.is_empty() && out.len() < length {
            // the end of the last block over the start of this one, their middles meeting
            let (a, c) = (last.len(), block.len());
            let from = |i: usize| last.get(a / 2 + i).copied().unwrap_or(0.);
            let to = |i: usize| (i + c / 4).checked_sub(a / 4).map_or(0., |i| block[i]);
            out.extend(
                (0..usize::midpoint(a / 2, c / 2)).map(|i| (from(i) + if i + c / 4 < a / 4 + c / 2 { to(i) } else { 0. }).clamp(-1., 1.)),
            );
        }
        last = block;
    }
    out.truncate(length);
    Ok((rate as u32, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transform_is_the_one_vorbis_defines() {
        for n in [64usize, 256, 2048] {
            let spectrum: Vec<f32> = (0..n / 2).map(|k| ((k * k * 7 + 3) % 19) as f32 / 19. - 0.4).collect();
            let mut out = vec![0.; n];
            untransform(&spectrum, &mut out);
            for i in (0..n).step_by(n / 64 + 1) {
                let angle = |k: usize| std::f64::consts::PI / 2. / n as f64 * ((2 * i + 1 + n / 2) * (2 * k + 1)) as f64;
                let want: f64 = spectrum.iter().enumerate().map(|(k, v)| f64::from(*v) * angle(k).cos()).sum();
                assert!((f64::from(out[i]) - want).abs() < 0.02, "{n} {i}: {} {want}", out[i]);
            }
        }
    }

    #[derive(Default)]
    struct Writer(Vec<bool>);

    impl Writer {
        fn put(&mut self, all: &[(u32, u32)]) {
            self.0.extend(all.iter().flat_map(|(v, n)| (0..*n).map(move |i| v >> i & 1 == 1)));
        }

        fn bytes(&self) -> Vec<u8> {
            self.0.chunks(8).map(|c| c.iter().enumerate().fold(0, |b, (i, v)| b | u8::from(*v) << i)).collect()
        }
    }

    /// Blocks of 256, a flat floor, and a spectrum whose lines are each a bit: 0 or 1.
    fn setup() -> Vec<u8> {
        let mut w = Writer::default();
        let book = [(0x56_4342, 24), (1, 16), (2, 24), (0, 1), (0, 1), (0, 5), (0, 5)];
        w.put(&[(8, 4), (8, 4), (1, 8)]);
        w.put(&book);
        w.put(&[(0, 4)]);
        w.put(&book);
        let one = 788 << 21 | 1;
        w.put(&[(1, 4), (0, 32), (one, 32), (0, 4), (0, 1), (0, 1), (1, 1)]);
        w.put(&[(0, 6), (0, 16)]);
        w.put(&[(0, 6), (1, 16), (0, 5), (0, 2), (7, 4)]);
        w.put(&[(0, 6), (1, 16), (0, 24), (128, 24), (31, 24), (0, 6), (0, 8), (1, 3), (0, 1), (1, 8)]);
        w.put(&[(0, 6), (0, 16), (0, 1), (0, 1), (0, 2), (0, 8), (0, 8), (0, 8)]);
        w.put(&[(0, 6), (0, 1), (0, 32), (0, 8)]);
        w.bytes()
    }

    fn packet(line: u32) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(&[(0, 1), (1, 1), (255, 8), (255, 8)]);
        for part in 0..4 {
            w.put(&[(0, 1)]);
            w.put(&(0..32).map(|i| (u32::from(part * 32 + i == line), 1)).collect::<Vec<_>>());
        }
        w.bytes()
    }

    fn file(packets: &[Vec<u8>], length: u32) -> Vec<u8> {
        let mut d: Vec<u8> = [22_050, length, 0, 0, packets.len() as u32].iter().flat_map(|n| n.to_be_bytes()).collect();
        for p in packets {
            d.push(p.len() as u8);
            d.extend(p);
        }
        d
    }

    #[test]
    fn a_line_of_the_spectrum_is_a_tone() {
        let s = Setup::read(&setup()).unwrap();
        let (rate, out) = sound(&s, &file(&vec![packet(16); 5], 500)).unwrap();
        assert_eq!((rate, out.len()), (22_050, 500));
        // 16.5 half waves in 128 samples
        let turns = out.windows(2).filter(|w| w[0] * w[1] < 0.).count();
        assert!((55..=75).contains(&turns), "{turns}");
        assert!(out.iter().any(|v| *v > 0.5));
        // a packet with no floor is silent
        let quiet = sound(&s, &file(&vec![vec![0]; 3], 256)).unwrap().1;
        assert_eq!(quiet, vec![0.; 256]);
    }

    #[test]
    fn damaged_sounds_do_not_break_it() {
        let (tables, data) = (setup(), file(&vec![packet(5); 3], 256));
        for i in 0..tables.len() - 1 {
            assert!(Setup::read(&tables[..i]).is_err(), "{i}");
        }
        for i in 0..data.len() {
            assert!(sound(&Setup::read(&tables).unwrap(), &data[..i]).is_err(), "{i}");
        }
        let mut seed = 1u32;
        for _ in 0..2000 {
            let (mut t, mut d) = (tables.clone(), data.clone());
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (seed >> 16) as usize;
            let (a, b) = (at % t.len(), 20 + at % (d.len() - 20));
            t[a] ^= (seed >> 8) as u8;
            d[b] ^= seed as u8;
            if let Ok(s) = Setup::read(&t) {
                let _ = sound(&s, &d);
            }
        }
    }
}
