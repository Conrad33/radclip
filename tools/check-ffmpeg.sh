#!/bin/bash
# Build-time check for the ffmpeg RadClip ships. Builds a Linux ffmpeg from the same sources with the
# same components (ffmpeg-components.sh), then runs every command RadClip gives ffmpeg on test videos.
# A component left out of the build (a muxer, decoder or filter) makes one of these fail, so the
# mistake is caught here instead of on someone's PC. Run it after build-ffmpeg.sh; it exits non-zero
# on any failure.
#
# The graphics-card encoders need the card to run, so for those it only checks they're built in.
# The commands mirror src/clip.rs; keep them in step when that file changes.
# the argument strings (V, G, B, ...) are split into words on purpose, and ${prefix} is pkg-config's
# shellcheck disable=SC2086,SC2016
set -uo pipefail
HERE="$(dirname "$(readlink -f "$0")")"
# shellcheck source=tools/ffmpeg-components.sh
. "$HERE/ffmpeg-components.sh"
# shellcheck source=tools/versions.sh
. "$HERE/versions.sh"
P=/opt/lnx
J=$(nproc)
SRC=/opt/src
mkdir -p "$P" "$SRC"
export PKG_CONFIG_PATH="$P/lib/pkgconfig:$P/lib/x86_64-linux-gnu/pkgconfig"
step() { echo; echo "=== $* ($(date +%T))"; }

