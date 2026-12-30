//! The game's older sound effects: recipes of up to ten tones, each shaped by envelopes and a filter.

use super::bytes::{Bytes, Res, check};
use std::f64::consts::PI;
use std::sync::OnceLock;

pub const RATE: u32 = 22_050;
/// A tone is never longer than ten seconds.
const LONGEST: usize = RATE as usize * 10;

/// How something changes over a tone: points to pass through.
#[derive(Default)]
struct Envelope {
    form: i32,
    start: i32,
    end: i32,
    /// when (out of 65,536), and how much
    points: Vec<(i32, i32)>,
}

impl Envelope {
    fn read(b: &mut Bytes) -> Res<Self> {
        let (form, start, end) = (b.u8()?, b.i32()?, b.i32()?);
        Ok(Self { form, start, end, points: points(b)? })
    }

    fn range(&self) -> f64 {
        f64::from(self.end) - f64::from(self.start)
    }

    fn walk(&self, length: usize) -> Walk<'_> {
        Walk { points: &self.points, length: length as f64, next: 0, until: 0, done: 0, step: 0, level: 0 }
    }
}

fn points(b: &mut Bytes) -> Res<Vec<(i32, i32)>> {
    (0..b.u8()?).map(|_| Ok((b.u16()?, b.u16()?))).collect()
}

/// An envelope's level, one sample at a time.
struct Walk<'a> {
    points: &'a [(i32, i32)],
    length: f64,
    next: usize,
    until: i32,
    done: i32,
    step: i32,
    level: i32,
}

impl Walk<'_> {
    fn step(&mut self) -> i32 {
        if self.done >= self.until
            && let Some(last) = self.points.len().checked_sub(1)
        {
            self.level = self.points[self.next].1 << 15;
            self.next = (self.next + 1).min(last);
            let (when, level) = self.points[self.next];
            self.until = (f64::from(when) / 65_536. * self.length) as i32;
            if self.until > self.done {
                self.step = ((level << 15).wrapping_sub(self.level)) / (self.until - self.done);
            }
        }
        let now = self.level;
        self.level = self.level.wrapping_add(self.step);
        self.done += 1;
        now >> 15
    }
}

/// Up to four pairs of poles and of zeros, that move between two places.
#[derive(Default)]
struct Filter {
    gain: [i32; 2],
    /// for what goes in and what came out: each pair's frequency and size, at the start and the end
    pairs: [Vec<[(i32, i32); 2]>; 2],
    envelope: Vec<(i32, i32)>,
}

impl Filter {
    fn read(b: &mut Bytes) -> Res<Self> {
        let counts = b.u8()?;
        let mut f = Self::default();
        if counts == 0 {
            return Ok(f);
        }
        let counts = [counts >> 4, counts & 15];
        check(counts.iter().all(|n| *n <= 4), "a filter's size")?;
        f.gain = [b.u16()?, b.u16()?];
        let moves = b.u8()?;
        for (pairs, n) in f.pairs.iter_mut().zip(counts) {
            for _ in 0..n {
                pairs.push([(b.u16()?, b.u16()?); 2]);
            }
        }
        for (way, pairs) in f.pairs.iter_mut().enumerate() {
            for (i, p) in pairs.iter_mut().enumerate() {
                if moves & 1 << (way * 4 + i) != 0 {
                    p[1] = (b.u16()?, b.u16()?);
                }
            }
        }
        if moves != 0 || f.gain[0] != f.gain[1] {
            f.envelope = points(b)?;
        }
        Ok(f)
    }

