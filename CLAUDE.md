# RadPlayer: notes for working on it

RadPlayer is a Windows video and audio player with a clip exporter: one Rust program, no webview. It decodes with
FFmpeg's libraries (`radclip-av.dll`), draws the video with Direct3D 11 and the interface with egui,
and exports with `ffmpeg.exe`. Opening a video has to be fast: the goal is the first frame on screen within 100 ms.

It was called RadClip before 1.3.0. Some names stay from then, so updates keep working: the
installer's `AppId` (so an update replaces that install, in its `Programs\RadClip` folder),
`radclip-av.dll` (replacing it is how the installer closes a running RadClip), the repository's
name and the `RADCLIP_UPDATE_KEY` secret. The installer removes RadClip's exe, shortcut and file
types, and the app moves `%LOCALAPPDATA%\RadClip` to `%LOCALAPPDATA%\RadPlayer` the first time it starts.

## Layout

Each module starts with a `//!` comment saying what it does.

| Module | What it owns |
| --- | --- |
| `main.rs` | arguments, handing a file to the window used last (each window is its own copy of the app), crash recovery, then `window::run` |
| `window.rs` | the window, startup order, when to draw, input messages, what the app asks of Windows |
| `exchange.rs` | files and pictures in and out: drag and drop both ways, the clipboard, open and save dialogs |
| `first.rs` | what shows before the graphics device is ready: the first frame and the interface, painted with GDI |
| `app.rs` | all state, and what everything does (`App`): playback on `App` itself, the rest in groups (`list`, `prefs`, `info`, `win`, `clip`, `about`) |
| `actions.rs` | what buttons, menus and keys do, the thumbnails queue (`impl App`) |
| `ui/` | the interface in egui, one module per area (below) |
| `picture.rs` | images read and written with WIC |
| `engine.rs` | the decoder thread, seeking, stepping, the frames around the one on screen, an audio file's still (its cover) |
| `av.rs`, `avsys.rs` | FFmpeg wrappers, and its generated declarations |
| `audio.rs`, `stretch.rs` | mixing tracks into WASAPI, the playback clock, speed without pitch change |
| `gpu.rs`, `video.hlsl` | the device, frames as textures, colours and HDR to SDR, the swap chain |
| `timing.rs` | startup times (`%LOCALAPPDATA%\RadPlayer\startup.txt`; Build checks it) |
| `logic/` | rules with no window or files; unit tested |
| `clip.rs`, `encoders.rs`, `thumbs.rs` | ffmpeg.exe work |
| `explorer.rs`, `thumbs/` | thumbnails of recordings in Explorer: RadPlayer without a window, and the DLL Windows asks (below) |
| `subs.rs` | subtitle files beside the video; the ones inside come from `engine.rs`, read by `logic/subs.rs` |
| `e4d/` | recordings from RuneLite's 3D Recorder: reading them, the game's files they need, drawing them, frames for clips (below) |
| `probe.rs`, `frames.rs` | file details and frame times, read with FFmpeg's libraries |
| `overlays.rs` | keeps other programs' overlays (NVIDIA, Steam, Discord…) out of the app |
| `recover.rs`, `report.rs` | restart after a crash or hang, crash reports |

### The interface (`src/ui/`)

`mod.rs` turns window input into egui's, runs a frame and draws it with `render.rs` and `ui.hlsl`;
`draw` puts the areas together. `bar.rs` the controls along the bottom, `title.rs` the title bar,
`side.rs` Up next, `settings.rs`, `clip.rs`, `info.rs` and `about.rs` the panels, `menus.rs` the
right-click menus, `subs.rs` the subtitles, `notes.rs` what's over the video (empty window, snackbar, messages, spinner),
`widgets.rs` shared pieces (glass, buttons, tooltips), `style.rs` colours and fonts, `icons.rs` the
icons, `soft.rs` the interface drawn on the CPU before there's a graphics device.

- Areas are placed by hand with `rect(x, y, w, h)` in logical pixels, not egui layouts, so they look
  as designed. A clickable area that isn't a control uses `Sense::CLICK`, so Tab skips it.
