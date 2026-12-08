import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fmt, fmt3, durStr, stamp, esc, size, mbStr, fpsStr, chans, dirOf, verNewer } from '../dist/js/lib/format.js';

test('fmt shows player time, hours only when needed', () => {
  assert.equal(fmt(0), '0:00');
  assert.equal(fmt(65.9), '1:05');
  assert.equal(fmt(3723), '1:02:03');
  assert.equal(fmt(-5), '0:00');
  assert.equal(fmt(NaN), '0:00');
  assert.equal(fmt(Infinity), '0:00');
});

test('fmt3 shows tenths, rounded down', () => {
  assert.equal(fmt3(0), '0:00.0');
  assert.equal(fmt3(5.29), '0:05.2');
  assert.equal(fmt3(65.25), '1:05.2');
  // a whole tenth stays itself despite floating point (65.3 - 60 is 5.29999…)
  assert.equal(fmt3(65.3), '1:05.3');
  assert.equal(fmt3(7.2), '0:07.2');
  assert.equal(fmt3(undefined), '0:00.0');
});

test('durStr rounds to the second', () => {
  assert.equal(durStr(7.4), '0:07');
  assert.equal(durStr(59.6), '1:00');
  assert.equal(durStr(3723), '1:02:03');
});

test('stamp has no colons, so it can go in a Windows file name', () => {
  assert.equal(stamp(41.3), '0-41.300');
  assert.equal(stamp(3723.3), '1-02-03.300');
  assert.equal(stamp(-1), '0-00.000');
});

test('esc escapes everything that matters in HTML and attributes', () => {
  assert.equal(esc(`<a href="x">it's & me</a>`), '&lt;a href=&quot;x&quot;&gt;it&#39;s &amp; me&lt;/a&gt;');
  assert.equal(esc(5), '5');
});

test('size picks MB or GB and a sensible precision', () => {
  assert.equal(size(12_345_678), '12.3 MB');
  assert.equal(size(456_000_000), '456 MB');
  assert.equal(size(1_234_000_000), '1.23 GB');
  assert.equal(mbStr(456_000_000), '456.0 MB');
});

test('fpsStr: whole, NTSC, halves, else rounded', () => {
  assert.equal(fpsStr(60), '60');
  assert.equal(fpsStr(59.94), '59.94');
  assert.equal(fpsStr(29.97), '29.97');
  assert.equal(fpsStr(23.976), '23.98');
  assert.equal(fpsStr(12.5), '12.5');
  assert.equal(fpsStr(35.218), '35');
});

test('chans names the common layouts', () => {
  assert.deepEqual([1, 2, 6, 8, 3].map(chans), ['Mono', 'Stereo', '5.1', '7.1', '3 channels']);
  assert.equal(chans(0), null);
});

test('dirOf handles both slash kinds', () => {
  assert.equal(dirOf('C:\\Videos\\a.mp4'), 'C:\\Videos');
  assert.equal(dirOf('C:/Videos/a.mp4'), 'C:/Videos');
  assert.equal(dirOf('a.mp4'), 'a.mp4');
});

test('verNewer compares numerically', () => {
  assert.equal(verNewer('v1.10.0', '1.9.9'), true);
  assert.equal(verNewer('1.0.1', '1.0'), true);
  assert.equal(verNewer('1.0', '1.0.0'), false);
  assert.equal(verNewer('1.2.0', 'v1.10'), false);
});
