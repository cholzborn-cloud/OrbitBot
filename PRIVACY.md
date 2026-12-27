# Privacy

You run OrbitBot yourself. There is no OrbitBot account and no OrbitBot cloud, and the project receives nothing from your
installation: no usage data, no crash reports, no chats.

This page says what stays with you, what leaves your machine, and who gets it.

## What stays on your server

Everything OrbitBot stores is in one folder, `/opt/orbitbot/data` on a server set up by the installer. With **On this Mac** the
same folder is inside the private VM on your Mac. When OrbitBot runs directly on the Mac, everything is in `.orbitbot-mac`
in your home folder: the data in `data`, copies of the database in `backup` and the log in `server.log`. On a server and in the
VM these copies are in `/opt/orbitbot/backup`.

- **Chats and work:** messages, groups, routines, approvals and orders.
- **Mails that can start a routine:** the list of mails a routine has seen (sender, subject and a short excerpt) is deleted
  after 30 days; the newest one stays until a newer one comes. A mail that started a routine stays with its text in that
  chat or group until you clear the chat or delete the Orbi or the group.
- **Removed memory entries:** what the nightly tidying took out, with its heading and date, listed under
  **Settings → Knowledge → Removed** and deleted after 30 days. **Delete** removes one at once. Deleting an Orbi removes
  its entries; those from your shared notes stay their 30 days. A fingerprint of what you brought back is kept, so it is
  not removed again. The whole memory file is copied only while it is rewritten; if a restart leaves the file in an
  unexpected state, that copy stays for 30 days.
- **Routines that look first:** the script, what it remembers between looks and the result of its last look, until you
  change the script or delete the routine.
- **Follow-ups:** the note the main Orbi is woken with is deleted at a later follow-up, once it is a day old. The list of
  what was already followed up on, which can hold titles of appointments, is kept for about 90 days. The appointments and
  reminders the server last read (today and the next days) are kept until the next read replaces them. What the Orbi writes
  to you is a normal chat message.
- **Your Orbis:** their memory, files and browser profiles, and your own notes about yourself.
- **Files** you attach or they send.
- **What you show an Orbi on the live screen** ("Teach"): page addresses and screenshots, until you decide about the skill, at
  most 7 days.
- **Session files** in which the AI programs keep a conversation to go on with it, and a **work log** of what an Orbi did.
- **Sign-ins** of your AI programs.
- **The vault:** passwords, API keys, cards (with their security code if you enter it) and addresses, encrypted. The key lies next to it on the same server. So the vault
  protects a copied database, not a server that someone else controls.

Chats and files are not encrypted by OrbitBot. Whoever is administrator of the server can read them. Directly on
the Mac, that is you, every administrator of the Mac and every program that runs in your account. An Orbi cannot open the
folders of the others. Through OrbitBot it can search what they did: orders, result cards, chats, work logs and names of
files, and it can get a copy of a file sent in a chat. The vault and the memory files stay out, and vault values are
masked. What an Orbi finds goes to **its** AI provider, which can be another one than the provider of the Orbi that did it.
Runs that a mail, a webhook or a check script started cannot search.

**Clear chat** removes from one chat: its messages, the session files in which the AI programs keep this conversation, its
work log and its decided approvals. What stays: the Orbi's memory and files, open approvals and all orders and purchase
permissions with their cards while they are open, what routines with a model of their own and work for other Orbis keep in
sessions of their own, work log entries and approvals from before version 0.5.12 or without a chat, and session files the
chat had stopped using before version 0.5.12. Clearing a group
leaves the approval cards its members showed in their own chats. A program may still name the conversation in an index of
its own. If your Orbis work on a computer over SSH, the session files there stay: the programs share them with your own.
Deleting a group removes the same as clearing it.

