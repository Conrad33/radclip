import { test } from 'node:test';
import assert from 'node:assert/strict';
import { menuSpot, wrapIndex, pasteText, framePath } from '../dist/js/lib/menus.js';

test('menuSpot keeps menus in the window, flipping up near the bottom', () => {
  assert.deepEqual(menuSpot(100, 100, 200, 150, 1280, 720), { left: 100, top: 100 });
  assert.deepEqual(menuSpot(1200, 100, 200, 150, 1280, 720), { left: 1076, top: 100 });
  assert.deepEqual(menuSpot(100, 650, 200, 150, 1280, 720), { left: 100, top: 500 });
  assert.deepEqual(menuSpot(-5, 50, 200, 700, 1280, 720), { left: 4, top: 4 });
});

test('wrapIndex wraps both ways, and down from nothing is the first item', () => {
  assert.equal(wrapIndex(0, 1, 3), 1);
  assert.equal(wrapIndex(2, 1, 3), 0);
  assert.equal(wrapIndex(0, -1, 3), 2);
  assert.equal(wrapIndex(-1, 1, 3), 0);
});

test('pasteText keeps a number for the size box only', () => {
  assert.equal(pasteText('cmb', '25 MB'), '25');
  assert.equal(pasteText('cmb', '7,5'), '7,5');
  assert.equal(pasteText('q', '25 MB'), '25 MB');
});

test('framePath names the frame after the video and time', () => {
  assert.equal(framePath('C:\\v\\Run 1.mp4', 'Run 1.mp4', 65.25), 'C:\\v\\Run 1_1-05.250.png');
  assert.equal(framePath('/v/a.mkv', 'a.mkv', 3723), '/v/a_1-02-03.000.png');
});
