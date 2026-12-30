# 42. The app updates itself from the GitHub releases

Date: 2026-12-26 · Status: accepted · Decided by: the maintainer ("one click, everything new"; the steps and the button like
those of Grok Bot)

## Context

A new version meant: hear about it, download the DMG, swap the app by hand, then update the server. Most people would stay
on an old version.

## Decision

The Mac app looks at the newest release of this repository shortly after it starts, every two hours and
every time the app is opened or comes to the front, at most once in ten minutes (six hours until 0.5.14). It loads a newer
version in the background and checks it. Then a blue button "Update" stands at the foot of the sidebar (the sign alone while the sidebar is narrow). A click opens a card with
the first points of what is new and the way to all of them; **Update** in it swaps the app, starts it again and lets it update the server.

- **`update.json`** belongs to every release: version, date, what is new in German and English, and for each processor the
  name, size and SHA-256 of the DMG. `share/release/update-json.py` writes it. Without a release or without this file there
  is no update and no error.
- **The signature decides.** The new app must satisfy a fixed code requirement: identifier `dev.orbitbot.Orbit` and the
  certificate all releases are signed with. It is checked when the app is unpacked, again by the script before the swap, and once more in Applications
  before the app is opened. It must also be the announced version and newer than the running one. `update.json` alone cannot install anything.
- **An app somebody built themselves gets no updates.** It has another certificate, and macOS would forget its permissions.
- **The swap** is done by a small shell script that waits until the app has quit, keeps the old app and puts it back when
  the new one shows no page within a minute and does not run; that app then says that the update did not work. The copy goes
  when the new app is connected. The old app is checked in the same way before it is opened again: same certificate, same
  version. A copy somebody changed is put aside (`refused` in the update folder), and a message says to install OrbitBot again.
- **What this does not cover.** A command that runs without a sandbox has the rights of the user. macOS decides whether it may change an
  app in Applications directly; the update opens no further way to do so.
- **The server** follows with the first connection. A server the app reaches over SSH is asked before the swap whether it
  can be updated from here (administrator, system, processor, free space): the app does not open an older server, so otherwise nothing is installed. The click counts for
  this version and this server only, and once; after an error the page **Update server** is there as before.
- **The page never names a version, an address or a path.** Its four commands are: how far is it, look now, look by itself
  or not, install.
- The user can switch the automatic look off under **Settings → General**.

## Why not Tauri's updater plugin

It needs a second signing key that must never be lost, and brings about a hundred packages. The certificate of the app is
needed anyway, or macOS would ask for every permission again. What the plugin does beyond that is a download and a swap.

## Consequences

- A release without `update.json` reaches nobody who already has the app.
- Whoever holds the certificate can ship an update. If it is lost, there are no updates any more: the next version must be
  installed by hand and gets new permissions from the user.
- GitHub sees the address of the Mac a few times a day ([Privacy](../../PRIVACY.md#downloads-and-updates)).
- Versions before 0.5.13 do not look. Their users install once by hand.
