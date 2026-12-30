<img src="icons/128x128.png" width="72" align="left" alt="">

# RadPlayer

A video and audio player for Windows with a YouTube-style interface and a clip tool for sharing.

**[Download](https://github.com/Conrad33/radclip/releases/latest)** · Windows 10 and 11, 64-bit

![RadPlayer](docs/player.png)

## Clipping

Quickly clip a video for sharing.

![Clipping](docs/clip.png)

## RuneLite recordings

Opens the `.e4d` recordings that RuneLite's 3D Recorder plugin makes of Old School RuneScape. Drag with
the middle mouse button or use the arrow keys to turn the camera, as in the game, and use the wheel to zoom,
all within the game's own limits. J and L still skip 10 seconds. W, A, S and D move the camera away from the player, as RuneLite's Detached Camera plugin
does; then R and F move it up and down, holding Shift slows it, and Page Up and Page Down change its speed.
Moving the camera turns the free camera on, and the "Free camera" button that then shows with the controls
goes back to the recorded one. A clip of a recording is a normal video, from where the camera is.

The world goes on past what the game had loaded, from the game's own maps, as far as RuneLite can show it.
People and changes to the scenery aren't known there.

When one is open, RadPlayer downloads the models and textures it and the recordings next to it need from
[archive.openrs2.org](https://archive.openrs2.org), as they were when they were recorded, and keeps them for
the next time. RuneLite isn't needed.

The settings menu has switches for the game's interface, mouse clicks and roofs, where a
recording has them. Stepping goes from one of the game's own frames (one every 20 ms) to the next. The microphone, where it was recorded, is an audio track of its own that a clip can leave out.
The minimap and the chat's frame are drawn as the game does. Music isn't in recordings, and neither is
what other players say in the chat. Clicks in the game's windows have a yellow ring, as in Embertide Studio;
the game itself shows nothing there.

Created using intellectual property belonging to Jagex Limited under the terms of Jagex's Fan Content Policy.
This content is not endorsed by or affiliated with Jagex.

## Developing

See [CLAUDE.md](CLAUDE.md) for how RadPlayer is built, tested, and released.

## Licence

MIT, see [LICENSE](LICENSE). The bundled FFmpeg is GPLv3, so the installed app as a whole is too; its source is attached to each release. Other licences: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
