<img src="src-tauri/icons/128x128.png" width="72" align="left" alt="">

# RadClip

Video player for Windows with a YouTube-style interface and a clip tool.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Features

- YouTube-style controls, timeline previews, speed and full screen
- Up next: the other videos in the folder, with thumbnails, search, sorting, autoplay, loop and shuffle
- Clip tool: pick a range and a max size, export to H.264, HEVC, AV1 or GIF. Uses the graphics card on NVIDIA and AMD (AMD untested), else the CPU
- Frame stepping, including variable frame rate video
- Copy or save the current frame
- Info panel: resolution, codecs, bitrate, audio tracks, frame number
- Automatic updates (can be turned off in About)

| Clip | Clip, customized |
| --- | --- |
| ![Clip](docs/clip.png) | ![Clip, customized](docs/clip-custom.png) |
| **Info** | **Up next** |
| ![Info](docs/info.png) | ![Up next](docs/upnext.png) |

## Install

Run `RadClip-Setup-x.y.z.exe` from [Releases](https://github.com/Conrad33/radclip/releases/latest). No admin rights needed. To make it the default player: Settings → Apps → Default apps → RadClip.

The installer isn't code signed, so SmartScreen may block it: More info → Run anyway. RadClip needs the WebView2 Runtime, which most Windows 10 and 11 PCs have; the installer links to it if not.

## Developing

Rust backend in `src-tauri/src`; the page is `dist/` as is, with no build step. [CLAUDE.md](CLAUDE.md) has the module map and conventions.

```sh
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
npm ci && npm run lint && npm test
npm run page -- "C:\path\to\videos"   # the page in a browser at localhost:5173, with a fake backend
```

CI runs these on every push. Every pull request and every merge to `main` gets an installer from its Build run.

`tools/build-ffmpeg.sh` builds the bundled `ffmpeg.exe` (Linux, MinGW); `tools/check-ffmpeg.sh` tests every command RadClip uses against the same components.

### Releasing

1. In a pull request, set the version in `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, and merge.
2. Tag it: `git tag v1.2.0 && git push origin v1.2.0`.
3. CI builds and signs the installer and opens a draft release. Publish it; only then does the updater see it.

Updates are signed (Ed25519) and the app rejects a bad signature. The key is only in the `RADCLIP_UPDATE_KEY` secret.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3; its source is attached to each release. Other licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
