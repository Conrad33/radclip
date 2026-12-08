# RadClip: notes for working on it

RadClip is a Windows video player with a clip exporter: one Rust program, no webview. It decodes with
FFmpeg's libraries (`radclip-av.dll`), draws with Direct3D 11 and Direct2D, and exports with
`ffmpeg.exe`. Opening a video has to be fast: the goal is the first frame on screen within 100 ms.

## Layout

Each module starts with a `//!` comment saying what it does.

| Module | What it owns |
| --- | --- |
| `main.rs` | arguments, the single running copy, crash recovery, then `window::run` |
| `window.rs` | the window, startup order, when to draw, input messages, dialogs, clipboard, drag and drop |
| `app.rs` | all state, and what everything does (`App`) |
| `input.rs` | pointer, keyboard, menus, thumbnails queue (`impl App`) |
| `ui.rs` | drawing, and the list of what's where for `input.rs` (`impl App`) |
| `gfx.rs` | Direct2D helpers: text, icons, glass panels, images |
| `engine.rs` | the decoder thread, seeking, stepping, the frames around the one on screen |
| `av.rs`, `avsys.rs` | FFmpeg wrappers, and its generated declarations |
| `audio.rs`, `stretch.rs` | mixing tracks into WASAPI, the playback clock, speed without pitch change |
| `gpu.rs`, `video.hlsl` | the device, frames as textures, colours and HDR to SDR, the swap chain |
| `timing.rs` | startup times (`%LOCALAPPDATA%\RadClip\startup.txt`, shown in Diagnostics) |
| `logic/` | rules with no window or files; unit tested |
| `clip.rs`, `encoders.rs`, `thumbs.rs`, `frames.rs`, `probe.rs` | ffmpeg.exe work and file details |
| `recover.rs`, `report.rs` | restart after a crash or hang, crash reports |

## Rules

- Nothing new before the first frame. It's decoded on the CPU while the graphics device is made, and
  shown before Direct2D exists. `timing::mark` shows what costs what.
- The main thread never waits on files, ffmpeg or the decoder: use `App::spawn` and a `Msg`.
- Windows calls back into the window from dialogs and window changes, so `App` asks for those through
  `Req`, and `window.rs` runs them outside `with`.
- Set `dirty` when something visible changes; nothing is drawn otherwise.
- `radclip-av.dll` must stay LGPL (`build-av.sh` checks). GPL parts only go in `ffmpeg.exe`, which runs
  as its own program.

## Writing for users

Every string the user sees is plain and direct: say what happened or what a control does, nothing
more. No exclamation marks, no "Oops", no "Let's", no friendly or chatty tone, no emoji. Error
messages say what failed and, if there is one, what to do. Match the existing wording in the UI.

## Checking a change

```
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Tests and the app need `radclip-av.dll` next to the exe or on PATH, and exporting needs `ffmpeg.exe`:
take both from an installed RadClip or a Build run. `tools/build-av.sh` and `tools/build-ffmpeg.sh`
make them on Linux. After changing export settings try a real export of each format.

## Workflow

- Branch from `main`, one change per branch, open a PR. PRs are squash-merged; don't commit to
  `main` directly or force-push.
- CI (`.github/workflows/ci.yml`) runs the checks above plus `cargo deny`; it must be green.
  `build.yml` opens a video with the built app, then makes an installer for every PR (artifact
  `installer`), every push to `main`, and releases from `v*` tags.
- Several agents may work in parallel on separate branches. Keep changes to the area you were asked
  about.
