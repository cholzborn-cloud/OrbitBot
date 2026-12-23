#!/usr/bin/env bash
# Regression tests for the release and docs scripts. Runs offline in a throwaway folder.
# Usage: bash tests/shell/opus-deploy.test.sh
set -euo pipefail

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

# --- install-server.sh: the health check reads PORT the way systemd's EnvironmentFile does,
# so PORT="7421" (quotes, spaces) is port 7421, not a port named '"7421"' that never answers.
port_lines=$(grep -E '^port=|^env_port\(\)' -A6 "$repo/share/deploy/install-server.sh" |
    awk '/^env_port\(\)/ { on = 1 } on { print } on && /^}$/ { on = 0 } /^port=/ { print; exit }')
for case in 'PORT=7421|7421' 'PORT="7421"|7421' "PORT='7421'|7421" 'PORT= 7421 |7421' 'HOST=x|7420' $'PORT=1\nPORT="7422"|7422'; do
    printf '%s\n' "${case%|*}" > "$work/env"
    got=$(env_file=$work/env bash -euo pipefail -c "$port_lines"$'\n''echo "${port:-7420}"' 2>&1 || true)
    if [[ $got == "${case##*|}" ]]; then
        pass "install-server: ${case%|*} gives port ${case##*|}"
    else
        fail "install-server: ${case%|*} must give port ${case##*|}, got '$got'"
    fi
done

# --- install-server.sh: functions of the background part, taken from the script.
take() { sed -n "/^$1() {/,/^}/p" "$repo/share/deploy/install-server.sh"; }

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
got=$(printf '%s\n' '#7 [ 1/10] RUN x' '#7 1.5 ::share 0.5' '#7 1.6 echo ::share 0.9' | bash -euo pipefail -c "$follow" 2>&1 >/dev/null || true)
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
    bash -euo pipefail -c "$follow" 2>&1 >/dev/null || true)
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
for part in online wait_for_internet another_try setup_failed; do parts+=$'\n'$(take "$part"); done
mkdir -p "$net/share/deploy"
printf 'echo "again $* $ORBITBOT_SETUP_LOGS $ORBITBOT_SETUP_TRIES${ORBITBOT_SETUP_BY_HAND#0}"\n' > "$net/share/deploy/install-server.sh"
# A step fails: the log ends with $1, $2 MB are free, $3 tries were made, the sites answer from try $4 on.
failed_step() {
    printf '%s\n' "$1" > "$net/log"
    : > "$net/tries"
    printf '#!/bin/sh\necho x >> "%s/tries"\n[ "$(wc -l < "%s/tries")" -ge %s ]\n' "$net" "$net" "$4" > "$net/bin/timeout"
    printf '#!/bin/sh\necho "docker $*" >&2\n' > "$net/bin/docker"
    PATH=$net/bin:$PATH log=$net/log log_from=${5:-0} by_hand=${6:-0} repo=$net service_user=svc step=3 text=T ORBITBOT_SETUP_TRIES=$3 free=$2 \
        bash -euo pipefail -c "$parts"$'\n''
        report() { echo "$1 $2 $3 $4 ${5:-}"; }
        reported() { echo 0.4; }
        free_mb() { echo "$free"; }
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
    build_image tag dir 4 T || echo over' 2>&1 || true)
one=$'docker build --progress plain --tag tag dir\nfollow ready 4 0.4'
check_step 'a build runs three times at most' "$one"$'\nready 4 0.4\n'"$one"$'\nready 4 0.4\n'"$one"$'\nover' "$got"

# apt only warns about a list that did not load; here that is an error, but not for good.
cat > "$net/bin/apt-get" <<'SH'
#!/bin/sh
echo "$*" >> "$LOG"
case "$*" in *Error-Mode=any*) exit 100 ;; esac
SH
LOG=$net/apt PATH=$net/bin:$PATH bash -euo pipefail -c "$(take apt_update)"$'\napt_update'
if [[ $(grep -c 'Error-Mode=any .*Timeout=30.* update$' "$net/apt") == 6 && $(tail -n 1 "$net/apt") == *'Error-Mode=persistent-failure '* ]]; then
    pass 'install-server: a package list that did not load is tried again'
