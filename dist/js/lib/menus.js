// The right-click menus' placement and keyboard, and names for saved frames. Pure functions, tested in
// test/menus.test.js.
import { stamp, dirOf } from './format.js';

/**
 * Where a menu opened at (x, y) goes: 4 px inside the window; above the pointer when it would run off
 * the bottom.
 * @param {number} x @param {number} y @param {number} w @param {number} h the menu's size
 * @param {number} W @param {number} H the window's @returns {{ left: number, top: number }}
 */
export function menuSpot(x, y, w, h, W, H) {
  return { left: Math.max(4, Math.min(x, W - w - 4)), top: Math.max(4, y + h > H - 4 ? y - h : y) };
}

/** Arrow keys in a menu: the item d steps from i, wrapping around; from nothing (-1), down is the first.
    @param {number} i @param {number} d @param {number} n */
export const wrapIndex = (i, d, n) => (i + d + n) % n;

/** Pasting into a box: the max size box keeps only digits and decimal marks.
    @param {string} boxId @param {string} text */
export const pasteText = (boxId, text) => boxId === 'cmb' ? text.replace(/[^\d.,]/g, '') : text;

/** Where Save frame starts: next to the video, named after it and the frame's time (name_1-05.250.png).
    @param {string} filePath @param {string} fileName @param {number} t */
export function framePath(filePath, fileName, t) {
  const sep = filePath.includes('\\') ? '\\' : '/';
  return dirOf(filePath) + sep + `${fileName.replace(/\.[^.]+$/, '')}_${stamp(t)}.png`;
}
