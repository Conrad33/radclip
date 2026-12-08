import { test } from 'node:test';
import assert from 'node:assert/strict';
import { RATES, rateLabel, stepRate, seekText, seekLimit, restartsClip, shownTime, nextDisabled, mayIdle, fracAt, centreIn, spriteAt, fitBox } from '../dist/js/lib/player.js';

test('speeds step through the list and stop at its ends', () => {
  assert.equal(stepRate(1, 1), 1.25);
  assert.equal(stepRate(1, -1), 0.75);
  assert.equal(stepRate(2, 1), 2);
  assert.equal(stepRate(0.25, -1), 0.25);
  assert.equal(stepRate(1.1, 1), 1.25);  // a speed not in the list steps from Normal
  assert.equal(rateLabel(1), 'Normal');
  assert.equal(rateLabel(1.5), '1.5×');
  assert.ok(RATES.includes(1));
});

test('seekText uses a real minus sign', () => {
  assert.equal(seekText(5), '+5 s');
  assert.equal(seekText(-10), '−10 s');
});

test('seekLimit keeps seeks in the video, and in the clip while one is open', () => {
  const none = { on: false, s: 0, e: 0, drag: null };
  assert.equal(seekLimit(-3, 60, none), 0);
  assert.equal(seekLimit(70, 60, none), 60);
  const clip = { on: true, s: 10, e: 20, drag: null };
  assert.equal(seekLimit(5, 60, clip), 10);
  assert.equal(seekLimit(25, 60, clip), 20);
  assert.equal(seekLimit(15, 60, clip), 15);
  // dragging an end has to reach past the range
  assert.equal(seekLimit(25, 60, { ...clip, drag: 'e' }), 25);
});

test('restartsClip: play at the clip end starts it over', () => {
  const clip = { on: true, s: 10, e: 20 };
  assert.equal(restartsClip(clip, 20, 1 / 30), true);
  assert.equal(restartsClip(clip, 19.98, 1 / 30), true);  // within a frame of the end
  assert.equal(restartsClip(clip, 19.9, 1 / 30), false);
  assert.equal(restartsClip({ ...clip, on: false }, 20, 1 / 30), false);
});

test('shownTime: drag, then seek target, then the frame on screen when paused, then the clock', () => {
  const o = { scrubT: null, seeking: false, pos: null, paused: false, cur: null, time: 5 };
  assert.equal(shownTime(o), 5);
  assert.equal(shownTime({ ...o, scrubT: 9 }), 9);
  assert.equal(shownTime({ ...o, seeking: true, pos: 7 }), 7);
  assert.equal(shownTime({ ...o, paused: true, cur: 4.98 }), 4.98);
  assert.equal(shownTime({ ...o, paused: true, cur: 4.98, seeking: true }), 5);  // seeking with no target
  assert.equal(shownTime({ ...o, cur: 4.98 }), 5);  // playing: the clock
});

test('nextDisabled', () => {
  const o = { idx: 0, count: 3, shuffle: false, auto: true, loopAll: false };
  assert.equal(nextDisabled(o), false);
  assert.equal(nextDisabled({ ...o, idx: -1 }), true);
  assert.equal(nextDisabled({ ...o, idx: 2 }), true);
  assert.equal(nextDisabled({ ...o, idx: 2, loopAll: true }), false);
  assert.equal(nextDisabled({ ...o, idx: 2, loopAll: true, auto: false }), true);
  assert.equal(nextDisabled({ ...o, idx: 2, shuffle: true }), false);
  assert.equal(nextDisabled({ ...o, count: 1, shuffle: true }), true);
  assert.equal(nextDisabled({ ...o, count: 1, shuffle: true, loopAll: true }), false);
});

test('mayIdle only while playing with nothing open', () => {
  const o = { paused: false, scrub: false, menuOpen: false, clipOpen: false, infoOpen: false };
  assert.equal(mayIdle(o), true);
  for (const k of ['paused', 'scrub', 'menuOpen', 'clipOpen', 'infoOpen']) assert.equal(mayIdle({ ...o, [k]: true }), false, k);
});

test('fracAt and centreIn keep things on the bar', () => {
  assert.equal(fracAt(150, 100, 200), 0.25);
  assert.equal(fracAt(50, 100, 200), 0);
  assert.equal(fracAt(400, 100, 200), 1);
  assert.equal(centreIn(10, 32, 500), 32);
  assert.equal(centreIn(490, 32, 500), 468);
  assert.equal(centreIn(200, 32, 500), 200);
});

test('spriteAt picks the cell for a time', () => {
  const sheet = { count: 20, interval: 3, cols: 5, w: 160, h: 90 };
  assert.equal(spriteAt(sheet, 0, 60), '0px 0px');
  assert.equal(spriteAt(sheet, 0.5, 60), '0px -180px');  // 30 s: cell 10, row 2, column 0
  assert.equal(spriteAt(sheet, 0.6, 60), '-320px -180px');  // 36 s: cell 12, row 2, column 2
  assert.equal(spriteAt(sheet, 1, 60), '-640px -270px');  // the end: the last cell, not one past it
});

test('fitBox fits like contain', () => {
  // 16:9 in a wider box: full height, centred
  assert.deepEqual(fitBox(1920, 1080, { left: 0, top: 0, width: 2000, height: 1080 }, 1), { left: 40, top: 0, width: 1920, height: 1080 });
  // in a taller box: full width, centred
  assert.deepEqual(fitBox(1920, 1080, { left: 0, top: 0, width: 1920, height: 1200 }, 1), { left: 0, top: 60, width: 1920, height: 1080 });
});

test('fitBox lands on whole device pixels at 125% scale', () => {
  const dpr = 1.25, b = fitBox(1920, 1080, { left: 0.4, top: 32.8, width: 1001, height: 563 }, dpr);
  for (const [k, x] of Object.entries({ left: b.left + 0.4, top: b.top + 32.8, width: b.width, height: b.height })) {
    const px = x * dpr;
    assert.ok(Math.abs(px - Math.round(px)) < 1e-9, `${k} is ${px} device pixels`);
  }
  assert.ok(Math.abs(b.width / b.height - 16 / 9) < 0.01);
});
