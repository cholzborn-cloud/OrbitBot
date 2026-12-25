#!/usr/bin/env bash
# Tests of the change to a new version in install-server.sh: the copy before it and the way back. The functions are
# taken from the script and run in a throwaway folder, against a service that is only the file "runs".
# Usage: bash tests/shell/server-update.test.sh
set -euo pipefail

export LC_ALL=C
installer=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)/share/deploy/install-server.sh
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
failures=0
check() { # name, wanted, got
    if [[ $2 == "$3" ]]; then
        printf 'ok   %s\n' "$1"
    else
        printf 'FAIL %s\n  wanted: %s\n  got:    %s\n' "$1" "$2" "$3" >&2
        failures=$((failures + 1))
    fi
}
take() { sed -n "/^$1() {/,/^}/p" "$installer"; }

functions=$(grep '^no_backup' "$installer")
for name in report plan_setup unplan_setup keep_version place_version restore_database wait_for_server go_back \
    drop_old_versions stay change_version fail start_new_version only_one room_for_update; do
    functions+=$'\n'$(take "$name")
done
at_exit=$(grep '^trap .* EXIT$' "$installer")

mkdir -p "$work/bin"
printf '#!/bin/sh\nshift 3\nexec "$@"\n' > "$work/bin/runuser"
# Without --since the reason of an older try would be told as the one of this try.
printf '#!/bin/sh\ncase "$*" in *"--since @"[0-9]*) echo "ERROR startup: no luck" ;; *) echo "ERROR an older try" ;; esac\n' > "$work/bin/journalctl"
printf '#!/bin/sh\nexit 0\n' > "$work/bin/sleep"
# A start writes into the database, like a new version that changes it.
cat > "$work/bin/systemctl" <<'SH'
#!/bin/sh
echo "$*" >> "$AT/calls"
case "$*" in
    "stop orbitbotd.service") rm -f "$AT/runs" ;;
    "start orbitbotd.service")
        [ ! -e "$AT/etc/pending" ] || echo planned >> "$AT/calls"
        [ ! -e "$AT/runs" ] || exit 0
        : > "$AT/runs"
        echo "seen by $(cat "$AT/programs/orbitbotd")" >> "$AT/opt/data/orbitbot.sqlite" ;;
esac
SH
# Notes every moment in which a server that goes down would come back without its database.
cat > "$work/bin/mv" <<'SH'
#!/bin/sh
/bin/mv "$@"
result=$?
[ -e "$AT/opt/data/orbitbot.sqlite" ] || echo 'no database' >> "$AT/calls"
exit $result
SH
chmod +x "$work/bin/"*

# A server with the version "old"; $1 is the new one. The one called "broken" never answers.
server() {
    at=$(mktemp -d "$work/server.XXXXXX")
    mkdir -p "$at/programs" "$at/etc" "$at/units" "$at/staging" "$at/opt/data" "$at/opt/prompts" "$at/new/prompts"
    local file
    for file in programs/orbitbotd programs/botctl opt/prompts/a opt/prompts/gone units/orbitbotd.service opt/data/orbitbot.sqlite; do
        echo old > "$at/$file"
    done
    echo wal > "$at/opt/data/orbitbot.sqlite-wal"
    echo '{"state":"done"}' > "$at/opt/data/setup.json"
    for file in new/orbitbotd new/botctl new/prompts/a staging/orbitbotd.service; do echo "$1" > "$at/$file"; done
    : > "$at/runs"
}
update() { # shell that makes one step fail
    # shellcheck disable=SC2016 # for the inner shell
    AT=$at PATH=$work/bin:$PATH bash -euo pipefail -c '
        runtime=$AT/opt data_dir=$AT/opt/data backup=$AT/opt/backup programs=$AT/programs units=$AT/units
        status_file=$data_dir/setup.json pending=$AT/etc/pending staging=$AT/staging
        service_user=svc by_hand=0 image_room="" kept="" repo=/src
        orbitbotd=$AT/new/orbitbotd botctl=$AT/new/botctl prompts_source=$AT/new/prompts
        '"$functions"$'\n''healthy() { [[ -e $AT/runs && $(cat "$programs/orbitbotd") != broken ]]; }
        '"$at_exit"$'\n'"${1:-}"$'\n''plan_setup; start_new_version; echo works' 2>/dev/null || true
}
words() { cat "$@" 2>/dev/null | tr '\n' ' ' | sed 's/ $//'; }
files() { { find "$1" -mindepth 1 -maxdepth 1 -exec basename {} \; 2>/dev/null || true; } | sort | tr '\n' ' ' | sed 's/ $//'; }
version() { words "$at/programs/orbitbotd" "$at/programs/botctl" "$at/opt/prompts/a" "$at/units/orbitbotd.service"; }
running() { [[ -e $at/runs ]] && echo yes || echo no; }

