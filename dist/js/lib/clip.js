// Clip export choices: resolution, frame rate and bitrate for a format and size limit, which audio
// tracks go in, and where encoding happens. Pure functions, tested in test/clip.test.js.

import { STD_FPS } from './frames.js';

/** Format names as shown. @type {Record<ClipFormat, string>} */
export const FMTN = { h264: 'H.264', hevc: 'HEVC', av1: 'AV1', gif: 'GIF' };

/** Resolutions offered below the source's own. */
export const RES = [2160, 1440, 1080, 720, 480, 360, 240];

/** GIF stores frame delays in hundredths of a second, so only 100/n rates play evenly; Auto uses 20 and 10. */
export const GIFR = [50, 25, 20, 15, 10];

/** GIF rates up to the source's own (or the source's own, rounded, when it's below all of them). @param {number} sf */
export const gifRates = sf => {
  const l = GIFR.filter(x => x <= sf + 0.5);
  return l.length ? l : [Math.round(sf)];
};

/* Lowest H.264 bitrate (kbps, at 30 fps) at which each resolution is used. From Apple's HLS Authoring
   Specification ladder: the highest rung Apple lists for that size (game footage is hard to compress),
   with 1440p/2160p from Apple's HEVC rungs ÷ 0.75, and 480p using Apple's 540p rung. Apple lists
   720p and up "same as source", so 60 fps rungs are converted with YouTube's 60-vs-30 fps ratio (1.5×). */
export const LAD30 = [[2160, 14933], [1440, 7200], [1080, 5200], [720, 3000], [480, 1333], [360, 365], [240, 145]];

/** The ladder's bitrate for a height: log-interpolated between rungs, by pixel count beyond the ends. @param {number} h */
export function ladK(h) {
  const L = LAD30, top = L[0], bottom = L[L.length - 1];
  if (h >= top[0]) return top[1] * (h / top[0]) ** 2;
  if (h <= bottom[0]) return bottom[1] * (h / bottom[0]) ** 2;
  for (let i = 0; i < L.length - 1; i++) {
    const [h1, k1] = L[i], [h2, k2] = L[i + 1];
    if (h <= h1 && h >= h2) {
      const t = Math.log(h / h2) / Math.log(h1 / h2);
      return k2 * (k1 / k2) ** t;
    }
  }
  return bottom[1];
}

/** YouTube's recommended bitrates for 60 fps are 1.5× those for 30 fps: each doubling of frame rate costs 1.5×.
    @param {number} f */
export const fpsK = f => 1.5 ** Math.log2(Math.max(1, f) / 30);

/* Frame rates you can pick: the source's own rate and the ones that keep every 2nd, 3rd… frame, so
   motion stays even (60: 60, 30, 20, 15). GIF keeps its own list, since it times frames in hundredths. */
/** @param {{ fps: number }} src @param {ClipFormat} fmt */
export function fpsChoices(src, fmt) {
  if (fmt === 'gif') return gifRates(src.fps);
  const r = Math.round(src.fps * 1000) / 1000, l = [r];
  // an unusual rate (a recorder that captured as fast as it could, e.g. 35.218): halving it gives nothing
  // useful, so the choices below it are standard rates
  const std = STD_FPS.some(x => Math.abs(r - x) / x < 0.002 || Math.abs(r * 1.001 - x) / x < 0.002);
  if (!std) return [r, ...[60, 30, 15, 10].filter(x => x < r * 0.97)].slice(0, 4);
  for (let n = 2; n <= 8 && l.length < 4; n++) {
    const x = r / n, xi = Math.round(x);
    if (x < 10) break;
    if (Math.abs(x - xi) < 0.01 * n || n === 2) l.push(Math.round(x * 1000) / 1000);
  }
  return l;
}

/** The audio tracks a clip starts with (indexes into the file's audio tracks).
    @param {{ default?: boolean | null, name?: string | null }[]} tracks @param {string} fileName */
