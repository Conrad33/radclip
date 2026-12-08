// Shared by every part of the page: the Tauri bridge, saved settings, the elements several parts
// use, and the small on-screen messages. Imports nothing from the other ui modules.

/** The element for a selector the page always has (an id, mostly). */
export const $ = /** @type {(s: string) => HTMLElement} */ (s => document.querySelector(s));
export const T = window.__TAURI__;
export const invoke = T.core.invoke;
export const win = T.window.getCurrentWindow();

/** Settings kept between runs (localStorage, keys prefixed "fp."). */
export const S = {
  get(k, d) { try { const x = localStorage.getItem('fp.' + k); return x == null ? d : JSON.parse(x) } catch (e) { return d } },
  set(k, x) { try { localStorage.setItem('fp.' + k, JSON.stringify(x)) } catch (e) {} },
};

/** An event's target as an element (typed as an input, so value and checked read without a cast). */
export function tgt(e) { return /** @type {HTMLInputElement} */ (e.target) }
/** The element an event happened in that matches a selector, or null. */
export function up(e, sel) { return /** @type {HTMLElement | null} */ (tgt(e).closest(sel)) }
/** The input (or button, select) for a selector, for its value, checked or disabled. */
export function $in(s) { return /** @type {HTMLInputElement} */ ($(s)) }

export const v = /** @type {HTMLVideoElement} */ ($('#v')), P = $('#player'), prog = $('#prog'), list = $('#items'), menu = $('#menu'), infop = $('#infop');
export const hasRVFC = 'requestVideoFrameCallback' in HTMLVideoElement.prototype;

export function icon(id) { return `<svg><use href="#i-${id}"/></svg>` }
export function sleep(ms) { return new Promise(r => setTimeout(r, ms)) }

/** A short message over the video ("+5 s", "Copied"). */
let osdT;
export function osd(t) { const o = $('#osd'); o.textContent = t; o.classList.add('on'); clearTimeout(osdT); osdT = setTimeout(() => o.classList.remove('on'), 700) }
/** Shows an error from a command or the clipboard as an osd message. */
export function fail(e) { osd(String(e && e.message || e)) }
export function copyText(t) { return navigator.clipboard.writeText(t).then(() => osd('Copied'), fail) }