Deleting an Orbi removes its own chat, memory, files, session files, work log and approvals, and what you showed it on the
live screen. Files you sent to a group lie in the folder of one member: when that Orbi is deleted, the next member
takes them over, and deleting only the group does not remove them. A copy that an Orbi made of another Orbi's file is its
own and stays when the other one is deleted. What stays in the database: the titles, steps and closing
report of its bigger tasks, and what it and another Orbi handed over to each other. The same goes for the tasks of a deleted
group. The [uninstaller](docs/install.md#uninstall) removes the whole folder. Backups you made stay.

Directly on the Mac, OrbitBot copies its database before a new version starts for the first time and keeps the newest three
copies in `.orbitbot-mac/backup`. What you delete stays in them until newer copies replace them; you can delete these files
yourself. **Remove OrbitBot** deletes them too.

On a server and in the VM, every update does the same: the newest three copies are in `/opt/orbitbot/backup`, which only the
administrator can read. After an update that failed, the database of the new version also stays as `failed-update.sqlite` in the
data folder until an update works. The uninstaller deletes all of them.

## What stays on your Mac

The Mac app keeps its settings, its SSH key and copies of files you opened (for 7 days; a copy you changed stays until you
delete it or remove OrbitBot). The app and your browser keep drafts and messages that could not be sent, until you send or
clear them. It reads the login key of your server
each time; only a key you typed in yourself is kept, in the macOS keychain.

While the app is connected, your Orbis can run commands and use files on that Mac. What they read there goes the same way as
everything else they read, see below. **Settings → General → Orbis may use this Mac** stops it. A log on the Mac notes when and what kind of
access, never the command or the content.

Before a command of an Orbi replaces a file on that Mac, the old one is copied to
`~/Library/Application Support/OrbitBot/Sicherungen` (readable by you only; at most 5 versions of a file, 30 days and 2 GB,
the oldest go first; you can delete the folder).

For **Settings → Plugins → Mac** the app remembers the last answer of macOS for each app. macOS asks before OrbitBot reaches into such an app.

If you choose dictation on the Mac, a speech model you downloaded or Apple's speech recognition runs on the device only: the
recording is not sent anywhere and is deleted as soon as it is text. The models lie in
`~/Library/Application Support/OrbitBot/speech-models`; you delete them under **Settings → Dictation**.

## What goes to others

| Who | What | When |
| --- | --- | --- |
| **Your AI provider:** Anthropic, OpenAI, Google or Cursor, by the program you chose | Your messages and everything the Orbi reads for them: files, web pages, mails, screenshots, its memory | Every time an Orbi works |
| **The provider of another Orbi or of a routine's own model,** which can be a different one | The job and the result handed on, with its files | When one Orbi asks another, in a group, or when a routine hands its result on or has a model of its own |
| **The provider of your main Orbi,** for follow-ups (*Proactive*) | What is open: from its own chat questions, drafts, approvals, unfinished work, orders, sender and subject of mails its mail routine left out and today's appointments and tomorrow's entries of a calendar card; from other chats only that something waits, with names of Orbis, groups and routines. What it reads in connected calendar, mail, task and message apps, through Composio or your MCP server. With Google Calendar and Gmail connected through Composio, the server itself first reads the main calendar (today and two days) and mails of the inbox and sent folder, without a model; the same for Apple Calendar and Reminders of a connected Mac, if you already allowed OrbitBot to read them. Only what gives an occasion goes to the provider | Only with an occasion, between 8:00 and 21:00, at most ten times a day and four more for appointments, the apps at most twice a day. On by default; switch it off with **Proactive** under **Settings → General** |
| **Anthropic or OpenAI,** for the *Auto* check | The step with its details, your last message and the task; vault values are masked | In *Auto*, before a message to others, a way out of the Mac's lock, a change to accounts or security, a read from 1Password or work another Orbi asked for, also when the Orbi itself runs on Cursor or Antigravity |
| **Anthropic or OpenAI,** for simple tasks in a Mac app | The goal, the app, the window title, what was done so far and the texts in that window; vault values are masked | When an Orbi hands such a task to a smaller model, also when the Orbi itself runs on Cursor or Antigravity |
| **Anthropic or OpenAI,** for tidying the memory | Lines of a work log that look finished, each with the later entry that finishes it and their headings; vault values are masked. Lines that simply stand twice are found without any AI | At night, or at the next quiet moment if the server was off then; also for Orbis that run on Cursor or Antigravity. On by default; switch it off with **Proactive** under **Settings → General** |
| **Anthropic or OpenAI,** for the memory summary | What all your Orbis remember about you | Only when you ask for the summary |
| **[Composio](https://composio.dev)** | What an Orbi asks a connected app and what the app answers, under a random id. Composio holds the sign-ins of these apps | Only if you connect apps with your Composio key; mail triggers ask regularly, and with **Proactive** on the server asks for calendar and mail up to twice a day |
| **Your own MCP servers, 1Password, DHL** | What the task needs, for example a parcel number | Only if you set them up |
| **Websites and shops** | What any visitor sends, and what an Orbi fills in there: a login, an address, a card | When an Orbi uses its browser or a routine looks first, and for the pictures, logos and prices on cards. A routine's check script asks its sites at each scheduled run, without any AI; what it prints, or why it failed, then goes to the AI provider |
| **Map, place and weather services:** OpenFreeMap, Photon (komoot), Nominatim (OpenStreetMap), Wikimedia Commons, Bright Sky, Open-Meteo | The place or the part of the map, no name and no account | When a card shows a map, a place or the weather |

Your server asks these services, so they see its address. With **On this Mac** that is your own address. One exception: logos of
apps that OrbitBot does not have itself are loaded by your browser or the Mac app, from the address Composio names.

The AI programs are made by their providers and may send usage data of their own. OrbitBot does not change their settings for
that. What a provider keeps, and whether it trains on it, depends on your plan and its terms. The same goes for Composio.

## Speech

The setup of a server installs voice input as well: the server turns speech into text itself, in a container without network. The
recording is deleted afterwards. The Mac app can dictate on the Mac instead, see [above](#what-stays-on-your-mac); you
choose under **Settings → Dictation**.

## Downloads and updates

OrbitBot does not call home. Downloads come from the usual places, which see the address of your server or Mac:

- the Mac app asks GitHub for a newer version shortly after it starts, every two hours and when you open
  it (at most once in ten minutes), and loads it from there. It sends
  nothing about you or your installation. Switch it off under **Settings → General → Load updates automatically**; an app you built
  yourself never asks,
- once a day the current versions of the AI programs: on a server and in the VM from npm, Cursor and Google, directly on
  the Mac from Anthropic (Claude Code) and GitHub (Codex). On a server and in the VM this builds a new image for the
  Orbis, so Docker Hub is asked for its base image, and if that changed, the Debian packages and the browser are loaded
  again. The image used before is kept to go back to, unless space runs short; it holds programs, none of your data,
- during setup Ubuntu and Debian packages, Docker images and a browser for the Orbis; in the VM on your Mac also Lima from GitHub and an
  Ubuntu image, directly on the Mac only Claude Code and Codex from their makers and, if Google Chrome is installed, the browser
  driver from npm; with voice input Python packages from PyPI and the speech model from Hugging Face. A server
  installed by hand is built from source and also loads Rust and the packages it needs from crates.io.
- on the Mac a speech model from Hugging Face, only when you click **Download** under **Settings → Dictation**.

## Logs

The server writes a technical log on your server or Mac only: on a server `journalctl -u orbitbotd`, directly on the Mac
`.orbitbot-mac/server.log` in your home folder (an older part in `server.log.1`). Read it before you paste it into an issue: issues are public.

## Questions

See [Support](.github/SUPPORT.md). For a security problem use the [security policy](.github/SECURITY.md).
