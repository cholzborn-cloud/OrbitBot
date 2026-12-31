#!/usr/bin/env bash
# Removes OrbitBot from a server: service, binaries, data, Orbi sandboxes and the service
# account (only if the installer created it). Docker, Caddy and the rest of the system stay. Back up /opt/orbitbot and
# /etc/orbitbot first if you want to keep anything; this cannot be undone.
set -euo pipefail

usage() {
    echo 'Usage: sudo share/deploy/uninstall-server.sh <service-user> --yes' >&2
    exit 2
}

[[ $# == 2 && $2 == --yes ]] || usage
service_user=$1
[[ $service_user =~ ^[a-z_][a-z0-9_-]*$ && $service_user != root ]] || usage
if (( EUID != 0 )); then
    echo 'Run this as root.' >&2
    exit 1
fi

# The account the service runs as: with another name its account and home folder would stay without a word.
own_user=$({ sed -n 's/^User=//p' /etc/systemd/system/orbitbotd.service 2>/dev/null || true; } | tail -n 1)
if [[ -n $own_user && $own_user != "$service_user" ]]; then
    echo "OrbitBot runs with the account \"$own_user\" on this server. Run this again with \"$own_user\" instead of \"$service_user\". Nothing was removed." >&2
    exit 1
fi

# Data the user put somewhere else (DATA_DIR) is not deleted: only this script's own folders are surely OrbitBot's.
# Read like install-server.sh does.
data_dir=$({ sed -n 's/^[[:space:]]*DATA_DIR[[:space:]]*=//p' /etc/orbitbot/orbitbot.env 2>/dev/null || true; } | tail -n 1 |
    sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'$/\1/")
data_dir=${data_dir%/}
[[ $data_dir == /* && $data_dir/ != /opt/orbitbot/* ]] || data_dir=

# Read before /etc/orbitbot is removed: the installer notes an account it created itself.
created_user=$(cat /etc/orbitbot/created-user 2>/dev/null || true)
[[ -e /etc/orbitbot/added-docker-group ]] && added_docker_group=1 || added_docker_group=0

systemctl disable --now orbitbot-setup.path 2>/dev/null || true
systemctl stop orbitbot-setup.service 2>/dev/null || true
systemctl disable --now orbitbotd.service 2>/dev/null || true
systemctl disable orbitbot-setup.service 2>/dev/null || true
rm -f /etc/systemd/system/orbitbotd.service /etc/systemd/system/orbitbot-setup.service \
    /etc/systemd/system/orbitbot-setup.path /etc/needrestart/conf.d/orbitbot.conf
systemctl daemon-reload

# A stopped or broken Docker daemon must not abort the uninstall halfway (set -e).
if command -v docker >/dev/null && docker info >/dev/null 2>&1; then
    # Only containers and images OrbitBot created. Every container goes first: Docker refuses to
    # remove an image a running container uses, even with -f. Pay containers (up to 10 minutes)
    # and speech runs outlive the stopped service.
    docker ps -aq --filter label=orbitbot.managed=orbitbot | xargs -r docker rm -f
    docker ps -aq --filter label=orbitbot.pay | xargs -r docker rm -f
    docker ps -aq --filter name='^orbitbot-login-' | xargs -r docker rm -f
    docker ps -aq --filter name='^orbitbot-query-' | xargs -r docker rm -f
    docker ps -aq --filter name='^orbitbot-speech-' | xargs -r docker rm -f
    docker images -q orbitbot-sandbox | sort -u | xargs -r docker rmi -f
    docker images -q orbitbot-speech | sort -u | xargs -r docker rmi -f
    docker images -q --filter label=orbitbot.image | sort -u | xargs -r docker rmi -f
elif command -v docker >/dev/null; then
    echo 'Docker does not answer: OrbitBot containers and images stay; remove them later with docker.' >&2
fi

# The Mac bridge: tmpfiles folders and the sshd settings for the reverse socket.
rm -f /etc/tmpfiles.d/orbitbot.conf
rm -rf /run/orbitbot/mac
rmdir /run/orbitbot 2>/dev/null || true
if [[ -e /etc/ssh/sshd_config.d/orbitbot.conf ]]; then
    rm -f /etc/ssh/sshd_config.d/orbitbot.conf
    if sshd -t; then
        systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || true
    fi
fi

rm -f /usr/local/bin/orbitbotd /usr/local/bin/botctl /usr/local/bin/.orbitbotd.new /usr/local/bin/.botctl.new \
    /etc/caddy/orbitbot.Caddyfile
# What an installation or a setup that was cut off left behind.
find /tmp -maxdepth 1 -type d -user root \
    \( -name 'orbitbot-sandbox.??????' -o -name 'orbitbot-install.??????' -o -name 'orbitbot-build.??????' \) \
    -exec rm -rf -- {} + || true
# The build from source belongs to the service account once it runs.
if id "$service_user" >/dev/null 2>&1; then
    find /tmp -maxdepth 1 -type d -user "$service_user" -name 'orbitbot-build.??????' -exec rm -rf -- {} + || true
fi
# The Mac app uploads as /opt/orbitbot-upload.lock, orbitbot-dist.staging and orbitbot-dist.tgz.part, the last two with
# the number of the upload behind them.
rm -rf /opt/orbitbot /opt/orbitbot-dist /opt/orbitbot-dist.staging* /opt/orbitbot-dist.tgz.part* /opt/orbitbot-upload.lock
rm -rf /etc/orbitbot /var/log/orbitbot-setup.log /run/orbitbot-setup.lock

if id "$service_user" >/dev/null 2>&1; then
    if [[ $created_user == "$service_user" ]]; then
        # No pkill -u: other containers on the host can share the account's numeric id.
        userdel --remove "$service_user" 2>/dev/null || userdel "$service_user"
    else
        # An account that existed before (or an older install without the marker): keep it
        # and its home folder; take back the Docker access only if OrbitBot gave it.
        if (( added_docker_group )); then
            gpasswd -d "$service_user" docker >/dev/null 2>&1 || true
            echo "The account $service_user was not created by OrbitBot, so it was kept (removed from the docker group)."
        else
            echo "The account $service_user was not created by OrbitBot, so it was kept (its docker group membership is unchanged)."
        fi
    fi
fi

if command -v docker >/dev/null; then
    echo "Docker's build cache stays (up to 6 GB). To remove it: docker builder prune -a"
fi
if [[ -n $data_dir && -e $data_dir ]]; then
    echo "Your data stays: chats, sign-ins and the vault are in $data_dir (DATA_DIR). Delete that folder yourself if you do not need it any more."
fi
if [[ -e /etc/ssh/sshd_config.d/00-orbitbot-harden.conf ]]; then
    echo 'The firewall and the SSH login by key only stay on. To allow the SSH password again: rm /etc/ssh/sshd_config.d/00-orbitbot-harden.conf && systemctl reload ssh'
fi
echo 'OrbitBot was removed.'
