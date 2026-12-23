#!/usr/bin/env bash
# Starts the server that runs straight on the Mac for a moment, the way the app does (src/host.rs): with
# the same environment, but an empty test folder and any free port. It has to answer /healthz and to end
# when its input closes.
# Usage: check-server.sh <folder with orbitbotd, botctl and share/prompts>
set -euo pipefail

if [[ $# != 1 || ! -x $1/orbitbotd || ! -f $1/share/prompts/CORE.md ]]; then
  echo 'Usage: check-server.sh <folder with orbitbotd, botctl and share/prompts>' >&2
  exit 2
fi
server=$(cd -- "$1" && pwd -P)
root=$(mktemp -d)
log=$root/server.log
pid=
cleanup() {
  [[ -z $pid ]] || kill -9 "$pid" 2>/dev/null || true
  rm -rf -- "$root"
}
trap cleanup EXIT
fail() {
  echo "The server in $server $1:" >&2
  tail -n 20 "$log" >&2
  exit 1
}

mkdir -m 700 "$root"/{data,programs,t,bridge}
mkfifo "$root/input"
exec 3<>"$root/input"
(
  exec 3>&- # only this script holds the input open
  cd "$root/data"
  exec env -i COMPUTER=mac HOST=127.0.0.1 PORT=0 DATA_DIR="$root/data" PROMPTS_DIR="$server/share/prompts" \
    ORBITBOT_PROGRAMS_DIR="$root/programs" ORBITBOT_TMP_ROOT="$root/t" MAC_SOCKET_DIR="$root/bridge" \
    ORBITBOT_EXIT_WITH_STDIN=1 LANG=en_US.UTF-8 PATH=/usr/bin:/bin:/usr/sbin:/sbin \
    "$server/orbitbotd" <"$root/input" >"$log" 2>&1
) &
pid=$!

url=
for _ in {1..300}; do
  url=$(sed -n 's/^OrbitBot at \(http:.*\)$/\1/p' "$log" 2>/dev/null || true)
  [[ -z $url ]] || break
  kill -0 "$pid" 2>/dev/null || fail 'ended right after its start'
  sleep 0.1
done
[[ -n $url ]] || fail 'did not start within 30 seconds'
health=$(curl -fsS --max-time 10 "$url/healthz") || fail 'does not answer /healthz'
[[ $health == *'"ok":true'* ]] || fail "is not well ($health)"

exec 3>&-
for _ in {1..200}; do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
! kill -0 "$pid" 2>/dev/null || fail 'goes on after its input closed'
wait "$pid" || fail 'ended with an error'
pid=
echo "The server starts, answers and ends: $health"