export function defaultAudio(tracks, fileName) {
  const n = tracks.length;
  if (n <= 1) return tracks.map((_, i) => i);
  // ShadowPlay's separate tracks are game + mic with no mix track, so both belong in the clip
  if (isShadowPlayPair(tracks, fileName)) return [0, 1];
  // otherwise follow the file's own default flags; if they don't single anything out, use track 1
  const flagged = tracks.map((t, i) => t.default ? i : -1).filter(i => i >= 0);
  return flagged.length && flagged.length < n ? flagged : [0];
}

/** An NVIDIA ShadowPlay recording with its game and mic tracks kept apart (both unnamed).
    @param {{ name?: string | null }[]} tracks @param {string} fileName */
export const isShadowPlayPair = (tracks, fileName) => tracks.length === 2 && /\.DVR\./i.test(fileName) && !tracks.some(t => t.name);

/**
 * What an export will produce.
 * @param {object} i
 * @param {ClipFormat} i.fmt
 * @param {{h:number,w:number,fps:number,codec:string}} i.src the source video
 * @param {number} i.len clip length, seconds
 * @param {number} i.mb size limit in MB; 0 or NaN for none
 * @param {string} i.res 'auto' or a height
 * @param {string} i.fps 'auto' or a rate
 * @param {boolean} i.custom whether any quality setting isn't Auto (passed through)
 * @param {number[]} i.aSel audio tracks to include
 * @param {number} i.nAudio audio tracks in the file
 * @param {number} [i.fileSize] bytes, for the source's own bitrate
 * @param {number} [i.fileDur] seconds, for the source's own bitrate
 */
export function planClip({ fmt, src, len, mb, res, fps, custom, aSel, nAudio, fileSize, fileDur }) {
  const dur = Math.max(0.05, len);
  const maxB = (mb > 0 ? mb : 0) * 1e6, noLimit = !(maxB > 0), ar = src.w / src.h;
  const hs = [src.h, ...RES.filter(h => h < src.h)];
  if (fmt === 'gif') {
    const gl = gifRates(src.fps);
    const h0 = res === 'auto' ? Math.min(src.h, 480) : Math.min(+res, src.h);
    const f0 = fps === 'auto' ? (gl.find(x => x <= 20) || gl[gl.length - 1]) : (gl.find(x => x <= +fps) || gl[gl.length - 1]);
    let h = h0, f = f0;
    /** @param {number} h @param {number} f */
    const est = (h, f) => h * h * ar * f * dur * 0.1;
    // to fit: Auto drops the frame rate from 20 straight to 10 (both play evenly) and then the resolution; a frame rate you picked stays
    if (!noLimit) for (let k = 0; k < 20 && est(h, f) > maxB * 0.92; k++) {
      if (fps === 'auto' && f > 10 && gl.includes(10) && h <= 360) f = 10;
      else if (h > 64) h = Math.max(64, Math.round(h * 0.85 / 2) * 2);
      else break;
    }
    const low = !noLimit && (h < h0 * 0.75 || f < f0 * 0.6);
    const e = est(h, f);
    return { fmt, custom, h, f, est: noLimit ? e : Math.min(e, Math.max(maxB, e * 0.5)), mb, maxB, noLimit, low, aSel, fpsLocked: fps !== 'auto', ok: true };
  }
  // AAC 128 kbps; 96 (the bottom of Twitch's recommended range) when 128 would take over a tenth of a tight budget
  const audK = !noLimit && maxB * 8 / 1000 / dur < 1280 ? 96 : 128, aud = aSel.length ? audK : 0;
  // the source's own video bitrate, scaled for the output's size, frame rate and codec efficiency
  /** @type {Record<string, number>} */
  const eff = { h264: 1, hevc: 0.7, av1: 0.6 };
  const srcCodec = src.codec.includes('HEVC') ? 'hevc' : src.codec === 'AV1' ? 'av1' : 'h264';
  const sd = fileDur || dur;
  const srcVk = fileSize != null && sd ? Math.max(500, fileSize * 8 / 1000 / sd - nAudio * 160) : 0;
  /** @param {number} h @param {number} f */
  const needK = (h, f) => ladK(h) * fpsK(f) * (eff[fmt] || 1);
  /** @param {number} h @param {number} f */
  const capAt = (h, f) => srcVk ? Math.max(300, srcVk * (h * h) / (src.h * src.h) * (f / src.fps) * (eff[fmt] || 1) / (eff[srcCodec] || 1) * 1.15) : 0;
  let f = fps === 'auto' ? src.fps : Math.min(+fps, src.fps);
  /** @type {number} */ let h;
  if (noLimit) {
    // full resolution and frame rate (or your picks) at about the recording's own bitrate
    h = res === 'auto' ? src.h : Math.min(+res, src.h);
    const vk = capAt(h, f) || needK(h, f) * 1.5;
    return { fmt, custom, h, f, est: (vk + aud) * 1000 / 8 * dur, mb: 0, maxB: 0, noLimit, low: false, aSel, audK, cap: vk, ok: true };
  }
  const vk = Math.max(30, maxB * 8 / 1000 / dur * 0.97 - aud);
  /** @param {number} x */
  const fits = x => vk >= needK(x, f);
  if (res === 'auto') {
    h = hs.find(fits) || hs[hs.length - 1];
    // below 480p, 30 fps: Apple's ladder also caps its small rungs at 30 fps
    if (fps === 'auto' && h < 480 && h < src.h && src.fps > 32) { f = 30; h = hs.find(fits) || hs[hs.length - 1] }
  } else h = Math.min(+res, src.h);
  const cap = capAt(h, f);
  const use = cap ? Math.min(vk, cap) : vk;
  const est = (use + aud) * 1000 / 8 * dur * 1.01;
  // Low quality: the size limit (not the source) leaves under 70% of the bitrate the ladder lists for this resolution
  const sizeLimited = !cap || vk < cap;
  const low = sizeLimited && vk < needK(h, f) * 0.7;
  return { fmt, custom, h, f, est, mb, maxB, noLimit, low, aSel, audK, cap: cap || null, ok: true };
}

