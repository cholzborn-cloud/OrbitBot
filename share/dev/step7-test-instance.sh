#!/usr/bin/env bash
# Runs the step 7 TEST instance of orbitbotd next to production on the VPS. Run it ON the VPS as the service user, from a checkout of the commit under test:
#
#   share/dev/step7-test-instance.sh up [D|S]    start fakes and the test instance (D = scripted Orbi, S = real screens)
#   share/dev/step7-test-instance.sh down        stop everything it started
#   share/dev/step7-test-instance.sh status      what runs, and GET /api/state
#   share/dev/step7-test-instance.sh reset       empty its data (it must be down)
#   share/dev/step7-test-instance.sh fakes-up | fakes-down
#   share/dev/step7-test-instance.sh shop-into <bot>   start the fake shop on 127.0.0.1:4242 inside one test Orbi
#
# It never reads or changes production, and never reaches the maintainer's Mac: its own MAC_SOCKET_DIR (the
# default is production's live Mac bridge), another port (7421, never 7420), its own data folders, its own env file
# (mode 600, outside git, built here), and its own image tag (never :latest, because a rebuilt :latest makes
# production recreate its Orbi containers). Settings: STEP7_ROOT (a checkout of its own, its path must contain "step7"
# and it must not be /opt/orbitbot, default: this checkout), STEP7_VAR (data root), PORT, SANDBOX_IMAGE,
# STEP7_NAME (default orbitbot-step7: unit, label and fakes container; a second instance needs its own name),
# COMPOSIO_PORT, SHOP_PORT, TRAVEL_PORT (fake ports, default 7422, 4243, 7531),
# STEP7_SYSTEM=1 together with STEP7_USER=<service user> (system units instead of user units; needed when you are root).
# User units need lingering (loginctl enable-linger <user>), or they stop when the SSH session ends.
set -euo pipefail

