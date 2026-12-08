// Up next thumbnails: the cache key, which video is next, and how many are made at once. Pure
// functions, tested in test/thumbs.test.js.

/** A thumbnail's cache key: the file's path, date and size, so a changed file gets a new one.
    @param {VideoFile} f */
export const thumbKey = f => f.path + '|' + f.lastModified + '|' + f.size;

/** Thumbnails made at once with Up next open: half the CPU's threads, 2 to 6. @param {number} cores */
export const thumbWorkers = cores => Math.min(6, Math.max(2, Math.floor((cores || 4) / 2)));

/** Which queued thumbnail goes next: the latest-queued one that's on screen, else the latest queued.
    @param {string[]} queue @param {Set<string>} visible @returns {number} its place in the queue */
export function nextQueued(queue, visible) {
  for (let i = queue.length - 1; i >= 0; i--) if (visible.has(queue[i])) return i;
  return queue.length - 1;
}

/** With Up next closed, thumbnails are made nearest the open video first: the order of list positions
    from c outwards (after, then before). @param {number} c @param {number} n */
export function nearestFirst(c, n) {
  c = Math.max(0, c);
  /** @type {number[]} */ const out = [];
  for (let d = 0; d < n; d++) for (const i of d ? [c + d, c - d] : [c]) if (i >= 0 && i < n) out.push(i);
  return out;
}
