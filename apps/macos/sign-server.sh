#!/usr/bin/env bash
# Signs the two programs of the Mac server and checks the signatures. Always before the app: its own
# signature seals them.
# Usage: sign-server.sh <OrbitBot.app | server folder> --sign <identity> [--keychain <path>]
#        sign-server.sh <OrbitBot.app | server folder> --check     only check
# An app that carries no server (a plain `cargo tauri build`) is left alone.
# Hardened runtime and no entitlements, so also no get-task-allow: no other program of the user may
# attach a debugger and read the vault key from the memory of orbitbotd. The microphone and Apple
# events belong to the app only.
set -euo pipefail

usage() {
  sed -n '4,5s/^# //p' "${BASH_SOURCE[0]}" >&2
  exit 2
}
[[ $# -ge 2 && -d $1 ]] || usage
server=${1%/}
shift
case $1 in
  --check) [[ $# == 1 ]] || usage ;;
  --sign) [[ $# -ge 2 ]] || usage ;;
  *) usage ;;
esac
if [[ $server == *.app ]]; then
  server=$server/Contents/Resources/resources/server
  [[ -d $server ]] || exit 0
fi

check() {
  local file=$server/$1 id=dev.orbitbot.Orbit.$1 info entitlements
  codesign --verify --strict "$file"
  info=$(codesign -d --verbose=1 "$file" 2>&1)
  grep -qxF "Identifier=$id" <<< "$info" || { echo "$1 is not signed as $id" >&2; return 1; }
  grep -qE '^CodeDirectory .*flags=0x[0-9a-f]+\(([a-z-]+,)*runtime(,[a-z-]+)*\)' <<< "$info" ||
    { echo "$1 is signed without the hardened runtime" >&2; return 1; }
  entitlements=$(codesign -d --entitlements - --xml "$file" 2>/dev/null)
  [[ -z $entitlements ]] || { echo "$1 has entitlements: $entitlements" >&2; return 1; }
}

for program in orbitbotd botctl; do
  if [[ $1 == --sign ]]; then
    codesign --force "$@" --options runtime --timestamp=none \
      --identifier "dev.orbitbot.Orbit.$program" "$server/$program"
  fi
  check "$program"
done
