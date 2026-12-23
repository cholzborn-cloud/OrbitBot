#!/usr/bin/env bash
# Builds the server that runs straight on the Mac: orbitbotd and botctl for Apple silicon from this
# checkout, with the prompts it reads at run time. build-dmg.sh puts the folder into the app.
# Output: apps/macos/resources/server, in the app Contents/Resources/resources/server:
#   orbitbotd  botctl  share/prompts/  VERSION (the full commit; "-dirty" with uncommitted changes)
# The programs are ad-hoc signed; sign-server.sh gives them the signature of the app.
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
target=aarch64-apple-darwin
out=$repo/apps/macos/resources/server

cd "$repo"
[[ $(uname -s) == Darwin ]] || { echo 'The Mac server is built on a Mac.' >&2; exit 1; }
version=$(git rev-parse HEAD)
[[ -z $(git status --porcelain) ]] || version+=-dirty
rustup target add "$target" >/dev/null
# Panic messages and the assertions of C code name source files: without this the programs carry the
# builder's home folder.
export CARGO_ENCODED_RUSTFLAGS=--remap-path-prefix=$HOME=/build$'\x1f'--remap-path-prefix=$repo=/build/orbitbot
export CFLAGS_aarch64_apple_darwin=-ffile-prefix-map=$HOME=/build
export CARGO_PROFILE_RELEASE_STRIP=true
export MACOSX_DEPLOYMENT_TARGET=13.0 # minimumSystemVersion in tauri.conf.json
cargo build --release --locked --target "$target" --bin orbitbotd --bin botctl
built=${CARGO_TARGET_DIR:-$repo/target}/$target/release

stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
root=$stage/server
mkdir -p "$root/share"
install -m 0755 "$built/orbitbotd" "$built/botctl" "$root/"
cp -R share/prompts "$root/share/"
rm -f "$root/share/prompts/SOURCES.md" # the maintainer's own log, not public
printf '%s\n' "$version" > "$root/VERSION"

for program in orbitbotd botctl; do
  file=$root/$program
  [[ $(lipo -archs "$file") == arm64 ]] || { echo "$program is not an arm64 program" >&2; exit 1; }
  # Only what every Mac has: a library of the builder's Homebrew would be missing elsewhere.
  foreign=$(otool -L "$file" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)' || true)
  [[ -z $foreign ]] || { printf '%s needs libraries that are not part of macOS:\n%s\n' "$program" "$foreign" >&2; exit 1; }
done
private=$(LC_ALL=C grep -rlaF -e "$HOME/" -e "$repo/" "$root" || true)
[[ -z $private ]] || { printf 'Paths of this computer in:\n%s\n' "$private" >&2; exit 1; }
"$repo/apps/macos/sign-server.sh" "$root" --sign -

mkdir -p "${out%/*}"
rm -rf -- "$out"
mv "$root" "$out"
echo "$out ($(du -sh "$out" | cut -f1), $version)"
