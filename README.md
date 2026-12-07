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

The installer is NSIS. Put `RadClip.exe`, `WebView2Loader.dll`, `ffmpeg.exe` and the three licence files in `installer/`, then run `makensis installer/installer.nsi`.

Updates are signed with Ed25519 and the app rejects any update with a bad signature. Publishing a release runs `.github/workflows/sign-release.yml`, which adds the `.sig` file using the `RADCLIP_UPDATE_KEY` secret.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3. Its source is attached to each release as `radclip-ffmpeg-sources.tar.xz`. Other licences are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
