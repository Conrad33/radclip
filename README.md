<img src="icons/128x128.png" width="72" align="left" alt="">

# RadClip

A video player for Windows with a YouTube-style interface and a clip tool for sharing.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadClip](docs/player.png)

## Clipping

Quickly clip a video for sharing. Pick a format, frame rate, and max size. RadClip tests short samples of the clip at each resolution, scores them against the original with VMAF, and exports the clip at the resolution that looks best.

![Clipping](docs/clip.png)

## Developing

See [CLAUDE.md](CLAUDE.md) for how RadClip is built, tested, and released.

## Licence

MIT, see [LICENSE](LICENSE). The bundled ffmpeg is GPLv3 and the decoding library is LGPLv2.1; their source is attached to each release. Other licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
