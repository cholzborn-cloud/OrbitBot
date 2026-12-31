#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo 'Usage: sudo share/deploy/install-server.sh <service-user> [--start] [--harden] [--tz <zone>] [--caddy <domain>]' >&2
    exit 2
}

# Works from a git checkout (builds the checked-out commit) or from the prebuilt server
# bundle the Mac app uploads (bin/orbitbotd and bin/botctl next to share/).
#
# Two parts, so the Mac app's setup can go on after a few seconds:
#   1. Foreground: service account, binaries, prompts, settings and the systemd unit.
#      With --start the service starts at once and the long part runs in the background.
#   2. Background (`--background`, the unit `orbitbot-setup`): system packages,
#      Docker, the Orbis' sandbox image (programs and Linux desktop) and the speech model.
#      Progress goes to DATA_DIR/setup.json, which `GET /api/setup` reports. When the unit ends, however
#      it does, systemd calls `--stopped`, so a setup that was killed never stays "running".
#
# --harden is for a server OrbitBot sets up from scratch (the app's "new server" and "this Mac"
# paths): firewall with only SSH open, automatic security updates, SSH password login off.
# Routine updates and servers the user already ran before never pass it, so an update changes
# nothing about how the server is reached.
#
# --tz is the time zone of the person who sets the server up, for example America/New_York. Only a new
# settings file takes it.
service_user=${1:-}
[[ $service_user =~ ^[a-z_][a-z0-9_-]*$ && $service_user != root ]] || usage
shift
domain=
start=0
background=0
stopped=0
harden=0
zone=
# The long part runs in a terminal and not in the unit.
by_hand=${ORBITBOT_SETUP_BY_HAND:-0}
while (( $# )); do
    case $1 in
        --start) start=1; shift ;;
        --background) background=1; shift ;;
        --stopped) stopped=1; shift ;;
        --harden) harden=1; shift ;;
        --tz)
            [[ ${2:-} =~ ^[A-Za-z0-9_+-]+(/[A-Za-z0-9_+-]+)*$ ]] || usage
            zone=$2; shift 2 ;;
        --caddy)
            [[ ${2:-} =~ ^([A-Za-z0-9-]+\.)+[A-Za-z][A-Za-z0-9-]*$ ]] || usage
            domain=$2; shift 2 ;;
        *) usage ;;
    esac
done
if (( EUID != 0 )); then
    echo 'Run this installer as root on Ubuntu 24.04 or newer.' >&2
    exit 1
fi

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
runtime=/opt/orbitbot
env_file=/etc/orbitbot/orbitbot.env
# The last line of a setting, read like systemd's EnvironmentFile: spaces and one pair of quotes go.
env_value() {
    { sed -n "s/^[[:space:]]*$1[[:space:]]*=//p" "$env_file" 2>/dev/null || true; } | tail -n 1 |
        sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'$/\1/"
}
data_dir=$(env_value DATA_DIR)
data_dir=${data_dir:-data}
data_dir=${data_dir%/}
[[ $data_dir == /* ]] || data_dir=$runtime/${data_dir#./}
status_file=$data_dir/setup.json
# The versions before the last updates, each with its database: the newest three.
backup=$runtime/backup
programs=/usr/local/bin
# There until the background part is through.
pending=/etc/orbitbot/setup-pending
units=/etc/systemd/system
prebuilt=0
[[ -x $repo/bin/orbitbotd && -x $repo/bin/botctl ]] && prebuilt=1
export DEBIAN_FRONTEND=noninteractive
# Numbers with a point: with a German locale awk writes "0,15", which is no JSON for the app.
export LC_ALL=C.UTF-8
# The sandbox image, its build and speech input take 9.5 GB; Orbis' files come on top.
need_mb=10000

free_mb() { df -Pm "${1:-/var/lib}" | awk 'NR == 2 { print $4 }'; }
# A server that was just created still runs its own updates, and they lock apt: wait for them.
apt_install() {
    apt-get -o DPkg::Lock::Timeout=600 -o Acquire::Retries=5 -o Acquire::http::Timeout=30 \
        -o Acquire::https::Timeout=30 install -y "$@"
}
# The timeout does not cover the lock of the package lists. apt only warns about a list that did not load, and
# the installation then fails for want of packages: here that is an error. After a minute a passing failure is a
# warning again, a lasting one (404, no Release file) after all tries: a source of the user that is gone for good
# must not stop the setup. Whether a package is really missing shows at the `apt_install` after it.
apt_update() {
    local try=0 mode=any
    until apt-get -o APT::Update::Error-Mode=$mode -o Acquire::Retries=3 -o Acquire::http::Timeout=30 \
        -o Acquire::https::Timeout=30 update; do
        if (( ++try >= 30 )); then
            echo 'Warning: not all package lists could be loaded. The setup goes on with the ones there are.' >&2
            return 0
        fi
        # apt knows only these two; with any other word it stops before it loads anything.
        (( try < 6 )) || mode=persistent
        sleep 10
    done
}

# The server reaches a place the packages come from. An unusual setup (a proxy, a mirror list) that
# cannot be checked here counts as online: apt then says itself what is wrong.
online() {
    local site host port checked=0
    if [[ -n ${http_proxy:-} ]] || apt-config dump 2>/dev/null | grep -qiE '^Acquire::https?::Proxy .*"[^"]+"'; then
        return 0
    fi
    # shellcheck disable=SC2016 # $(SITE) is a field of apt, not a command
    while IFS= read -r site; do
        [[ $site =~ ^(https?)://([A-Za-z0-9.-]+)(:([0-9]+))? ]] || continue
        host=${BASH_REMATCH[2]} port=${BASH_REMATCH[4]}
        [[ -n $port ]] || { [[ ${BASH_REMATCH[1]} == https ]] && port=443 || port=80; }
        checked=1
        # shellcheck disable=SC2016 # $1 and $2 are for the inner shell
        timeout 5 bash -c 'exec 3<>"/dev/tcp/$1/$2"' _ "$host" "$port" 2>/dev/null && return 0
    done < <(apt-get indextargets --format '$(SITE)' 2>/dev/null | sort -u)
    (( ! checked ))
}

# ---------------------------------------------------------------- background part

# For the settings of the app (`update_waits` of the server): the room there is and the room needed, in GB,
# when the new image of the Orbis waits for room. From then on every report has it, however the setup ends.
image_room=''

# Writes the background progress for the app: state running|ready|done|failed.
report() {
    local state=$1 step=$2 text=$3 share=${4:-0} error=${5:-} unit=true
    # Whom the server asks when it hears nothing more: systemd for the unit `orbitbot-setup` (which does this
    # work, or will in a moment), the lock for a run by hand.
    (( ! by_hand )) || unit=false
    # `tr` works on bytes: naming what may stay would cut every umlaut.
    error=$(printf '%s' "$error" | tr -d '\042\134' | tr '\000-\037\177' ' ' | cut -c1-300)
    # The data folder belongs to the service account, which could plant a link there. Write
    # as that account, so a link can never make root overwrite another file.
    # shellcheck disable=SC2016 # $1 is for the inner shell, not this one
    printf '{"state":"%s","step":%s,"total":4,"text":"%s","share":%s,"error":"%s","updatedAt":%s,"unit":%s%s}\n' \
        "$state" "$step" "$text" "$share" "$error" "$(date +%s)" "$unit" "${6:-$image_room}" |
        runuser -u "$service_user" -- sh -c \
            'cat > "$1.tmp" && chmod 0644 "$1.tmp" && mv -f "$1.tmp" "$1"' _ "$status_file"
}

# One setup at a time. The lock ends with its process, however that ends. Fails when another one has it. The
# service account may look whether it is held. Waits a moment, because that look takes the lock, too.
setup_lock=/run/orbitbot-setup.lock
take_lock() {
    # Started over by setup_failed: still held by this process.
    [[ -z ${ORBITBOT_SETUP_LOGS:-} ]] || return 0
    exec 9>>"$setup_lock"
    chown "root:$(id -gn "$service_user")" "$setup_lock"
    chmod 0640 "$setup_lock"
    flock --exclusive --wait 5 9
}

# One value of that file.
reported() {
    { runuser -u "$service_user" -- cat "$status_file" 2>/dev/null || true; } |
        sed -nE "s/.*\"$1\":\"?([^\",}]*).*/\\1/p" | head -n 1
}

# The share of a build at Docker's "[k/n]" of a line, else nothing. Docker pads k ("[ 2/10]") and may
# name the stage ("[stage-0  2/10]").
build_share() {
    local pattern='\[([A-Za-z0-9_.-]+ +| +)?([0-9]+)/([0-9]+)\]'
    [[ $1 =~ $pattern ]] || return 0
    awk -v d="${BASH_REMATCH[2]}" -v t="${BASH_REMATCH[3]}" 'BEGIN { if (t > 0) printf "%.2f", (d - 0.5) / t }'
}

# The kilobytes of a size apt prints: "512 B", "1,234 kB", "52.3 MB", "1.2 GB".
kilobytes() {
    local number=${1//,/} whole tenth=0
    whole=${number%%.*}
    [[ $number != *.* ]] || tenth=${number#*.} tenth=${tenth:0:1}
    case $2 in
        kB) echo "$whole" ;;
        MB) echo $((whole * 1000 + tenth * 100)) ;;
        GB) echo $((whole * 1000000 + tenth * 100000)) ;;
        *) echo 0 ;;
    esac
}

