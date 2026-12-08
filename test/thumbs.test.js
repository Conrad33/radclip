import { test } from 'node:test';
import assert from 'node:assert/strict';
import { thumbKey, thumbWorkers, nextQueued, nearestFirst } from '../dist/js/lib/thumbs.js';

test('thumbKey changes when the file does', () => {
  const f = { name: 'a.mp4', path: 'C:/v/a.mp4', size: 10, lastModified: 5 };
  assert.equal(thumbKey(f), 'C:/v/a.mp4|5|10');
  assert.notEqual(thumbKey({ ...f, lastModified: 6 }), thumbKey(f));
});

test('thumbWorkers: half the threads, 2 to 6', () => {
  assert.equal(thumbWorkers(16), 6);
  assert.equal(thumbWorkers(8), 4);
  assert.equal(thumbWorkers(2), 2);
  assert.equal(thumbWorkers(0), 2);
});

test('nextQueued: the latest queued row on screen, else the latest queued', () => {
  assert.equal(nextQueued(['a', 'b', 'c'], new Set(['a', 'b'])), 1);
  assert.equal(nextQueued(['a', 'b', 'c'], new Set()), 2);
  assert.equal(nextQueued([], new Set()), -1);
});

test('nearestFirst goes outwards from the open video, after then before', () => {
  assert.deepEqual(nearestFirst(2, 5), [2, 3, 1, 4, 0]);
  assert.deepEqual(nearestFirst(0, 3), [0, 1, 2]);
  assert.deepEqual(nearestFirst(-1, 3), [0, 1, 2]);  // nothing open: from the top
  assert.deepEqual(nearestFirst(4, 5), [4, 3, 2, 1, 0]);
});
