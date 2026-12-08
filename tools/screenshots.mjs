// Makes the README screenshots (docs/player.png and docs/clip.png) from the page, so they can be
// made again after the UI changes or to show another video:
//
//   npm run screenshots -- <folder of videos> [--video name] [--at seconds] [--clip-at seconds] [--out docs]
//
// It starts the page server (tools/page-server.mjs) and a headless, muted Edge, opens the video,
// pauses at --at (default: a third of the way in) and captures the player, then opens the clip panel
// with up to 10 seconds from --clip-at (default: --at) selected and a 20 MB limit and captures that. Nothing shows on screen or
// plays sound. --video picks a file from the folder (default: the first). Shots are 1280×720.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d };
const folder = args.find((a, i) => !a.startsWith('--') && !['--video', '--at', '--clip-at', '--out'].includes(args[i - 1]));
if (!folder) { console.error('usage: npm run screenshots -- <folder of videos> [--video name] [--at seconds] [--clip-at seconds] [--out docs]'); process.exit(1) }
const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(opt('--out', path.join(here, '..', 'docs')));
const W = 1280, H = 720;

const EDGE = [
  process.env.EDGE,
  path.join(process.env['ProgramFiles(x86)'] || '', 'Microsoft/Edge/Application/msedge.exe'),
  path.join(process.env.ProgramFiles || '', 'Microsoft/Edge/Application/msedge.exe'),
].find(p => p && fs.existsSync(p));
if (!EDGE) { console.error('Edge not found; set EDGE to the path of msedge.exe (or another Chromium browser)'); process.exit(1) }

const sleep = ms => new Promise(r => setTimeout(r, ms));
const kids = [];
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'radclip-shots-'));
function cleanup() {
  for (const k of kids) try { k.kill() } catch {}
  // Edge holds its profile for a moment after it exits
  for (let i = 0; i < 20; i++) try { fs.rmSync(profile, { recursive: true, force: true }); break } catch { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100) }
}
process.on('exit', cleanup);
process.on('SIGINT', () => process.exit(130));

/** Starts the page server on a free port; resolves to its address. */
function startServer() {
  const port = 5200 + Math.floor(Math.random() * 500);
  const srv = spawn(process.execPath, [path.join(here, 'page-server.mjs'), folder, '--port', String(port), '--release'], { stdio: ['ignore', 'pipe', 'inherit'] });
  kids.push(srv);
  return new Promise((ok, no) => {
    srv.stdout.on('data', d => { if (String(d).includes('RadClip page on')) ok(`http://localhost:${port}`) });
    srv.on('exit', c => no(new Error(`page server exited (${c})`)));
  });
}

/** Starts headless Edge; resolves to the WebSocket address of its first page. */
async function startEdge() {
  kids.push(spawn(EDGE, [
    '--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
    '--mute-audio', '--autoplay-policy=no-user-gesture-required',
    `--window-size=${W},${H}`, '--force-device-scale-factor=1', '--hide-scrollbars',
    '--no-first-run', '--no-default-browser-check', '--disable-extensions', 'about:blank',
  ], { stdio: 'ignore' }));
  const file = path.join(profile, 'DevToolsActivePort');
  for (let i = 0; i < 100 && !fs.existsSync(file); i++) await sleep(100);
  const port = fs.readFileSync(file, 'utf8').split('\n')[0];
  const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  return pages.find(p => p.type === 'page').webSocketDebuggerUrl;
}

/** A Chrome DevTools Protocol connection to one page. */
async function connect(url) {
  const ws = new WebSocket(url);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no });
  let id = 0; const wait = new Map();
  ws.onmessage = e => {
    const m = JSON.parse(e.data), w = wait.get(m.id);
    if (!w) return;
    wait.delete(m.id);
    if (m.error) w.no(new Error(m.error.message)); else w.ok(m.result);
  };
  const send = (method, params = {}) => new Promise((ok, no) => { wait.set(++id, { ok, no }); ws.send(JSON.stringify({ id, method, params })) });
  /** Runs an expression in the page (awaiting it if it's a promise) and returns its value. */
  const run = async expr => {
    const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  };
  return { send, run };
}

