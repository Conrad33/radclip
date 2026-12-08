<img src="src-tauri/icons/128x128.png" width="72" align="left" alt="">

# RadClip

A video player for Windows that works like YouTube, with a clip tool for sharing.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Plays like YouTube

The controls, shortcuts and timeline previews you already know, so there's nothing to learn. The rest of the folder sits in Up next, so you can work through a pile of recordings one after another.

## Clips that fit

Pick the moment, type the size your app allows (say 10 MB), and export. RadClip works out the resolution, frame rate and quality that fit, then you copy the clip straight into a chat or save it. H.264, HEVC, AV1 or GIF, encoded on NVIDIA or AMD graphics cards, or the CPU.

| Clip | Clip, customized |
| --- | --- |
| ![Clip](docs/clip.png) | ![Clip, customized](docs/clip-custom.png) |

## Install

Run `RadClip-Setup-x.y.z.exe` from [Releases](https://github.com/Conrad33/radclip/releases/latest). No admin rights needed. It isn't code signed, so SmartScreen may ask: More info → Run anyway.

## Developing

Rust backend in `src-tauri/src`; the page is `dist/` as is, with no build step. [CLAUDE.md](CLAUDE.md) has the module map and conventions.

```sh
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
npm ci && npm run lint && npm test
npm run page -- "C:\path\to\videos"   # the page in a browser at localhost:5173, with a fake backend
```

Every pull request and every merge to `main` gets an installer from its Build run. To release, set the version in `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, merge, then push a `v1.2.3` tag; CI opens a draft release to publish.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3; its source is attached to each release. Other licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
