# shellcheck shell=bash disable=SC2034,SC2054  # read by the scripts that source it; the commas are ffmpeg lists
# The ffmpeg components RadClip uses. Shared by build-ffmpeg.sh (the Windows build that ships) and
# check-ffmpeg.sh (a Linux build with the same components that runs every command RadClip uses), so
# the two can't drift apart. Platform flags (target, threads) stay in each script.
FF_COMPONENTS=(
  --enable-gpl --enable-version3 --disable-autodetect --disable-everything
  --disable-doc --disable-ffplay --disable-ffprobe --disable-network --disable-debug
  --enable-swscale --enable-swresample
  --enable-libx264 --enable-libx265 --enable-libsvtav1 --enable-libdav1d
  --enable-ffnvcodec --enable-nvenc --enable-amf
  --enable-decoder=h264,hevc,libdav1d,vp8,vp9,mpeg4,prores,mjpeg,aac,aac_latm,opus,mp3,ac3,eac3,flac,vorbis,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le
  --enable-demuxer=mov,matroska,avi,mpegts,flv,ogg,wav,lavfi
  --enable-muxer=mp4,mov,gif,image2,null,framecrc
  --enable-encoder=libx264,libx265,libsvtav1,h264_nvenc,hevc_nvenc,av1_nvenc,h264_amf,hevc_amf,av1_amf,aac,gif,mjpeg,wrapped_avframe
  --enable-parser=h264,hevc,av1,vp8,vp9,mpeg4video,aac,aac_latm,opus,mpegaudio,ac3,flac,vorbis
  --enable-bsfs
  --enable-protocol=file,pipe
  --enable-indev=lavfi
  --enable-filter=scale,fps,format,split,palettegen,paletteuse,amix,aresample,aformat,amerge,pan,volume,null,anull,copy,setpts,asetpts,trim,atrim,color,anullsrc,aevalsrc,tile,thumbnail,showinfo,nullsink
)
# the graphics-card encoders, which need the card to run: the check only confirms they're built in
FF_HW_ENCODERS=(h264_nvenc hevc_nvenc av1_nvenc h264_amf hevc_amf av1_amf)
# where the AMD encoder headers come from (header-only; the runtime ships with AMD's driver)
AMF_COMMIT=57ee0cfb0e1a08d9041f77435653794c1b012be0
