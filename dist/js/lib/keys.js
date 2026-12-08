// The keyboard shortcuts as data: which action each key does. ui/keys.js runs them; buttons show their
// key in their tooltip (data-key in index.html), and test/keys.test.js checks those against this table.

/** @typedef {[string, (number | string)?]} Action an action's name and its argument */

/** @type {Record<string, Action>} */
export const KEYS = {
  ' ': ['toggle'], k: ['toggle'],
  j: ['seekBy', -10], l: ['seekBy', 10], ArrowLeft: ['seekBy', -5], ArrowRight: ['seekBy', 5],
  ArrowUp: ['volume', 0.05], ArrowDown: ['volume', -0.05],
  ',': ['step', -1], '.': ['step', 1],
  '<': ['rate', -1], '>': ['rate', 1],
  'Shift+n': ['go', 1], 'Shift+p': ['go', -1],
  f: ['fullscreen'], m: ['mute'],
  Home: ['seekFrac', 0], End: ['seekFrac', 1],
  i: ['info'], c: ['clip'], '[': ['clipSet', 's'], ']': ['clipSet', 'e'],
  Escape: ['escape'],
};

/**
 * The action for a key (KeyboardEvent.key): letters in either case; 0–9 jump to that tenth of the video.
 * With Shift, a letter does its Shift+ action if it has one (Shift+N), else its plain one; a Shift+ action
 * needs Shift, as on YouTube.
 * @param {string} key @param {boolean} [shift] @returns {Action | null}
 */
export function keyAction(key, shift = false) {
  const k = key.length === 1 ? key.toLowerCase() : key;
  if (/^[0-9]$/.test(k)) return ['seekFrac', +k / 10];
  if (shift && /^[a-z]$/.test(k) && KEYS['Shift+' + k]) return KEYS['Shift+' + k];
  return KEYS[k] || null;
}
