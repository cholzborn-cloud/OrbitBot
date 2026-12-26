# Releases

The maintainer decides when a version is released.

1. Run the checks for a release in [CONTRIBUTING.md](../.github/CONTRIBUTING.md#required-checks).
2. Set the version in `Cargo.toml`, `apps/macos/Cargo.toml` and `apps/macos/tauri.conf.json`, and its section in the
   [changelog](CHANGELOG.md). Set the same version and what is new in `crates/server/assets/core/whats-new.js`; the app shows
   it. The date in both is the day the release goes public, a test compares them. Then run `python3 share/release/third-party-notices.py` and commit
   [THIRD-PARTY-NOTICES](../THIRD-PARTY-NOTICES) with it: it has the licence texts of all packages, and the DMG build stops
   when it is out of date.
3. Take the pictures again when the look changed: `node design/readme/shoot.mjs`. They use only made-up data. The drawings of
   the README come from `uv run design/readme/graphics.py`; it also counts the lines of code again.
4. Build the DMG ([Contributing](../.github/CONTRIBUTING.md#building-the-macos-app)), or push a `v*` tag: the
   [release workflow](../.github/workflows/release.yml) builds the server packages and a draft release. That needs GitHub
   Actions, which are switched off in this repository for now.
   For a release by hand, write the file the app finds updates with: `python3 share/release/update-json.py
   OrbitBot-<version>-arm64.dmg > update.json`. Do this last, with the finished DMG.
5. Check the draft, then publish it. It must hold the DMG, both server packages, `SHA256SUMS` and `update.json`. **Without
   `update.json` no installed app hears of the version** ([ADR 42](adr/0042-the-app-updates-itself.md)). Do not mark it as a
   pre-release: the app only sees the latest release.

Sign every release with the same certificate (`sign-local.sh` keeps it outside the repository) and keep a safe copy of it: an app
signed with another one is refused as an update.

Keep credentials, local data and build output out of Git. `gitleaks git .` checks the whole history.
