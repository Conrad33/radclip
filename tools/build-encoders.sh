#!/bin/bash
# Cross-compiles what FFmpeg is built with for Windows x64: x264, x265, SVT-AV1, dav1d and the graphics
# card encoders' headers, into /opt/w64. build-ffmpeg.sh runs it first. On its own because CI keeps
# the result until this script or a version it uses changes, so other FFmpeg changes skip it.
set -euo pipefail
here="$(dirname "$(readlink -f "$0")")"
# shellcheck source=tools/versions.sh
. "$here/versions.sh"
P=/opt/w64
H=x86_64-w64-mingw32
J=$(nproc)
mkdir -p "$P" /opt/src
cd /opt/src
export PKG_CONFIG_PATH="$P/lib/pkgconfig"
export PKG_CONFIG_LIBDIR="$P/lib/pkgconfig"
# CMake 4 refuses projects that ask for a version before 3.5, as some bundled ones still do
export CMAKE_POLICY_VERSION_MINIMUM=3.5

clone() { # repo dir tag
  [ -d "$2" ] || git clone -q --depth 1 --branch "$3" "https://github.com/$1" "$2"
}
clone_commit() { # repo dir commit
  [ -d "$2" ] && return
  git init -q "$2"
  git -C "$2" remote add origin "https://github.com/$1"
  git -C "$2" fetch -q --depth 1 origin "$3"
  git -C "$2" checkout -q FETCH_HEAD
}
step() { echo; echo "=== $* ($(date +%T))"; }

step nv-codec-headers
clone FFmpeg/nv-codec-headers nvh "$NV_CODEC_HEADERS_VERSION"
make -C nvh PREFIX="$P" install >/dev/null

step AMF-headers
if [ ! -d AMF ]; then
  git clone -q --filter=blob:none --sparse https://github.com/GPUOpen-LibrariesAndSDKs/AMF AMF
  git -C AMF sparse-checkout set amf/public/include
  git -C AMF checkout -q "$AMF_VERSION"
fi
mkdir -p "$P/include/AMF" && cp -R AMF/amf/public/include/* "$P/include/AMF/"

step x264
clone_commit mirror/x264 x264 "$X264_COMMIT"
cd x264
./configure --host=$H --cross-prefix=$H- --prefix="$P" --enable-static --disable-cli --enable-pic --disable-opencl >/dev/null
make -j"$J" >/dev/null && make install >/dev/null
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
clone_commit videolan/x265 x265 "$X265_COMMIT"
# a shallow clone has no tags, so give x265 a version string for its .rc file
# shellcheck disable=SC2016  # the ${...} is CMake's, not the shell's
grep -q 'set(X265_LATEST_TAG "4.1")' x265/source/CMakeLists.txt || \
  sed -i 's|^    string(REGEX MATCHALL "(\[0-9\]+)" VERSION_LIST "\${X265_LATEST_TAG}")|    if(NOT X265_LATEST_TAG MATCHES "^[0-9]+\\\\.[0-9]+")\n        set(X265_LATEST_TAG "4.1")\n    endif()\n&|' x265/source/CMakeLists.txt
# CMake 4 dropped the OLD behaviour x265 asks for in two policies; the build flags come out the same with NEW
sed -i -E 's/cmake_policy\(SET (CMP0025|CMP0054) OLD\)/cmake_policy(SET \1 NEW)/' x265/source/CMakeLists.txt
cmake -S x265/source -B x265/bw -G Ninja -DCMAKE_TOOLCHAIN_FILE=/opt/src/toolchain.cmake \
  -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_BUILD_TYPE=Release -DENABLE_SHARED=OFF -DENABLE_CLI=OFF \
  -DSTATIC_LINK_CRT=ON -DENABLE_ASSEMBLY=ON -DCMAKE_ASM_NASM_COMPILER=nasm >/dev/null
ninja -C x265/bw >/dev/null && ninja -C x265/bw install >/dev/null
# ffmpeg's pkg-config check needs the C++ runtime listed
sed -i 's/^Libs.private:.*/Libs.private: -lstdc++ -lgcc -lpthread/' "$P/lib/pkgconfig/x265.pc" || true

step SVT-AV1
clone AOMediaCodec/SVT-AV1 svt "$SVT_AV1_VERSION"
cmake -S svt -B svt/bw -G Ninja -DCMAKE_TOOLCHAIN_FILE=/opt/src/toolchain.cmake \
  -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
  -DBUILD_APPS=OFF -DBUILD_DEC=OFF -DBUILD_TESTING=OFF -DCMAKE_ASM_NASM_COMPILER=nasm >/dev/null
ninja -C svt/bw >/dev/null && ninja -C svt/bw install >/dev/null

step dav1d
clone videolan/dav1d dav1d "$DAV1D_VERSION"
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

# the builds' leftovers would only make CI's cache bigger; the sources stay, to be published
rm -rf x265/bw svt/bw dav1d/bw
git -C x264 clean -fdxq
touch "$P/encoders-built"
