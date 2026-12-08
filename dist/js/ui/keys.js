// Keyboard shortcuts: runs the actions in lib/keys.js's table. Buttons show their key in their tooltip
// (data-key in index.html); test/keys.test.js checks the two agree.
import { $, v, infop, osd, tgt } from './core.js';
import { clip } from './state.js';
import { toggle, seekBy, seekTo, go, bumpRate, fullscreen, isFullscreen, idleKick, side } from './player.js';
import { holdStart, holdEnd, heldDir } from './step.js';
import { showInfo } from './info.js';
import { clipOpen, clipSet } from './clip.js';
import { aboutOpen, aboutIsOpen } from './about.js';
import { smenu } from './playlist.js';
import { setOpen, setIsOpen } from './settings.js';
import { keyAction } from '../lib/keys.js';

// a mouse click shouldn't leave a button focused, or Space would press it again instead of playing
addEventListener('pointerup', e => { if (e.pointerType !== 'mouse') return; const b = /** @type {HTMLElement | null} */ (document.activeElement); if (b && b.matches('.controls button,.wb,.side button,.clipbox button,.clipbox input[type=checkbox]')) b.blur() });
document.addEventListener('keyup', e => { if ((e.key === ',' && heldDir() < 0) || (e.key === '.' && heldDir() > 0)) holdEnd() });

/** Escape closes the topmost open thing; returns false if nothing was open. */
function escape() {
  if (aboutIsOpen()) aboutOpen(false);
  else if (setIsOpen()) setOpen(false);
  else if (smenu.classList.contains('on')) smenu.classList.remove('on');
  else if (!infop.hidden) showInfo(false);
  else if (clip.on && !clip.busy) clipOpen(false);
  else if ($('#app').classList.contains('showside')) side(false);
  else if (isFullscreen()) fullscreen(false);
  else return false;
  return true;
}
function volume(d) { if (d > 0) v.muted = false; v.volume = Math.min(1, Math.max(0, v.volume + d)); osd(Math.round(v.volume * 100) + '%') }

/** What each action in lib/keys.js does. @type {Record<string, (arg: any, e: KeyboardEvent) => void>} */
const ACTIONS = {
  toggle, seekBy, volume, go, fullscreen: () => fullscreen(), rate: d => bumpRate(d),
  step: (d, e) => { if (!e.repeat) holdStart(d) },
  mute: () => { v.muted = !v.muted },
  seekFrac: f => seekTo(v.duration * f),  // does nothing until a video has loaded
  info: () => showInfo(), clip: () => clipOpen(), clipSet,
};

document.addEventListener('keydown', e => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const tg = tgt(e);
  if (tg.matches('select,textarea,input:not([type=range])')) return;
  const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  if (tg.matches('input[type=range]') && k.startsWith('Arrow')) return;
  const a = keyAction(k, e.shiftKey);
  if (!a) return;
  const [name, arg] = a;
  const h = name === 'escape' ? escape() : (ACTIONS[name](arg, e), true);
  if (h) { e.preventDefault(); idleKick() }
});
