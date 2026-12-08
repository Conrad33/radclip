// Times of this start's steps for the app's startup log (startup.rs): when the page runs, when it's
// set up, when the file is opened, when the video's details are read and when its first frame is on
// screen. Imported first, so 'page' is as early as the page can be.
import { invoke, v, hasRVFC } from './core.js';

/** Notes a step; the app keeps the first of each and writes the line at 'frame', 'empty' or 'failed'. */
export function startupMark(label) { invoke('startup_mark', { label }).catch(() => {}) }

startupMark('page');
v.addEventListener('loadedmetadata', () => startupMark('meta'), { once: true });
// the first frame actually shown, where the browser can tell; else the first frame decoded
if (hasRVFC) v.addEventListener('loadstart', () => v.requestVideoFrameCallback(() => startupMark('frame')), { once: true });
else v.addEventListener('loadeddata', () => startupMark('frame'), { once: true });
v.addEventListener('error', () => startupMark('failed'), { once: true });
