import { test } from 'node:test';
import assert from 'node:assert/strict';
import { median, snap, frameAt, isVfr, ftTarget, srcRate } from '../dist/js/lib/frames.js';

/** Frame start times: n frames at a fixed rate, optionally rounded to the millisecond. */
const even = (n, fps, round = false) => Array.from({ length: n }, (_, i) => round ? Math.round(i / fps * 1000) / 1000 : i / fps);

/** A 60 fps recording that drops every `every`-th frame (a gap of two frames). */
const dropping = (n, every) => {
  const ft = [];
  let t = 0;
  for (let i = 0; i < n; i++) { ft.push(Math.round(t * 1000) / 1000); t += (i % every === every - 1 ? 2 : 1) / 60 }
  return ft;
};

test('median of an odd and even count', () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 3, 2]), 3);
});

test('snap rounds a measured frame length to a standard rate', () => {
  assert.equal(snap(1 / 59.7), 1 / 59.94);
  assert.equal(snap(1 / 30.2), 1 / 30);
  // nothing within 1.5%: kept as measured
  assert.equal(snap(1 / 40), 1 / 40);
});

test('frameAt finds the nearest frame start', () => {
  const ft = even(10, 10); // 0, 0.1 … 0.9
  assert.equal(frameAt(ft, 0), 0);
  assert.equal(frameAt(ft, 0.31), 3);
  // just before a frame start (timestamp rounding) still counts as that frame
  assert.equal(frameAt(ft, 0.399), 4);
  assert.equal(frameAt(ft, 5), 9);
  assert.equal(frameAt(ft, -1), 0);
});

test('isVfr tells even frames from dropped ones', () => {
  assert.equal(isVfr(even(100, 30, true)), false);
  assert.equal(isVfr(dropping(100, 10)), true);
  assert.equal(isVfr(even(5, 30)), false);
  assert.equal(isVfr(null), false);
});

test('ftTarget steps to the neighbouring frame, keeping the offset', () => {
  const ft = even(10, 10);
  assert.ok(Math.abs(ftTarget(ft, 0.32, 1, 0.1) - 0.421) < 1e-9);
  assert.ok(Math.abs(ftTarget(ft, 0.32, -1, 0.1) - 0.221) < 1e-9);
  assert.equal(ftTarget(ft, 0, -1, 0.1), null);
  assert.equal(ftTarget(ft, 0.9, 1, 0.1), null);
});

test('srcRate finds the real rate of a recording that drops frames', () => {
  // averages to about 54.5 fps, but it's a 60 fps recording
  assert.equal(srcRate(dropping(400, 10), 54.5), 60);
  // evenly spaced: the reported rate stands
  assert.equal(srcRate(even(400, 30, true), 29.97), 29.97);
  // too few frames to judge
  assert.equal(srcRate(dropping(30, 10), 54.5), 54.5);
  assert.equal(srcRate(null, 60), 60);
});
