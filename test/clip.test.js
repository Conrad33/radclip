import { test } from 'node:test';
import assert from 'node:assert/strict';
import { gifRates, ladK, fpsK, fpsChoices, defaultAudio, planClip, encInfo, diagRows, resChoices, parseMb, clipSource, isCustom, nearestOption,
  lenText, trackText, toggleTrack, resAfterFormat, exportOpts, exportError, savePath, syncStep } from '../dist/js/lib/clip.js';

const near = (a, b, eps = 1e-9) => assert.ok(Math.abs(a - b) <= eps, `${a} ≉ ${b}`);
const src1080 = { h: 1080, w: 1920, fps: 60, codec: 'H.264 (AVC)' };
const input = o => ({ fmt: 'h264', src: src1080, len: 30, mb: 0, res: 'auto', fps: 'auto', custom: false, aSel: [0], nAudio: 1, ...o });

test('ladK follows the ladder, interpolating between rungs', () => {
  assert.equal(ladK(1080), 5200);
  assert.equal(ladK(240), 145);
  near(ladK(2160), 14933);
  // beyond either end it scales with pixel count
  near(ladK(4320), 14933 * 4);
  near(ladK(120), 145 / 4);
  const mid = ladK(900);
  assert.ok(mid > 3000 && mid < 5200);
});

test('fpsK: each doubling of frame rate costs 1.5x', () => {
  assert.equal(fpsK(30), 1);
  near(fpsK(60), 1.5);
  near(fpsK(120), 2.25);
  assert.equal(fpsK(0), fpsK(1));
});

test('gifRates keeps rates that play evenly, up to the source', () => {
  assert.deepEqual(gifRates(60), [50, 25, 20, 15, 10]);
  assert.deepEqual(gifRates(24), [20, 15, 10]);
  assert.deepEqual(gifRates(8), [8]);
});

test('fpsChoices: the source rate and its even divisions', () => {
  assert.deepEqual(fpsChoices({ fps: 60 }, 'h264'), [60, 30, 20, 15]);
  assert.deepEqual(fpsChoices({ fps: 59.94 }, 'av1'), [59.94, 29.97, 19.98, 14.985]);
  assert.deepEqual(fpsChoices({ fps: 24 }, 'h264'), [24, 12]);
  // an unusual rate offers standard rates below it
  assert.deepEqual(fpsChoices({ fps: 35.218 }, 'h264'), [35.218, 30, 15, 10]);
  assert.deepEqual(fpsChoices({ fps: 60 }, 'gif'), [50, 25, 20, 15, 10]);
});

test('defaultAudio: one track, ShadowPlay pairs, default flags', () => {
  assert.deepEqual(defaultAudio([], 'a.mp4'), []);
  assert.deepEqual(defaultAudio([{}], 'a.mp4'), [0]);
  // ShadowPlay keeps game and mic apart, unnamed: both go in
  assert.deepEqual(defaultAudio([{}, {}], 'Game 2026.DVR.mp4'), [0, 1]);
  assert.deepEqual(defaultAudio([{ name: 'Game' }, { name: 'Mic' }], 'Game.DVR.mp4'), [0]);
  // the file's default flags, unless they flag everything or nothing
  assert.deepEqual(defaultAudio([{}, { default: true }, {}], 'a.mkv'), [1]);
  assert.deepEqual(defaultAudio([{ default: true }, { default: true }], 'a.mkv'), [0]);
  assert.deepEqual(defaultAudio([{}, {}], 'a.mkv'), [0]);
});

test('planClip without a size limit keeps the source resolution and rate', () => {
  const p = planClip(input({ fileSize: 600e6, fileDur: 600 }));
  assert.equal(p.noLimit, true);
  assert.equal(p.h, 1080);
  assert.equal(p.f, 60);
  assert.equal(p.low, false);
  assert.equal(p.mb, 0);
  // about the source's own bitrate: 8000 kbps less 160 for its audio track, plus 128 for ours
  near(p.cap, (8000 - 160) * 1.15);
  near(p.est, (p.cap + 128) * 1000 / 8 * 30);
});

test('planClip without a size limit or file size uses the ladder', () => {
  const p = planClip(input({ fileSize: undefined }));
  near(p.cap, ladK(1080) * fpsK(60) * 1.5);
});

