// The player: play/pause, seeking and the seek bar, volume, speed, full screen, the controls showing
// and hiding, timeline previews, which panel is open, and the video's own events.
import { $, T, invoke, win, S, v, P, prog, menu, infop, hasRVFC, icon, osd, tgt, $in, up } from './core.js';
import { st, clip, curFile, nowT } from './state.js';
import { fmt } from '../lib/format.js';
import { tipHide, tipRefresh } from './tooltip.js';
import { load, nextIdx, prevIdx, shuffling } from './playlist.js';
import { thWatch } from './upnext-thumbs.js';
import { liveInfo, renderInfo, showInfo } from './info.js';
import { arm, step, holdStart, holdEnd } from './step.js';
import { clipOpen, clipTick, clipGrab, clipDragTo } from './clip.js';

const played = $('#played'), hov = $('#hov'), knob = $('#knob'), tip = $('#tip'), timeEl = $('#time'), vol = $in('#vol');
const RATES = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];

/* ---------- transport ---------- */
export function toggle() {
  if (st.idx < 0) return;
  if (v.paused) { st.pos = null; if (clip.on && nowT() >= clip.e - (st.fd || 0.02)) v.currentTime = clip.s; v.play().catch(() => {}) } else v.pause();
}
// with a clip open, seeking stays inside it (except while dragging its ends)
const clampT = t => clip.on && !clip.drag ? Math.min(Math.max(t, clip.s), clip.e) : t;
export function seekTo(t) { if (st.idx < 0 || !isFinite(v.duration)) return; st.pos = null; v.currentTime = clampT(Math.max(0, Math.min(t, v.duration))) }
/* while dragging: the bar follows the pointer, and only the newest position is fetched (no queue of seeks) */
let scrubT = null, seekNext = null, scrubDone = false;
export function scrubSeek(t) {
  if (st.idx < 0 || !isFinite(v.duration)) return;
  t = clampT(Math.max(0, Math.min(t, v.duration))); scrubT = t; st.pos = null; ui();
  if (v.seeking) { seekNext = t; return }
  v.currentTime = t;
}
function scrubEnd() { if (v.seeking || seekNext != null) scrubDone = true; else scrubT = null; ui() }
export function seekBy(s) { seekTo(v.currentTime + s); osd((s > 0 ? '+' : '−') + Math.abs(s) + ' s') }
/** The next (1) or previous (-1) video. */
export function go(d) { const j = d > 0 ? nextIdx(true) : prevIdx(); if (j >= 0 && j < st.files.length) load(j) }
/** Redraws the seek bar and time for the frame on screen (or the one being sought to). */
export function ui() {
  const d = v.duration;
  const t = scrubT != null ? scrubT : (v.seeking && st.pos != null) ? st.pos : (v.paused && st.cur != null && !v.seeking) ? st.cur : v.currentTime;
  const p = d ? Math.min(1, t / d) : 0;
  played.style.width = p * 100 + '%'; knob.style.left = p * 100 + '%';
  timeEl.textContent = fmt(t) + ' / ' + fmt(d);
  liveInfo(t);
  clipTick(t);
}
function setBtn(id, iconId, label) { const b = $(id); b.innerHTML = icon(iconId); b.dataset.tip = label; b.setAttribute('aria-label', label); tipRefresh() }
export function btnState() {
  setBtn('#play', v.paused ? 'play' : 'pause', v.paused ? 'Play' : 'Pause');
  const { files, idx, auto, loopAll } = st;
  $in('#prev').disabled = prevIdx() < 0;
  $in('#next').disabled = idx < 0 || (!shuffling() && idx >= files.length - 1 && !(auto && loopAll)) || (shuffling() && files.length < 2 && !loopAll);
}
export function volUI() { const m = v.muted || v.volume === 0; setBtn('#mute', m ? 'voff' : 'von', m ? 'Unmute' : 'Mute'); vol.value = String(m ? 0 : v.volume); vol.style.setProperty('--v', (m ? 0 : v.volume) * 100 + '%') }
export function menuUI() { menu.innerHTML = '<div class="mh">Playback speed</div>' + RATES.map(r => `<button data-r="${r}" class="${r === st.rate ? 'on' : ''}">${r === 1 ? 'Normal' : r + '×'}</button>`).join(''); $('#spd').textContent = st.rate + '×' }
function setRate(r) { st.rate = r; v.playbackRate = r; v.defaultPlaybackRate = r; S.set('rate', r); menuUI(); osd(r + '×') }
export function bumpRate(d) { const i = RATES.indexOf(st.rate); const j = Math.max(0, Math.min(RATES.length - 1, (i < 0 ? 3 : i) + d)); setRate(RATES[j]) }
let fsOn = false;
export function isFullscreen() { return fsOn }
export async function fullscreen(on) {
  if (typeof on !== 'boolean') on = !fsOn;
  try { await win.setFullscreen(on); fsOn = on } catch (e) {}
  fsUI();
}
export function fsUI() { setBtn('#fs', fsOn ? 'fsx' : 'fs', fsOn ? 'Exit full screen' : 'Full screen') }
function flash(id) { const f = $('#flash'); f.innerHTML = icon(id); f.classList.remove('go'); void f.offsetWidth; f.classList.add('go') }
/** Shows the controls, and hides them again after 2.5 s of no movement while playing. */
let idleT;
export function idleKick() { P.classList.remove('idle'); clearTimeout(idleT); idleT = setTimeout(() => { if (!v.paused && !st.scrub && !menu.classList.contains('on') && !clip.on && infop.hidden) { P.classList.add('idle'); tipHide() } }, 2500) }