    /// The gain and both sets of factors, a part `at` of the way.
    fn at(&self, at: f64) -> (i32, [Vec<i32>; 2]) {
        let between = |a: i32, b: i32| f64::from(a) + f64::from(b - a) * at;
        let scale = 0.1f64.powf(between(self.gain[0], self.gain[1]) * 0.003_051_757_8 / 20.);
        let mut way = 0;
        let sets = [(); 2].map(|()| {
            let mut c = vec![0f64; self.pairs[way].len() * 2];
            for (i, [from, to]) in self.pairs[way].iter().enumerate() {
                let size = 1. - 10f64.powf(-between(from.1, to.1) * 0.001_525_878_9 / 20.);
                let pitch = 32.703_197 * 2f64.powf(between(from.0, to.0) * 1.220_703_1e-4) * PI / 11_025.;
                let (a, b) = (-2. * size * pitch.cos(), size * size);
                // (1 + c0 z + c1 z² …)(1 + a z + b z²)
                for k in (0..i * 2 + 2).rev() {
                    let before = |n: usize| if k + 1 == n { 1. } else { k.checked_sub(n).map_or(0., |j| c[j]) };
                    c[k] += before(1) * a + before(2) * b;
                }
            }
            let by = if way == 0 { scale } else { 1. };
            way += 1;
            c.iter().map(|c| (c * by * 65_536.) as i32).collect()
        });
        ((scale * 65_536.) as i32, sets)
    }

    fn run(&self, s: &mut [i32]) {
        if self.pairs.iter().all(Vec::is_empty) {
            return;
        }
        let envelope = Envelope { points: self.envelope.clone(), ..Envelope::default() };
        let n = s.len();
        let mut walk = envelope.walk(n + 1);
        let mut level = walk.step();
        let ahead = self.pairs[0].len() * 2;
        if n < ahead + self.pairs[1].len() * 2 {
            return;
        }
        let (mut gain, mut sets) = self.at(f64::from(level) / 65_536.);
        let times = |a: i32, b: i32| ((i64::from(a) * i64::from(b)) >> 16) as i32;
        for i in 0..n {
            if i > 0 && i % 128 == 0 && i < n - ahead {
                (gain, sets) = self.at(f64::from(level) / 65_536.);
            }
            let mut sum = s.get(i + ahead).map_or(0, |v| times(*v, gain));
            for (k, c) in sets[0].iter().enumerate() {
                sum = sum.wrapping_add(s.get(i + ahead - 1 - k).map_or(0, |v| times(*v, *c)));
            }
            for (k, c) in sets[1].iter().enumerate().take(i) {
                sum = sum.wrapping_sub(times(s[i - 1 - k], *c));
            }
            s[i] = sum;
            level = walk.step();
        }
    }
}

struct Tables {
    noise: Vec<i32>,
    sine: Vec<i32>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        // the noise is Java's random numbers from the seed 0
        let mut seed = 0x5_deec_e66d_u64;
        let noise = (0..32_768).map(|_| {
            seed = seed.wrapping_mul(0x5_deec_e66d).wrapping_add(11) & ((1 << 48) - 1);
            ((seed >> 16) as i32 & 2) - 1
        });
        let sine = (0..32_768).map(|i| ((f64::from(i) * PI * 2. / 32_768.).sin() * 16_384.) as i32);
        Tables { noise: noise.collect(), sine: sine.collect() }
    })
}

/// A wave of a shape: square, sine, saw or noise.
fn wave(form: i32, phase: i32, size: i32) -> i32 {
    let at = phase & 32_767;
    match form {
        1 if at < 16_384 => size,
        1 => size.wrapping_neg(),
        2 => tables().sine[at as usize].wrapping_mul(size) >> 14,
        3 => (size.wrapping_mul(at) >> 14).wrapping_sub(size),
        4 => size.wrapping_mul(tables().noise[((phase / 2607) & 32_767) as usize]),
        _ => 0,
    }
}

struct Voice {
    volume: i32,
    pitch: i32,
    delay: i32,
}

struct Tone {
    pitch: Envelope,
    volume: Envelope,
    /// how fast and how much the pitch and the volume waver, and when it's cut off and on
    vibrato: Option<[Envelope; 2]>,
    tremolo: Option<[Envelope; 2]>,
    gate: Option<[Envelope; 2]>,
    voices: Vec<Voice>,
    echo: i32,
    echo_level: i32,
    /// milliseconds
    length: i32,
    start: i32,
    filter: Filter,
}