test('planClip picks the largest resolution the size allows', () => {
  // 10 MB over 30 s in AV1: about 2460 kbps for video, enough for 480p60 but not 720p60
  const p = planClip(input({ fmt: 'av1', mb: 10 }));
  assert.equal(p.h, 480);
  assert.equal(p.f, 60);
  assert.equal(p.audK, 128);
  assert.equal(p.low, false);
  assert.ok(p.est <= 10e6);
});

test('planClip estimates stay under the limit', () => {
  for (const fmt of ['h264', 'hevc', 'av1']) for (const mb of [1, 4, 8, 25, 100]) for (const len of [5, 30, 300]) {
    // below about 130 kbps nothing fits (video doesn't go under 30 kbps, audio under 96)
    if (mb * 8000 / len < 130) continue;
    const p = planClip(input({ fmt, mb, len }));
    assert.ok(p.est <= mb * 1e6, `${fmt} ${mb} MB ${len} s: ${p.est}`);
  }
});

test('planClip with an impossible limit goes as small as it can', () => {
  const p = planClip(input({ mb: 1, len: 300 }));
  assert.deepEqual([p.h, p.f, p.audK], [240, 30, 96]);
  near(p.est, (30 + 96) * 1000 / 8 * 300 * 1.01);
});

test('planClip under a tight limit: 30 fps below 480p, smaller audio, low quality', () => {
  const p = planClip(input({ mb: 1, len: 60 }));
  assert.equal(p.h, 240);
  assert.equal(p.f, 30);
  assert.equal(p.audK, 96);
  assert.equal(p.low, true);
});

test('planClip keeps picked settings, clamped to the source', () => {
  const p = planClip(input({ mb: 1, len: 60, res: '2160', fps: '120', custom: true }));
  assert.equal(p.h, 1080);
  assert.equal(p.f, 60);
  assert.equal(p.custom, true);
});

test('planClip without audio gives the whole budget to video', () => {
  // 2.625 MB over 10 s is 2100 kbps: 128 of them for audio is what keeps it from 480p60
  const fit = aSel => { const p = planClip(input({ mb: 2.625, len: 10, aSel })); return [p.h, p.f] };
  assert.deepEqual(fit([0]), [480, 30]);
  assert.deepEqual(fit([]), [480, 60]);
});

test('planClip GIF: 480p and 20 fps to start', () => {
  const p = planClip(input({ fmt: 'gif', len: 5, mb: 5, aSel: [] }));
  assert.deepEqual([p.h, p.f, p.low, p.fpsLocked], [480, 20, false, false]);
});

test('planClip GIF to fit: shrinks, drops to 10 fps at 360p and below, flags low quality', () => {
  const p = planClip(input({ fmt: 'gif', len: 5, mb: 2, aSel: [] }));
  assert.deepEqual([p.h, p.f, p.low], [346, 10, true]);
  assert.ok(p.est <= 2e6);
});

test('planClip GIF keeps a picked frame rate', () => {
  const p = planClip(input({ fmt: 'gif', len: 5, mb: 2, fps: '20', aSel: [] }));
  assert.equal(p.f, 20);
  assert.equal(p.fpsLocked, true);
  assert.ok(p.h < 346);
});

const enc = {
  ffmpeg: true,
  h264: { hw: 'h264_nvenc', vendor: 'NVIDIA' },
  hevc: { reason: 'failed', failed_vendor: 'AMD', error: 'boom' },
  av1: { reason: 'unsupported' },
};

