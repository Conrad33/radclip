<img src="src-tauri/icons/128x128.png" width="72" align="left" alt="">

# RadClip

A video player for Windows with a YouTube-style interface and a clip tool for sharing.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Clipping

Quickly clip a video for sharing. Set a max size and format, and RadClip automatically adjusts the quality to fit.

![Clipping](docs/clip.png)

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
