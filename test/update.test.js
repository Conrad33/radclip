import { test } from 'node:test';
import assert from 'node:assert/strict';
import { checkDue, firstLine, CHECK_EVERY } from '../dist/js/lib/update.js';

test('checkDue: allowed, and over 20 hours since the last check', () => {
  const now = 1e12;
  assert.equal(checkDue(true, 0, now), true);
  assert.equal(checkDue(true, now - CHECK_EVERY - 1, now), true);
  assert.equal(checkDue(true, now - CHECK_EVERY + 1, now), false);
  assert.equal(checkDue(false, 0, now), false);
});

test('firstLine', () => {
  assert.equal(firstLine(new Error('Network down\nat foo'), 120), 'Error: Network down');
  assert.equal(firstLine('x'.repeat(200), 140).length, 140);
});
