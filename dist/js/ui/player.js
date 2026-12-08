// The player: play/pause, seeking and the seek bar, volume, speed, full screen, the controls showing
// and hiding, timeline previews, the next and previous video card, which panel is open, and the video's
// own events.
import { $, T, invoke, win, S, v, P, prog, infop, hasRVFC, icon, osd, tgt, $in, up } from './core.js';
import { st, clip, curFile, nowT } from './state.js';
import { fmt } from '../lib/format.js';
import { stepRate, seekText, seekLimit, restartsClip, shownTime, nextDisabled, mayIdle, fracAt, centreIn, spriteAt, fitBox } from '../lib/player.js';
import { tipHide, tipRefresh } from './tooltip.js';
import { load, nextIdx, prevIdx, peekNext, shuffling } from './playlist.js';
import { thWatch, thGet } from './upnext-thumbs.js';
import { setUI, setOpen, setIsOpen } from './settings.js';
import { liveInfo, renderInfo, showInfo } from './info.js';
import { arm, step, holdStart, holdEnd } from './step.js';
import { clipOpen, clipTick, clipGrab, clipDragTo } from './clip.js';

const played = $('#played'), hov = $('#hov'), knob = $('#knob'), tip = $('#tip'), timeEl = $('#time'), vol = $in('#vol');

/* ---------- transport ---------- */
export function toggle() {
  if (st.idx < 0) return;
  if (v.paused) { st.pos = null; if (restartsClip(clip, nowT(), st.fd)) v.currentTime = clip.s; v.play().catch(() => {}) } else v.pause();
}
export function seekTo(t) { if (st.idx < 0 || !isFinite(v.duration)) return; st.pos = null; v.currentTime = seekLimit(t, v.duration, clip) }
/* while dragging: the bar follows the pointer, and only the newest position is fetched (no queue of seeks) */
let scrubT = null, seekNext = null, scrubDone = false;
export function scrubSeek(t) {
  if (st.idx < 0 || !isFinite(v.duration)) return;
  t = seekLimit(t, v.duration, clip); scrubT = t; st.pos = null; ui();
  if (v.seeking) { seekNext = t; return }
  v.currentTime = t;
}
function scrubEnd() { if (v.seeking || seekNext != null) scrubDone = true; else scrubT = null; ui() }
export function seekBy(s) { seekTo(v.currentTime + s); osd(seekText(s)) }
/** The next (1) or previous (-1) video. */
export function go(d) { const j = d > 0 ? nextIdx(true) : prevIdx(); if (j >= 0 && j < st.files.length) load(j) }
/** Redraws the seek bar and time for the frame on screen (or the one being sought to). */
export function ui() {
  const d = v.duration;
  const t = shownTime({ scrubT, seeking: v.seeking, pos: st.pos, paused: v.paused, cur: st.cur, time: v.currentTime });
  const p = d ? Math.min(1, t / d) : 0;
  played.style.width = p * 100 + '%'; knob.style.left = p * 100 + '%';
  timeEl.textContent = fmt(t) + ' / ' + fmt(d);
  liveInfo(t);
  clipTick(t);
}
function setBtn(id, iconId, label) { const b = $(id); b.innerHTML = icon(iconId); b.dataset.tip = label; b.setAttribute('aria-label', label); tipRefresh() }
export function btnState() {
  setBtn('#play', v.paused ? 'play' : 'pause', v.paused ? 'Play' : 'Pause');
  $in('#prev').disabled = prevIdx() < 0;
  $in('#next').disabled = nextDisabled({ idx: st.idx, count: st.files.length, shuffle: shuffling(), auto: st.auto, loopAll: st.loopAll });
}
export function volUI() { const m = v.muted || v.volume === 0; setBtn('#mute', m ? 'voff' : 'von', m ? 'Unmute' : 'Mute'); vol.value = String(m ? 0 : v.volume); vol.style.setProperty('--v', (m ? 0 : v.volume) * 100 + '%') }
export function setRate(r) { st.rate = r; v.playbackRate = r; v.defaultPlaybackRate = r; S.set('rate', r); setUI(); osd(r + '×') }
export function bumpRate(d) { setRate(stepRate(st.rate, d)) }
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
export function idleKick() { P.classList.remove('idle'); clearTimeout(idleT); idleT = setTimeout(() => { if (mayIdle({ paused: v.paused, scrub: st.scrub, menuOpen: setIsOpen(), clipOpen: clip.on, infoOpen: !infop.hidden })) { P.classList.add('idle'); tipHide() } }, 2500) }

