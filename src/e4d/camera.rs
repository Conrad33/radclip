//! The camera that turns around the player, or around a point that's moved with keys, with the game's own
//! speeds and limits.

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

/// How fast the keys move what it looks at, in the game's units a cycle: the Oculus orb's with RuneLite's
/// Detached Camera, and with Shift held.
const NORMAL: f64 = 36.;
const SLOW: f64 = 6.;
/// How much Page Up and Page Down change that by, and how far.
const FASTER: f64 = 6.;
const SPEEDS: (f64, f64) = (6., 120.);
/// How far under and over the ground what it looks at can be: a little under, as on a slope that's
/// already so with the player, and the camera itself is always higher.
const HIGH: (f64, f64) = (-128., 5000.);
/// How far outside of what's recorded that can be and still go to the edge, instead of back to the player.
const AWAY: f64 = 64. * 128.;

/// Where what the camera looks at can be, in the game's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// the south-west and north-east corners
    pub from: [f64; 2],
    pub to: [f64; 2],
    /// how high the ground under it is
    pub ground: f64,
}

impl Room {
    /// A point, moved to where it can be, or nothing if that's too far away.
    pub fn keep(&self, mut at: [f64; 3]) -> Option<[f64; 3]> {
        for i in 0..2 {
            let v = at[i].clamp(self.from[i], self.to[i]);
            if (v - at[i]).abs() > AWAY {
                return None;
            }
            at[i] = v;
        }
        at[2] = at[2].clamp(self.ground + HIGH.0, self.ground + HIGH.1);
        Some(at)
    }
}

/// The way someone looks from the south, turned so far: the length is 1.
pub fn ahead(yaw: f64) -> [f64; 2] {
    let (sin, cos) = Camera::radians(yaw).sin_cos();
    [-sin, cos]
}

/// Which way the keys say to go: right, ahead and up, each -1, 0 or 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub to: [i32; 3],
    pub slow: bool,
}

/// The keys moving what the camera looks at, as they do with the game's Oculus orb: it gets going over
/// eight cycles, and slows down by a tenth in each once they're let go.
pub struct Roam {
    /// how far it goes in a cycle at full speed, and now
    normal: f64,
    speed: f64,
    /// the way it goes on in after the keys are let go
    to: [i32; 3],
    /// what the cycle now moves it by, and how much of that is done
    now: [f64; 3],
    done: f64,
}

impl Default for Roam {
    fn default() -> Self {
        Self { normal: NORMAL, speed: 0., to: [0; 3], now: [0.; 3], done: 0. }
    }
}

impl Roam {
    /// Whether it's still moving.
    pub fn active(&self) -> bool {
        self.speed > 0. || self.now != [0.; 3]
    }

    /// Makes it faster by so many steps, or slower.
    pub fn faster(&mut self, steps: i32) {
        self.normal = (self.normal + f64::from(steps) * FASTER).clamp(SPEEDS.0, SPEEDS.1);
    }

    /// How far it goes in some seconds: east, north and up.
    pub fn go(&mut self, seconds: f64, yaw: f64, held: Held) -> [f64; 3] {
        let (mut left, mut out) = ((seconds / CYCLE).clamp(0., 50.), [0.; 3]);
        while left > 0. && (self.active() || held.to != [0; 3]) {
            if self.done >= 1. || self.now == [0.; 3] {
                (self.now, self.done) = (self.cycle(yaw, held), 0.);
            }
            let part = left.min(1. - self.done);
            (0..3).for_each(|i| out[i] += self.now[i] * part);
            self.done += part;
            left -= part;
            if self.done >= 1. - 1e-9 {
                (self.now, self.done) = ([0.; 3], 0.);
            }
        }
        out
    }

