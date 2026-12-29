#!/usr/bin/env bash
# Builds the prebuilt Linux server bundle that the Mac app uploads during "Server einrichten".
# Run on Linux (x86-64 or arm64, it builds for its own processor) with rustup and musl-tools.
# Output: apps/macos/resources/orbitbot-server-linux-<x86_64|aarch64>.tar.gz
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
arch=$(uname -m)
target=$arch-unknown-linux-musl
out_dir=$repo/apps/macos/resources
out=$out_dir/orbitbot-server-linux-$arch.tar.gz

cd "$repo"
rustup target add "$target" >/dev/null
# Panic messages and the assertions of C code name source files: without this the binaries carry the builder's
# home folder.
export CARGO_ENCODED_RUSTFLAGS=--remap-path-prefix=$HOME=/build$'\x1f'--remap-path-prefix=$repo=/build/orbitbot
export "CFLAGS_${arch}_unknown_linux_musl=-ffile-prefix-map=$HOME=/build"
cargo build --release --locked --target "$target" --bin orbitbotd --bin botctl

stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
root=$stage/orbitbot
mkdir -p "$root/bin" "$root/share/deploy"
install -m 0755 "target/$target/release/orbitbotd" "target/$target/release/botctl" "$root/bin/"
strip "$root/bin/orbitbotd" "$root/bin/botctl" 2>/dev/null || true
cp -r share/prompts "$root/share/"
rm -f "$root/share/prompts/SOURCES.md" # the maintainer's own log, not public
cp -r share/deploy/sandbox share/deploy/speech "$root/share/deploy/"
install -m 0755 share/deploy/install-server.sh share/deploy/uninstall-server.sh "$root/share/deploy/"
install -m 0644 share/deploy/orbitbotd.service share/deploy/Caddyfile.example "$root/share/deploy/"
install -m 0644 .env.example LICENSE NOTICE THIRD-PARTY-NOTICES "$root/"
install -m 0644 "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$root/rust-standard-library.html"
git rev-parse --short HEAD > "$root/VERSION" 2>/dev/null || echo unknown > "$root/VERSION"

mkdir -p "$out_dir"
# Owned by root:root in the archive, so no VPS account that shares the builder's uid owns it.
tar --owner=0 --group=0 --numeric-owner -C "$stage" -czf "$out" orbitbot
echo "$out ($(du -h "$out" | cut -f1))"
