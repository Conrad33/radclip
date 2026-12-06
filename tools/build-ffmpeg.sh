#!/bin/bash
# Cross-compiles a trimmed static ffmpeg.exe for Windows x64.
set -euo pipefail
P=/opt/w64
H=x86_64-w64-mingw32
J=$(nproc)
mkdir -p "$P" /opt/src
cd /opt/src
export PKG_CONFIG_PATH="$P/lib/pkgconfig"
export PKG_CONFIG_LIBDIR="$P/lib/pkgconfig"

clone() { # repo dir [branch]
  [ -d "$2" ] || git clone -q --depth 1 ${3:+--branch "$3"} "https://github.com/$1" "$2"
}
step() { echo; echo "=== $* ($(date +%T))"; }

step ffmpeg
clone FFmpeg/FFmpeg ffmpeg n7.1.1
cd ffmpeg
./configure --prefix="$P/ff" --arch=x86_64 --target-os=mingw32 --cross-prefix=$H- \
  --pkg-config=pkg-config --pkg-config-flags=--static \
  --enable-gpl --enable-version3 --disable-autodetect --disable-everything \
  --disable-doc --disable-ffplay --disable-ffprobe --disable-network --disable-debug \
  --enable-w32threads --enable-swscale --enable-swresample \
  --enable-libx264 --enable-libx265 --enable-libsvtav1 --enable-libdav1d \
  --enable-ffnvcodec --enable-nvenc \
  --enable-decoder=h264,hevc,libdav1d,vp8,vp9,mpeg4,prores,mjpeg,aac,aac_latm,opus,mp3,ac3,eac3,flac,vorbis,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le \
  --enable-demuxer=mov,matroska,avi,mpegts,flv,ogg,wav,lavfi \
  --enable-muxer=mp4,mov,gif,image2,null \
  --enable-encoder=libx264,libx265,libsvtav1,h264_nvenc,hevc_nvenc,av1_nvenc,aac,gif,mjpeg,wrapped_avframe \
  --enable-parser=h264,hevc,av1,vp8,vp9,mpeg4video,aac,aac_latm,opus,mpegaudio,ac3,flac,vorbis \
  --enable-bsfs \
  --enable-protocol=file,pipe \
  --enable-indev=lavfi \
  --enable-filter=scale,fps,format,split,palettegen,paletteuse,amix,aresample,aformat,amerge,pan,volume,null,anull,copy,setpts,asetpts,trim,atrim,color,anullsrc,aevalsrc,tile,thumbnail,showinfo,nullsink \
  --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib -static" \
  --extra-libs="-lstdc++ -lpthread" >/tmp/ff-configure.log
make -j$J >/dev/null && make install >/dev/null
$H-strip "$P/ff/bin/ffmpeg.exe"
ls -la "$P/ff/bin/ffmpeg.exe"
echo BUILD-OK
