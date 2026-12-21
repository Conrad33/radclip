#!/bin/bash
# Cross-compiles radclip-av.dll for Windows x64: FFmpeg's decoding libraries and dav1d in one DLL, which
# the player uses. Built without any GPL part, so it's LGPL 2.1 or later and stays a separate file that
# can be replaced. (Exports use ffmpeg.exe, built by build-ffmpeg.sh, which is GPL and runs on its own.)
set -euo pipefail
here="$(dirname "$(readlink -f "$0")")"
# shellcheck source=tools/versions.sh
. "$here/versions.sh"
P=/opt/av64
H=x86_64-w64-mingw32
J=$(nproc)
mkdir -p "$P" /opt/avsrc
cd /opt/avsrc
export PKG_CONFIG_PATH="$P/lib/pkgconfig" PKG_CONFIG_LIBDIR="$P/lib/pkgconfig"
clone() { [ -d "$2" ] || git clone -q --depth 1 --branch "$3" "https://github.com/$1" "$2"; }

clone videolan/dav1d dav1d "$DAV1D_VERSION"
cat > cross.txt <<EOF
[binaries]
c = '$H-gcc'
cpp = '$H-g++'
ar = '$H-ar'
strip = '$H-strip'
windres = '$H-windres'
pkg-config = 'pkg-config'
nasm = 'nasm'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF
[ -d dav1d/bw ] || meson setup dav1d/bw dav1d --cross-file cross.txt --prefix="$P" --libdir=lib \
  --buildtype=release --default-library=static -Denable_tools=false -Denable_tests=false >/dev/null
ninja -C dav1d/bw >/dev/null && ninja -C dav1d/bw install >/dev/null

clone FFmpeg/FFmpeg ffmpeg "$FFMPEG_VERSION"
cd ffmpeg
./configure --prefix="$P" --arch=x86_64 --target-os=mingw32 --cross-prefix=$H- \
  --pkg-config=pkg-config --pkg-config-flags=--static --enable-static --disable-shared --enable-pic \
  --disable-autodetect --disable-everything --disable-programs --disable-doc --disable-network --disable-debug \
  --disable-avdevice --disable-avfilter --enable-swscale --enable-swresample \
  --enable-w32threads --enable-d3d11va --enable-libdav1d \
  --enable-decoder=h264,hevc,libdav1d,av1,vp8,vp9,mpeg1video,mpeg2video,mpeg4,theora,prores,mjpeg,wmv1,wmv2,wmv3,vc1,aac,aac_latm,opus,mp3float,mp2float,ac3,eac3,dca,truehd,flac,alac,wavpack,ape,vorbis,wmav1,wmav2,wmapro,pcm_u8,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_s32be,pcm_f32le,pcm_f32be,pcm_f64le \
  --enable-hwaccel=h264_d3d11va,hevc_d3d11va,vp9_d3d11va,av1_d3d11va,mpeg2_d3d11va,h264_d3d11va2,hevc_d3d11va2,vp9_d3d11va2,av1_d3d11va2,mpeg2_d3d11va2 \
  --enable-demuxer=mov,matroska,ogg,avi,mpegts,mpegps,mpegvideo,flv,mp3,aac,flac,wav,asf,aiff,wv,ape,dts \
  --enable-parser=h264,hevc,av1,vp8,vp9,mpegvideo,mpeg4video,vc1,aac,aac_latm,opus,mpegaudio,ac3,dca,mlp,flac,vorbis \
  --enable-bsf=vp9_superframe_split,av1_frame_split,extract_extradata --enable-protocol=file \
  --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib" >/tmp/av-configure.log
grep -q '^License: LGPL version 2.1 or later' /tmp/av-configure.log || { echo "radclip-av.dll must stay LGPL 2.1"; exit 1; }
make -j"$J" >/dev/null && make install >/dev/null
cd ..
$H-gcc -shared -o "$P/radclip-av.dll" "$here/radclip-av.def" -static -static-libgcc -s -Wl,--gc-sections \
  -L"$P/lib" -lavformat -lavcodec -lswscale -lswresample -lavutil -ldav1d -lbcrypt -lole32 -luser32 -lpsapi -luuid -lm
ls -la "$P/radclip-av.dll"
