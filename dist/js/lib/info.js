// The video info panel's text: the tiles, audio track rows, what muxed the file, and the frame counter.
// Pure functions, tested in test/info.test.js.
import { fmt, size, chans } from './format.js';

/** A video codec's short name: H.264, HEVC, AV1… @param {string} c */
export const codecName = c => c.replace(' (AVC)', '').replace('H.265 (HEVC)', 'HEVC');

/** A container's short name; from the file's extension when the details couldn't be read.
    @param {string | null | undefined} container @param {string} fileName */
export function containerName(container, fileName) {
  if (container) return container.replace(/^Matroska \(MKV\)$/, 'MKV').replace(/^QuickTime \(MOV\)$/, 'MOV');
  return (fileName.split('.').pop() || '').toUpperCase();
}

/** What muxed the file, if it says: OBS for any OBS build. @param {string | null | undefined} app */
export const muxedBy = app => app ? (/obs/i.test(app) ? 'OBS' : app) : null;

/**
 * The info panel's six tiles, as [value, label]. The frame rate after the height comes from the frame
 * timings when the frame rate varies (frames ÷ length), else the reported rate.
 * @param {{ height: number, fps: number, codec: string | null, dur: number | null, fileSize: number, container: string,
 *   ft: number[] | null, vfr: boolean }} o
 * @returns {[string, string][]}
 */
export function infoTiles({ height, fps, codec, dur, fileSize, container, ft, vfr }) {
  const varies = !!ft && vfr, rate = varies && ft ? (ft.length - 1) / ft[ft.length - 1] : fps;
  return [
    [height ? height + 'p' + (fps ? Math.round(rate) : '') : '–', varies ? 'Resolution · variable fps' : 'Resolution'],
    [codec ? codecName(codec) : '–', 'Video codec'],
    [dur && fileSize ? (fileSize * 8 / dur / 1e6).toFixed(1) : '–', 'Mbps'],
    [dur ? fmt(dur) : '–', 'Length'],
    [size(fileSize), 'Size'],
    [container || '–', 'Container'],
  ];
}

/** An audio track's row: its name (or Track n) and codec · kHz · channels.
    @param {TrackInfo} t @param {number} i @returns {[string, string]} */
export function audioRow(t, i) {
  const khz = t.sample_rate ? +(t.sample_rate / 1000).toFixed(1) + ' kHz' : null;
  return [t.name || 'Track ' + (i + 1), [t.codec, khz, chans(t.channels)].filter(Boolean).join(' · ')];
}

/** The frame counter: Frame 1,234 of 5,678, the index kept inside the video. @param {number | null} i @param {number} n */
export const counterText = (i, n) => `Frame ${(Math.min(Math.max(i ?? 0, 0), n - 1) + 1).toLocaleString()} of ${n.toLocaleString()}`;
