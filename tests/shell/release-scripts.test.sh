#!/usr/bin/env bash
# Regression tests for the release and docs scripts. Runs offline in a throwaway folder.
# Usage: bash tests/shell/release-scripts.test.sh
set -euo pipefail

# Numbers with a point, also on a computer set to German: the installer sets this itself.
export LC_ALL=C
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
failures=0
pass() { printf 'ok   %s\n' "$1"; }
fail() { printf 'FAIL %s\n' "$1" >&2; failures=$((failures + 1)); }

# A tiny repository with the link checker and the gitleaks config the export script needs.
make_repo() {
    local dir=$1
    mkdir -p "$dir/.github/scripts"
    cp "$repo/.github/scripts/check-md-links.sh" "$dir/.github/scripts/"
    cp "$repo/.gitleaks.toml" "$dir/"
    git init -q "$dir"
}
commit_all() {
    git -C "$1" add -A
    git -C "$1" -c user.name=t -c user.email=t@example.com commit -qm test
}

# --- check-md-links.sh: GitHub's heading anchors keep link text and non-ASCII letters.
md=$work/md
make_repo "$md"
cat > "$md/a.md" <<'MD'
# Title

## See [ADR 2](b.md) first

## Aufträge

## Über uns

## Plan – Schritt 1

## A → B § 2

[one](#see-adr-2-first) [two](#aufträge) [three](#über-uns) [four](#plan--schritt-1) [five](b.md#b) [six](#a--b--2)
MD
printf '# B\n' > "$md/b.md"
commit_all "$md"
if out=$(cd "$md" && bash .github/scripts/check-md-links.sh 2>&1); then
    pass 'check-md-links: anchors of headings with links and umlauts resolve'
else
    fail "check-md-links: anchors of headings with links and umlauts must resolve: $out"
fi
printf '[bad](#nope)\n' >> "$md/a.md"
if (cd "$md" && bash .github/scripts/check-md-links.sh) >/dev/null 2>&1; then
    fail 'check-md-links: a missing heading must still fail'
else
    pass 'check-md-links: a missing heading still fails'
fi

# --- uninstall-server.sh: every container OrbitBot starts goes before its images, so a pay or
# speech container that still runs cannot make `docker rmi` fail and abort the uninstall
# halfway. The script needs root, so only its Docker block runs here, against a fake docker
# that refuses to remove an image a container still uses (like the real one).
fake=$work/fake-docker
mkdir -p "$fake/bin"
cat > "$fake/bin/docker" <<'SH'
#!/usr/bin/env bash
# Containers: "id image name label" per line in $STATE/containers; images: "id repo label".
set -euo pipefail
c=$STATE/containers i=$STATE/images
if [[ -e $STATE/daemon-down ]]; then
    echo 'Cannot connect to the Docker daemon. Is the docker daemon running?' >&2
    exit 1
fi
case $1 in
    info) ;;
    ps)
        filter=$4
        case $filter in
            label=*=*) want=${filter#label=}; awk -v w="$want" '$4 == w { print $1 }' "$c" ;;
            label=*) want=${filter#label=}; awk -v w="$want" 'index($4, w "=") == 1 { print $1 }' "$c" ;;
            name=*) want=${filter#name=}; awk -v w="${want#^}" 'index($3, w) == 1 { print $1 }' "$c" ;;
        esac ;;
    rm) shift 2; for id in "$@"; do awk -v id="$id" '$1 != id' "$c" > "$c.new"; mv "$c.new" "$c"; done ;;
    images)
        if [[ $2 == -q && $3 == --filter ]]; then
            awk -v l="${4#label=}" '$3 == l { print $1 }' "$i"
        else
            awk -v r="$3" '$2 == r { print $1 }' "$i"
        fi ;;
    rmi)
        shift 2
        for id in "$@"; do
            repo=$(awk -v id="$id" '$1 == id { print $2 }' "$i")
            if awk -v r="$repo" '$2 == r { found = 1 } END { exit !found }' "$c"; then
                echo "conflict: unable to delete $id (cannot be forced) - image is being used by running container" >&2
                exit 1
            fi
            awk -v id="$id" '$1 != id' "$i" > "$i.new"; mv "$i.new" "$i"
        done ;;
esac
SH
chmod +x "$fake/bin/docker"
export STATE=$fake
printf '%s\n' 'c1 orbitbot-sandbox orbitbot-ab12cd34 orbitbot.managed=orbitbot' \
    'c2 orbitbot-sandbox orbitbot-pay-o7 orbitbot.pay=orbitbot' \
    'c3 orbitbot-speech orbitbot-speech-x1 -' > "$fake/containers"
printf '%s\n' 'i1 orbitbot-sandbox orbitbot.image' 'i2 orbitbot-speech -' > "$fake/images"
docker_block=$(awk '/^if command -v docker/ { on = 1 } on { print } on && /^fi$/ { exit }' \
    "$repo/share/deploy/uninstall-server.sh")
if out=$(PATH=$fake/bin:$PATH bash -euo pipefail -c "$docker_block" 2>&1) && [[ ! -s $fake/containers && ! -s $fake/images ]]; then
    pass 'uninstall-server: running pay and speech containers are removed before their images'
else
    fail "uninstall-server: running pay and speech containers must not stop the uninstall: $out"
fi
: > "$fake/daemon-down"
if out=$(PATH=$fake/bin:$PATH bash -euo pipefail -c "$docker_block" 2>&1); then
    pass 'uninstall-server: a stopped Docker daemon does not abort the uninstall'
else
    fail "uninstall-server: a stopped Docker daemon must not abort the uninstall: $out"
fi
rm -f "$fake/daemon-down"

# --- uninstall-server.sh as a whole, on a copy whose folders all lie in the throwaway folder. Every program
# that would reach the system is a stand-in; without one the copy refuses to run.
gone() { # $1 the account of the service, $2 DATA_DIR, $3 the account the user names, $4 its folder
    at=$work/gone-$4
    mkdir -p "$at/bin" "$at/etc/systemd/system" "$at/etc/orbitbot" "$at/opt/orbitbot/data" "$at/srv/orbis" "$at/tmp"
    printf 'User=%s\n' "$1" > "$at/etc/systemd/system/orbitbotd.service"
    printf 'DATA_DIR=%s\n' "${2//@/$at}" > "$at/etc/orbitbot/orbitbot.env"
    for tool in systemctl docker sshd userdel gpasswd xargs; do
        printf '#!/bin/sh\nexit 0\n' > "$at/bin/$tool"
    done
    printf '#!/bin/sh\nexit 1\n' > "$at/bin/id"
    chmod +x "$at/bin/"*
    sed -E -e "s#(^|[[:space:]\"'=!])/(etc|opt|usr|run|var|tmp)(/|[[:space:]])#\\1$at/\\2\\3#g" -e 's/EUID != 0/0/' \
        "$repo/share/deploy/uninstall-server.sh" > "$at/uninstall.sh"
    if sed -e '/^ *#/d' -e "s#$at/##g" "$at/uninstall.sh" | grep -E '(^|[^[:alnum:]_.-])/(etc|opt|usr|run|var|tmp)(/|[[:space:]]|$)'; then
        echo 'A folder of the system is left in the copy: it does not run.'
        return 1
    fi
    PATH=$at/bin:/usr/bin:/bin bash "$at/uninstall.sh" "$3" --yes 2>&1
}
out=$(gone bob data orbitbot account) && fail "uninstall-server: another account must stop it: $out"
at=$work/gone-account
if [[ $out == *'"bob"'* && -e $at/opt/orbitbot/data && -e $at/etc/orbitbot/orbitbot.env ]]; then
    pass 'uninstall-server: with the wrong account it names the right one and removes nothing'
