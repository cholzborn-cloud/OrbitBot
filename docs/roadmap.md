# Roadmap

What is built is in the [changelog](CHANGELOG.md), why it is built that way in the [decisions](adr). This page lists what
is still open. There are no dates.

## Where it stands

- **In daily use:** chats, groups, handoffs, memory, routines, the Mac app and result cards.
- **New:** OrbitBot [directly on the Mac](install.md#directly-on-this-mac), without a server or a VM.
- **Experimental:** shopping and paying, booking requests, mail triggers, showing an Orbi a task once so it can repeat it,
  and control of your Mac. Watch these closely.
- **Not tested:** ARM servers beyond the Mac's own VM, Intel Macs, and many users on one installation. OrbitBot is built
  for one person.
- **Languages:** English and German.

## Checks still open

These parts work against test fixtures. A check with real accounts is missing or not complete:

- [ ] Directly on the Mac: a fresh Mac without developer tools or Chrome, sleep, a second user, an update of the app, and every
  macOS version before 27.
- [ ] An update of the app from the public releases page, on another Mac
  ([ADR 42](adr/0042-the-app-updates-itself.md)).
- [ ] Signing in to Claude with an account, its renewal and the sign-out with a real account
  ([ADR 37](adr/0037-claude-code-keeps-its-login.md)).
- [ ] Codex, Cursor and Antigravity through every feature. Claude Code is the best tested program.
- [ ] Mail triggers with a real mailbox over a longer time ([ADR 29](adr/0029-step-7-scope.md)).
- [ ] A purchase in a real shop, with the shop's own checkout in the Orbi's browser ([ADR 31](adr/0031-pay-card-in-chat.md)).
- [ ] A routine that pays within its approved limit, end to end ([ADR 30](adr/0030-routines-buy-within-limits.md)).
- [ ] Routines that look first or hand on, follow-ups and the nightly memory tidying over several days with real
  accounts ([ADR 39](adr/0039-routines-that-look-first.md), [40](adr/0040-nudges-instead-of-check-ins.md),
  [41](adr/0041-memory-upkeep.md)).
- [ ] Parcel tracking with a real DHL key, 1Password on the server, flight status.
- [ ] Attachments on a computer reached over SSH.
- [ ] Dictation on the Mac with real speech and the permission window of macOS.
- [ ] Connecting Mac apps with the real questions of macOS, in the signed app.
- [ ] Usage limits and **Continue** with real accounts.
- [ ] The full plugin catalogue with a real Composio account.
- [ ] Filling saved logins and cards on real websites.
- [ ] A server with an ARM processor, apart from the private VM on the Mac.
- [ ] Long work that runs into a provider's usage limit, and work that waits for the Mac.

## Planned

- [ ] A trash for deleted routines.
- [ ] A notarized Mac app.
- [ ] Directly on the Mac: Cursor and Antigravity.

## Measured and not built

- A second model check of every final answer (is all of it really done?). Measured first: in 3 of 90 long requests something
  was left out without saying so (3 %), too little to pay for a check on every answer.

## Ideas, not decided

- Slack and other channels.
- More interface languages.
- The app on Linux and Windows ([ADR 4](adr/0004-platform-models-languages.md)).

An idea or a bug? Open an issue.
