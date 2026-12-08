// Serves the page (dist/) in a normal browser with a fake Tauri backend, to try UI changes without
// building or launching the app:
//
//   npm run page -- [folder of videos] [--port 5173] [--restarted] [--delay ms] [--release]
//
// Then open http://localhost:5173. The folder's videos are the up next list (with no folder, the
// page starts empty). Commands that need the real app (exports, thumbnails, frame times, updates)
// return fixed or empty answers; see FAKE below. --restarted makes the page start as if it had been
// restarted after a crash. --delay holds every answer that many milliseconds, to see loading
// states. --release makes it a release build (no badge in the title bar). Window calls (minimize,
// full screen…) are logged to window.__calls.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const flag = n => args.includes(n);
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d };
const port = +opt('--port', 5173);
const delay = +opt('--delay', 0);
const folder = args.find((a, i) => !a.startsWith('--') && !['--port', '--delay'].includes(args[i - 1])) || null;
const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const VIDEO = /\.(mp4|m4v|mkv|webm|mov|ogv)$/i;

const videos = folder ? fs.readdirSync(folder).filter(n => VIDEO.test(n)).map(name => {
  const p = path.join(folder, name), s = fs.statSync(p);
  return { name, path: p.replaceAll('\\', '/'), size: s.size, mtime: s.mtimeMs };
}) : [];

// answers for invoke(); anything missing returns null
const FAKE = {
  page_ready: null,
  app_version: '1.0.0',
  build_info: { version: '1.0.0', kind: flag('--release') ? 'release' : 'dev' },
  initial_path: videos[0] ? videos[0].path : null,
  open_target: videos.length ? { folder: path.basename(folder), files: videos, start: null } : { folder: '', files: [], start: null },
  recovery: flag('--restarted') && videos[0] ? { resume: { path: videos[0].path, at: 3, playing: true }, cause: 'crash' } : { resume: null, cause: null },
  reporting: 'ask',
  probe_file: { container: 'MPEG-4', tracks: [{ kind: 'Video', codec: 'H.264 (AVC)', width: 1920, height: 1080, fps: 60 }, { kind: 'Audio', codec: 'AAC', channels: 2, sample_rate: 48000 }] },
  clip_encoders: { ffmpeg: true, version: '7.1', h264: { hw: 'h264_nvenc', vendor: 'NVIDIA' }, hevc: { reason: 'unsupported' }, av1: { reason: 'unsupported' }, tests: [] },
  cache_info: { videos: 0, bytes: 0 },
  list_thumb: { thumb: null, dur: null },
  frame_times: [],
  check_update: null,
};

const stub = `<script>
window.__calls = [];
const FAKE = ${JSON.stringify(FAKE)};
const win = new Proxy({}, { get: (_, k) => (...a) => { window.__calls.push('window.' + String(k)); return Promise.resolve(k === 'isMaximized' || k === 'isFullscreen' ? false : undefined) } });
window.__TAURI__ = {
  core: {
    invoke: async (cmd, a) => { window.__calls.push(cmd); if (${delay}) await new Promise(r => setTimeout(r, ${delay})); if (cmd === 'open_target' && a && a.path) { const t = FAKE.open_target; return { ...t, start: t.files.some(f => f.path === a.path) ? a.path : null } } return cmd in FAKE ? FAKE[cmd] : null },
    convertFileSrc: p => '/media/' + encodeURIComponent(p.split('/').pop()),
  },
  window: { getCurrentWindow: () => win },
  event: { listen: async () => () => {} },
};
</script>`;

const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.mp4': 'video/mp4', '.webm': 'video/webm', '.mkv': 'video/x-matroska', '.mov': 'video/quicktime' };

http.createServer((req, res) => {
  let p = decodeURIComponent(req.url.split('?')[0]);
  if (p === '/') p = '/index.html';
  // /media/<name> is a video from the folder; anything else is a file in dist/, and nothing outside either
  const media = p.startsWith('/media/') && folder;
  const base = path.resolve(media ? folder : root), file = path.resolve(base, media ? path.basename(p) : '.' + p);
  if (!file.startsWith(base)) { res.writeHead(403); res.end(); return }
  fs.stat(file, (err, st) => {
    if (err || !st.isFile()) { res.writeHead(404); res.end(); return }
    const type = types[path.extname(file).toLowerCase()] || 'application/octet-stream';
    if (p === '/index.html') {
      const html = fs.readFileSync(file, 'utf8').replace('<head>', '<head>' + stub);
      res.writeHead(200, { 'content-type': type, 'cache-control': 'no-store' }); res.end(html); return;
    }
    // videos need range requests, or the browser can't seek in them
    const m = /bytes=(\d*)-(\d*)/.exec(req.headers.range || '');
    if (m) {
      const start = m[1] ? +m[1] : st.size - +m[2], end = m[1] && m[2] ? +m[2] : st.size - 1;
      if (start >= st.size || end < start) { res.writeHead(416, { 'content-range': `bytes */${st.size}` }); res.end(); return }
      res.writeHead(206, { 'content-type': type, 'content-range': `bytes ${start}-${end}/${st.size}`, 'accept-ranges': 'bytes', 'content-length': end - start + 1 });
      fs.createReadStream(file, { start, end }).pipe(res); return;
    }
    res.writeHead(200, { 'content-type': type, 'content-length': st.size, 'accept-ranges': 'bytes', 'cache-control': 'no-store' });
    fs.createReadStream(file).pipe(res);
  });
}).listen(port, () => console.log(`RadClip page on http://localhost:${port}` + (folder ? ` with ${videos.length} videos from ${folder}` : '')));
