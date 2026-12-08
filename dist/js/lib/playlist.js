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
