#!/bin/bash
# Makes the clips in test/media/formats: one short video in each container and codec RadPlayer has to
# read (thumbnails, the seek-bar previews, frame times), for the ffmpeg tests in thumbs.rs and
# frames.rs, and one audio file in each format it plays, for engine.rs and probe.rs. Needs a full ffmpeg (not RadPlayer's trimmed one), mkvmerge, and Monkey's Audio's `mac` on PATH. Silent: the audio tracks are
# empty, so the tests never make a sound. Run it again only to add a format.
set -euo pipefail
out="$(dirname "$(readlink -f "$0")")/../test/media/formats"
mkdir -p "$out"
v=(-f lavfi -i testsrc2=s=160x90:r=30:d=2)
a=(-f lavfi -i anullsrc=r=48000:cl=stereo)
mk() { ffmpeg -hide_banner -loglevel error -y "${v[@]}" "${a[@]}" -t 2 "$@"; }
g=(-g 30)  # a keyframe every second, like OBS and NVIDIA recordings
# OBS / ShadowPlay style: H.264 and two AAC tracks in MP4
ffmpeg -hide_banner -loglevel error -y "${v[@]}" "${a[@]}" "${a[@]}" -t 2 -map 0 -map 1 -map 2 \
  -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a aac -b:a 32k "$out/h264.mp4"
# fragmented MP4 (OBS's "hybrid MP4")
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a aac -b:a 32k -movflags frag_keyframe+empty_moov "$out/frag.mp4"
mk -c:v libx265 -preset ultrafast -crf 40 -x265-params log-level=error:keyint=30 -tag:v hvc1 -c:a aac -b:a 32k "$out/hevc.mp4"
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a libopus -b:a 32k "$out/opus.mkv"
mk -c:v libsvtav1 -preset 12 -crf 55 "${g[@]}" -c:a libopus -b:a 32k "$out/av1.mkv"
mk -c:v libvpx-vp9 -deadline realtime -cpu-used 8 -crf 50 -b:v 0 "${g[@]}" -c:a libopus -b:a 32k "$out/vp9.webm"
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a ac3 -b:a 64k -f mpegts "$out/ts.ts"
mk -c:v mpeg4 -q:v 20 "${g[@]}" -c:a libmp3lame -b:a 32k "$out/mpeg4.avi"
mk -c:v prores_ks -profile:v 0 -c:a pcm_s16le -ar 8000 "$out/prores.mov"
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a flac "$out/flac.mkv"
# Blu-ray and camcorder (192-byte packets), Flash, and phone containers
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a aac -b:a 32k -f mpegts -mpegts_m2ts_mode 1 "$out/m2ts.m2ts"
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a aac -b:a 32k "$out/flv.flv"
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a aac -b:a 32k "$out/3gp.3gp"
# MPEG-1 and DVD (MPEG-2 program streams), and Windows Media
mk -c:v mpeg1video -q:v 20 "${g[@]}" -c:a mp2 -b:a 64k -f mpeg "$out/mpeg1.mpg"
mk -c:v mpeg2video -q:v 20 "${g[@]}" -c:a ac3 -b:a 64k -f vob "$out/mpeg2.vob"
mk -c:v wmv2 -q:v 20 "${g[@]}" -c:a wmav2 -b:a 32k "$out/wmv.wmv"
# movie sound: DTS and TrueHD, in MKV
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a dca -strict -2 -b:a 320k "$out/dts.mkv"
mk -c:v libx264 -preset ultrafast -crf 40 "${g[@]}" -c:a truehd -strict -2 "$out/truehd.mkv"
# audio files: one in each format RadPlayer plays, two of them with a cover (album art)
s=(-f lavfi -t 2 -i anullsrc=r=44100:cl=stereo)
au() { ffmpeg -hide_banner -loglevel error -y "${s[@]}" "$@"; }
pic="$(mktemp -d)"
ffmpeg -hide_banner -loglevel error -y -f lavfi -i testsrc2=s=64x64 -frames:v 1 "$pic/cover.jpg" -frames:v 1 "$pic/cover.png"
cover() { au -i "$pic/$1" -map 0:a -map 1:v -disposition:v attached_pic "${@:2}"; }
cover cover.jpg -c:v copy -c:a libmp3lame -b:a 32k -id3v2_version 3 "$out/mp3.mp3"
cover cover.png -c:v copy -c:a flac "$out/flac.flac"
rm -r "$pic"
au -c:a aac -b:a 32k "$out/aac.m4a"
au -c:a pcm_s16le -ar 8000 "$out/pcm.wav"
au -c:a pcm_s16be -ar 8000 "$out/pcm.aiff"
au -c:a libvorbis -q:a 0 "$out/vorbis.ogg"
au -c:a libopus -b:a 16k "$out/opus.opus"
au -c:a wmav2 -b:a 32k "$out/wma.wma"
au -c:a wavpack "$out/wavpack.wv"
ffmpeg -hide_banner -loglevel error -y -f lavfi -t 2 -i anullsrc=r=48000:cl=stereo -c:a dca -strict -2 -b:a 320k "$out/dts.dts"
# FFmpeg can't write Monkey's Audio: its own encoder, `mac` (built from the SDK at
# monkeysaudio.com), makes it from a WAV
wav="$(mktemp -d)"
au -c:a pcm_s16le "$wav/silence.wav"
mac "$wav/silence.wav" "$out/ape.ape" -c2000
rm -r "$wav"
ls -la "$out"

