// The folder's videos: opening a folder or file, the up next list (search, sort), autoplay, loop and
// shuffle, and loading a video.
import { $, T, invoke, win, S, v, P, list, infop, icon, osd, tgt, $in, up } from './core.js';
import { st, curFile } from './state.js';
import { esc, size, dirOf } from '../lib/format.js';
import { sortFiles as sortList, nextIndex, prevIndex } from '../lib/playlist.js';
import { thKey, thHtml, thGet, thWatch } from './upnext-thumbs.js';
import { setTip, tipRefresh } from './tooltip.js';
import { btnState, ui } from './player.js';
import { renderInfo, loadProbe, loadFrameTimes } from './info.js';
import { clipFileChanged } from './clip.js';

let folder = '', hist = [], seen = new Set();
let sort = ['name', 'new', 'old'].includes(S.get('sort', 'name')) ? S.get('sort', 'name') : 'name';
// one formatter for every row: toLocaleString makes a new one per call, 200 ms for a 3000-video folder
const WHEN = new Intl.DateTimeFormat([], { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
const when = ms => WHEN.format(ms);
const item = f => ({ name: f.name, path: f.path, size: f.size, lastModified: f.mtime });

/* ---------- opening ---------- */
/** Opens what open_target returned: a folder's videos, starting on one if a file was opened. */
function openTarget(t) {
  const ok = t.files.map(item);
  if (!ok.length) { osd('No playable videos found there'); return false }
  st.files = ok; folder = t.folder; st.idx = -1; $in('#q').value = ''; hist = []; seen = new Set(); sortFiles();
  let i = t.start ? st.files.findIndex(f => f.path === t.start) : 0; if (i < 0) i = 0;
  // the video starts loading first; the list (long for a big folder) is drawn while it does
  load(i); setTimeout(renderList); return true;
}
/** Opens a file or folder; resolves to whether anything opened. */
export async function openPath(p) { try { return openTarget(await invoke('open_target', { path: p })) } catch (e) { osd(String(e)); return false } }
function sortFiles() {
  const keep = curFile();
  sortList(st.files, sort);
  if (keep) st.idx = st.files.indexOf(keep);
}
/** Reads the folder again (after saving a clip into it), keeping the open video. */
export async function refreshList() {
  const f = curFile(); if (!f) return;
  try {
    const t = await invoke('open_target', { path: f.path });
    st.files = t.files.map(item);
    st.idx = st.files.findIndex(x => x.path === f.path); sortFiles(); renderList(); btnState();
  } catch (e) {}
}

/* ---------- autoplay, loop, shuffle ---------- */
const REP = 'M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4z', ONE = 'M13 15V9h-1l-2 1v1h1.5v4H13z';
const SHUF = 'M10.59 9.17 5.41 4 4 5.41l5.17 5.17 1.42-1.41zM14.5 4l2.04 2.04L4 18.59 5.41 20 17.96 7.46 20 9.5V4h-5.5zm.33 9.41-1.41 1.41 3.13 3.13L14.5 20H20v-5.5l-2.04 2.04-3.13-3.13z';
export function modeUI() {
  const { auto, loopAll, loopOne, shuf } = st;
  v.loop = !auto && loopOne;
  const lb = $('#loopB'), sb = $('#shufB'), lon = auto ? loopAll : loopOne;
  lb.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${REP}${!auto && loopOne ? ONE : ''}"/>${auto && loopAll ? '<circle cx="12" cy="12" r="1.8"/>' : ''}</svg>`;
  lb.setAttribute('aria-pressed', lon); setTip(lb, lon ? 'Stop looping' : auto ? 'Loop all videos' : 'Loop this video');
  sb.hidden = !auto;
  sb.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${SHUF}"/>${shuf ? '<circle cx="5.2" cy="12.2" r="1.7"/>' : ''}</svg>`;
  sb.setAttribute('aria-pressed', shuf); setTip(sb, shuf ? 'Stop shuffling' : 'Shuffle');
  $in('#auto').checked = auto; $('#autoL').dataset.tip = auto ? 'Autoplay is on' : 'Autoplay is off'; tipRefresh();
}
/** Changes any of auto, loopAll, loopOne, shuf, and saves them. */
export function setModes(o) {
  for (const k of ['auto', 'loopAll', 'loopOne', 'shuf']) if (k in o) { st[k] = o[k]; S.set(k, o[k]) }
  if ('shuf' in o) seen = new Set(curFile() ? [curFile().path] : []);
  modeUI(); btnState();
}
export function shuffling() { return st.auto && st.shuf }
export function nextIdx(manual) {
  let i; [i, seen] = nextIndex(st.files, st.idx, { shuffle: shuffling(), auto: st.auto, loopAll: st.loopAll, manual, seen });
  return i;
}
export function prevIdx() { return prevIndex(st.files, st.idx, { shuffle: shuffling(), hist }) }

/* ---------- the list ---------- */
function countLine(q, n) {
  const { files, idx } = st, where = files.length ? dirOf(files[0].path) : '';
  $('#count').innerHTML = !files.length ? 'No folder open' : q ? `${n} of ${files.length}` : idx >= 0 ? `<span class="cpath">${esc(where)}</span><span class="cpos">&nbsp;· ${idx + 1} / ${files.length}</span>` : `${files.length} video${files.length > 1 ? 's' : ''}`;
  $('#count').title = where;
}
let listFor = /** @type {VideoFile[] | null} */ (null);
// switching videos only moves the highlight; the list is rebuilt when the folder, search or sort changes
function markCur() {
  if (listFor !== st.files) return; // a new folder: openTarget draws its list
  if (list.querySelector('.none')) return renderList();
  const q = $in('#q').value.trim().toLowerCase();
  for (const li of /** @type {NodeListOf<HTMLElement>} */ (list.querySelectorAll('.it.cur'))) { li.classList.remove('cur'); /** @type {HTMLElement} */ (li.querySelector('.n')).textContent = String(Number(li.dataset.i) + 1) }
  const li = /** @type {HTMLElement | null} */ (list.querySelector(`.it[data-i="${st.idx}"]`));
  if (li) { li.classList.add('cur'); /** @type {HTMLElement} */ (li.querySelector('.n')).innerHTML = icon('play'); if (li.offsetParent) li.scrollIntoView({ block: 'nearest' }) }
  countLine(q, list.querySelectorAll('.it').length);
}
export function renderList() {
  const { files, idx } = st, q = $in('#q').value.trim().toLowerCase();
  const shown = files.map((f, i) => /** @type {[VideoFile, number]} */ ([f, i])).filter(([f]) => !q || f.name.toLowerCase().includes(q));
  $('#fname').textContent = files.length ? folder : 'Up next';
  countLine(q, shown.length);
  $in('#q').placeholder = files.length ? `Search ${files.length} video${files.length > 1 ? 's' : ''}` : 'Search videos';
  list.innerHTML = !files.length ? '<li class="none">No videos</li>' : !shown.length ? '<li class="none">No matches</li>' : shown.map(([f, i]) => `<li class="it${i === idx ? ' cur' : ''}" data-i="${i}" tabindex="0"><span class="n">${i === idx ? icon('play') : i + 1}</span><span class="th" data-k="${esc(thKey(f))}">${thHtml(thGet(f))}</span><span class="tx"><span class="nm">${esc(f.name)}</span><span class="sub">${esc(when(f.lastModified))} · ${size(f.size)}</span></span></li>`).join('');
  listFor = files; thWatch();
  const c = /** @type {HTMLElement | null} */ (list.querySelector('.cur')); if (c && c.offsetParent) c.scrollIntoView({ block: 'nearest' });
}

/* ---------- loading a video ---------- */
export function load(i, play = true) {
  if (i < 0 || i >= st.files.length) return;
  const back = hist.length > 1 && st.files[i] && hist[hist.length - 2] === st.files[i].path;
  st.idx = i; const f = st.files[i];
  if (back) hist.pop(); else if (hist[hist.length - 1] !== f.path) hist.push(f.path); if (hist.length > 200) hist.shift();
  seen.add(f.path);
  Object.assign(st, { fd: 0, samples: [], lastMT: null, cur: null, pos: null, ft: null, ftFor: null, fIdx: null });
  P.classList.remove('empty'); $('#err').hidden = true;
  v.defaultPlaybackRate = st.rate; v.src = T.core.convertFileSrc(f.path); v.playbackRate = st.rate;
  const r = st.resumeAt;
  if (play && !(r && r.path === f.path && !r.playing)) v.play().catch(() => {});
  $('#title').textContent = f.name; document.title = f.name + ' - RadClip'; win.setTitle(f.name + ' - RadClip').catch(() => {});
  markCur(); btnState(); ui();
  st.probe = null; st.probeFor = null; if (!infop.hidden) { renderInfo(); loadProbe().then(renderInfo) }
  loadFrameTimes();
  clipFileChanged();
}

/* ---------- list, sort and search controls ---------- */
list.addEventListener('click', e => { const li = up(e, '[data-i]'); if (li) load(Number(li.dataset.i)) });
list.addEventListener('keydown', e => { const li = up(e, '[data-i]'); if (li && e.key === 'Enter') { e.stopPropagation(); load(Number(li.dataset.i)) } });
const SORTS = [['name', 'Name'], ['new', 'Newest first'], ['old', 'Oldest first']];
export const smenu = $('#smenu');
export function sortUI() { const lbl = (SORTS.find(x => x[0] === sort) || SORTS[0])[1]; setTip($('#sortBtn'), 'Sort: ' + lbl); $('#sdot').hidden = sort === 'name'; smenu.innerHTML = SORTS.map(([k, l]) => `<button data-s="${k}" class="${k === sort ? 'on' : ''}">${l}</button>`).join('') }
$('#sortBtn').onclick = e => { e.stopPropagation(); smenu.classList.toggle('on') };
smenu.onclick = e => { const b = up(e, '[data-s]'); if (!b) return; sort = b.dataset.s || 'name'; S.set('sort', sort); smenu.classList.remove('on'); sortFiles(); renderList(); btnState(); sortUI() };
document.addEventListener('click', e => { if (!up(e, '.sortw')) smenu.classList.remove('on') });
$('#q').addEventListener('input', renderList);
$('#q').addEventListener('keydown', e => { if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); if (tgt(e).value) { tgt(e).value = ''; renderList() } else { srchShow(false); $('#srchB').focus() } } else if (e.key === 'Enter') { const li = /** @type {HTMLElement | null} */ (list.querySelector('[data-i]')); if (li) load(Number(li.dataset.i)) } });
$('#auto').onchange = e => setModes({ auto: tgt(e).checked });
$('#loopB').onclick = () => st.auto ? setModes({ loopAll: !st.loopAll }) : setModes({ loopOne: !st.loopOne });
$('#shufB').onclick = () => setModes({ shuf: !st.shuf });
function srchShow(on) { $('#srch').hidden = !on; $('#srchB').setAttribute('aria-expanded', on); if (on) $('#q').focus(); else if ($in('#q').value) { $in('#q').value = ''; renderList() } }
$('#srchB').onclick = () => srchShow($('#srch').hidden);
