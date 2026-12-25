# shellcheck shell=bash disable=SC2034  # read by the scripts that source it
# The versions of what build-encoders.sh and build-ffmpeg.sh build, in one place.
# Renovate reads the comment above each line and opens a pull request when a newer version comes out
# (see renovate.json).

# renovate: datasource=github-tags depName=FFmpeg/FFmpeg versioning=regex:^n(?<major>\d+)\.(?<minor>\d+)(\.(?<patch>\d+))?$
FFMPEG_VERSION=n9.1
# renovate: datasource=github-tags depName=videolan/dav1d
DAV1D_VERSION=1.5.5
# its API changes between major versions; ffmpeg 9.1 builds with 4.x
# renovate: datasource=github-tags depName=AOMediaCodec/SVT-AV1
SVT_AV1_VERSION=v4.3.1
# newer headers need a newer NVIDIA driver, so this only moves on purpose
# renovate: datasource=github-tags depName=FFmpeg/nv-codec-headers versioning=regex:^n(?<major>\d+)\.(?<minor>\d+)\.(?<patch>\d+)\.(?<build>\d+)$
NV_CODEC_HEADERS_VERSION=n12.2.72.0
# the AMD encoders' headers (the runtime ships with AMD's driver)
# renovate: datasource=github-tags depName=GPUOpen-LibrariesAndSDKs/AMF
AMF_VERSION=v1.5.3
# commits, not tags: x264 has no releases, and x265's master is ahead of its last one
# renovate: datasource=git-refs depName=mirror/x264 packageName=https://github.com/mirror/x264 branch=stable
X264_COMMIT=31e19f92f00c7003fa115047ce50978bc98c3a0d
# renovate: datasource=git-refs depName=videolan/x265 packageName=https://github.com/videolan/x265 branch=master
X265_COMMIT=419182243fb2e2dfbe91dfc45a51778cf704f849