else
    fail "uninstall-server: with the wrong account it must name the right one and remove nothing: $out"
fi
out=$(gone orbitbot '"@/srv/orbis"' orbitbot elsewhere) || fail "uninstall-server: it must end well: $out"
at=$work/gone-elsewhere
if [[ $out == *"$at/srv/orbis"* && -e $at/srv/orbis && ! -e $at/opt/orbitbot && ! -e $at/etc/orbitbot ]]; then
    pass 'uninstall-server: data in a folder of the user stays and is named'
else
    fail "uninstall-server: data in a folder of the user must stay and be named: $out"
fi
out=$(gone orbitbot ./data orbitbot usual) || fail "uninstall-server: it must end well: $out"
if [[ $out == *'OrbitBot was removed.' && $out != *DATA_DIR* ]]; then
    pass 'uninstall-server: the usual data folder goes without a word'
else
    fail "uninstall-server: the usual data folder must go without a word: $out"
fi

# --- install-server.sh: the health check reads PORT the way systemd's EnvironmentFile does,
# so PORT="7421" (quotes, spaces) is port 7421, not a port named '"7421"' that never answers.
take() { sed -n "/^$1() {/,/^}/p" "$repo/share/deploy/install-server.sh"; }
port_lines="$(take env_value)"$'\n'$(grep '^port=' "$repo/share/deploy/install-server.sh")
for case in 'PORT=7421|7421' 'PORT="7421"|7421' "PORT='7421'|7421" 'PORT= 7421 |7421' 'HOST=x|7420' $'PORT=1\nPORT="7422"|7422'; do
    printf '%s\n' "${case%|*}" > "$work/env"
    got=$(env_file=$work/env bash -euo pipefail -c "$port_lines"$'\n''echo "${port:-7420}"' 2>&1 || true)
    if [[ $got == "${case##*|}" ]]; then
        pass "install-server: ${case%|*} gives port ${case##*|}"
    else
        fail "install-server: ${case%|*} must give port ${case##*|}, got '$got'"
    fi
done

# The data folder is a setting, too: the progress of the setup and the copy of the database follow it.
data_lines="$(take env_value)"$'\n'$(sed -n '/^data_dir=\$(env_value/,/^status_file=/p' "$repo/share/deploy/install-server.sh")
for case in 'DATA_DIR=./data|/opt/orbitbot/data' 'X=1|/opt/orbitbot/data' 'DATA_DIR="/srv/orbit bot/"|/srv/orbit bot'; do
    printf '%s\n' "${case%|*}" > "$work/env"
    got=$(env_file=$work/env runtime=/opt/orbitbot bash -euo pipefail -c "$data_lines"$'\n''echo "$status_file"' 2>&1 || true)
    if [[ $got == "${case##*|}/setup.json" ]]; then
        pass "install-server: ${case%|*} gives the folder ${case##*|}"
    else
        fail "install-server: ${case%|*} must give the folder ${case##*|}, got '$got'"
    fi
done

# --- install-server.sh: functions of the background part, taken from the script.

# Docker pads the step ("[ 2/10]"); without that the progress stood still for minutes.
share=$(take build_share)
for case in '#8 [ 2/10] RUN apt-get|0.15' '#8 [2/10] RUN x|0.15' '#8 [stage-0  2/10] RUN x|0.15' \
    '#8 [10/10] RUN x|0.95' '#1 [internal] load build definition|' '#9 DONE 1/2|' 'a[1/0]|'; do
    got=$(bash -euo pipefail -c "$share"$'\n''build_share "$1"' _ "${case%|*}" 2>&1 || true)
    if [[ $got == "${case##*|}" ]]; then
        pass "install-server: \"${case%|*}\" is share \"${case##*|}\""
    else
        fail "install-server: \"${case%|*}\" must be share \"${case##*|}\", got \"$got\""
    fi
done

# A step that loads hundreds of MB moves the bar with every package, never back, and a silent one still
# reports: the setup looked dead for minutes on a slow line.
follow="$(take build_share)"$'\n'"$(take kilobytes)"$'\n'"$(take follow_build)"
follow+=$'\n''report() { echo "$1 $2 $4" >&2; }; follow_build running 3 text 1'
got=$(printf '%s\n' '#7 [ 1/10] RUN x' '#7 1.5 ::share 0.5' '#7 1.6 echo ::share 0.9' | bash -euo pipefail -c "$follow" 2>&1 >/dev/null | uniq || true)
if [[ $got == $'running 3 0.05\nrunning 3 0.09' || $got == $'running 3 0.05\nrunning 3 0.10' ]]; then
    pass 'install-server: a step that says how far it is moves the bar'
else
    fail "install-server: a step that says how far it is must move the bar: $got"
fi
got=$(printf '%s\n' '#8 [ 2/10] RUN apt-get' '#8 3.21 Need to get 41.0 MB/52.0 MB of archives.' \
    '#8 3.40 Get:1 http://deb.debian.org/debian bookworm/main amd64 a amd64 1.2 [20.5 MB]' \
    '#8 3.41 Get:2 http://deb.debian.org/debian bookworm/main amd64 b amd64 1.2 [512 B]' \
    '#8 9.02 Get:3 http://deb.debian.org/debian bookworm/main amd64 c amd64 1.2 [20,500 kB]' \
    '#8 9.10 Need to get 10 kB of archives.' '#8 9.20 Get:1 http://x y [5 kB]' '#9 [ 3/10] RUN npm' |
    bash -euo pipefail -c "$follow" 2>&1 >/dev/null | uniq || true) # a slow machine reports the same share twice
if [[ $got == $'running 3 0.15\nrunning 3 0.20\nrunning 3 0.24\nrunning 3 0.25' ]]; then
    pass 'install-server: a download inside a step moves the bar, never back'
else
    fail "install-server: the progress inside a step is wrong: $got"
fi
# The bash 3.2 of macOS cannot tell a timeout from the end; the installer runs on Ubuntu.
if (( BASH_VERSINFO[0] >= 4 )); then
    got=$({ echo '#8 [ 2/10] RUN x'; sleep 2.5; printf '#9 [ 3/1'; sleep 1.5; echo '0] RUN y'; } |
        bash -euo pipefail -c "$follow" 2>&1 >/dev/null || true)
    if [[ $(grep -c '^running 3 0.15$' <<< "$got") -ge 3 && $got == *$'\nrunning 3 0.25' ]]; then
        pass 'install-server: a silent step still reports, a line in two parts stays one'
    else
        fail "install-server: a silent step must still report, got: $got"
    fi
