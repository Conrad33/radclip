// Frame tracking during playback, and stepping frame by frame (also with variable frame rate video).
import { v, hasRVFC, sleep } from './core.js';
import { st, clip, nowT } from './state.js';
import { median, snap, ftTarget as ftTargetIn } from '../lib/frames.js';
import { ui } from './player.js';
import { liveInfo, loadFrameTimes, idxFromTime } from './info.js';

/* ---------- frame tracking ---------- */
let vfc = 0;
function onFrame(now, md) {
  const mt = md.mediaTime;
  if (st.lastMT != null && !v.seeking && !v.paused) {
    const d = mt - st.lastMT, n = md.presentedFrames - st.lastPF;
    if (d > 0.001 && d < 0.25 && (isNaN(n) || n === 1)) {
      st.samples.push(d); if (st.samples.length > 90) st.samples.shift();
      if (st.samples.length >= 6) st.fd = snap(median(st.samples));
    }
  }
  st.lastMT = mt; st.lastPF = md.presentedFrames; st.cur = mt;
  if (!v.seeking) st.pos = null;
  ui();
  vfc = v.requestVideoFrameCallback(onFrame);
}
/** Starts following frames as they're shown (once a video's first frame has loaded). */
export function arm() { if (!hasRVFC) return; if (vfc) v.cancelVideoFrameCallback(vfc); vfc = v.requestVideoFrameCallback(onFrame) }
/** The typical frame length, measured by playing a moment muted if it isn't known yet. */
async function ensureFd() {
  if (st.fd) return st.fd;
  if (!hasRVFC) { st.fd = 1 / 30; return st.fd }
  const c0 = nowT(), wasMuted = v.muted;
  st.probing = true; v.muted = true;
  await v.play().catch(() => {});
  await new Promise(/** @param {(x?: unknown) => void} r */ r => { const t0 = performance.now(); const chk = () => (st.samples.length >= 6 || performance.now() - t0 > 1500) ? r() : setTimeout(chk, 25); chk() });
  v.pause(); v.muted = wasMuted;
  if (!st.fd) st.fd = 1 / 30;
  st.cur = c0; st.pos = null; v.currentTime = c0 + 0.001;
  setTimeout(() => st.probing = false, 0);
  return st.fd;
}

/* ---------- stepping ----------
   By real frames, so it also works when frames aren't evenly spaced (variable frame rate).
   Back: seek to just before the current frame's start, which always shows the previous frame.
   Forward: seek ahead one typical frame; if the same frame is still showing, creep forward until a new one appears.
   Presses queue up and each waits for its frame to be shown, so fast clicks never land on the same frame. */
let stepQ = 0;
export function step(n) {
  if (st.idx < 0 || !isFinite(v.duration)) return;
  if (!v.paused) v.pause();
  stepQ = Math.max(-3, Math.min(3, stepQ + n));
  if (!st.stepping) runSteps();
}
/* Holding the key or button: one step right away, then keep stepping (each waiting for its frame)
   until released. Repeats aren't queued, so it stops the moment you let go.
   Forward: after the first step, play slowly (about 12 frames a second, muted). Playing decodes frames in
   order, so the pace is steady; stepping would re-decode from the last keyframe every frame, getting slower
   the further from it. Back can't play in reverse, so it steps at a steady pace set by the slowest recent step. */
