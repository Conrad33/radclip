import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sortFiles, nextIndex, prevIndex } from '../dist/js/lib/playlist.js';

const file = (name, lastModified) => ({ name, path: 'C:/v/' + name, size: 1, lastModified });
const names = fs => fs.map(f => f.name);

test('sortFiles: natural name order, newest, oldest', () => {
  const fs = [file('clip 10.mp4', 2), file('Clip 2.mp4', 3), file('a.mp4', 1)];
  assert.deepEqual(names(sortFiles(fs, 'name')), ['a.mp4', 'Clip 2.mp4', 'clip 10.mp4']);
  assert.deepEqual(names(sortFiles(fs, 'new')), ['Clip 2.mp4', 'clip 10.mp4', 'a.mp4']);
  assert.deepEqual(names(sortFiles(fs, 'old')), ['a.mp4', 'clip 10.mp4', 'Clip 2.mp4']);
});

const three = [file('a', 1), file('b', 2), file('c', 3)];
const opts = o => ({ shuffle: false, auto: true, loopAll: false, manual: false, seen: new Set(), ...o });

test('nextIndex in order: next, then stop or loop at the end', () => {
  assert.equal(nextIndex(three, 0, opts())[0], 1);
  assert.equal(nextIndex(three, 2, opts())[0], -1);
  assert.equal(nextIndex(three, 2, opts({ loopAll: true }))[0], 0);
  // looping only applies with autoplay on
  assert.equal(nextIndex(three, 2, opts({ loopAll: true, auto: false }))[0], -1);
  assert.equal(nextIndex([], 0, opts())[0], -1);
  assert.equal(nextIndex(three, -1, opts())[0], -1);
});

test('nextIndex shuffled picks among files not yet played', () => {
  const seen = new Set(['C:/v/a', 'C:/v/b']);
  assert.equal(nextIndex(three, 0, opts({ shuffle: true, seen, random: () => 0 }))[0], 2);
  const [i] = nextIndex(three, 0, opts({ shuffle: true, random: () => 0.99 }));
  assert.equal(i, 2);
});

test('nextIndex shuffled: a finished round stops, or starts over when looping or skipping', () => {
  const all = () => new Set(three.map(f => f.path));
  assert.equal(nextIndex(three, 0, opts({ shuffle: true, seen: all() }))[0], -1);
  const [i, seen] = nextIndex(three, 0, opts({ shuffle: true, seen: all(), manual: true, random: () => 0 }));
  assert.equal(i, 1);
  assert.deepEqual([...seen], ['C:/v/a']);
  // a single file loops onto itself
  assert.equal(nextIndex([three[0]], 0, opts({ shuffle: true, seen: new Set(['C:/v/a']), loopAll: true }))[0], 0);
});

test('prevIndex: the one above, or the last played when shuffling', () => {
  assert.equal(prevIndex(three, 2, { shuffle: false, hist: [] }), 1);
  assert.equal(prevIndex(three, 0, { shuffle: false, hist: [] }), -1);
  assert.equal(prevIndex(three, 1, { shuffle: true, hist: ['C:/v/c', 'C:/v/b'] }), 2);
  // the last played file is gone from the list: fall back to the one above
  assert.equal(prevIndex(three, 1, { shuffle: true, hist: ['C:/v/gone', 'C:/v/b'] }), 0);
});
