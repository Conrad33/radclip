import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { KEYS, keyAction } from '../dist/js/lib/keys.js';

test('keyAction: letters in either case, digits jump to tenths, unknown keys do nothing', () => {
  assert.deepEqual(keyAction('K'), ['toggle']);
  assert.deepEqual(keyAction('k'), ['toggle']);
  assert.deepEqual(keyAction(' '), ['toggle']);
  assert.deepEqual(keyAction('ArrowLeft'), ['seekBy', -5]);
  assert.deepEqual(keyAction('7'), ['seekFrac', 0.7]);
  assert.deepEqual(keyAction('0'), ['seekFrac', 0]);
  assert.equal(keyAction('q'), null);
  assert.equal(keyAction('n'), null);  // next and previous video need Shift, as on YouTube
  assert.deepEqual(keyAction('N', true), ['go', 1]);
  assert.deepEqual(keyAction('P', true), ['go', -1]);
  assert.deepEqual(keyAction('K', true), ['toggle']);  // other letters work with Shift too
  assert.equal(keyAction('F5'), null);
});

// What each button does, as an action in KEYS. A button's tooltip shows its key (data-key); that key
// must do what the button does.
const BUTTONS = {
  play: ['toggle'], prev: ['go', -1], next: ['go', 1], fb: ['step', -1], ff: ['step', 1],
  mute: ['mute'], clipb: ['clip'], inf: ['info'], fs: ['fullscreen'], sclose: ['escape'],
};
const html = fs.readFileSync(new URL('../dist/index.html', import.meta.url), 'utf8');
const tips = [...html.matchAll(/<button[^>]*\bid="([^"]+)"[^>]*\bdata-key="([^"]*)"/g)].map(m => [m[1], m[2]]);

test('every button with a shortcut in its tooltip is listed here', () => {
  for (const [id, key] of tips) if (key) assert.ok(id in BUTTONS, `#${id} shows ${key}; add it to BUTTONS`);
});

test("each button's tooltip key does what the button does", () => {
  for (const [id, key] of tips) {
    if (!key) continue;
    const shift = key.startsWith('Shift+'), k = key === 'Esc' ? 'Escape' : key.replace('Shift+', '');
    assert.deepEqual(keyAction(k, shift), BUTTONS[id], `#${id}'s tooltip says ${key}`);
  }
});

test('every action in the table is one ui/keys.js knows', () => {
  const known = new Set(['toggle', 'seekBy', 'volume', 'step', 'rate', 'go', 'fullscreen', 'mute', 'seekFrac', 'info', 'clip', 'clipSet', 'escape']);
  for (const [k, [name]] of Object.entries(KEYS)) assert.ok(known.has(name), `${k}: ${name}`);
  const ui = fs.readFileSync(new URL('../dist/js/ui/keys.js', import.meta.url), 'utf8');
  for (const name of known) if (name !== 'escape') assert.match(ui, new RegExp(`\\b${name}\\b[,:]`), `ACTIONS has ${name}`);
});
