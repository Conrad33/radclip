// About: the version (and for test builds where they came from), update checks and installs, crash
// report consent, and Diagnostics (encoders, thumbnail cache).
import { $, invoke, S, fail, tgt, $in, up } from './core.js';
import { clip } from './state.js';
import { esc, mbStr, verNewer } from '../lib/format.js';
import { diagRows } from '../lib/clip.js';
import { buildParts, buildText, buildBadge } from '../lib/build.js';
import { closeOthers } from './player.js';
import { encLoad } from './clip.js';
import { setReporting } from './recovery.js';

/* ---------- updates ----------
   At most once every 20 hours (if allowed), ask GitHub for the latest release. A newer one shows the
   "Update available" pill; installing downloads it, checks its signature and restarts into it. */
let appVer = '', upd = /** @type {UpdateInfo | null} */ (null), updBusy = false;
function updStat(a, b) { $('#astat').textContent = a || ''; $('#astat2').textContent = b || '' }
function updShow() {
  $('#wupd').hidden = !upd;
  const n = $('#anotes'); n.hidden = !(upd && upd.notes.trim()); n.textContent = upd ? upd.notes.trim() : '';
  $('#acheck').textContent = upd ? 'Install and restart' : 'Check for updates';
  if (upd && !updBusy) updStat(`Version ${upd.version} is available`, '');
}
async function updCheck(manual) {
  if (updBusy) return; updBusy = true;
  if (manual) { updStat('Checking…', ''); $in('#acheck').disabled = true }
  try {
    const r = await invoke('check_update');
    S.set('updChecked', Date.now());
    upd = r && verNewer(r.version, appVer) ? r : null; S.set('updFound', upd);
    if (manual && !upd) updStat('You have the latest version', '');
  } catch (e) { if (manual) updStat('Couldn\'t check for updates', String(e).split('\n')[0].slice(0, 120)) }
  finally { updBusy = false; $in('#acheck').disabled = false; updShow() }
}
async function updInstall() {
  if (!upd || updBusy) return; updBusy = true; $in('#acheck').disabled = true; updStat('Downloading…', `Version ${upd.version}`);
  try { await invoke('install_update', { info: upd }); updStat('Installing…', 'RadClip will restart') }
  catch (e) { updBusy = false; $in('#acheck').disabled = false; updStat('Update failed', String(e).split('\n')[0].slice(0, 140)) }
}

/* ---------- the About box ---------- */
export function aboutOpen(on) {
  $('#about').hidden = !on; diagShow(false);
  if (on) { closeOthers('about'); $in('#aauto').checked = S.get('autoUpdate', true) !== false; invoke('reporting').then(c => { $in('#areport').checked = c === 'on' }).catch(() => {}); if (!updBusy) { updStat('', ''); updShow() } }
}
export function aboutIsOpen() { return !$('#about').hidden }
$('#wupd').onclick = () => aboutOpen(true);
$('#abx').onclick = () => aboutOpen(false);
$('#about').addEventListener('click', e => { if (tgt(e).id === 'about') aboutOpen(false) });
$('#about').addEventListener('keydown', e => { if (e.key === 'Escape') { e.stopPropagation(); aboutOpen(false) } });
$('#aauto').onchange = e => S.set('autoUpdate', tgt(e).checked);
$('#areport').onchange = e => setReporting(tgt(e).checked);
$('#acheck').onclick = () => upd ? updInstall() : updCheck(true);
$('#agh').onclick = () => invoke('open_external', { what: 'github' }).catch(fail);
$('#alic').onclick = () => invoke('open_external', { what: 'notices' }).catch(fail);

