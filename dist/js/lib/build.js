// The build's label: version, and for test builds where they came from. Each part may name a page
// to open (an open_external target), tested in test/build.test.js.

/** @typedef {{version:string, kind:'release'|'pr'|'main'|'dev', pr?:number|null, commit?:string|null, run?:number|null}} Build */

/**
 * @param {Build} b
 * @returns {{text:string, open?:string}[]}
 */
export function buildParts(b) {
  if (b.kind === 'release') return [{ text: b.version, open: 'build-version' }];
  if (b.kind !== 'pr' && b.kind !== 'main') return [{ text: b.version }, { text: 'dev' }];
  const parts = [{ text: b.version }, b.kind === 'pr' ? { text: `PR #${b.pr}`, open: 'build-pr' } : { text: 'main' }];
  if (b.commit) parts.push({ text: b.commit.slice(0, 7), open: 'build-commit' });
  if (b.run) parts.push({ text: `build ${b.run}`, open: 'build-run' });
  return parts;
}

/** The label as plain text, for copying. @param {Build} b */
export const buildText = b => buildParts(b).map(p => p.text).join(' · ');

/** The title bar's reminder that this isn't a release: "PR #5", "main" or "dev", else null.
    @param {Build} b @returns {{text:string, open?:string} | null} */
export const buildBadge = b =>
  b.kind === 'pr' ? { text: `PR #${b.pr}`, open: 'build-pr' }
    : b.kind === 'main' ? { text: 'main', open: 'build-commit' }
      : b.kind === 'dev' ? { text: 'dev' } : null;
