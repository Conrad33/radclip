// Thumbnails and lengths for the up next list, made by the app (list_thumb) and remembered between
// runs. Rows on screen come first; with the panel closed, the videos nearest the open one, one at a time.
import { $, T, invoke, S, list, tgt } from './core.js';
import { st, clip } from './state.js';
import { esc, durStr } from '../lib/format.js';

export function thKey(f) { return f.path + '|' + f.lastModified + '|' + f.size }
const TH = new Map(Object.entries(S.get('thumbs2', {})));
export function thGet(f) { return TH.get(thKey(f)) }
export function thHtml(r) { return !r ? '' : (r.p ? `<img src="${esc(T.core.convertFileSrc(r.p))}" alt="" loading="lazy" decoding="async">` : '') + (r.d ? `<span class="len">${durStr(r.d)}</span>` : '') }

let thSaveT = 0;
function thPut(k, r) {
  TH.delete(k); TH.set(k, r); while (TH.size > 4000) TH.delete(/** @type {string} */ (TH.keys().next().value));
  for (const el of /** @type {NodeListOf<HTMLElement>} */ (list.querySelectorAll('.th'))) if (el.dataset.k === k) { el.innerHTML = thHtml(r); thObs.unobserve(el) }
  thVis.delete(k);
  clearTimeout(thSaveT); thSaveT = setTimeout(() => S.set('thumbs2', Object.fromEntries(TH)), 1500);
}
const thQ = [], thVis = new Set(), thMax = Math.min(6, Math.max(2, Math.floor((navigator.hardwareConcurrency || 4) / 2))); let thActive = 0;
// rows on screen first, then the most recently scrolled past
const thNext = () => { let i = thQ.findIndex(k => thVis.has(k)); if (i < 0) i = thQ.length - 1; return thQ.splice(i, 1)[0] };
const thBusy = new Set(); let thWait = 0;
// with the panel closed: the uncached video nearest the current one, one at a time
function thNear() {
  const c = Math.max(0, st.idx);
  for (let d = 0; d < st.files.length; d++) {
    for (const i of d ? [c + d, c - d] : [c]) { const f = st.files[i]; if (f) { const k = thKey(f); if (!TH.has(k) && !thBusy.has(k)) return k } }
  }
  return null;
}
function thRun() {
  // an export gets the CPU to itself
  if (clip.busy) { clearTimeout(thWait); thWait = setTimeout(thRun, 3000); return }
  const open = $('#app').classList.contains('showside');
  while (thActive < (open ? thMax : 1)) {
    let k = /** @type {string | null | undefined} */ (null);
    while (open && thQ.length && !k) { const q = thNext(); if (!TH.has(q) && !thBusy.has(q)) k = q }
    if (!k) k = thNear();
    if (!k) break;
    const f = st.files.find(x => thKey(x) === k); if (!f) break;
    thActive++; thBusy.add(k);
    invoke('list_thumb', { path: f.path }).then(r => thPut(k, { p: r.thumb || null, d: r.dur || null }), () => thPut(k, { p: null, d: null })).finally(() => { if (!TH.has(k)) TH.set(k, { p: null, d: null }); thActive--; thBusy.delete(k); thRun() });
  }
}
const thObs = new IntersectionObserver(es => { for (const e of es) { const k = tgt(e).dataset.k || ''; if (e.isIntersecting) { thVis.add(k); if (!TH.has(k) && !thQ.includes(k)) thQ.push(k) } else thVis.delete(k) } thRun() }, { root: list, rootMargin: '150px' });
// a thumbnail shows once it has loaded, so the browser's placeholder never flashes while it decodes
list.addEventListener('load', e => { if (tgt(e).tagName === 'IMG') tgt(e).classList.add('ok') }, true);
// a cached thumbnail whose file is gone is made again
list.addEventListener('error', e => { const im = tgt(e); if (im.tagName !== 'IMG') return; const th = im.closest('.th'); if (!th) return; const k = /** @type {HTMLElement} */ (th).dataset.k || '', r = TH.get(k); im.remove(); if (r && r.p) { TH.delete(k); if (!thQ.includes(k)) thQ.push(k); thRun() } }, true);
/** Starts watching the list's rows, after it's drawn or shown. */
export function thWatch() { thObs.disconnect(); thVis.clear(); for (const el of /** @type {NodeListOf<HTMLElement>} */ (list.querySelectorAll('.th'))) if (!TH.has(el.dataset.k || '')) thObs.observe(el); thRun() }
