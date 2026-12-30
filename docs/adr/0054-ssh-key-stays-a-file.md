# 54. The app's SSH key stays a file for now

Date: 2026-12-30 · Status: draft (waits for the maintainer) · Builds on [ADR 35](0035-orbitbot-is-the-users.md)

## Context

The Mac app keeps the private key of the servers it set up in `~/Library/Application Support/OrbitBot/ssh/id_ed25519`,
without a passphrase. The bridge refuses that folder (`KEYS` in `bridge.rs`), but while the server is elsewhere it goes by
the text of a command, and one that hides the name gets past it. The keychain looked like the better place.

An item there belongs to one build of the app, not to the app. OrbitBot is signed with its own certificate, without a Team
ID, so macOS puts `cdhash:<this build>` into the item's partition list. Measured on macOS 27.4 with two small programs that
had the same path, identifier, certificate and hardened runtime but different code, with windows of macOS switched off:

| Keychain | The build that wrote the item | The next build |
| --- | --- | --- |
| In `Library/Keychains` of a temporary home folder, like the login keychain | reads it | error -25293, also while unlocked |
| In any other folder, like in the test of `keychain.rs` | reads it | reads it: these items have no partition list |

So a test in a temporary folder passes and proves nothing about an update.

For the login key of ADR 35 this costs one paste. The SSH key can be the only way into a server whose password login the
setup turned off.

## Decision

- **The key stays where it is, and so does the lock of the bridge.** With the keychain, every update would cut the
  connection without a word, or a readable copy would have to stay, and then nothing is won.
- **What does not help:**
  - An encrypted file with its passphrase in the keychain: the passphrase is such an item too.
  - An ssh-agent of the app: it hands the key to `ssh`, but after an update it has nothing to load.
  - A keychain file in another folder: its password would have to lie in a file, or in the login keychain.
  - An item every program may read: an Orbi's command could read it too.
  - The old app hands the key over during an update: an app dragged in from the disk image or built by hand never passes
    there, and a crash in between loses the key.

## Consequences

- The limits in [Legal](../legal.md) stay as they are. Who does not want them switches **Orbis may use this Mac** off.
- Look at this again when the app is signed with an Apple Developer ID. Items should then belong to the Team ID; measure
  it first, in `Library/Keychains` of a temporary home folder.
- Any later move also has to think of the way back: without the private file, the `ssh-keygen` call of `ensure_key` makes
  a new pair and overwrites the public key, and the server knows only the old one.
