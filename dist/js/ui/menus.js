// The app's own right-click menus (for the video, the up next list and text boxes), and copying or
// saving the frame on screen.
import { $, invoke, v, P, osd, fail, copyText, tgt, up } from './core.js';
import { st, curFile, nowT } from './state.js';
import { stamp, dirOf, esc } from '../lib/format.js';
import { load, setModes } from './playlist.js';
import { aboutOpen } from './about.js';

/* ---------- the menu ---------- */
const ctx = $('#ctx'); let ctxItems = [];
function ctxClose() { ctx.classList.remove('on'); ctxItems = [] }
/** items: {label, key?, check?, disabled?, run} or '-' for a separator; falsy items are skipped. */
function ctxOpen(x, y, items) {
  ctxItems = items.filter(Boolean);
  ctx.innerHTML = ctxItems.map((it, i) => it === '-' ? '<div class="csep"></div>' :
    `<button role="menuitem" data-i="${i}" ${it.disabled ? 'disabled' : ''}><span class="cl">${it.check != null ? `<i class="cchk${it.check ? ' on' : ''}"></i>` : ''}${esc(it.label)}</span>${it.key ? `<kbd>${esc(it.key)}</kbd>` : ''}</button>`).join('');
  ctx.classList.add('on');
  const w = ctx.offsetWidth, h = ctx.offsetHeight;
  ctx.style.left = Math.max(4, Math.min(x, innerWidth - w - 4)) + 'px';
  ctx.style.top = Math.max(4, y + h > innerHeight - 4 ? y - h : y) + 'px';
  const first = /** @type {HTMLButtonElement | null} */ (ctx.querySelector('button:not([disabled])')); if (first) first.focus({ preventScroll: true });
}
ctx.addEventListener('click', e => { const b = /** @type {HTMLButtonElement | null} */ (up(e, '[data-i]')); if (!b || b.disabled) return; const it = ctxItems[Number(b.dataset.i)]; ctxClose(); if (it && it.run) it.run() });
ctx.addEventListener('keydown', e => {
  const bs = [.../** @type {NodeListOf<HTMLButtonElement>} */ (ctx.querySelectorAll('button:not([disabled])'))], i = bs.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); e.stopPropagation(); const n = bs[(i + (e.key === 'ArrowDown' ? 1 : -1) + bs.length) % bs.length]; if (n) n.focus() }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); ctxClose() }
});
addEventListener('pointerdown', e => { if (!up(e, '#ctx')) ctxClose() }, true);
addEventListener('blur', ctxClose); addEventListener('resize', ctxClose);

/* ---------- frames ---------- */
function frameCanvas() {
  const c = document.createElement('canvas'); c.width = v.videoWidth; c.height = v.videoHeight;
  /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).drawImage(v, 0, 0); return c;
}
function copyFrame() {
  if (!v.videoWidth) return;
  const blob = new Promise((ok, no) => { try { frameCanvas().toBlob(b => b ? ok(b) : no(new Error("Couldn't capture the frame")), 'image/png') } catch (e) { no(e) } });
  navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]).then(() => osd('Frame copied'), fail);
}
async function saveFrame() {
  const f = curFile(); if (!f || !v.videoWidth) return;
  const sep = f.path.includes('\\') ? '\\' : '/', stem = f.name.replace(/\.[^.]+$/, '');
  try {
    const blob = await new Promise((ok, no) => frameCanvas().toBlob(b => b ? ok(b) : no(new Error("Couldn't capture the frame")), 'image/png'));
    const to = await invoke('plugin:dialog|save', { options: { title: 'Save frame', defaultPath: dirOf(f.path) + sep + `${stem}_${stamp(nowT())}.png`, filters: [{ name: 'PNG image', extensions: ['png'] }] } });
    if (!to) return;
    // the image goes as the raw request body, its path in a header
    await invoke('save_frame', new Uint8Array(await blob.arrayBuffer()), { headers: { 'x-path': encodeURIComponent(to) } });
    osd('Frame saved');
  } catch (e) { fail(e) }
}

/* ---------- which menu ---------- */
function textMenu(el, x, y) {
  const sel = el.selectionStart !== el.selectionEnd;
  const put = t => { el.focus(); el.setRangeText(t, el.selectionStart, el.selectionEnd, 'end'); el.dispatchEvent(new Event('input', { bubbles: true })) };
  ctxOpen(x, y, [
    { label: 'Cut', key: 'Ctrl+X', disabled: !sel, run: () => { const t = el.value.slice(el.selectionStart, el.selectionEnd); navigator.clipboard.writeText(t).then(() => put(''), fail) } },
    { label: 'Copy', key: 'Ctrl+C', disabled: !sel, run: () => navigator.clipboard.writeText(el.value.slice(el.selectionStart, el.selectionEnd)).catch(fail) },
    { label: 'Paste', key: 'Ctrl+V', run: () => invoke('clipboard_text').then(t => put(el.id === 'cmb' ? t.replace(/[^\d.,]/g, '') : t), fail) },
    '-',
    { label: 'Select all', key: 'Ctrl+A', disabled: !el.value, run: () => { el.focus(); el.select() } },
  ]);
}
const fileItems = f => [
  { label: 'Show in folder', run: () => invoke('show_in_folder', { path: f.path }).catch(fail) },
  { label: 'Copy file', run: () => invoke('copy_file', { path: f.path }).then(() => osd('Copied'), fail) },
  { label: 'Copy file path', run: () => copyText(f.path) },
];
addEventListener('contextmenu', e => {
  e.preventDefault();
  const t = tgt(e), x = e.clientX, y = e.clientY;
  const input = t.closest('input[type=text],input[type=search],textarea');
  if (input) return textMenu(input, x, y);
  const li = /** @type {HTMLElement | null} */ (t.closest('.it[data-i]'));
  if (li) {
    const f = st.files[Number(li.dataset.i)]; if (!f) return;
    return ctxOpen(x, y, [{ label: 'Play', run: () => load(Number(li.dataset.i)) }, '-', ...fileItems(f)]);
  }
  if (!P.contains(t) || t.closest('.controls,.clipbox,.infop,.wbar')) return ctxClose();
  if (st.idx < 0) return ctxOpen(x, y, [
    { label: 'Open file…', run: () => $('#pickF').click() },
    { label: 'Open folder…', run: () => $('#pick1').click() },
    '-',
    { label: 'About RadClip', run: () => aboutOpen(true) },
  ]);
  const looping = !st.auto && st.loopOne, ready = !!v.videoWidth;
  ctxOpen(x, y, [
    { label: 'Loop', check: looping, run: () => looping ? setModes({ loopOne: false }) : setModes({ auto: false, loopOne: true }) },
    '-',
    { label: 'Copy frame', disabled: !ready, run: copyFrame },
    { label: 'Save frame as…', disabled: !ready, run: saveFrame },
    '-',
    ...fileItems(curFile()),
    '-',
    { label: 'About RadClip', run: () => aboutOpen(true) },
  ]);
});
