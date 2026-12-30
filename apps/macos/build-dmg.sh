#!/usr/bin/env bash
# Builds a DMG from server bundles matching HEAD. With no arguments, download them with gh.
# Usage: build-dmg.sh [--server-bundle-arm64 <path> [--server-bundle-x86_64 <path>]]
# Output: OrbitBot-<version>-<Mac arch>.dmg in apps/macos/target or CARGO_TARGET_DIR.
# On Apple silicon the app also carries the server that runs straight on the Mac (build-server.sh),
# built here from the same commit. An Intel DMG goes without.
#
# Signing decides whether macOS keeps the app's permissions (Screen Recording, Accessibility, Full
# Disk Access, microphone) after an update: it stores them for "dev.orbitbot.Orbit + certificate".
# - Default: sign-local.sh, which makes its own self-signed certificate once and reuses it.
# - ORBITBOT_SIGNING_IDENTITY: name or SHA-1 of another code-signing certificate, from the login
#   keychain or from ORBITBOT_SIGNING_KEYCHAIN. Use the same one for every release.
# - ORBITBOT_SKIP_SIGNING=1: ad-hoc only. Each such build is new to macOS; all permissions reset.
set -euo pipefail

usage() {
  echo 'Usage: build-dmg.sh [--server-bundle-arm64 <path> [--server-bundle-x86_64 <path>]]' >&2
  exit 2
}

