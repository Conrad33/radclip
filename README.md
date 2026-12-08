<img src="icons/128x128.png" width="72" align="left" alt="">

# RadClip

A video player for Windows with a YouTube-style interface and a clip tool for sharing.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Clipping

Quickly clip a video for sharing. Set a max size and format, and RadClip automatically adjusts the quality to fit.

![Clipping](docs/clip.png)

## Developing

One Rust program. [CLAUDE.md](CLAUDE.md) has the module map and conventions.

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo run --release -- "C:\path\to\video.mp4"
```

Running it and its tests needs `radclip-av.dll`, and exporting needs `ffmpeg.exe`: take both from an installed RadClip, and put them next to the exe or on `PATH`.

The screenshots above are made from a video without opening a window (`readme_screenshots` in `src/window.rs` says how), so they can be made again after the interface changes.

Every pull request and every merge to `main` gets an installer from its Build run. To release, set the version in `Cargo.toml`, merge, then push a `v1.2.3` tag; CI opens a draft release to publish.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3 and the decoding library is LGPLv2.1; their source is attached to each release. Other licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
