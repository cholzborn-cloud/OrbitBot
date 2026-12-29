# Deploy OrbitBot on a VPS

This guide covers a server. The Mac app can also connect to an existing installation or run
OrbitBot in a private Ubuntu VM on an Apple silicon Mac: see [Install](install.md#with-the-macos-app).

## Easiest: from the Mac app

Create a VPS with Ubuntu 24.04 (x86-64, or arm64, which is tested only in a VM), 4 GB of memory and 20 GB of free
disk space at any provider, open OrbitBot.app and choose **New server**. Enter the server's IP address and root password; a
password that the provider wants changed at the first sign-in must be changed in a terminal first
([Install](install.md#with-the-macos-app)). The app creates
its own SSH key, adds it to the server, uploads the bundled server package and runs
`share/deploy/install-server.sh orbitbot --start`. That quick part (service account, binaries,
service) takes a few seconds; the setup then continues in the app with name, Mac permissions
and the first Orbi. Meanwhile the unit `orbitbot-setup` installs system packages,
Docker, the Orbis' sandbox image (programs and an XFCE Linux desktop for the live screen) and
speech input in the background, logging to `/var/log/orbitbot-setup.log` and reporting to
`DATA_DIR/setup.json` (`GET /api/setup`). It goes on after a restart and when it was killed, waits while there is no internet, tries a failed step twice more, and
first removes what a cut-off image build of OrbitBot left behind. When it failed, the app starts it again
(`POST /api/setup/retry`, watched by the unit `orbitbot-setup.path`). Only signing in to programs and plugins waits for
it. The speech model is chosen from the server's memory and cores (see
`share/deploy/speech/Dockerfile`). The password is used once and never stored. Afterwards
the server runs on its own; the app only opens an SSH tunnel while it is open.
A server OrbitBot sets up from scratch also gets `--harden`: `ufw` with only SSH open (OrbitBot
listens on loopback and is reached through the tunnel), automatic security updates
(`unattended-upgrades`) and, once root logs in with a key, SSH password login off
(`/etc/ssh/sshd_config.d/00-orbitbot-harden.conf`). Updates and servers that ran before never
get it, so an update does not change how a server is reached. `--tz <zone>` puts the Mac's time zone into a new
`orbitbot.env`; one that is there keeps its `TZ`. `share/deploy/uninstall-server.sh orbitbot --yes`
(in `/opt/orbitbot-dist` when the app set up the server) removes OrbitBot from a server again (back up `/opt/orbitbot` and `/etc/orbitbot` first). It removes
the service account and its home only if the installer created it (marker
`/etc/orbitbot/created-user`); an account that existed before stays, and is only taken out of the
`docker` group if the installer added it (marker `/etc/orbitbot/added-docker-group`). It removes only containers with the OrbitBot label and the throwaway
`orbitbot-login-*` containers, not every container whose name starts with `orbitbot-`.

The installer also prepares the Mac bridge ([ADR 9](adr/0009-orbi-controls-the-mac.md)): the
private folders `/run/orbitbot` and `/run/orbitbot/mac` (`0700`, service account, recreated at
boot by `/etc/tmpfiles.d/orbitbot.conf`) and `/etc/ssh/sshd_config.d/orbitbot.conf` with
`StreamLocalBindUnlink yes` (a reconnect replaces a stale socket) and, inside a
`Match User root` block, `StreamLocalBindMask 0111`, so the mask applies only to the root login
the Mac app uses, not to other SSH users. The same block sets `ClientAliveInterval 30` and
`ClientAliveCountMax 3`: a Mac that sleeps or loses the network says no goodbye, and without
these sshd keeps the dead tunnel and its socket. A server installed earlier gets them when the
installer runs again. The app connects as root, so without the mask its socket would be `0600 root` and the service
account could not use it; the `0700` folder is what keeps other accounts out. The installer
checks the settings with `sshd -t` and reloads SSH, which keeps open sessions. Where SSH waits for its first
connection (Ubuntu's `ssh.socket`), there is nothing to reload yet.
`uninstall-server.sh` removes both files again. The server finds the Mac under `MAC_SOCKET_DIR`
(default `/run/orbitbot/mac`).

The release app ships one package per server processor, `orbitbot-server-linux-x86_64.tar.gz` and
`orbitbot-server-linux-aarch64.tar.gz`. The workflow "Server bundles" builds both;
`apps/macos/build-dmg.sh` fetches them for the commit it builds. A local ARM-only build can
provision ARM64 servers.

## Manual installation

Replace values in angle brackets. Use a dedicated VPS and dedicated Linux accounts
without sudo access for OrbitBot and its harnesses.

The usual values of an installation: `<orbitbot-port>` is `7420`, `<data-dir>` is `/opt/orbitbot/data` and `<service-user>` is
`orbitbot`.

1. **Prepare the VPS.** Choose plain Ubuntu 24.04 or newer on x86-64 or arm64. Add your SSH
   public key during setup. Allow SSH through the VPS firewall and keep the OrbitBot
   port closed to the internet.

   ```sh
   ssh -p '<server-ssh-port>' '<admin-user>@<server-ip>'
   sudo apt-get update
   sudo apt-get install -y git
   ```

2. **Clone and install.** Make sure the admin account can read the repository.
   Clone it and run the installer. It builds the checked-out commit,
   installs both binaries and prompts, builds the sandbox image with that commit's
   `botctl`, installs Docker, and enables the service for boot.

   ```sh
   git clone https://github.com/cholzborn-cloud/OrbitBot.git '<checkout-dir>'
   cd '<checkout-dir>'
   sudo ./share/deploy/install-server.sh '<service-user>'
   ```

   For HTTPS, append `--caddy '<domain>'` to the installer command. The Caddy package starts Caddy at once: on a fresh
   server it answers on port 80 with its own default page. OrbitBot is reachable there only after step 5.

3. **Check the settings.** Open the root-owned environment file. A fresh server
   installation selects `COMPUTER=docker`; local development defaults to
   `COMPUTER=local`. For an update from an older VPS deployment, set
   `COMPUTER=docker` explicitly. Keep `HOST` at IPv4 loopback. Set `USER_NAME` and `TZ`. For
   HTTPS, set `AUTH_PASSWORD` to a long, unique password. Relative paths are based on
   `/opt/orbitbot`.

   ```sh
   sudoedit /etc/orbitbot/orbitbot.env
   ```

   `MAX_CONCURRENT_RUNS=2`, `SANDBOX_CPUS=1` and `SANDBOX_MEMORY=2g` fit the test
   VPS. Two harnesses can run while additional Orbis stay queued. Adjust all three
   together for different capacity. `MAX_CONCURRENT_RUNS` is only the start value: a number
   chosen in the app (**Settings → General**, with a recommendation for this computer) wins
   over it, and later changes to the variable have no effect until the settings are reset. `SANDBOX_IMAGE` defaults to the image built by
   the installer.

   Optional plugins need no environment variable or dashboard-specific user id. Open
   **Settings → Plugins** in the web UI and paste the installation's Composio API key. It is stored as
   the encrypted `composio` vault entry. OrbitBot generates its own random Composio user id
   in SQLite; connected accounts from other installations are ignored. Connect each app
   through its card. Custom MCP servers can use remote HTTPS with vault-backed headers, or
   a command. Command servers run as the OrbitBot service account on the daemon host, so
   install only trusted commands and keep their secrets in the vault or their own protected
   configuration, never in plugin arguments.

4. **Sign in to the harnesses from the app.** Start OrbitBot and check health:

   ```sh
   sudo systemctl start orbitbotd.service
   curl -fsS 'http://localhost:<orbitbot-port>/healthz'
   ```

   With `--start` (the Mac app uses it) the installer starts the service and runs the same check itself.

   Open OrbitBot in the browser as in step 5, then come back here and open **Settings →
   Programs** (setup shows the same list). Each program has one main button:
   **Sign in** starts the program's own sign-in on the server and shows its link or
   device code; finish it in the browser. The server then copies the credentials to
   every Orbi of that program and to the service account. **Sign out** removes them
   again, and **Use API key** stores a provider API key instead (not for
   Antigravity, which signs in with a Google account only). Claude Code offers
   **Account** and **API key** side by side; it keeps the account's login itself in
   `DATA_DIR/auth/claude/login`, which the Orbis can only read
   ([ADR 37](adr/0037-claude-code-keeps-its-login.md)).
   **Install missing programs** installs what is missing. A chat whose program
   is signed out shows a card with **Sign in now**. The managed Docker installation
   refreshes program versions once per UTC day. Each bot adopts the rebuilt image
   when its next run starts.

   On a computer reached over SSH (`COMPUTER=ssh://…`) the app cannot run the
   sign-in; sign in there in a terminal as that user (`claude auth login`,
   `codex login --device-auth`, `cursor-agent login`, `agy`).

   With Docker the sign-in on the server is the one source. Claude Code's login is never
   copied. For the others a new sandbox gets the credential files of its own harness: Codex
   `.codex/auth.json`, Cursor `.config/cursor/auth.json`, Antigravity
   `.gemini/antigravity-cli/antigravity-oauth-token` and
   `.config/antigravity/credential-user-scope`. Before and after every run a sandbox whose
   login is older gets the current one; a newer one is never overwritten.

   Claude Code renews its own login, the server renews the Codex login
   ([ADR 17](adr/0017-server-renews-logins.md)). Cursor and Antigravity renew theirs in the
   sandbox. A provider account used by several Orbis must allow concurrent sessions; follow
   that provider's account limits. Never paste tokens into the Orbi chat or commit credential
   directories.

5. **Open OrbitBot.** For private access, run this on your Mac and leave the terminal
   open. Open `http://localhost:<local-port>`. The browser asks for a password: any user name, and as the password the
   login key of the server (`sudo cat /opt/orbitbot/data/login.key`). The Mac app reads the key itself; when `sudo` asks for
   a password on your server, it asks you for the key once and keeps it in the keychain.

   ```sh
   ssh -NT -p '<server-ssh-port>' -o ExitOnForwardFailure=yes \
     -L 'localhost:<local-port>:localhost:<orbitbot-port>' \
     '<admin-user>@<server-ip>'
   ```

   For HTTPS, point `<domain>` to `<server-ip>` in DNS and allow ports 80 and 443.
   Set `AUTH_PASSWORD` and check that this prints `401` before activating Caddy (`403` means that no password is set):

   ```sh
   sudo systemctl restart orbitbotd.service
   curl -sS -o /dev/null -w '%{http_code}\n' -H 'Host: <domain>' \
     'http://localhost:<orbitbot-port>/api/state'
   ```

   If Caddy was not prepared in step 2, run the installer with `--caddy`. On a fresh
   VPS activate it as follows. If other sites exist, merge the OrbitBot block into
   the existing Caddyfile instead and validate that combined file.

   ```sh
   sudo caddy validate --config /etc/caddy/orbitbot.Caddyfile --adapter caddyfile
   sudo install -m 0644 /etc/caddy/orbitbot.Caddyfile /etc/caddy/Caddyfile
   sudo systemctl enable --now caddy.service
   sudo systemctl reload caddy.service
   ```

   Open `https://<domain>` and enter any username and the configured password.

6. **Back up and restore.** Wait for active tasks and stop OrbitBot so SQLite and
   files are consistent. Persistent sandbox workspaces, harness state, browser
   profiles, memory, messages and routines are under `DATA_DIR`; container root
   filesystems are disposable. Keep protected copies off the VPS and include the
   environment file separately. This includes `login.key` (delete it and restart to sign every window out), `vault.key`
   and the encrypted vault table. The last two are required to restore secrets. Keep the key file mode at `0600`. If
   `ORBITBOT_VAULT_KEY` is set instead, restore that exact value through the protected
   environment file; losing either form of the key makes vault entries unreadable: the server
   still starts and **Settings → Vault** says so.

   ```sh
   umask 077   # the archives hold the keys: only you may read them
   sudo systemctl stop orbitbotd.service
   sudo tar -C '<data-dir>' --exclude='./api/orbitbot.sock' -czf - . > '<data-backup-file>'
   sudo tar -C /etc/orbitbot -czf - . > '<config-backup-file>'
   sudo systemctl start orbitbotd.service
   ```

   To restore, stop the service, move the failed data directory aside instead of
   deleting it, recreate it with the service account's ownership, extract both
   archives and start again:

   ```sh
   sudo systemctl stop orbitbotd.service
   sudo mv '<data-dir>' '<data-dir>.before-restore'
   sudo install -d -m 0700 -o '<service-user>' '<data-dir>'
   sudo tar -C '<data-dir>' -xzf '<data-backup-file>'
   sudo chown -R '<service-user>':'<service-user>' '<data-dir>'
   sudo tar -C /etc/orbitbot -xzf '<config-backup-file>'
   sudo systemctl start orbitbotd.service
   ```

   Existing managed containers are recreated against the restored API socket on
   their next runs. Their old root filesystems contain no unique persistent state.

7. **Update and check logs.** Pull a newer commit and rerun the installer with the same account; with another one it
   stops, because only the first account can read the data. An update by the Mac app keeps the account. The installer builds
   a new image. Existing sandboxes adopt it on their next run without losing their
   mounted state.

   ```sh
   git pull --ff-only
   sudo ./share/deploy/install-server.sh '<service-user>'
   sudo systemctl start orbitbotd.service   # does nothing when the installer has started it
   sudo journalctl -u orbitbotd.service -n 100
   ```

   Log lines read `LEVEL subsystem: text` (`INFO`, `WARN`, `ERROR`); filter with
   `journalctl -u orbitbotd.service | grep -E 'WARN|ERROR'`.

8. **Optional: close your provider's internal addresses.** The containers of the Orbis use the network like the
   server does, so they reach other machines in its private network and, at most cloud providers, the metadata
   service at `169.254.169.254`, which may hand out setup data or keys of the server. `ufw` does not filter
   containers. OrbitBot does not change this by itself, because some providers answer name lookups at the same
   address (Google Cloud does). Where yours does not, close it and try whether an Orbi still opens a website:

   ```sh
   sudo iptables -I DOCKER-USER -d 169.254.169.254 -j REJECT
   ```

   The rule is gone after a restart unless you save it, for example with `iptables-persistent`. For a private network
   add a line with its range, and leave out what the Orbis should reach.

## Use SSH as the computer

A second Linux account on the same VPS is enough to test SSH; a second VPS works the
same way. This mode is separate from the recommended per-Orbi Docker sandbox and
uses the computer account's shared workspace. The computer needs Ubuntu 24.04 on x86-64.

1. On the server, create a dedicated Ed25519 key as the server service account. Then copy
   the installer and only the public key to `/tmp` on the computer. Run these in the
   repository checkout:

   ```sh
   sudo -iu '<service-user>'
   install -d -m 0700 ~/.ssh
   ssh-keygen -t ed25519 -N '' -f ~/.ssh/id_ed25519   # no passphrase: the server cannot type one
   exit
   sudo cp "$(getent passwd '<service-user>' | cut -d: -f6)/.ssh/id_ed25519.pub" /tmp/orbitbot-server.pub
   cp share/deploy/install-computer.sh /tmp/orbitbot-install-computer.sh
   # Only for a second VPS; a second account on the same VPS already sees both files.
   scp -P '<computer-ssh-port>' /tmp/orbitbot-install-computer.sh /tmp/orbitbot-server.pub \
     '<admin-user>@<computer-host>:/tmp/'
   ```

   On the computer, prepare the account:

   ```sh
   sudo bash /tmp/orbitbot-install-computer.sh '<computer-user>' \
     --authorized-key /tmp/orbitbot-server.pub \
     --workspace '<absolute-computer-workspace>'
   ```

2. Copy the matching `botctl` and check access from the server service account. Check
   the computer's SSH host key fingerprint before accepting it. Every run copies the
   prompt library automatically.

   ```sh
   sudo -iu '<service-user>'
   scp -P '<computer-ssh-port>' /usr/local/bin/botctl \
     '<computer-user>@<computer-host>:.local/bin/botctl.new'
   ssh -p '<computer-ssh-port>' '<computer-user>@<computer-host>' \
     'chmod 0755 ~/.local/bin/botctl.new && mv -f ~/.local/bin/botctl.new ~/.local/bin/botctl && command -v claude codex cursor-agent agy botctl agent-browser'
   exit
   ```

3. Keep `GatewayPorts no` and allow remote Unix-socket forwarding on the computer
   (`AllowStreamLocalForwarding remote` in its SSH server configuration). No manual
   long-lived tunnel is needed for an Orbi run: each run opens its own reverse Unix socket
   and closes it with the run. On a Mac, install the native app from [Install](install.md#with-the-macos-app)
   and grant OrbitBot **Screen Recording** and **Accessibility**. Keep OrbitBot running while an
   Orbi works on the Mac. The updated macOS `botctl` sends `screen` actions to the app's
   local-only Unix socket; screenshots and input then carry the app's permissions. The socket
   is mode 0600 and no credential or value is stored in it. Neither `screencapture` nor
   `cliclick` is needed.

   For live viewing, also enable **System Settings → General → Sharing → Screen Sharing**
   for the SSH account. Live viewing opens a dedicated SSH connection to local VNC port 5900
   on demand, independently of the run. No VNC port is exposed by OrbitBot. If macOS requests
   VNC credentials, the web UI asks for them for that connection only; they are not stored.

4. Switch the server environment and restart:

   ```dotenv
   COMPUTER=ssh://<computer-user>@<computer-host>:<computer-ssh-port>
   COMPUTER_WORKSPACE=<absolute-computer-workspace>
   ```

   For self-SSH, choose a workspace outside the server runtime directory. Memory is
   copied to the computer before a run and edited files are copied back afterwards.
   Stop, timeout and shutdown terminate the remote process group and close that
   Orbi's browser session. Log in to the harnesses as the computer account.


## Speech input (optional)

The Mac app can also dictate on the Mac itself, without this; see [Install](install.md#dictation).

The installer builds the `orbitbot-speech` image in the background and picks the model by
the server's size: Parakeet TDT 0.6B v3 in int8 on a normal VPS (about 1 s for 8 s of speech
on 2 cores, plus about 3 s container start), full precision from 8 cores and 16 GB, and
Whisper base in int8 below 3 GB of memory. Set the build argument `SPEECH_MODEL`
(for example `nemo-parakeet-tdt-0.6b-v3:int8`) to override it, and again after every update, which builds the automatic choice:

```sh
sudo docker build --build-arg SPEECH_MODEL='<model>' -t orbitbot-speech share/deploy/speech
```

`POST /api/transcribe` turns a recording into text on the server. Without that image it stays off (503)
until `TRANSCRIBE_COMMAND` names a local command that prints the text of the audio
file it receives. `share/deploy/transcribe-parakeet.sh` uses NVIDIA Parakeet TDT 0.6B v3
(German and English) with ONNX Runtime on the CPU. These are runtime dependencies
outside the Rust build: ffmpeg, Python 3 with the `onnx-asr` package and about
2.4 GB of model cache. No cloud transcription service is used. The manual alternative:

1. Install the runtime once, as the admin account:

   ```sh
   sudo apt-get install -y ffmpeg python3-venv
   sudo python3 -m venv /opt/orbitbot/parakeet
   sudo /opt/orbitbot/parakeet/bin/pip install 'onnx-asr[cpu,hub]'
   sudo install -m 0755 share/deploy/transcribe-parakeet.sh /usr/local/bin/orbitbot-transcribe
   ```

2. Download the model as the service account and check both languages with a short
   recording each (the first call downloads the model). The service account cannot read your home folder, so the
   recordings go to `/tmp` first:

   ```sh
   sudo install -m 0644 '<german-sample.wav>' /tmp/german.wav
   sudo install -m 0644 '<english-sample.wav>' /tmp/english.wav
   sudo -iu '<service-user>' /usr/local/bin/orbitbot-transcribe /tmp/german.wav
   sudo -iu '<service-user>' /usr/local/bin/orbitbot-transcribe /tmp/english.wav
   ```

3. Set `TRANSCRIBE_COMMAND=/usr/local/bin/orbitbot-transcribe` in
   `/etc/orbitbot/orbitbot.env` and restart the service. `GET /api/state` then
   reports `"speech": true`.