fi

# Without internet the app hears why at once, and the setup goes on by itself.
net=$work/net
mkdir -p "$net/bin"
printf '#!/bin/sh\n[ "$1" = indextargets ] && echo http://192.0.2.1:9/ubuntu\nexit 0\n' > "$net/bin/apt-get"
printf '#!/bin/sh\nexit 0\n' > "$net/bin/apt-config"
# Offline twice, then online.
printf '#!/bin/sh\necho x >> "%s/tries"\n[ "$(wc -l < "%s/tries")" -ge 3 ]\n' "$net" "$net" > "$net/bin/timeout"
printf '#!/bin/sh\nexit 0\n' > "$net/bin/sleep"
chmod +x "$net/bin/"*
got=$(PATH=$net/bin:$PATH bash -euo pipefail -c "$(take online)"$'\n'"$(take state_of)"$'\n'"$(take wait_for_internet)"$'\n''
    report() { echo "$1 $2 $3"; }
    reported() { :; }
    wait_for_internet 1; echo on' 2>&1 || true)
want=$'running 1 Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter\nrunning 1 Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter\non'
if [[ $got == "$want" ]]; then
    pass 'install-server: without internet it says so and goes on once it is there'
else
    fail "install-server: without internet it must say so and go on: $got"
fi

# A step that fails: without internet it waits and starts over; with internet it starts over twice (the line
# is often back before apt gives up), then the app hears a sentence and no text of Docker. A full disk is
# never tried again.
parts=$(sed -n '/^state_of()/p; /^disk_full()/p; /^tries=/p; /^log_size()/p; /^this_try()/p' "$repo/share/deploy/install-server.sh")
for part in online wait_for_internet another_try docker_is_ours prune_cache setup_failed; do parts+=$'\n'$(take "$part"); done
mkdir -p "$net/share/deploy"
printf 'echo "again $* $ORBITBOT_SETUP_LOGS $ORBITBOT_SETUP_TRIES${ORBITBOT_SETUP_BY_HAND#0}"\n' > "$net/share/deploy/install-server.sh"
# A step fails: the log ends with $1, $2 MB are free, $3 tries were made, the sites answer from try $4 on.
failed_step() {
    printf '%s\n' "$1" > "$net/log"
    : > "$net/tries"
    printf '#!/bin/sh\necho x >> "%s/tries"\n[ "$(wc -l < "%s/tries")" -ge %s ]\n' "$net" "$net" "$4" > "$net/bin/timeout"
    printf '#!/bin/sh\necho "docker $*" >&2\n[ "$1" != run ] || [ -n "$OLD_IMAGE" ]\n' > "$net/bin/docker"
    chmod +x "$net/bin/docker"
    PATH=$net/bin:$PATH log=$net/log log_from=${5:-0} by_hand=${6:-0} repo=$net service_user=svc step=3 text=T ORBITBOT_SETUP_TRIES=$3 free=$2 pending=$net/pending \
        bash -euo pipefail -c "$parts"$'\n''
        report() { echo "$1 $2 $3 $4 ${5:-}"; }
        reported() { echo 0.4; }
        free_mb() { echo "$free"; }; docker_free_mb() { echo "$free"; }; image_need_mb() { echo 8000; }
        trap setup_failed ERR
        false' 2>&1 || true
}
again='running 3 Das hat nicht geklappt. OrbitBot versucht es gleich noch einmal 0.4 '
dropped='failed 3 T 0 Ein Download ist mehrmals abgebrochen. Prüfe die Internetverbindung des Servers und versuche es noch einmal.'
full='failed 3 T 0 Der Speicher des Servers ist voll.'
check_step() { # name, wanted, got
    if [[ $3 == "$2" ]]; then pass "install-server: $1"; else fail "install-server: $1, got: $3"; fi
}
held='E: Unable to correct problems, you have held broken packages.'
check_step 'a step that loses the internet starts over once it is back' \
    $'running 3 Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter 0.4 \nagain svc --background 1 0' \
    "$(failed_step "$held" 9000 0 3)"
check_step 'a step that fails with internet starts over' "$again"$'\nagain svc --background 1 1' "$(failed_step "$held" 9000 0 1)"
check_step 'and a second time' "$again"$'\nagain svc --background 1 2' "$(failed_step "$held" 9000 1 1)"
check_step 'then it says that a download broke off' "$dropped" "$(failed_step 'E: Failed to fetch http://x  Connection timed out' 9000 2 1)"
got=$(failed_step 'ERROR: failed to solve: process "/bin/sh -c x" did not complete' 9000 2 1)
if [[ $got == 'failed 3 T 0 Die Einrichtung ist mehrmals an derselben Stelle gescheitert.'* && $got != *solve* ]]; then
    pass 'install-server: any other failure is a sentence, too'
else
    fail "install-server: any other failure must be a sentence: $got"
fi
check_step 'a full disk fails at once' "$full" "$(failed_step x 100 0 1 | grep -v '^docker')"
check_step 'also when the build has cleared the space again' "$full" "$(failed_step 'write /x: no space left on device' 9000 0 1)"

export OLD_IMAGE=1
got=$(failed_step 'write /x: no space left on device' 9000 0 1 | grep -v '^docker')
unset OLD_IMAGE
if [[ $got == 'done 4 Fertig 1 Das Update der Programme hat'* || $got == 'done 4 Fertig 1 Für das Update'* ]]; then
    pass 'install-server: a failed update is no failed server while the old image starts'
else
    fail "install-server: a failed update must end as done: $got"
fi

# The log keeps the try before, whose full disk the user has cleared since.
before=$'write /x: no space left on device\n'
check_step 'a full disk of an earlier try counts no more' "$again"$'\nagain svc --background 1 1' \
    "$(failed_step "$before$held" 9000 0 1 "${#before}")"

# Started over, a run by hand stays one: no unit does its work.
check_step 'a run by hand starts over as one' "$again"$'\nagain svc --background 1 1 by hand' \
    "$(failed_step "$held" 9000 0 1 0 ' by hand')"

# A build runs three times at most, and its bar goes on where it was.
got=$(PATH=$net/bin:$PATH log=$net/log bash -euo pipefail -c "$parts"$'\n'"$(take build_image)"$'\n''
    timeout() { shift 2; "$@"; }
    docker() { echo "docker $*" >&2; echo "failed" >> "$log"; return 1; }
    online() { true; }; free_mb() { echo 9000; }
    report() { echo "$1 $2 $4"; }; reported() { echo 0.4; }
    follow_build() { cat; echo "follow $1 $2 $5"; }
    echo "no space left on device" > "$log"; step=4
    build_image tag dir 4 T DAY=1 || echo over' 2>&1 || true)
one=$'docker build --progress plain --build-arg DAY=1 --tag tag dir\nfollow ready 4 0.4'
check_step 'a build runs three times at most' "$one"$'\nready 4 0.4\n'"$one"$'\nready 4 0.4\n'"$one"$'\nover' "$got"

# The image in use stays until the new one is built and starts, and too little room keeps it.
images=$work/images
mkdir -p "$images/bin"
cat > "$images/bin/docker" <<'SH'
#!/bin/sh
echo "$*" >> "$IMAGES/calls"
case "$*" in
    "run "*"--entrypoint df"*) printf 'header\nfs 1 1 %s 1%% /\n' "$(($(cat "$IMAGES/free") * 1024))" ;;
    "run "*) [ ! -e "$IMAGES/broken" ] ;;
    "image inspect orbitbot-speech") [ ! -e "$IMAGES/no-speech" ] ;;
    "image inspect --format {{.Size}}"*) echo 1241640253 ;;
    "image inspect --format {{.Id}}"*) echo sha256:new ;;
    "ps -aq "*) printf 'c1\nc2\n' ;;
    "inspect --format {{.Image}} c1") echo sha256:old ;;
    "inspect --format {{.Image}} c2") echo sha256:new ;;
    "history "*) printf '3000000000\n328925696\n' ;;
    "image ls --quiet"*) echo aaa ;;
    "image ls --format"*) echo 'orbitbot-sandbox bbb'; [ ! -e "$IMAGES/foreign" ] || echo 'postgres ccc' ;;
    "ps "*) echo orbitbot-o1 ;;
    "builder prune -af --max-used-space"*) [ ! -e "$IMAGES/old" ] ;;
    "builder prune -af --keep-storage"*) [ ! -e "$IMAGES/ancient" ] ;;