root=${STEP7_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}
var=${STEP7_VAR:-/var/lib/orbitbot-step7}
# Without trailing slashes: own_containers compares mount paths with "$var/".
while [[ $var == */ && $var != / ]]; do var=${var%/}; done
port=${PORT:-7421}
image=${SANDBOX_IMAGE:-orbitbot-sandbox:step7test}
data_dir=${DATA_DIR:-$var/data}
name=${STEP7_NAME:-orbitbot-step7}
unit=$name
env_file=$var/env
composio_port=${COMPOSIO_PORT:-7422}
shop_port=${SHOP_PORT:-4243}
travel_port=${TRAVEL_PORT:-7531}
label=${name#orbitbot-}test
fakes_container=$name-fakes

die() {
    echo "step7-test-instance: $*" >&2
    exit 1
}

# The guards: nothing here may point at production.
guard() {
    [[ $port =~ ^[0-9]+$ ]] || die "PORT must be a number"
    [[ $name == *step7* && $name =~ ^[a-z0-9-]+$ ]] || die "STEP7_NAME must contain 'step7' (got '$name')."
    local p
    for p in "$composio_port" "$shop_port" "$travel_port"; do
        [[ $p =~ ^[0-9]+$ && $p != 7420 && $p != "$port" ]] || die "Fake port '$p' must be a number, not 7420 and not PORT."
    done
    [[ $port != 7420 ]] || die "Refusing PORT 7420: that is the real OrbitBot."
    [[ $image == *:* && $image != *:latest ]] || die "Refusing SANDBOX_IMAGE '$image': it needs its own tag, never :latest."
    [[ $image == orbitbot-sandbox:step7* ]] || die "SANDBOX_IMAGE must be orbitbot-sandbox:step7<something>."
    [[ $root == /* && $root != /opt/orbitbot && $root != /opt/orbitbot/ && $root == *step7* ]] \
        || die "Refusing STEP7_ROOT '$root': use a checkout of its own whose path contains 'step7' (never production's /opt/orbitbot)."
    [[ ! -e $root/.env ]] || die "Refusing STEP7_ROOT '$root': it has a .env file, which orbitbotd would read as production settings."
    if [[ ${EUID:-$(id -u)} == 0 ]]; then
        [[ ${STEP7_SYSTEM:-0} == 1 && -n ${STEP7_USER:-} ]] || die "Refusing to run as root: use the service user, or STEP7_SYSTEM=1 STEP7_USER=<service user>."
    fi
    [[ $var == /* && $var != / && $var == *step7* ]] || die "STEP7_VAR must be an absolute path containing 'step7' (got '$var')."
    case $data_dir in
        "$var"/*) ;;
        *) die "Refusing DATA_DIR '$data_dir': it must be inside $var (never production's folder)." ;;
    esac
}

units() {
    if [[ ${STEP7_SYSTEM:-0} == 1 ]]; then
        systemctl "$@"
    else
        systemctl --user "$@"
    fi
}

# The same hardening basics as production's unit: private files, own /tmp, no new privileges.
run_unit() {
    local name=$1
    shift
    local hardening=(--property UMask=0077 --property PrivateTmp=true --property NoNewPrivileges=true)
    if [[ ${STEP7_SYSTEM:-0} == 1 ]]; then
        [[ -z ${STEP7_USER:-} ]] || hardening+=(--property "User=$STEP7_USER")
        systemd-run --unit "$name" "${hardening[@]}" "$@"
    else
        systemd-run --user --unit "$name" "${hardening[@]}" "$@"
    fi
}

has_node() { command -v node > /dev/null 2>&1; }

# User units die at SSH logout unless lingering is on.
check_linger() {
    [[ ${STEP7_SYSTEM:-0} == 1 ]] && return 0
    command -v loginctl > /dev/null 2>&1 || return 0
    [[ $(loginctl show-user "$(id -un)" -p Linger --value 2> /dev/null || true) == yes ]] \
        || die "Lingering is off, so the test instance would stop at SSH logout. Run once: sudo loginctl enable-linger $(id -un)"
}

# One request with the instance password, which goes through stdin and never through argv (ps shows argv).
state_json() {
    local password
    password=$(sed -n 's/^AUTH_PASSWORD=//p' "$env_file")
    printf 'user = "orbi:%s"\n' "$password" | curl -s -K - "http://127.0.0.1:$port/api/state"
}

write_env() {
    local mode=${1:-D} password computer browser path
    if [[ -f $env_file ]]; then
        password=$(sed -n 's/^AUTH_PASSWORD=//p' "$env_file")
    fi
    password=${password:-$(openssl rand -hex 16)}
    if [[ $mode == S ]]; then
        computer=docker
        browser=auto
        path=/usr/local/bin:/usr/bin:/bin
    else
        computer=local
        browser=on # the 1Password login asks only when the browser could fill it
        # Deterministic mode: the fake claude, codex and others run scripted turns through $HOME/brain-run.sh.
        path=$root/tests/web/fixtures/bin:/usr/local/bin:/usr/bin:/bin
    fi
    mkdir -p "$var"
    (
        umask 077
        cat > "$env_file" << EOF
HOST=127.0.0.1
PORT=$port
DATA_DIR=$data_dir
WORKSPACE_DIR=$var/workspace
HOME=$var/home
AUTH_PASSWORD=$password
SANDBOX_IMAGE=$image
COMPOSIO_API_URL=http://127.0.0.1:$composio_port
SHOP_TEST_ORIGIN=http://127.0.0.1:$shop_port
PAY_LABEL=$label
SHOP_FAKE_SHOP_FILE=$root/tests/web/fixtures/fake-shop.mjs
COMPUTER=$computer
BROWSER=$browser
PATH=$path
PROMPTS_DIR=$root/share/prompts
COMPUTER_WORKSPACE=$var/workspace
MAC_SOCKET_DIR=$var/mac
ORBITBOT_VAULT_KEY=
TRANSCRIBE_COMMAND=
EOF
        if [[ $mode != S ]]; then
            # Deterministic mode, for the live click-through (tests/web/live/step7.config.js): fast shop ticks, short
            # order expiry, no mail polling by itself, the fake travel services and the teach and 1Password stand-ins.
            cat >> "$env_file" << EOF
SHOP_ORDER_EXPIRES_SECONDS=20
SHOP_TICK_SECONDS=1
SHOP_WATCH_INTERVAL_SECONDS=1
MAIL_POLL_SECONDS=3600
TRAVEL_UPSTREAM=http://127.0.0.1:$travel_port
ORBITBOT_TEST_MODE=1
ORBITBOT_TEACH_FIXTURE=$var/teach-fixture
ORBITBOT_ONEPASSWORD_FIXTURE=$var/op-fixture.json
EOF
        fi
    )
    chmod 600 "$env_file"
}

fakes_up() {
    guard
    [[ -f $root/tests/web/fixtures/fake-composio.mjs ]] || die "No fixtures in $root (set STEP7_ROOT)."
    fakes_down > /dev/null
    if has_node; then
        local node_bin
        node_bin=$(command -v node)
        run_unit "$unit-composio" "$node_bin" "$root/tests/web/fixtures/fake-composio.mjs" "$composio_port" > /dev/null
        run_unit "$unit-shop" "$node_bin" "$root/tests/web/fixtures/fake-shop.mjs" "$shop_port" > /dev/null
        run_unit "$unit-travel" "$node_bin" "$root/tests/web/fixtures/fake-travel.mjs" "$travel_port" > /dev/null
    else
        docker image inspect "$image" > /dev/null 2>&1 || die "Image $image is missing: docker build -t $image share/deploy/sandbox"
        # --network host: the fakes bind 127.0.0.1, which must be the HOST loopback. Published ports (-p) would reach
        # the container's eth0 only, and the fakes' loopback check would see the Docker gateway and refuse /__ routes.
        docker run -d --rm --name "$fakes_container" --network host \
            --cap-drop ALL --security-opt no-new-privileges --read-only \
            -v "$root/tests/web/fixtures:/f:ro" "$image" \
            sh -c "node /f/fake-composio.mjs $composio_port & node /f/fake-shop.mjs $shop_port & node /f/fake-travel.mjs $travel_port" > /dev/null
    fi
    echo "fakes: composio 127.0.0.1:$composio_port, shop 127.0.0.1:$shop_port, travel 127.0.0.1:$travel_port"
}

fakes_down() {
    units stop "$unit-composio" "$unit-shop" "$unit-travel" 2> /dev/null || true
    units reset-failed "$unit-composio" "$unit-shop" "$unit-travel" 2> /dev/null || true
    docker rm --force "$fakes_container" > /dev/null 2>&1 || true
    echo "fakes: stopped"
}

# Containers of THIS instance: managed Orbi containers with a mount under $var, and the pay containers by label.
own_containers() {
    local id mounts
    command -v docker > /dev/null 2>&1 || return 0
    docker ps -aq --filter "label=orbitbot.pay=$label"
    for id in $(docker ps -aq --filter "label=orbitbot.managed=orbitbot"); do
        mounts=$(docker inspect --format '{{range .Mounts}}{{.Source}} {{end}}' "$id" 2> /dev/null || true)
        if [[ $mounts == *"$var/"* ]]; then
            echo "$id"
        fi
    done
}

cmd_up() {
    guard
    local mode=${1:-D}
    [[ $mode == D || $mode == S ]] || die "mode must be D or S"
    check_linger
    [[ -x $root/target/release/orbitbotd ]] || die "Build first: cd $root && cargo build --release --locked"
    if [[ $mode == S ]]; then
        docker image inspect "$image" > /dev/null 2>&1 || die "Image $image is missing: cd $root && docker build -t $image share/deploy/sandbox"
    fi
    mkdir -p "$data_dir" "$var/workspace" "$var/home" "$var/tiles"
    write_env "$mode"
    # Run as root with STEP7_SYSTEM=1: the unit runs as STEP7_USER, so it must own what it writes.
    if [[ ${EUID:-$(id -u)} == 0 && -n ${STEP7_USER:-} ]]; then
        chown -R "$STEP7_USER" "$var"
    fi
    units stop "$unit" 2> /dev/null || true
    units reset-failed "$unit" 2> /dev/null || true
    fakes_down > /dev/null
    fakes_up
    run_unit "$unit" --property "EnvironmentFile=$env_file" --property "WorkingDirectory=$var" \
        "$root/target/release/orbitbotd" > /dev/null

    for _ in $(seq 1 30); do
        # Its own answer, not just any service on the port: /api/state with the instance password returns JSON.
        if [[ $(state_json 2> /dev/null || true) == '{'* ]]; then
            echo "up: mode $mode on 127.0.0.1:$port, image $image, data $data_dir"
            echo "password: stored in $env_file (mode 600), key AUTH_PASSWORD"
            return 0
        fi
        sleep 1
    done
    units status "$unit" --no-pager 2>&1 | tail -n 15 || true
    die "the test instance did not answer on port $port within 30 seconds"
}

cmd_down() {
    guard
    units stop "$unit" 2> /dev/null || true
    fakes_down
    local id
    for id in $(own_containers); do
        docker rm --force "$id" > /dev/null 2>&1 || true
        echo "removed container $id"
    done
    echo "down: stopped. Data stays in $var until reset."
}

cmd_status() {
    guard
    echo "unit:  $(units is-active "$unit" 2> /dev/null || true)"
    echo "fakes: composio $(units is-active "$unit-composio" 2> /dev/null || true), shop $(units is-active "$unit-shop" 2> /dev/null || true)"
    echo "image: $image ($(docker image inspect --format '{{.Id}}' "$image" 2> /dev/null | cut -c1-19 || true))"
    echo "containers of this instance:"
    local id
    for id in $(own_containers); do
        docker inspect --format '  {{.Name}} {{.State.Status}}' "$id"
    done
    if [[ -f $env_file ]]; then
        echo "GET /api/state:"
        state_json || echo "  (no answer)"
        echo
    fi
}

cmd_reset() {
    guard
    if [[ $(units is-active "$unit" 2> /dev/null || true) == active ]]; then
        die "stop it first: step7-test-instance.sh down"
    fi
    rm -rf "${data_dir:?}" "${var:?}/data" "${var:?}/workspace" "${var:?}/home" "${var:?}/tiles"
    mkdir -p "$data_dir" "$var/workspace" "$var/home" "$var/tiles"
    echo "reset: data, workspace, home and tiles of $var are empty. The env file stays."
}

cmd_shop_into() {
    guard
    local bot=${1:-}
    [[ $bot =~ ^[0-9a-f]{8}$ ]] || die "usage: shop-into <8-hex bot id>"
    local name=orbitbot-$bot id mine=0
    for id in $(own_containers); do
        [[ $(docker inspect --format '{{.Name}}' "$id" 2> /dev/null) == "/$name" ]] && mine=1
    done
    [[ $mine == 1 ]] || die "$name is not a container of this test instance."
    # Not docker cp: the Orbi rootfs is read-only and /tmp is a tmpfs, which docker cp cannot write into. Stream it in.
    docker exec -i "$name" sh -c 'cat > /tmp/fake-shop.mjs' < "$root/tests/web/fixtures/fake-shop.mjs"
    docker exec -d "$name" node /tmp/fake-shop.mjs 4242
    echo "shop: running on 127.0.0.1:4242 inside $name (its own loopback)"
}

case ${1:-} in
    up) cmd_up "${2:-D}" ;;
    down) cmd_down ;;
    status) cmd_status ;;
    reset) cmd_reset ;;
    fakes-up) fakes_up ;;
    fakes-down) guard && fakes_down ;;
    shop-into) cmd_shop_into "${2:-}" ;;
    *) die "usage: $0 up [D|S] | down | status | reset | fakes-up | fakes-down | shop-into <bot>" ;;
esac
