#!/usr/bin/env bash
# shellcheck disable=SC2329  # `try` runs the overlays' functions by name
#
# Downloads what NVIDIA, Steam and Discord ship today and puts their overlays' DLLs in a folder, for the
# test that checks RadPlayer still keeps them out (src/overlays.rs, .github/workflows/overlays.yml).
# Fails, naming the overlay, if one no longer has the DLL RadPlayer looks for, or can't be downloaded.
# RTSS is checked too, for its opt-out; its only plain download is a mirror that's often unreachable, so
# not getting it is only a warning.
# AMD's, Overwolf's, Epic's, EA's, Ubisoft's and Medal's have no plain download, so they aren't checked.
#
#   tools/overlay-dlls.sh <folder>
#
# Needs curl, jq, node and 7z, which GitHub's Windows machines have.
set -euo pipefail

out=${1:?usage: tools/overlay-dlls.sh <folder>}
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

get() { curl -sSfL --retry 5 --retry-all-errors --retry-delay 10 -A 'Mozilla/5.0' "$@"; }

problem() {
  echo "::error::$1"
  failed=1
}

# keep <overlay> <dll>: takes the DLL out of what was unpacked in $tmp/<overlay>
keep() {
  local f
  f=$(find "$tmp/$1" -iname "$2" -type f -print -quit)
  if [ -n "$f" ]; then
    cp "$f" "$out/"
    echo "$1: $2"
  else
    problem "$1 no longer has $2. Find its overlay's new DLL and add the name to BLOCKED in src/overlays.rs."
  fi
}

nvidia() {
  local url
  url=$(get https://www.nvidia.com/en-us/software/nvidia-app/ | grep -oE 'https://[^"]*/NVIDIA_app_v[0-9.]+_x64\.exe' | head -n1)
  get -o "$tmp/nvidia.exe" "$url"
  7z x -y -bso0 -bsp0 -o"$tmp/NVIDIA" "$tmp/nvidia.exe" '-ir!nvspcap64.dll'
}

steam() {
  local file
  file=$(get https://media.steampowered.com/client/steam_client_win64 | grep -oE '"bins_win(32|64)\.zip\.[0-9a-f]+"' | tr -d '"')
  [ -n "$file" ] || return 1
  for f in $file; do
    get -o "$tmp/steam.zip" "https://media.steampowered.com/client/$f"
    7z x -y -bso0 -bsp0 -o"$tmp/Steam" "$tmp/steam.zip" '-ir!GameOverlayRenderer64.dll'
  done
}

# a module is a tar packed with Brotli
discord() {
  local url
  url=$(get 'https://updates.discord.com/distributions/app/manifests/latest?channel=stable&platform=win&arch=x64' | jq -er .modules.discord_hook.full.url)
  mkdir -p "$tmp/Discord"
  get "$url" | node -e 'process.stdin.pipe(require("zlib").createBrotliDecompress()).pipe(process.stdout)' > "$tmp/discord.tar"
  7z x -y -bso0 -bsp0 -o"$tmp/Discord" "$tmp/discord.tar"
}

# RTSS isn't blocked: it stays out by itself when it finds a name in RadPlayer's exports (src/main.rs)
rtss() {
  local dir=https://api.github.com/repos/microsoft/winget-pkgs/contents/manifests/g/Guru3D/RTSS v url
  local auth=()
  [ -z "${GH_TOKEN:-}" ] || auth=(-H "Authorization: Bearer $GH_TOKEN")
  v=$(get "${auth[@]}" "$dir" | jq -r '.[] | select(.type == "dir") | .name' | sort -V | tail -n1)
  url=$(get "https://raw.githubusercontent.com/microsoft/winget-pkgs/HEAD/manifests/g/Guru3D/RTSS/$v/Guru3D.RTSS.installer.yaml" |
    tr -d '\r' | sed -n 's/^ *InstallerUrl: *//p' | head -n1)
  get -g --retry 1 -o "$tmp/rtss.zip" "$url"
  7z x -y -bso0 -bsp0 -o"$tmp/rtss-setup" "$tmp/rtss.zip"
  7z x -y -bso0 -bsp0 -o"$tmp/RTSS" "$(find "$tmp/rtss-setup" -name '*.exe' -print -quit)"
}

# each in its own shell, so one that fails doesn't stop the others being checked
# (`(…) || …` would turn `set -e` off inside)
try() {
  local ok
  set +e
  (set -e; "$1")
  ok=$?
  set -e
  [ "$ok" != 0 ] || return 0
  local what="$2 couldn't be downloaded or unpacked. If that lasts, fix $1 in tools/overlay-dlls.sh."
  if [ "$1" = rtss ]; then echo "::warning::$what"; else problem "$what"; fi
}

try nvidia NVIDIA
[ ! -d "$tmp/NVIDIA" ] || keep NVIDIA nvspcap64.dll
try steam Steam
[ ! -d "$tmp/Steam" ] || keep Steam GameOverlayRenderer64.dll
try discord Discord
[ ! -d "$tmp/Discord" ] || keep Discord DiscordHook64.dll
try rtss RTSS
if [ -d "$tmp/RTSS" ]; then
  # its setup has it as RTSSHooks64.dll.copy
  hooks=$(find "$tmp/RTSS" -iname 'RTSSHooks64.dll*' -type f -print -quit)
  if [ -n "$hooks" ] && grep -qa RTSSHooksCompatibility "$hooks"; then
    echo "RTSS: still looks for RTSSHooksCompatibility"
  else
    problem "RTSS no longer looks for RTSSHooksCompatibility, so its overlay may be back over RadPlayer."
  fi
fi

exit $failed
