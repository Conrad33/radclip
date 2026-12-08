import { test } from 'node:test';
import assert from 'node:assert/strict';
import { setEdge, dragEdge, grabEdge, labelSpots } from '../dist/js/lib/range.js';

test('setEdge sets one end and leaves the other when the range stays open', () => {
  assert.deepEqual(setEdge({ s: 2, e: 20 }, 's', 5, 60), { s: 5, e: 20 });
  assert.deepEqual(setEdge({ s: 2, e: 20 }, 'e', 15, 60), { s: 2, e: 15 });
});

test('setEdge pushes the other end 10 s away when the range would close', () => {
  assert.deepEqual(setEdge({ s: 2, e: 20 }, 's', 25, 60), { s: 25, e: 35 });
  assert.deepEqual(setEdge({ s: 2, e: 20 }, 's', 20, 60), { s: 20, e: 30 });  // equal counts as closed
  assert.deepEqual(setEdge({ s: 30, e: 40 }, 'e', 25, 60), { s: 15, e: 25 });
});

test('setEdge keeps the pushed end inside the video', () => {
  assert.deepEqual(setEdge({ s: 0, e: 5 }, 's', 55, 60), { s: 55, e: 60 });
  assert.deepEqual(setEdge({ s: 30, e: 40 }, 'e', 4, 60), { s: 0, e: 4 });
});

test('dragEdge keeps ends inside the video and a frame apart', () => {
  const g = 1 / 30;
  assert.deepEqual(dragEdge({ s: 5, e: 10 }, 's', 7, 60, g), { s: 7, e: 10 });
  assert.deepEqual(dragEdge({ s: 5, e: 10 }, 's', -3, 60, g), { s: 0, e: 10 });
  assert.deepEqual(dragEdge({ s: 5, e: 10 }, 'e', 99, 60, g), { s: 5, e: 60 });
  assert.deepEqual(dragEdge({ s: 5, e: 10 }, 's', 12, 60, g), { s: 10 - g, e: 10 });
  assert.deepEqual(dragEdge({ s: 5, e: 10 }, 'e', 2, 60, g), { s: 5, e: 5 + g });
});

test('grabEdge picks the nearer end within 10 px', () => {
  assert.equal(grabEdge(102, 100, 300), 's');
  assert.equal(grabEdge(295, 100, 300), 'e');
  assert.equal(grabEdge(200, 100, 300), null);
  assert.equal(grabEdge(111, 100, 300), null);
  assert.equal(grabEdge(110, 100, 300), 's');
  assert.equal(grabEdge(115, 100, 300, 20), 's');
});

test('grabEdge with both ends at one spot: left of it takes the start, right of it the end', () => {
  assert.equal(grabEdge(95, 100, 100), 's');
  assert.equal(grabEdge(105, 100, 100), 'e');
  assert.equal(grabEdge(100, 100, 100), 'e');
});

test('labelSpots puts labels over their ends', () => {
  assert.deepEqual(labelSpots(200, 600, 1000), [200, 600]);
});

test('labelSpots keeps labels half a label inside the bar', () => {
  assert.deepEqual(labelSpots(0, 1000, 1000), [34, 966]);
});

test('labelSpots moves close labels apart around their midpoint', () => {
  assert.deepEqual(labelSpots(480, 520, 1000), [463, 537]);
  // near an edge the pair slides inward as one
  assert.deepEqual(labelSpots(0, 10, 1000), [34, 108]);
  assert.deepEqual(labelSpots(995, 1000, 1000), [892, 966]);
});