test('encInfo says where each format is encoded', () => {
  assert.deepEqual(encInfo(enc, 'h264'), { gpu: true, tip: 'Using your graphics card' });
  assert.equal(encInfo(enc, 'hevc').warn, true);
  assert.match(encInfo(enc, 'av1').tip, /doesn't support AV1/);
  assert.equal(encInfo(enc, 'gif'), null);
  assert.equal(encInfo({ ffmpeg: false }, 'h264'), null);
  assert.equal(encInfo(null, 'h264'), null);
  assert.equal(encInfo({ ffmpeg: true }, 'h264').tip, 'No compatible graphics card');
});

test('diagRows has one row per video format', () => {
  const r = diagRows(enc);
  assert.deepEqual(r[0], ['H.264', 'NVIDIA', 'ok']);
  assert.deepEqual(r[1], ['HEVC', 'CPU', 'warn', "Your AMD graphics card didn't respond.", 'boom']);
  assert.equal(r[2][2], 'gr');
});

test('resChoices: the source height, then standard heights below it', () => {
  assert.deepEqual(resChoices(1080), [1080, 720, 480, 360, 240]);
  assert.deepEqual(resChoices(1600), [1600, 1440, 1080, 720, 480, 360, 240]);
  assert.deepEqual(resChoices(200), [200]);
});

test('parseMb accepts a comma or a point, NaN for anything else', () => {
  assert.equal(parseMb('20'), 20);
  assert.equal(parseMb('20,5'), 20.5);
  assert.equal(parseMb('8.25 MB'), 8.25);
  assert.ok(Number.isNaN(parseMb('')));
  assert.ok(Number.isNaN(parseMb('abc')));
});

test('clipSource prefers what plays, then the file, then 1080p60', () => {
  const track = { kind: 'Video', codec: 'HEVC', width: 2560, height: 1440, fps: 60, sample_rate: null, channels: null, name: null, default: null };
  assert.deepEqual(clipSource({ videoWidth: 1920, videoHeight: 1080, track }), { w: 1920, h: 1080, fps: 60, codec: 'HEVC' });
  assert.deepEqual(clipSource({ videoWidth: 0, videoHeight: 0, track }), { w: 2560, h: 1440, fps: 60, codec: 'HEVC' });
  assert.deepEqual(clipSource({ videoWidth: 0, videoHeight: 0 }), { w: 1920, h: 1080, fps: 60, codec: '' });
  // no reported rate: the frame length measured while playing
  near(clipSource({ videoWidth: 0, videoHeight: 0, fd: 1 / 30 }).fps, 30);
});

test('isCustom: a picked resolution or rate, or non-default audio (not for GIF)', () => {
  const base = { res: 'auto', fps: 'auto', fmt: /** @type {const} */ ('h264'), aSel: [0], defAudio: [0] };
  assert.equal(isCustom(base), false);
  assert.equal(isCustom({ ...base, aSel: null }), false);
  assert.equal(isCustom({ ...base, res: '720' }), true);
  assert.equal(isCustom({ ...base, fps: '30' }), true);
  assert.equal(isCustom({ ...base, aSel: [0, 1] }), true);
  assert.equal(isCustom({ ...base, fmt: 'gif', aSel: [0, 1] }), false);
});

test('nearestOption lights the closest value', () => {
  const opts = [['1080', '1080p'], ['720', '720p'], ['480', '480p']];
  assert.equal(nearestOption(opts, '720'), '720');
  assert.equal(nearestOption(opts, 650), '720');
  assert.equal(nearestOption(opts, 2000), '1080');
  assert.equal(nearestOption([['60', '60'], ['30', '30']], 59.94), '60');
});

test('lenText: tenths under a minute, else minutes', () => {
  assert.equal(lenText(9.64), '9.6 s');
  assert.equal(lenText(59.9), '59.9 s');
  assert.equal(lenText(65.3), '1:05.3');
});

test('trackText names tracks and lists their details', () => {
  const t = { kind: 'Audio', codec: 'AAC', width: null, height: null, fps: null, sample_rate: 48000, channels: 2, name: null, default: null };
  assert.deepEqual(trackText(t, 0, false), { name: '', sub: 'Stereo · 48 kHz · AAC' });
  assert.deepEqual(trackText({ ...t, name: 'Commentary' }, 1, false), { name: 'Commentary', sub: 'Stereo · 48 kHz · AAC' });
  assert.deepEqual(trackText(t, 0, true).name, 'game');
  assert.deepEqual(trackText(t, 1, true).name, 'mic');
  assert.equal(trackText({ ...t, channels: 6, sample_rate: 44100 }, 0, false).sub, '5.1 · 44.1 kHz · AAC');
  assert.equal(trackText({ ...t, channels: null, sample_rate: null }, 0, false).sub, 'AAC');
});

test('toggleTrack keeps the selection in track order without repeats', () => {
  assert.deepEqual(toggleTrack([2], 0, true), [0, 2]);
  assert.deepEqual(toggleTrack([0, 2], 2, true), [0, 2]);
  assert.deepEqual(toggleTrack([0, 2], 0, false), [2]);
  assert.deepEqual(toggleTrack(null, 1, true), [1]);
  assert.deepEqual(toggleTrack(null, 1, false), []);
});

test('resAfterFormat moves a picked resolution between GIF and video', () => {
  assert.equal(resAfterFormat('h264', 'gif', '1080', 1440, 1080), '480');
  assert.equal(resAfterFormat('h264', 'gif', '1080', 360, 360), '360');
  assert.equal(resAfterFormat('gif', 'av1', '480', 1440, 1080), '1080');
  assert.equal(resAfterFormat('h264', 'av1', '720', 1440, 1080), null);  // video to video keeps it
  assert.equal(resAfterFormat('h264', 'gif', 'auto', 1440, 1080), null);  // Auto stays Auto
});

test('exportOpts sends height and rate only when they change from the source', () => {
  const src = { h: 1080, fps: 60 };
  const same = planClip(input({ mb: 0 }));
  const o = exportOpts({ path: 'C:/v/a.mp4', s: 1, e: 11, src, pl: same });
  assert.deepEqual({ ...o, maxVideoKbps: null }, { path: 'C:/v/a.mp4', start: 1, end: 11, maxMb: 0, format: 'h264', height: null, fps: null,
    audio: [0], audioKbps: 128, fpsLocked: false, srcHeight: 1080, maxVideoKbps: null });
  const small = planClip(input({ mb: 2, len: 60 }));
  const o2 = exportOpts({ path: 'a', s: 0, e: 60, src, pl: small });
  assert.equal(o2.maxMb, 2);
  assert.equal(o2.height, small.h < 1080 ? small.h : null);
  assert.equal(o2.audioKbps, small.audK);
});

test('exportOpts for GIF always sets height and rate, with no bitrate cap', () => {
  const pl = planClip(input({ fmt: 'gif', mb: 10, aSel: [] }));
  const o = exportOpts({ path: 'a', s: 0, e: 5, src: { h: 1080, fps: 60 }, pl });
  assert.equal(o.format, 'gif');
  assert.equal(o.height, pl.h);
  assert.equal(o.fps, pl.f);
  assert.equal(o.maxVideoKbps, null);
});

test('exportError keeps ffmpeg\'s last line, without its [tag], and short', () => {
  assert.equal(exportError('cancelled'), null);
  assert.deepEqual(exportError('ffmpeg failed\n[h264_nvenc @ 0x1] No capable devices found\n'), ['Export failed', 'No capable devices found']);
  const long = 'x'.repeat(200);
  const [, d] = /** @type {[string, string]} */ (exportError(long));
  assert.equal(d.length, 89);
  assert.ok(d.endsWith('…'));
});

test('savePath: next to the video, named after it with _clip', () => {
  assert.equal(savePath('C:\\Videos\\Game - Replay.mp4', 'Game - Replay.mp4', 'mp4'), 'C:\\Videos\\Game - Replay_clip.mp4');
  assert.equal(savePath('/home/v/a.b.mkv', 'a.b.mkv', 'gif'), '/home/v/a.b_clip.gif');
});

test('syncStep jumps after a seek or a big gap, else nudges speed', () => {
  assert.deepEqual(syncStep({ d: 0.5, seek: false, paused: false, rate: 1 }), { jump: true, rate: 1 });
  assert.deepEqual(syncStep({ d: 0.005, seek: true, paused: false, rate: 1 }), { jump: false, rate: 1 });
  assert.deepEqual(syncStep({ d: 0.05, seek: true, paused: false, rate: 1 }), { jump: true, rate: 1 });
  assert.deepEqual(syncStep({ d: 0.05, seek: false, paused: false, rate: 1 }), { jump: false, rate: 0.96 });
  assert.deepEqual(syncStep({ d: -0.05, seek: false, paused: false, rate: 2 }), { jump: false, rate: 2.08 });
  assert.deepEqual(syncStep({ d: 0.05, seek: false, paused: true, rate: 1 }), { jump: false, rate: 1 });
  assert.deepEqual(syncStep({ d: 0.01, seek: false, paused: false, rate: 1 }), { jump: false, rate: 1 });
});
