// The player's rules: where seeking may go, which time the seek bar shows, when Next works, playback
// speeds, timeline preview placement and fitting the video to whole pixels. Pure functions, tested in
// test/player.test.js.

/** Playback speeds, slowest first; Normal is 1. */
export const RATES = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];

/** A speed as the menu shows it. @param {number} r */
export const rateLabel = r => r === 1 ? 'Normal' : r + '×';

/** The speed d steps faster (+) or slower (-) than r, within the list; from Normal when r isn't in it.
    @param {number} r @param {number} d */
export function stepRate(r, d) {
  const i = RATES.indexOf(r);
  return RATES[Math.max(0, Math.min(RATES.length - 1, (i < 0 ? RATES.indexOf(1) : i) + d))];
}

/** What a seek by s seconds says on screen: +5 s, −10 s. @param {number} s */
export const seekText = s => (s > 0 ? '+' : '−') + Math.abs(s) + ' s';

/**
 * Where a seek to t lands: inside the video, and inside the clip while one is open (except while one
 * of its ends is being dragged, which has to reach past it).
 * @param {number} t @param {number} dur
 * @param {{ on: boolean, s: number, e: number, drag: string | null }} clip
 */
export function seekLimit(t, dur, clip) {
  t = Math.max(0, Math.min(t, dur));
  return clip.on && !clip.drag ? Math.min(Math.max(t, clip.s), clip.e) : t;
}

/** Whether play should start over from the clip's start: a clip is open and the frame shown is its last
    (within a frame). @param {{ on: boolean, s: number, e: number }} clip @param {number} t @param {number} fd */
export const restartsClip = (clip, t, fd) => clip.on && t >= clip.e - (fd || 0.02);

/**
 * The time the seek bar and clock show: the drag position while dragging; the target while a seek is
 * under way; when paused, the frame actually on screen (the element's time can sit part way into it);
 * otherwise the element's time.
 * @param {{ scrubT: number | null, seeking: boolean, pos: number | null, paused: boolean, cur: number | null, time: number }} o
 */
export function shownTime({ scrubT, seeking, pos, paused, cur, time }) {
  if (scrubT != null) return scrubT;
  if (seeking && pos != null) return pos;
  if (paused && cur != null && !seeking) return cur;
  return time;
}

/**
 * Whether Next has nowhere to go: nothing open; the last video when not shuffling (unless autoplay
 * loops the folder); or fewer than two videos when shuffling without looping.
 * @param {{ idx: number, count: number, shuffle: boolean, auto: boolean, loopAll: boolean }} o
 */
export function nextDisabled({ idx, count, shuffle, auto, loopAll }) {
  if (idx < 0) return true;
  if (shuffle) return count < 2 && !loopAll;
  return idx >= count - 1 && !(auto && loopAll);
}

/** Whether the controls may hide: playing, and nothing being dragged or open.
    @param {{ paused: boolean, scrub: boolean, menuOpen: boolean, clipOpen: boolean, infoOpen: boolean }} o */
export const mayIdle = o => !o.paused && !o.scrub && !o.menuOpen && !o.clipOpen && !o.infoOpen;

/** How far along the bar a pointer at x is, 0 to 1. @param {number} x @param {number} left @param {number} width */
export const fracAt = (x, left, width) => Math.min(1, Math.max(0, (x - left) / width));

/** A popup's centre over the bar at x, kept `half` its width inside it. @param {number} x @param {number} half @param {number} width */
export const centreIn = (x, half, width) => Math.min(Math.max(x, half), width - half);

/**
 * The timeline preview's cell in the sprite sheet for a point f (0 to 1) along a video, as a CSS
 * background position.
 * @param {{ count: number, interval: number, cols: number, w: number, h: number }} sheet @param {number} f @param {number} dur
 */
export function spriteAt(sheet, f, dur) {
  const i = Math.min(sheet.count - 1, Math.floor(f * dur / sheet.interval));
  return `${-(i % sheet.cols) * sheet.w}px ${-Math.floor(i / sheet.cols) * sheet.h}px`;
}

/**
 * The video's box, fitted like object-fit:contain but on whole screen pixels: its size rounds to whole
 * device pixels, and its corner is rounded from the window's corner (which sits on a whole pixel), not
 * the player's. Left to the browser, a fitted video can start part way into a pixel, which Windows'
 * video overlay and Chromium round differently, so the picture moved when the controls showed or hid.
 * @param {number} vw @param {number} vh the video's size
 * @param {{ left: number, top: number, width: number, height: number }} box the player, CSS pixels
 * @param {number} dpr device pixels per CSS pixel
 * @returns {{ left: number, top: number, width: number, height: number }} relative to the player, CSS pixels
 */
export function fitBox(vw, vh, box, dpr) {
  const k = Math.min(box.width / vw, box.height / vh), w = Math.round(vw * k * dpr), h = Math.round(vh * k * dpr);
  return {
    left: Math.round(box.left * dpr + (box.width * dpr - w) / 2) / dpr - box.left,
    top: Math.round(box.top * dpr + (box.height * dpr - h) / 2) / dpr - box.top,
    width: w / dpr, height: h / dpr,
  };
}
