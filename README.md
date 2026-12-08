<img src="src-tauri/icons/128x128.png" width="72" align="left" alt="">

# RadClip

Video player for Windows with a YouTube-style interface and a clip tool.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Features

- YouTube-style controls, timeline previews, playback speed and full screen
- Up next list of the other videos in the folder, with thumbnails, search and sorting
- Autoplay, loop and shuffle
- Clip tool: set a start and end, enter a max size or leave it empty, export. H.264, HEVC, AV1 or GIF. Exports use the graphics card on NVIDIA and AMD cards (AMD support is untested), otherwise the CPU. Copy the clip to the clipboard or save it.
- Frame by frame stepping, including variable frame rate video
- Copy or save the current frame as an image
- Info panel with resolution, codecs, bitrate, audio tracks and frame number
- Automatic updates, can be turned off in About
- Diagnostics in About show where each format is encoded and what went wrong if a graphics card failed

| Clip | Clip, customized |
| --- | --- |
| ![Clip](docs/clip.png) | ![Clip, customized](docs/clip-custom.png) |
| **Info** | **Up next** |
| ![Info](docs/info.png) | ![Up next](docs/upnext.png) |

## Install

Download `RadClip-Setup-x.y.z.exe` from [Releases](https://github.com/Conrad33/radclip/releases/latest) and run it. No admin rights needed. To make it your default video player: Settings → Apps → Default apps → RadClip.

The installer isn't code signed, so Windows SmartScreen may block it. Click More info → Run anyway.

RadClip uses the Microsoft WebView2 Runtime, which comes with Windows 11 and most Windows 10 PCs. If it's missing, the installer offers to open the download page.

## Keyboard

| Key | Action |
| --- | --- |
| Space / K | Play / pause |
| , / . | Previous / next frame |
| ← / → | Back / forward 5 s |
| J / L | Back / forward 10 s |
| Home / End | Start / end |
| ↑ / ↓ | Volume up / down |
| Shift+P / Shift+N | Previous / next video |
| < / > | Slower / faster |
| C | Clip |
| [ / ] | Set clip start / end |
| I | Video info |
| F | Full screen |
| M | Mute |
| Esc | Close the open panel |

## Building

Needs Rust and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
cd src-tauri
cargo build --release
```

The clip tool uses `ffmpeg.exe` next to the app. `tools/build-ffmpeg.sh` builds it on Linux with MinGW. `tools/check-ffmpeg.sh` then builds a Linux ffmpeg with the same components and runs every command RadClip uses, so a component missing from the build fails there instead of in the app.

The installer is NSIS. Put `RadClip.exe`, `ffmpeg.exe` and the three licence files (`LICENSE.txt`, `THIRD-PARTY-NOTICES.txt`, `COPYING.GPLv3.txt`) in `installer/`, then run `makensis installer/installer.nsi`.

### Releasing

Releases are built by CI (`.github/workflows/build.yml`), never on a PC:

1. In a pull request, set the new version in `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` (CI checks they match), and merge it.
2. Tag the merged commit and push the tag: `git tag v1.2.0 && git push origin v1.2.0`.
3. CI builds ffmpeg (reused from cache unless its build scripts changed), the app and the installer, signs the installer, and opens a **draft** release with the installer, its `.sig` and the ffmpeg sources.
4. Check the draft and publish it. Only then does the app's updater see it.

Updates are signed with Ed25519 and the app rejects any update with a bad signature. The private key is only in the `RADCLIP_UPDATE_KEY` repository secret.

Every pull request also gets an installer, downloadable from its Build run, so a change can be tried before it's merged. About shows which build is installed: a release's version, or a test build's PR, commit and run, each linking to its page on GitHub. A test build also shows a "PR #" badge in the title bar.

## Developing

The backend is Rust in `src-tauri/src`, one module per job (`clip` exports, `probe` reads file details, `thumbs` makes previews, and so on). The page is `dist/` as is, with no build step: `index.html`, `app.css` and ES modules: `js/app.js` starts the page, and `js/ui/` has one module per part of it (the player, Up next, the clip panel…). Logic that doesn't touch the page (the clip planner, frame timing, the playlist, text formatting) lives in `dist/js/lib/`, where it can be tested.

Checks, all run by CI (`.github/workflows/ci.yml`) on every push and pull request:

```sh
cd src-tauri
cargo fmt --check                         # formatting
cargo clippy --all-targets -- -D warnings # lints, pedantic set (Cargo.toml [lints])
cargo test                                # Rust tests
cargo deny check                          # vulnerable crates and licences (deny.toml); cargo install cargo-deny
cd ..
npm ci                                    # once: ESLint, for development only
npm run lint                              # ESLint
npm test                                  # page logic tests (Node's test runner); npm run coverage for coverage
```

To try page changes without building the app, `npm run page -- "C:\path	oideos"` serves `dist/` at http://localhost:5173 with a stand-in for the Rust side (`tools/page-server.mjs`).

[CLAUDE.md](CLAUDE.md) has the page's module map and the rules for working on it.

Tests don't run ffmpeg, so after changing export settings try a real export of each format.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3. Its source is attached to each release as `radclip-ffmpeg-sources.tar.xz`. Other licences are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
