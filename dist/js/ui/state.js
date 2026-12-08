// State that more than one part of the page reads or changes. Anything only one module uses stays in
// that module.
import { S, v } from './core.js';

export const st = {
  /** the folder's videos ({name, path, size, lastModified}) and the open one's index, -1 if none */
  files: /** @type {VideoFile[]} */ ([]),
  idx: -1,
  /** after a crash restart, where to pick up once that video loads ({path, at, playing}) */
  resumeAt: /** @type {Resume | null} */ (null),
  /** the open video's details from probe_file, and which path they're for */
  probe: /** @type {(Probe & { error?: string }) | null} */ (null),
  probeFor: /** @type {string | null} */ (null),
  /** the open video's real frame start times (from the file), which path they're for, and the
      path still being counted */
  ft: /** @type {number[] | null} */ (null),
  ftFor: /** @type {string | null} */ (null),
  ftCounting: /** @type {string | null} */ (null),
  /** typical frame length measured during playback, and the samples it comes from */
  fd: 0,
  samples: /** @type {number[]} */ ([]),
  lastMT: /** @type {number | null} */ (null),
  lastPF: 0,
  /** the media time of the frame on screen, and the time being sought to (null when not seeking) */
  cur: /** @type {number | null} */ (null),
  pos: /** @type {number | null} */ (null),
  /** after a frame step: the frame number reached and its time, so the next step counts from it */
  fIdx: /** @type {number | null} */ (null),
  fIdxT: /** @type {number | null} */ (null),
  /** playing silently to measure frames or for a held step: hides play/pause feedback */
  probing: false,
  /** dragging the seek bar */
  scrub: false,
  /** a frame step is in progress */
  stepping: false,
  rate: S.get('rate', 1),
  auto: S.get('auto', true),
  loopAll: S.get('loopAll', false),
  loopOne: S.get('loopOne', false),
  shuf: S.get('shuf', false),
  /** the Audio setting: tracks picked, by position (null for the default), and how many the video had */
  aSel: /** @type {number[] | null} */ (null), aN: 0,
};

/** The clip tool: range, state of an export, and the last result. */
export const clip = {
  on: false, s: 0, e: 0,
  /** which handle is being dragged */
  drag: /** @type {'s' | 'e' | null} */ (null),
  busy: false,
  /** the video this clip is for */
  file: /** @type {string | null} */ (null),
  /** audio tracks picked, by position; null for the default */
  aSel: /** @type {number[] | null} */ (null),
  enc: /** @type {Encoders | null} */ (null),
  last: /** @type {ClipDone | null} */ (null),
  saved: /** @type {string | null} */ (null),
  done: false,
  /** the last export's error: a title and the detail */
  err: /** @type {[string, string] | null} */ (null),
  meta: /** @type {any} */ (null),
};

/** The open video, or undefined. */
export function curFile() { return st.files[st.idx] }
/** The time of the frame on screen: the decoded frame's own time when known. */
export function nowT() { return st.cur != null ? st.cur : v.currentTime }
