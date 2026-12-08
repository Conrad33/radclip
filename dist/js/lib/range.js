// The clip range on the seek bar: setting its ends, dragging them, which end a press picks up, and
// where the two time labels go. Pure functions, tested in test/range.test.js.

/** @typedef {{ s: number, e: number }} Range start and end, seconds */

/** How far the other end moves when setting one end would leave nothing between them, seconds. */
const PUSH = 10;

/**
 * Sets the start ('s') or end ('e') to t. When that would put the start at or after the end, the other
 * end moves PUSH seconds away, within the video.
 * @param {Range} r @param {'s' | 'e'} which @param {number} t @param {number} dur
 * @returns {Range}
 */
export function setEdge(r, which, t, dur) {
  if (which === 's') return { s: t, e: r.e <= t ? Math.min(dur, t + PUSH) : r.e };
  return { s: r.s >= t ? Math.max(0, t - PUSH) : r.s, e: t };
}

/**
 * Drags one end to t: kept inside the video, and at least `gap` (a frame) from the other end.
 * @param {Range} r @param {'s' | 'e'} which @param {number} t @param {number} dur @param {number} gap
 * @returns {Range}
 */
export function dragEdge(r, which, t, dur, gap) {
  t = Math.max(0, Math.min(dur, t));
  return which === 's' ? { s: Math.min(t, r.e - gap), e: r.e } : { s: r.s, e: Math.max(t, r.s + gap) };
}

/**
 * Which end a press at x picks up: the nearer one within `tol` pixels, or null. When both ends are at the
 * same spot, a press left of it takes the start (so the range can open either way).
 * @param {number} x @param {number} xs the start's position @param {number} xe the end's
 * @param {number} [tol] @returns {'s' | 'e' | null}
 */
export function grabEdge(x, xs, xe, tol = 10) {
  const ds = Math.abs(x - xs), de = Math.abs(x - xe);
  if (Math.min(ds, de) > tol) return null;
  return ds < de || (ds === de && x < xs) ? 's' : 'e';
}

/**
 * Where the two time labels' centres go, in pixels: over their ends, kept `half` (half a label) inside
 * the bar, and when closer than `gap`, moved apart around their midpoint so both stay readable.
 * @param {number} a the start's position @param {number} b the end's @param {number} width the bar's
 * @param {number} [half] @param {number} [gap] @returns {[number, number]}
 */
export function labelSpots(a, b, width, half = 34, gap = 74) {
  const inside = (/** @type {number} */ x, /** @type {number} */ m) => Math.max(m, Math.min(width - m, x));
  let xa = inside(a, half), xb = inside(b, half);
  if (xb - xa < gap) { const m = inside((xa + xb) / 2, half + gap / 2); xa = m - gap / 2; xb = m + gap / 2 }
  return [xa, xb];
}
