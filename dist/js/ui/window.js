// The window: its buttons (the app draws its own title area), and opening files and folders by
// picker, drag and drop, or from another start of the app.
import { $, T, invoke, win, osd } from './core.js';
import { openPath } from './playlist.js';

/* ---------- window buttons ---------- */
$('#wmin').onclick = () => win.minimize().catch(() => {});
$('#wmax').onclick = () => win.toggleMaximize().catch(() => {});
$('#wclose').onclick = () => win.close().catch(() => {});
export async function maxUI() {
  try {
    const m = await win.isMaximized();
    $('#wmax').innerHTML = m ? '<svg viewBox="0 0 11 11" aria-hidden="true"><rect x="1" y="3" width="7" height="7" rx="1.2"/><path d="M3 3V2.2C3 1.5 3.5 1 4.2 1H8.8C9.5 1 10 1.5 10 2.2V6.8C10 7.5 9.5 8 8.8 8H8"/></svg>' : '<svg viewBox="0 0 11 11" aria-hidden="true"><rect x="1" y="1" width="9" height="9" rx="1.5"/></svg>';
    $('#wmax').setAttribute('aria-label', m ? 'Restore' : 'Maximize');
  } catch (e) {}
}
let maxT; addEventListener('resize', () => { clearTimeout(maxT); maxT = setTimeout(maxUI, 120) });

/* ---------- opening files ---------- */
const VEXT = ['mp4', 'm4v', 'mkv', 'webm', 'mov', 'ogv'];
async function pickDir() { try { const r = await invoke('plugin:dialog|open', { options: { directory: true, multiple: false, title: 'Open a folder of videos' } }); if (r) openPath(r) } catch (e) { osd(String(e)) } }
$('#pick1').onclick = pickDir; $('#pick2').onclick = pickDir;
$('#pickF').onclick = async () => { try { const r = await invoke('plugin:dialog|open', { options: { directory: false, multiple: false, title: 'Open a video', filters: [{ name: 'Videos', extensions: VEXT }] } }); if (r) openPath(r) } catch (e) { osd(String(e)) } };
T.event.listen('tauri://drag-enter', () => document.body.classList.add('drop'));
T.event.listen('tauri://drag-leave', () => document.body.classList.remove('drop'));
T.event.listen('tauri://drag-drop', e => { document.body.classList.remove('drop'); const p = e.payload && e.payload.paths; if (p && p.length) openPath(p[0]) });
// a file opened while the app is already running (single instance) arrives here
T.event.listen('open-path', e => openPath(e.payload));
