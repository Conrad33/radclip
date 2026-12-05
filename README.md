# Frame Player

A lightweight Windows video player with frame-by-frame stepping, built with Tauri.

- Plays a folder of videos in order, with previous/next and an up-next list
- Frame stepping (`,` / `.`), frame rate detected from the video
- Video info panel (`i`): codecs, resolution, frame rate, audio tracks, bitrate
- Clip tool (`c`): mark a range, then export it as H.264, HEVC, AV1 or GIF under a size you type in, with resolution, frame rate and audio track choices. Uses NVENC when an NVIDIA GPU is present
- Opens files from Explorer and registers as a video player

## Build

Requires Rust and the Tauri 2 prerequisites.

```sh
cd src-tauri
cargo build --release
```

On Windows this produces `src-tauri/target/release/frame-player.exe`. Ship it alongside `WebView2Loader.dll` (from the `webview2-com-sys` crate) if building for the GNU target.

## ffmpeg

The clip tool runs a trimmed static `ffmpeg.exe` that sits next to the app. `tools/build-ffmpeg.sh` cross-compiles it on Linux with MinGW (x264, x265, SVT-AV1, dav1d, NVENC, AAC and the GIF filters only). Copy the result to `installer/`.

## Installer

The installer is built with NSIS. Put `Frame Player.exe`, `WebView2Loader.dll` and `ffmpeg.exe` in `installer/`, then:

```sh
makensis installer/installer.nsi
```

It installs per user (no admin), adds a Start menu shortcut and an uninstall entry, and registers .mp4, .m4v, .mkv, .webm, .mov and .ogv so the player can be picked in Default apps.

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
