# RadClip: notes for working on it

RadClip is a Windows video player with a clip exporter, built on Tauri 2 (WebView2). The page in
`dist/` is plain HTML, CSS and ES modules with **no build step**. The Rust side in `src-tauri/` holds
the work the page can't do (ffmpeg, files, crash recovery, updates).

## Layout

```
dist/index.html, app.css   the page and all its styles
dist/js/app.js             entry: imports the ui modules, then runs their init functions in order
dist/js/lib/*.js           pure logic, no DOM; unit tested in test/
dist/js/ui/*.js            the page, one module per area (below)
src-tauri/src/main.rs      the commands the page calls (thin wrappers around the modules)
src-tauri/src/*.rs         one module per area; each starts with a //! comment saying what it does
tools/page-server.mjs      the page in a normal browser with a fake backend (see Checking)
tools/screenshots.mjs      makes the README screenshots in docs/ (npm run screenshots -- <folder>)
types/backend.d.ts         types for type checking: each Tauri command's arguments and result
test/*.test.js             node:test unit tests for dist/js/lib
test/ui/*.spec.mjs         Playwright smoke tests: the page in headless Edge with the fake backend
```

### Page modules (`dist/js/ui/`)

| Module | What it owns |
| --- | --- |
| `core.js` | Tauri handles (`invoke`, `win`, `T`), `$`, saved settings `S`, shared elements (`v` the video, `P` the player…), `osd()`, `fail()`, `icon()` |
| `state.js` | `st`, the shared playback and list state, and `clip`, the clip panel's state; `curFile()`, `nowT()` |
| `errors.js` | tells the app the page loaded; reports uncaught errors. Imported first |
| `player.js` | play/pause, seeking, the seek bar and its previews, controls, the next/previous video card, volume, speed, full screen, idle hiding, fitting the video to whole pixels |
| `settings.js` | the settings menu (gear): speed, audio tracks, loop this video |
| `audio.js` | which audio tracks play (the Audio setting, or the clip panel's while open); several at once through hidden synced players |
| `playlist.js` | opening a file or folder, the Up next list, sort, search, loop/shuffle modes, `load()` |
| `upnext-thumbs.js` | Up next thumbnails |
| `info.js` | the Video info panel, frame times and frame counting |
| `step.js` | frame stepping, including hold-to-repeat |
| `clip.js` | the clip panel: range, size/quality, export |
| `menus.js` | the right-click menus, copy/save frame |
| `keys.js` | keyboard shortcuts |
| `window.js` | window buttons, file pickers, drag and drop, files opened from Explorer |
| `about.js` | About, update checks, Diagnostics, the build badge |
| `recovery.js` | resume after a crash, the crash report question |
| `tooltip.js` | tooltips (`data-tip`) |

### Rules for the page modules

- `core.js` and `state.js` import nothing from other ui modules. Everything else may import from
  anything; circular imports are fine **because cross-module exports are `function` declarations**
  (hoisted). Don't export `const` arrow functions or values computed at load from another ui module.
- Shared mutable state goes in `st` or `clip` (an imported `let` can't be assigned from outside).
- Module top level may look up elements and add listeners. Anything that calls into another module
  at startup goes in an `init…()` function called from `app.js`.
- Logic that doesn't need the DOM goes in `dist/js/lib/` with a test.
- ESLint `no-undef` catches a missing import; run it.

### Types

The page is plain JS, type checked by `npm run typecheck` (TypeScript, `checkJs`, no build step).
Types are JSDoc comments: `/** @param {number} t */`, and `/** @type {X} */ (value)` for a cast.

- `dist/js/lib` is fully typed: every function's parameters (`tsconfig.lib.json`). The ui modules
  are strict except that parameters may go untyped.
- `types/backend.d.ts` mirrors the Rust commands and structs. Change it with them; `invoke` calls
  are checked against it.
- Shared state in `state.js` and module variables that start as `null` get a `@type`.
- `$` returns an `HTMLElement`; use `$in` for an input's `value`/`checked`/`disabled`, `tgt(e)` for
  an event's target and `up(e, sel)` for `closest`.

## Writing for users

Every string the user sees is plain and direct: say what happened or what a control does, nothing
more. No exclamation marks, no "Oops", no "Let's", no friendly or chatty tone, no emoji. Error
messages say what failed and, if there is one, what to do. Match the existing wording in the UI.

Buttons show their shortcut in their tooltip (`data-key` in `index.html`). The shortcuts are a table in
`lib/keys.js`; `test/keys.test.js` checks every tooltip against it.

## Checking a change

```
npm run lint && npm run typecheck && npm test && npm run test:ui    # page
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
npm run page -- "C:\path\to\videos"            # try the page at http://localhost:5173
```

`npm run page` serves `dist/` with a fake `window.__TAURI__`: the folder's videos are the Up next
list, and commands that need the real app return the fixed answers in `FAKE` in
`tools/page-server.mjs` (add one there if a new command needs it). `--restarted` starts the page as
if after a crash; `--delay 500` holds every answer that long, to see loading states; `--port`
changes the port. Use it for UI work. `npm run test:ui` runs the smoke tests in `test/ui` against it
(headless, muted Edge; two short silent clips in `test/ui/media`); a UI change that adds or changes
something a user does should add or update a test there. Anything touching ffmpeg, files or
the window needs the real app: the PR's installer from CI. Tests don't run ffmpeg, so after
changing export settings try a real export of each format.

## Workflow

- Branch from `main`, one change per branch, open a PR. PRs are squash-merged; don't commit to
  `main` directly or force-push.
- CI (`.github/workflows/ci.yml`) runs the checks above plus `cargo deny`; it must be green.
  `build.yml` builds an installer for every PR (artifact `installer`), every push to `main`, and
  releases from `v*` tags.
- Several agents may work in parallel on separate branches. Keep changes to the area you were asked
  about, and keep shared files (`state.js`, `core.js`, `app.css`, `main.rs`) edits small.
