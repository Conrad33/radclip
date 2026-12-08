// The video info panel: tiles (resolution, codec, bitrate…), audio tracks, the file, and the frame
// counter. Also loads the video's details and real frame times, which the clip tool uses too.
import { $, invoke, v, infop } from './core.js';
import { st, clip, curFile } from './state.js';
import { esc } from '../lib/format.js';
import { frameAt as frameIn, isVfr, frameIndex, stepFrame } from '../lib/frames.js';
import { containerName, muxedBy, infoTiles, audioRow, counterText } from '../lib/info.js';
import { closeOthers } from './player.js';
import { clipRender } from './clip.js';

const ib = $('#ib');

export async function loadProbe() {
  const f = curFile(); if (!f || st.probeFor === f.path) return;
  st.probeFor = f.path; st.probe = null;
  try { const d = await invoke('probe_file', { path: f.path }); if (st.probeFor === f.path) st.probe = d }
  catch (e) { if (st.probeFor === f.path) st.probe = { error: String(e), container: '', duration: null, app: null, tracks: [] } }
}
export function renderInfo() {
  if (infop.hidden) return;
  const f = curFile();
  if (!f) { ib.innerHTML = '<div class="ifile">No video open</div>'; return }
  const p = st.probe, ft = st.ft, tr = (p && p.tracks) || [], vt = tr.find(t => t.kind === 'Video'), at = tr.filter(t => t.kind === 'Audio');
  const dur = isFinite(v.duration) ? v.duration : (p && p.duration);
  const tiles = infoTiles({ height: (vt && vt.height) || v.videoHeight, fps: (vt && vt.fps) || (st.fd ? 1 / st.fd : 0), codec: vt ? vt.codec : null,
    dur: dur || null, fileSize: f.size, container: containerName(p && p.container, f.name), ft, vfr: vfr() });
  let out = '<div class="tiles">' + tiles.map(([big, small]) => `<div class="tile"><b>${esc(big)}</b><small>${esc(small)}</small></div>`).join('') + '</div>';
  if (at.length) out += '<div><div class="ilab">Audio tracks</div>' + at.map((t, i) => { const [name, d] = audioRow(t, i); return `<div class="itrk"><span class="n">${i + 1}</span><span class="t">${esc(name)}</span><span class="d">${esc(d)}</span></div>` }).join('') + '</div>';
  const app = muxedBy(p && p.app);
  out += `<div class="ifile">${esc(f.path)}<br>Modified ${esc(new Date(f.lastModified).toLocaleString([], { month: 'short', day: 'numeric', year: 'numeric', hour: 'numeric', minute: '2-digit' }))}${app ? ' · muxed by ' + esc(app) : ''}${!p ? ' · reading…' : p.error ? ' · couldn\'t read details' : ''}</div>`;
  out += '<div class="ilive"><span id="ipos"></span></div>';
  ib.innerHTML = out;
  liveInfo();
}
/* Real frame start times, read from the file, so the frame counter is exact even when frames aren't
   evenly spaced. */
export async function loadFrameTimes() {
  const f = curFile(); if (!f || !f.path || st.ftFor === f.path) return;
  st.ftFor = f.path; st.ftCounting = f.path; liveInfo(null, true);
  try { const r = await invoke('frame_times', { path: f.path }); if (curFile() === f && r.length > 1) { st.ft = r; if (clip.on) clipRender() } } catch (e) {}
  if (st.ftCounting === f.path) { st.ftCounting = null; liveInfo(null, true) }
}
export function frameAt(t) { return frameIn(st.ft || [], t) }
export function vfr() { return isVfr(st.ft) }
/** The frame number at a time: from the real frame times once loaded, else time ÷ frame length. */
export function idxFromTime(t) {
  const p = st.probe, vt = p && (p.tracks || []).find(x => x.kind === 'Video');
  return frameIndex(t, st.ft, st.fd, vt && vt.fps);
}
export function liveInfo(t, force) {
  if (infop.hidden || !$('#ipos')) return;
  if (st.stepping && !force) return;
  if (t == null) t = v.paused && st.cur != null && st.pos == null ? st.cur : v.currentTime;
  // after a frame step the counter follows the step itself, so each new frame is exactly ±1
  const i = stepFrame(st.fIdx, st.fIdxT, t) ?? idxFromTime(t);
  const el = $('#ipos'), ft = st.ft;
  // only an exact count from the file's own frame list is shown
  if (ft) { const n = ft.length; el.dataset.s = ''; el.textContent = counterText(i, n); return }
  // set once, so the dots keep animating instead of restarting on every playback tick
  if (st.ftCounting) { if (el.dataset.s !== 'count') { el.dataset.s = 'count'; el.innerHTML = 'Counting frames<span class="dots" aria-hidden="true"><i>.</i><i>.</i><i>.</i></span>' } return }
  el.dataset.s = '';
  el.textContent = st.ftFor === (curFile() && curFile().path) ? "Couldn't count frames" : '';
}
export async function showInfo(on) {
  if (typeof on !== 'boolean') on = infop.hidden;
  if (on) { if (clip.busy) return; closeOthers('info') }
  infop.hidden = !on; $('#inf').classList.toggle('on', on);
  if (on) { renderInfo(); await Promise.all([loadProbe(), loadFrameTimes()]); if (!infop.hidden) renderInfo() }
}
$('#inf').onclick = () => showInfo();
$('#infx').onclick = () => showInfo(false);
