// Picking up after a crash restart: the app keeps the current video, time and play state, and a
// restarted copy reopens it and says why in a snackbar. Also the crash-report question.
import { $, invoke, v, P, fail } from './core.js';
import { st, curFile } from './state.js';
import { openPath } from './playlist.js';
import { startupMark } from './startup.js';

/* ---------- where the page is, for a restart ---------- */
let noteT = 0;
function notePos(force) {
  const f = curFile(); if (!f || st.resumeAt) return;
  const now = performance.now(); if (!force && now - noteT < 2000) return; noteT = now;
  invoke('note_position', { path: f.path, t: v.currentTime || 0, playing: !v.paused }).catch(() => {});
}
v.addEventListener('timeupdate', () => notePos(false));
for (const ev of ['play', 'pause', 'seeked']) v.addEventListener(ev, () => notePos(true));

/* ---------- the snackbar ---------- */
let snackT;
function snackHide() { clearTimeout(snackT); $('#snack').hidden = true }
/** buttons: [label, onclick] pairs. A question stays until answered; anything else fades after 10 s. */
function snack(text, buttons, question) {
  $('#snackt').textContent = text;
  const b = $('#snackb'); b.textContent = '';
  for (const [label, fn] of buttons) { const el = document.createElement('button'); el.textContent = label; el.onclick = fn; b.append(el) }
  $('#snack').hidden = false; clearTimeout(snackT);
  if (!question) snackT = setTimeout(snackHide, 10000);
}
$('#snackx').onclick = snackHide;

export function setReporting(on) { return invoke('set_reporting', { on }).catch(fail) }

/** At startup: after a restart, reopen what was open and say why; otherwise open the file the app
    was started with, if any. */
export function startRecovery() {
  invoke('recovery').then(async r => {
    if (r.cause) {
      const what = r.cause === 'hang' ? 'RadClip restarted after it stopped responding' : 'RadClip restarted after a crash';
      // the first crash asks about crash reports; after that it only offers the log
      if (await invoke('reporting').catch(() => 'off') === 'ask')
        snack(what + '. Send crash reports?', [['Send', () => { setReporting(true); snackHide() }], ["Don't send", () => { setReporting(false); snackHide() }]], true);
      else snack(what, [['Open crash logs', () => invoke('open_crash_log').catch(fail)]]);
    }
    if (r.resume) { st.resumeAt = r.resume; return openPath(r.resume.path) }
    const p = await invoke('initial_path');
    return p ? openPath(p) : false;
  }).catch(() => false).then(opened => { if (opened) startupMark('opened'); else { startupMark('empty'); nothingOpen() } });
}
/** Started with nothing to open (or it failed to open): the empty state, with its open buttons. */
function nothingOpen() { if (P.classList.contains('starting')) P.classList.replace('starting', 'empty') }
