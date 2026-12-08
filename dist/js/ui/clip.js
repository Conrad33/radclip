// The clip tool: the range on the seek bar, the clip box (format, max size, quality), previewing the
// chosen audio tracks, and exporting. The size and quality maths is in lib/clip.js.
import { $, T, invoke, S, v, P, prog, osd, tgt, $in, up } from './core.js';
import { st, clip, curFile, nowT } from './state.js';
import { fmt3, esc, mbStr, fpsStr, dirOf } from '../lib/format.js';
import { FMTN, resChoices, fpsChoices, defaultAudio as defaultAudioFor, isShadowPlayPair, planClip, encInfo as encInfoFor,
  parseMb, clipSource, isCustom as isCustomFor, nearestOption, lenText, trackText, toggleTrack, resAfterFormat,
  exportOpts, exportError, savePath, syncStep } from '../lib/clip.js';
import { setEdge, dragEdge, grabEdge, labelSpots } from '../lib/range.js';
import { tipHide } from './tooltip.js';
import { closeOthers, idleKick, scrubSeek } from './player.js';
import { loadProbe, loadFrameTimes } from './info.js';
import { refreshList } from './playlist.js';
import { diagLink } from './about.js';

const cbox = $('#clipbox');
const fpsKey = () => curFmt() === 'gif' ? 'qFpsGif' : 'qFps';
const audTracks = () => ((st.probe && st.probe.tracks) || []).filter(t => t.kind === 'Audio');
function clipSrc() {
  const track = ((st.probe && st.probe.tracks) || []).find(t => t.kind === 'Video');
  return clipSource({ videoWidth: v.videoWidth, videoHeight: v.videoHeight, track, fd: st.fd, ft: st.ft });
}
/* Format is always shown; Quality (resolution, frame rate, audio) is Auto unless you change one of them.
   Each setting is Auto on its own, so Auto ones keep adapting to the format and size. */
const curFmt = () => S.get('clipFormat', 'av1');
const qRes = () => String(S.get('qRes', 'auto')), qFps = () => String(S.get(fpsKey(), 'auto'));
const clipAud = () => curFmt() === 'gif' ? [] : (clip.aSel || defaultAudio());
const isCustom = () => isCustomFor({ res: qRes(), fps: qFps(), fmt: curFmt(), aSel: clip.aSel, defAudio: defaultAudio() });
const defaultAudio = () => defaultAudioFor(audTracks(), curFile().name);
function clipInitFile() {
  if (clip.aSel == null) clip.aSel = defaultAudio();
}
/* A new file starts from the whole video with quality on Auto: a resolution or frame rate picked for one
   video rarely suits the next. Format and max size are kept, since they depend on where clips are shared. */
