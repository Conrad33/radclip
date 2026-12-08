// The Audio setting: which of a video's tracks play, and how the settings menu names the choice. Pure
// functions, tested in test/audio.test.js.

/**
 * The tracks to play, by position. A choice made for one video carries over to the next only when it has
 * the same number of tracks; otherwise, and with no choice made, the default.
 * @param {number[] | null} sel the choice @param {number} selN how many tracks the video it was made for had
 * @param {number} n how many this one has @param {number[]} def
 * @returns {number[]}
 */
export function playTracks(sel, selN, n, def) {
  return sel && sel.length && selN === n && sel.every(i => i < n) ? sel : def;
}

/** Ticking or unticking track i. The last ticked track stays ticked: silence is the mute button's job.
    @param {number[]} sel @param {number} i @returns {number[]} */
export function pickTrack(sel, i) {
  if (!sel.includes(i)) return [...sel, i].sort((a, b) => a - b);
  return sel.length > 1 ? sel.filter(x => x !== i) : sel;
}

/** A track's name in the menu: "Track 2", or "Track 2 · mic" when it has a name.
    @param {number} i @param {string} [name] */
export const trackLabel = (i, name) => `Track ${i + 1}` + (name ? ` · ${name}` : '');

/**
 * What the menu's Audio row says: the track's name (or number) for one, "All" for all of them, else the
 * numbers. Empty when there's nothing to choose.
 * @param {number[]} sel @param {number} n @param {string[]} names each track's name, '' for none
 */
export function audioLabel(sel, n, names) {
  if (n < 2) return '';
  if (sel.length === 1) { const nm = names[sel[0]]; return nm ? nm[0].toUpperCase() + nm.slice(1) : `Track ${sel[0] + 1}` }
  if (sel.length === n) return 'All';
  return 'Tracks ' + sel.map(i => i + 1).join(', ');
}