/* ---------- panels: only one of the info panel, clip box, settings menu and up next list is open ---------- */
export function closeOthers(keep) {
  if (keep !== 'info' && !infop.hidden) showInfo(false);
  if (keep !== 'clip' && clip.on) clipOpen(false);
  if (keep !== 'settings') setOpen(false);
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
/* the volume slider and frame buttons open on hover, and stay open until the pointer leaves the controls'
   row (up onto the timeline, or out of the player) or reaches the right-hand buttons */
const opening = [$('.vol'), $('#tpill')], row = $('.controls .row');
for (const g of opening) g.addEventListener('pointerenter', () => g.classList.add('open'));
const shut = () => opening.forEach(g => g.classList.remove('open'));
row.addEventListener('pointerleave', shut);
/** @type {HTMLElement} */ (row.lastElementChild).addEventListener('pointerenter', shut);
/* hovering next or previous video shows that video's thumbnail and the shortcut, centred over the button */
const vcard = $('#vcard');
function cardShow(b, d) {
  const j = d > 0 ? peekNext() : prevIdx(), f = st.files[j];
  if (b.disabled || !f) { vcard.classList.remove('on'); return }
  const r = thGet(f);
  $('#vcw').textContent = d > 0 ? 'NEXT' : 'PREVIOUS'; $('#vck').textContent = (b.dataset.key || '').toUpperCase();
  $('#vct').innerHTML = r && r.p ? `<img src="${T.core.convertFileSrc(r.p)}" alt="">` : '';
  vcard.classList.add('on');
  const pr = P.getBoundingClientRect(), br = b.getBoundingClientRect();
  vcard.style.left = centreIn(br.left + br.width / 2 - pr.left, vcard.offsetWidth / 2 + 8, pr.width) - vcard.offsetWidth / 2 + 'px';
}
for (const [id, d] of /** @type {[string, number][]} */ ([['#prev', -1], ['#next', 1]])) {
  const b = $in(id);
  b.addEventListener('pointerenter', () => cardShow(b, d));
  for (const ev of ['pointerleave', 'pointerdown']) b.addEventListener(ev, () => vcard.classList.remove('on'));
}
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
document.addEventListener('fullscreenchange', fsUI);
// a click on the video plays or pauses (or closes the open menu or list); a double click toggles full screen
P.addEventListener('click', e => { if (!tgt(e).isConnected || up(e, '.controls,.menu,.clipbox,.empty-state,.err,.snack,.infop,.wbar')) return; if (setIsOpen()) { setOpen(false); return } if ($('#app').classList.contains('showside')) { side(false); return } toggle() });
P.addEventListener('dblclick', e => { if (up(e, '.controls,.empty-state,.snack,.infop,.wbar')) return; fullscreen() });
P.addEventListener('pointermove', idleKick);
P.addEventListener('pointerleave', () => { if (!v.paused && !st.scrub) P.classList.add('idle') });

/* ---------- seek bar ---------- */
const frac = e => { const r = prog.getBoundingClientRect(); return fracAt(e.clientX, r.left, r.width) };
prog.addEventListener('pointermove', e => {
  const r = prog.getBoundingClientRect(), f = frac(e);
  hov.style.width = f * 100 + '%';
  tip.style.left = centreIn(f * r.width, 32, r.width) + 'px';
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
  thumb.style.backgroundPosition = spriteAt(th, f, v.duration || 0);
  thumb.style.left = centreIn(f * W, th.w / 2, W) + 'px';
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

/* ---------- the video's box: fitted to whole screen pixels (see fitBox) ---------- */
function fitVideo() {
  const vw = v.videoWidth, vh = v.videoHeight;
  if (!vw || !vh) { v.removeAttribute('style'); return }
  const b = fitBox(vw, vh, P.getBoundingClientRect(), devicePixelRatio || 1);
  Object.assign(v.style, { inset: 'auto', left: b.left + 'px', top: b.top + 'px', width: b.width + 'px', height: b.height + 'px', objectFit: 'fill' });
}
new ResizeObserver(fitVideo).observe(P);
v.addEventListener('loadedmetadata', fitVideo); v.addEventListener('resize', fitVideo);
addEventListener('resize', fitVideo); // also when the screen's scale changes

/** Sets the saved volume and draws the controls' first state. */
export function initPlayer() {
  v.volume = S.get('vol', 1); v.muted = S.get('muted', false);
  setUI(); volUI(); btnState(); fsUI(); ui();
}