build() {
  cd "$SRC"
  [ -d x264 ] || git clone -q --depth 1 --branch stable https://github.com/mirror/x264 x264
  [ -d x265 ] || git clone -q --depth 1 https://github.com/videolan/x265 x265
  [ -d svt ] || git clone -q --depth 1 --branch "$SVT_AV1_VERSION" https://github.com/AOMediaCodec/SVT-AV1 svt
  [ -d dav1d ] || git clone -q --depth 1 --branch "$DAV1D_VERSION" https://github.com/videolan/dav1d dav1d
  [ -d nvh ] || git clone -q --depth 1 --branch "$NV_CODEC_HEADERS_VERSION" https://github.com/FFmpeg/nv-codec-headers nvh
  [ -d ffmpeg ] || git clone -q --depth 1 --branch "$FFMPEG_VERSION" https://github.com/FFmpeg/FFmpeg ffmpeg
  if [ ! -d AMF ]; then
    git clone -q --filter=blob:none --sparse https://github.com/GPUOpen-LibrariesAndSDKs/AMF AMF
    git -C AMF sparse-checkout set amf/public/include
    git -C AMF checkout -q "$AMF_COMMIT"
  fi
  if [ ! -f "$P/lib/libx264.a" ]; then
    # a clean copy of the source: the Windows build configures the original in place
    step x264; rm -rf x264-lnx && mkdir x264-lnx && git -C x264 archive HEAD | tar -x -C x264-lnx
    (cd x264-lnx && ./configure --prefix="$P" --enable-static --disable-cli --enable-pic --disable-opencl >/dev/null && make -j$J >/dev/null && make install >/dev/null)
  fi
  if [ ! -f "$P/lib/libx265.a" ]; then
    step x265
    cmake -S x265/source -B x265/bl -G Ninja -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_BUILD_TYPE=Release \
      -DENABLE_SHARED=OFF -DENABLE_CLI=OFF -DENABLE_ASSEMBLY=ON -DENABLE_LIBNUMA=OFF >/dev/null
    ninja -C x265/bl >/dev/null && ninja -C x265/bl install >/dev/null
    # x265 only writes its pkg-config file when it knows its version, which a shallow clone doesn't
    mkdir -p "$P/lib/pkgconfig"
    printf 'prefix=%s\nName: x265\nDescription: H.265/HEVC video encoder\nVersion: 4.1\nLibs: -L${prefix}/lib -lx265\nLibs.private: -lstdc++ -lm -lgcc -lpthread -ldl\nCflags: -I${prefix}/include\n' "$P" > "$P/lib/pkgconfig/x265.pc"
  fi
  if ! ls "$P"/lib*/libSvtAv1Enc.a "$P"/lib/*/libSvtAv1Enc.a >/dev/null 2>&1; then
    step SVT-AV1
    cmake -S svt -B svt/bl -G Ninja -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_BUILD_TYPE=Release \
      -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_DEC=OFF -DBUILD_TESTING=OFF >/dev/null
    ninja -C svt/bl >/dev/null && ninja -C svt/bl install >/dev/null
  fi
  if [ ! -f "$P/lib/libdav1d.a" ]; then
    step dav1d
    meson setup dav1d/bl dav1d --prefix="$P" --libdir=lib --buildtype=release --default-library=static \
      -Denable_tools=false -Denable_tests=false >/dev/null
    ninja -C dav1d/bl >/dev/null && ninja -C dav1d/bl install >/dev/null
  fi
  make -C nvh PREFIX="$P" install >/dev/null
  mkdir -p "$P/include/AMF" && cp -r AMF/amf/public/include/* "$P/include/AMF/"
  step ffmpeg
  # a clean copy of the same source: the Windows build configures the original in place
  rm -rf ffmpeg-lnx-src ffmpeg-lnx && mkdir ffmpeg-lnx-src ffmpeg-lnx
  git -C ffmpeg archive HEAD | tar -x -C ffmpeg-lnx-src
  cd ffmpeg-lnx && ../ffmpeg-lnx-src/configure --prefix="$P/ff" --pkg-config-flags=--static \
    "${FF_COMPONENTS[@]}" --enable-pthreads \
    --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib" --extra-libs="-lstdc++ -lpthread -lm -ldl" >/tmp/ff-lnx-configure.log \
    && make -j$J >/dev/null 2>&1 && make install >/dev/null
}

FF="$P/ff/bin/ffmpeg"
# the build runs in its own shell with -e, so any failed step stops it
if [ "${1:-}" = --build ]; then set -e; build; exit 0; fi
step "build the Linux ffmpeg"
rm -f "$FF"
bash "$0" --build && [ -x "$FF" ] || { echo "FAIL: building the Linux ffmpeg (see /tmp/ff-lnx-configure.log)"; exit 1; }

# ---------- test videos, made with the system's own full ffmpeg ----------
step "test videos"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
SYS=${SYSTEM_FFMPEG:-ffmpeg}
mk() { "$SYS" -hide_banner -loglevel error -y "$@" || { echo "FAIL: making a test video ($*)"; exit 1; }; }
V="-f lavfi -i testsrc2=s=1280x720:r=60:d=6"
G="-g 120"  # a keyframe every 2 s, like OBS and NVIDIA recordings
A1="-f lavfi -i sine=f=440:d=6:sample_rate=48000"
A2="-f lavfi -i sine=f=880:d=6:sample_rate=48000"
# OBS / ShadowPlay style: H.264 + two AAC tracks in MP4
mk $V $A1 $A2 -map 0 -map 1 -map 2 -c:v libx264 -preset ultrafast $G -c:a aac -ac 2 "$T/h264.mp4"
# fragmented MP4 (OBS's "hybrid MP4")
mk $V $A1 -c:v libx264 -preset ultrafast $G -c:a aac -movflags frag_keyframe+empty_moov "$T/frag.mp4"
mk $V $A1 -c:v libx265 -preset ultrafast -x265-params log-level=error:keyint=120 -tag:v hvc1 -c:a aac "$T/hevc.mp4"
mk $V $A1 -c:v libx264 -preset ultrafast $G -c:a libopus "$T/opus.mkv"
mk $V $A1 -c:v libsvtav1 -preset 12 $G -c:a libopus "$T/av1.mkv"
mk $V $A1 -c:v libvpx-vp9 -deadline realtime -cpu-used 8 $G -c:a libopus "$T/vp9.webm"
mk $V $A1 -c:v libx264 -preset ultrafast $G -c:a ac3 -f mpegts "$T/ts.ts"
mk $V $A1 -c:v mpeg4 $G -c:a libmp3lame "$T/mpeg4.avi"
mk $V $A1 -c:v prores_ks -profile:v 0 -c:a pcm_s16le "$T/prores.mov"
mk $V $A1 -c:v libx264 -preset ultrafast $G -c:a flac "$T/flac.mkv"

FAILS=0
run() { # name, then the ffmpeg arguments
  local name=$1; shift
  if out=$("$FF" "$@" 2>&1); then echo "ok    $name"; else echo "FAIL  $name"; echo "$out" | tail -3 | sed 's/^/      /'; FAILS=$((FAILS+1)); fi
}
check() { # name, condition already evaluated as exit status
  if [ "$2" = 0 ]; then echo "ok    $1"; else echo "FAIL  $1"; FAILS=$((FAILS+1)); fi
}

step "commands"
# clip.rs encoders(): ffmpeg runs, and the one-frame encoder test works (on the CPU encoders here)
run "version" -hide_banner -version
for e in libx264 libx265 libsvtav1; do
  run "encoder test $e" -hide_banner -nostdin -loglevel warning -filter_complex color=c=black:s=256x144:d=0.1 -frames:v 1 -c:v $e -f null -
done
ENCS=$("$FF" -hide_banner -encoders 2>/dev/null)
for e in "${FF_HW_ENCODERS[@]}"; do
  echo "$ENCS" | grep -qE "^ V\S* $e "; check "built in: $e" $?
done

for f in h264.mp4 frag.mp4 hevc.mp4 opus.mkv av1.mkv vp9.webm ts.ts mpeg4.avi prores.mov flac.mkv; do
  i="$T/$f"
  # list_thumb(): duration from the header, then one keyframe 10% in, 240 px wide
  # (ffmpeg -i with no output always exits with an error, so only its text is checked)
  info=$("$FF" -hide_banner -nostdin -i "$i" 2>&1); grep -q "Duration: 00:00:0" <<<"$info"; check "duration $f" $?
  run "list thumb $f" -hide_banner -nostdin -y -loglevel error -skip_frame nokey -noaccurate_seek -ss 0.600 -i "$i" -an -sn -dn -frames:v 1 -vf scale=240:-2 -q:v 5 -f image2 "$T/lt.jpg"
  # thumbs(): the seek-bar preview sheet
  run "preview sheet $f" -hide_banner -nostdin -y -loglevel error -skip_frame nokey -i "$i" -an -sn -vf fps=1/1,scale=160:90,tile=10x1 -frames:v 1 -q:v 4 -f image2 "$T/sheet.jpg"
  # frame_times(): every frame's time, for files that aren't plain MP4/MOV
  n=$("$FF" -hide_banner -nostdin -loglevel error -i "$i" -map 0:v:0 -c copy -f framecrc - 2>/dev/null | grep -c '^0,')
  [ "$n" -ge 300 ]; check "frame count $f ($n frames)" $?
done

# exports (ClipOpts paths in export_video / export_gif), on the OBS-style file
i="$T/h264.mp4"
B="-hide_banner -nostdin -y -loglevel error -progress pipe:1 -nostats -ss 1.000 -t 3.000 -i $i -map 0:v:0"
cd "$T"
run "H.264 two-pass, pass 1" $B -an -vf fps=30,scale=-2:480:flags=lanczos,format=yuv420p -c:v libx264 -preset medium -b:v 800k -pass 1 -passlogfile fp2pass -f null /dev/null
run "H.264 two-pass, pass 2, two tracks mixed" $B -filter_complex "[0:a:0][0:a:1]amix=inputs=2:normalize=0:dropout_transition=0[aout]" -map "[aout]" -vf fps=30,scale=-2:480:flags=lanczos,format=yuv420p -c:v libx264 -preset medium -b:v 800k -pass 2 -passlogfile fp2pass -profile:v high -c:a aac -b:a 128k -movflags +faststart -f mp4 "$T/o1.mp4"
run "HEVC two-pass, pass 1" $B -an -vf format=yuv420p -c:v libx265 -preset medium -b:v 800k -x265-params log-level=error:pass=1:stats=fp2pass.log -f null /dev/null
run "HEVC two-pass, pass 2" $B -map 0:a:1 -vf format=yuv420p -c:v libx265 -preset medium -b:v 800k -x265-params log-level=error:pass=2:stats=fp2pass.log -tag:v hvc1 -c:a aac -b:a 96k -movflags +faststart -f mp4 "$T/o2.mp4"
run "H.264 no limit" $B -map 0:a:0 -vf format=yuv420p -c:v libx264 -preset medium -b:v 3000k -maxrate 4500k -bufsize 6000k -profile:v high -c:a aac -b:a 128k -movflags +faststart -f mp4 "$T/o3.mp4"
run "HEVC no limit" $B -an -vf format=yuv420p -c:v libx265 -preset medium -x265-params log-level=error -b:v 3000k -maxrate 4500k -bufsize 6000k -tag:v hvc1 -movflags +faststart -f mp4 "$T/o4.mp4"
run "AV1" $B -map 0:a:0 -vf fps=30,scale=-2:720:flags=lanczos,format=yuv420p -c:v libsvtav1 -preset 8 -b:v 1500k -c:a aac -b:a 128k -movflags +faststart -f mp4 "$T/o5.mp4"
run "GIF" -hide_banner -nostdin -y -loglevel error -progress pipe:1 -nostats -ss 1.000 -t 3.000 -i "$i" -filter_complex "[0:v:0]fps=20,scale=-2:360:flags=lanczos,split=3[a][b][c];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[out];[c]showinfo,nullsink" -map "[out]" -an -loop 0 -f gif "$T/o6.gif"
# the trimmed build can't read GIFs (RadClip never needs to), so the full system ffmpeg checks that one
"$SYS" -hide_banner -nostdin -loglevel error -i "$T/o6.gif" -f null - 2>/dev/null; check "export plays back: o6.gif" $?
for o in o1.mp4 o2.mp4 o3.mp4 o4.mp4 o5.mp4; do
  # decode every stream; the trimmed build has no raw audio encoder for the null output, so audio is re-encoded to AAC
  [ -s "$T/$o" ] && "$FF" -hide_banner -nostdin -loglevel error -i "$T/$o" -c:v wrapped_avframe -c:a aac -f null - 2>/dev/null; check "export plays back: $o" $?
done

echo
if [ $FAILS -gt 0 ]; then echo "$FAILS check(s) failed"; exit 1; fi
echo "all checks passed"
