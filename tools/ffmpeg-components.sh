# shellcheck shell=bash disable=SC2034,SC2054  # read by the scripts that source it; the commas are ffmpeg lists
# The FFmpeg components RadPlayer uses, for build-ffmpeg.sh: to play files (the DLL) and to export and
# make pictures (ffmpeg.exe, on the same DLL). A component left out for exports shows in the tests that
# run the built ffmpeg.exe (Build's exports job: every export, thumbnails and frame times in each
# format, and the encoders). Platform flags (target, threads) stay in build-ffmpeg.sh.
FF_COMPONENTS=(
  --enable-gpl --enable-version3 --disable-autodetect --disable-everything
  --disable-doc --disable-ffplay --disable-ffprobe --disable-network --disable-debug
  --enable-swscale --enable-swresample
  --enable-libx264 --enable-libx265 --enable-libsvtav1 --enable-libdav1d
  --enable-d3d11va --enable-hwaccel=h264_d3d11va,hevc_d3d11va,vp9_d3d11va,av1_d3d11va,mpeg2_d3d11va,h264_d3d11va2,hevc_d3d11va2,vp9_d3d11va2,av1_d3d11va2,mpeg2_d3d11va2
  --enable-ffnvcodec --enable-nvenc --enable-amf
  --enable-decoder=h264,hevc,libdav1d,vp8,vp9,mpeg1video,mpeg2video,mpeg4,prores,mjpeg,wmv1,wmv2,wmv3,vc1,aac,aac_latm,opus,mp3,mp2,ac3,eac3,dca,truehd,flac,vorbis,wmav1,wmav2,wmapro,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le,av1,theora,mp3float,mp2float,alac,wavpack,ape,pcm_u8,pcm_s16be,pcm_s24be,pcm_s32be,pcm_f32be,pcm_f64le
  --enable-demuxer=mov,matroska,avi,mpegts,mpegps,mpegvideo,flv,asf,ogg,wav,lavfi,mp3,aac,flac,aiff,wv,ape,dts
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