let held = 0, repeat = 0, holdT = 0, hp = /** @type {{ muted: boolean, rate: number } | null} */ (null), hpT = 0;
/** The direction being held (-1, 1), or 0. */
export function heldDir() { return held }
export function holdStart(dir) {
  if (held === dir) return;
  held = dir; step(dir); clearTimeout(holdT);
  holdT = setTimeout(() => { if (held !== dir) return; if (dir > 0 && hasRVFC) holdPlay(); else { repeat = dir; if (!st.stepping) runSteps() } }, 300);
}
export function holdEnd() { held = 0; repeat = 0; clearTimeout(holdT); stopHoldPlay() }
async function holdPlay() {
  while (st.stepping) await sleep(10);
  if (held !== 1 || hp) return;
  await ensureFd();
  if (held !== 1) return;
  const hi = clip.on ? clip.e : v.duration, end = () => nowT() >= hi - (st.fd || 0.02) * 1.5;
  if (end()) return;
  hp = { muted: v.muted, rate: v.playbackRate }; st.probing = true; st.fIdx = null;
  v.muted = true; v.playbackRate = Math.min(1, Math.max(0.0625, 12 * (st.fd || 1 / 30)));
  v.play().catch(() => {});
  hpT = setInterval(() => { if (end()) stopHoldPlay() }, 15);
}
function stopHoldPlay() {
  if (!hp) return;
  clearInterval(hpT); v.pause(); v.muted = hp.muted; v.playbackRate = hp.rate; hp = null; st.pos = null;
  setTimeout(() => { st.probing = false; ui() }, 0);
}
addEventListener('blur', holdEnd);
async function runSteps() {
  st.stepping = true;
  try {
    loadFrameTimes();
    await ensureFd();
    const durs = [];
    while (stepQ !== 0 || repeat) {
      const dir = stepQ ? Math.sign(stepQ) : repeat; if (stepQ) stepQ -= dir;
      const t0 = performance.now(), ok = await stepOne(dir), el = performance.now() - t0;
      if (!ok) { stepQ = 0; repeat = 0; break }
      durs.push(el); if (durs.length > 6) durs.shift();
      // held back: keep an even pace instead of speeding up and slowing down with keyframe distance
      if (repeat && !stepQ) { const w = Math.max(83, ...durs) - el; if (w > 0) await sleep(w) }
    }
  } finally { st.stepping = false; st.pos = null; ui() }
}
function seekFrame(t) {
  return new Promise(res => {
    // done only once the seek has finished AND the new frame is painted (either can come first)
    let done = false, seeked = false, mt = /** @type {number | null} */ (null);
    const finish = x => { if (done) return; done = true; res(x) };
    if (hasRVFC) v.requestVideoFrameCallback((now, md) => { mt = md.mediaTime; if (seeked) finish(mt) });
    v.addEventListener('seeked', () => { seeked = true; if (mt != null || !hasRVFC) finish(mt != null ? mt : v.currentTime); else setTimeout(() => finish(nowT()), 60) }, { once: true });
    st.pos = t; v.currentTime = t; ui();
  });
}
function noteStep(t0, mt, dir) {
  const base = (st.fIdx != null && st.fIdxT != null && Math.abs(t0 - st.fIdxT) < 1e-4) ? st.fIdx : idxFromTime(t0);
  if (base == null) { st.fIdx = null; return }
  st.fIdx = Math.max(0, base + dir); st.fIdxT = mt;
}
// exact time to seek to for the neighbouring frame, from the file's frame list (null if not loaded)
const ftTarget = (t0, dir) => st.ft ? ftTargetIn(st.ft, t0, dir, st.fd) : null;
async function stepOne(dir) {
  const d = st.fd || 1 / 30, lo = clip.on ? clip.s : 0, hi = clip.on ? clip.e : v.duration;
  const t0 = nowT();
  const moved = mt => dir > 0 ? mt > t0 + 0.0001 : mt < t0 - 0.0001;
  const done = mt => { noteStep(t0, mt, dir); liveInfo(mt, true); return true };
  if (dir < 0 && t0 <= lo + 0.0005) return false;
  const tg = ftTarget(t0, dir);
  if (tg != null && (dir < 0 || tg < hi)) { const mt = await seekFrame(Math.max(lo, tg)); if (moved(mt)) return done(mt) }
  if (dir < 0) {
    // just before this frame's start; if that still shows this frame (timestamp rounding), reach further back
    for (const back of [0.0005, d * 0.25, d * 0.5, d, d * 2]) {
      const mt = await seekFrame(Math.max(lo, t0 - back));
      if (moved(mt)) return done(mt);
      if (t0 - back <= lo) break;
    }
    return false;
  }
  let t = t0 + d + 0.001;
  for (let k = 0; k < 10; k++) {
    if (t >= hi) { if (hi < v.duration) await seekFrame(hi); return false }
    const mt = await seekFrame(t);
    if (moved(mt)) return done(mt);
    t += d * 0.5;
  }
  return false;
}