impl Tone {
    fn read(b: &mut Bytes) -> Res<Self> {
        let (pitch, volume) = (Envelope::read(b)?, Envelope::read(b)?);
        let mut pair = || Ok(if b.peek()? == 0 { b.skip(1).map(|()| None)? } else { Some([Envelope::read(b)?, Envelope::read(b)?]) });
        let (vibrato, tremolo, gate) = (pair()?, pair()?, pair()?);
        let mut voices = vec![];
        for _ in 0..10 {
            let volume = b.unsigned_smart()?;
            if volume == 0 {
                break;
            }
            voices.push(Voice { volume, pitch: b.smart()?, delay: b.unsigned_smart()? });
        }
        voices.truncate(5);
        let (echo, echo_level, length, start) = (b.unsigned_smart()?, b.unsigned_smart()?, b.u16()?, b.u16()?);
        Ok(Self { pitch, volume, vibrato, tremolo, gate, voices, echo, echo_level, length, start, filter: Filter::read(b)? })
    }

    fn play(&self) -> Vec<i32> {
        let n = (self.length as usize * RATE as usize / 1000).min(LONGEST);
        let mut out = vec![0i32; n];
        if self.length < 10 {
            return out;
        }
        let rate = n as f64 / f64::from(self.length);
        // a wobble's own speed: what changes, and what doesn't
        let speed = |e: &Envelope| ((e.range() * 32.768 / rate) as i32, (f64::from(e.start) * 32.768 / rate) as i32);
        let wobble = |w: &Option<[Envelope; 2]>| w.as_ref().map_or((0, 0), |w| speed(&w[0]));
        let mut vibrato = self.vibrato.as_ref().map(|[a, b]| (a.walk(n), b.walk(n), a.form, 0i32));
        let mut tremolo = self.tremolo.as_ref().map(|[a, b]| (a.walk(n), b.walk(n), a.form, 0i32));
        let speeds = [wobble(&self.vibrato), wobble(&self.tremolo)];
        let still = (f64::from(self.pitch.start) * 32.768 / rate) as i32;
        let mut voices: Vec<_> = (self.voices.iter())
            .map(|v| {
                let step = (self.pitch.range() * 32.768 * 1.005_792_941_067_853_4_f64.powi(v.pitch) / rate) as i32;
                (0i32, (f64::from(v.delay) * rate) as usize, (v.volume << 14) / 100, step)
            })
            .collect();
        let (mut pitch, mut volume) = (self.pitch.walk(n), self.volume.walk(n));
        for i in 0..n {
            let (mut p, mut v) = (pitch.step(), volume.step());
            let turn = |w: &mut (Walk, Walk, i32, i32), (change, still): (i32, i32)| {
                let (fast, much) = (w.0.step(), w.1.step());
                let now = wave(w.2, w.3, much) >> 1;
                w.3 = w.3.wrapping_add(fast.wrapping_mul(change) >> 16).wrapping_add(still);
                now
            };
            if let Some(w) = &mut vibrato {
                p = p.wrapping_add(turn(w, speeds[0]));
            }
            if let Some(w) = &mut tremolo {
                v = v.wrapping_mul(turn(w, speeds[1]).wrapping_add(32_768)) >> 15;
            }
            for (phase, delay, level, step) in &mut voices {
                if let Some(o) = out.get_mut(i + *delay) {
                    *o = o.wrapping_add(wave(self.pitch.form, *phase, v.wrapping_mul(*level) >> 15));
                    *phase = phase.wrapping_add(p.wrapping_mul(*step) >> 16).wrapping_add(still);
                }
            }
        }
        if let Some([off, on]) = &self.gate {
            let (mut a, mut b, mut quiet, mut since) = (off.walk(n), on.walk(n), true, 0);
            let span = off.end.wrapping_sub(off.start);
            for o in &mut out {
                let (a, b) = (a.step(), b.step());
                since += 256;
                if since >= off.start.wrapping_add(span.wrapping_mul(if quiet { a } else { b }) >> 8) {
                    (since, quiet) = (0, !quiet);
                }
                if quiet {
                    *o = 0;
                }
            }
        }
        if self.echo > 0 && self.echo_level > 0 {
            let back = (f64::from(self.echo) * rate) as usize;
            for i in back..n {
                out[i] = out[i].wrapping_add(out[i - back].wrapping_mul(self.echo_level) / 100);
            }
        }
        self.filter.run(&mut out);
        out
    }
}