# Reads the output of a build and reports the share at every step, and inside a step at every package
# apt has loaded: one step loads hundreds of MB. A step without packages says itself how far it is
# ("::share 0.5"). Without a new share it still reports every 15 seconds, so the app knows that the build
# goes on. A second try starts where the bar is.
follow_build() {
    local state=$1 step=$2 text=$3 beat=${4:-15} line part='' code share=${5:-0} next base=0 steps=1 need=0 got=0 last=$SECONDS
    local package='^#[0-9]+ [0-9.]+ Get:[0-9]+ .*\[([0-9.,]+) (B|kB|MB|GB)\]$'
    local mark='^#[0-9]+ [0-9.]+ ::share ([0-9.]+)$'
    local total='^#[0-9]+ [0-9.]+ Need to get ([0-9.,]+) (B|kB|MB|GB)[ /]'
    while :; do
        code=0
        IFS= read -r -t "$beat" line || code=$?
        # Above 128 the time was up; the rest of the line comes later.
        if (( code > 128 )); then
            part+=$line
            report "$state" "$step" "$text" "$share" || true
            last=$SECONDS
            continue
        fi
        (( code == 0 )) || break
        line=$part$line part=''
        printf '%s\n' "$line"
        next=$(build_share "$line")
        if [[ -n $next ]]; then
            [[ $line =~ /([0-9]+)\] ]] && steps=${BASH_REMATCH[1]}
            base=$next need=0 got=0
        elif [[ $line =~ $total ]]; then
            need=$(kilobytes "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}") got=0
        elif [[ $line =~ $mark ]]; then
            next=$(awk -v b="$base" -v r="${BASH_REMATCH[1]}" -v s="$steps" 'BEGIN { printf "%.2f", b + 0.9 * r / s }')
        elif (( need > 0 )) && [[ $line =~ $package ]]; then
            got=$((got + $(kilobytes "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}")))
            next=$(awk -v b="$base" -v g="$got" -v n="$need" -v s="$steps" \
                'BEGIN { r = g / n; if (r > 1) r = 1; printf "%.2f", b + 0.9 * r / s }')
        fi
        # Never back: a step may load two lists of packages.
        if [[ -n $next ]] && awk -v a="$next" -v b="$share" 'BEGIN { exit !(a > b) }'; then
            share=$next
        elif (( SECONDS - last < beat )); then
            continue
        fi
        report "$state" "$step" "$text" "$share" || true
        last=$SECONDS
    done
}

# Step 4 is speech input: the Orbis can work already, so the app must not wait for it.
state_of() { (( $1 < 4 )) && echo running || echo ready; }

# Builds one image and reports its progress. A build that fails starts again by itself; the finished layers
# are still there. The fifth value is a build argument.
build_image() {
    local tag=$1 context=$2 step=$3 text=$4 state
    state=$(state_of "$step")
    log_from=$(log_size)
    # In this terminal and without the lock: a build that outlives a closed terminal for a moment is no setup.
    until timeout --foreground 4h docker build --progress plain ${5:+--build-arg "$5"} --tag "$tag" "$context" 2>&1 9>&- |
        follow_build "$state" "$step" "$text" 15 "$(reported share)"; do
        another_try || return 1
        log_from=$(log_size)
    done
}

# Says so while the server has no internet, and goes on by itself once it is there: apt alone would
# try for minutes without a word.
wait_for_internet() {
    until online; do
        report "$(state_of "$1")" "$1" 'Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter' "$(reported share)"
        sleep 5
    done
}

# The log also has the tries before: only what came after `log_from` tells about this one.
log_size() { wc -c < "$log" 2>/dev/null || echo 0; }
this_try() { tail -c "+$((log_from + 1))" "$log" | tail -n 60; }

# No second try helps then. What did not fit is gone again by now, so the log counts, too.
disk_full() { (( $(free_mb) < 500 )) || grep -aqiE 'no space left on device|enough free space' <(this_try); }

# After a failure: waits until a second try makes sense. Without internet as long as it takes, else twice for
# a moment, because a line that dropped is often back before the step has failed. False when there is
# nothing left to try.
tries=${ORBITBOT_SETUP_TRIES:-0}
another_try() {
    sleep 1 # The log is written by another process.
    ! disk_full || return 1
    if ! online; then
        wait_for_internet "$step"
        return 0
    fi
    (( tries < 2 )) || return 1
    tries=$((tries + 1))
    report "$(state_of "$step")" "$step" 'Das hat nicht geklappt. OrbitBot versucht es gleich noch einmal' "$(reported share)"
    sleep $((tries * 30))
}

# This server's mark in the names of its throwaway containers (sandbox.rs `query_name`).
mark() {
    printf %s "$data_dir" | md5sum | cut -c1-8
}

