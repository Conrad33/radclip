import { test } from 'node:test';
import assert from 'node:assert/strict';
import { playTracks, pickTrack, trackLabel, audioLabel } from '../dist/js/lib/audio.js';

test('playTracks keeps a choice for videos with the same number of tracks', () => {
  assert.deepEqual(playTracks(null, 0, 2, [0]), [0]);
  assert.deepEqual(playTracks([0, 1], 2, 2, [0]), [0, 1]);
  assert.deepEqual(playTracks([0, 1], 2, 3, [0]), [0]);
  assert.deepEqual(playTracks([], 2, 2, [0]), [0]);
});

test('pickTrack ticks and unticks, but never the last one', () => {
  assert.deepEqual(pickTrack([0], 1), [0, 1]);
  assert.deepEqual(pickTrack([2], 0), [0, 2]);
  assert.deepEqual(pickTrack([0, 1], 0), [1]);
  assert.deepEqual(pickTrack([1], 1), [1]);
});

test('trackLabel adds the name when there is one', () => {
  assert.equal(trackLabel(0), 'Track 1');
  assert.equal(trackLabel(1, 'mic'), 'Track 2 · mic');
});

test('audioLabel: the name or number for one, All for all, the numbers for some', () => {
  assert.equal(audioLabel([0], 1, ['']), '');
  assert.equal(audioLabel([1], 2, ['', '']), 'Track 2');
  assert.equal(audioLabel([1], 2, ['game', 'mic']), 'Mic');
  assert.equal(audioLabel([0, 1], 2, ['game', 'mic']), 'All');
  assert.equal(audioLabel([0, 2], 3, ['', '', '']), 'Tracks 1, 3');
});
