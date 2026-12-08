import { test } from 'node:test';
import assert from 'node:assert/strict';
import { codecName, containerName, muxedBy, infoTiles, audioRow, counterText } from '../dist/js/lib/info.js';

test('codec and container short names', () => {
  assert.equal(codecName('H.264 (AVC)'), 'H.264');
  assert.equal(codecName('H.265 (HEVC)'), 'HEVC');
  assert.equal(codecName('AV1'), 'AV1');
  assert.equal(containerName('Matroska (MKV)', 'a.mkv'), 'MKV');
  assert.equal(containerName('QuickTime (MOV)', 'a.mov'), 'MOV');
  assert.equal(containerName('MPEG-4', 'a.mp4'), 'MPEG-4');
  assert.equal(containerName(null, 'clip.webm'), 'WEBM');
});

test('muxedBy names OBS builds OBS', () => {
  assert.equal(muxedBy('OBS Studio (30.1.2)'), 'OBS');
  assert.equal(muxedBy('Lavf61.1.100'), 'Lavf61.1.100');
  assert.equal(muxedBy(null), null);
});

test('infoTiles', () => {
  const base = { height: 1080, fps: 59.94, codec: 'H.264 (AVC)', dur: 60, fileSize: 75e6, container: 'MPEG-4', ft: null, vfr: false };
  assert.deepEqual(infoTiles(base), [['1080p60', 'Resolution'], ['H.264', 'Video codec'], ['10.0', 'Mbps'], ['1:00', 'Length'], ['75.0 MB', 'Size'], ['MPEG-4', 'Container']]);
  // variable frame rate: the rate from the frame times
  const ft = Array.from({ length: 301 }, (_, i) => i / 50);
  assert.deepEqual(infoTiles({ ...base, ft, vfr: true })[0], ['1080p50', 'Resolution · variable fps']);
  // unknown details
  assert.deepEqual(infoTiles({ ...base, height: 0, codec: null, dur: null, container: '' }).map(t => t[0]), ['–', '–', '–', '–', '75.0 MB', '–']);
  assert.equal(infoTiles({ ...base, fps: 0 })[0][0], '1080p');
});

test('audioRow', () => {
  const t = { kind: 'Audio', codec: 'AAC', width: null, height: null, fps: null, sample_rate: 48000, channels: 2, name: null, default: null };
  assert.deepEqual(audioRow(t, 0), ['Track 1', 'AAC · 48 kHz · Stereo']);
  assert.deepEqual(audioRow({ ...t, name: 'Mic' }, 1), ['Mic', 'AAC · 48 kHz · Stereo']);
});

test('counterText stays inside the video', () => {
  assert.equal(counterText(0, 100), 'Frame 1 of 100');
  assert.equal(counterText(99, 100), 'Frame 100 of 100');
  assert.equal(counterText(150, 100), 'Frame 100 of 100');
  assert.equal(counterText(-2, 100), 'Frame 1 of 100');
  assert.equal(counterText(null, 100), 'Frame 1 of 100');
  assert.equal(counterText(1233, 5678), `Frame ${(1234).toLocaleString()} of ${(5678).toLocaleString()}`);
});