# Whether every image and container of this Docker is OrbitBot's. Only then is the build cache OrbitBot's own:
# Docker cannot say who a cached layer belongs to. In doubt it is not.
docker_is_ours() {
    local labelled images containers repo id name
    labelled=$(timeout 60 docker image ls --quiet --filter label=orbitbot.image) || return 1
    images=$(timeout 60 docker image ls --format '{{.Repository}} {{.ID}}') || return 1
    containers=$(timeout 60 docker ps --all --format '{{.Names}}') || return 1
    while read -r repo id; do
        [[ -z $repo || $repo == orbitbot-* ]] || grep -qx "$id" <<< "$labelled" || return 1
    done <<< "$images"
    while read -r name; do
        [[ -z $name || $name == orbitbot-* ]] || return 1
    done <<< "$containers"
}

# The free MB where Docker stores, asked from inside a container; without an image, the disk of /var/lib.
docker_free_mb() {
    local out
    if out=$(timeout 1200 docker run --rm --pull never --name "orbitbot-query-$(mark)-df" --network none --entrypoint df \
        orbitbot-sandbox:latest -Pk / 2>&1); then
        awk 'NR > 1 { kib = $4 } END { print int(kib / 1024) }' <<< "$out"
    elif grep -qiE 'no space left on device|enough free space' <<< "$out"; then
        echo 0
    else
        free_mb
    fi
}

# The MB a new build of the image in use may take while it runs: its layers unpacked twice (the states of
# the build and the finished image), as Docker's newer image store keeps them packed once more, and 500 MB of
# room (image.rs `build_need` does the same, with the measured numbers).
image_need_mb() {
    local size layers
    size=$(timeout 60 docker image inspect --format '{{.Size}}' orbitbot-sandbox:latest 2>/dev/null) || size=0
    layers=$(timeout 60 docker history --human=false --format '{{.Size}}' orbitbot-sandbox:latest 2>/dev/null |
        awk '{ sum += $1 } END { printf "%.0f", sum }') || layers=0
    awk -v s="${size:-0}" -v l="${layers:-0}" \
        'BEGIN { if (s > 0 && l > 0) printf "%.0f", (2 * l + (s < l / 2 ? s : l / 2)) / 1000000 + 500; else print 8000 }'
}

# Makes sure $1 MB are free for a build: first OrbitBot's own leftovers go, then the build cache of a Docker
# that is OrbitBot's alone, at last the image kept to go back to. False when that is not enough.
make_room() {
    local need=$1 stage
    for stage in cache previous; do
        (( $(docker_free_mb) < need )) || return 0
        case $stage in
            cache)
                timeout 300 docker image prune -f --filter label=orbitbot.image >/dev/null || true
                if docker_is_ours; then timeout 600 docker builder prune -af >/dev/null || true; fi ;;
            previous) timeout 300 docker image rm orbitbot-sandbox:previous >/dev/null 2>&1 || true ;;
        esac
    done
    (( $(docker_free_mb) >= need ))
}

# The build cache takes gigabytes; only a Docker that is OrbitBot's alone loses it.
prune_cache() {
    timeout 300 docker image prune -f --filter label=orbitbot.image >/dev/null || true
    if docker_is_ours; then timeout 600 docker builder prune -af >/dev/null || true; fi
}

# After a build ($1: 1 when it worked), by the rule for the build cache in image.rs `after_build`: up to 6 GB
# stay while the next build and 1 GB fit beside them, else all of it goes.
after_build() {
    if (( ! $1 || $(docker_free_mb) < $(image_need_mb) + 1000 )); then
        prune_cache
        return 0
    fi
    timeout 300 docker image prune -f --filter label=orbitbot.image >/dev/null || true
    docker_is_ours || return 0
    # The option has another name in older versions of Docker; the oldest get what goes by age.
    timeout 600 docker builder prune -af --max-used-space 6GB >/dev/null 2>&1 ||
        timeout 600 docker builder prune -af --keep-storage 6GB >/dev/null 2>&1 ||
        timeout 600 docker builder prune -f --filter until=48h >/dev/null || true
}

# Stopped computers of older images keep those. Nothing of an Orbi is in them; the server makes new ones.
drop_old_computers() {
    local new id
    new=$(docker image inspect --format '{{.Id}}' orbitbot-sandbox:latest) || return 0
    timeout 60 docker ps -aq --filter label=orbitbot.managed=orbitbot \
        --filter status=created --filter status=exited --filter status=dead |
        while read -r id; do
            [[ $(timeout 60 docker inspect --format '{{.Image}}' "$id") == "$new" ]] || timeout 60 docker rm "$id" >/dev/null || true
        done || true
}

# Builds the Orbis' image under another name. It takes the name in use once it is built and starts; the one
# before stays to go back to. Without room for it the old one stays (image_waits).
image_waits=0
sandbox_image() {
    local context=$1 step=$2 text=$3 next=orbitbot-sandbox:setup-next
    local need
    need=$(image_need_mb)
    if docker image inspect orbitbot-sandbox:latest >/dev/null 2>&1 && ! make_room "$need"; then
        image_waits=1
        image_room=",\"imageWaits\":{\"freeGb\":$(($(docker_free_mb) / 1000)),\"needGb\":$(((need + 999) / 1000))}"
        return 0
    fi
    # The day keeps Docker from taking older programs out of its cache, like the daily update (auth.rs
    # `build_sandbox_image`).
    build_image "$next" "$context" "$step" "$text" "PROGRAM_REFRESH=$(date -u +%F)" || return 1
    # Also unpacks it: a full disk shows here and not at the next message.
    # shellcheck disable=SC2016 # the shell in the container expands it
    timeout 1200 docker run --rm --name "orbitbot-query-$(mark)-probe" --network none --entrypoint sh "$next" -c \
        'for p in claude codex cursor-agent agy botctl orbitbot-desktop; do command -v "$p" >/dev/null || exit 1; done' ||
        return 1
    if docker image inspect orbitbot-sandbox:latest >/dev/null 2>&1; then
        docker tag orbitbot-sandbox:latest orbitbot-sandbox:previous
    fi
    docker tag "$next" orbitbot-sandbox:latest
    docker image rm "$next" >/dev/null || true
    drop_old_computers
    after_build 1
    # With less than 1 GB left the image to go back to goes.
    if (( $(docker_free_mb) < 1000 )); then
        timeout 300 docker image rm orbitbot-sandbox:previous >/dev/null 2>&1 || true
        prune_cache
    fi
}

# What a build that was cut off left behind. Only OrbitBot's own: its build folders, containers this
# server asked something (their names carry its mark, sandbox.rs `query_name`) that never ran or
# ended, and unnamed images with its label. Never another image or container.
tidy_leftovers() {
    timeout 60 docker image rm orbitbot-sandbox:setup-next >/dev/null 2>&1 || true
    find /tmp -maxdepth 1 -type d -user root -name 'orbitbot-sandbox.??????' -exec rm -rf -- {} + || true
    timeout 60 docker ps -aq --filter "name=^orbitbot-query-$(mark)-" \
        --filter status=created --filter status=exited --filter status=dead |
        timeout 60 xargs -r docker rm -f || true
    timeout 300 docker image prune -f --filter label=orbitbot.image || true
}