else
    fail "install-server: a package list that did not load must be tried again: $(cat "$net/apt")"
fi

# Killed, the script itself can say nothing: systemd asks it with --stopped.
ended=$work/ended
mkdir -p "$ended/bin"
printf '#!/bin/sh\nshift 2\nexec "$@"\n' > "$ended/bin/runuser"
printf '#!/bin/sh\necho "$SYSTEM"\n' > "$ended/bin/systemctl"
chmod +x "$ended/bin/"*
ends="$(take report)"$'\n'"$(take reported)"$'\n'"$(take speech_failed)"$'\n'"$(take give_up)"$'\n'"$(take setup_stopped)"
# How the unit ended, the state in the file, whether the server shuts down -> the state after it.
for case in 'success running running failed' 'exit-code running running failed' 'success ready running done' \
    'signal running running running' 'oom-kill running running running' 'success running stopping running' \
    'exit-code failed running failed' 'success done running done' 'success running running running held'; do
    read -r result state system want held <<< "$case"
    printf '{"state":"%s","step":3,"total":4,"text":"Programme laden","share":0.4,"error":"","updatedAt":1}\n' "$state" > "$ended/setup.json"
    : > "$ended/pending"
    out=$(PATH=$ended/bin:$PATH SYSTEM=$system SERVICE_RESULT=$result service_user=svc status_file=$ended/setup.json \
        pending=$ended/pending by_hand=0 held=$held bash -euo pipefail -c "$ends"$'\ntake_lock() { [[ -z $held ]]; }\nsetup_stopped' 2>&1) || out+=' (failed)'
    got=$(sed -E 's/.*"state":"([a-z]*)".*/\1/' "$ended/setup.json")
    if [[ -z $out && $got == "$want" ]] && { [[ $got$state != failedrunning ]] ||
        grep -q '"step":3,"total":4,"text":"Programme laden".*abgebrochen.*,"unit":true}$' "$ended/setup.json"; }; then
        pass "install-server: the unit ended ($result, $state, $system${held:+, another setup works}): $want"
    else
        fail "install-server: the unit ended ($result, $state, $system) must be $want: $out $(cat "$ended/setup.json")"
    fi
done

# An installation by hand can be tried again from the app as well: its unit is there and pending before the
# long part starts, and still after that failed.
hand=$work/hand
mkdir -p "$hand/bin" "$hand/units" "$hand/data"
printf '#!/bin/sh\necho "$*" >> "%s/calls"\n' "$hand" > "$hand/bin/systemctl"
printf '#!/bin/sh\nshift 3\nexec "$@"\n' > "$hand/bin/runuser"
chmod +x "$hand/bin/"*
manual=$(sed -n '/^if (( ! start )); then$/,/^fi$/p' "$repo/share/deploy/install-server.sh")
PATH=$hand/bin:$PATH repo=/src runtime=$hand units=$hand/units pending=$hand/pending service_user=svc start=0 \
    env_file=x bash -euo pipefail -c "$(take plan_setup)"$'\n'"take_lock() { :; }; run_background() { echo by hand \$by_hand > '$hand/how'; ls '$hand' > '$hand/seen'; return 1; }"$'\n'"$manual" \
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
out=$(PATH=$hand/bin:$PATH repo=/src runtime=$hand units=$hand/units pending=$hand/pending service_user=svc start=0 env_file=x \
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
LOG=$left/log PATH=$left/bin:$PATH runtime=/opt/orbitbot bash -euo pipefail -c "$(take tidy_leftovers)"$'\n''tidy_leftovers'
if grep -q '^ps -aq --filter name=^orbitbot-query-01234567- --filter status=created' "$left/log" &&
    grep -qx 'rm -f abc' "$left/log" &&
    grep -qx 'image prune -f --filter label=orbitbot.image' "$left/log" &&
    [[ $(grep -vc '^find /tmp -maxdepth 1 ' "$left/log") == 3 ]]; then
    pass 'install-server: a new build removes only what OrbitBot left behind'
else
    fail "install-server: a new build must remove only what OrbitBot left behind: $(cat "$left/log")"
fi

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

if (( failures )); then
    echo "$failures failure(s)" >&2
    exit 1
fi
echo 'all passed'
