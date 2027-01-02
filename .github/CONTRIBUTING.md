# Contributing to OrbitBot

Use Rust 1.90 or newer with rustfmt and Clippy. This file is the
single list of required checks. [AGENTS.md](../AGENTS.md), the pull request template,
`package.json` and [CI](workflows/ci.yml) use the same list.

The GitHub workflows are switched off for now, so nothing checks a pull request by itself. Run the checks
below on your computer and write in the pull request which ones you ran.

## Repository layout

| Path | Purpose |
| --- | --- |
| `crates/server` | `orbitbotd` (HTTP, SQLite, runner, routines) and `botctl` (the Orbis' CLI) |
| `crates/approvals` | Approval rules: which actions need the user's OK |
| `apps/macos` | Native macOS shell, SSH connection, server setup, private Lima VM and Mac control bridge |
| `share/prompts` | System prompt: `CORE.md` always, `modules/*.md` on demand |
| `share/deploy` | Server and computer install scripts, systemd unit, Caddy example |
| `docs` | Architecture, API, deploy guide, decisions |
| `tests/web` | Browser checks: unit tests, end-to-end specs against a real `orbitbotd`, checks against a live test server |
| `design` | App icon sources and the script for the README pictures |

Before a pull request run `npm run check`; on a Mac also `npm run check:mac`.

## Required checks

Run what matches the files you touched, from the repository root. Install ShellCheck and
use Node.js 24 (22.12 or newer 22 works, too). Run `npm ci` and `npx playwright install chromium webkit`
before the web checks. `npm run check` covers the automated checks except the macOS app.
Capture screenshots separately.

| Change | Commands | CI job |
| --- | --- | --- |
| Always | `git diff --check` | – |
| Rust in `crates/` | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo build --release --locked` (`npm run check:rust` runs the first three) | `check` (Ubuntu), `check-macos`, `msrv` |
| JS, CSS or HTML in `crates/server/assets`, `apps/macos/ui`, `tests/web` | `npm run check:web` runs `npm run lint`, `npm run test:fixtures`, `npm run test:unit` and `npm run test:e2e`. Capture each changed screen. | `web` |
| Rust in `apps/macos` | `npm run check:mac` runs `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked`, each with `--manifest-path apps/macos/Cargo.toml`. Run `cargo tauri build` from `apps/macos` on the Mac. | `macos-app` (Tauri build is manual) |
| Shell scripts | `npm run check:shell` runs ShellCheck in Bash mode and `bash -n` on `*.sh` in `share/deploy`, `share/dev`, `share/release`, `apps/macos` and `.github/scripts`. It runs ShellCheck in `sh` mode on `tests/web/fixtures/bin/*` and on `share/deploy/sandbox/orbitbot-browser` and `orbitbot-desktop`. The two sandbox scripts also get `sh -n`. | `shell` |
| Pay container (`crates/server/src/shop/pay_*.rs`, the sandbox image) | `npm run check:docker` runs the five ignored tests in `crates/server/tests/pay_container.rs` against a real docker. It needs docker and the image `orbitbot-sandbox:step7test` (`STEP7_IMAGE` overrides it), so it is not part of `npm run check`. Last run: 5/5 passed on the test VPS on 2026-12-15. | – (manual) |
| Markdown | `npm run check:docs` checks relative links and `#heading` anchors in tracked Markdown outside `.agents/` and `.claude/` ([script](scripts/check-md-links.sh)). | `shell` |
| API routes or JSON shapes | the Rust checks, [docs/api.md](../docs/api.md) updated, `npm run test:e2e` | `check`, `web` |
| Before a release | `npm run check` (git diff, Rust, web, shell, Markdown links, release build) and, on the Mac, `npm run check:mac` and `cargo tauri build` | all |

Animations also need one pass with reduced motion on (see AGENTS.md).

`npm run test:e2e` starts a release `orbitbotd`; inside a git worktree (`.claude/worktrees/`) it starts a debug
build instead, so no second release target folder fills the disk. `E2E_SERVER_COMMAND` overrides both, and a
separate `E2E_PORT` per checkout keeps parallel runs apart.

## Building the macOS app

The macOS app is a separate workspace so server builds need no native window libraries.
Its speech models need [CMake](https://cmake.org), a CMake that stands on its own: `brew install cmake`, or the program
`cmake/data/bin/cmake` out of the `cmake` package on PyPI, which needs no Python. The build takes the first `cmake` of
`PATH`; the variable `CMAKE` with a full path overrides it.
For a DMG, start from a clean checkout on the Mac. Build the Linux server packages from the same commit
with `share/release/build-server-bundle.sh` on Linux, then run
`apps/macos/build-dmg.sh --server-bundle-arm64 <path> [--server-bundle-x86_64 <path>]`.
The script fetches Cua Driver, builds the server that runs directly on the Mac, builds and signs the app, and verifies the DMG.
An ARM-only package supports provisioning ARM64 servers. Relative paths start in the calling directory.
The DMG filename uses the Mac processor architecture.

Without arguments the script downloads the packages with `gh`. This works where GitHub Actions are switched on,
for example in your fork, after the tagged Release or a manual Server bundles workflow succeeds for HEAD.

For a plain `cargo tauri build`, `apps/macos/resources` needs `cua-driver`
(`apps/macos/fetch-cua-driver.sh`) and both server packages
(`share/release/build-server-bundle.sh` on Linux x86-64 and on Linux arm64, or the workflow's artifacts).
Such an app has no server for **Directly on this Mac**. To add it, run `apps/macos/build-server.sh` and list
`resources/server` with the other resources through `--config`, as `build-dmg.sh` does.

`apps/macos/sign-local.sh <path to OrbitBot.app>` signs with a local self-signed certificate, so macOS
keeps the privacy permissions across rebuilds. Use the same certificate for every release. Do not sign
with an Apple Development certificate: a revoked one makes macOS treat the app as malware.
macOS stores each permission for `dev.orbitbot.Orbit` plus that certificate, so the script creates it
once (in `~/Library/Application Support/OrbitBot Signing`) and reuses it; keep that folder. A new
certificate, a DMG signed with another one, or an ad-hoc build (`ORBITBOT_SKIP_SIGNING=1`) makes macOS
ask for every permission again. To sign with a certificate of your own instead, create it once in
Keychain Access (Certificate Assistant → Create a Certificate, type Code Signing) and set
`ORBITBOT_SIGNING_IDENTITY` to its name; `ORBITBOT_SIGNING_KEYCHAIN` is only needed outside the login keychain.

## Rules

- Keep runtime logic in Rust. See [ADR 3](../docs/adr/0003-rust-first.md).
- Add a harness: an adapter file in `crates/server/src/adapters/` plus its registration, and the
  other places that know harness names (checklist in
  [docs/architecture.md](../docs/architecture.md#adding-a-harness)).
- Keep `crates/approvals` free of HTTP and async code.
- Ask the maintainer before adding dependencies.
- Follow [Conventional Commits](https://www.conventionalcommits.org) and the
  [Code of Conduct](CODE_OF_CONDUCT.md).

## Naming

All names are English. This covers identifiers (Rust and JavaScript), file names, CSS class
names, element ids, `data-` attributes, keyframe names, doc comments, log and error texts.

- German is only for text the person sees (UI texts, the Orbi-facing prompts in `share/prompts/`
  and the German texts in `prompt.rs`) and where a name is a stored or wire contract (below).
- CSS class names keep their short prefixes (`st-`, `pl-`, `ob-`, `oo-`, `rt-`, `sb-`, `lg-`);
  the words after them are English (`st-row`, `ob-card`).
- Contracts that keep their German spelling because stored data or other programs depend on it:
  - the risk reasons on the wire (`geld`, `veroeffentlichen`, `nachricht`, `loeschen`,
    `geheimnis`, `dauerhaft`) and the avatar values (`avatarColor`, `avatarFont`: `blau`,
    `gruen`, `rosa`, `violett`, `sand`; `schlicht`, `serifen`, `mono`); in Rust they are the
    English variants `Money`, `Publish`, `Message`, `Delete`, `Credentials`, `Permanent`, mapped
    in `RiskReason::as_str`;
  - the Figma variable names in `core/tokens.css` (`--flaeche-*`, `--zustand-*`, `--orbi-blau-*`,
    …, [ADR 8](../docs/adr/0008-figma-app-one-to-one.md)) and the Orbi colour names that build
    them;
  - the Orbi animation states of the bundled engine `orbicore.js` (`lebendig`, `blick`,
    `schlaeft`), `localStorage` and `sessionStorage` keys (`orbit.leisten.v1`,
    `orbit.erststart.*`, `orbit.modelle.v1`, `orbit.stufe.*`, `chat-geschlossen`, `orbi-look`),
    API paths, JSON fields, SSE events, cookie names, environment variables and the `botctl` and
    `orbitbotd` commands;
  - the file names in `share/prompts/` and the placeholders in them (`{{USER_AKK}}`).
- Rename stored keys, wire values or tokens only with the maintainer's approval. The bundle id
  `dev.orbitbot.Orbit` must not change, because macOS ties privacy permissions to it.
- The product is called OrbitBot in text the person sees.
- Write "the user" for the person in code and comments, not a first name.
