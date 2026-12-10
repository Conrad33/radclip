# shellcheck shell=bash disable=SC2034  # read by the scripts that source it
# The versions of what build-av.sh and build-ffmpeg.sh build, in one place. Renovate
# reads the comment above each line and opens a pull request when a newer version comes out (see
# renovate.json). x264 and x265 follow their stable branches, and AMF_COMMIT is in ffmpeg-components.sh.

# renovate: datasource=github-tags depName=FFmpeg/FFmpeg versioning=regex:^n(?<major>\d+)\.(?<minor>\d+)(\.(?<patch>\d+))?$
FFMPEG_VERSION=n9.1
# renovate: datasource=github-tags depName=videolan/dav1d
DAV1D_VERSION=1.5.5
# Netflix's VMAF, which Auto uses to compare an export's sizes
# renovate: datasource=github-tags depName=Netflix/vmaf
VMAF_VERSION=v3.2.1
# its API changes between major versions; ffmpeg 9.1 builds with 4.x
# renovate: datasource=github-tags depName=AOMediaCodec/SVT-AV1
SVT_AV1_VERSION=v4.3.1
# newer headers need a newer NVIDIA driver, so this only moves on purpose
# renovate: datasource=github-tags depName=FFmpeg/nv-codec-headers versioning=regex:^n(?<major>\d+)\.(?<minor>\d+)\.(?<patch>\d+)\.(?<build>\d+)$
NV_CODEC_HEADERS_VERSION=n12.2.72.0
