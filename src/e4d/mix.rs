//! A recording's sound: the game's effects, when and as loud as they were heard, and the microphone.
//! Music isn't recorded.

use super::assets::Assets;
use super::cache::Got;
use super::recording::{Heard, Recording, last_by};
use crate::audio::RATE;
use crate::stretch::Sample;
use std::sync::Arc;

/// A recording's audio tracks: the effects, and what's in `voice.rs`.
pub const TRACKS: [&str; 2] = ["Game sounds", "Microphone"];
/// The longest any effect is, so how far back one still being heard can have started.
const LONGEST: f64 = 30.;
/// How long before an effect is heard it's asked for.
const EARLY: f64 = 10.;
/// Room for several effects at once.
const LEVEL: f32 = 0.5;

struct Cue {
    /// in samples from the start
    at: i64,
    id: i32,
    level: f32,
}

pub struct Mixer {
    cues: Vec<Cue>,
}

fn samples(t: f64) -> i64 {
    (t * f64::from(RATE)).round() as i64
}

/// How loud an effect was, from 0 to 1. The game's own volumes set how loud its two kinds of effect are
/// next to each other, and silence what was turned off.
fn level(rec: &Recording, h: &Heard) -> f32 {
    let [all, effects, places] = last_by(&rec.volumes, h.t, |v| v.0).map_or([1; 3], |i| rec.volumes[i].1);
    let own = if h.from.is_some() { places } else { effects };
    if all <= 0 || own <= 0 {
        return 0.;
    }
    let share = own as f32 / effects.max(places) as f32;
    let Some(from) = h.from else { return share };
    let player = rec.scenes[rec.scene_at(h.t)].actor("player").and_then(|a| a.sample(h.t, false));
    let Some(p) = player.filter(|p| p.plane == from.plane) else { return 0. };
    // from the middle of the tile, next to which it's as loud as on it
    let away = ((f64::from(from.x) + 0.5 - p.x).abs() + (f64::from(from.y) + 0.5 - p.y).abs() - 1.).max(0.);
    let near = if from.range > 0 { (1. - away / f64::from(from.range)).max(0.) } else { f64::from(away == 0.) };
    share * near as f32
}

impl Mixer {
    pub fn new(rec: &Recording) -> Self {
        let cue = |h: &Heard| Cue { at: samples(h.t), id: h.id, level: level(rec, h) * LEVEL };
        let mut cues: Vec<Cue> = rec.sounds.iter().map(cue).filter(|c| c.level > 0.).collect();
        cues.sort_by_key(|c| c.at);
        Self { cues }
    }

    /// The cues that start from one sample to another.
    fn between(&self, from: i64, to: i64) -> &[Cue] {
        let at = |t: i64| self.cues.partition_point(|c| c.at < t);
        &self.cues[at(from)..at(to).max(at(from))]
    }

    /// `n` samples from number `from`, and whether something that should be heard isn't here yet.
    pub fn mix(&self, assets: &mut Assets, from: i64, n: usize) -> (Vec<Sample>, bool) {
        let (mut out, mut later) = (vec![[0.; 2]; n], false);
        let end = from + n as i64;
        for c in self.between(from - samples(LONGEST), end) {
            let sound: Arc<Vec<f32>> = match assets.sound(c.id) {
                Got::Here(s) => s,
                Got::Later => {
                    later = true;
                    continue;
                }
                Got::Never => continue,
            };
            let (skip, wait) = ((from - c.at).max(0) as usize, (c.at - from).max(0) as usize);
            for (o, s) in out.iter_mut().skip(wait).zip(sound.iter().skip(skip)) {
                *o = o.map(|o| o + s * c.level);
            }
        }
        (out, later)
    }

    /// Asks for everything that's heard, and says whether some of it isn't here yet.
    pub fn all(&self, assets: &mut Assets) -> bool {
        self.cues.iter().filter(|c| matches!(assets.sound(c.id), Got::Later)).count() > 0
    }

    /// Asks for what's heard soon after sample number `from`.
    pub fn ask(&self, assets: &mut Assets, from: i64) {
        for c in self.between(from, from + samples(EARLY)) {
            assets.sound(c.id);
        }
    }
}

