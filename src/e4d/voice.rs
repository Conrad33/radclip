//! What the microphone heard while recording, which only some recordings have: short pieces of sound,
//! each with its time. Follows 3D Recorder's VoiceTrack.java (see THIRD-PARTY-NOTICES.txt).

use super::json::Json;
use super::rows::base64;
use crate::audio::RATE;
use crate::stretch::Sample;

/// How many of the microphone's samples a second there are.
const OWN_RATE: u32 = 16_000;
/// How many of ours each of them is.
const TIMES: i64 = (RATE / OWN_RATE) as i64;
const MAX_PIECES: usize = 72_000;
const MAX_PIECE: usize = OWN_RATE as usize / 10 * 2;
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub struct Voice {
    /// each with the number of its first sample, in order
    pieces: Vec<(i64, Vec<i16>)>,
    bytes: usize,
}

impl Voice {
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Reads a row that was written at `t`. One that makes no sense is left out.
    pub fn read(&mut self, t: f64, p: &Json) {
        let number = |key| p.get(key).and_then(Json::as_f64);
        let (Some(start), Some(text)) = (number("start_s"), p.get("pcm16le").and_then(Json::as_str)) else { return };
        let late = number("timing_ms").unwrap_or(0.) / 1000.;
        if !(0. ..=t + late.max(0.) + 0.001).contains(&start) || late.abs() > 1. || text.len() > MAX_PIECE.div_ceil(3) * 4 {
            return;
        }
        let Ok(data) = base64(text.trim_end_matches('=')) else { return };
        let first = (start * f64::from(OWN_RATE)).round() as i64;
        let fits = !data.is_empty() && data.len() <= MAX_PIECE && data.len().is_multiple_of(2) && data.len() <= MAX_BYTES - self.bytes;
        if fits && self.pieces.len() < MAX_PIECES && self.pieces.last().is_none_or(|p| first > p.0) {
            self.bytes += data.len();
            self.pieces.push((first, data.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect()));
        }
    }

    /// `n` of our samples from number `from`.
    pub fn mix(&self, from: i64, n: usize) -> Vec<Sample> {
        // the piece one of its samples is in: the last that has started
        let mut next = self.pieces.partition_point(|p| p.0 <= from.div_euclid(TIMES));
        let mut own = |i: i64| {
            while self.pieces.get(next).is_some_and(|p| p.0 <= i) {
                next += 1;
            }
            let (first, sound) = self.pieces.get(next.checked_sub(1)?)?;
            sound.get((i - first) as usize).map(|s| f32::from(*s) / 32_768.)
        };
        let mut at = from.div_euclid(TIMES);
        let mut ends = [own(at), own(at + 1)];
        (from..from + n as i64)
            .map(|i| {
                if i.div_euclid(TIMES) > at {
                    at += 1;
                    ends = [ends[1], own(at + 1)];
                }
                let Some(a) = ends[0] else { return [0.; 2] };
                [a + (ends[1].unwrap_or(a) - a) * i.rem_euclid(TIMES) as f32 / TIMES as f32; 2]
            })
            .collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// A row with one level of sound for so many samples.
    pub fn piece(start: f64, level: i16, n: usize) -> Value {
        const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for c in level.to_le_bytes().repeat(n).chunks(3) {
            let all = c.iter().fold(0, |a, b| a << 8 | u32::from(*b)) << (8 * (3 - c.len()));
            let letters = (0..4).map(|i| if i <= c.len() { LETTERS[(all >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            text.extend(letters);
        }
        json!({"start_s": start, "pcm16le": text})
    }

    fn voice(all: &[(f64, Value)]) -> Voice {
        let mut v = Voice::default();
        for (t, p) in all {
            v.read(*t, p);
        }
        v
    }

    #[test]
    fn it_is_heard_at_its_time_wherever_mixing_starts() {
        let v = voice(&[(0.2, piece(0.1, 16_384, 160)), (0.2, piece(0.11, -16_384, 160)), (0.5, piece(0.4, 8192, 1))]);
        let all = v.mix(0, 48_000);
        let at = |i: usize| all[i][0];
        assert_eq!((at(4799), at(4800), at(5276)), (0., 0.5, 0.5));
        // between two samples of its own it goes from one to the other
        assert!((at(5278) - (0.5 - 1. / 3.)).abs() < 1e-6 && at(5280) == -0.5);
        assert_eq!((at(5759), at(5760), at(19_200), at(19_203)), (-0.5, 0., 0.25, 0.));
        assert_eq!(v.mix(5279, 700), all[5279..5979]);
        assert_eq!(v.mix(-10, 20), [[0.; 2]; 20]);
    }

    #[test]
    fn nonsense_is_left_out() {
        let mut late = piece(1.4, 1, 1);
        let early = piece(1.4, 1, 1);
        late["timing_ms"] = json!(500);
        let mut far = late.clone();
        far["timing_ms"] = json!(5000);
        assert_eq!(voice(&[(1., late)]).pieces.len(), 1);
        let bad = [early, far, piece(-1., 1, 1), piece(0.5, 1, 1601), piece(0.5, 1, 0), json!({}), json!({"start_s": 0, "pcm16le": "*"})];
        assert!(voice(&bad.map(|p| (1., p))).is_empty());
        assert_eq!(voice(&[(1., piece(0.5, 1, 9)), (1., piece(0.4, 1, 9))]).pieces.len(), 1, "they're in order");
    }
}
