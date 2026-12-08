// When to check for updates, and error text short enough to show. Pure functions, tested in
// test/update.test.js.

/** How often to check for a new release, at most. */
export const CHECK_EVERY = 20 * 3600e3;

/** Whether an automatic check is due: allowed, and the last one was over 20 hours ago (or never).
    @param {boolean} allowed @param {number} lastChecked ms since 1970, 0 for never @param {number} now */
export const checkDue = (allowed, lastChecked, now) => allowed && now - lastChecked > CHECK_EVERY;

/** An error's first line, cut to n characters. @param {unknown} e @param {number} n */
export const firstLine = (e, n) => String(e).split('\n')[0].slice(0, n);