async function shot(cdp, name) {
  await sleep(400);  // let transitions finish
  const { data } = await cdp.send('Page.captureScreenshot', { format: 'png' });
  const file = path.join(out, name);
  fs.writeFileSync(file, Buffer.from(data, 'base64'));
  console.log('wrote', file);
}

const base = await startServer();
const cdp = await connect(await startEdge());
await cdp.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });
await cdp.send('Page.enable');
await cdp.send('Page.navigate', { url: base });
await cdp.run(`new Promise(r => { const t = setInterval(() => { if (document.querySelector('#player:not(.starting)') || document.readyState === 'complete' && window.__calls.includes('page_ready')) { clearInterval(t); r() } }, 50) })`);

const video = opt('--video', null), at = opt('--at', null);
fs.mkdirSync(out, { recursive: true });
// What the page needs: the video open and paused at the frame to show. The fake backend's file info
// is changed to match the video, and to a PC with every encoder, so the clip panel shows real choices.
const info = await cdp.run(`(async () => {
  const v = document.querySelector('video');
  const { st } = await import('/js/ui/state.js');
  const { openPath } = await import('/js/ui/playlist.js');
  const files = FAKE.open_target.files;
  const want = ${JSON.stringify(video)};
  const f = want ? files.find(f => f.name === want) : files[0];
  if (!f) throw new Error(want ? 'no video named ' + want + ' in the folder' : 'no videos in the folder');
  if (!st.files[st.idx] || st.files[st.idx].path !== f.path) await openPath(f.path);
  if (v.readyState < 2) await new Promise((ok, no) => { v.addEventListener('loadeddata', ok, { once: true }); v.addEventListener('error', () => no(new Error('the video did not load')), { once: true }) });
  v.pause();  // Edge runs with --mute-audio, so it never makes a sound
  const t = FAKE.probe_file.tracks.find(t => t.kind === 'Video'); t.width = v.videoWidth; t.height = v.videoHeight;
  const hw = c => ({ hw: c + '_nvenc', vendor: 'NVIDIA' });
  Object.assign(FAKE.clip_encoders, { h264: hw('h264'), hevc: hw('hevc'), av1: hw('av1') });
  return { name: f.name, dur: v.duration, w: v.videoWidth, h: v.videoHeight };
})()`);
console.log(`${info.name}: ${info.w}×${info.h}, ${info.dur.toFixed(1)} s`);

const t0 = at != null ? Math.min(+at, info.dur) : info.dur / 3;
const seek = t => cdp.run(`new Promise(r => { const v = document.querySelector('video'); v.addEventListener('seeked', () => requestAnimationFrame(() => r()), { once: true }); v.currentTime = ${t} })`);
// the controls show while the mouse is over the player
const hover = () => cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: W / 2, y: H / 2 });

await seek(t0);
await hover();
await shot(cdp, 'player.png');

// the clip panel: up to 10 seconds selected, a 20 MB limit, shown on a frame inside the clip
const c0 = opt('--clip-at', null) != null ? Math.min(+opt('--clip-at'), info.dur) : t0;
const len = Math.min(10, (info.dur - c0) * 0.8);
await seek(c0);
await cdp.run(`(async () => {
  const { clipOpen, clipSet } = await import('/js/ui/clip.js');
  clipOpen(true);
  const m = document.querySelector('#cmb'); m.value = '20'; m.dispatchEvent(new Event('input', { bubbles: true }));
  clipSet('s');
})()`);
await seek(c0 + len);
await cdp.run(`import('/js/ui/clip.js').then(m => m.clipSet('e'))`);
await seek(c0 + len / 2);
await cdp.run(`document.activeElement && document.activeElement.blur(); document.querySelector('#osd').classList.remove('on')`);
await hover();
await shot(cdp, 'clip.png');
process.exit(0);