/* ---------- Diagnostics ---------- */
let diagCache = /** @type {CacheInfo | null} */ (null);
const diagBad = e => !e.ffmpeg || diagRows(e).some(x => x[2] === 'warn');
/** Turns the Diagnostics link amber when an encoder failed its test. */
export function diagLink() { $('#adg').classList.toggle('warn', !!clip.enc && diagBad(clip.enc)) }
const FOLDI = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/></svg>';
function adRow(k, val, status, note, err, right) {
  return `<div class="adr ${status}"><i></i><div><div class="adk"><b>${esc(k)}</b>${right || `<span>${esc(val)}</span>`}</div>${note || err ? `<div class="adn">${esc(note || '')}${err ? `<code>${esc(err)}</code>` : ''}</div>` : ''}</div></div>`;
}
function diagRender() {
  const e = clip.enc, c = diagCache; let h = '';
  if (!e) { $('#adrows').innerHTML = '<div class="adn">Checking…</div>'; return }
  h += e.ffmpeg ? adRow('ffmpeg', e.version, 'ok') : adRow('ffmpeg', 'Missing', 'warn', "ffmpeg.exe isn't in the RadClip folder.");
  if (e.ffmpeg) { h += '<div class="adsec">Encoding</div>'; for (const x of diagRows(e)) h += adRow(...x) }
  h += '<div class="adsec">Storage</div>';
  h += adRow('Thumbnail cache', '', 'gr', c ? `${c.videos.toLocaleString()} video${c.videos === 1 ? '' : 's'} · ${mbStr(c.bytes)}` : '', null, `<button class="cmode" id="adopen">${FOLDI}Open folder</button>`);
  $('#adrows').innerHTML = h;
}
function diagShow(on) {
  $('#amain').hidden = on; $('#adiag').hidden = !on;
  if (!on) return;
  diagRender();
  encLoad().then(diagRender).catch(() => {});
  invoke('cache_info').then(c => { diagCache = c; diagRender() }).catch(() => {});
}
function diagText() {
  const e = clip.enc || /** @type {Partial<Encoders>} */ ({}), c = diagCache, L = [`RadClip ${build ? buildText(build) : appVer}`.trim(), `ffmpeg: ${e.ffmpeg ? e.version : 'missing'}`];
  if (e.ffmpeg) {
    for (const x of diagRows(e)) L.push(`${x[0]}: ${x[1]}${x[3] ? ' (' + x[3] + ')' : ''}`);
    for (const t of e.tests || []) L.push(`  ${t.name}: ${t.status}${t.error ? ' - ' + t.error : ''}`);
  }
  if (c) L.push(`Thumbnail cache: ${c.videos} videos, ${mbStr(c.bytes)}`);
  return L.join('\n');
}
$('#adg').onclick = () => diagShow(true);
$('#adback').onclick = () => diagShow(false);
$('#adcopy').onclick = () => navigator.clipboard.writeText(diagText()).then(() => { const b = $('#adcopy'); b.textContent = '✓ Copied'; setTimeout(() => b.textContent = 'Copy details', 2000) }, fail);
$('#adrows').addEventListener('click', e => { if (up(e, '#adopen')) invoke('open_cache_folder').catch(fail) });

/* ---------- the build ----------
   The version in About, and for test builds where they came from; each part opens its page on GitHub.
   The title bar's badge marks a build that isn't a release. */
let build = /** @type {BuildInfo | null} */ (null);
const openBuild = what => invoke('open_external', { what }).catch(fail);
$('#aver').addEventListener('click', e => { const a = up(e, '[data-open]'); if (a && a.dataset.open) openBuild(a.dataset.open) });
$('#wbuild').onclick = () => { const o = $('#wbuild').dataset.open; if (o) openBuild(o) };

/** At startup: the build label, a saved update, an update check if one is due, and (after a few
    seconds) the encoder tests, so the Diagnostics link can turn amber. */
export function initAbout() {
  invoke('build_info').then(b => {
    build = b;
    $('#aver').innerHTML = 'Version ' + buildParts(b).map(p => p.open ? `<button class="alink" data-open="${esc(p.open)}">${esc(p.text)}</button>` : esc(p.text)).join(' · ');
    const badge = buildBadge(b), w = $('#wbuild');
    if (badge) { w.textContent = badge.text; w.hidden = false; if (badge.open) { w.dataset.open = badge.open; w.dataset.tip = b.kind === 'main' ? 'Open this commit on GitHub' : 'Open this pull request on GitHub' } else w.dataset.tip = 'Development build' }
  }).catch(() => {});
  invoke('app_version').then(ver => {
    appVer = ver;
    const f = S.get('updFound', null); if (f && verNewer(f.version, ver)) { upd = f; updShow() }
    if (S.get('autoUpdate', true) !== false && Date.now() - (+S.get('updChecked', 0)) > 20 * 3600e3) setTimeout(() => updCheck(false), 6000);
  }).catch(() => {});
  setTimeout(() => encLoad().catch(() => {}), 3000);
}