# For the graphics card test in av.rs: the clips above are too small for cards to decode, so these
# are steps.mp4 (320x180) in the codecs that had no clip that size. RadPlayer's ffmpeg.exe can make them.
m="$out/.."
ffmpeg -hide_banner -loglevel error -y -i "$m/steps.mp4" -an -c:v libx265 -preset ultrafast -crf 35 \
  -x265-params log-level=error:keyint=30 -tag:v hvc1 "$m/steps-hevc.mp4"
ffmpeg -hide_banner -loglevel error -y -i "$m/steps.mp4" -an -c:v libsvtav1 -preset 12 -crf 50 -g 30 \
  "$m/steps-av1.mp4"

# For the seek test in engine.rs: steps.mp4 in containers with no index of keyframes, where a seek
# has to look back for one, with a silent track in place of its sound
steps() { ffmpeg -hide_banner -loglevel error -y -i "$m/steps.mp4" -f lavfi -i anullsrc=r=48000:cl=stereo \
  -map 0:v -map 1:a -shortest "$@"; }
steps -c:v copy -c:a aac -b:a 32k "$m/steps.ts"
steps -c:v copy -c:a aac -b:a 32k -f mpegts -mpegts_m2ts_mode 1 "$m/steps.m2ts"
steps -c:v mpeg2video -q:v 10 -g 60 -c:a mp2 -b:a 64k -f vob "$m/steps.vob"

# For the subtitle tests (subs.rs, engine.rs, ui/tests.rs), a video with subtitles inside as MKV and
# MP4, and one with SubRip and WebVTT files beside it. mkvmerge packs one track with zlib, as some MKV
# files have it, which ffmpeg can't write.
subs="$m/subs"
mkdir -p "$subs"
printf '1\n00:00:00,500 --> 00:00:01,500\n<i>First</i> line\nSecond line\n\n2\n00:00:02,000 --> 00:00:03,500\nFish &amp; chips\n' >"$subs/beside.en.srt"
printf 'WEBVTT\n\nNOTE a comment\n\n00:00.500 --> 00:01.500 line:90%%\n<v Ann>Première ligne\n\n00:02.000 --> 00:03.500\nDeuxième ligne\n' >"$subs/beside.fr.vtt"
ffmpeg -hide_banner -loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=4 -c:v libx264 -preset ultrafast -crf 40 -g 30 "$subs/beside.mp4"
ffmpeg -hide_banner -loglevel error -y -i "$subs/beside.mp4" -i "$subs/beside.en.srt" -i "$subs/beside.fr.vtt" -map 0 -map 1 -map 2 \
  -c:v copy -c:s mov_text -metadata:s:s:0 language=eng -metadata:s:s:1 language=fra "$subs/inside.mp4"
ass="$(mktemp -d)"
ffmpeg -hide_banner -loglevel error -y -i "$subs/beside.fr.vtt" "$ass/fr.ass"
mkvmerge -q -o "$subs/inside.mkv" "$subs/beside.mp4" --language 0:en --track-name 0:SDH --compression 0:zlib "$subs/beside.en.srt" \
  --language 0:fr --default-track-flag 0:no "$ass/fr.ass"
rm -r "$ass"
