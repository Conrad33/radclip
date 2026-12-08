// YouTube-style tooltips for anything with data-tip (and data-key for its shortcut).
import { $, P } from './core.js';

const ytip = $('#ytip');
let tipEl = null;

export function tipShow(b) {
  tipEl = b; $('#ytt').textContent = b.dataset.tip; ytip.classList.toggle('wrap', b.dataset.tip.length > 40); $('#ytk').textContent = b.dataset.key || '';
  const r = b.getBoundingClientRect(), w = ytip.offsetWidth, h = ytip.offsetHeight;
  const x = Math.max(8, Math.min(innerWidth - w - 8, r.left + r.width / 2 - w / 2));
  let y = r.top - h - 10; if (y < 44) y = r.bottom + 10;
  ytip.style.transform = `translate(${x}px,${y}px)`; ytip.classList.add('on');
}
export function tipHide() { tipEl = null; ytip.classList.remove('on') }
/** Redraws the tooltip if it's showing, after its element's text changed. */
export function tipRefresh() { if (tipEl) tipShow(tipEl) }
export function setTip(el, t) { el.dataset.tip = t; el.setAttribute('aria-label', t); if (tipEl === el) tipRefresh() }

document.body.appendChild(ytip);
for (const area of [P, $('.side')]) {
  area.addEventListener('pointerover', e => { const b = e.target.closest('[data-tip]'); if (b && !b.disabled) tipShow(b); else tipHide() });
  area.addEventListener('pointerleave', tipHide);
}
$('.side').addEventListener('pointerdown', tipHide);
P.addEventListener('pointerdown', e => { if (!e.target.closest('[data-tip]')) tipHide() });
