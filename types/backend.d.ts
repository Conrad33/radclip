// Types for type checking the page (tsc --noEmit, see tsconfig.json); nothing here runs.
// What each Tauri command takes and returns, matching the Rust side (src-tauri/src): when a command
// or one of its structs changes there, change it here too.

/** folder.rs Item: a video in the folder */
interface VideoItem { name: string; path: string; size: number; /** ms since 1970 */ mtime: number }
/** main.rs Target */
interface Target { folder: string; files: VideoItem[]; start: string | null }
/** recover.rs */
interface Resume { path: string; at: number; playing: boolean }
interface Recovery { resume: Resume | null; cause: 'crash' | 'hang' | null }
/** probe.rs */
interface TrackInfo {
  kind: string; codec: string; width: number | null; height: number | null; fps: number | null;
  sample_rate: number | null; channels: number | null; name: string | null; default: boolean | null;
}
interface Probe { container: string; duration: number | null; app: string | null; tracks: TrackInfo[] }
/** encoders.rs */
interface FormatEnc { hw: string | null; vendor: string | null; reason: 'none' | 'unsupported' | 'failed' | null; failed_vendor: string | null; error: string | null }
interface EncTest { name: string; vendor: string; status: 'ok' | 'absent' | 'unsupported' | 'failed'; error: string | null }
interface Encoders { ffmpeg: boolean; version: string | null; h264: FormatEnc; hevc: FormatEnc; av1: FormatEnc; tests: EncTest[] }
/** clip.rs */
type ClipFormat = 'h264' | 'hevc' | 'av1' | 'gif';
interface ClipOpts {
  path: string; start: number; end: number; maxMb: number; format: ClipFormat; height: number | null; fps: number | null;
  audio: number[]; srcHeight: number; maxVideoKbps: number | null; fpsLocked?: boolean; audioKbps?: number;
}
interface ClipDone { path: string; size: number }
/** thumbs.rs */
interface Thumbs { sheet: string; cols: number; rows: number; count: number; interval: number; w: number; h: number }
interface ListThumb { thumb: string | null; dur: number | null }
interface CacheInfo { videos: number; bytes: number }
/** about.rs */
interface BuildInfo { version: string; kind: 'release' | 'pr' | 'main' | 'dev'; pr: number | null; commit: string | null; run: number | null; run_id: number | null }
/** update.rs */
interface UpdateInfo { version: string; notes: string; installer_url: string; sig_url: string }

/** A video in the Up next list (playlist.js makes it from a VideoItem). */
interface VideoFile { name: string; path: string; size: number; lastModified: number }

/** Each command: [arguments, result]. */
interface Commands {
  open_target: [{ path: string }, Target];
  initial_path: [void, string | null];
  page_ready: [void, void];
  note_position: [{ path: string; t: number; playing: boolean }, void];
  recovery: [void, Recovery];
  reporting: [void, 'ask' | 'on' | 'off'];
  set_reporting: [{ on: boolean }, void];
  report_page_error: [{ name: string; message: string; stack: string }, void];
  open_crash_log: [void, void];
  probe_file: [{ path: string }, Probe];
  clip_encoders: [void, Encoders];
  clip_export: [{ opts: ClipOpts }, ClipDone];
  clip_cancel: [void, void];
  save_clip: [{ from: string; to: string }, void];
  thumbs: [{ path: string; duration: number; w: number; h: number }, Thumbs];
  list_thumb: [{ path: string }, ListThumb];
  cache_info: [void, CacheInfo];
  open_cache_folder: [void, void];
  frame_times: [{ path: string }, number[]];
  show_in_folder: [{ path: string }, void];
  copy_file: [{ path: string }, void];
  clipboard_text: [void, string];
  save_frame: [ArrayBuffer | Uint8Array, void];
  app_version: [void, string];
  build_info: [void, BuildInfo];
  check_update: [void, UpdateInfo | null];
  install_update: [{ info: UpdateInfo }, void];
  open_external: [{ what: string }, void];
  // tauri-plugin-dialog: the chosen path, or null if cancelled
  'plugin:dialog|open': [{ options: object }, string | null];
  'plugin:dialog|save': [{ options: object }, string | null];
}

type Invoke = <K extends keyof Commands>(cmd: K, ...args: Commands[K][0] extends void ? [] : [Commands[K][0], object?]) => Promise<Commands[K][1]>;

// Chromium's audio track list (WebView2 has it; TypeScript's DOM types don't)
interface HTMLMediaElement { readonly audioTracks?: { readonly length: number; readonly [i: number]: { enabled: boolean } } }

interface Window {
  __TAURI__: {
    core: { invoke: Invoke; convertFileSrc(path: string): string };
    window: { getCurrentWindow(): any };
    event: { listen<T = any>(name: string, cb: (e: { payload: T }) => void): Promise<() => void> };
  };
}