function clipNewFile() {
  clip.s = 0; clip.e = v.duration || 0;
  clip.file = curFile().path; clip.aSel = null;
  S.set('qRes', 'auto'); S.set('qFps', 'auto'); S.set('qFpsGif', 'auto');
}
export function clipOpen(on) {
  if (st.idx < 0) return;
  if (typeof on !== 'boolean') on = !clip.on;
  if (!on && clip.busy) return;
  if (on) closeOthers('clip');
  clip.on = on; P.classList.toggle('clipping', on); cbox.hidden = !on; $('#clipb').classList.toggle('on', on);
  if (on) {
    if (clip.file !== curFile().path) clipNewFile();
    const mb = +S.get('clipMb', 20); $in('#cmb').value = mb > 0 ? String(mb) : '';
    clipRender(); idleKick();
    loadProbe().then(() => { clipInitFile(); clipRender() });
    encLoad().catch(() => {});
    loadFrameTimes();  // the frame timings tell a variable frame rate apart, for the frame-rate choices
  } else applyPreviewAudio();
}
/** Another video was loaded: start its clip afresh. */
export function clipFileChanged() {
  setExtras(0); audMode = null; clip.file = null;
  if (!clip.on || clip.busy) return;
  const go = () => { clipToForm(); clipNewFile(); clipRender(); loadProbe().then(() => { clipInitFile(); clipRender() }) };
  if (isFinite(v.duration) && v.duration) go(); else v.addEventListener('loadedmetadata', go, { once: true });
}
// what an export with the current settings will produce; o overrides the resolution or frame rate setting
function plan(o = {}) {
  const f = curFile();
  return planClip({ fmt: curFmt(), src: clipSrc(), len: clip.e - clip.s, mb: parseMb($in('#cmb').value),
    res: o.res || qRes(), fps: o.fps || qFps(), custom: isCustom(), aSel: clipAud(), nAudio: audTracks().length, fileSize: f && f.size, fileDur: v.duration });
}
function chips(id, opts, val) {
  val = nearestOption(opts, val);
  $('#' + id).innerHTML = opts.map(([x, l]) => `<button role="radio" aria-checked="${x === val}" class="${x === val ? 'on' : ''}" data-v="${esc(x)}">${esc(l)}</button>`).join('');
}
const encInfo = f => encInfoFor(clip.enc, f);
function renderAud(f) {
  const box = $('#caud'), a = audTracks(), sel = clip.aSel || [];
  if (f === 'gif' || !a.length) { box.innerHTML = ''; return }
  const dvr = isShadowPlayPair(a, curFile().name);
  box.innerHTML = '<div class="cbl">Audio</div><div class="trks">' + a.map((t, i) => {
    const { name, sub } = trackText(t, i, dvr), nm = name ? ` <i>· ${esc(name)}</i>` : '';
    return `<div class="trk"><label><input type="checkbox" data-a="${i}" ${sel.includes(i) ? 'checked' : ''}><span class="tn"><b>Track ${i + 1}${nm}</b><small>${esc(sub)}</small></span></label></div>`;
  }).join('') + '</div>';
}

/* ---------- previewing the chosen audio tracks ----------
   While clipping, only the ticked tracks play; each track plays from a hidden audio element kept in sync. */
const extras = /** @type {HTMLAudioElement[]} */ ([]); let audMode = /** @type {'clip' | null} */ (null), syncT = 0;
function setExtras(n) {
  extras.splice(0).forEach(x => { x.pause(); x.removeAttribute('src'); x.load() });
  for (let k = 0; k < n; k++) {
    const a = document.createElement('audio'); a.preload = 'auto'; a.src = v.currentSrc; a.muted = true; a.dataset.on = '';
    a.addEventListener('loadedmetadata', () => { const at = a.audioTracks; if (at) for (let i = 0; i < at.length; i++) at[i].enabled = i === k; a.currentTime = v.currentTime; syncExtras(false) }, { once: true });
    extras.push(a);
  }
}
/* keep the extra track players on the video's clock: jump only after a real seek or a big gap,
   otherwise correct small drift by playing slightly faster or slower (pitch is preserved) */
function syncExtras(seek) {
  for (const a of extras) {
    a.volume = v.volume; a.muted = v.muted || !a.dataset.on;
    if (a.readyState < 1) continue;
    const s = syncStep({ d: a.currentTime - v.currentTime, seek, paused: v.paused, rate: v.playbackRate });
    if (s.jump) a.currentTime = v.currentTime;
    a.playbackRate = s.rate;
    if (v.paused && !a.paused) a.pause();
    if (!v.paused && a.paused) a.play().catch(() => {});
  }
}
function applyPreviewAudio() {
  const at = v.audioTracks || /** @type {NonNullable<HTMLMediaElement['audioTracks']>} */ ({ length: 0 }), n = at.length;
  if (!clip.on || !n) {
    if (extras.length) setExtras(0);
    if (n && audMode === 'clip') for (let i = 0; i < n; i++) at[i].enabled = i === 0;
    audMode = null; return;
  }
  if (audMode !== 'clip') {
    // every track plays from its own preloaded audio element; the video's own sound is switched off
    for (let i = 0; i < n; i++) at[i].enabled = false;
    setExtras(n); audMode = 'clip';
  }
  const sel = clipAud();
  extras.forEach((a, i) => { a.dataset.on = sel.includes(i) ? '1' : '' });
  syncExtras(false);
}
v.addEventListener('seeked', () => { if (extras.length) syncExtras(true) });
['play', 'pause', 'ratechange', 'volumechange'].forEach(ev => v.addEventListener(ev, () => { if (extras.length) syncExtras(false) }));

