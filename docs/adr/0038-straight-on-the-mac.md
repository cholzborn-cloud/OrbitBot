# 38. The server straight on the Mac, one macOS sandbox per Orbi

Date: 2026-12-22 · Status: accepted and built, amends [ADR 6](0006-docker-sandbox-per-orbi.md), [ADR 9](0009-orbi-controls-the-mac.md), [ADR 35](0035-orbitbot-is-the-users.md) and [ADR 37](0037-claude-code-keeps-its-login.md) · Decided by: the maintainer

## Context

"On this Mac" runs the server in a private Ubuntu VM. That needs about 30 GB of disk, 8 GB of memory and a
long first start, before the first Orbi says hello. Many users only want an Orbi that answers, researches and works with
files, and have a Mac that is on anyway.

**What we protect:** the vault key, the database, the login key, the logins of the programs, the other Orbis and
the files, passwords and apps of the user.
**Against whom:** an Orbi that follows an instruction from a web page, a mail or another Orbi. Not against a person
who already owns the Mac.

Points marked *measured* were tried on macOS 27.4 on Apple silicon. Points marked *assumed* wait for the check on a real Mac.

## Decision

- **A new kind of computer, `COMPUTER=mac`.** The app brings `orbitbotd` and `botctl` and starts the server as its
  own child on `127.0.0.1`. In `connection.json` the kind is `native`. `local` stays for development.
- **Setup shows it first, marked "New".** The VM stays below it, "With its own computer for your Orbis (30 GB)".
  Existing VMs are not moved.
- **One Seatbelt sandbox per Orbi** (`sandbox-exec`, `seatbelt.rs`) takes the place of the container of ADR 6. It denies
  everything that is not listed: the Orbi has its own folder, its own temporary folder, the internet, the Orbi API and
  eight ports of its own on this Mac. Nothing of OrbitBot starts a program for an Orbi outside it; a part that is
  missing refuses instead of running unprotected.
- **Everything lies in `~/.orbitbot-mac`** (0700), not in Application Support: the approvals refuse every command that names
  that folder (ADR 35), and a Unix socket path holds only 104 bytes.

  ```text
  data/                      DATA_DIR: database, vault.key, login.key, auth/, api/orbitbot.sock
  data/bots/<id>/            the Orbi's own computer: home/ workspace/ browser/ MEMORY.md
  data/sandbox/<id>.json     the Orbi's ports
  programs/<name>/<version>/ and the links programs/bin/<name>
  t/<id>/                    the Orbi's temporary folder, short on purpose
  backup/<version>_<date>_<time>.sqlite  the database before a new version starts
  ```

- **Orbis reach the server only through the Unix socket** `data/api/orbitbot.sock` with the token of their run. The TCP port is closed
  to them in the sandbox, not only by the login key.
- **Code asks what a computer can do, not which kind it is** (`computer.rs`). The table is a test:

  | | local | ssh | docker | mac |
  | --- | --- | --- | --- | --- |
  | Each Orbi locked into its own area (`is_isolated`, `own_root`) | no | no | yes | yes |
  | Live screen (`has_live_screen`) | no | yes | yes | no |
  | The user can show a task (`can_teach`) | no | no | yes | no |
  | The server types the card into the shop (`can_pay_in_browser`) | no | no | yes | no |
  | The Orbi's own browser (`can_browse`) | yes | yes | yes | with Google Chrome |
  | Speech input (`has_speech`) | yes | yes | yes | no |
  | Plugins that start a program (`has_command_servers`) | yes | yes | yes | no |

  `GET /api/state` gives the same answers as `can`, so a screen hides what is not there.
- **Programs are OrbitBot's own copies**, loaded with a pinned checksum. A Claude Code or Codex the user
  installed is never used, updated or signed out. Codex comes with its helper `codex-code-mode-host`: without it no
  tool of Codex runs.
- **A new server first ends what a crashed one left running.** It continues that work, so the old run must not go on
  beside it.