no_answer='::orbitbot-error Die neue Version antwortet nach dem Start nicht (ERROR startup: no luck). Die bisherige Version läuft wieder, mit deinen Daten.'
no_copy='::orbitbot-error Das Update ließ sich nicht vorbereiten. Prüfe den freien Speicher auf dem Server. Es bleibt bei der bisherigen Version.'

server new
check 'an update works' works "$(update)"
check 'the new version is in its place' 'new new new new' "$(version)"
check 'old prompts are gone' a "$(files "$at/opt/prompts")"
check 'nothing half copied is left' 'botctl orbitbotd' "$(files "$at/programs")"
check 'the version before is kept with its database' 'old old old old old wal' \
    "$(cd "$at"/opt/backup/20* && words orbitbotd botctl prompts/a orbitbotd.service orbitbot.sqlite orbitbot.sqlite-wal)"
check 'the setup was planned before the start' planned "$(grep -x planned "$at/calls")"
check 'the setup reports that it goes on' yes "$(grep -q '"state":"running"' "$at/opt/data/setup.json" && echo yes)"

server broken
check 'a version that does not answer is taken back' "$no_answer" "$(update)"
check 'with programs, prompts and unit' 'old old old old' "$(version)"
check 'with all prompts' 'a gone' "$(files "$at/opt/prompts")"
check 'the version before runs' yes "$(running)"
check 'with its own database' 'old seen by old' "$(words "$at/opt/data/orbitbot.sqlite")"
check 'and the log of that' wal "$(words "$at/opt/data/orbitbot.sqlite-wal")"
check 'what the new version wrote is not deleted' 'old seen by broken' "$(words "$at/opt/data/failed-update.sqlite")"
check 'there is a database at every moment' '' "$(grep -x 'no database' "$at/calls" || true)"
check 'the setup is where it was' '{"state":"done"}' "$(words "$at/opt/data/setup.json")"
check 'nothing waits for the next boot' '' "$(files "$at/etc")"
check 'the copy is not needed any more' '' "$(files "$at/opt/backup")"
echo new > "$at/new/orbitbotd"
mkdir "$at/staging" # Every run of the installer has its own.
echo new > "$at/staging/orbitbotd.service"
check 'the next version may work' works "$(update)"
check 'then the database of the failed one goes' no "$([[ -e $at/opt/data/failed-update.sqlite ]] && echo yes || echo no)"

server broken
: > "$at/etc/pending"
update > /dev/null
check 'a setup that was not through goes on' 'pending yes' \
    "$(files "$at/etc") $(grep -qx 'start --no-block orbitbot-setup.service' "$at/calls" && echo yes)"

server new
# shellcheck disable=SC2016 # for the inner shell
check 'without a copy there is no update' "$no_copy" "$(update 'mv() { [[ $* != *.part* ]] || return 1; command mv "$@"; }')"
check 'the version before stays' 'old old old old' "$(version)"
check 'and runs' yes "$(running)"
check 'without a rest of the copy' '' "$(files "$at/opt/backup")"

server new
# shellcheck disable=SC2016 # for the inner shell
check 'a program that does not fit is said' "$no_copy" \
    "$(update 'install() { [[ $* != */.botctl.new ]] || return 1; command install "$@"; }')"