esac
SH
printf '#!/bin/sh\nshift\nexec "$@"\n' > "$images/bin/timeout"
chmod +x "$images/bin/"*
image_part="$(take prune_cache)"$'\n'"$(take after_build)"$'\n'"$(take drop_old_computers)"$'\n'"$(take docker_is_ours)"$'\n'"$(take docker_free_mb)"$'\n'"$(take image_need_mb)"$'\n'"$(take make_room)"$'\n'"$(take sandbox_image)"
image_run() { # free MB
    : > "$images/calls"
    echo "$1" > "$images/free"
    IMAGES=$images PATH=$images/bin:$PATH bash -euo pipefail -c "$image_part"$'\n''
        mark() { echo m; }; build_image() { echo "build $1" >> "$IMAGES/calls"; echo "arg ${5:-}" >> "$IMAGES/calls"; }
        image_waits=0; set -o errtrace; trap "echo failed; exit 0" ERR
        sandbox_image dir 3 T
        echo "waits $image_waits"' 2>&1 || true
}
check_step 'the need comes from the size of the image' 8399 "$(IMAGES=$images PATH=$images/bin:$PATH bash -euo pipefail -c "$image_part"$'\nimage_need_mb')"
check_step 'with room the image is built' 'waits 0' "$(image_run 9000)"
check_step 'then a stopped computer of an older image goes; with little room the build cache too' \
    $'rm c1\nbuilder prune -af' "$(grep -E '^(rm |builder)' "$images/calls" || true)"
# Without the day Docker would take the programs of an older build out of its cache.
check_step 'and gets the programs of today' "arg PROGRAM_REFRESH=$(date -u +%F)" "$(grep '^arg' "$images/calls" || true)"
if [[ $(grep -E '^(build|tag) ' "$images/calls") == $'build orbitbot-sandbox:setup-next\ntag orbitbot-sandbox:latest orbitbot-sandbox:previous\ntag orbitbot-sandbox:setup-next orbitbot-sandbox:latest' ]]; then
    pass 'install-server: the new image gets the name after it started, the old one stays to go back'
else
    fail "install-server: the image names are wrong: $(cat "$images/calls")"
fi
: > "$images/broken"
check_step 'an image that does not start is a failure' failed "$(image_run 9000)"
check_step 'and takes no name' '' "$(grep '^tag' "$images/calls" || true)"
rm "$images/broken"
check_step 'without room the old image stays' 'waits 1' "$(image_run 900)"
check_step 'and nothing is built' '' "$(grep '^build ' "$images/calls" || true)"
check_step 'after the own cache and the old image are gone' $'builder prune -af\nimage rm orbitbot-sandbox:previous' \
    "$(grep -E '^(builder|image rm)' "$images/calls" || true)"
: > "$images/foreign"
image_run 900 >/dev/null
check_step 'a cache that others may use stays' 'image rm orbitbot-sandbox:previous' "$(grep -E '^(builder|image rm)' "$images/calls" || true)"
# Speech input: the image in use stays when there is no room for a new one or its build fails, and nothing is
# said to be missing then. The note that the programs wait for room never gets lost.
speech_part="$image_part"$'\n'"$(take speech_off)"$'\n'"$(take speech_image)"$'\n'"$(take speech_failed)"$'\n'"$(take report)"
speech_run() { # image there (1 or 0), free MB, build works (1 or 0)
    : > "$images/calls"
    echo "$2" > "$images/free"
    rm -f "$images/no-speech"
    (( $1 )) || : > "$images/no-speech"
    IMAGES=$images PATH=$images/bin:$PATH BUILDS=$3 bash -euo pipefail -c "$speech_part"$'\n''
        mark() { echo m; }; build_image() { echo "build $1" >> "$IMAGES/calls"; (( BUILDS )); }
        runuser() {
            if [[ $4 == test ]]; then shift 3; "$@"; else sed -E "s/\"updatedAt.*\"unit\"/\"unit\"/"; fi
        }
        service_user=svc data_dir=$IMAGES status_file=x by_hand=0 pending=$IMAGES/pending
        image_room=",\"imageWaits\":{\"freeGb\":1,\"needGb\":9}"
        if speech_image dir 4 T; then echo goes on; else speech_failed; fi' 2>&1 || true
}
check_step 'without room the speech image in use stays' 'goes on' "$(speech_run 1 1000 1)"
check_step 'and neither a build nor the image to go back to pays for it' '' "$(grep -E '^(build|image rm)' "$images/calls" || true)"
check_step 'with room it is built again' 'goes on' "$(speech_run 1 9000 1)"
check_step 'under its name' 'build orbitbot-speech' "$(grep '^build ' "$images/calls" || true)"
check_step 'a build that fails leaves the one in use' 'goes on' "$(speech_run 1 9000 0)"
speech_gone='{"state":"done","step":4,"total":4,"text":"Spracheingabe einrichten","share":1,"error":"Die Spracheingabe konnte nicht installiert werden. Du kannst sie in den Einstellungen erneut installieren.","unit":true,"imageWaits":{"freeGb":1,"needGb":9}}'
check_step 'a first one without room is missing, and the programs still wait for room' "$speech_gone" "$(speech_run 0 1000 1)"
check_step 'the same after a build that failed' "$speech_gone" "$(speech_run 0 9000 0)"
# Removed in the settings, speech input is not built again with the next update, and what an earlier one built goes.
: > "$images/speech-off"
for free in 1000 9000; do
    check_step "speech input the user removed is not missing ($free MB free)" 'goes on' "$(speech_run 0 "$free" 1)"
    check_step 'it is not built, and nothing else goes for it' 'image rm orbitbot-speech' \
        "$(grep -E '^(build|image rm|image prune)' "$images/calls" || true)"
