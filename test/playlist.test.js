import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sortFiles, nextIndex, prevIndex, toFile, startIndex, validSort, sortLabel, visit, search, countText, searchHint, modeView } from '../dist/js/lib/playlist.js';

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

const vf = (name, path = 'C:/v/' + name) => ({ name, path, size: 1, lastModified: 0 });

test('toFile and startIndex', () => {
  assert.deepEqual(toFile({ name: 'a.mp4', path: 'C:/v/a.mp4', size: 5, mtime: 9 }), { name: 'a.mp4', path: 'C:/v/a.mp4', size: 5, lastModified: 9 });
  const files = [vf('a.mp4'), vf('b.mp4')];
  assert.equal(startIndex(files, 'C:/v/b.mp4'), 1);
  assert.equal(startIndex(files, 'C:/v/gone.mp4'), 0);
  assert.equal(startIndex(files, null), 0);
});

test('validSort and sortLabel', () => {
  assert.equal(validSort('new'), 'new');
  assert.equal(validSort('size'), 'name');
  assert.equal(validSort(undefined), 'name');
  assert.equal(sortLabel('old'), 'Oldest first');
  assert.equal(sortLabel('nope'), 'Name');
});

test('visit adds videos, and going to the one before counts as going back', () => {
  let h = visit([], 'a');
  h = visit(h, 'b'); h = visit(h, 'c');
  assert.deepEqual(h, ['a', 'b', 'c']);
  assert.deepEqual(visit(h, 'c'), ['a', 'b', 'c']);  // the same video again
  assert.deepEqual(visit(h, 'b'), ['a', 'b']);  // back
  assert.deepEqual(visit(h, 'a'), ['a', 'b', 'c', 'a']);  // further back is a new visit
  const long = Array.from({ length: 200 }, (_, i) => String(i));
  const l2 = visit(long, 'new');
  assert.equal(l2.length, 200);
  assert.equal(l2[0], '1');
  assert.equal(l2[199], 'new');
});

test('search matches names in any case and keeps list positions', () => {
  const files = [vf('Alpha.mp4'), vf('beta.mp4'), vf('ALPHABET.mkv')];
  assert.deepEqual(search(files, ' alpha ').map(([, i]) => i), [0, 2]);
  assert.deepEqual(search(files, '').map(([, i]) => i), [0, 1, 2]);
  assert.deepEqual(search(files, 'zzz'), []);
});

test('countText and searchHint', () => {
  assert.deepEqual(countText({ total: 0, idx: -1, q: '', shown: 0 }), { text: 'No folder open', place: false });
  assert.deepEqual(countText({ total: 12, idx: 3, q: 'ab', shown: 2 }), { text: '2 of 12', place: false });
  assert.deepEqual(countText({ total: 12, idx: 3, q: '', shown: 12 }), { text: '4 / 12', place: true });
  assert.deepEqual(countText({ total: 1, idx: -1, q: '', shown: 1 }), { text: '1 video', place: false });
  assert.deepEqual(countText({ total: 5, idx: -1, q: ' ', shown: 5 }), { text: '5 videos', place: false });
  assert.equal(searchHint(0), 'Search videos');
  assert.equal(searchHint(1), 'Search 1 video');
  assert.equal(searchHint(30), 'Search 30 videos');
});

test('modeView: autoplay on loops the folder and offers shuffle; off loops the one video', () => {
  const off = { auto: false, loopAll: false, loopOne: false, shuf: false };
  assert.deepEqual(modeView(off), { videoLoops: false, loopOn: false, loopBadge: null, loopTip: 'Loop this video', shufShown: false, shufTip: 'Shuffle', autoTip: 'Autoplay is off' });
  const one = modeView({ ...off, loopOne: true });
  assert.equal(one.videoLoops, true); assert.equal(one.loopBadge, 'one'); assert.equal(one.loopTip, 'Stop looping');
  const all = modeView({ auto: true, loopAll: true, loopOne: true, shuf: true });
  assert.equal(all.videoLoops, false);  // the folder loops, not the video
  assert.equal(all.loopBadge, 'all'); assert.equal(all.shufShown, true); assert.equal(all.shufTip, 'Stop shuffling'); assert.equal(all.autoTip, 'Autoplay is on');
  assert.equal(modeView({ ...off, auto: true }).loopTip, 'Loop all videos');
});