- **The Claude login is one file, as in ADR 37, but the server writes it.** `claude auth login` cannot save its login here
  (*measured* with a real account, 2.1.347 and 2.1.352: "Couldn't save your login", with an empty home and with the keychain
  closed). So the sign-in is `claude setup-token`, Anthropic's own command for a token that lasts a year:
  - The server follows the program's screen (`setup_token.rs`), takes the token from it and writes
    `auth/claude/login/.credentials.json` (0600, in one step). Only then the sign-in counts as done. The token is in no
    answer, log, database or vault. The raw output is not enough: the program skips characters that already stand there.
  - `refreshToken` is `null` and `subscriptionType` is left out; Claude Code answers without them (*measured*). It never
    renews this file, so nothing looks after it and nobody but the server writes it.
  - `claude auth status` calls every such token signed in, also an invalid one, and names no account (*measured*). OrbitBot
    shows the date (364 days), no e-mail and no plan, and asks for a new sign-in after it or after a refused run.
  - Signing out deletes the file. The token stays valid at Anthropic, so OrbitBot links
    <https://claude.ai/settings/claude-code>.
  - **This goes back on a point of ADR 37**, which gave up `setup-token` because Anthropic's rules say developers "may not
    collect, store, or intermediate Claude.ai credentials or session tokens". Here the server handles the token for a moment and
    stores it on the user's own Mac. The maintainer confirmed on 2026-12-23 that the account stays
    a choice here beside the API key; [Legal](../legal.md) names the rule. The API key has no such question.
- **API keys of Claude Code and Codex are files, not variables**: `auth/claude/login/api-key`, read with `apiKeyHelper`, and
  Codex's own `auth.json` (*measured* with invented keys). The sandbox opens the first one, and only that file, for runs and
  single answers of Claude Code. With `apiKeyHelper` Claude Code tries a refused key ten times, for almost five minutes
  (*measured*); OrbitBot ends the run after the third.
- **Orbis can never read `~/.orbitbot-mac` through the Mac bridge.** `botctl mac run` (ADR 9) now reaches the machine the server
  lives on, so the bridge starts its commands in a small sandbox of their own: everything allowed but that folder.
  Reading and writing files refuse resolved paths into it. This is on for every kind of connection, from the moment the
  folder is there: an app that is connected to a server elsewhere closes it too.
- **A Mac command starts nothing outside of that sandbox** while the server runs straight on this Mac. *Measured*: a script
  with `open -gj X.app` was enough to read the vault key, because macOS starts the app without the sandbox. So `open`,
  AppleEvents, `launchctl`, shortcuts, the sockets of tmux and Docker and SSH to this Mac are closed, and so is writing where
  macOS or a shell starts something later (`START_PATHS` and `START_NAMES` in `bridge.rs`: LaunchAgents, `.zshrc`, `~/.ssh` …).
  When the user agreed on a card, the server sends `"escape": true` with `/mac/run`, or `escape=1` with `/mac/write`: these
  rules are off for that one request, the folder of OrbitBot stays closed. Without the field they hold. Connected to a server
  elsewhere or the VM, Mac commands work as before.
- **No run without the full prompts.** They lie in the app; when the user moves it, the server refuses new runs and says so
  instead of going on with a short stand-in (`Prompts::complete`).
- **The user pays himself.** The card shows shop, total and a button that opens the shop in his browser.
- **The Orbi's browser comes last**: Google Chrome of the user, started without a window in a sandbox and with a profile of the Orbi,
  driven by `agent-browser` 0.45.0 (Apache-2.0, already in the sandbox image) with a pinned checksum. Without Chrome,
  OrbitBot says "Install Google Chrome" and loads no browser itself. Only the npm package with the one program for Apple
  silicon is loaded, from `registry.npmjs.org`, without Node; it has no signature of a maker, so the checksums of the package and
  of the program stand in `programs.rs`.
- **Chrome opens no debugging port** (`mac_browser.rs`). Such a port takes orders from every program of the user. Chrome
  talks to the server over a pipe (`--remote-debugging-pipe`); the server passes the messages of `agent-browser` on, on the
  Orbi's first port and only with a random token. *Measured*: another Orbi reaches neither the port nor the token, a web page is
  refused. Chrome does not reach that port, only the other seven of its Orbi.
- **Files of the browser.** A download lands in `workspace/downloads` with a click on it; `agent-browser download` refuses with a
  browser it did not start itself, so `botctl browser download` clicks and waits for the file. Of the Orbi's folder Chrome sees the workspace and its own profile, nothing else.
- **`agent-browser` is no wall against its own Orbi.** It keeps hostile web pages out. The Orbi can read the key of its own
  browser and send Chrome orders itself (`chrome://` pages, extensions, another download folder). *Measured:* nothing is
  gained, because the wall is the `browser` sandbox: files outside, `localhost`, the server and other Orbis stay closed.