done
got=$(IMAGES=$images PATH=$images/bin:$PATH bash -euo pipefail -c "$speech_part"$'\n''
    runuser() { if [[ $4 == test ]]; then shift 3; "$@"; else cat; fi; }
    service_user=svc data_dir=$IMAGES status_file=x by_hand=0 pending=$IMAGES/pending image_room=
    speech_failed' 2>&1 || true)
if [[ $got == *'"state":"done"'*'"text":"Fertig"'*'"error":""'* ]]; then
    pass 'install-server: a setup that was cut off does not miss it either'
else
    fail "install-server: a setup that was cut off must not miss it either: $got"
fi
rm "$images/speech-off"
cache_after() { # built, free MB
    : > "$images/calls"
    echo "$2" > "$images/free"
    IMAGES=$images PATH=$images/bin:$PATH bash -euo pipefail -c "$image_part"$'\n'"mark() { echo m; }; after_build $1" 2>&1 || true
    grep '^builder' "$images/calls" || true
}
rm "$images/foreign"
capped='builder prune -af --max-used-space 6GB'
check_step 'with plenty of room the build cache stays up to a size' "$capped" "$(cache_after 1 40000)"
check_step 'after a failed build it goes' 'builder prune -af' "$(cache_after 0 40000)"
: > "$images/old"
check_step 'an older Docker gets the option it knows' "$capped"$'\nbuilder prune -af --keep-storage 6GB' "$(cache_after 1 40000)"
: > "$images/ancient"
check_step 'the oldest removes by age' \
    "$capped"$'\nbuilder prune -af --keep-storage 6GB\nbuilder prune -f --filter until=48h' "$(cache_after 1 40000)"
rm "$images/old" "$images/ancient"

# apt only warns about a list that did not load; here that is an error, but not for good. Like the real one, this
# apt knows two modes and refuses any other word. $LASTING: what it ends with in the mode `persistent`.
cat > "$net/bin/apt-get" <<'SH'
#!/bin/sh
echo "$*" >> "$LOG"
case "$*" in *"Error-Mode=persistent "*) exit "$LASTING" ;; esac
exit 100
SH
lists() { # the end in the mode `persistent`
    : > "$net/apt"
    LASTING=$1 LOG=$net/apt PATH=$net/bin:$PATH bash -euo pipefail -c "$(take apt_update)"$'\napt_update; echo goes on' 2>/dev/null || true
    echo "$(grep -c 'Error-Mode=any .*Timeout=30.* update$' "$net/apt") $(grep -c 'Error-Mode=persistent .* update$' "$net/apt") $(wc -l < "$net/apt" | tr -d ' ')"
}
check_step 'a package list that did not load is tried again, then a warning is enough' $'goes on\n6 1 7' "$(lists 0)"
check_step 'a package list that is gone for good does not stop the setup' $'goes on\n6 24 30' "$(lists 100)"

# An apt that was cut off refuses everything until dpkg finished it: also before the background part.
cut=$work/cut
mkdir -p "$cut"
printf 'apt_install() { [[ -e %s/done ]]; }\napt_update() { :; }\ndpkg() { [[ "$*" == *"--configure -a" ]] && : > %s/done; }\n' \
    "$cut" "$cut" > "$cut/fakes"
got=$(bash -euo pipefail -c "$(cat "$cut/fakes")"$'\n'"$(take harden_server | sed -n '/apt_install/,/# Automatic/p' | sed '$d')"$'\n''echo installed' 2>&1 || true)
if [[ $got == installed ]]; then
    pass 'install-server: an install that was cut off is finished before the firewall'
else
    fail "install-server: an install that was cut off must be finished before the firewall: $got"
fi

# Killed, the script itself can say nothing: systemd asks it with --stopped.
ended=$work/ended
mkdir -p "$ended/bin"
printf '#!/bin/sh\nshift 2\nexec "$@"\n' > "$ended/bin/runuser"
printf '#!/bin/sh\necho "$SYSTEM"\n' > "$ended/bin/systemctl"
chmod +x "$ended/bin/"*
ends="data_dir=$ended"$'\n'"$(take report)"$'\n'"$(take reported)"$'\n'"$(take speech_off)"$'\n'"$(take speech_failed)"$'\n'"$(take give_up)"$'\n'"$(take setup_stopped)"
# How the unit ended, the state in the file, whether the server shuts down -> the state after it.
for case in 'success running running failed' 'exit-code running running failed' 'success ready running done' \
    'signal running running running' 'oom-kill running running running' 'success running stopping running' \
    'exit-code failed running failed' 'success done running done' 'success running running running held'; do
    read -r result state system want held <<< "$case"
    printf '{"state":"%s","step":3,"total":4,"text":"Programme laden","share":0.4,"error":"","updatedAt":1}\n' "$state" > "$ended/setup.json"
    : > "$ended/pending"
    out=$(PATH=$ended/bin:$PATH SYSTEM=$system SERVICE_RESULT=$result service_user=svc status_file=$ended/setup.json \
        image_room='' pending=$ended/pending by_hand=0 held=$held bash -euo pipefail -c "$ends"$'\ntake_lock() { [[ -z $held ]]; }\nsetup_stopped' 2>&1) || out+=' (failed)'
    got=$(sed -E 's/.*"state":"([a-z]*)".*/\1/' "$ended/setup.json")
    if [[ -z $out && $got == "$want" ]] && { [[ $got$state != failedrunning ]] ||
        grep -q '"step":3,"total":4,"text":"Programme laden".*abgebrochen.*,"unit":true}$' "$ended/setup.json"; }; then
        pass "install-server: the unit ended ($result, $state, $system${held:+, another setup works}): $want"
    else
        fail "install-server: the unit ended ($result, $state, $system) must be $want: $out $(cat "$ended/setup.json")"
    fi
done

# The note that the programs wait for room outlives a setup that was cut off.
printf '%s\n' '{"state":"ready","step":4,"total":4,"text":"T","share":0.4,"error":"","updatedAt":1,"unit":true,"imageWaits":{"freeGb":1,"needGb":9}}' > "$ended/setup.json"
PATH=$ended/bin:$PATH service_user=svc status_file=$ended/setup.json image_room='' pending=$ended/pending by_hand=0 \
    bash -euo pipefail -c "$ends"$'\ngive_up' >/dev/null 2>&1 || true
check_step 'a setup that was cut off keeps the note about the room' 'done,"imageWaits":{"freeGb":1,"needGb":9}}' \
    "$(sed -E 's/.*"state":"([a-z]*)".*(,"imageWaits".*)/\1\2/' "$ended/setup.json")"

