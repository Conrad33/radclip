// Which audio tracks play: the Audio setting (one track, several or all), or the clip panel's ticked
// tracks while it's open. One track plays through the video itself; several play from hidden audio
// elements, one per track, kept in time with the video. The choosing rules are in lib/audio.js.
import { v } from './core.js';
import { st, clip, curFile } from './state.js';
import { defaultAudio, isShadowPlayPair, trackText, syncStep } from '../lib/clip.js';
import { playTracks, pickTrack, audioLabel } from '../lib/audio.js';
import { loadProbe } from './info.js';
import { clipAud } from './clip.js';
import { setUI } from './settings.js';

/** How many audio tracks the video has, as the player sees them. */
function count() { const at = v.audioTracks; return at ? at.length : 0 }
/** The probed details of each track, when they match the player's tracks; else blanks. */
function details(n) {
  const tr = ((st.probe && st.probe.tracks) || []).filter(t => t.kind === 'Audio');
  return tr.length === n ? tr : /** @type {TrackInfo[]} */ (Array.from({ length: n }, () => ({ kind: 'Audio' })));
}
/** The tracks you hear outside the clip panel; also where the clip panel's Auto audio starts. */
export function playAud() {
  const n = count(), f = curFile();
  return playTracks(st.aSel, st.aN, n, defaultAudio(details(n), f ? f.name : ''));
}
/** The Audio setting for the menu: how many tracks, which are on, each one's name, and the row's text. */
export function audioChoice() {
  const n = count(), tr = details(n), f = curFile(), dvr = isShadowPlayPair(tr, f ? f.name : '');
  const names = tr.map((t, i) => trackText(t, i, dvr).name), sel = playAud();
  return { n, sel, names, label: audioLabel(sel, n, names) };
}
/** Ticks or unticks a track in the Audio setting. The clip panel's Auto audio follows it. */
export function audioToggle(i) {
  st.aSel = pickTrack(playAud(), i); st.aN = count(); clip.aSel = null;
  audioApply();
}

/* ---------- playing them ---------- */
const extras = /** @type {HTMLAudioElement[]} */ ([]); let syncT = 0;
function setExtras(n) {
  extras.splice(0).forEach(x => { x.pause(); x.removeAttribute('src'); x.load() });
  for (let k = 0; k < n; k++) {
    const a = document.createElement('audio'); a.preload = 'auto'; a.src = v.currentSrc; a.muted = true; a.dataset.on = '';
    a.addEventListener('loadedmetadata', () => { const at = a.audioTracks; if (at) for (let i = 0; i < at.length; i++) at[i].enabled = i === k; a.currentTime = v.currentTime; syncExtras(false) }, { once: true });
    extras.push(a);
  }
}
/* keep the extra track players on the video's clock: jump only after a real seek or a big gap,
   otherwise correct small drift by playing slightly faster or slower (pitch is preserved) */
function syncExtras(seek) {
  for (const a of extras) {
    a.volume = v.volume; a.muted = v.muted || !a.dataset.on;
    if (a.readyState < 1) continue;
    const s = syncStep({ d: a.currentTime - v.currentTime, seek, paused: v.paused, rate: v.playbackRate });
    if (s.jump) a.currentTime = v.currentTime;
    a.playbackRate = s.rate;
    if (v.paused && !a.paused) a.pause();
    if (!v.paused && a.paused) a.play().catch(() => {});
  }
}
/** Plays the tracks that should be heard now: the clip panel's while it's open, else the Audio setting's. */
export function audioApply() {
  const at = v.audioTracks, n = count();
  if (!at || !n) { if (extras.length) setExtras(0); return }
  const sel = clip.on ? clipAud() : playAud();
  if (sel.length > 1) {
    // the video's own sound goes off and each track plays from its own element
    if (!extras.length) { for (let i = 0; i < n; i++) at[i].enabled = false; setExtras(n) }
    extras.forEach((a, i) => { a.dataset.on = sel.includes(i) ? '1' : '' });
    syncExtras(false);
  } else {
    if (extras.length) setExtras(0);
    for (let i = 0; i < n; i++) if (at[i].enabled !== sel.includes(i)) at[i].enabled = sel.includes(i);
  }
}
/** Another video is loading: its tracks are set up once it has loaded. */
export function audioReset() { setExtras(0) }
/** On every frame: keeps the extra players in time. */
export function audioTick() {
  if (extras.length && !v.paused && performance.now() - syncT > 250) { syncT = performance.now(); syncExtras(false) }
}

v.addEventListener('loadedmetadata', () => {
  audioApply(); setUI();
  // track names and default flags come from the file's details
  if (count() > 1) loadProbe().then(() => { audioApply(); setUI() });
});
v.addEventListener('seeked', () => { if (extras.length) syncExtras(true) });
['play', 'pause', 'ratechange', 'volumechange'].forEach(ev => v.addEventListener(ev, () => { if (extras.length) syncExtras(false) }));