check 'a program that does not fit changes nothing' 'old old old old' "$(version)"
check 'nor the database' 'old seen by old' "$(words "$at/opt/data/orbitbot.sqlite")"
check 'and its copy is not needed' '' "$(files "$at/opt/backup")"
check 'and the version before runs' yes "$(running)"
check 'and nothing half copied is left' 'botctl orbitbotd' "$(files "$at/programs")"

server new
rm "$at/opt/prompts/"*
rmdir "$at/opt/prompts"
# shellcheck disable=SC2016 # for the inner shell
update 'mv() { [[ $* != *.orbitbotd.new* ]] || return 1; command mv "$@"; }' > /dev/null
check 'a version that was not complete is not left stopped either' yes "$(running)"

server new
# shellcheck disable=SC2016 # for the inner shell
update 'keep_version() { : > "$AT/full"; return 1; }
    runuser() { [[ ! -e $AT/full || $4 != sh ]] || return 1; shift 3; "$@"; }' > /dev/null
check 'a full disk leaves no setup that never ends' 'pending yes' \
    "$(files "$at/etc") $(grep -qx 'start --no-block orbitbot-setup.service' "$at/calls" && echo yes)"

server broken
check 'a database that does not fit back is said' '::orbitbot-error OrbitBot antwortet nach dem Start nicht (ERROR startup: no luck).' \
    "$(update 'restore_database() { return 1; }')"
check 'the version before runs with the one there is' 'old seen by broken seen by old' "$(words "$at/opt/data/orbitbot.sqlite")"
check 'and the copy stays' old "$(words "$at"/opt/backup/20*/orbitbot.sqlite)"

server new
# shellcheck disable=SC2016 # for the inner shell
update 'sync() { kill -HUP $$; kill -PIPE $$; }' > /dev/null
check 'a connection that drops does not stop the change halfway' 'new new new new' "$(version)"
check 'and OrbitBot runs' yes "$(running)"

server new
rm -r "$at/programs" "$at/units" "$at/opt/data" "$at/opt/prompts"
mkdir "$at/programs" "$at/units" "$at/opt/data"
check 'a new server starts' works "$(update)"
check 'and has nothing to keep' '' "$(files "$at/opt/backup")"

server new
mkdir -p "$at/opt/backup/2026-01-01_10-00-00" "$at/opt/backup/2026-01-02_10-00-00" "$at/opt/backup/2026-01-03_10-00-00" \
    "$at/opt/backup/2026-01-04_10-00-00.part"
update > /dev/null
check 'the newest three copies stay' '2026-01-02_10-00-00 2026-01-03_10-00-00' "$(files "$at/opt/backup" | cut -d' ' -f1,2)"
check 'and no more' 3 "$(files "$at/opt/backup" | wc -w | tr -d ' ')"

# Older copies make room for the next update, the newest stays.
room=$(grep '^    room_for_update ||' "$installer" || true)
# shellcheck disable=SC2016 # for the inner shell
check 'copies of old versions do not stand in the way of an update' 'room for it' \
    "$(update 'update_mb=100; free_mb() { if (( $(ls "$backup" | wc -l) > 1 )); then echo 50; else echo 200; fi; }
        '"$room"$' fail short short; echo "room for it"; exit')"
check 'the newest copy stays' 1 "$(files "$at/opt/backup" | wc -w | tr -d ' ')"

# A second installation next to one that runs would change the database under it.
check 'only one installation at a time' \
    '::orbitbot-error Auf dem Server läuft schon eine Installation. Warte ein paar Minuten und versuche es noch einmal.' \
    "$(update 'install_lock=$AT/lock; flock() { return 1; }; only_one')"
check 'and it is asked before anything changes' yes \
    "$(awk '/^only_one$/ { one = NR } /^own_port=/ { port = NR } END { if (one && one < port) print "yes" }' "$installer")"

if (( failures )); then
    echo "$failures failure(s)" >&2
    exit 1
fi
echo 'all passed'
