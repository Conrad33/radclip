<img src="src-tauri/icons/128x128.png" width="72" align="left" alt="">

# RadClip

A video player for Windows with a YouTube-style interface and a clip tool for sharing.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Clipping

Set a start and end, enter a max file size (for example 20 MB for Discord), and export. RadClip picks the resolution, frame rate and bitrate to stay under it. Copy the clip to paste it into a chat, or save it. Exports to H.264, HEVC, AV1 or GIF, on NVIDIA or AMD graphics cards or the CPU.

![Clipping](docs/clip.png)

## Install

Run `RadClip-Setup-x.y.z.exe` from [Releases](https://github.com/Conrad33/radclip/releases/latest). No admin rights needed. If Windows warns about an unknown publisher, click More info, then Run anyway.

## Developing

Rust backend in `src-tauri/src`; the page is `dist/` as is, with no build step. [CLAUDE.md](CLAUDE.md) has the module map and conventions.

```sh
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
npm ci && npm run lint && npm test
npm run page -- "C:\path\to\videos"   # the page in a browser at localhost:5173, with a fake backend
npm run screenshots -- "C:\path\to\videos" [--video name] [--at seconds] [--clip-at seconds]   # remake docs/*.png
```

Every pull request and every merge to `main` gets an installer from its Build run. To release, set the version in `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, merge, then push a `v1.2.3` tag; CI opens a draft release to publish.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3; its source is attached to each release. Other licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
