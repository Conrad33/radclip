<img src="src-tauri/icons/128x128.png" width="72" align="left" alt="">

# RadClip

A video player for Windows with a YouTube-style interface and a clip tool that exports under a size limit. Made for game replays (OBS, NVIDIA), works with any video.

**[Download the latest version](https://github.com/Conrad33/radclip/releases/latest)** (Windows 10 and 11, 64-bit)

![RadClip playing a video](docs/player.png)

## Features

- **Familiar player.** YouTube-style controls, timeline previews, speed control, full screen, and a list of the other videos in the folder with autoplay.
- **Clip tool** (`C`). Mark a range on the timeline, type a max size (or leave it empty for no limit) and export. RadClip picks the resolution and frame rate that fit. Open Customize to choose the format (H.264, HEVC, AV1 or GIF), resolution, frame rate and audio tracks. Exports fit the size on the first try, using your NVIDIA GPU when there is one. Copy the result straight to the clipboard to paste into Discord.
- **Frame stepping** (`,` and `.`, hold to keep going). Exact even on variable frame rate recordings.
- **Video info** (`I`). Resolution, codecs, bitrate, audio tracks and the current frame number.
- **Updates itself.** Checks GitHub once a day (you can turn it off in About) and installs signed updates.

| Clip tool | Customize |
| --- | --- |
| ![Clip tool](docs/clip.png) | ![Clip tool customize](docs/clip-custom.png) |
| **Video info** | **Up next** |
| ![Video info](docs/info.png) | ![Up next list](docs/upnext.png) |

## Installing

Download `RadClip-Setup-x.y.z.exe` from the [latest release](https://github.com/Conrad33/radclip/releases/latest) and run it. It installs for your user only (no admin needed) and adds RadClip to Default apps, so you can make it your video player in Windows Settings → Default apps.

The installer isn't code-signed yet, so Windows may show "Windows protected your PC". Click **More info → Run anyway**.

## Keyboard

| Key | Action |
| --- | --- |
| Space / K | Play / pause |
| , / . | Previous / next frame |
| ← / → | Back / forward 5 s |
| J / L | Back / forward 10 s |
| Shift+P / Shift+N | Previous / next video |
| < / > | Slower / faster |
| C | Clip |
| [ / ] | Set clip start / end |
| I | Video info |
| F | Full screen |
| M | Mute |

## Building

Requires Rust and the Tauri 2 prerequisites.

```sh
cd src-tauri
cargo build --release
```

This produces `src-tauri/target/release/radclip.exe`. Ship it with `WebView2Loader.dll` (from the `webview2-com-sys` crate) if building for the GNU target.

The clip tool runs a trimmed static `ffmpeg.exe` next to the app. `tools/build-ffmpeg.sh` cross-compiles it on Linux with MinGW (x264, x265, SVT-AV1, dav1d, NVENC, AAC and only the filters the app uses).

The installer is built with NSIS: put `RadClip.exe`, `WebView2Loader.dll`, `ffmpeg.exe` and the three licence files in `installer/`, then run `makensis installer/installer.nsi`. Release installers are signed with an Ed25519 key, and the app only installs updates whose signature matches. Signing happens in GitHub Actions (`.github/workflows/sign-release.yml`) when a release is published: it adds `<installer>.sig` using the key stored in the `RADCLIP_UPDATE_KEY` secret.

## Licence

RadClip is MIT licensed, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3; its full source and build script are attached to every release as `radclip-ffmpeg-sources.tar.xz`. See [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) for everything else.