# Tries again or tells the app why the setup stopped, in words the user can do something with; the log has the
# rest. On a full disk not even that can be written, so the unfinished build goes first.
# shellcheck disable=SC2317,SC2329 # the ERR trap calls it; older versions name it SC2317
setup_failed() {
    local error='Die Einrichtung ist mehrmals an derselben Stelle gescheitert. Versuche es später noch einmal. Einzelheiten stehen auf dem Server in /var/log/orbitbot-setup.log.'
    # How apt, npm, curl, pip and Docker say that a download broke off.
    local dropped='failed to fetch|unable to fetch|temporary failure|could not resolve|connection (reset|refused|timed out|failed)|timed? ?out|econnre|etimedout|eai_again|network is unreachable|unexpected eof|tls handshake|no such host'
    if another_try; then
        exec env ORBITBOT_SETUP_LOGS=1 ORBITBOT_SETUP_TRIES="$tries" ORBITBOT_SETUP_BY_HAND="$by_hand" \
            /bin/bash "$repo/share/deploy/install-server.sh" "$service_user" --background
    fi
    local full=0
    ! disk_full || full=1
    prune_cache >/dev/null 2>&1 || true
    # A failed update is no failed server while the image in use still starts.
    if docker run --rm --pull never --network none --entrypoint true orbitbot-sandbox:latest >/dev/null 2>&1; then
        local room='' note='Das Update der Programme hat nicht geklappt. Die Orbis arbeiten mit den bisherigen Programmen weiter.'
        if (( full )); then
            note='Für das Update der Programme war nicht genug Platz. Die Orbis arbeiten mit den bisherigen Programmen weiter.'
            room=",\"imageWaits\":{\"freeGb\":$(($(docker_free_mb) / 1000)),\"needGb\":$((($(image_need_mb) + 999) / 1000))}"
        fi
        rm -f "$pending"
        report 'done' 4 'Fertig' 1 "$note" "$room"
        return
    fi
    if (( full )); then
        error='Der Speicher des Servers ist voll.'
    elif grep -aqiE "$dropped" <(this_try); then
        error='Ein Download ist mehrmals abgebrochen. Prüfe die Internetverbindung des Servers und versuche es noch einmal.'
    fi
    report failed "$step" "$text" 0 "$error"
}

# The user removed dictation in the settings (auth.rs `note_speech_off` writes the file).
speech_off() {
    runuser -u "$service_user" -- test -e "$data_dir/speech-off"
}

# Builds speech input. The image in use stays when a new one has no room or fails: only a server that has none
# goes without (false). The room of the Orbis, also their image to go back to, is not given up for an update.
# Removed by the user it is not built, and one that an earlier update built nevertheless goes.
speech_image() {
    if speech_off; then
        timeout 300 docker image rm orbitbot-speech >/dev/null 2>&1 || true
        return 0
    fi
    if docker image inspect orbitbot-speech >/dev/null 2>&1; then
        (( $(docker_free_mb) >= 4000 )) || return 0
        build_image orbitbot-speech "$1" "$2" "$3" || prune_cache
        return 0
    fi
    make_room 4000 || return 1
    build_image orbitbot-speech "$1" "$2" "$3" || { prune_cache; return 1; }
}

# The Orbis can work; only speech input is missing. After an update that was cut off the older one is there, and
# a user who removed it misses nothing.
speech_failed() {
    rm -f "$pending"
    if speech_off || docker image inspect orbitbot-speech >/dev/null 2>&1; then
        report 'done' 4 'Fertig' 1
        return
    fi
    report 'done' 4 'Spracheingabe einrichten' 1 'Die Spracheingabe konnte nicht installiert werden. Du kannst sie in den Einstellungen erneut installieren.'
}

# The setup was cut off and does not go on by itself.
give_up() {
    local step text
    if [[ $(reported state) == ready ]]; then
        # The note of the run that was cut off.
        image_room=$({ runuser -u "$service_user" -- cat "$status_file" 2>/dev/null || true; } |
            sed -nE 's/.*(,"imageWaits":\{[^{}]*\}).*/\1/p' | head -n 1)
        speech_failed
        return
    fi
    step=$(reported step) text=$(reported text)
    report failed "${step:-0}" "$text" 0 'Die Einrichtung wurde auf dem Server abgebrochen. Versuche es noch einmal.'
}

# systemd calls this whenever the unit has ended: killed or out of memory, the script itself can say nothing.
setup_stopped() {
    [[ -e $pending && $(reported state) =~ ^(running|ready)$ ]] || return 0
    case ${SERVICE_RESULT:-} in
        signal | core-dump | oom-kill | timeout | watchdog) return 0 ;; # Restart= starts it again.
    esac
    # Goes on at the next boot.
    [[ $(systemctl is-system-running 2>/dev/null || true) != stopping ]] || return 0
    # A run by hand is at work: the news is its own.
    take_lock || return 0
    give_up
}

run_background() {
    local log=/var/log/orbitbot-setup.log log_from step=0 text=''
    log_from=$(log_size)
    # Started over by setup_failed, the output already goes there.
    [[ -n ${ORBITBOT_SETUP_LOGS:-} ]] || exec > >(exec 9>&-; tee -a "$log") 2>&1
    set -o errtrace
    trap setup_failed ERR

    step=1; text='Systempakete installieren'
    report running "$step" "$text"
    wait_for_internet "$step"
    report running "$step" "$text"
    # Killed in the middle of a package, dpkg refuses everything until this is done.
    dpkg --force-confdef --force-confold --configure -a || true
    apt_update
    apt_install ca-certificates curl openssh-client
    # Browsers still name zones like Asia/Calcutta, which Ubuntu 24.04 moved to this package. Older
    # releases do not have it: there the names are in tzdata.
    apt_install tzdata-legacy || true

    step=2; text='Docker einrichten'
    report running "$step" "$text"
    if ! command -v docker >/dev/null; then
        apt_install docker.io
    fi
    # BuildKit for the images; the package name differs between releases. Also for a Docker that was there
    # before: Ubuntu's comes without it, and a setup that was cut off may have got only as far as Docker.
    docker buildx version >/dev/null 2>&1 || apt_install docker-buildx || apt_install docker-buildx-plugin
    systemctl enable --now docker.service

    tries=0
    step=3; text='Programme und Linux-Desktop für die Orbis laden'
    report running "$step" "$text"
    tidy_leftovers
    local context
    context=$(mktemp -d /tmp/orbitbot-sandbox.XXXXXX)
    cp -r "$repo/share/deploy/sandbox/." "$context/"
    install -m 0755 /usr/local/bin/botctl "$context/botctl"
    sandbox_image "$context" "$step" "$text"
    rm -rf -- "$context"
    # The Orbis can work now; speech input follows.
    report ready "$step" "$text" 1

    tries=0
    step=4; text='Spracheingabe einrichten'
    report ready "$step" "$text"
    if [[ -f $repo/share/deploy/speech/Dockerfile ]] &&
        ! speech_image "$repo/share/deploy/speech" "$step" "$text"; then
        trap - ERR
        speech_failed
        return 0
    fi
    trap - ERR
    after_build 1
    rm -f "$pending"
    local waits=''
    (( ! image_waits )) ||
        waits='Für das Update der Programme war nicht genug Platz. Die Orbis arbeiten mit den bisherigen Programmen weiter.'
    report 'done' "$step" 'Fertig' 1 "$waits" "$image_room"
}