- **The browser reaches the home network**, like every program of the Orbi: the sandbox rules know only `localhost` or everything.
- **A browser stays far below what the watcher allows.** *Measured* with four tabs (Wikipedia, Apple, YouTube, OpenStreetMap):
  less than 1 GB and 17 programs, `agent-browser` included.
- **After an update of Chrome** the next run starts the new one; a run that goes on keeps the old one.
- **Chrome is not disguised.** It says in its user agent that it runs without a window; some sites turn it away.

## Threats and what stands against them

| # | Threat | Answer | What stays |
| --- | --- | --- | --- |
| 1 | An Orbi talks to `127.0.0.1:PORT` | All local TCP closed but its own ports; user routes also want the login key | – |
| 2 | An Orbi talks to the app's bridge socket | Unix sockets closed but the API and its own; the bridge takes only the server's process | – |
| 3 | An Orbi reads the environment of other processes | Closed by two rules together, `process-info*` and `sysctl-read` of `kern.proc` (*measured* against a program outside, another Orbi and another run; with one of the two open it is readable again). The run token still comes in a file (`ORBITBOT_TOKEN_FILE`) in the Orbi's own folder, and so do the API keys of the programs | See the limits: programs outside the sandbox. The same rules hold for Mac commands |
| 4 | `botctl secret run` puts a vault value into an environment | As 3, also in the sandbox of the bridge | A program of the user outside of both can read it while it runs |
| 5 | `botctl mac run` reads the vault key, the database or the login key, itself or through a program it starts | The sandbox of the bridge without ways out (*measured* with `open`, AppleScript, `launchctl` and more), path check for files | What the user runs himself later: a git hook, `~/.gitconfig`, a program in `~/.local/bin` or an app an Orbi changed. Programs with a sandbox of their own fail in it (*measured*), probably also `sudo` (*assumed*) |
| 6 | An Orbi leaves a link, the unprotected server follows it | The server reads for an Orbi only inside its sandbox (`Computer::read_as`) | – |
| 7 | An Orbi pretends to be another one | The token belongs to the run, plus 3 | – |
| 8 | Processes live on after a stop | The server ends every process that may write the Orbi's folder (`sandbox_check`), also one that left its group. What a command left running stays after its run, as in a container, until the Orbi is paused, stopped or deleted or the server ends; the watcher of row 13 bounds it. A check script has a mark of its own and nothing of it stays | `sandbox_check` is not documented by Apple |
| 9 | A sandbox in a sandbox does not start (*measured*) | Claude Code and Codex run without their own; ours is stricter | – |
| 10 | AppleEvents, `open`, `launchd` start something outside | Denied (*measured*), again at the end of the profile | – |
| 11 | The keychain | No access to its service or its files (*measured*: nothing readable) | – |
| 12 | Full disk, screen or camera access of the app passes to its children (*assumed*) | Seatbelt counts on top; no window server, no `tccd` | Waits for the check on a real Mac |
| 13 | An Orbi uses up the Mac | Two runs and one browser at a time, time limits. A watcher in the server adds up every second what the programs of an Orbi use and ends them all above 512 processes or half of the Mac's memory | macOS has no hard limit for a group of processes: for a second or two an Orbi can still slow the Mac down. No limit for the processor and the disk |
| 14 | An Orbi changes the shared Claude login | Read-only for Orbis | It can still read it, as in ADR 37 |
| 15 | Chrome runs without its own sandbox | Seatbelt limits it to the Orbi's folder | A hole in Chrome reaches what the Orbi reaches |
| 16 | A program of the user drives the Orbi's Chrome | No debugging port, a token for the way through the server | A program of the user that is not locked in can read the token, like all files of the user |

## Limits, said plainly

- **Weaker than a server of its own.** Every Orbi is locked in, but all of it runs in the user's account and on one
  kernel. A hole in Seatbelt is a hole in the wall; Apple calls `sandbox-exec` deprecated.
- **No secrets in an environment stays the rule**, although no Orbi can read another process, neither from its own sandbox nor
  with `botctl mac run`. Programs outside can: those of the user, and what a command started after a yes on a card. That holds for
  `botctl secret run`. The API keys of the programs are files.
- **Mac commands do not see other programs**, also not after a yes on a card: `ps`, `top`, `pgrep`, `pkill`, `killall`, `lsof` and
  debuggers fail, because each of them would also show arguments, environments or memory (*measured*). `netstat -anv` lists no
  listening ports and says nothing about it (`netstat -an` does). The bridge runs two fixed commands itself instead (`LISTS` in `bridge.rs`): the programs with
  number and name, and who listens on which port. A refused command names both.
