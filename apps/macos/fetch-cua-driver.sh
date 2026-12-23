#!/usr/bin/env bash
# Downloads Cua Driver (MIT, trycua/cua), the GUI driver OrbitBot.app bundles (ADR 9), and
# checks it against pinned hashes. Run before `cargo tauri build`. Output:
#   apps/macos/resources/cua-driver
# A new version also needs new licence texts: share/release/third-party-notices.py --cua <checkout>.
set -euo pipefail

version=0.59.5
archive=cua-driver-rs-$version-darwin-universal-binary.tar.gz
archive_sha=e2d2f673d39785a9df7c68cc7463f9b2f59fa8a05b688956eb06142b2d9e03d1
binary_sha=6b5eff1a99aadf2f642eed0d59baae84c9d9e5295b49c8e439d998199013909b
url=https://github.com/trycua/cua/releases/download/cua-driver-rs-v$version/$archive

dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)/resources
out=$dir/cua-driver
sha() {
  if command -v shasum >/dev/null; then shasum -a 256 "$1"; else sha256sum "$1"; fi | cut -d' ' -f1
}

if [[ -f $out && $(sha "$out") == "$binary_sha" ]]; then
  echo "$out ($version, already there)"
  exit 0
fi
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
curl -fsSL --retry 3 -o "$stage/$archive" "$url"
[[ $(sha "$stage/$archive") == "$archive_sha" ]] || { echo "Cua Driver archive hash mismatch" >&2; exit 1; }
tar -xzf "$stage/$archive" -C "$stage" cua-driver
[[ $(sha "$stage/cua-driver") == "$binary_sha" ]] || { echo "Cua Driver binary hash mismatch" >&2; exit 1; }
mkdir -p "$dir"
install -m 0755 "$stage/cua-driver" "$out"
echo "$out ($version)"