/* ---------- drawing ---------- */
function clipDraw() {
  if (!clip.on) return; const d = v.duration; if (!d) return;
  const a = clip.s / d * 100, b = clip.e / d * 100;
  const l = $('#cdl'), r = $('#cdr'); l.style.left = '0'; l.style.width = a + '%'; r.style.left = b + '%'; r.style.width = Math.max(0, 100 - b) + '%';
  $('#chs').style.left = a + '%'; $('#che').style.left = b + '%';
  const ls = $('#cls'), le = $('#cle'); ls.textContent = fmt3(clip.s); le.textContent = fmt3(clip.e);
  const W = prog.clientWidth, [xa, xb] = labelSpots(a / 100 * W, b / 100 * W, W);
  ls.style.left = xa + 'px'; le.style.left = xb + 'px';
}
function clipToForm() { clip.done = false; clip.err = null }
export function clipRender() {
  if (!clip.on) return;
  const pl = plan(), src = clipSrc(), len = clip.e - clip.s, custom = pl.custom;
  const busy = clip.busy, done = clip.done && !busy;
  $('#cbtitle').textContent = done ? 'Done' : 'Clip';
  $('#crng').textContent = done && clip.last ? mbStr(clip.last.size) : lenText(len);
  $('#cbform').hidden = busy || done; $('#cbfoot').hidden = busy || done; $('#cbprog').hidden = !busy; $('#cbdone').hidden = !done;
  if (busy || done) { clipDraw(); return }
  $('#cmb').parentElement?.classList.toggle('empty', !$in('#cmb').value.trim());
  /** @type {NodeListOf<HTMLElement>} */ (document.querySelectorAll('#cfmt button')).forEach(b => { const on = b.dataset.f === pl.fmt; b.classList.toggle('on', on); b.setAttribute('role', 'radio'); b.setAttribute('aria-checked', String(on)) });
  const cu = $('#ccust'), mb = $('#cmode'); cu.hidden = !custom; mb.textContent = custom ? 'Auto' : 'Customize'; mb.setAttribute('aria-expanded', String(custom));
  if (custom) {
    chips('cres', resChoices(src.h).map(h => [String(h), h + 'p']), String(pl.h));
    chips('cfps', fpsChoices(src, pl.fmt).map(x => [String(x), fpsStr(x)]), String(pl.f));
    renderAud(pl.fmt);
  }
  // result, or an error in its place
  const noFf = !!clip.enc && !clip.enc.ffmpeg, err = noFf ? /** @type {[string, string]} */ (["Can't export", "ffmpeg.exe isn't in the RadClip folder"]) : clip.err;
  $('#cerr').hidden = !err; $('#cresult').hidden = noFf;
  if (err) { $('#cerrt').textContent = err[0]; $('#cerrs').textContent = err[1] }
  $('#crbig').textContent = `${pl.h}p · ${fpsStr(pl.f)} fps`;
  const bd = $('#cbadge'); bd.textContent = custom ? 'CUSTOM' : 'AUTO'; bd.classList.toggle('cu', custom);
  if (custom) delete bd.dataset.tip; else bd.dataset.tip = pl.noLimit ? 'Quality is set automatically to match the original' : 'Quality is set automatically to fit the max size';
  $('#crsub').textContent = `${pl.noLimit ? 'About ' : ''}${mbStr(pl.est)}`;
  $('#clqb').hidden = !pl.low || noFf;
  applyPreviewAudio();
  const ex = $in('#cexp'); ex.textContent = clip.err ? 'Try again' : 'Export'; ex.disabled = noFf || len < 0.05;
  clipDraw();
}
/** On every frame: keeps extra audio in sync, and stops playback at the clip's end. */
export function clipTick(t) {
  if (extras.length && !v.paused && performance.now() - syncT > 250) { syncT = performance.now(); syncExtras(false) }
  if (!clip.on || v.paused || clip.drag) return;
  if (t >= clip.e - 0.0005) { v.pause(); v.currentTime = clip.e }
}

