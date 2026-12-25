#!/bin/bash
# Cross-compiles FFmpeg for Windows x64, trimmed to what RadPlayer uses, as two files:
# - radclip-av.dll has all of FFmpeg and the encoders. The player calls it directly.
# - ffmpeg.exe is only FFmpeg's command line, on top of that DLL, so the decoders are there once.
# x264 and x265 make both GPL, and so RadPlayer as it ships (its own code stays MIT).
set -euo pipefail
here="$(dirname "$(readlink -f "$0")")"
# shellcheck source=tools/ffmpeg-components.sh
. "$here/ffmpeg-components.sh"
# shellcheck source=tools/versions.sh
. "$here/versions.sh"
# x264, x265, SVT-AV1, dav1d and the card encoders' headers, unless they're there already
[ -f /opt/w64/encoders-built ] || bash "$here/build-encoders.sh"
P=/opt/w64
H=x86_64-w64-mingw32
J=$(nproc)
mkdir -p "$P" /opt/src
cd /opt/src
export PKG_CONFIG_PATH="$P/lib/pkgconfig"
export PKG_CONFIG_LIBDIR="$P/lib/pkgconfig"

step() { echo; echo "=== $* ($(date +%T))"; }

step ffmpeg
[ -d ffmpeg ] || git clone -q --depth 1 --branch "$FFMPEG_VERSION" https://github.com/FFmpeg/FFmpeg ffmpeg
cd ffmpeg
./configure --prefix="$P/ff" --arch=x86_64 --target-os=mingw32 --cross-prefix=$H- \
  --pkg-config=pkg-config --pkg-config-flags=--static \
  "${FF_COMPONENTS[@]}" --enable-w32threads --enable-pic \
  --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib -static" \
  --extra-libs="-lstdc++ -lpthread" >/tmp/ff-configure.log
make -j"$J" >/dev/null
make install >/dev/null

step "radclip-av.dll and ffmpeg.exe"
# the DLL exports what the player calls (radclip-av.def) and what ffmpeg's own objects need from the
# libraries: the names they leave undefined that a library defines
$H-nm -g --defined-only lib*/lib*.a 2>/dev/null | awk 'NF == 3 {print $3, $2}' | sort -u >defined.txt
$H-nm -u fftools/*.o fftools/*/*.o | awk '$1 == "U" {print $2}' | sort -u >needed.txt
{
  echo "LIBRARY radclip-av.dll"
  echo EXPORTS
  {
    awk 'f {print $1} /^EXPORTS/ {f = 1}' "$here/radclip-av.def"
    # tables and other data are marked, so nothing calls them as functions
    awk 'NR == FNR {kind[$1] = $2; next} $1 in kind {print $1 (kind[$1] == "T" ? "" : " DATA")}' defined.txt needed.txt
  } | sort -u -k1,1
} >all.def
$H-g++ -shared -o "$P/radclip-av.dll" all.def -static -static-libgcc -static-libstdc++ -s -Wl,--gc-sections \
  -Wl,--out-implib,libradclip-av.dll.a -Llibavdevice -Llibavfilter -Llibavformat -Llibavcodec -Llibswresample -Llibswscale -Llibavutil -L"$P/lib" \
  -lavdevice -lavfilter -lavformat -lavcodec -lswresample -lswscale -lavutil -ldav1d -lSvtAv1Enc -lx264 -lx265 \
  -lbcrypt -lole32 -luser32 -lpsapi -luuid -lshell32 -lpthread -lm
$H-gcc -s -static -o "$P/ffmpeg.exe" fftools/*.o fftools/*/*.o libradclip-av.dll.a -lpsapi -lshell32 -lole32 -luser32 -lm
ls -la "$P/radclip-av.dll" "$P/ffmpeg.exe"
echo BUILD-OK
