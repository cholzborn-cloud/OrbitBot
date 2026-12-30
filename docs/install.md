# Install, update and uninstall

Read [Security and licence](legal.md#security-read-this-first) before you install. OrbitBot gives
AI programs real access to a computer.

**Status: early beta.** It works for its author, but it has not been tested by many people. The
[roadmap](roadmap.md#checks-still-open) lists what has not been checked with real accounts yet. Expect rough edges and breaking changes.

## Requirements

- For an always-on installation, use a dedicated Ubuntu 24.04 server. The server bundles
  target x86-64 and arm64 (ARM is tested only in the Mac's own VM). Without a server, OrbitBot runs on a Mac with Apple silicon, directly on it or in a
  private Ubuntu VM: see [With the macOS app](#with-the-macos-app).
- The server should have 20 GB of free disk space (the installer stops below 10 GB) and 4 GB of memory or more: each Orbi may use
  up to 2 GB, and two work at the same time unless you choose another number under **Settings → General → Working at
  once**. The browser of an Orbi takes about 1 GB of that and is closed when the
  Orbi has rested for two hours. Port 7420 must be free.
- At least one supported program account: Claude Code, Codex, Cursor or Antigravity. You sign in from
  the UI after the install.

  | Program | Account | How well tested |
  | --- | --- | --- |
  | Claude Code | Claude subscription or Anthropic API key | Best tested; signing in with an account is not fully checked yet |
  | Codex | ChatGPT subscription or OpenAI API key | Used with a real account, less often |
  | Cursor | Cursor account | Used with a real account, less often |
  | Antigravity | Google account | Checked once with a real account |

- To use the macOS app: a Mac with Apple silicon and macOS 13 or newer. The app is not notarized.
- To build from source: Rust 1.90 or newer and a C compiler (Ubuntu: `build-essential`; Mac: `xcode-select --install`; the Mac app also needs [CMake](https://cmake.org) for its speech models). Node is only needed for the development checks.

## Install

### Install on a server

On a fresh Ubuntu server, as an admin user with `sudo`:

```sh
sudo apt-get update && sudo apt-get install -y git
git clone https://github.com/cholzborn-cloud/OrbitBot.git orbitbot && cd orbitbot
sudo ./share/deploy/install-server.sh orbitbot
sudo systemctl start orbitbotd.service
```

The installer builds the checked-out commit, installs Docker and the sandbox image and enables
the service. On a small server this takes a good 20 minutes. Add `--caddy '<domain>'` to prepare HTTPS; [Deploy](deploy.md), step 5, switches it on. OrbitBot listens only on the server itself:

1. Show the login key on the server and copy it.

   ```sh
   sudo cat /opt/orbitbot/data/login.key
   ```

2. Open a tunnel from your computer and leave the terminal open. It prints nothing while it works.

   ```sh
   ssh -NT -o ExitOnForwardFailure=yes -L 127.0.0.1:7420:127.0.0.1:7420 <user>@<server>
   ```

   If it says that the address is already in use, the Mac app or another program has this port. Use another one in
   front, for example `127.0.0.1:7421:127.0.0.1:7420`, and open that port in the browser.
3. Open <http://127.0.0.1:7420>. The browser asks for a password: any user name, and the login key as the password.
4. Sign in to your programs under **Settings → Programs**.

Did you set `AUTH_PASSWORD` yourself, use that instead of the key. Check `COMPUTER=docker`, `TZ` and `USER_NAME`
in `/etc/orbitbot/orbitbot.env`. All steps, settings, backup and restore are in [Deploy](deploy.md).

`TZ` is the time zone of your routines, for example `TZ=America/New_York`. When the Mac app sets up a server, it takes the one
of your Mac; an installation by hand starts with `Europe/Berlin`. To change it later, edit that line and run
`sudo systemctl restart orbitbotd.service`. An update never changes it.

### With the macOS app

1. Download `OrbitBot-<version>-arm64.dmg` from [Releases](https://github.com/cholzborn-cloud/OrbitBot/releases), open
   it and drag OrbitBot to Applications.
2. Open OrbitBot from Applications. macOS blocks it, because the app is not notarized. Click **Done**, not
   **Move to Trash**.
3. Open **System Settings → Privacy & Security** and scroll down to **Security**. Click **Open Anyway** next to OrbitBot
   and confirm with your password. The button is there for about an hour after step 2. On macOS 13 and 14 you can
   instead Control-click the app in the Finder, choose **Open** and click **Open**; since macOS 15 that no longer works.
4. Choose where to run it:

- **New server** installs OrbitBot on an empty Ubuntu server over SSH. Have the server address and the root password
  ready. If your Mac's SSH key is already on the server, leave the password empty. The user must be root.
  Some providers, for example Hetzner Cloud, or DigitalOcean after a password reset, want a new password at the first
  sign-in, which the app cannot set. Then run `ssh root@<server>` in Terminal once, set the new password and use that one.
  The setup turns on a firewall that leaves only SSH open, automatic security updates and, for SSH, sign-in by key only:
  do not use it for a server that also does something else. See [Deploy](deploy.md).
- **My server** connects to an existing installation over SSH.
- **On this Mac** needs no server, only Apple silicon. Orbis can work only while the Mac is awake and OrbitBot is open.
  There are two ways:
  - **Directly on this Mac** (new) needs about 3 GB of free storage. The server comes with the app and runs in your user
    account; OrbitBot downloads Claude Code and Codex. macOS locks each Orbi into its own folder. A few things are missing,
    see [Directly on this Mac](#directly-on-this-mac). Tested on macOS 27 only.
  - **With a computer of their own** needs at least 8 GB of memory and 30 GB of free storage. The app downloads several GB
    and creates a private Ubuntu 24.04 VM with Lima. OrbitBot runs the server and Docker sandboxes inside that VM.
    Quitting OrbitBot, or connecting another way, shuts the VM down; running work stops there.
    Tested on macOS 27 only; Lima is built for macOS 26, on older versions it may not start.

On a server and in the VM, the programs and the Linux desktop load in the background while you go through the first steps.
That takes 15 minutes or more; keep the Mac awake and the server on until the programs appear. The bar can stand still for a few minutes during a large
download; the page then says that it still loads. After a restart, or when the internet was gone, the setup goes on by itself. If it fails, the app says why:
choose **Try again**, it starts over and your data is kept.

Sign in to your AI program during setup. While the app is connected, Orbis can run commands
and use files on this Mac, as you: an Orbi with this access can in the worst case take over your server, because the key
to it is on this Mac ([Security](legal.md#security-read-this-first)). To let them also see the screen and click, grant Screen Recording
and Accessibility when prompted. Eight apps by Apple, such as Calendar, Mail or Notes, you can connect under
**Settings → Plugins → Mac**; for any other app macOS asks when an Orbi first uses it. **Settings → General → Orbis may use this Mac** pauses all access. Pausing also stops the
command, file transfer or screen action that is running; quitting OrbitBot does the same. A program that an already finished command
left in the background keeps running. The first time an Orbi reaches into an app such as Notes, Reminders or Calendar,
macOS asks whether OrbitBot may. If the connection fails, choose **Try again** or
**Choose another way** to return to setup.

#### A server without root sign-in

**New server** signs in as `root`. Some providers, such as AWS and Oracle Cloud, only let in a user like `ubuntu`. Then:

1. Open the app **Terminal** on your Mac and connect the way your provider describes, for example `ssh -i <key file> ubuntu@<server>`.
2. Install OrbitBot there with the commands under [Install on a server](#install-on-a-server). They use `sudo` and build
   the server from source, so this takes a good 20 minutes. OrbitBot does not change the firewall or the sign-in of the server this way.
3. In the OrbitBot app choose **My server**, open **Advanced** and enter the user, for example `ubuntu`. Leave the password empty.

Chats work this way. Control of your Mac and updates from the app need root: update such a server [on the server itself](#update).

**Your SSH key has a passphrase or a file name of its own?** The app cannot ask for a passphrase. Load the key first, then connect
in the app: enter `ssh-add <key file>` in Terminal and type the passphrase. After a restart of the Mac you do not need this again:
the app has its own key on the server by then.

#### Directly on this Mac

What is different from a server or the VM:

- **Your Mac has to be on.** When it sleeps or you quit OrbitBot, your Orbis pause.
- **No live view.** Orbis have no screen of their own here, so you cannot watch them, take over or show them a task.
- **You pay yourself,** on the shop's page in your own browser. OrbitBot does not enter card details here, and a routine
  cannot buy on its own.
- **Google Chrome is needed for websites.** Orbis use it without a window and with logins of their own, apart from your Chrome.
- **Some websites need you,** for example at "I am not a robot". Some shops turn away a browser without a window; there an Orbi
  gets no further.
- **Fewer tools.** Git, Python or Node are not on every Mac.
- **Claude Code and Codex only.** Cursor and Antigravity come later.
- **No 1Password** and no plugins that start a program of their own. Dictation works only on the Mac, with Apple's recognition.
- **Less protected** than a server of its own or the VM: each Orbi is locked in, but everything runs in your user account.
  See [Security](legal.md#security-read-this-first).
- **Your Mac shares the work.** An open Orbi browser needs about 1 GB of memory.

Everything is in the hidden folder `.orbitbot-mac` in your home folder. To back it up, quit OrbitBot first and copy that folder.

The server runs from inside the app, so OrbitBot has to lie in **Applications**: opened from the disk image or from
Downloads, it asks you to drag it there first. If you move the app while it is open, quit it and open it again.

Some commands of an Orbi that runs directly on this Mac would start something outside of its sandbox: open a file, a link
or an app, control another app with AppleScript, run a shortcut, reach Docker or tmux, or write where macOS starts things
later (login items, `.zshrc` and the like, `~/.ssh`). *Ask* shows a card before each of these. In *Auto* some run without a check, such as opening an app or a link,
and a second AI check looks at others, such as opening a file or changing what starts later, and *Allow everything* does not ask. Commands from an Orbi on a server or in the VM do not change.

#### Dictation

In the Mac app, **Settings → Dictation** is where you choose where speech becomes text: **On the server** (the setup
installs it there; if that failed, install it here) or **On this Mac**. In a browser only the server can do it. Then tap the microphone in the chat.

On a Mac with an Apple chip you can download a speech model there: Parakeet Ultra (740 MB, recommended), Canary 180M Flash
(218 MB) or Cohere Transcribe 2.0 (2.4 GB). Nothing is loaded before you click, a stopped download goes on where it was,
and a model can be deleted again. Without one, Apple's recognition does it (macOS asks for the permission; the language must
be available for on-device recognition); set it up as well, then it steps in when a model fails. Say a sentence under
**Try it** to hear how well it works for you. See [ADR 52](adr/0052-speech-models-on-the-mac.md).

If you remove dictation from the server, an update does not install it again.

#### Build the app yourself

To build the app yourself from a clean checkout on the Mac, install the Tauri CLI with `cargo install tauri-cli --locked`.
Choose one source for the server bundles matching your checkout. The server that runs directly on the Mac is built along
with the app.

- With local packages, run `apps/macos/build-dmg.sh --server-bundle-arm64 <path> [--server-bundle-x86_64 <path>]`.
  Include the second package to set up x86-64 servers. `share/release/build-server-bundle.sh` makes them on Linux.
- In a fork with GitHub Actions switched on and `gh` signed in, run `apps/macos/build-dmg.sh` after the Server bundles or
  Release workflow succeeds for this commit. In the main repository the workflows are switched off for now. See [Contributing](../.github/CONTRIBUTING.md#building-the-macos-app).

### Try it on one computer (development only)

This does not isolate the Orbis from your account. You need at least one supported program installed
and signed in as your user.

```sh
git clone https://github.com/cholzborn-cloud/OrbitBot.git orbitbot && cd orbitbot
cp .env.example .env     # optional, defaults work on loopback
cargo build --release --locked   # builds orbitbotd and botctl, the tool the Orbis talk to the server with
./target/release/orbitbotd
```

Open [http://127.0.0.1:7420](http://127.0.0.1:7420). The browser asks for a password: any user name, and as the password
the login key in `./data/login.key` ([ADR 35](adr/0035-orbitbot-is-the-users.md)). Data goes to `./data`, the
Orbis' working folder is `./workspace`.

## Update

The Mac app finds new versions itself: it looks every two hours and when you open it. When one is ready, a blue button
stands at the foot of the sidebar: click it, then **Update**. If Orbis are still working, it says so first. The app opens
again and brings the server along, in its private VM, directly on this Mac or on your own server.
**Settings → General → Check for updates** or **Check for Updates …** in the menu bar looks at once. This works from version 0.5.13 on, with an app from the releases
page that lies in Applications; an app you built yourself is updated by building it again.

To be safe, back up first ([Deploy](deploy.md), step 6). If you swap the app by hand, a server in the VM or on this Mac
follows by itself; for a remote installation choose **Update server** when offered.

**When the update does not come up.** If the new app does not start, the old one comes back by itself. Should OrbitBot be missing
from Applications, for example after a power cut in that second, the old app is `before.app` in
`~/Library/Caches/dev.orbitbot.Orbit/update`: move it back and name it `OrbitBot`. If only the server could
not be updated, the app says why and offers **Update server** again.

**Back to the version before, directly on this Mac.** Before a new version starts for the first time, OrbitBot copies the
database to `~/.orbitbot-mac/backup/<old version>_<date>_<time>.sqlite` and keeps the newest three copies. What you did after that
moment is not in it.

1. Quit OrbitBot and wait until its icon is gone from the menu bar.
2. Copy the whole folder `.orbitbot-mac` to a safe place, so nothing is lost if a step goes wrong.
3. Put the older app into Applications, but do not open it yet.
4. In Terminal, with the name of the copy you want:

   ```sh
   cd ~/.orbitbot-mac
   ls backup
   rm -f data/orbitbot.sqlite-wal data/orbitbot.sqlite-shm
   cp backup/<old version>_<date>_<time>.sqlite data/orbitbot.sqlite
   ```

5. Open OrbitBot. If it asks where to run, choose **On this Mac → Directly on this Mac** again. Versions before 0.5.12 do
   not know this way at all.

For a manual source installation, run these commands in your server checkout. The installer starts the new version itself
when OrbitBot runs; the last line starts it when it did not.

```sh
git pull --ff-only
sudo ./share/deploy/install-server.sh orbitbot
sudo systemctl start orbitbotd.service
```

**When the new version does not start, on a server or in the VM.** Before every update the installer stops OrbitBot for a moment
and copies the database, the programs and the prompts to `/opt/orbitbot/backup/<date>_<time>`. The newest three copies stay, with too little room for an update only the newest. If
the new version does not answer, the installer brings the version before and its database back by itself and says so. What the new
version had made of the database then lies in `/opt/orbitbot/data/failed-update.sqlite` until an update works.

**Back to the version before, on a server.** If the new version runs but you want the old one again, do this on the server. What
you did after the update is not in the copy.

1. Back up what is there now ([Deploy](deploy.md), step 6).
2. Become root with `sudo -i` and look for the copy you want:

   ```sh
   cd /opt/orbitbot
   ls backup
   ```

3. Put it back, with its name in the first line and your account instead of `orbitbot` if you chose another one. A line that
   fails keeps the next ones from running:

   ```sh
   copy='backup/<date>_<time>'
   ls "$copy/orbitbotd" "$copy/orbitbot.sqlite" &&
     systemctl stop orbitbotd.service &&
     install -m 0755 "$copy/orbitbotd" "$copy/botctl" /usr/local/bin/ &&
     cp -R "$copy/prompts/." prompts/ &&
     install -m 0644 "$copy/orbitbotd.service" /etc/systemd/system/ &&
     rm -f data/orbitbot.sqlite-wal data/orbitbot.sqlite-shm &&
     install -m 0600 -o orbitbot -g orbitbot "$copy"/orbitbot.sqlite* data/ &&
     systemctl daemon-reload &&
     systemctl start orbitbotd.service
   ```

A newer Mac app offers the update again when it connects.

Use the account of the first installation instead of `orbitbot` if you chose another one. The Mac app updates a server
only as root: if you connect with another user and cannot sign in as root, update it with these commands.

Existing sandboxes use the new image on their next run and keep their data. The daily update of the programs waits
while an Orbi works or a handoff is open.

## Move to another computer

Let OrbitBot run in one place only: two copies would run the same routines twice. Delete the old one when the new one works.
These steps are not tested on two real computers yet, so keep the old one until you have checked your chats.

**A new Mac, the server stays.** The app's SSH key may be the only way in. On the old Mac, in Terminal:

```sh
cp "$HOME/Library/Application Support/OrbitBot/ssh/id_ed25519" ~/Desktop/orbitbot_ed25519
```

Bring that file to the new Mac, for example with AirDrop into Downloads, and put it in its place there:

```sh
mkdir -p ~/.ssh && chmod 700 ~/.ssh
mv -n ~/Downloads/orbitbot_ed25519 ~/.ssh/ && chmod 600 ~/.ssh/orbitbot_ed25519
```

Install the app, choose **My server** and enter the address without a password. The app finds the key by itself. Then delete the
copy on the desktop of the old Mac: whoever has this file gets into your server.

**A new server.** Set it up with **New server** first. Then back up the old one and restore on the new one: [Deploy](deploy.md), step 6.

**Directly on this Mac.** Quit OrbitBot on both Macs. Pack the folder on the old one:

```sh
tar -C ~ --exclude='*.sock' -czf ~/Desktop/orbitbot-mac.tgz .orbitbot-mac
```

Unpack it on the new Mac before you set up OrbitBot there, then choose **Directly on this Mac**. The archive holds your chats, sign-ins and
keys: delete it afterwards. Use the same user name on both Macs. You may have to sign in to websites again.

```sh
tar -C ~ -xzf ~/Downloads/orbitbot-mac.tgz
```

**The VM on your Mac** (with a computer of their own). Leave OrbitBot open, so that the VM runs, and wait until no Orbi works.
This also is the way to back up the VM:

```sh
export LIMA_HOME="$HOME/.orbitbot-lima"
lima="$HOME/Library/Application Support/OrbitBot/lima-2.3.1/bin/limactl"
umask 077
"$lima" shell --workdir=/ orbitbot sudo systemctl stop orbitbotd.service
"$lima" shell --workdir=/ orbitbot sudo tar -C /opt/orbitbot/data --exclude='./api/orbitbot.sock' -czf - . > ~/Desktop/orbitbot-data.tgz
"$lima" shell --workdir=/ orbitbot sudo tar -C /etc/orbitbot -czf - . > ~/Desktop/orbitbot-config.tgz
"$lima" shell --workdir=/ orbitbot sudo systemctl start orbitbotd.service
```

The two files hold your chats and keys. They also fit a server: that is the way from the Mac to a server of your own. Set that one up
first, then restore both files as in [Deploy](deploy.md), step 6.

## Uninstall

On the Mac, **OrbitBot → Remove OrbitBot … → Remove permanently** in the menu bar permanently deletes
the private VM or the folder `.orbitbot-mac`, the Orbis and their data, app settings, server keys you pasted (keychain), what the page kept and cached files. Back up anything
you need first. Then drag the app from Applications to the Trash. Remote servers remain in place. The app's SSH key is copied to
`~/.ssh/orbitbot_ed25519`; a file already there is never replaced, the key then gets the next
free name (`orbitbot_ed25519_2`, …), which OrbitBot tells you.
"Open at login" is switched off. This key may be the only way into a server that the app set up:
`ssh -i ~/.ssh/orbitbot_ed25519 root@<server>`.

To permanently remove the server installation and its data, back up `/opt/orbitbot` and
`/etc/orbitbot` first. Then run this on the server, in your checkout. If the Mac app set up the server, go to
`/opt/orbitbot-dist` first.

```sh
sudo ./share/deploy/uninstall-server.sh orbitbot --yes
```

This removes the service, data, Orbi sandboxes and the service account if the installer created
it. Data in a folder you chose yourself (`DATA_DIR`) stays, and the script names it. If you switched on HTTPS, take OrbitBot out of
`/etc/caddy/Caddyfile` yourself. Docker and Caddy stay; `sudo docker builder prune -a` frees up to 6 GB of build cache. On a server that the Mac app set up, the firewall, the automatic updates, the app's key in
`/root/.ssh/authorized_keys` and SSH sign-in by key only stay too. To allow the password again:

```sh
sudo rm /etc/ssh/sshd_config.d/00-orbitbot-harden.conf
sudo systemctl reload ssh
```

## Cost

OrbitBot is free software. You pay for the server and for your program accounts. Every turn of an
Orbi is a run of a coding-agent CLI, which uses your subscription limits or API credit. A plain
group request wakes every member. Follow-up turns and the summary can add to the cost. `GET /api/usage`
reports runs, tokens and cost per program where the program reports them (Claude Code reports
tokens and cost, Codex tokens, the others only runs).