arm64=
x86_64=
while (($#)); do
  [[ $# -ge 2 && -f $2 ]] || usage
  case $2 in
    /*) path=$2 ;;
    *) path=$PWD/$2 ;;
  esac
  case $1 in
    --server-bundle-arm64) [[ -z $arm64 ]] || usage; arm64=$path ;;
    --server-bundle-x86_64) [[ -z $x86_64 ]] || usage; x86_64=$path ;;
    *) usage ;;
  esac
  shift 2
done
[[ -n $arm64 || -z $x86_64 ]] || usage

dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
cd "$dir"
target=${CARGO_TARGET_DIR:-$dir/target}
[[ -z $(git status --porcelain) ]] || { echo 'Commit your changes first: the DMG must match one commit.' >&2; exit 1; }
commit=$(git rev-parse HEAD)
stage=$(mktemp -d)
mount=$stage/mount
cleanup() {
  hdiutil detach -quiet -force "$mount" 2>/dev/null || true
  rm -rf -- "$stage"
}
trap cleanup EXIT
if [[ -z $arm64 ]]; then
  for workflow in server-bundles.yml release.yml; do
    run=$(gh run list --workflow "$workflow" --commit "$commit" --status success --limit 1 --json databaseId --jq '.[0].databaseId // empty')
    [[ -z $run ]] || break
  done
  [[ -n $run ]] || { echo "No finished server bundles for $commit. Push a v* tag or start the Server bundles workflow." >&2; exit 1; }
  gh run download "$run" --pattern 'orbitbot-server-linux-*' --dir "$stage/bundles"
  arm64=$stage/bundles/orbitbot-server-linux-aarch64/orbitbot-server-linux-aarch64.tar.gz
  x86_64=$stage/bundles/orbitbot-server-linux-x86_64/orbitbot-server-linux-x86_64.tar.gz
fi

# Nothing of the build computer or of the maintainer's own notes goes out. The Cua driver is
# somebody else's release build and keeps its own paths.
check_private() {
  local found
  found=$(find "$1" -name SOURCES.md
    LC_ALL=C grep -rlaE --exclude=cua-driver '/(home|Users)/[^/]+/\.(cargo|rustup)/' "$1" || true)
  [[ -z $found ]] || { printf 'Private build data, rebuild from the public repository:\n%s\n' "$found" >&2; exit 1; }
}

mkdir -p resources
install_bundle() {
  local archive=$1 dest=resources/orbitbot-server-linux-$2.tar.gz built
  built=$(tar -xzOf "$archive" orbitbot/VERSION)
  [[ $built =~ ^[0-9a-f]{4,40}$ && $commit == "$built"* ]] || { echo "$archive was built from '$built', not $commit" >&2; exit 1; }
  mkdir "$stage/$2"
  tar -xzf "$archive" -C "$stage/$2"
  check_private "$stage/$2"
  [[ $archive -ef $dest ]] || install -m 0644 "$archive" "$dest"
}
install_bundle "$arm64" aarch64
set -- --bundles app
if [[ -n $x86_64 ]]; then
  install_bundle "$x86_64" x86_64
fi
mac_server=
if [[ $(uname -m) == arm64 ]]; then
  ./build-server.sh
  mac_server=resources/server
  [[ $(<"$mac_server/VERSION") == "$commit" ]] || { echo "$mac_server was not built from $commit" >&2; exit 1; }
  check_private "$mac_server"
fi
# Our licence and the texts of everything in the app and in the server bundles, next to those of Cua
# Driver in the app bundle (Contents/Resources/licenses).
python3 -I ../../share/release/third-party-notices.py --check
licences=(licenses/LICENSE licenses/NOTICE licenses/THIRD-PARTY-NOTICES licenses/rust-standard-library.html)
install -m 0644 ../../LICENSE ../../NOTICE ../../THIRD-PARTY-NOTICES licenses/
install -m 0644 "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" licenses/rust-standard-library.html
# Add them and the Mac server to Tauri's resource list for this build only; an ARM-only build also
# leaves out an old Intel archive.
config=$(python3 -I -c '
import json, sys
with open("tauri.conf.json") as config:
    resources = json.load(config)["bundle"]["resources"]
if not sys.argv[1]:
    resources.remove("resources/orbitbot-server-linux-x86_64.tar.gz")
resources += sys.argv[2:]
print(json.dumps({"bundle": {"resources": resources}}))' "$x86_64" "${licences[@]}" ${mac_server:+"$mac_server"})
set -- "$@" --config "$config"
./fetch-cua-driver.sh
# Panic messages name source files: without this the app carries the builder's home folder. The speech models' C and
# C++ code names its files as well.
CFLAGS_aarch64_apple_darwin=-ffile-prefix-map=$HOME=/build CXXFLAGS_aarch64_apple_darwin=-ffile-prefix-map=$HOME=/build \
  CARGO_ENCODED_RUSTFLAGS=--remap-path-prefix=$HOME=/build$'\x1f'--remap-path-prefix=${dir%/apps/macos}=/build/orbitbot \
  cargo tauri build "$@" -- --locked
app=$target/release/bundle/macos/OrbitBot.app
check_private "$app"
app_server=Contents/Resources/resources/server
if [[ -n $mac_server ]]; then
  diff -r "$mac_server" "$app/$app_server"
else
  [[ ! -e $app/$app_server ]] || { echo 'Unexpected Mac server in an Intel app' >&2; exit 1; }
fi
if [[ ${ORBITBOT_SKIP_SIGNING:-0} != 1 ]]; then
  if [[ -n ${ORBITBOT_SIGNING_IDENTITY:-} ]]; then
    keychain=()
    [[ -z ${ORBITBOT_SIGNING_KEYCHAIN:-} ]] || keychain=(--keychain "$ORBITBOT_SIGNING_KEYCHAIN")
    ./sign-server.sh "$app" --sign "$ORBITBOT_SIGNING_IDENTITY" ${keychain[@]+"${keychain[@]}"}
    codesign --force --sign "$ORBITBOT_SIGNING_IDENTITY" ${keychain[@]+"${keychain[@]}"} \
      --timestamp=none --identifier dev.orbitbot.Orbit --options runtime \
      --entitlements "$dir/Entitlements.plist" "$app"
    info=$(codesign -d --verbose=1 "$app" 2>&1)
    grep -qE '^CodeDirectory .*flags=0x[0-9a-f]+\(([a-z-]+,)*runtime(,[a-z-]+)*\)' <<< "$info" ||
      { echo "The app is signed without the hardened runtime" >&2; exit 1; }
    # A certificate in the requirement keeps the permissions; a bare hash would change every build.
    requirement=$(codesign -d -r- "$app" 2>&1 | sed -n 's/^designated => //p')
    [[ $requirement == *'identifier "dev.orbitbot.Orbit"'*'certificate leaf'* ]] ||
      { echo "Signature requirement names no certificate: $requirement" >&2; exit 1; }
  else
    ./sign-local.sh "$app"
  fi
else
  echo 'Warning: ORBITBOT_SKIP_SIGNING=1 leaves the app ad-hoc signed. macOS treats every such build as a new app: Screen Recording, Accessibility, Full Disk Access and the microphone must be allowed again after each update.' >&2
fi

version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
dmg=$target/OrbitBot-$version-$(uname -m).dmg
mkdir "$stage/dmg"
ditto "$app" "$stage/dmg/OrbitBot.app"
ln -s /Applications "$stage/dmg/Applications"
hdiutil create -quiet -ov -volname OrbitBot -srcfolder "$stage/dmg" -format UDZO "$dmg"

mkdir "$mount"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$dmg"
if [[ ${ORBITBOT_SKIP_SIGNING:-0} != 1 ]]; then
  codesign --verify --deep --strict "$mount/OrbitBot.app"
fi
if [[ -n $mac_server ]]; then
  # The server in the DMG is the one built above plus the signature (hardened runtime, no
  # entitlements), and it starts from there.
  diff -r "$app/$app_server" "$mount/OrbitBot.app/$app_server"
  ./sign-server.sh "$mount/OrbitBot.app" --check
  "$mount/OrbitBot.app/$app_server/botctl" help > /dev/null
  ./check-server.sh "$mount/OrbitBot.app/$app_server"
fi
resources="$mount/OrbitBot.app/Contents/Resources/resources"
for licence in "${licences[@]}" licenses/cua-driver-LICENSE.md licenses/cua-driver-THIRD-PARTY.txt; do
  cmp "$licence" "$mount/OrbitBot.app/Contents/Resources/$licence"
done
cmp "$arm64" "$resources/orbitbot-server-linux-aarch64.tar.gz"
if [[ -n $x86_64 ]]; then
  cmp "$x86_64" "$resources/orbitbot-server-linux-x86_64.tar.gz"
else
  [[ ! -e $resources/orbitbot-server-linux-x86_64.tar.gz ]] || { echo 'Unexpected x86_64 bundle in ARM-only DMG' >&2; exit 1; }
fi
(cd "$(dirname "$dmg")" && shasum -a 256 "$(basename "$dmg")" | tee "$dmg.sha256")
echo "$dmg"
