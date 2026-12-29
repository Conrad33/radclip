//! The camera that turns around the player, with the game's own speeds and limits.

use std::f64::consts::PI;

/// How long one of the game's cycles is, in seconds.
pub const CYCLE: f64 = 0.02;
/// How far up and down it turns, in 2048ths of a turn.
const PITCH: (f64, f64) = (128., 383.);
/// How far it zooms, and by how much for each step of the wheel.
const ZOOM: (f64, f64) = (128., 896.);
const STEP: f64 = 25.;
/// The height of the world's part of the window that the game's zoom is for.
const HEIGHT: f64 = 334.;

/// Where someone looks from. Kept while a recording plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// 2048 to a turn
    pub yaw: f64,
    pub pitch: f64,
    /// 256 more shows everything twice as large
    pub zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self { yaw: 0., pitch: 290., zoom: 512. }
    }
}

/// `v` moved by `by` and kept within limits. If it's outside them already, it only moves towards them.
fn moved(v: f64, by: f64, (least, most): (f64, f64)) -> f64 {
    (v + by).clamp(least.min(v), most.max(v))
}

impl Camera {
    pub fn turn(&mut self, [yaw, pitch]: [f64; 2]) {
        self.yaw = (self.yaw + yaw).rem_euclid(2048.);
        self.pitch = moved(self.pitch, pitch, PITCH);
    }

    /// Makes things larger by so many steps of the wheel, or smaller.
    pub fn zoom(&mut self, steps: f64) {
        self.zoom = moved(self.zoom, steps * STEP, ZOOM);
    }

    /// How large something is at a distance of 1, as a part of the picture's height.
    pub fn scale(&self) -> f64 {
        2f64.powf(7. + self.zoom / 256.) / HEIGHT
    }

    /// The zoom that gives a scale.
    pub fn zoom_of(scale: f64) -> f64 {
        ((scale * HEIGHT).log2() - 7.) * 256.
    }

    /// How far above the ground it looks.
    pub fn above(&self) -> f64 {
        25. + self.zoom * 25. / 256.
    }

    pub fn radians(angle: f64) -> f64 {
        angle * PI / 1024.
    }
}

/// How far the camera is from what it looks at, in a view so many dots high.
pub fn distance(pitch: f64, height: f64) -> f64 {
    (600. + pitch * 3.) * (1. + (height - HEIGHT).clamp(0., 100.) / 400.)
}

/// How far the camera has to look down at least where the ground around is so much higher than what it
/// looks at.
pub fn least_pitch(higher: f64) -> f64 {
    (higher * 0.75).clamp(PITCH.0, PITCH.1)
}

/// The middle mouse button turning the camera: it catches up with the pointer over a few cycles, and
/// slows down over a few when let go.
#[derive(Default)]
pub struct Turn {
    /// the pointer it has caught up with, while the button is held
    last: Option<[i32; 2]>,
    /// twice how far it turns in a cycle
    speed: [i32; 2],
    /// what the cycle now turns it by, and how much of that is done
    now: [f64; 2],
    done: f64,
}

impl Turn {
    /// The button was pressed at a place.
    pub fn press(&mut self, at: [i32; 2]) {
        self.last.get_or_insert(at);
    }

    pub fn release(&mut self) {
        self.last = None;
    }

    /// Whether it's still turning, or may.
    pub fn active(&self) -> bool {
        self.last.is_some() || self.speed != [0; 2] || self.now != [0.; 2]
    }

    /// How far the camera turns in some seconds, right and up, with the pointer at a place.
    pub fn go(&mut self, seconds: f64, at: [i32; 2]) -> [f64; 2] {
        let (mut left, mut out) = ((seconds / CYCLE).clamp(0., 50.), [0.; 2]);
        while left > 0. && self.active() {
            if self.done >= 1. || self.now == [0.; 2] {
                self.now = self.cycle(at).map(f64::from);
                self.done = 0.;
            }
            let part = left.min(1. - self.done);
            (0..2).for_each(|i| out[i] += self.now[i] * part);
            self.done += part;
            left -= part;
            if self.done >= 1. - 1e-9 {
                (self.now, self.done) = ([0.; 2], 0.);
            }
        }
        out
    }

    fn cycle(&mut self, at: [i32; 2]) -> [i32; 2] {
        if let Some(last) = &mut self.last {
            let by: [i32; 2] = std::array::from_fn(|i| at[i].saturating_sub(last[i]).clamp(-10_000, 10_000));
            self.speed = [by[0] * -2, by[1] * 2];
            *last = std::array::from_fn(|i| if by[i].abs() == 1 { at[i] } else { i32::midpoint(last[i], at[i]) });
        } else {
            self.speed = self.speed.map(|s| s / 2);
        }
        self.speed.map(|s| s / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far it turns with frames of a length, held for some and then let go.
    fn dragged(frame: f64, held: f64) -> [f64; 2] {
        let mut t = Turn::default();
        t.press([100, 100]);
        let (mut sum, mut time) = ([0.; 2], 0.);
        while t.active() {
            if time >= held - 1e-9 {
                t.release();
            }
            let by = t.go(frame, [160, 110]);
            (0..2).for_each(|i| sum[i] += by[i]);
            time += frame;
        }
        sum
    }

    #[test]
    fn a_drag_turns_twice_as_far_as_the_pointer_went() {
        assert_eq!(dragged(CYCLE, 1.), [-120., 21.]);
        for fps in [30., 60., 144., 240.] {
            let [x, y] = dragged(1. / fps, 1.);
            assert!((x + 120.).abs() < 1e-6 && (y - 21.).abs() < 1e-6, "{fps}: {x} {y}");
        }
    }

    #[test]
    fn a_drag_slows_down_when_let_go() {
        // a cycle of 60, and then half as fast in each one after it
        assert_eq!(dragged(CYCLE, CYCLE), [-(60. + 30. + 15. + 7. + 3. + 1.), 10. + 5. + 2. + 1.]);
    }

    #[test]
    fn a_still_pointer_turns_nothing() {
        let mut t = Turn::default();
        assert!(!t.active());
        t.press([5, 5]);
        assert_eq!((t.go(1., [5, 5]), t.active()), ([0.; 2], true));
        t.release();
        assert!(!t.active());
    }

    #[test]
    fn it_stays_within_the_games_limits() {
        let mut c = Camera::default();
        c.turn([-10., 1000.]);
        c.zoom(100.);
        assert_eq!((c.yaw, c.pitch, c.zoom), (2038., 383., 896.));
        c.turn([0., -1000.]);
        c.zoom(-100.);
        assert_eq!((c.pitch, c.zoom), (128., 128.));
    }

    #[test]
    fn a_view_outside_the_limits_only_moves_towards_them() {
        let mut c = Camera { yaw: 0., pitch: 500., zoom: 1000. };
        c.turn([5., 3.]);
        c.zoom(1.);
        assert_eq!((c.yaw, c.pitch, c.zoom), (5., 500., 1000.));
        c.turn([0., -20.]);
        c.zoom(-1.);
        assert_eq!((c.pitch, c.zoom), (480., 975.));
    }

    #[test]
    fn it_is_as_far_as_in_the_game() {
        assert_eq!([distance(128., 334.), distance(383., 384.), distance(128., 1080.)], [984., 1749. * 1.125, 1230.]);
        let c = Camera::default();
        assert_eq!((c.scale() * HEIGHT, c.above()), (512., 75.));
        assert!((Camera::zoom_of(c.scale()) - 512.).abs() < 1e-9);
        assert_eq!([0., 256., 2000.].map(least_pitch), [128., 192., 383.]);
    }
}