- Controls give their name with `widget_info` (the tooltip's text for icon buttons): the tests in
  `ui/tests.rs` find them by it.
- Windows' hit testing needs the title bar's parts: `title.rs` returns them as `Chrome`.
- `window.rs` decides whether a key is for egui (typing, a menu, Tab and Enter on a focused control)
  or a shortcut in `logic/keys.rs`.

### Recordings (`src/e4d/`)

An `.e4d` file has no video: it says what was where in the game, and is drawn with the game's models.
`read.rs` and `rows.rs` read the file into a `Recording`; `scene.rs` says what's in view at a moment and
`draw.rs` draws it; `play.rs` is what the engine and clips use. `engine.rs` takes its frames in place of
decoded ones.

- What the game does is what counts, not what the plugin's own viewer does. `camera.rs` has the game's
  speeds, limits and distances, by its 20 ms cycles; turning starts from exactly where the recorded camera was.
  The free camera is the game's Oculus orb as RuneLite's Detached Camera plugin sets it: `View::loose` is the
  point it turns around instead of the player, moved by `Roam`.
- What's drawn is all the game had loaded and `PAST` tiles around it, the most RuneLite can show, wherever the
  camera is. `beyond.rs` makes the ground there from the game's own maps, a little in each frame
  (`Stage::late`), and the first picture doesn't wait for it; a clip does. Only where the maps are of the
  recording's build (`Map::fits`), not in instances. What was recorded always counts over the maps.
- A model as it stands in one frame of an animation is kept for a while (`Stage::meshes`), up to `KEEP`
  corners. That is most of the memory a recording takes.
- The game's files come through `cache.rs`, on its own thread, from archive.openrs2.org (`online.rs`), with
  Windows' own HTTP client (`web.rs`: one session while a recording is open, HTTPS only, nothing about the user),
  without asking, but only while a recording is open or for Explorer's thumbnails of recordings, once one was opened:
  never at startup or for other videos. RuneLite's own
  copy is never read. `choose` picks the archive's copy for the recording's build and time, and `look_again`
  says when to ask for a newer list. Downloads are checked against the checksums in the game's own tables,
  and kept in `%LOCALAPPDATA%\RadPlayer\game`.
- An animation is made of frames that move groups of vertices (`FRAMES`) or of curves that move bones (`CURVES`, an
  archive of its own since build 229; `Cache` looks among the frames for older builds). Bones are listed in any
  order: `Base::order` has each after its parent.
- What's needed but can't be read is left out of the picture without a message. `Assets::unread` has it, and
  `Player::tell` writes it to `%LOCALAPPDATA%\RadPlayer\not-read.txt`, with no name of the recording.
  `real_recordings_ask_for_nothing_more` fails on it. A new kind of file read from the game goes through `Assets::note`.
- All of these files are untrusted: keep the limits on sizes and counts, and return `Bad` for what's wrong.
- Drawing never waits long for a file: what isn't here is left out and drawn once it is. A clip waits for
  everything, or fails and says why.
- The first picture should come within 100 ms with the game's files on disk. `early.rs` finds what it
  needs from the first second of the recording and makes it while the rest is read (`Stage::go_on` keeps what still
  holds; what it had no time for, `needs.rs` finds without drawing), and nothing is drawn before all of it is. A picture asks for all it needs before waiting for any of it, and what takes
  long is done on several threads (`hands::each`): unpacking (`cache.rs`, `bzip2.rs`) and a new scene's scenery
  (`Stage::prepare`). The large definitions are kept unpacked beside the others (`unpacked-…`, with a checksum), a few
  seconds after they were first used. `the_first_picture_is_measured` says how long each part takes on real recordings.
- Nothing the recording needs is downloaded while it plays: `needs.rs` lists all of it from the `Recording`, and
  `Player::prepared` gives no frame until it's here or can't be had. What's drawn in a new way has to be listed
  there too: `drawing_a_recording_asks_for_nothing_it_wasnt_found_to_need` compares the two, and
  `real_recordings_ask_for_nothing_more` does for real recordings. Only the world past what was recorded can come
  later. `Ready` notes that a recording had everything, and it isn't gone through again for a week:
  when `needs.rs` starts to list more, count `FINDS` up, so notes from before don't hide what's missing.
- A scene is only shown whole: `Player::draw` gives no frame until everything in it that was recorded is here. Meanwhile the
  last picture stays, then it's black with a bar (`Player::wait`), and the clock is held. What's needed now
  is fetched before what's asked for ahead of time (`Cache::ahead`). Only with the camera away from the
  player is it shown without what's still missing, and drawn again as that comes.
- Playing draws as many frames a second as the screen shows (`View::refresh`, `refresh_rate` in `window.rs`), at any
  speed, and fewer if they take longer than that to draw (`Player::keep_up`). The game moves in cycles of about 20 ms,
  recorded at uneven times, and what's between them is filled in, for the camera too. While the camera is moved, each
  frame is drawn for that moment and none are made ready ahead. A seek is exact.
- A step goes to the game's next tick, and shows what happens on the way: `App::run_glide` moves
  along at the playback speed, back too, without sound. `Engine::pass` draws one picture for each, where a seek also
  mixes sound and draws frames ahead, too much for a card in a large window. The ticks are when the rows of where everyone is were written
  (`Recording::ticks`), not every 0.6 s, as some come late.
- The true tile is the player's place at the last tick, marked as RuneLite's Tile Indicators plugin does by default
  (`Stage::true_tile`, and `marked` in `draw.rs`): over the world, and under what's over people.
- The game paints tile by tile, farthest first: what's under a bridge, the ground, walls at the back with what
  hangs on them, what's on the ground (kind 22), dropped items, then scenery, people, effects and projectiles
  by distance, items on tables, and walls at the front. A floor comes after everything on the floors below. We draw by
  depth, as RuneLite's GPU plugin does, with `Vertex::lift` for faces in the same place. What's on or under the ground
  is marked (`Placed::low`), and people and what passes count as `UNDER` higher over that, so it doesn't
  hide them. A new kind of thing needs its place in this, and a pair in `whats_passing_goes_over_…`.
- `screen.rs` lays out the game's interface from what was recorded of it, `layout.rs` keeps it at the
  edges of a picture of another shape, by the game's own files, and `minimap.rs` draws the minimap. What
  wasn't recorded is left out, never made up. `icons.rs` draws items, `flat.rs` has sprites and text.
- The planes above the player are all drawn or none (`Stage::covered`), as the game does with its roofs
  shown. Which tiles have a roof comes from the game's maps, so where there's no map they're left out.
- `ffmpeg.exe` has no raw video input, so `film.rs` sends a clip's frames as uncompressed H.264 blocks.
- Never commit recordings, the game's files, or pictures made from them. Tests make their own small
  recordings and never use this PC's files or the network. To try real ones, set `RADCLIP_E4D` to
  recordings (`;` between them) and run `cargo test -- --ignored e4d::`; those download from the
  archive.
- Explorer's thumbnails: Windows loads `radplayer_thumbs.dll` in a process of its own and waits for it, one file at a
  time, and other files' thumbnails wait too. So the DLL draws nothing: it gives the picture made before
  (`%LOCALAPPDATA%\RadPlayer\thumbs\explorer`), or says there's none and starts `RadPlayer.exe --thumbnail`, which makes it
  and tells Explorer to ask again. Windows doesn't give the DLL the file's path, only its contents, name, size and time:
  `explorer.rs` finds the path in Explorer's open folders. Nothing is done before a recording was first opened in RadPlayer
  (there's no `game` folder), and one that failed is left alone for 10 minutes.
- Files for other recordings (`App::run_ahead`, `e4d::fetch`) are only downloaded while a recording is open,
  and once the open one has what it needs; a thumbnail's are too, by `explorer.rs`.

## Rules

- Every `unsafe` block has a `// SAFETY:` comment saying why it's sound. A function is `unsafe fn` only if
  its caller has something to guarantee (a raw pointer, say), written under `# Safety`; Windows calls
  that just fail on a bad handle go in a safe function.
- Nothing new before the first frame. It's decoded on the CPU while the graphics device is made, and
  shown with the interface, drawn on the CPU (`ui/soft.rs`) until the device is ready. `timing::mark`
  shows what costs what, up to the interface showing (`startup.txt`).
- `ui/soft.rs` draws what `render.rs` and `ui.hlsl` do. If the interface starts drawing something new
  (a texture, a blend, a shader), the `the_interface_on_the_cpu_matches_direct3d` tests fail until
  `soft.rs` does the same.
- The main thread never waits on files, ffmpeg or the decoder: use `App::spawn` and a `Msg`.
- Windows calls back into the window from dialogs and window changes, so `App` asks for those through
  `Req`, and `window.rs` runs them outside `with`.
- Set `dirty` when something visible changes; nothing is drawn otherwise.
- FFmpeg is there once: `radclip-av.dll` has all of it, with the export encoders, and `ffmpeg.exe` is only
  its command line on top of that DLL, so the two always ship together. x264 and x265 make them GPLv3, and
  so the app as it ships; its own code stays MIT.

## Writing for users

Every string the user sees is plain and direct: say what happened or what a control does, nothing
more. No exclamation marks, no "Oops", no "Let's", no friendly or chatty tone, no emoji. Error
messages say what failed and, if there is one, what to do. Match the existing wording in the UI.

## Checking a change

```
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

The interface tests (`ui/tests.rs`) run it without a window through `egui_kittest`: click controls
by name and check `App`. A change to something a user does should add or update one. Tests only play
the silent clips in `test/media`, with the volume at zero, and never read or save settings.

Tests and the app need `radclip-av.dll` next to the exe or on PATH, and exporting needs `ffmpeg.exe` next
to that DLL: take both from the same installed RadPlayer or Build run. `tools/build-ffmpeg.sh` makes them
on Linux.

The tests that run `ffmpeg.exe` go through the app's own code, so there's one copy of each command:
the real exports (`clip::exports`, `export_…`), and thumbnails, previews and encoders
(`ffmpeg_…`) on a clip in each container and codec RadPlayer reads (`test/media/formats`, made by
`tools/make-format-clips.sh`). Plain `cargo test` skips them; run them with
`cargo test -- --ignored export_ ffmpeg_` and `ffmpeg.exe` on PATH. CI runs them in Build's `exports`
job with the `ffmpeg.exe` it built, so a component missing from `tools/ffmpeg-components.sh` fails
there. On a PC with a graphics card the exports use its encoder, which CI can't test, so after
changing hardware encoder settings also export with one. A new format RadPlayer should read gets a clip
in `make-format-clips.sh`. A new audio format also needs its demuxer and decoder in `tools/ffmpeg-components.sh`
and its extension in `folder.rs`, which the installer's file types are tested against. Audio files play
on `radclip-av.dll` alone: they have no clips, and their Up next pictures are their covers, so
`ffmpeg.exe` doesn't need to read them.

Decoding on a graphics card can't be tested in CI either: after an FFmpeg update, or a change to how
`av.rs` uses the card, run `cargo test -- --ignored card_` on a PC with one. It decodes a clip in each
codec cards take and checks every frame stays on the card.

The README screenshots (`docs/`) come from `window::tests::readme_screenshots`, an ignored test that
draws the app on a hidden window: set `RADPLAYER_SHOTS_VIDEO` and run it with `--ignored`. Make them
again when the player or clip panel looks different.

The interface's screens are kept in `test/screens` like golden files, so a PR's diff shows what it
changes in the interface (GitHub's image diff: 2-up, swipe, onion skin). Build's `screens` job draws
them with the PR's code (`window::tests::ui_screens`, on WARP, with the test videos at fixed dates)
and `cargo xtask screens` updates the ones that differ by more than rounding; `screens-commit` then
commits them to the PR's branch as "Update the interface's screens", with the `SCREENS_TOKEN` secret
(a fine-grained token with read and write access to this repository's contents) so CI runs on that
commit too. Pull before pushing again after that commit. Don't make them on a PC: a graphics card
draws a little differently. A new panel or state worth seeing gets a screen at the end of
`ui_screens`, drawn the same every time (no clock, no tooltip, no text caret).

The overlays' DLLs that `overlays.rs` blocks can be renamed by their own updates: `overlays.yml` checks
every day against what NVIDIA, Steam and Discord ship (`tools/overlay-dlls.sh`), and a failure says
which one changed.

Startup time is checked on every PR: Build's `startup` job starts the PR's exe (built as it ships) and main's in turn and fails
if the PR is clearly slower (`cargo xtask startup`), and checks the first frame is painted before
a graphics device made slow with `RADPLAYER_SLOW_GPU_MS`. CI has no graphics card, so for changes to how
the device is made, measure on a real one with `cargo xtask measure-startup`, which watches the screen
for the magenta test clip.

Scripts that build, check, or measure are Rust in `xtask/` (`cargo xtask` lists them), not PowerShell;
the bash in `tools/` builds FFmpeg on Linux, and CI runs shellcheck on it.

## Workflow

- Branch from `main`, one change per branch, open a PR. PRs are squash-merged; don't commit to
  `main` directly or force-push.
- CI (`.github/workflows/ci.yml`) runs the checks above plus `cargo deny`; it must be green.
  `build.yml` opens a video with the built app, then makes an installer for every PR (artifact
  `installer`), every push to `main`, and releases from `v*` tags.
  A PR's installer is built with the `pr` profile (no link-time optimization, so faster to build);
  main's and releases' with `release`.
- Releases: a PR that sets the version in `Cargo.toml` (and `Cargo.lock`), then an annotated `v1.2.3`
  tag on main. Build checks the tag matches the version and opens a draft release with the
  installer, its signature for the updater, and the ffmpeg source; write short plain notes and
  publish it.
- Dependencies: Renovate (`renovate.json`) opens update PRs weekly, for the crates, the Actions, and
  what the build scripts build. Those versions live in `tools/versions.sh`; change them there.
  Rust's version is pinned in `rust-toolchain.toml`, and Renovate updates that too.
  `advisories.yml` checks the crates against RustSec every week.
- Several agents may work in parallel on separate branches. Keep changes to the area you were asked
  about.
