import { test } from 'node:test';
import assert from 'node:assert/strict';
import { median, snap, frameAt, isVfr, ftTarget, srcRate, frameIndex, stepFrame, moved, backTries, forwardTries, holdWait, holdRate } from '../dist/js/lib/frames.js';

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

test('frameIndex: from frame times, else time over frame length, else unknown', () => {
  assert.equal(frameIndex(1.01, [0, 0.5, 1, 1.5], 0, null), 2);
  assert.equal(frameIndex(1, null, 1 / 30, null), 30);
  assert.equal(frameIndex(1, null, 0, 60), 60);
  assert.equal(frameIndex(1, null, 0, null), null);
});

test('stepFrame follows a step only while the time is still the step\'s', () => {
  assert.equal(stepFrame(41, 1.4, 1.4), 41);
  assert.equal(stepFrame(41, 1.4, 1.40005), 41);
  assert.equal(stepFrame(41, 1.4, 1.5), null);
  assert.equal(stepFrame(null, 1.4, 1.4), null);
  assert.equal(stepFrame(0, 0, 0), 0);  // frame 0 counts
});

test('moved needs a real change in the step\'s direction', () => {
  assert.equal(moved(1.034, 1, 1), true);
  assert.equal(moved(1.00005, 1, 1), false);
  assert.equal(moved(0.966, 1, -1), true);
  assert.equal(moved(1.034, 1, -1), false);
});

test('step tries: back reaches further each time, forward creeps by half frames', () => {
  const fd = 1 / 30;
  assert.deepEqual(backTries(fd), [0.0005, fd / 4, fd / 2, fd, fd * 2]);
  const f = forwardTries(1, fd);
  assert.equal(f.length, 10);
  assert.ok(Math.abs(f[0] - (1 + fd + 0.001)) < 1e-12);
  assert.ok(Math.abs(f[1] - f[0] - fd / 2) < 1e-12);
});

test('holding: an even back pace and about 12 frames a second forward', () => {
  assert.equal(holdWait([40, 50], 50), 33);
  assert.equal(holdWait([40, 200], 50), 150);  // as slow as the slowest recent step
  assert.equal(holdWait([300], 300), 0);
  assert.equal(holdRate(1 / 60), 0.2);
  assert.equal(holdRate(1 / 24), 0.5);
  assert.equal(holdRate(1 / 5), 1);
  assert.equal(holdRate(0), 0.4);
});
