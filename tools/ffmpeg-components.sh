# shellcheck shell=bash disable=SC2034,SC2054  # read by the scripts that source it; the commas are ffmpeg lists
# The ffmpeg components RadClip uses, for build-ffmpeg.sh. A component left out shows in the tests that
# run the built ffmpeg.exe (Build's exports job: every export, thumbnails and frame times in each
# format, and the encoders). Platform flags (target, threads) stay in build-ffmpeg.sh.
FF_COMPONENTS=(
  --enable-gpl --enable-version3 --disable-autodetect --disable-everything
  --disable-doc --disable-ffplay --disable-ffprobe --disable-network --disable-debug
  --enable-swscale --enable-swresample
  --enable-libx264 --enable-libx265 --enable-libsvtav1 --enable-libdav1d
  --enable-ffnvcodec --enable-nvenc --enable-amf
  --enable-decoder=h264,hevc,libdav1d,vp8,vp9,mpeg1video,mpeg2video,mpeg4,prores,mjpeg,wmv1,wmv2,wmv3,vc1,aac,aac_latm,opus,mp3,mp2,ac3,eac3,dca,truehd,flac,vorbis,wmav1,wmav2,wmapro,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le
  --enable-demuxer=mov,matroska,avi,mpegts,mpegps,mpegvideo,flv,asf,ogg,wav,lavfi
  --enable-muxer=mp4,mov,gif,image2,null,framecrc
  --enable-encoder=libx264,libx265,libsvtav1,h264_nvenc,hevc_nvenc,av1_nvenc,h264_amf,hevc_amf,av1_amf,aac,gif,mjpeg,wrapped_avframe
  --enable-parser=h264,hevc,av1,vp8,vp9,mpegvideo,mpeg4video,vc1,aac,aac_latm,opus,mpegaudio,ac3,dca,mlp,flac,vorbis
  --enable-bsfs
  --enable-protocol=file,pipe
  --enable-indev=lavfi
  --enable-filter=scale,fps,format,split,concat,palettegen,paletteuse,amix,aresample,aformat,amerge,pan,volume,null,anull,copy,setpts,asetpts,trim,atrim,color,anullsrc,aevalsrc,tile,thumbnail,showinfo,nullsink
)
# where the AMD encoder headers come from (header-only; the runtime ships with AMD's driver)
AMF_COMMIT=57ee0cfb0e1a08d9041f77435653794c1b012be0
