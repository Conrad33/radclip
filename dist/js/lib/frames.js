// Frame timing: frame lengths measured during playback, and the file's own frame start times
// (`ft`, seconds, ascending) once they are read. Pure functions, tested in test/frames.test.js.

/** Standard frame rates that a measured frame length is snapped to. */
export const STD = [23.976, 24, 25, 29.97, 30, 48, 50, 59.94, 60, 72, 90, 100, 119.88, 120, 144, 165, 240];

/** The middle value. @param {number[]} a */
export const median = a => {
  const s = [...a].sort((x, y) => x - y);
  return s[s.length >> 1];
};

/** A measured frame length, snapped to the nearest standard rate's when within 1.5%. @param {number} d */
export const snap = d => {
  const r = 1 / d;
  let best = d, err = 1;
  for (const s of STD) {
    const e = Math.abs(r - s) / s;
    if (e < err) { err = e; best = s }
  }
  return err < 0.015 ? 1 / best : d;
};

/** Index of the frame showing at time t: the nearest frame start, so small timestamp rounding or offset
    differences between the file and the player don't land on the frame before.
    @param {number[]} ft @param {number} t */
export function frameAt(ft, t) {
  let lo = 0, hi = ft.length - 1;
  while (lo < hi) {
    const m = (lo + hi + 1) >> 1;
    if (ft[m] <= t) lo = m; else hi = m - 1;
  }
  if (lo + 1 < ft.length && ft[lo + 1] - t < (ft[lo + 1] - ft[lo]) / 2) lo++;
  return lo;
}

/** Whether frames are unevenly spaced: over 2% of gaps differ from the median by more than a quarter.
    @param {number[] | null | undefined} ft */
export function isVfr(ft) {
  if (!ft || ft.length < 10) return false;
  const g = [];
  for (let i = 1; i < ft.length; i++) g.push(ft[i] - ft[i - 1]);
  const m = median(g);
  return g.filter(x => Math.abs(x - m) > m * 0.25).length > g.length * 0.02;
}

/** The exact time to seek to for the neighbouring frame (dir ±1) from t0, keeping t0's offset into its
    frame; null when it's past either end or t0 is too far from a frame start to trust. `fd` is the
    typical frame length, for the last frame.
    @param {number[]} ft @param {number} t0 @param {number} dir @param {number} [fd] */
export function ftTarget(ft, t0, dir, fd) {
  const i = frameAt(ft, t0), off = t0 - ft[i], j = i + dir;
  if (j < 0 || j >= ft.length) return null;
  const g = (j + 1 < ft.length ? ft[j + 1] : ft[j] + (fd || 1 / 30)) - ft[j];
  if (Math.abs(off) > g / 2) return null;
  return ft[j] + off + Math.min(0.001, g / 4);
}

/** Standard rates a variable-frame-rate recording is matched to. */
export const STD_FPS = [240, 165, 144, 120, 100, 90, 75, 60, 50, 48, 30, 25, 24, 20, 15, 12, 10];

/* The rate a recording runs at. With a variable frame rate the reported rate is an average (a 60 fps
   game recording that drops frames can report 38.986), so the rate comes from the frame timings instead:
   the average of the single-frame gaps (those within 1.5x of the shortest, leaving out dropped frames and
   idle stretches; averaging evens out timestamps rounded to the millisecond), then the nearest standard
   rate. Picking that rate keeps the recording's own frame timing, since export only resamples when the
   rate changes. */
/** @param {number[] | null | undefined} ft @param {number} avg */
export function srcRate(ft, avg) {
  if (!ft || ft.length < 40 || !isVfr(ft)) return avg;
  const g = [];
  for (let i = 1; i < ft.length; i++) if (ft[i] > ft[i - 1]) g.push(ft[i] - ft[i - 1]);
  g.sort((a, b) => a - b);
  const lo = g[Math.floor(g.length * 0.05)], one = g.filter(x => x <= lo * 1.5);
  const gap = one.reduce((a, b) => a + b, 0) / one.length;
  if (!(gap > 0)) return avg;
  const r = Math.max(avg, 1 / gap), s = STD_FPS.find(x => Math.abs(x - r) / x < 0.03);
  return s || Math.round(r);
}

/* ---------- frame numbers and stepping ---------- */

/** The frame number at time t: from the file's frame times once read, else time ÷ frame length (the
    measured one, or the reported rate's); null when neither is known.
    @param {number} t @param {number[] | null} ft @param {number} fd @param {number | null | undefined} fps */
export function frameIndex(t, ft, fd, fps) {
  if (ft) return frameAt(ft, t);
  const f = fd || (fps ? 1 / fps : 0);
  return f ? Math.round(t / f) : null;
}

/** After a frame step the counter follows the step itself, so each new frame is exactly ±1: the step's
    frame number while the time is still the step's, else null.
    @param {number | null} fIdx @param {number | null} fIdxT @param {number} t */
export const stepFrame = (fIdx, fIdxT, t) => fIdx != null && fIdxT != null && Math.abs(t - fIdxT) < 1e-4 ? fIdx : null;

/** Whether a step from t0 in direction dir reached a new frame (shown at mt).
    @param {number} mt @param {number} t0 @param {number} dir */
export const moved = (mt, t0, dir) => dir > 0 ? mt > t0 + 0.0001 : mt < t0 - 0.0001;

/** How far back to try, in turn, for the previous frame without frame times: just before this frame's
    start first, then further when timestamp rounding still shows this frame. @param {number} fd */
export const backTries = fd => [0.0005, fd * 0.25, fd * 0.5, fd, fd * 2];

/** The times to try, in turn, for the next frame without frame times: a frame on, then creeping
    forward by half frames. @param {number} t0 @param {number} fd */
export const forwardTries = (t0, fd) => Array.from({ length: 10 }, (_, k) => t0 + fd + 0.001 + k * fd * 0.5);

/** Holding back: how long to wait after a step so the pace stays even (at least 83 ms a frame, and no
    faster than the slowest recent step). @param {number[]} recent step times, ms @param {number} took this step's */
export const holdWait = (recent, took) => Math.max(0, Math.max(83, ...recent) - took);

/** Holding forward: the playback speed that shows about 12 frames a second. @param {number} fd */
export const holdRate = fd => Math.min(1, Math.max(0.0625, 12 * (fd || 1 / 30)));