if (( stopped )); then
    setup_stopped
    exit 0
fi
if (( background )); then
    if ! take_lock; then
        echo 'Another setup of OrbitBot is running.' >&2
        exit 0
    fi
    # systemd starts a setup that was killed again. Killed every time, it stops here; the button in the app
    # (a start by hand) counts from the beginning.
    restarts=$(systemctl show --property NRestarts --value orbitbot-setup.service 2>/dev/null || true)
    if (( ! by_hand && ${restarts:-0} > 2 )); then
        give_up
        exit 1
    fi
    run_background
    exit 0
fi

# ---------------------------------------------------------------- foreground part

# Ends the installation. The Mac app shows the first text (German; `apps/macos/ui/i18n.js` has the
# English one), the second is for a terminal: without --start nobody but a person reads along.
fail() {
    (( ! start )) || echo "::orbitbot-error $1"
    echo "$2" >&2
    exit 1
}

# One installation at a time. A connection that drops does not end the one that runs: the next try would stop
# OrbitBot under it, and the first would take that for a broken version and put its older database back.
install_lock=/run/orbitbot-install.lock
only_one() {
    exec 8>>"$install_lock"
    flock --exclusive --wait 600 8 ||
        fail 'Auf dem Server läuft schon eine Installation. Warte ein paar Minuten und versuche es noch einmal.' \
            'Another installation of OrbitBot is running on this server. Wait a few minutes and try again.'
}

