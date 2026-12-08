// Keyboard shortcuts. Buttons show theirs in their tooltip (data-key in index.html); keep the two in step.
import { $, v, menu, infop, osd, tgt } from './core.js';
import { clip } from './state.js';
import { toggle, seekBy, seekTo, go, bumpRate, fullscreen, isFullscreen, idleKick, side } from './player.js';
import { holdStart, holdEnd, heldDir } from './step.js';
import { showInfo } from './info.js';
import { clipOpen, clipSet } from './clip.js';
import { aboutOpen, aboutIsOpen } from './about.js';
import { smenu } from './playlist.js';

// a mouse click shouldn't leave a button focused, or Space would press it again instead of playing
addEventListener('pointerup', e => { if (e.pointerType !== 'mouse') return; const b = /** @type {HTMLElement | null} */ (document.activeElement); if (b && b.matches('.controls button,.wb,.side button,.clipbox button,.clipbox input[type=checkbox]')) b.blur() });
document.addEventListener('keyup', e => { if ((e.key === ',' && heldDir() < 0) || (e.key === '.' && heldDir() > 0)) holdEnd() });

/** Escape closes the topmost open thing; returns false if nothing was open. */
function escape() {
  if (aboutIsOpen()) aboutOpen(false);
  else if (menu.classList.contains('on')) menu.classList.remove('on');
  else if (smenu.classList.contains('on')) smenu.classList.remove('on');
  else if (!infop.hidden) showInfo(false);
  else if (clip.on && !clip.busy) clipOpen(false);
  else if ($('#app').classList.contains('showside')) side(false);
  else if (isFullscreen()) fullscreen(false);
  else return false;
  return true;
}
function volume(d) { if (d > 0) v.muted = false; v.volume = Math.min(1, Math.max(0, v.volume + d)); osd(Math.round(v.volume * 100) + '%') }

document.addEventListener('keydown', e => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const tg = tgt(e);
  if (tg.matches('select,textarea,input:not([type=range])')) return;
  const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  if (tg.matches('input[type=range]') && k.startsWith('Arrow')) return;
  let h = true;
  switch (k) {
    case ' ': case 'k': toggle(); break;
    case 'j': seekBy(-10); break;
    case 'l': seekBy(10); break;
    case 'ArrowLeft': seekBy(-5); break;
    case 'ArrowRight': seekBy(5); break;
    case 'ArrowUp': volume(0.05); break;
    case 'ArrowDown': volume(-0.05); break;
    case ',': if (!e.repeat) holdStart(-1); break;
    case '.': if (!e.repeat) holdStart(1); break;
    case '<': bumpRate(-1); break;
    case '>': bumpRate(1); break;
    case 'n': go(1); break;
    case 'p': go(-1); break;
    case 'f': fullscreen(); break;
    case 'm': v.muted = !v.muted; break;
    case 'Home': seekTo(0); break;
    case 'End': seekTo(v.duration); break;
    case 'i': showInfo(); break;
    case 'c': clipOpen(); break;
    case '[': clipSet('s'); break;
    case ']': clipSet('e'); break;
    case 'Escape': h = escape(); break;
    default: if (/^[0-9]$/.test(k) && isFinite(v.duration)) seekTo(v.duration * (+k) / 10); else h = false;
  }
  if (h) { e.preventDefault(); idleKick() }
});