# An installation by hand can be tried again from the app as well: its unit is there and pending before the
# long part starts, and still after that failed.
hand=$work/hand
mkdir -p "$hand/bin" "$hand/units" "$hand/data"
printf '#!/bin/sh\necho "$*" >> "%s/calls"\n' "$hand" > "$hand/bin/systemctl"
printf '#!/bin/sh\nshift 3\nexec "$@"\n' > "$hand/bin/runuser"
chmod +x "$hand/bin/"*
manual=$(sed -n '/^if (( ! start )); then$/,/^fi$/p' "$repo/share/deploy/install-server.sh")
# A new server: its service does not run yet, and there is nothing to keep.
new_server='keep_version() { :; }; place_version() { :; }; drop_old_versions() { :; }; orbitbotd=x botctl=x prompts_source=x
    systemctl() { command systemctl "$@"; [[ $1 != is-active ]]; }'
PATH=$hand/bin:$PATH repo=/src data_dir=$hand/data status_file=$hand/data/setup.json staging=$hand \
    units=$hand/units pending=$hand/pending service_user=svc start=0 \
    env_file=x bash -euo pipefail -c "$(take plan_setup)"$'\n'"$new_server"$'\n'"take_lock() { :; }; run_background() { echo by hand \$by_hand > '$hand/how'; ls '$hand' > '$hand/seen'; return 1; }"$'\n'"$manual" \
    >/dev/null 2>&1 && fail 'install-server: a failed run by hand must fail'
if grep -qx pending "$hand/seen" && grep -qx 'by hand 1' "$hand/how" && [[ -e $hand/pending && -e $hand/data/setup-retry ]] &&
    grep -qx "ConditionPathExists=$hand/pending" "$hand/units/orbitbot-setup.service" &&
    grep -qx 'ExecStart=/bin/bash "/src/share/deploy/install-server.sh" svc --background' "$hand/units/orbitbot-setup.service" &&
    grep -qx 'ExecStopPost=/bin/bash "/src/share/deploy/install-server.sh" svc --stopped' "$hand/units/orbitbot-setup.service" &&
    grep -qx 'Restart=on-abnormal' "$hand/units/orbitbot-setup.service" &&
    grep -qx "PathChanged=$hand/data/setup-retry" "$hand/units/orbitbot-setup.path" &&
    grep -qx 'start orbitbot-setup.path' "$hand/calls" && ! grep -q '^start.*orbitbot-setup.service' "$hand/calls"; then
    pass 'install-server: a failed run by hand can be tried again from the app'
else
    fail "install-server: a failed run by hand must leave a pending unit: $(cat "$hand/calls" "$hand/seen" 2>&1)"
fi

rm -f "$hand/how"
code=0
out=$(PATH=$hand/bin:$PATH repo=/src runtime=$hand data_dir=$hand/data status_file=$hand/data/setup.json staging=$hand units=$hand/units pending=$hand/pending service_user=svc start=0 env_file=x \
    bash -euo pipefail -c "$(take plan_setup)"$'\n''take_lock() { false; }; run_background() { : > "$runtime/how"; }'$'\n'"$manual" 2>&1) || code=$?
if [[ $code == 1 && $out == 'Another setup of OrbitBot is running.'* && ! -e $hand/how ]]; then
    pass 'install-server: a second run by hand does not start next to the first'
else
    fail "install-server: a second run by hand must not start next to the first ($code): $out"
fi

# What a cut-off build left: only containers with the mark of this server and images with the label.
left=$work/left
mkdir -p "$left/bin"
cat > "$left/bin/docker" <<'SH'
#!/bin/sh
echo "$*" >> "$LOG"
[ "$1" = ps ] && echo abc
exit 0
SH
printf '#!/bin/sh\nshift\nexec "$@"\n' > "$left/bin/timeout"
printf '#!/bin/sh\necho "0123456789abcdef  -"\n' > "$left/bin/md5sum"
printf '#!/bin/sh\necho "find $*" >> "$LOG"\n' > "$left/bin/find"
chmod +x "$left/bin/"*
LOG=$left/log PATH=$left/bin:$PATH data_dir=/opt/orbitbot/data bash -euo pipefail -c "$(take mark)"$'\n'"$(take tidy_leftovers)"$'\n''tidy_leftovers'
if grep -q '^ps -aq --filter name=^orbitbot-query-01234567- --filter status=created' "$left/log" &&
    grep -qx 'rm -f abc' "$left/log" &&
    grep -qx 'image prune -f --filter label=orbitbot.image' "$left/log" &&
    grep -qx 'image rm orbitbot-sandbox:setup-next' "$left/log" &&
    [[ $(grep -vc '^find /tmp -maxdepth 1 ' "$left/log") == 4 ]]; then
    pass 'install-server: a new build removes only what OrbitBot left behind'
else
    fail "install-server: a new build must remove only what OrbitBot left behind: $(cat "$left/log")"
fi

# The sentences for the app keep their umlauts, or their translation is not found. LC_ALL=C makes the tr of
# macOS count bytes, too, like the one of Ubuntu.
PATH=$ended/bin:$PATH LC_ALL=C service_user=svc status_file=$ended/setup.json by_hand=0 \
    bash -euo pipefail -c "$(take report)"$'\n'"image_room=''"$'\n''report failed 3 T 0 $'"'"'Prüfe es später "noch\\ein\nmal"'"'"