/** Where a format will be encoded, and the hover text that says why; null when there's nothing to say.
    @param {Encoders | null} enc @param {ClipFormat} fmt
    @returns {{ gpu: boolean, warn?: boolean, tip: string } | null} */
export function encInfo(enc, fmt) {
  if (!enc || !enc.ffmpeg) return null;
  if (fmt === 'gif') return null; // GIFs are always made on the CPU
  const f = enc[fmt] || /** @type {Partial<FormatEnc>} */ ({});
  if (f.hw) return { gpu: true, tip: 'Using your graphics card' };
  // a card that's there but failed is the one case the user can fix, so it's marked
  if (f.reason === 'failed') return { gpu: false, warn: true, tip: "Your graphics card didn't respond. See Diagnostics in About." };
  return { gpu: false, tip: f.reason === 'unsupported' ? `Your graphics card doesn't support ${FMTN[fmt]}` : 'No compatible graphics card' };
}

/** Diagnostics rows, one per video format: [format, encoder, 'ok'|'warn'|'gr', note?, error?].
    @param {Partial<Encoders>} enc @returns {(string | null | undefined)[][]} */
export function diagRows(enc) {
  /** @type {(string | null | undefined)[][]} */
  const r = [];
  for (const f of /** @type {const} */ (['h264', 'hevc', 'av1'])) {
    const x = enc[f] || /** @type {Partial<FormatEnc>} */ ({});
    if (x.hw) r.push([FMTN[f], x.vendor, 'ok']);
    else if (x.reason === 'failed') r.push([FMTN[f], 'CPU', 'warn', `Your ${x.failed_vendor} graphics card didn't respond.`, x.error]);
    else r.push([FMTN[f], 'CPU', 'gr', x.reason === 'unsupported' ? `Your graphics card doesn't support ${FMTN[f]} encoding.` : 'No compatible graphics card found.']);
  }
  return r;
}

/** Whether Diagnostics should warn: ffmpeg missing, or a graphics card that failed its test.
    @param {Partial<Encoders>} enc */
export const diagWarn = enc => !enc.ffmpeg || diagRows(enc).some(x => x[2] === 'warn');