/* ---------- panels: only one of the info panel, clip box, speed menu and up next list is open ---------- */
export function closeOthers(keep) {
  if (keep !== 'info' && !infop.hidden) showInfo(false);
  if (keep !== 'clip' && clip.on) clipOpen(false);
  if (keep !== 'speed') menu.classList.remove('on');
  if (keep !== 'side') $('#app').classList.remove('showside');
}
export function side(on) {
  if (typeof on !== 'boolean') on = !$('#app').classList.contains('showside');
  if (on) { if (clip.busy) return; closeOthers('side') }
  $('#app').classList.toggle('showside', on); $('#lst').classList.toggle('on', on); if (on) requestAnimationFrame(thWatch);
}

/* ---------- video events ---------- */
v.addEventListener('loadeddata', arm);
v.addEventListener('loadedmetadata', () => {
  const r = st.resumeAt;
  if (r && curFile() && curFile().path === r.path) { if (!r.playing) v.pause(); v.currentTime = Math.min(r.at, v.duration || 0); st.resumeAt = null }
  ui(); renderInfo(); th = null; thumb.classList.remove('ready'); loadThumbs();
});
v.addEventListener('timeupdate', () => { if (!hasRVFC || v.paused) ui() });
v.addEventListener('seeked', () => { if (seekNext != null) { const t = seekNext; seekNext = null; v.currentTime = t; return } if (scrubDone) { scrubDone = false; scrubT = null } if (!hasRVFC) { st.cur = v.currentTime; st.pos = null } ui() });
v.addEventListener('play', () => { if (st.probing) return; btnState(); flash('play'); idleKick() });
v.addEventListener('pause', () => { if (st.probing) return; btnState(); flash('pause'); P.classList.remove('idle') });
v.addEventListener('volumechange', () => { if (st.probing) return; volUI(); S.set('vol', v.volume); S.set('muted', v.muted) });
v.addEventListener('ended', () => { const j = st.auto ? nextIdx(false) : -1; if (j >= 0) load(j); else btnState() });
v.addEventListener('error', () => { if (v.getAttribute('src')) { $('#err').hidden = false; P.classList.remove('starting') } });
// the controls appear with the first frame, not before it
v.addEventListener('loadeddata', () => P.classList.remove('starting'));

/* ---------- controls ---------- */
$('#play').onclick = toggle;
$('#prev').onclick = () => go(-1); $('#next').onclick = () => go(1);
for (const [id, dir] of /** @type {[string, number][]} */ ([['#fb', -1], ['#ff', 1]])) {
  const b = $(id);
  b.addEventListener('pointerdown', e => { if (e.button === 0) { b.setPointerCapture(e.pointerId); holdStart(dir) } });
  for (const ev of ['pointerup', 'pointercancel', 'lostpointercapture']) b.addEventListener(ev, holdEnd);
  b.onclick = e => { if (e.detail === 0) step(dir) };  // Enter/Space on the focused button
}
$('#mute').onclick = () => { v.muted = !v.muted; if (!v.muted && v.volume === 0) v.volume = .5 };
vol.oninput = () => { v.volume = +vol.value; v.muted = +vol.value === 0; vol.style.setProperty('--v', +vol.value * 100 + '%') };
$('#fs').onclick = () => fullscreen();
$('#lst').onclick = e => { e.stopPropagation(); side() };
$('#sclose').onclick = () => side(false);
$('#spd').onclick = e => { e.stopPropagation(); const on = !menu.classList.contains('on'); if (on) { if (clip.busy) return; closeOthers('speed') } menu.classList.toggle('on', on) };
menu.onclick = e => { const b = up(e, '[data-r]'); if (b) { setRate(Number(b.dataset.r)); menu.classList.remove('on') } };
document.addEventListener('click', e => { if (!up(e, '#menu,#spd')) menu.classList.remove('on') });
document.addEventListener('fullscreenchange', fsUI);
// a click on the video plays or pauses (or closes the open menu or list); a double click toggles full screen
P.addEventListener('click', e => { if (!tgt(e).isConnected || up(e, '.controls,.menu,.clipbox,.empty-state,.err,.snack,.infop,.wbar')) return; if (menu.classList.contains('on')) { menu.classList.remove('on'); return } if ($('#app').classList.contains('showside')) { side(false); return } toggle() });
P.addEventListener('dblclick', e => { if (up(e, '.controls,.empty-state,.snack,.infop,.wbar')) return; fullscreen() });
P.addEventListener('pointermove', idleKick);
P.addEventListener('pointerleave', () => { if (!v.paused && !st.scrub) P.classList.add('idle') });

