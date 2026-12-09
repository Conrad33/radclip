# shellcheck shell=bash disable=SC2034  # read by the scripts that source it
# The versions of what build-av.sh, build-ffmpeg.sh and check-ffmpeg.sh build, in one place. Renovate
# reads the comment above each line and opens a pull request when a newer version comes out (see
# renovate.json). x264 and x265 follow their stable branches, and AMF_COMMIT is in ffmpeg-components.sh.

# renovate: datasource=github-tags depName=FFmpeg/FFmpeg versioning=regex:^n(?<major>\d+)\.(?<minor>\d+)(\.(?<patch>\d+))?$
FFMPEG_VERSION=n7.1.6
# renovate: datasource=github-tags depName=videolan/dav1d
DAV1D_VERSION=1.5.1
# 3.x changed its API; ffmpeg 7.1 needs 2.x
# renovate: datasource=github-tags depName=AOMediaCodec/SVT-AV1
SVT_AV1_VERSION=v2.3.0
# newer headers need a newer NVIDIA driver, so this stays where ffmpeg 7.1 put it
# renovate: datasource=github-tags depName=FFmpeg/nv-codec-headers versioning=regex:^n(?<major>\d+)\.(?<minor>\d+)\.(?<patch>\d+)\.(?<build>\d+)$
NV_CODEC_HEADERS_VERSION=n12.2.72.0
