#!/bin/bash
# Remakes src/avsys.rs from the FFmpeg headers that build-ffmpeg.sh installs (needs bindgen and libclang).
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")/.."
h=$(mktemp --suffix=.h)
printf '#include <%s>\n' libavformat/avformat.h libavcodec/avcodec.h libavutil/hwcontext.h libavutil/display.h \
  libavutil/mastering_display_metadata.h libswresample/swresample.h libswscale/swscale.h > "$h"
f=$(awk '/EXPORTS/{f=1;next} f{print $1}' tools/radclip-av.def | paste -sd'|')
{
  echo '//! FFmpeg 9.1 declarations for radclip-av.dll, made by bindgen from the headers tools/build-ffmpeg.sh installs.'
  echo '//! Only what radclip-av.def exports is declared. Regenerate with tools/av-bindings.sh.'
  echo '#![allow(warnings, clippy::all, clippy::pedantic)]'
  bindgen "$h" --allowlist-function "$f" --allowlist-type 'AVHWDeviceContext|SwsFlags' \
    --allowlist-var 'AV_PKT_FLAG_KEY|AV_DISPOSITION_DEFAULT|AV_DISPOSITION_FORCED|AV_DISPOSITION_ATTACHED_PIC|AVSEEK_FLAG_BACKWARD|AVSEEK_FLAG_BYTE|FF_THREAD_.*|SWS_POINT|SWS_BILINEAR|AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX|AV_LOG_ERROR|AV_LOG_QUIET|SWS_CS_.*' \
    --no-layout-tests --no-doc-comments --default-enum-style consts --no-prepend-enum-name \
    --opaque-type 'FILE|_iobuf|AVCodecInternal' --use-core -- \
    --target=x86_64-w64-mingw32 -I/opt/w64/ff/include -I/usr/x86_64-w64-mingw32/include |
    sed -E 's/^((unsafe )?extern "C" \{)/#[link(name = "radclip-av", kind = "raw-dylib")]\n\1/'
} > src/avsys.rs
rm -f "$h"
