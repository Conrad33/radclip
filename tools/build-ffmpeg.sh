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

step nv-codec-headers
clone FFmpeg/nv-codec-headers nvh n12.2.72.0
make -C nvh PREFIX="$P" install >/dev/null

step x264
clone mirror/x264 x264 stable
cd x264
./configure --host=$H --cross-prefix=$H- --prefix="$P" --enable-static --disable-cli --enable-pic --disable-opencl >/dev/null
make -j$J >/dev/null && make install >/dev/null
cd ..

cat > /opt/src/toolchain.cmake <<EOF
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER $H-gcc)
set(CMAKE_CXX_COMPILER $H-g++)
set(CMAKE_RC_COMPILER $H-windres)
set(CMAKE_FIND_ROOT_PATH /usr/$H $P)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
EOF

step x265
clone videolan/x265 x265 master
# a shallow clone has no tags, so give x265 a version string for its .rc file
grep -q 'set(X265_LATEST_TAG "4.1")' x265/source/CMakeLists.txt || \
  sed -i 's|^    string(REGEX MATCHALL "(\[0-9\]+)" VERSION_LIST "\${X265_LATEST_TAG}")|    if(NOT X265_LATEST_TAG MATCHES "^[0-9]+\\\\.[0-9]+")\n        set(X265_LATEST_TAG "4.1")\n    endif()\n&|' x265/source/CMakeLists.txt
cmake -S x265/source -B x265/bw -G Ninja -DCMAKE_TOOLCHAIN_FILE=/opt/src/toolchain.cmake \
  -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_BUILD_TYPE=Release -DENABLE_SHARED=OFF -DENABLE_CLI=OFF \
  -DSTATIC_LINK_CRT=ON -DENABLE_ASSEMBLY=ON -DCMAKE_ASM_NASM_COMPILER=nasm >/dev/null
ninja -C x265/bw >/dev/null && ninja -C x265/bw install >/dev/null
# ffmpeg's pkg-config check needs the C++ runtime listed
sed -i 's/^Libs.private:.*/Libs.private: -lstdc++ -lgcc -lpthread/' "$P/lib/pkgconfig/x265.pc" || true

step SVT-AV1
clone AOMediaCodec/SVT-AV1 svt v2.3.0  # 3.x changed its API; ffmpeg 7.1 needs 2.x
cmake -S svt -B svt/bw -G Ninja -DCMAKE_TOOLCHAIN_FILE=/opt/src/toolchain.cmake \
  -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
  -DBUILD_APPS=OFF -DBUILD_DEC=OFF -DBUILD_TESTING=OFF -DCMAKE_ASM_NASM_COMPILER=nasm >/dev/null
ninja -C svt/bw >/dev/null && ninja -C svt/bw install >/dev/null

step dav1d
clone videolan/dav1d dav1d 1.5.1
cat > /opt/src/cross.txt <<EOF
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
meson setup dav1d/bw dav1d --cross-file /opt/src/cross.txt --prefix="$P" --libdir=lib \
  --buildtype=release --default-library=static -Denable_tools=false -Denable_tests=false >/dev/null
ninja -C dav1d/bw >/dev/null && ninja -C dav1d/bw install >/dev/null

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
  --enable-muxer=mp4,mov,gif,image2,null,framecrc \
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
