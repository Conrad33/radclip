import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildParts, buildText, buildBadge } from '../dist/js/lib/build.js';

const pr = { version: '1.0.0', kind: 'pr', pr: 5, commit: '0b84efa1234567890abcdef', run: 42 };

test('a release shows its version, linked to the release', () => {
  const b = { version: '1.2.0', kind: 'release' };
  assert.deepEqual(buildParts(b), [{ text: '1.2.0', open: 'build-version' }]);
  assert.equal(buildText(b), '1.2.0');
  assert.equal(buildBadge(b), null);
});

test('a PR build shows the PR, commit and run, each linked', () => {
  assert.deepEqual(buildParts(pr), [
    { text: '1.0.0' },
    { text: 'PR #5', open: 'build-pr' },
    { text: '0b84efa', open: 'build-commit' },
    { text: 'build 42', open: 'build-run' },
  ]);
  assert.equal(buildText(pr), '1.0.0 · PR #5 · 0b84efa · build 42');
  assert.deepEqual(buildBadge(pr), { text: 'PR #5', open: 'build-pr' });
});

test('a PR build without a commit or run leaves them out', () => {
  assert.equal(buildText({ version: '1.0.0', kind: 'pr', pr: 7 }), '1.0.0 · PR #7');
});

test('a main build shows main, the commit and run', () => {
  const b = { version: '1.0.0', kind: 'main', commit: '0b84efa1234567890abcdef', run: 6 };
  assert.deepEqual(buildParts(b), [
    { text: '1.0.0' },
    { text: 'main' },
    { text: '0b84efa', open: 'build-commit' },
    { text: 'build 6', open: 'build-run' },
  ]);
  assert.equal(buildText(b), '1.0.0 · main · 0b84efa · build 6');
  assert.deepEqual(buildBadge(b), { text: 'main', open: 'build-commit' });
});

test('a development build links nowhere', () => {
  const b = { version: '1.0.0', kind: 'dev' };
  assert.equal(buildText(b), '1.0.0 · dev');
  assert.ok(buildParts(b).every(p => !p.open));
  assert.deepEqual(buildBadge(b), { text: 'dev' });
});
