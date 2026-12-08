// Text for times, sizes, rates and paths. Pure functions, tested in test/format.test.js.

/** @param {number} n */
const pad2 = n => String(n).padStart(2, '0');

/** Player time: 1:05, 12:34, 1:02:03. @param {number} t */
export const fmt = t => {
  if (!isFinite(t)) t = 0;
  t = Math.max(0, t);
  const h = Math.floor(t / 3600), m = Math.floor(t / 60) % 60, s = Math.floor(t % 60);
  return (h ? h + ':' + pad2(m) : m) + ':' + pad2(s);
};

/** Clip time to a tenth of a second: 1:05.3. @param {number} t */
export const fmt3 = t => {
  t = Math.max(0, t || 0);
  // the small allowance stops floating point turning 65.3 into 1:05.2
  const m = Math.floor(t / 60), s = Math.floor((t - m * 60) * 10 + 1e-6) / 10;
  return m + ':' + s.toFixed(1).padStart(4, '0');
};

/** A video's length, rounded to the second: 0:07, 1:02:03. @param {number} d */
export const durStr = d => {
  d = Math.round(d);
  const h = Math.floor(d / 3600), m = Math.floor(d % 3600 / 60), x = pad2(d % 60);
  return h ? `${h}:${pad2(m)}:${x}` : `${m}:${x}`;
};

/** A time for a file name, with no characters Windows refuses: 1-05.250, 1-02-03.000. @param {number} t */
export const stamp = t => {
  t = Math.max(0, t);
  const h = Math.floor(t / 3600), m = Math.floor(t % 3600 / 60), sec = (t % 60).toFixed(3).padStart(6, '0');
  return h ? `${h}-${pad2(m)}-${sec}` : `${m}-${sec}`;
};

/** @type {Record<string, string>} */
const ENTITIES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
/** Escapes text for HTML, attributes included. @param {unknown} s */
export const esc = s => String(s).replace(/[&<>"']/g, c => ENTITIES[c]);

/** File size: 12.3 MB, 456 MB, 1.23 GB. @param {number} b bytes */
export const size = b => b >= 1e9 ? (b / 1e9).toFixed(2) + ' GB' : (b / 1e6).toFixed(b >= 1e8 ? 0 : 1) + ' MB';

/** Clip size, always to a tenth of a megabyte. @param {number} b bytes */
export const mbStr = b => (b / 1e6).toFixed(1) + ' MB';

/** Frame rate: whole rates as is, the common NTSC rates to two places (29.97), halves to one (12.5),
    anything else rounded (35.218 → 35).
    @param {number} r */
export const fpsStr = r => {
  const n = Math.round(r);
  if (Math.abs(r - n) < 0.01) return String(n);
  const ntsc = Math.round(r * 1.001);
  if (Math.abs(r * 1.001 - ntsc) < 0.01 && [24, 30, 48, 60, 120].includes(ntsc)) return r.toFixed(2);
  if (Math.abs(r * 2 - Math.round(r * 2)) < 0.01) return r.toFixed(1);
  return String(n);
};

/** Audio channel layout, or null when unknown. @param {number | null | undefined} n */
export const chans = n => !n ? null : n === 1 ? 'Mono' : n === 2 ? 'Stereo' : n === 6 ? '5.1' : n === 8 ? '7.1' : n + ' channels';

/** The folder part of a Windows or POSIX path. @param {string} p */
export const dirOf = p => p.replace(/[\\/][^\\/]*$/, '');

/** Whether version a is newer than b (numeric parts, optional leading v). @param {string} a @param {string} b */
export const verNewer = (a, b) => {
  /** @param {string} s */
  const parts = s => String(s).replace(/^v/i, '').split('.').map(Number);
  const x = parts(a), y = parts(b);
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const p = x[i] || 0, q = y[i] || 0;
    if (p !== q) return p > q;
  }
  return false;
};
