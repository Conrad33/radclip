// Clip export choices: resolution, frame rate and bitrate for a format and size limit, which audio
// tracks go in, and where encoding happens. Pure functions, tested in test/clip.test.js.

import { STD_FPS, srcRate } from './frames.js';
import { fmt3, chans, dirOf } from './format.js';

/** Format names as shown. @type {Record<ClipFormat, string>} */
export const FMTN = { h264: 'H.264', hevc: 'HEVC', av1: 'AV1', gif: 'GIF' };

/** Resolutions offered below the source's own. */
export const RES = [2160, 1440, 1080, 720, 480, 360, 240];

/** The resolutions a clip can have: the source's own, then the standard ones below it. @param {number} srcH */
export const resChoices = srcH => [srcH, ...RES.filter(h => h < srcH)];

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
  const hs = resChoices(src.h);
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
/* ---------- the clip box's inputs and labels ---------- */

/** The max size box's number, accepting a comma as the decimal mark; NaN when it isn't a number.
    @param {string} s */
export const parseMb = s => parseFloat(String(s).replace(',', '.'));

/**
 * The source video's size, frame rate and codec for planning. The video element's own size wins (it's
 * what plays); then the file's details; then 1080p. The rate comes from the file's frame timings when it
 * has a variable frame rate, else its reported rate, else the frame length measured while playing.
 * @param {{ videoWidth: number, videoHeight: number, track?: TrackInfo | null, fd?: number, ft?: number[] | null }} o
 * @returns {{ h: number, w: number, fps: number, codec: string }}
 */
export function clipSource({ videoWidth, videoHeight, track, fd, ft }) {
  return {
    h: videoHeight || (track && track.height) || 1080,
    w: videoWidth || (track && track.width) || 1920,
    fps: srcRate(ft, (track && track.fps) || (fd ? 1 / fd : 60)),
    codec: (track && track.codec) || '',
  };
}

/**
 * Whether the quality settings are Custom: a resolution or frame rate picked, or audio tracks other than
 * the default (GIFs have no audio, so only the first two count for them).
 * @param {{ res: string, fps: string, fmt: ClipFormat, aSel: number[] | null, defAudio: number[] }} o
 */
export function isCustom({ res, fps, fmt, aSel, defAudio }) {
  const aud = fmt !== 'gif' && !!aSel && aSel.join() !== defAudio.join();
  return res !== 'auto' || fps !== 'auto' || aud;
}

/**
 * The option to light up for a value: the nearest one, since a GIF made to fit can land between sizes
 * and a 59.94 fps source between rates.
 * @param {[string, string][]} opts value and label @param {string | number} val @returns {string}
 */
export const nearestOption = (opts, val) => opts.reduce((a, o) => Math.abs(+o[0] - +val) < Math.abs(+a[0] - +val) ? o : a, opts[0])[0];

/** A clip's length as shown: tenths of a second under a minute (9.6 s), else 1:05.3. @param {number} len */
export const lenText = len => len < 60 ? len.toFixed(1) + ' s' : fmt3(len);

/**
 * An audio track's row: the extra name after "Track n" (its own name, or game/mic for a ShadowPlay pair)
 * and the detail line (channels · kHz · codec).
 * @param {TrackInfo} t @param {number} i its position among the audio tracks @param {boolean} shadowPlay
 * @returns {{ name: string, sub: string }}
 */
export function trackText(t, i, shadowPlay) {
  const khz = t.sample_rate ? +(t.sample_rate / 1000).toFixed(1) + ' kHz' : null;
  return { name: t.name || (shadowPlay ? (i ? 'mic' : 'game') : ''), sub: [chans(t.channels), khz, t.codec].filter(Boolean).join(' · ') };
}

/** The audio selection with track n ticked or unticked, in track order.
    @param {number[] | null} sel @param {number} n @param {boolean} on @returns {number[]} */
export const toggleTrack = (sel, n, on) => on ? [...new Set([...(sel || []), n])].sort((a, b) => a - b) : (sel || []).filter(x => x !== n);

/**
 * The resolution setting after switching format. GIF and video sizes differ so much that a picked
 * resolution doesn't carry over between them: it moves to the new kind's starting size (480p for GIF,
 * Auto's pick for video). Returns the new setting, or null to keep it.
 * @param {ClipFormat} was @param {ClipFormat} now @param {string} res @param {number} srcH
 * @param {number} autoH what Auto would pick for video
 */
export function resAfterFormat(was, now, res, srcH, autoH) {
  if ((was === 'gif') === (now === 'gif') || res === 'auto') return null;
  return String(now === 'gif' ? Math.min(srcH, 480) : autoH);
}

/* ---------- exporting ---------- */

/**
 * The export's options for the backend (clip.rs ClipOpts), from the plan. Height and frame rate are only
 * sent when they change from the source (GIF always sets both); null keeps the source's.
 * @param {{ path: string, s: number, e: number, src: { h: number, fps: number }, pl: ReturnType<typeof planClip> }} o
 * @returns {ClipOpts}
 */
export function exportOpts({ path, s, e, src, pl }) {
  const gif = pl.fmt === 'gif';
  return {
    path, start: s, end: e, maxMb: pl.noLimit ? 0 : pl.mb, format: pl.fmt,
    height: gif || pl.h < src.h ? pl.h : null,
    fps: gif || Math.abs(pl.f - src.fps) > 0.01 ? pl.f : null,
    audio: pl.aSel, audioKbps: ('audK' in pl && pl.audK) || 128, fpsLocked: !!pl.fpsLocked, srcHeight: src.h,
    maxVideoKbps: gif || !('cap' in pl) ? null : pl.cap ?? null,
  };
}

/** What to show for a failed export: a title and ffmpeg's last line, kept short. Null when it was cancelled.
    @param {string} msg @returns {[string, string] | null} */
export function exportError(msg) {
  if (msg === 'cancelled') return null;
  let t = msg.split('\n').map(x => x.trim()).filter(Boolean).pop() || msg;
  t = t.replace(/^\[[^\]]*\]\s*/, '');
  return ['Export failed', t.length > 90 ? t.slice(0, 88) + '…' : t];
}

/** Where the save dialog starts: next to the video, named after it with _clip.
    @param {string} filePath @param {string} fileName @param {string} ext */
export function savePath(filePath, fileName, ext) {
  const sep = filePath.includes('\\') ? '\\' : '/';
  return dirOf(filePath) + sep + fileName.replace(/\.[^.]+$/, '') + '_clip.' + ext;
}

/* ---------- previewing audio tracks ---------- */

/**
 * Keeping a track's audio element on the video's clock, given how far ahead of the video it is (d,
 * seconds): jump after a real seek or a big gap, otherwise nudge its speed to close small drift (pitch
 * is kept). Returns whether to jump and the playback rate to use.
 * @param {{ d: number, seek: boolean, paused: boolean, rate: number }} o @returns {{ jump: boolean, rate: number }}
 */
export function syncStep({ d, seek, paused, rate }) {
  if (seek || Math.abs(d) > 0.3) return { jump: Math.abs(d) > 0.01, rate };
  if (!paused && Math.abs(d) > 0.03) return { jump: false, rate: rate * (d > 0 ? 0.96 : 1.04) };
  return { jump: false, rate };
}
