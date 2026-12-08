// The settings menu (the gear): playback speed, which audio tracks play, and looping the video. Speed
// and Audio open their list in place of the menu, as on YouTube; the arrow at the top goes back.
import { $, menu, icon } from './core.js';
import { st, clip } from './state.js';
import { esc } from '../lib/format.js';
import { RATES, rateLabel } from '../lib/player.js';
import { trackLabel } from '../lib/audio.js';
import { setRate, closeOthers, idleKick } from './player.js';
import { setModes } from './playlist.js';
import { audioChoice, audioToggle } from './audio.js';
import { tipHide } from './tooltip.js';

const setB = $('#set');
let page = /** @type {'main' | 'speed' | 'audio'} */ ('main');
const BACK = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M15.4 7.4 14 6l-6 6 6 6 1.4-1.4L10.8 12z"/></svg>';
const MORE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8.6 16.6 10 18l6-6-6-6-1.4 1.4 4.6 4.6z"/></svg>';
const row = (go, label, val) => `<button class="mrow" role="menuitem" data-go="${go}"><span class="ml">${label}</span><span class="mv">${esc(val)}</span>${MORE}</button>`;
const back = label => `<button class="mback" role="menuitem" data-go="main">${BACK}${label}</button><div class="msep"></div>`;

/** Whether the video loops on its own (Loop this video). */
export function loopingOne() { return !st.auto && st.loopOne }
/** Redraws the menu, after a setting it shows changed. */
export function setUI() {
  const a = audioChoice();
  if (page === 'audio' && a.n < 2) page = 'main';
  if (page === 'speed') menu.innerHTML = back('Playback speed') + RATES.map(r => `<button role="menuitemradio" aria-checked="${r === st.rate}" data-r="${r}" class="${r === st.rate ? 'on' : ''}">${rateLabel(r)}</button>`).join('');
  else if (page === 'audio') menu.innerHTML = back('Audio') + a.names.map((nm, i) => `<button class="mchk" role="menuitemcheckbox" aria-checked="${a.sel.includes(i)}" data-a="${i}">${icon('check')}${esc(trackLabel(i, nm))}</button>`).join('');
  else menu.innerHTML = row('speed', 'Playback speed', rateLabel(st.rate)) + (a.n > 1 ? row('audio', 'Audio', a.label) : '') +
    `<button class="mrow" role="menuitemcheckbox" aria-checked="${loopingOne()}" data-loop=""><span class="ml">Loop this video</span><span class="msw"></span></button>`;
}
export function setIsOpen() { return menu.classList.contains('on') }
/** Opens or closes the menu (toggles with no argument). It always opens on its first page. */
export function setOpen(on) {
  if (typeof on !== 'boolean') on = !setIsOpen();
  if (on) { if (clip.busy) return; closeOthers('settings'); page = 'main'; setUI(); idleKick(); tipHide() }
  menu.classList.toggle('on', on); setB.classList.toggle('on', on); setB.setAttribute('aria-expanded', String(on));
}

setB.onclick = e => { e.stopPropagation(); setOpen() };
menu.onclick = e => {
  const b = /** @type {HTMLElement | null} */ (/** @type {HTMLElement} */ (e.target).closest('button')); if (!b) return;
  const d = b.dataset;
  if (d.go) { page = /** @type {'main' | 'speed' | 'audio'} */ (d.go); setUI() }
  else if (d.r) { setRate(Number(d.r)); setOpen(false) }
  else if (d.a != null) { audioToggle(Number(d.a)); setUI() }
  else if (d.loop != null) setModes(loopingOne() ? { loopOne: false } : { auto: false, loopOne: true });
};
// a click anywhere else closes it (the menu redraws itself, so a clicked row may have left the page)
document.addEventListener('click', e => { const p = e.composedPath(); if (!p.includes(menu) && !p.includes(setB)) setOpen(false) });