check_step 'an error keeps its umlauts and stays valid JSON' 'Prüfe es später nochein mal' \
    "$(sed -E 's/.*"error":"([^"]*)".*/\1/' "$ended/setup.json")"

# Docker without buildx cannot build the images: the setup adds it also to a Docker that was there before,
# and a failure to do so is one (tried again), not silence.
docker_part=$(sed -n "/^    step=2; text='Docker/,/^    systemctl enable --now docker/p" "$repo/share/deploy/install-server.sh")
with_docker() { # what `docker buildx version` answers, the package apt has
    BUILDX=$1 HAS=$2 bash -euo pipefail -c '
        set -o errtrace
        trap "echo failed" ERR
        report() { :; }; systemctl() { echo "systemctl $*"; }
        docker() { [[ "$*" == "buildx version" ]] && return "$BUILDX"; }
        apt_install() { echo "apt $*"; [[ $1 == "$HAS" ]]; }
        part() { '"$docker_part"$'\n''}; part' 2>&1 || true
}
check_step 'a Docker with buildx stays as it is' 'systemctl enable --now docker.service' "$(with_docker 0 none)"
check_step 'a Docker without buildx gets it' $'apt docker-buildx\nsystemctl enable --now docker.service' \
    "$(with_docker 1 docker-buildx)"
check_step 'also under its other name' $'apt docker-buildx\napt docker-buildx-plugin\nsystemctl enable --now docker.service' \
    "$(with_docker 1 docker-buildx-plugin)"
got=$(with_docker 1 none)
if [[ $got == *failed* && $got != *systemctl* ]]; then
    pass 'install-server: buildx that cannot be installed is a failure'
else
    fail "install-server: buildx that cannot be installed must be a failure: $got"
fi

# The old names of time zones that browsers send are a package of their own on Ubuntu 24.04 and unknown before.
packages=$(awk '/^    apt_update$/ { on = 1 } on { print } on && /^$/ { exit }' "$repo/share/deploy/install-server.sh")
got=$(bash -euo pipefail -c 'apt_update() { :; }; apt_install() { echo "$*"; [[ $1 != tzdata-legacy ]]; }'$'\n'"$packages"$'\n''echo on' 2>&1 || true)
check_step 'the old time zone names are installed where there are any' $'ca-certificates curl openssh-client\ntzdata-legacy\non' "$got"

# A new settings file gets the time zone of the person, under a name the server knows; an existing one stays.
zones=$work/zones
mkdir -p "$zones/info/America" "$zones/info/Asia"
touch "$zones/info/America/New_York" "$zones/info/Asia/Kolkata"
printf 'Z Asia/Kolkata 5:30 - IST\nL Asia/Kolkata Asia/Calcutta\nL Asia/Gone Asia/Missing\n' > "$zones/info/tzdata.zi"
settings=$(sed -n '/^if \[\[ ! -e \$env_file \]\]; then$/,/^fi$/p' "$repo/share/deploy/install-server.sh")
for case in 'America/New_York|America/New_York' 'Asia/Calcutta|Asia/Kolkata' 'Asia/Missing|Europe/Berlin' \
    'Mars/Base|Europe/Berlin' 'America|Europe/Berlin' '|Europe/Berlin'; do
    rm -f "$zones/env"
    env_file=$zones/env repo=$repo zone=${case%|*} bash -euo pipefail -c "$(take known_zone)"$'\n'"zoneinfo=$zones/info"$'\n''
        # The sed of macOS wants a suffix after -i.
        sed() { command sed "$2" "$3" > "$3.new"; mv "$3.new" "$3"; }'$'\n'"$settings" 2> "$zones/said" || true
    check_step "time zone \"${case%|*}\"" "TZ=${case##*|}" "$(grep '^TZ=' "$zones/env")"
done
printf 'TZ=Asia/Tokyo\n' > "$zones/env"
env_file=$zones/env repo=$repo zone=America/New_York bash -euo pipefail -c "$settings"
check_step 'an existing settings file keeps its time zone' 'TZ=Asia/Tokyo' "$(cat "$zones/env")"
for bad in '../etc/passwd' 'A;id' '/etc/passwd' 'a b' ''; do
    code=0
    bash "$repo/share/deploy/install-server.sh" svc --tz "$bad" >/dev/null 2>&1 || code=$?
    check_step "\"$bad\" is no time zone" 2 "$code"
done

# An update keeps the account the installed service runs as: only that one can read the data. The app always
# names its own default account, a person at the console hears it before anything changes.
account=$(sed -n '/^own_user=/,/^fi$/p' "$repo/share/deploy/install-server.sh")
mkdir -p "$work/units"
account_after() { # the User= lines of the installed unit, the account asked for, --start or not
    rm -f "$work/units/orbitbotd.service"
    [[ -z $1 ]] || printf "[Service]\n$1\nType=simple\n" > "$work/units/orbitbotd.service"
    units=$work/units service_user=$2 start=$3 bash -euo pipefail -c "$(take fail)"$'\n'"$account"$'\n''echo "$service_user"' 2>"$work/console" || true
}
check_step 'an update by the app keeps the account of the service' anna "$(account_after User=anna orbitbot 1)"
check_step 'another account at the console stops the installation' \
    'OrbitBot runs with the account "anna" on this server. Run this again with "anna" instead of "orbitbot".' \
    "$(account_after User=anna orbitbot 0; cat "$work/console")"
check_step 'the same account goes on' anna "$(account_after User=anna anna 0)"
check_step 'a new server takes the account asked for' orbitbot "$(account_after '' orbitbot 1)"
check_step 'a service of root is not taken over' \
    '::orbitbot-error OrbitBot läuft auf diesem Server mit dem Konto „root“. Installiere es mit demselben Konto.' \
    "$(account_after User=root orbitbot 1)"

# A full disk stops an update before it changes anything, in words; a new server has its own check.
update_space=$(sed -n '/^if \[\[ -e \$env_file \]\]/,/^fi$/p' "$repo/share/deploy/install-server.sh")
space_for_update() {
    env_file=$1 FREE=$2 prebuilt=${3:-1} runtime=$work data_dir=$work/big backup=$work/no-copies start=1 bash -euo pipefail -c "$(take fail; take drop_old_versions; take room_for_update)"$'\n''free_mb() { echo "$FREE"; }'$'\n'"$update_space"$'\n''echo on' 2>/dev/null || true
}
touch "$work/settings"
check_step 'an update on a full disk says so' \
    '::orbitbot-error Auf dem Server sind nur 40 MB frei. OrbitBot braucht 1000 MB.' "$(space_for_update "$work/settings" 40)"
check_step 'an update with some space goes on' on "$(space_for_update "$work/settings" 1000)"
check_step 'an update built from source needs more' \
    '::orbitbot-error Auf dem Server sind nur 1500 MB frei. OrbitBot braucht 4000 MB.' "$(space_for_update "$work/settings" 1500 0)"
check_step 'without settings it is no update' on "$(space_for_update "$work/no-settings" 40)"
mkdir -p "$work/big"
dd if=/dev/zero of="$work/big/orbitbot.sqlite" bs=1048576 count=3 2>/dev/null
check_step 'an update has room for two copies of the database' \
    '::orbitbot-error Auf dem Server sind nur 1005 MB frei. OrbitBot braucht 1006 MB.' "$(space_for_update "$work/settings" 1005)"

# Too little memory stops a new server before anything changes; an update always goes on.
memory_part=$(sed -n '/^ram_mb=/,/^fi$/p' "$repo/share/deploy/install-server.sh")
memory_check() { # settings, MB, stream to look at
    env_file=$1 RAM=$2 prebuilt=1 start=1 bash -euo pipefail -c "$(take fail)"$'\n''memory_mb() { echo "$RAM"; }'$'\n'"$memory_part"$'\n''echo on' 2>"$work/warning" || true
}
check_step 'a server with 1 GB of memory stops' \
    '::orbitbot-error Der Server hat nur 960 MB Arbeitsspeicher. OrbitBot braucht mindestens 2 GB, besser 4 GB.' "$(memory_check "$work/no-settings" 960)"
check_step 'a server sold with 2 GB goes on' on "$(memory_check "$work/no-settings" 1900)"
check_step 'and hears that 4 GB are better' 1 "$(grep -c '4 GB are recommended' "$work/warning")"
check_step '4 GB go on without a warning' 'on' "$(memory_check "$work/no-settings" 3800)$(cat "$work/warning")"
check_step 'an update is never stopped for its memory' on "$(memory_check "$work/settings" 960)"

# An uninstall in the middle of the setup takes the build folders along, and only those of OrbitBot.
mkdir -p "$work/tmp/orbitbot-sandbox.Ab12Cd" "$work/tmp/orbitbot-install.Ab12Cd" "$work/tmp/orbitbot-mine" "$work/tmp/other"
left=$(sed -n '/^find \/tmp /,/|| true$/p' "$repo/share/deploy/uninstall-server.sh")
left=${left/\/tmp/$work/tmp}
bash -euo pipefail -c "${left/-user root/-user $(id -un)}"
check_step 'an uninstall removes left-over build folders' $'orbitbot-mine\nother' "$(ls "$work/tmp")"
# A build from source belongs to the service account: only its own folders with exactly this name go, not a link.
mkdir -p "$work/tmp/orbitbot-build.Ab12Cd/target" "$work/tmp/orbitbot-build.of-mine" "$work/kept"
ln -s "$work/kept" "$work/tmp/orbitbot-build.L1nk00"
left=$(sed -n '/^# The build from source/,/^fi$/p' "$repo/share/deploy/uninstall-server.sh")
service_user=$(id -un) bash -euo pipefail -c "${left/\/tmp/$work/tmp}"
check_step 'also the build of the service account, and nothing else' \
    $'orbitbot-build.L1nk00\norbitbot-build.of-mine\norbitbot-mine\nother' "$(ls "$work/tmp")"

# Ubuntu starts sshd only with the first connection. Until then its folder is missing and there is nothing to
# reload: neither may end an installation at the console.
ssh_part=$(sed -n '/^if \[\[ -d \/etc\/ssh\/sshd_config.d \]\]; then$/,/^fi$/p' "$repo/share/deploy/install-server.sh")
with_sshd() { # the service that runs, the exit code of the reload
    ACTIVE=$1 RELOAD=$2 staging=$work bash -euo pipefail -c "$(take reload_sshd)"$'\n''
        folder=0
        install() { [[ "$*" != "-d -m 0755 /run/sshd" ]] || folder=1; }
        sshd() { (( folder )); }
        fail() { echo "fail $1"; exit 1; }
        systemctl() {
            if [[ $1 == is-active ]]; then [[ $3 == "$ACTIVE" ]]; else echo "$*"; return "$RELOAD"; fi
        }'$'\n'"${ssh_part/-d \/etc\/ssh\/sshd_config.d/-n x}"$'\n''echo on' 2>&1 || true
}
check_step 'sshd that has not started yet needs no reload' 'on' "$(with_sshd none 1)"
check_step 'a running ssh is reloaded' $'reload ssh\non' "$(with_sshd ssh 0)"
check_step 'or sshd, as it may be called' $'reload sshd\non' "$(with_sshd sshd 0)"
check_step 'a reload that fails still ends the installation' 'reload ssh' "$(with_sshd ssh 1)"

# --- step7-test-instance.sh: STEP7_VAR with a trailing slash still finds the instance's own
# containers (it compares mount paths with "$var/"), so `down` removes them.
s7=$work/step7
mkdir -p "$s7/bin" "$s7/root-step7"
cat > "$s7/bin/docker" <<'SH'
#!/usr/bin/env bash
case "$1 $2 $3 $4" in
    'ps -aq --filter label=orbitbot.managed=orbitbot') echo c1 ;;
    'ps -aq --filter'*) ;;
    'inspect --format {{range .Mounts}}{{.Source}} {{end}} c1') echo '/var/lib/orbitbot-step7/data/bots/ab12cd34 ' ;;
    'inspect --format   {{.Name}} {{.State.Status}} c1') echo '  /orbitbot-ab12cd34 running' ;;
