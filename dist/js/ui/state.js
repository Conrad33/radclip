// State that more than one part of the page reads or changes. Anything only one module uses stays in
// that module.
import { S, v } from './core.js';

export const st = {
  /** the folder's videos ({name, path, size, lastModified}) and the open one's index, -1 if none */
  files: [],
  idx: -1,
  /** after a crash restart, where to pick up once that video loads ({path, at, playing}) */
  resumeAt: null,
  /** the open video's details from probe_file, and which path they're for */
  probe: null,
  probeFor: null,
  /** the open video's real frame start times (from the file), which path they're for, and the
      path still being counted */
  ft: null,
  ftFor: null,
  ftCounting: null,
  /** typical frame length measured during playback, and the samples it comes from */
  fd: 0,
  samples: [],
  lastMT: null,
  lastPF: 0,
  /** the media time of the frame on screen, and the time being sought to (null when not seeking) */
  cur: null,
  pos: null,
  /** after a frame step: the frame number reached and its time, so the next step counts from it */
  fIdx: null,
  fIdxT: null,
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
};

/** The clip tool: range, state of an export, and the last result. */
export const clip = {
  on: false, s: 0, e: 0, drag: null, busy: false, file: null, aSel: null, enc: null,
  last: null, saved: null, done: false, err: null, meta: null,
};

/** The open video, or undefined. */
export function curFile() { return st.files[st.idx] }
/** The time of the frame on screen: the decoded frame's own time when known. */
export function nowT() { return st.cur != null ? st.cur : v.currentTime }