/* ---------- the range ---------- */
/** A press on the seek bar near one of the clip's ends picks it up; returns whether it did. */
export function clipGrab(e) {
  if (!clip.on || clip.busy) return false;
  const r = prog.getBoundingClientRect(), d = v.duration; if (!d) return false;
  const end = grabEdge(e.clientX - r.left, clip.s / d * r.width, clip.e / d * r.width);
  if (!end) return false;
  clip.drag = end;
  st.scrub = true; prog.classList.add('drag'); prog.setPointerCapture(e.pointerId);
  if (!v.paused) v.pause();
  return true;
}
export function clipDragTo(t) {
  if (!clip.drag) return;
  ({ s: clip.s, e: clip.e } = dragEdge(clip, clip.drag, t, v.duration, st.fd || 1 / 30));
  clipToForm(); scrubSeek(clip.drag === 's' ? clip.s : clip.e); clipRender();
}
/** Sets the clip's start ('s') or end ('e') to the frame on screen. */
export function clipSet(w) {
  if (st.idx < 0 || !isFinite(v.duration)) return;
  if (!clip.on) clipOpen(true);
  if (clip.busy) return;
  const t = st.pos != null ? st.pos : nowT();
  ({ s: clip.s, e: clip.e } = setEdge(clip, w, t, v.duration));
  clipToForm(); osd((w === 's' ? 'Start ' : 'End ') + fmt3(t)); clipRender();
}

/* ---------- exporting ---------- */
/** The encoders ffmpeg has and which work on this PC (tested once, in the background). */
export function encLoad() { return clip.enc ? Promise.resolve(clip.enc) : invoke('clip_encoders').then(e => (clip.enc = e, diagLink(), clipRender(), e)) }
async function clipExport() {
  const pl = plan(); if (clip.busy || (clip.enc && !clip.enc.ffmpeg)) return;
  const opts = exportOpts({ path: curFile().path, s: clip.s, e: clip.e, src: clipSrc(), pl });
  clip.err = null; clip.busy = true; tipHide();
  if (!v.paused) v.pause();
  // a still of the current frame for the done tile
  try { const c = /** @type {HTMLCanvasElement} */ ($('#cthumb')), g = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')); g.fillStyle = '#000'; g.fillRect(0, 0, c.width, c.height);
    const r = Math.min(c.width / (v.videoWidth || 16), c.height / (v.videoHeight || 9)), w = (v.videoWidth || 16) * r, h = (v.videoHeight || 9) * r;
    g.drawImage(v, (c.width - w) / 2, (c.height - h) / 2, w, h) } catch (e) {}
  clip.meta = { h: pl.h, f: pl.f, fmt: pl.fmt, len: clip.e - clip.s, maxB: pl.noLimit ? 0 : pl.maxB };
  $('#cbbar').style.width = '0'; $('#cbbar').parentElement?.classList.add('ind');
  $('#cbpt').textContent = 'Exporting'; const en = encInfo(pl.fmt); $('#cbps').innerHTML = esc(`${pl.h}p · ${fpsStr(pl.f)} fps · ${FMTN[pl.fmt]}`) + (en ? ` · <span class="enc${en.warn ? ' warn' : ''}" data-tip="${esc(en.tip)}">${en.gpu ? 'GPU' : 'CPU'}</span>` : '');
  clipRender();
  try {
    const r = await invoke('clip_export', { opts });
    clip.last = r; clip.saved = null; clip.done = true;
    const m = clip.meta, L = lenText(m.len);
    $('#cdn').textContent = r.path.split(/[\\/]/).pop() || '';
    $('#cdm').textContent = `${m.h}p · ${fpsStr(m.f)} fps · ${L}`;
    const over = m.maxB && r.size > m.maxB ? r.size - m.maxB : 0;
    $('#cover').hidden = !over; $('#cover').textContent = over ? mbStr(over) + ' over' : '';
    $('#ccopy').textContent = 'Copy'; $('#csave').hidden = false; $('#cshow').hidden = true;
  } catch (e) {
    const err = exportError(String(e));
    if (err) clip.err = err;
  } finally { clip.busy = false; clipRender() }
}