esac
SH
chmod +x "$s7/bin/docker"
for v in /var/lib/orbitbot-step7 /var/lib/orbitbot-step7/; do
    out=$(PATH=$s7/bin:$PATH STEP7_ROOT=$s7/root-step7 STEP7_VAR=$v PORT=7421 \
        bash "$repo/share/dev/step7-test-instance.sh" status 2>&1 || true)
    if [[ $out == *'/orbitbot-ab12cd34 running'* ]]; then
        pass "step7-test-instance: STEP7_VAR=$v finds its containers"
    else
        fail "step7-test-instance: STEP7_VAR=$v must find its containers: $out"
    fi
done

# --- live-delegation.sh: an unknown mode stops before the first request, instead of changing
# the test instance's Orbis and playing a round with real models.
ld=$work/live
mkdir -p "$ld/bin"
printf '#!/bin/sh\necho called >> "%s/curl-calls"\nexit 7\n' "$ld" > "$ld/bin/curl"
chmod +x "$ld/bin/curl"
code=0
(cd "$ld" && PATH=$ld/bin:$PATH ORBITBOT_TEST_URL=http://127.0.0.1:7421 OUT=$ld/out \
    bash "$repo/share/dev/live-delegation.sh" loops) >/dev/null 2>&1 || code=$?
if [[ $code == 2 && ! -e $ld/curl-calls ]]; then
    pass 'live-delegation: an unknown mode stops before any request'
else
    fail "live-delegation: an unknown mode must stop with 2 before any request (exit $code, requests: $(cat "$ld/curl-calls" 2>/dev/null | wc -l))"
fi

# --- build-server-bundle.sh: C code writes the paths of its files into the program, too. The builder's home
# folder must not be among them, on both processors.
bundle=$work/bundle
mkdir -p "$bundle/bin"
printf '#!/bin/sh\nexit 0\n' > "$bundle/bin/rustup"
printf '#!/bin/sh\nenv > "%s/env"\nexit 7\n' "$bundle" > "$bundle/bin/cargo"
for arch in x86_64 aarch64; do
    printf '#!/bin/sh\necho %s\n' "$arch" > "$bundle/bin/uname"
    chmod +x "$bundle/bin/"*
    rm -f "$bundle/env"
    HOME=/home/builder PATH=$bundle/bin:$PATH bash "$repo/share/release/build-server-bundle.sh" >/dev/null 2>&1 || true
    if grep -qxF "CFLAGS_${arch}_unknown_linux_musl=-ffile-prefix-map=/home/builder=/build" "$bundle/env"; then
        pass "build-server-bundle: C code for $arch keeps the home folder out"
    else
        fail "build-server-bundle: C code for $arch must not name the builder's home folder"
    fi
done

# --- ShellCheck before 0.11 names a function only a trap calls SC2317, later ones SC2329. A script that silences
# one of them alone fails the check of whoever has the other version.
if lone=$(cd "$repo" && git grep -nE 'shellcheck disable=[^#]*SC2329' -- '*.sh' ':!tests/shell/release-scripts.test.sh' | grep -vE 'disable=[^#]*SC2317'); then
    fail "shellcheck: SC2329 is silenced without SC2317: $lone"
else
    pass 'shellcheck: a function only a trap calls passes with old and new versions'
fi

if (( failures )); then
    echo "$failures failure(s)" >&2
    exit 1
fi
echo 'all passed'