/* ---------- seek bar ---------- */
const frac = e => { const r = prog.getBoundingClientRect(); return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) };
prog.addEventListener('pointermove', e => {
  const r = prog.getBoundingClientRect(), f = frac(e);
  hov.style.width = f * 100 + '%';
  tip.style.left = Math.min(Math.max(f * r.width, 32), r.width - 32) + 'px';
  tip.textContent = fmt(f * (v.duration || 0));
  thumbAt(f, r.width);
  if (clip.drag) { clipDragTo(f * v.duration); return }
  if (st.scrub) scrubSeek(f * v.duration);
});
prog.addEventListener('pointerdown', e => { if (st.idx < 0) return; if (clipGrab(e)) return; st.scrub = true; prog.classList.add('drag'); prog.setPointerCapture(e.pointerId); scrubSeek(frac(e) * v.duration) });
const endScrub = () => { if (!st.scrub) return; st.scrub = false; clip.drag = null; prog.classList.remove('drag'); scrubEnd() };
prog.addEventListener('pointerup', endScrub); prog.addEventListener('pointercancel', endScrub);
prog.addEventListener('pointerleave', () => { if (!st.scrub) hov.style.width = '0' });

/* ---------- timeline previews (a sprite sheet the app makes per video) ---------- */
const thumb = $('#thumb'); let th = /** @type {(Thumbs & { file: string }) | null} */ (null);
function thumbAt(f, W) {
  if (!th || !curFile() || th.file !== curFile().path) { thumb.classList.remove('ready'); return }
  const i = Math.min(th.count - 1, Math.floor(f * (v.duration || 0) / th.interval));
  thumb.style.backgroundPosition = `${-(i % th.cols) * th.w}px ${-Math.floor(i / th.cols) * th.h}px`;
  thumb.style.left = Math.min(Math.max(f * W, th.w / 2), W - th.w / 2) + 'px';
}
function loadThumbs() {
  const f = curFile(); if (!f || !v.videoWidth || !isFinite(v.duration)) return;
  const path = f.path, still = () => curFile() && curFile().path === path;
  setTimeout(() => {
    if (!still()) return;
    invoke('thumbs', { path, duration: v.duration, w: v.videoWidth, h: v.videoHeight }).then(t => {
      if (!still()) return;
      th = { ...t, file: path };
      thumb.style.width = t.w + 'px'; thumb.style.height = t.h + 'px';
      thumb.style.backgroundImage = `url("${T.core.convertFileSrc(t.sheet)}")`;
      thumb.style.backgroundSize = `${t.cols * t.w}px ${t.rows * t.h}px`;
      thumb.classList.add('ready');
    }).catch(() => {});
  }, 400);
}

/* ---------- the video's box ----------
   Fitted like object-fit:contain, but on whole screen pixels. Left to the browser, a fitted video can
   start part way into a pixel, which Windows' video overlay and Chromium's own drawing round
   differently, so the picture moved a pixel whenever the controls showed or hid. */
function fitVideo() {
  const vw = v.videoWidth, vh = v.videoHeight;
  if (!vw || !vh) { v.removeAttribute('style'); return }
  const r = P.getBoundingClientRect(), d = devicePixelRatio || 1;
  const k = Math.min(r.width / vw, r.height / vh), w = Math.round(vw * k * d), h = Math.round(vh * k * d);
  // rounded from the window's corner, which sits on a whole pixel, not the player's
  const x = Math.round(r.left * d + (r.width * d - w) / 2) / d - r.left, y = Math.round(r.top * d + (r.height * d - h) / 2) / d - r.top;
  Object.assign(v.style, { inset: 'auto', left: x + 'px', top: y + 'px', width: w / d + 'px', height: h / d + 'px', objectFit: 'fill' });
}
new ResizeObserver(fitVideo).observe(P);
v.addEventListener('loadedmetadata', fitVideo); v.addEventListener('resize', fitVideo);
addEventListener('resize', fitVideo); // also when the screen's scale changes

/** Sets the saved volume and draws the controls' first state. */
export function initPlayer() {
  v.volume = S.get('vol', 1); v.muted = S.get('muted', false);
  menuUI(); volUI(); btnState(); fsUI(); ui();
}
