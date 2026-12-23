# Privacy

You run OrbitBot yourself. There is no OrbitBot account and no OrbitBot cloud, and the project receives nothing from your
installation: no usage data, no crash reports, no chats.

This page says what stays with you, what leaves your machine, and who gets it.

## What stays on your server

Everything OrbitBot stores is in one folder, `/opt/orbitbot/data` on a server set up by the installer. With **On this Mac** the
same folder is inside the private VM on your Mac, or in `.orbitbot-mac/data` in your home folder when OrbitBot runs
directly on the Mac.

- **Chats and work:** messages, groups, routines, approvals, orders and the mails a routine has seen (deleted after 30 days).
- **Your Orbis:** their memory, files and browser profiles, and your own notes about yourself.
- **Files** you attach or they send.
- **Sign-ins** of your AI programs.
- **The vault:** passwords, API keys, cards and addresses, encrypted. The key lies next to it on the same server. So the vault
  protects a copied database, not a server that someone else controls.

Chats and files are not encrypted by OrbitBot. Whoever is administrator of the server can read them. Directly on
the Mac, that is you, every administrator of the Mac and every program that runs in your account. The Orbis cannot open
each other's files.

**Clear chat** removes the messages of one chat; the Orbi's memory and files stay. Deleting an Orbi removes its own chat,
memory and files. The [uninstaller](docs/install.md#uninstall) removes the whole folder. Backups you made stay.

## What stays on your Mac

The Mac app keeps its settings, its SSH key and copies of files you opened (for 7 days). It reads the login key of your server
each time; only a key you typed in yourself is kept, in the macOS keychain.

While the app is connected, your Orbis can run commands and use files on that Mac. What they read there goes the same way as
everything else they read, see below. **OrbitBot → Pause Mac access** stops it. A log on the Mac notes when and what kind of
access, never the command or the content.

## What goes to others

| Who | What | When |
| --- | --- | --- |
| **Your AI provider:** Anthropic, OpenAI, Google or Cursor, by the program you chose | Your messages and everything the Orbi reads for them: files, web pages, mails, screenshots, its memory | Every time an Orbi works |
| **Anthropic or OpenAI,** for the *Auto* check | The risky step with its details, your last message and the task; vault values are masked | Before a risky step in *Auto*, also when the Orbi itself runs on Cursor or Antigravity |
| **Anthropic or OpenAI,** for the memory summary | What all your Orbis remember about you | Only when you ask for the summary |
| **[Composio](https://composio.dev)** | What an Orbi asks a connected app and what the app answers, under a random id. Composio holds the sign-ins of these apps | Only if you connect apps with your Composio key; mail triggers ask regularly |
| **Your own MCP servers, 1Password, DHL** | What the task needs, for example a parcel number | Only if you set them up |
| **Websites and shops** | What any visitor sends, and what an Orbi fills in there: a login, an address, a card | When an Orbi uses its browser, and for the pictures, logos and prices on cards |
| **Map, place and weather services:** OpenFreeMap, Photon (komoot), Nominatim (OpenStreetMap), Wikimedia Commons, Bright Sky, Open-Meteo | The place or the part of the map, no name and no account | When a card shows a map, a place or the weather |

Your server asks these services, so they see its address. With **On this Mac** that is your own address. One exception: logos of
apps that OrbitBot does not have itself are loaded by your browser or the Mac app, from the address Composio names.

The AI programs are made by their providers and may send usage data of their own. OrbitBot does not change their settings for
that. What a provider keeps, and whether it trains on it, depends on your plan and its terms. The same goes for Composio.

## Speech

If you install voice input, your server turns speech into text itself, in a container without network. The recording is
deleted afterwards.

## Downloads and updates

OrbitBot does not look for new versions and does not call home. The Mac app only compares the server with the package it
brings along. Downloads come from the usual places, which see the address of your server or Mac:

- once a day the current versions of the AI programs, from npm, Cursor and Google,
- during setup Ubuntu packages, Docker images and a browser for the Orbis; in the VM on your Mac also Lima from GitHub and an
  Ubuntu image, directly on the Mac only Claude Code and Codex from their makers; with voice input the speech model from Hugging Face.

## Logs

The server writes a technical log on your server or Mac only (on a server: `journalctl -u orbitbotd`). Read it before you paste it into an issue:
issues are public.

## Questions

See [Support](.github/SUPPORT.md). For a security problem use the [security policy](.github/SECURITY.md).
