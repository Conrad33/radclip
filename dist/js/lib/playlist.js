// The Up next list's order and what plays next. Pure functions, tested in test/playlist.test.js.
// A file is a VideoFile: { name, path, size, lastModified } (types/backend.d.ts).

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Sorts files in place: 'name' (natural order, so 2 before 10), 'new' or 'old' (by date).
    @param {VideoFile[]} files @param {string} sort */
export function sortFiles(files, sort) {
  if (sort === 'new') files.sort((a, b) => b.lastModified - a.lastModified);
  else if (sort === 'old') files.sort((a, b) => a.lastModified - b.lastModified);
  else files.sort((a, b) => collator.compare(a.name, b.name));
  return files;
}

/**
 * The index to play after `idx`, or -1 for none, and the set of paths already played this shuffle round.
 * Shuffle picks at random among files not yet played; when all have been, a new round starts if
 * looping or skipping by hand (`manual`), else playback stops.
 * @param {VideoFile[]} files @param {number} idx
 * @param {{ shuffle: boolean, auto: boolean, loopAll: boolean, manual: boolean, seen: Set<string>, random?: () => number }} o
 * @returns {[number, Set<string>]}
 */
export function nextIndex(files, idx, { shuffle, auto, loopAll, manual, seen, random = Math.random }) {
  if (idx < 0 || !files.length) return [-1, seen];
  if (shuffle) {
    const others = () => files.map((_, i) => i).filter(i => i !== idx);
    let pool = others().filter(i => !seen.has(files[i].path));
    if (!pool.length) {
      if (!manual && !loopAll) return [-1, seen];
      seen = new Set([files[idx].path]);
      pool = others();
      if (!pool.length) return [loopAll ? idx : -1, seen];
    }
    return [pool[Math.floor(random() * pool.length)], seen];
  }
  if (idx < files.length - 1) return [idx + 1, seen];
  return [auto && loopAll ? 0 : -1, seen];
}

/** The index to go back to, or -1: the previously played file when shuffling, else the one above.
    @param {VideoFile[]} files @param {number} idx @param {{ shuffle: boolean, hist: string[] }} o */
export function prevIndex(files, idx, { shuffle, hist }) {
  if (shuffle && hist.length > 1) {
    const p = hist[hist.length - 2], j = files.findIndex(f => f.path === p);
    if (j >= 0) return j;
  }
  return idx > 0 ? idx - 1 : -1;
}

/* ---------- opening ---------- */

/** A list item from the backend's file entry. @param {VideoItem} f @returns {VideoFile} */
export const toFile = f => ({ name: f.name, path: f.path, size: f.size, lastModified: f.mtime });

/** Where a folder starts: the opened file if it's in the list, else the first video.
    @param {VideoFile[]} files @param {string | null} start */
export function startIndex(files, start) {
  const i = start ? files.findIndex(f => f.path === start) : 0;
  return i < 0 ? 0 : i;
}

/** The sorts, as the menu shows them. */
export const SORTS = /** @type {const} */ ([['name', 'Name'], ['new', 'Newest first'], ['old', 'Oldest first']]);
/** A saved sort if it's one of them, else by name. @param {unknown} s @returns {'name' | 'new' | 'old'} */
export const validSort = s => s === 'new' || s === 'old' ? s : 'name';
/** The sort's menu label. @param {string} s */
export const sortLabel = s => (SORTS.find(x => x[0] === s) || SORTS[0])[1];

/** Previous goes back through the videos played; each visit is added here. Going to the one before the
    current one counts as going back (it's taken off); at most 200 are kept.
    @param {string[]} hist @param {string} path @returns {string[]} */
export function visit(hist, path) {
  if (hist.length > 1 && hist[hist.length - 2] === path) return hist.slice(0, -1);
  const h = hist[hist.length - 1] === path ? hist : [...hist, path];
  return h.length > 200 ? h.slice(h.length - 200) : h;
}

/* ---------- the list ---------- */

/** The videos whose names contain the search (any case), with their places in the full list.
    @param {VideoFile[]} files @param {string} q @returns {[VideoFile, number][]} */
export function search(files, q) {
  q = q.trim().toLowerCase();
  return files.map((f, i) => /** @type {[VideoFile, number]} */ ([f, i])).filter(([f]) => !q || f.name.toLowerCase().includes(q));
}

/** "video" or "videos". @param {number} n */
const videos = n => `${n} video${n === 1 ? '' : 's'}`;

/**
 * The line under the list's title: a search's matches, the open video's place (shown after the folder),
 * or how many videos there are.
 * @param {{ total: number, idx: number, q: string, shown: number }} o
 * @returns {{ text: string, place: boolean }} place: text is "n / total", shown after the folder path
 */
export function countText({ total, idx, q, shown }) {
  if (!total) return { text: 'No folder open', place: false };
  if (q.trim()) return { text: `${shown} of ${total}`, place: false };
  if (idx >= 0) return { text: `${idx + 1} / ${total}`, place: true };
  return { text: videos(total), place: false };
}

/** The search box's hint. @param {number} total */
export const searchHint = total => total ? `Search ${videos(total)}` : 'Search videos';

/* ---------- autoplay, loop, shuffle ---------- */

/**
 * What the mode buttons show. With autoplay on, loop repeats the folder and shuffle is offered; with it
 * off, loop repeats the one video (the video element loops it itself).
 * @param {{ auto: boolean, loopAll: boolean, loopOne: boolean, shuf: boolean }} m
 */
export function modeView({ auto, loopAll, loopOne, shuf }) {
  const loopOn = auto ? loopAll : loopOne;
  return {
    videoLoops: !auto && loopOne,
    loopOn, loopBadge: !auto && loopOne ? 'one' : auto && loopAll ? 'all' : null,
    loopTip: loopOn ? 'Stop looping' : auto ? 'Loop all videos' : 'Loop this video',
    shufShown: auto, shufTip: shuf ? 'Stop shuffling' : 'Shuffle',
    autoTip: auto ? 'Autoplay is on' : 'Autoplay is off',
  };
}