- **The sandbox closes this Mac, not the network it is in.** An Orbi can reach the router and other devices at home.
- **`botctl mac run` leaves its sandbox only with a card.** Starting programs, scripts to other programs and files that run later
  are closed. The server opens them for the one command the user allowed (`escape`, see [api.md](../api.md)). Left open: files a
  program of the user runs some day, like a git hook or `~/.gitconfig`, and an app with the name of a known one that somebody
  put on this Mac.
- **A command that was already waiting is not caught.** A program an Orbi started on the Mac before `~/.orbitbot-mac`
  was there runs on without these rules until it ends.
- **Moving the mouse stays with the approval cards.** The sandbox of the bridge does not stop an Orbi from using Finder or
  Terminal by clicks; ADR 9 and ADR 35 do what they can there.
- **An Orbi that uses Claude Code can read the Claude token**, which lasts a year and can only be ended at Anthropic. It allows
  answers only (`user:inference`), not the profile or the sessions of the account.
- **The Mac must be on.** When it sleeps or OrbitBot quits, the Orbis pause.
- **Not there:** live screen, teaching by showing, paying by the server, dictation by the server (the Mac app can do it itself with Apple's recognition on the device), 1Password, plugins that start a program, Cursor and
  Antigravity. Tools like Python or Git are only there when the Mac has them.

## What we compared

| Way | Why not |
| --- | --- |
| Only the VM | 30 GB and 8 GB of memory for the first try. Stays for everybody who wants a full computer per Orbi |
| A LaunchAgent for the server | Would run without the bridge, with rights of its own, and stay behind when the app is deleted |
| Data in Application Support | Refused by our own approvals, a blank in the path, too long for sockets |
| Claude Code and Codex of the user | Unknown versions, his login and settings, updates in the middle of a run |
| `COMPUTER=local` for users | No wall at all between the Orbis, the server and the user's files |
| Loading a browser ourselves | Hundreds of megabytes that need updates of their own; most Macs have Chrome |
| Paying in the Orbi's browser | ADR 31 needs the pay container or a screen to take over; neither is here |
| Mac commands without a wall around OrbitBot's data | One disguised read would give away the vault key |

## Change for 0.5.15 (maintainer, 2026-12-27)

A way out of the sandbox follows the approval mode. `ask` cards every one, as before. `auto` runs the ones on a known
app without a card and asks the reviewer about `mac_escape:` ones; `all` asks nothing. Money, commands nobody can read,
"Erst fragen" rules, deleting for good and publishing keep their cards as in [ADR 33](0033-approval-modes.md). The
sandbox itself is unchanged: it opens only for the one command that passed the gate. This ends "no mode waives it".

Security review of 0.5.15: in every mode a card comes for what keeps running or opens the Mac (start and login items,
shell start files, `~/.ssh`, typing into a terminal, `open` of a script, installer or program) and for a script file
that cannot be read; this also holds when the Mac works over the app's bridge. Script files (`bash x.sh`, `python3 x.py`,
`osascript x.scpt`, up to 40 KB) are read from the Mac and judged like the command itself. A shell or AppleScript file
that the command runs first is put into the command, so exactly the judged text runs; a file in another language or one
that runs later stays a file and asks when it gets out of the sandbox. Not covered: a sandboxed script that is changed
between the look and the run when it is not the first thing the command does.

Before a command or `mac push --overwrite` replaces a file, the old one is copied to
`~/Library/Application Support/OrbitBot/Sicherungen/<date>/` (0700; up to 100 MB a file, 5 versions, 30 days, 2 GB). The Mac's
own Trash is not used: macOS protects it, and without Full Disk Access writing there fails. While the app's sandbox is there,
no command can write or delete in that folder but the server's own copy script (`"backup": true`); with a server elsewhere and
no folder closed, there is no sandbox and so no such lock. A card appears in "Auto" only when something is there that cannot
be copied (a folder, too big, no room); after a yes the command runs without the copy. A target only known when the command
runs goes to the reviewer. Temporary folders and the Orbis' own work
folders are replaced without a copy; Downloads counts like any other folder (2026-12-27): a copy, or a card when none can be made.

Scripts that start scripts, commands in `do shell script` and commands code hands to a shell are read and judged the same way,
up to 4 deep and 16 texts; beyond that, and in a loop, the script counts as unread.