    fn cycle(&mut self, yaw: f64, held: Held) -> [f64; 3] {
        let mut most = 0.;
        if held.to != [0; 3] {
            most = if held.slow { SLOW } else { self.normal };
            self.to = held.to;
        }
        if self.speed < most {
            self.speed = (self.speed + most / 8.).min(most);
        } else if self.speed > most {
            self.speed = (self.speed * 0.9).max(most);
            // the game leaves out parts of a unit
            if self.speed < 1. {
                self.speed = 0.;
            }
        }
        let [right, on, up] = self.to.map(f64::from);
        let [x, y] = ahead(yaw);
        // as fast in two directions as in one
        let along = self.speed / right.hypot(on).max(1.);
        [(y * right + x * on) * along, (y * on - x * right) * along, up * self.speed]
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

/// Twice how far the arrow keys turn the camera in a cycle, right and up, once it's at full speed.
const ARROWS: [i32; 2] = [24, 12];

/// The middle mouse button and the arrow keys turning the camera: with the button it catches up with the
/// pointer over a few cycles, with the keys it gets going over a few, and it slows down over a few when
/// they're let go. The button counts if both are held.
#[derive(Default)]
pub struct Turn {
    /// the pointer it has caught up with, while the button is held
    last: Option<[i32; 2]>,
    /// which way the arrow keys that are held turn it: right and up, each -1, 0 or 1
    keys: [i32; 2],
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

    /// The arrow keys that are held now.
    pub fn keys(&mut self, keys: [i32; 2]) {
        self.keys = keys;
    }

    /// Whether it's still turning, or may.
    pub fn active(&self) -> bool {
        self.last.is_some() || self.keys != [0; 2] || self.speed != [0; 2] || self.now != [0.; 2]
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
            self.speed = std::array::from_fn(|i| {
                let s = self.speed[i];
                // whole numbers, as in the game: it stops one short of full speed
                if self.keys[i] == 0 { s / 2 } else { s + (self.keys[i] * ARROWS[i] - s) / 2 }
            });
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

    /// How far the arrow keys turn it, held for some seconds and then let go.
    fn arrows(keys: [i32; 2], frame: f64, held: f64) -> [f64; 2] {
        let mut t = Turn::default();
        t.keys(keys);
        let (mut sum, mut time) = ([0.; 2], 0.);
        while t.active() {
            if time >= held - 1e-9 {
                t.keys([0; 2]);
            }
            let by = t.go(frame, [0; 2]);
            (0..2).for_each(|i| sum[i] += by[i]);
            time += frame;
        }
        sum
    }

    #[test]
    fn the_arrow_keys_turn_it_as_the_game_does() {
        // it gets going, goes on at 11 and 5 a cycle, and slows down
        let right = 6. + 9. + 10. + 7. * 11. + (5. + 2. + 1.);
        let up = 3. + 4. + 5. + 7. * 5. + (2. + 1.);
        assert_eq!(arrows([1, 1], CYCLE, 10. * CYCLE), [right, up]);
        assert_eq!(arrows([-1, -1], CYCLE, 10. * CYCLE), [-right, -up]);
        assert_eq!(arrows([0, 1], CYCLE, 10. * CYCLE), [0., up]);
        // as fast whatever the frame rate
        for fps in [25., 100., 200.] {
            let [x, y] = arrows([1, -1], 1. / fps, 1.);
            assert!((x - (right + 40. * 11.)).abs() < 1e-6 && (y + up + 40. * 5.).abs() < 1e-6, "{fps}: {x} {y}");
        }
    }

    #[test]
    fn a_drag_counts_before_the_arrow_keys() {
        let mut t = Turn::default();
        t.press([100, 100]);
        t.keys([1, 1]);
        assert_eq!(t.go(CYCLE, [110, 100]), [-10., 0.]);
        t.release();
        // on from the speed it had
        assert_eq!(t.go(CYCLE, [110, 100]), [1., 3.]);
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

    /// How far some keys held for a while take it, and then until it stops.
    fn went(roam: &mut Roam, yaw: f64, held: Held, long: f64, frame: f64) -> [f64; 3] {
        let (mut sum, mut t) = ([0.; 3], 0.);
        while t < long - 1e-9 || roam.active() {
            let by = roam.go(frame, yaw, if t < long - 1e-9 { held } else { Held::default() });
            (0..3).for_each(|i| sum[i] += by[i]);
            t += frame;
        }
        sum
    }

    fn near(a: [f64; 3], b: [f64; 3]) {
        assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-6), "{a:?} {b:?}");
    }

    #[test]
    fn keys_move_it_as_the_orb_does() {
        let on = Held { to: [0, 1, 0], slow: false };
        let mut r = Roam::default();
        let first: Vec<f64> = (0..10).map(|_| r.go(CYCLE, 0., on)[1]).collect();
        assert_eq!(first, [4.5, 9., 13.5, 18., 22.5, 27., 31.5, 36., 36., 36.]);
        near([r.go(CYCLE, 0., Held::default())[1], r.go(CYCLE, 0., Held::default())[1], 0.], [32.4, 29.16, 0.]);
        // as far with any frame rate
        let all = went(&mut Roam::default(), 0., on, 1., CYCLE);
        assert!((1700. ..2100.).contains(&all[1]), "{all:?}");
        for fps in [25., 100., 200.] {
            near(went(&mut Roam::default(), 0., on, 1., 1. / fps), all);
        }
    }

    #[test]
    fn keys_go_by_where_it_is_turned() {
        let steady = |yaw, to| {
            let mut r = Roam::default();
            r.go(8. * CYCLE, yaw, Held { to, slow: false });
            r.go(CYCLE, yaw, Held { to, slow: false })
        };
        near(steady(0., [1, 0, 0]), [36., 0., 0.]);
        // a quarter turn looks west
        near(steady(512., [0, 1, 0]), [-36., 0., 0.]);
        near(steady(512., [1, 0, 0]), [0., 36., 0.]);
        let half = 36. / 2f64.sqrt();
        near(steady(0., [-1, -1, 0]), [-half, -half, 0.]);
        near(steady(0., [0, 1, 1]), [0., 36., 36.]);
    }

    #[test]
    fn it_can_be_faster_and_slower() {
        let speed = |r: &mut Roam, slow| (0..200).map(|_| r.go(CYCLE, 0., Held { to: [0, 1, 0], slow })[1]).last().unwrap();
        let mut r = Roam::default();
        assert_eq!((speed(&mut r, true), speed(&mut r, false)), (6., 36.));
        r.faster(2);
        assert_eq!(speed(&mut r, false), 48.);
        r.faster(-100);
        assert_eq!(speed(&mut r, false), 6.);
        r.faster(100);
        assert_eq!(speed(&mut r, false), 120.);
    }

    #[test]
    fn it_stays_over_what_is_recorded() {
        let room = Room { from: [0.; 2], to: [1000., 1000.], ground: 200. };
        assert_eq!(room.keep([500., 500., 900.]), Some([500., 500., 900.]));
        assert_eq!(room.keep([-50., 1200., 0.]), Some([0., 1000., 72.]));
        assert_eq!(room.keep([500., 500., 90_000.]), Some([500., 500., 5200.]));
        assert_eq!(room.keep([500., 60_000., 900.]), None);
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
