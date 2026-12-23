#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo 'Usage: sudo share/deploy/install-computer.sh <computer-user> [--authorized-key <server-public-key-file>] [--workspace <absolute-path>]' >&2
    exit 2
}

[[ $# -ge 1 ]] || usage
computer_user=$1
shift
[[ $computer_user =~ ^[a-z_][a-z0-9_-]*$ && $computer_user != root ]] || usage
key_file=
workspace=/opt/orbitbot/workspace
while (( $# > 0 )); do
    [[ $# -ge 2 ]] || usage
    case $1 in
        --authorized-key) key_file=$2 ;;
        --workspace) workspace=$2 ;;
        *) usage ;;
    esac
    shift 2
done
[[ $workspace == /* && $workspace != / ]] || usage
if [[ -n $key_file ]]; then
    [[ -r $key_file ]] || usage
    mapfile -t key_lines < "$key_file"
    [[ ${#key_lines[@]} == 1 ]] || usage
    read -r key_type key_blob _ <<< "${key_lines[0]}"
    [[ $key_type == ssh-ed25519 && $key_blob =~ ^[A-Za-z0-9+/=]+$ ]] || usage
    ssh-keygen -l -f "$key_file" >/dev/null
fi
if (( EUID != 0 )); then
    echo 'Run this installer as root on Ubuntu 24.04 or newer.' >&2
    exit 1
fi
if [[ $(uname -m) != x86_64 ]]; then
    echo 'Choose an x86-64 VPS for Chrome for Testing.' >&2
    exit 1
fi

if ! id "$computer_user" >/dev/null 2>&1; then
    useradd --create-home --shell /bin/bash "$computer_user"
fi
IFS=: read -r _ _ uid _ _ computer_home login_shell < <(getent passwd "$computer_user")
if [[ $uid == 0 || ! $computer_home =~ ^/[a-zA-Z0-9_/-]+$ || $login_shell != /bin/bash ]]; then
    echo 'Use a non-root Bash account with a standard home directory path.' >&2
    exit 1
fi

tools_dir=$computer_home/.local
as_computer_user() {
    runuser -u "$computer_user" -- env -u DISPLAY -u WAYLAND_DISPLAY -u XDG_RUNTIME_DIR \
        HOME="$computer_home" PATH="$tools_dir/bin:/usr/local/bin:/usr/bin:/bin" "$@"
}

export DEBIAN_FRONTEND=noninteractive
apt-get update
# Use Ubuntu's library names so the browser installer needs no root access.
apt-get install -y apparmor ca-certificates curl earlyoom git npm \
    fonts-noto-color-emoji fonts-noto-cjk fonts-freefont-ttf \
    libasound2t64 libatk-bridge2.0-0t64 libatk1.0-0t64 libatspi2.0-0t64 \
    libcups2t64 libdrm2 libgbm1 libgtk-3-0t64 libnspr4 libnss3 libnss3-tools \
    libx11-xcb1 libxcomposite1 libxcursor1 libxdamage1 libxkbcommon0 libxrandr2 libxshmfence1

swap_file=/swapfile-orbitbot
if (( $(awk '/^SwapTotal:/ { print $2 }' /proc/meminfo) < 4194304 )); then
    if [[ ! -e $swap_file ]]; then
        swap_tmp=$(mktemp "${swap_file}.XXXXXX")
        trap 'rm -f -- "$swap_tmp"' EXIT
        dd if=/dev/zero of="$swap_tmp" bs=1M count=4096 status=none
        mkswap "$swap_tmp"
        mv -T -- "$swap_tmp" "$swap_file"
        trap - EXIT
    fi
    if ! awk -v file="$swap_file" '$1 == file { found=1 } END { exit !found }' /proc/swaps; then
        swapon "$swap_file"
    fi
fi
if [[ -f $swap_file ]] && ! awk -v file="$swap_file" '$1 == file { found=1 } END { exit !found }' /etc/fstab; then
    printf '\n%s none swap sw 0 0\n' "$swap_file" >> /etc/fstab
fi
systemctl enable --now earlyoom.service

install -d -m 0755 /opt/orbitbot
install -d -m 0700 -o "$computer_user" "$workspace"
cd /
as_computer_user /usr/bin/npm install --global --prefix "$tools_dir" node@24
as_computer_user /usr/bin/npm install --global --prefix "$tools_dir" \
    @anthropic-ai/claude-code @openai/codex
as_computer_user /usr/bin/npm install --global --prefix "$tools_dir" agent-browser
as_computer_user bash -c 'curl -fsSL https://cursor.com/install | bash'
as_computer_user bash -c 'curl -fsSL https://antigravity.google/cli/install.sh | bash'
as_computer_user agent-browser install

# Ubuntu 24.04 restricts unprivileged user namespaces. Let this Chrome use its sandbox.
profile=/etc/apparmor.d/orbitbot-chrome-"$computer_user"
cat > "$profile" <<EOF
abi <abi/4.0>,
include <tunables/global>
profile orbitbot-chrome-$computer_user "$computer_home/.agent-browser/browsers/**/chrome" flags=(unconfined) {
  userns,
}
EOF
if [[ -d /sys/kernel/security/apparmor ]]; then
    apparmor_parser -r "$profile"
fi

session=orbitbot-install-$$
as_computer_user agent-browser --session "$session" open about:blank
as_computer_user agent-browser --session "$session" close

if [[ -n $key_file ]]; then
    # A remote command uses .bashrc and hits the noninteractive guard before .profile.
    as_computer_user bash -s -- "$key_type" "$key_blob" <<'BASH'
set -euo pipefail
umask 077
line="export PATH=\"\$HOME/.local/bin:\$PATH\""
if ! grep -Fxq "$line" "$HOME/.bashrc" 2>/dev/null; then
    init=$(mktemp "$HOME/.bashrc.XXXXXX")
    {
        printf '%s\n' "$line"
        if [[ -f $HOME/.bashrc ]]; then cat "$HOME/.bashrc"; fi
    } > "$init"
    mv -T "$init" "$HOME/.bashrc"
fi
install -d -m 0700 "$HOME/.ssh"
keys=$HOME/.ssh/authorized_keys
touch "$keys"
chmod 0600 "$keys"
if ! awk -v blob="$2" '{ for (i=2; i<=NF; i++) if ($i == blob) found=1 } END { exit !found }' "$keys"; then
    printf '\n%s %s\n' "$1" "$2" >> "$keys"
fi
BASH
    echo 'Copy botctl from the server with scp. The remote ORBITBOT_URL must reach the server over a private connection.'
fi

echo 'Computer ready. Log in to the harnesses as the computer user.'