/// Makes a sound from its recipe, at `RATE`.
pub fn sound(data: &[u8]) -> Res<Vec<f32>> {
    let mut b = Bytes::new(data);
    let mut tones = vec![];
    for _ in 0..10 {
        if b.peek()? == 0 {
            b.skip(1)?;
        } else {
            tones.push(Tone::read(&mut b)?);
        }
    }
    let samples = |ms: i32| ms as usize * RATE as usize / 1000;
    let mut out = vec![0i32; tones.iter().map(|t| samples(t.length + t.start)).max().unwrap_or(0).min(LONGEST)];
    for t in &tones {
        for (o, s) in out.iter_mut().skip(samples(t.start)).zip(t.play()) {
            // eight bits, as the game mixes them
            *o = (*o + (s.clamp(-32_768, 32_767) >> 8)).clamp(-128, 127);
        }
    }
    Ok(out.into_iter().map(|s| s as f32 / 128.).collect())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A steady square wave of `hz` for `ms`, at half volume.
    pub fn beep(hz: i32, ms: u16) -> Vec<u8> {
        let flat = |form: u8, from: i32| {
            let mut e = vec![form];
            e.extend(from.to_be_bytes());
            e.extend(from.to_be_bytes());
            e.extend([2, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
            e
        };
        let mut d = flat(1, hz);
        d.extend(flat(1, 0));
        // nothing wavers or is cut off; one voice at half volume; no echo
        d.extend([0, 0, 0, 50, 64, 0, 0, 0, 0]);
        d.extend(ms.to_be_bytes());
        d.extend([0, 0, 0]);
        d.extend([0; 9]);
        d.extend([0; 4]);
        d
    }

    #[test]
    fn a_square_wave_has_its_pitch_and_level() {
        let s = sound(&beep(441, 1000)).unwrap();
        assert_eq!(s.len(), 22_050);
        let ups = s.windows(2).filter(|w| w[0] < 0. && w[1] > 0.).count();
        assert!((439..=441).contains(&ups), "{ups}");
        assert!(s.iter().all(|v| (v.abs() - 0.5).abs() < 0.01));
    }

    #[test]
    fn an_envelope_passes_through_its_points() {
        let e = Envelope { points: vec![(0, 0), (32_768, 1000), (65_535, 0)], ..Envelope::default() };
        let mut w = e.walk(1000);
        let levels: Vec<i32> = (0..1000).map(|_| w.step()).collect();
        assert_eq!((levels[0], levels[500]), (0, 1000));
        assert!((levels[250] - 500).abs() < 3 && (levels[750] - 500).abs() < 5);
    }

    #[test]
    fn a_filter_multiplies_its_pairs_out() {
        let pair = |size| [(0, size), (0, size)];
        let f = Filter { pairs: [vec![], vec![pair(4000), pair(8000)]], ..Filter::default() };
        let (_, [none, both]) = f.at(0.);
        assert_eq!(none, Vec::<i32>::new());
        let one = |size: f64| {
            let r = 1. - 10f64.powf(-size * 0.001_525_878_9 / 20.);
            (-2. * r * (32.703_197 * PI / 11_025.).cos(), r * r)
        };
        let ((a, b), (c, d)) = (one(4000.), one(8000.));
        let want = [a + c, b + d + a * c, a * d + b * c, b * d];
        for (got, want) in both.iter().zip(want) {
            assert!((f64::from(*got) - want * 65_536.).abs() < 2.);
        }
    }

    #[test]
    fn bad_recipes_fail() {
        let d = beep(441, 100);
        for i in 0..d.len() - 4 {
            assert!(sound(&d[..i]).is_err());
        }
        // anything at all may come from a damaged file
        let mut seed = 1u32;
        for _ in 0..300 {
            let mut d = d.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 16) as usize % d.len();
                d[at] = (seed >> 8) as u8;
            }
            let _ = sound(&d);
        }
    }
}
