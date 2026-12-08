//! Plays sound faster or slower without changing its pitch (WSOLA): short overlapping windows are taken
//! from the input at the playback speed, each nudged to where it lines up best with the last.

pub type Sample = [f32; 2];

const WIN: usize = 1920; // 40 ms at 48 kHz
const HOP: usize = WIN / 2;
const SEEK: usize = 480; // how far a window may be nudged, either way

pub struct Stretch {
    input: Vec<Sample>,
    /// where the next window ideally starts in `input`
    at: f64,
    /// the second half of the last window, faded out
    tail: Vec<Sample>,
    /// what would have followed the last window's first half, to line the next one up with
    follow: Vec<f32>,
    fade: Vec<f32>,
}

impl Default for Stretch {
    fn default() -> Self {
        let fade = (0..HOP).map(|i| 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / HOP as f32).cos()).collect();
        Stretch { input: vec![], at: SEEK as f64, tail: vec![[0.0; 2]; HOP], follow: vec![], fade }
    }
}

impl Stretch {
    pub fn reset(&mut self) {
        *self = Stretch { fade: std::mem::take(&mut self.fade), ..Stretch::default() };
    }

    /// Input samples held but not yet heard.
    pub fn held(&self) -> f64 {
        (self.input.len() as f64 - self.at).max(0.0)
    }

    /// Appends one hop (20 ms) to `out`, reading input through `pull(n)`, which appends n samples.
    pub fn hop(&mut self, rate: f64, out: &mut Vec<Sample>, mut pull: impl FnMut(usize, &mut Vec<Sample>)) {
        if self.input.is_empty() {
            self.input.resize(SEEK, [0.0; 2]);
        }
        let need = self.at as usize + SEEK + WIN;
        if self.input.len() < need {
            let n = need - self.input.len();
            pull(n, &mut self.input);
            self.input.resize(need.max(self.input.len()), [0.0; 2]);
        }
        let base = self.at as usize - SEEK;
        let best = if self.follow.is_empty() { SEEK } else { self.line_up(base) };
        let s = base + best;
        for i in 0..HOP {
            let (f, x, t) = (self.fade[i], self.input[s + i], self.tail[i]);
            out.push([t[0] + x[0] * f, t[1] + x[1] * f]);
        }
        self.follow.clear();
        for i in 0..HOP {
            let (f, x) = (self.fade[HOP - 1 - i], self.input[s + HOP + i]);
            self.tail[i] = [x[0] * f, x[1] * f];
            self.follow.push(x[0] + x[1]);
        }
        self.at += HOP as f64 * rate;
        let drop = (self.at as usize).saturating_sub(SEEK).min(self.input.len());
        if drop > WIN {
            self.input.drain(..drop);
            self.at -= drop as f64;
        }
    }

    /// The nudge (0 to 2·SEEK) whose start looks most like what followed the last window.
    fn line_up(&self, base: usize) -> usize {
        let score = |k: usize| {
            let (mut dot, mut e) = (0.0f32, 1e-6f32);
            for i in (0..HOP).step_by(4) {
                let x = self.input[base + k + i];
                let m = x[0] + x[1];
                dot += m * self.follow[i];
                e += m * m;
            }
            dot / e.sqrt()
        };
        let pick = |r: &mut dyn Iterator<Item = usize>| r.map(|k| (score(k), k)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(SEEK, |x| x.1);
        let coarse = pick(&mut (0..=2 * SEEK).step_by(8));
        pick(&mut (coarse.saturating_sub(7)..=(coarse + 7).min(2 * SEEK)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 440 Hz tone at a speed: how much input it took, and its pitch from zero crossings.
    fn run(rate: f64) -> (f64, f64) {
        let (mut s, mut out, mut n) = (Stretch::default(), vec![], 0usize);
        while out.len() < 96_000 {
            s.hop(rate, &mut out, |k, v| {
                for _ in 0..k {
                    let x = (n as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin() * 0.5;
                    v.push([x, x]);
                    n += 1;
                }
            });
        }
        let mid = &out[4800..];
        let up = mid.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
        assert!(mid.iter().all(|x| x[0].abs() < 0.56), "no clicks or doubling");
        ((n as f64 - s.held()) / out.len() as f64, up as f64 / (mid.len() as f64 / 48000.0))
    }

    #[test]
    fn speed_changes_and_pitch_does_not() {
        for r in [0.25, 0.5, 0.75, 1.25, 1.5, 2.0] {
            let (used, hz) = run(r);
            assert!((used - r).abs() < 0.03, "speed {r}: used {used}");
            assert!((hz - 440.0).abs() < 6.0, "speed {r}: {hz} Hz");
        }
    }
}