/// Mixed sound as a WAV file, for ffmpeg.
pub fn wav(sound: &[Sample]) -> Vec<u8> {
    let size = sound.len() as u32 * 4;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((size + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 2, 0]); // whole numbers, two channels
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 4).to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for s in sound.as_flattened() {
        out.extend(((s.clamp(-1., 1.) * 32_767.).round() as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::cache::tests::{Fake, later};
    use super::super::cache::{Cache, SOUNDS};
    use super::super::read;
    use super::super::synth::tests::beep;
    use super::*;
    use serde_json::{Value, json};

    fn heard(t: f64, payload: Value) -> Value {
        json!({"type": "osrs.sound", "elapsed_s": t, "payload": payload})
    }

    fn mix(rows: &[Value], from: f64, seconds: f64) -> Vec<f32> {
        let rec = read::recording(&read::tests::file(3, rows)[..], || true).unwrap();
        let mut fake = Fake::default();
        fake.add(SOUNDS, &[(512, &[&beep(441, 500)])]);
        let mut assets = Assets::new(Cache::new(fake));
        assets.cache.wait = later();
        let (out, missing) = Mixer::new(&rec).mix(&mut assets, samples(from), samples(seconds) as usize);
        assert!(!missing);
        out.into_iter().map(|s| s[0].abs()).collect()
    }

    #[test]
    fn an_effect_is_heard_at_its_time_wherever_mixing_starts() {
        let rows = [heard(1., json!({"sound": 512, "delay": 5}))];
        let whole = mix(&rows, 0., 2.);
        let first = whole.iter().position(|s| *s > 0.).unwrap();
        assert!((first as f64 / 48_000. - 1.1).abs() < 0.001, "the delay is in 50ths of a second");
        assert_eq!(whole[48_000 * 162 / 100], 0., "it lasts half a second");
        assert_eq!(mix(&rows, 1.3, 0.1), whole[62_400..67_200]);
        assert!(mix(&[heard(1., json!({"sound": 9}))], 0., 2.).iter().all(|s| *s == 0.), "one the game doesn't have");
    }

    #[test]
    fn effects_are_as_loud_as_they_were() {
        let level = |rows: &[Value]| mix(rows, 1.1, 0.01)[100];
        let at = |x: i32, plane: i32| heard(1., json!({"sound": 512, "at": [x, 3200, plane], "range": 4}));
        let full = level(&[heard(1., json!({"sound": 512}))]);
        assert!(full > 0.2);
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
        near(level(&[at(3201, 0)]), full);
        near(level(&[at(3203, 0)]), full / 2.);
        assert_eq!((level(&[at(3200, 1)]), level(&[at(3210, 0)])), (0., 0.));
        let set = |all, own, places| json!({"type": "osrs.audio", "elapsed_s": 0.1, "payload": {"master": all, "sounds": own, "area_sounds": places}});
        near(level(&[set(10, 60, 30), at(3200, 0)]), full / 2.);
        near(level(&[set(10, 60, 30), heard(1., json!({"sound": 512}))]), full);
        assert_eq!(level(&[set(0, 60, 30), heard(1., json!({"sound": 512}))]), 0.);
    }

    /// Decodes sounds of the real game: every one should be read, and none should be noise.
    #[test]
    #[ignore = "downloads from the archive"]
    fn real_effects_are_read() {
        let mut assets = Assets::new(Cache::new(super::super::online::tests::real(0, None)));
        // asked for together, so they're downloaded together
        (0..13_000).step_by(17).for_each(|id| drop(assets.cache.group(SOUNDS, id)));
        let (mut here, mut never, mut loud, mut jumps, mut took) = (0, 0, 0, vec![], std::time::Duration::ZERO);
        for id in (0..13_000).step_by(17) {
            assets.cache.wait = later();
            if matches!(assets.cache.group(SOUNDS, id), Got::Never) {
                continue;
            }
            let t = std::time::Instant::now();
            let Got::Here(s) = assets.sound(id as i32) else {
                never += 1;
                println!("not read: {id}");
                continue;
            };
            here += 1;
            took = took.max(t.elapsed());
            let power = s.iter().map(|v| v * v).sum::<f32>().max(1e-9);
            // how rough it is: 2 for noise, near 0 for anything smooth
            let rough = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / power;
            loud += usize::from(s.iter().filter(|v| v.abs() >= 1.).count() * 20 > s.len());
            jumps.push((rough, id, s.len()));
        }
        jumps.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("{here} read, {never} not, {loud} at their loudest, slowest {took:?}");
        println!("roughest {:?}, middle {:?}", &jumps[..5.min(jumps.len())], jumps.get(jumps.len() / 2));
        assert_eq!(never, 0);
    }

    #[test]
    fn a_wav_says_how_long_it_is() {
        let w = wav(&[[0.5, -2.]; 3]);
        assert_eq!((w.len(), &w[40..44], &w[44..48]), (56, &[12, 0, 0, 0][..], &[0, 64, 1, 128][..]));
    }
}