/* ---------- the clip box's controls ---------- */
$('#clipb').onclick = () => clipOpen();
$('#cfmt').onclick = e => { const b = up(e, '[data-f]'); if (!b) return;
  const was = curFmt(), now = /** @type {ClipFormat} */ (b.dataset.f);
  S.set('clipFormat', now);
  // a picked resolution moves to the new kind's starting size; Auto's pick is for the new format
  const res = resAfterFormat(was, now, qRes(), clipSrc().h, plan({ res: 'auto' }).h);
  if (res) S.set('qRes', res);
  clip.err = null; clipRender() };
$('#cmb').addEventListener('input', e => { const n = parseMb(tgt(e).value); S.set('clipMb', n > 0 ? n : 0); clip.err = null; clipRender() });
$('#cmb').addEventListener('keydown', e => { if (e.key === 'Escape' || e.key === 'Enter') { e.stopPropagation(); tgt(e).blur(); if (e.key === 'Enter') clipExport() } });
$('#cmbx').onclick = e => { e.preventDefault(); $in('#cmb').value = ''; S.set('clipMb', 0); clip.err = null; clipRender() };
/* Customize starts from what Auto picked, so nothing changes until you pick something else; Auto puts
   resolution, frame rate and audio back to automatic. The card is open exactly when it's Custom. */
$('#cmode').onclick = () => {
  if (isCustom()) { S.set('qRes', 'auto'); S.set('qFps', 'auto'); S.set('qFpsGif', 'auto'); clip.aSel = null; clipInitFile() }
  else { const pl = plan(); S.set('qRes', String(pl.h)); S.set(fpsKey(), String(pl.f)) }
  clip.err = null; clipRender();
};
$('#cres').onclick = e => { const b = up(e, '[data-v]'); if (!b) return; S.set('qRes', b.dataset.v); clip.err = null; clipRender() };
$('#cfps').onclick = e => { const b = up(e, '[data-v]'); if (!b) return; S.set(fpsKey(), b.dataset.v); clip.err = null; clipRender() };
$('#caud').addEventListener('change', e => {
  const t = tgt(e);
  if (t.dataset.a == null) return;
  clip.aSel = toggleTrack(clip.aSel, +t.dataset.a, t.checked);
  clipRender();
});
$('#cexp').onclick = clipExport;
$('#ccancel').onclick = () => invoke('clip_cancel');
$('#cshow').onclick = () => { if (clip.saved) invoke('show_in_folder', { path: clip.saved }).catch(e => osd(String(e))) };
let copyT = 0;
$('#ccopy').onclick = () => { if (clip.last) invoke('copy_file', { path: clip.last.path }).then(() => { const b = $('#ccopy'); b.textContent = '✓ Copied'; clearTimeout(copyT); copyT = setTimeout(() => b.textContent = 'Copy', 2000) }).catch(e => osd(String(e))) };
$('#cnew').onclick = () => { clipToForm(); clipRender() };
$('#csave').onclick = async () => {
  if (!clip.last) return;
  const f = curFile(), ext = clip.last.path.split('.').pop() || 'mp4';
  try {
    const to = await invoke('plugin:dialog|save', { options: { title: 'Save clip', defaultPath: savePath(f.path, f.name, ext), filters: [{ name: ext === 'gif' ? 'GIF' : 'MP4 video', extensions: [ext] }] } });
    if (!to) return;
    await invoke('save_clip', { from: clip.last.path, to });
    clip.saved = to; const parts = to.split(/[\\/]/); $('#cdn').textContent = parts.pop() || ''; $('#cdm').textContent = 'Saved to ' + (parts.pop() || '');
    $('#csave').hidden = true; $('#cshow').hidden = false;
    if (dirOf(to).toLowerCase() === dirOf(f.path).toLowerCase()) refreshList();
  } catch (e) { osd(String(e)) }
};
T.event.listen('clip-progress', e => {
  if (!clip.busy) return; const p = e.payload, pct = Math.round(p.pct * 100);
  const bar = $('#cbbar'); bar.parentElement?.classList.toggle('ind', pct === 0); bar.style.width = pct + '%';
  $('#cbpt').textContent = 'Exporting' + (pct ? ' · ' + pct + '%' : '');
});
new ResizeObserver(clipDraw).observe(prog);
