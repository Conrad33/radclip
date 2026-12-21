# shellcheck shell=bash disable=SC2034,SC2054  # read by the scripts that source it; the commas are ffmpeg lists
# The ffmpeg components RadClip uses, for build-ffmpeg.sh. A component left out shows in the tests that
# run the built ffmpeg.exe (Build's exports job: every export, thumbnails and frame times in each
# format, sound clips from each audio format, and the encoders). Platform flags (target, threads) stay in build-ffmpeg.sh.
FF_COMPONENTS=(
  --enable-gpl --enable-version3 --disable-autodetect --disable-everything
  --disable-doc --disable-ffplay --disable-ffprobe --disable-network --disable-debug
  --enable-swscale --enable-swresample
  --enable-libx264 --enable-libx265 --enable-libsvtav1 --enable-libdav1d --enable-libmp3lame
  --enable-ffnvcodec --enable-nvenc --enable-amf
  --enable-decoder=h264,hevc,libdav1d,vp8,vp9,mpeg4,prores,mjpeg,aac,aac_latm,opus,mp3,ac3,eac3,flac,alac,vorbis,wmav1,wmav2,wmapro,pcm_u8,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_s32be,pcm_f32le,pcm_f32be,pcm_f64le
  --enable-demuxer=mov,matroska,avi,mpegts,flv,ogg,wav,mp3,aac,flac,asf,aiff,lavfi
  --enable-muxer=mp4,mov,ipod,matroska,mp3,gif,image2,null,framecrc
  --enable-encoder=libx264,libx265,libsvtav1,h264_nvenc,hevc_nvenc,av1_nvenc,h264_amf,hevc_amf,av1_amf,aac,libmp3lame,gif,mjpeg,wrapped_avframe
  --enable-parser=h264,hevc,av1,vp8,vp9,mpeg4video,aac,aac_latm,opus,mpegaudio,ac3,flac,vorbis
  --enable-bsfs
  --enable-protocol=file,pipe
  --enable-indev=lavfi
  --enable-filter=scale,fps,format,split,concat,palettegen,paletteuse,amix,aresample,aformat,amerge,pan,volume,null,anull,copy,setpts,asetpts,trim,atrim,color,anullsrc,aevalsrc,tile,thumbnail,showinfo,nullsink
)
# where the AMD encoder headers come from (header-only; the runtime ships with AMD's driver)
AMF_COMMIT=57ee0cfb0e1a08d9041f77435653794c1b012be0
# the MP3 encoder (LGPL); 3.100 (2017) is its latest release, published on SourceForge, which Renovate doesn't watch
LAME_VERSION=3.100
LAME_SHA256=ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e