# The newest three stay, or as many as asked for.
drop_old_versions() {
    local all=("$backup"/20??-??-??_??-??-??)
    while (( ${#all[@]} > ${1:-3} )); do
        rm -rf -- "${all[0]}"
        all=("${all[@]:1}")
    done
}

room_for_update() {
    room_mb=$(free_mb)
    if [[ -d $runtime ]] && (( $(free_mb "$runtime") < room_mb )); then room_mb=$(free_mb "$runtime"); fi
    (( room_mb >= update_mb ))
}

only_one
# Things no second try can fix are checked before anything changes on the server.
own_port=$(env_value PORT)
own_port=${own_port:-7420}
port_owner=$(ss -ltnpH "sport = :$own_port" | sed -n 's/.*users:(("\([^"]*\)".*/\1/p' | head -n 1)
if [[ -n $port_owner && $port_owner != orbitbotd ]]; then
    fail "Port $own_port wird auf dem Server schon von einem anderen Programm benutzt ($port_owner). Beende es zuerst." \
        "Port $own_port is already used by \"$port_owner\" on this server. Stop that program first."
fi
if [[ ! -e $env_file ]] && (( $(free_mb) < need_mb )); then
    free_gb=$(( $(free_mb) / 1000 ))
    fail "Auf dem Server sind nur $free_gb GB frei. OrbitBot braucht $((need_mb / 1000)) GB." \
        "The server has $free_gb GB of free disk space. OrbitBot needs $((need_mb / 1000)) GB."
fi
# MemTotal is a little less than the server was sold with: 2 GB show as about 1900 MB.
memory_mb() { awk '/^MemTotal:/ { print int($2 / 1024) }' /proc/meminfo; }
ram_mb=$(memory_mb)
if [[ ! -e $env_file ]] && (( ram_mb < 3500 )); then
    (( ram_mb >= 1700 )) ||
        fail "Der Server hat nur $ram_mb MB Arbeitsspeicher. OrbitBot braucht mindestens 2 GB, besser 4 GB." \
            "The server has only $ram_mb MB of memory. OrbitBot needs at least 2 GB, better 4 GB."
    echo "Warning: this server has $ram_mb MB of memory. 4 GB are recommended: with less, Orbis can stop in the middle of their work." >&2
    (( prebuilt )) || echo 'Building from source can run out of memory here.' >&2
fi
# An update writes the new programs, built from source a few GB; its image is checked on its own
# (`make_room`). On a full disk it would stop halfway with an error nobody understands.
# The database is copied before the change, and once more when the version before has to come back.
if [[ -e $env_file ]]; then
    database_mb=$({ du -cm "$data_dir"/orbitbot.sqlite* 2>/dev/null || true; } | awk 'END { print $1 + 0 }')
    update_mb=$(((prebuilt ? 1000 : 4000) + 2 * database_mb))
    # The older copies of the last updates must not be what stands in the way of every next one.
    room_for_update || { drop_old_versions 1; room_for_update; } ||
        fail "Auf dem Server sind nur $room_mb MB frei. OrbitBot braucht $update_mb MB." \
            "The server has $room_mb MB of free disk space. OrbitBot needs $update_mb MB."
fi
# The data belongs to the account the installed service runs as, and only that one can read it. The app
# always names its own default account: an update keeps the one that is there.
own_user=$({ sed -n 's/^User=//p' "$units/orbitbotd.service" 2>/dev/null || true; } | tail -n 1)
if [[ -n $own_user && $own_user != "$service_user" ]]; then
    if (( start )) && [[ $own_user =~ ^[a-z_][a-z0-9_-]*$ && $own_user != root ]]; then
        service_user=$own_user
    else
        # shellcheck disable=SC1111 # the quotes are part of the German text
        fail "OrbitBot läuft auf diesem Server mit dem Konto „${own_user}“. Installiere es mit demselben Konto." \
            "OrbitBot runs with the account \"$own_user\" on this server. Run this again with \"$own_user\" instead of \"$service_user\"."
    fi
fi

# Progress lines for the Mac app's setup: "::orbitbot-step <n>/<total> <text>".
step() { (( ! start )) || echo "::orbitbot-step $1/3 $2"; }

if (( ! prebuilt )); then
    apt_update
    apt_install build-essential ca-certificates curl git libsqlite3-dev libssl-dev musl-tools openssh-client pkg-config rustup
fi

step 1 'OrbitBot installieren'
# The unit's SupplementaryGroups=docker needs the group before Docker is installed.
getent group docker >/dev/null || groupadd --system docker
if ! id "$service_user" >/dev/null 2>&1; then
    useradd --create-home --shell /bin/bash "$service_user"
    # Remember that this installer made the account, so the uninstaller never deletes an
    # account (and its home folder) that existed before.
    install -d -m 0755 /etc/orbitbot
    printf '%s\n' "$service_user" > /etc/orbitbot/created-user
fi
IFS=: read -r _ _ uid _ _ service_home _ < <(getent passwd "$service_user")
if [[ $uid == 0 || ! $service_home =~ ^/[a-zA-Z0-9_/-]+$ ]]; then
    echo 'Use a non-root account with a standard home directory path.' >&2
    exit 1
fi
# Note when the installer is the one that gives the account Docker access, so the
# uninstaller takes back only that and not a membership that was there before.
if ! id -nG "$service_user" | tr ' ' '\n' | grep -qx docker; then
    install -d -m 0755 /etc/orbitbot
    : > /etc/orbitbot/added-docker-group
fi
usermod -a -G docker "$service_user"

staging=$(mktemp -d /tmp/orbitbot-install.XXXXXX)
# A copy that was cut off (a full disk) goes, too.
trap 'rm -rf -- "$staging" "${build_dir:-}" "$programs/.orbitbotd.new" "$programs/.botctl.new" "$runtime/prompts.new" "$units/orbitbotd.service.new"' EXIT
if (( prebuilt )); then
    orbitbotd=$repo/bin/orbitbotd
    botctl=$repo/bin/botctl
    prompts_source=$repo/share/prompts
else
    # Build the checked-out commit without giving the service account access to the private clone.
    git_repo=(git -c "safe.directory=$repo" -C "$repo")
    revision=$("${git_repo[@]}" rev-parse HEAD)
    build_dir=$(mktemp -d /tmp/orbitbot-build.XXXXXX)
    musl_target=$(uname -m)-unknown-linux-musl
    chown "$service_user" "$build_dir"
    "${git_repo[@]}" archive "$revision" > "$staging/source.tar"
    runuser -u "$service_user" -- tar -xf - -C "$build_dir" < "$staging/source.tar"
    tar -xf "$staging/source.tar" -C "$staging" share/prompts
    (
        cd "$build_dir"
        runuser -u "$service_user" -- env HOME="$service_home" /usr/bin/rustup toolchain install stable --profile minimal
        runuser -u "$service_user" -- env HOME="$service_home" /usr/bin/rustup target add --toolchain stable "$musl_target"
        runuser -u "$service_user" -- env HOME="$service_home" /usr/bin/cargo +stable build --release --locked --bin orbitbotd
        # Static botctl: the sandbox image's older glibc must not matter.
        runuser -u "$service_user" -- env HOME="$service_home" /usr/bin/cargo +stable build --release --locked --target "$musl_target" --bin botctl
    )
    orbitbotd=$build_dir/target/release/orbitbotd
    botctl=$build_dir/target/$musl_target/release/botctl
    prompts_source=$staging/share/prompts
fi
install -d -m 0755 "$runtime"
install -d -m 0700 -o "$service_user" "$runtime/data" "$runtime/workspace"
[[ -d $data_dir ]] || install -d -m 0700 -o "$service_user" "$data_dir"

# The name this server knows for the time zone $1. A Mac may still use an old one (Asia/Calcutta), which
# Ubuntu 24.04 only lists as a link in tzdata.zi. Fails for a zone it does not know at all.
known_zone() {
    local name=$1
    [[ -f $zoneinfo/$name ]] ||
        name=$(awk -v old="$name" '$1 == "L" && $3 == old { print $2; exit }' "$zoneinfo/tzdata.zi" 2>/dev/null) || return 1
    [[ -n $name && -f $zoneinfo/$name ]] || return 1
    echo "$name"
}
zoneinfo=/usr/share/zoneinfo

step 2 'Dienst einrichten'
install -d -m 0755 /etc/orbitbot
if [[ ! -e $env_file ]]; then
    install -m 0600 "$repo/.env.example" "$env_file"
    sed -i 's/^COMPUTER=local$/COMPUTER=docker/' "$env_file"
    sed -i 's|^PROMPTS_DIR=./share/prompts$|PROMPTS_DIR=./prompts|' "$env_file"
    if [[ -n $zone ]]; then
        if known=$(known_zone "$zone"); then
            sed -i "s|^TZ=.*|TZ=$known|" "$env_file"
        else
            echo "This server does not know the time zone $zone: TZ stays as it is in $env_file." >&2
        fi
    fi
fi
chown root:root "$env_file"
chmod 0600 "$env_file"

sed -e "s|@SERVICE_USER@|$service_user|g" -e "s|@SERVICE_HOME@|$service_home|g" \
    "$repo/share/deploy/orbitbotd.service" > "$staging/orbitbotd.service"

# The Mac app forwards its bridge socket to /run/orbitbot/mac/<mac-id>.sock (ADR 9). Only
# the service account may enter the folder (0700). The app connects as root, so sshd must
# create the socket as 0666 (StreamLocalBindMask 0111, else 0600 root: unusable for the
# service); the private folder is what keeps other accounts out. A reconnect replaces a
# stale socket (StreamLocalBindUnlink). A sleeping or offline Mac sends no goodbye: without
# ClientAlive sshd (default 0) keeps the dead session and its socket, so it drops the root
# tunnel after 3 unanswered probes of 30 s.
cat > "$staging/orbitbot-tmpfiles.conf" <<EOF
d /run/orbitbot 0700 $service_user $service_user -
d /run/orbitbot/mac 0700 $service_user $service_user -
EOF
install -m 0644 "$staging/orbitbot-tmpfiles.conf" /etc/tmpfiles.d/orbitbot.conf
systemd-tmpfiles --create /etc/tmpfiles.d/orbitbot.conf
# Reload keeps open SSH sessions, including the one running this installer. Ubuntu starts the service only
# with the first connection: until then there is nothing to reload, and it reads the new settings then.
reload_sshd() {
    if systemctl is-active --quiet ssh; then
        systemctl reload ssh
    elif systemctl is-active --quiet sshd; then
        systemctl reload sshd
    fi
}
if [[ -d /etc/ssh/sshd_config.d ]]; then
    # `sshd -t` wants this folder, which also comes only with the start of the service.
    install -d -m 0755 /run/sshd
    # Only the root login (the Mac app's tunnel) gets world-connectable sockets, not every account.
    printf 'StreamLocalBindUnlink yes\nMatch User root\n    StreamLocalBindMask 0111\n    ClientAliveInterval 30\n    ClientAliveCountMax 3\n' > "$staging/orbitbot-sshd.conf"
    install -m 0644 "$staging/orbitbot-sshd.conf" /etc/ssh/sshd_config.d/orbitbot.conf
    if ! sshd -t; then
        rm -f /etc/ssh/sshd_config.d/orbitbot.conf
        fail 'Der SSH-Dienst des Servers nimmt die Einstellungen von OrbitBot nicht an.' \
            'sshd rejected the OrbitBot settings; they were removed again.'
    fi
    reload_sshd
else
    echo 'No /etc/ssh/sshd_config.d: add StreamLocalBindUnlink yes, StreamLocalBindMask 0111, ClientAliveInterval 30 and ClientAliveCountMax 3 to sshd_config.' >&2
fi

harden_server() {
    # A fresh cloud image may have no package lists yet; both packages are usually preinstalled.
    # An install cut off in the middle (restart, lost connection) makes apt refuse everything until
    # dpkg has finished it.
    apt_install ufw unattended-upgrades || {
        dpkg --force-confdef --force-confold --configure -a || true
        apt_update && apt_install ufw unattended-upgrades
    }
    # Automatic security updates; needrestart (below) keeps them from restarting orbitbotd.
    printf 'APT::Periodic::Update-Package-Lists "1";\nAPT::Periodic::Unattended-Upgrade "1";\n' \
        > "$staging/20auto-upgrades"
    install -m 0644 "$staging/20auto-upgrades" /etc/apt/apt.conf.d/20auto-upgrades
    # orbitbotd listens on loopback and is reached through the SSH tunnel: only SSH stays open.
    # SSH is allowed before the firewall goes on, so the session running this cannot drop.
    ufw allow OpenSSH
    # OpenSSH means port 22; a server on another SSH port must keep that one too.
    for port in $(sshd -T 2>/dev/null | awk '$1 == "port" { print $2 }'); do
        ufw allow "$port/tcp"
    done
    ufw --force enable
    # Password login off only once a key can log in, or nobody could reach the server again.
    if [[ -s /root/.ssh/authorized_keys ]]; then
        printf 'PasswordAuthentication no\nKbdInteractiveAuthentication no\n' > "$staging/orbitbot-harden.conf"
        # 00- sorts before cloud-init's 50-cloud-init.conf, and sshd keeps the first value it reads.
        install -m 0644 "$staging/orbitbot-harden.conf" /etc/ssh/sshd_config.d/00-orbitbot-harden.conf
        if ! sshd -t; then
            rm -f /etc/ssh/sshd_config.d/00-orbitbot-harden.conf
            echo 'sshd rejected the hardening; password login stays on.' >&2
        else
            reload_sshd
        fi
    else
        echo 'No SSH key for root yet: password login stays on.' >&2
    fi
}
if (( harden )); then
    harden_server
fi

# Ubuntu's nightly updates restart services through needrestart. A restart aborts running Orbis,
# so OrbitBot is left out; it restarts with the next OrbitBot update.
if [[ -d /etc/needrestart/conf.d ]]; then
    # shellcheck disable=SC2016 # $nrconf is Perl, not a shell variable
    printf '%s\n' '$nrconf{override_rc}{qr(^orbitbot(d|-setup)\.service$)} = 0;' > "$staging/orbitbot-needrestart.conf"
    install -m 0644 "$staging/orbitbot-needrestart.conf" /etc/needrestart/conf.d/orbitbot.conf
fi

if [[ -n $domain ]]; then
    apt_install caddy
    sed -e "s|<domain>|$domain|g" -e "s|localhost:7420|localhost:$own_port|g" "$repo/share/deploy/Caddyfile.example" > "$staging/Caddyfile"
    caddy validate --config "$staging/Caddyfile" --adapter caddyfile
    install -m 0644 "$staging/Caddyfile" /etc/caddy/orbitbot.Caddyfile
    echo 'Caddy config staged at /etc/caddy/orbitbot.Caddyfile. Set AUTH_PASSWORD before activating it.'
fi

# The background part as a unit that goes on until it is through: it is still pending after a failure, and
# "Try again" in the app starts it. An installation by hand needs it, too, before its long part can fail.
plan_setup() {
    # For the way back (`unplan_setup`).
    had_pending=0
    [[ ! -e $pending ]] || had_pending=1
    runuser -u "$service_user" -- cat "$status_file" > "$staging/setup.json" 2>/dev/null || true
    # Cut off from here on, an unfinished setup would never go on.
    trap '' HUP INT PIPE TERM
    # Stopped for the new one: that is no end the app should hear of.
    rm -f "$pending"
    systemctl stop orbitbot-setup.path orbitbot-setup.service 2>/dev/null || true
    # A unit on disk, not a transient one: when the server or the Mac with the VM restarts
    # in the middle, the setup goes on at the next boot instead of standing still for good.
    cat > "$units/orbitbot-setup.service" <<EOF
[Unit]
Description=OrbitBot background setup
Wants=network-online.target
After=network-online.target
ConditionPathExists=$pending

[Service]
Type=exec
ExecStart=/bin/bash "$repo/share/deploy/install-server.sh" $service_user --background
ExecStopPost=/bin/bash "$repo/share/deploy/install-server.sh" $service_user --stopped
# Killed (out of memory), not failed: a failure is the script's own to report.
Restart=on-abnormal
RestartSec=10

[Install]
WantedBy=multi-user.target
EOF
    # A setup that failed starts again when the app asks: the server has no root rights, it only
    # writes this file (`POST /api/setup/retry`); the file also tells it that a unit waits for that.
    # A finished setup is not repeated (the condition).
    cat > "$units/orbitbot-setup.path" <<EOF
[Unit]
Description=OrbitBot setup, asked for again in the app

[Path]
PathChanged=${data_dir//%/%%}/setup-retry

[Install]
WantedBy=multi-user.target
EOF
    runuser -u "$service_user" -- touch "$data_dir/setup-retry"
    : > "$pending"
    systemctl daemon-reload
    systemctl enable --quiet orbitbot-setup.service orbitbot-setup.path
    trap - HUP INT PIPE TERM
}

# The version before stays, and with it the state its setup was in.
unplan_setup() {
    if [[ -s $staging/setup.json ]]; then
        # shellcheck disable=SC2016 # $1 is for the inner shell, not this one
        runuser -u "$service_user" -- sh -c 'cat > "$1.tmp" && chmod 0644 "$1.tmp" && mv -f "$1.tmp" "$1"' _ \
            "$status_file" < "$staging/setup.json" ||
            had_pending=1 # A full disk: "running" stays in the file, so the setup has to run and end it.
    else
        runuser -u "$service_user" -- rm -f "$status_file"
    fi
    if (( had_pending )); then
        systemctl start --no-block orbitbot-setup.service
    else
        rm -f "$pending"
    fi
}

# ---------------------------------------------------------------- the change to the new version

# Keeps what an update replaces, and the database as this version leaves it, in the folder $kept. OrbitBot is
# stopped, so the parts of the database belong together. A new server has nothing to keep.
kept=''
keep_version() {
    local file name part
    [[ -f $units/orbitbotd.service || -e $data_dir/orbitbot.sqlite ]] || return 0
    name=$backup/$(date +%Y-%m-%d_%H-%M-%S)
    part=$name.part
    rm -rf -- "$backup"/*.part
    install -d -m 0700 "$backup" "$part" || return 1
    for file in "$programs/orbitbotd" "$programs/botctl" "$runtime/prompts" "$units/orbitbotd.service"; do
        [[ ! -e $file ]] || cp -Rp -- "$file" "$part/" || return 1
    done
    # Read as the service account: it could plant a link in its folder.
    for file in orbitbot.sqlite orbitbot.sqlite-wal; do
        [[ ! -e $data_dir/$file ]] ||
            runuser -u "$service_user" -- cat "$data_dir/$file" > "$part/$file" || return 1
    done
    sync || true
    mv -- "$part" "$name" || return 1
    kept=$name
}

# Puts a version in its place: orbitbotd, botctl, prompts and unit. Everything is copied first and then
# renamed, so a full disk changes nothing (`placed` stays 0) and a running program is never "busy".
place_version() {
    placed=0
    rm -rf -- "$runtime/prompts.new"
    install -m 0755 "$1" "$programs/.orbitbotd.new" &&
        install -m 0755 "$2" "$programs/.botctl.new" &&
        cp -R -- "$3" "$runtime/prompts.new" &&
        chmod -R u=rwX,go=rX "$runtime/prompts.new" &&
        install -m 0644 "$4" "$units/orbitbotd.service.new" &&
        placed=1 &&
        mv -f "$programs/.orbitbotd.new" "$programs/orbitbotd" &&
        mv -f "$programs/.botctl.new" "$programs/botctl" &&
        rm -rf -- "$runtime/prompts" &&
        mv -f "$runtime/prompts.new" "$runtime/prompts" &&
        mv -f "$units/orbitbotd.service.new" "$units/orbitbotd.service" &&
        systemctl daemon-reload &&
        systemctl enable --quiet orbitbotd.service
}

# The database of $kept comes back. What the new version made of it is not deleted: it stays beside it as
# failed-update.sqlite until an update works.
restore_database() {
    local file
    [[ -f $kept/orbitbot.sqlite ]] || return 0
    for file in orbitbot.sqlite orbitbot.sqlite-wal; do
        [[ -f $kept/$file ]] || continue
        # shellcheck disable=SC2016 # $1 is for the inner shell, not this one
        runuser -u "$service_user" -- sh -c 'umask 077 && cat > "$1"' _ "$data_dir/$file.back" < "$kept/$file" || {
            runuser -u "$service_user" -- rm -f "$data_dir/orbitbot.sqlite.back" "$data_dir/orbitbot.sqlite-wal.back"
            return 1
        }
    done
    # shellcheck disable=SC2016 # $1 is for the inner shell, not this one
    runuser -u "$service_user" -- sh -c '
        cd "$1" || exit 1
        rm -f orbitbot.sqlite-shm failed-update.sqlite failed-update.sqlite-wal failed-update.sqlite-shm
        [ ! -e orbitbot.sqlite-wal ] || mv -f orbitbot.sqlite-wal failed-update.sqlite-wal || exit 1
        # A second name and then one rename: without a database, even for a moment, a server that goes down
        # right then would come back with an empty one.
        [ ! -e orbitbot.sqlite ] || ln orbitbot.sqlite failed-update.sqlite ||
            mv -f orbitbot.sqlite failed-update.sqlite || exit 1
        mv -f orbitbot.sqlite.back orbitbot.sqlite || exit 1
        [ ! -e orbitbot.sqlite-wal.back ] || mv -f orbitbot.sqlite-wal.back orbitbot.sqlite-wal' _ "$data_dir"
}

healthy() {
    # Bash's own TCP client: a fresh server may not have curl yet.
    exec 3<>"/dev/tcp/$host/${port:-7420}" || return 1
    printf 'GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n' >&3
    # A server that accepts the connection but never answers must not hang the installer.
    timeout 5 grep -q '"ok":true' <&3
    local found=$?
    exec 3>&-
    return $found
}

# Waits until OrbitBot answers. With a text it also reports that, so nobody takes the waiting setup for dead.
wait_for_server() {
    local _
    for _ in $(seq 1 60); do
        [[ -z ${1:-} ]] || report running 0 "$1" || true
        if healthy 2>/dev/null; then return 0; fi
        sleep 1
    done
    return 1
}

# The version before runs again, with its database. False when it does not.
go_back() {
    local restored=1
    [[ -n $kept && -f $kept/orbitbotd && -f $kept/botctl && -d $kept/prompts && -f $kept/orbitbotd.service ]] || return 1
    systemctl stop orbitbotd.service || true
    # Without it the version before starts with the database as it is now.
    restore_database || restored=0
    place_version "$kept/orbitbotd" "$kept/botctl" "$kept/prompts" "$kept/orbitbotd.service" || restored=0
    unplan_setup || true
    systemctl reset-failed orbitbotd.service 2>/dev/null || true
    systemctl start orbitbotd.service || true
    wait_for_server || return 1
    (( restored )) || return 1
    # The same as what runs now. The copies of older versions stay.
    rm -rf -- "$kept"
}

no_backup='Das Update ließ sich nicht vorbereiten. Prüfe den freien Speicher auf dem Server. Es bleibt bei der bisherigen Version.'
no_backup_detail="The new version or the copy of the one before (in $backup) could not be written. Check the free disk space. The version before stays."

# Nothing has changed yet: OrbitBot goes on as it was.
stay() {
    rm -rf -- "$backup"/*.part ${kept:+"$kept"}
    unplan_setup || true
    systemctl start orbitbotd.service || true
    problem=$no_backup detail=$no_backup_detail
}

# Changes to the new version. When that does not answer, the one before comes back. Its caller asks for the
# result, so no error ends it halfway: `problem` and `detail` say what went wrong.
change_version() {
    local reason since placed=0
    report running 0 'Einrichtung startet' || true
    systemctl stop orbitbotd.service 2>/dev/null || true
    if ! keep_version; then
        stay
        return 1
    fi
    # Only what this start says: an older try can be a few lines above.
    since="@$(date +%s)"
    if place_version "$orbitbotd" "$botctl" "$prompts_source" "$staging/orbitbotd.service" &&
        systemctl start orbitbotd.service && wait_for_server 'Einrichtung startet'; then
        drop_old_versions
        runuser -u "$service_user" -- rm -f "$data_dir"/failed-update.sqlite* || true
        return 0
    fi
    if (( ! placed )) && [[ -n $kept ]]; then
        stay
        return 1
    fi
    journalctl -u orbitbotd.service --since "$since" -n 30 --no-pager >&2 || true
    reason=$(journalctl -u orbitbotd.service --since "$since" -n 30 --no-pager -o cat | grep '^ERROR ' | tail -n 1 | cut -c1-300) || true
    if go_back; then
        problem="Die neue Version antwortet nach dem Start nicht${reason:+ ($reason)}. Die bisherige Version läuft wieder, mit deinen Daten."
        detail="The new version did not answer after the start. The version before runs again, with your data. $reason"
    else
        # Whatever is there now: stopped for good would be worse.
        systemctl start orbitbotd.service || true
        problem="OrbitBot antwortet nach dem Start nicht${reason:+ ($reason)}."
        detail="OrbitBot did not answer after the start. ${kept:+The version before and its database are in $kept. }$reason"
    fi
    drop_old_versions
    return 1
}

start_new_version() {
    local problem='' detail='' works=1
    # OrbitBot stands still for a moment: a connection that drops now must not leave it like that.
    trap '' HUP INT PIPE TERM
    change_version || works=0
    trap - HUP INT PIPE TERM
    (( works )) || fail "$problem" "$detail"
}

# Not earlier: harden_server uses the same name for the SSH ports.
port=$(env_value PORT)
host=$(env_value HOST)
case $host in '' | localhost | 0.0.0.0 | ::) host=127.0.0.1 ;; esac

if (( ! start )); then
    # Manual installation: the long part runs here, then the operator starts the service. An update of a
    # service that runs starts the new version at once.
    by_hand=1
    plan_setup
    if ! take_lock; then
        echo 'Another setup of OrbitBot is running. Wait for it, then run this again.' >&2
        exit 1
    fi
    systemctl start orbitbot-setup.path
    if systemctl is-active --quiet orbitbotd.service; then
        start_new_version
    else
        keep_version || fail "$no_backup" "$no_backup_detail"
        place_version "$orbitbotd" "$botctl" "$prompts_source" "$staging/orbitbotd.service"
        drop_old_versions
    fi
    exec 8>&- # The long part has its own lock.
    run_background
    echo "Set options in $env_file, then start or restart orbitbotd.service."
    exit 0
fi

step 3 'OrbitBot starten'
# Before the start: a server that goes down in between then finishes the setup at the next boot, and "Try
# again" works from the first moment.
plan_setup
systemctl start orbitbot-setup.path
start_new_version
systemctl start orbitbot-setup.service
echo '::orbitbot-done'
