# Security and licence

## Security: read this first

OrbitBot gives AI programs real access to a computer. Treat it that way.

This protects you:

- **It runs on your machines.** Chats, files and memory stay on your server or Mac. What an Orbi reads goes to the AI
  provider you chose, and connected apps go through their own services. [Privacy](../PRIVACY.md) lists who gets what.
- **Every Orbi has its own container** on a server and in the Mac's VM. Directly on the Mac, macOS locks each Orbi into its
  own folder instead.
- **You choose how much an Orbi asks.** *Ask* shows a card before anything risky: sending, publishing, deleting,
  logging in. *Auto* lets everyday work run without asking,
  also reading private data, changing your files and steering apps; it still asks before deleting for good, publishing,
  spending money or letting login details leave the computer. A second AI check looks at messages to others and at what
  steps out of the Mac's lock; it runs on Claude Code or Codex, and without either you are asked. After an Orbi read
  private data, *Auto* also has a command looked at that hands data or a file to a computer or person you did not name;
  loading pages and writing files does not count, unless an address or header carries what reads like private data,
  such as an e-mail address or a phone number; then the second check looks at it. OrbitBot tells the two apart by the text of the command, so it can be
  wrong. For sensitive work choose *Ask*. *Allow everything* does not ask, not even before it deletes
  something for good; it still asks about money, your exceptions, logins on other websites, scripts it cannot read and
  whatever would keep running on your Mac.
  Deleting or publishing that you asked for yourself needs no card; money and
  login details that leave the computer do (*Allow everything* lets login details go, except in a run that a mail or a
  webhook started). A saved login on its own site, also one from 1Password, is filled without a card in *Auto* and
  *Allow everything*; on another site every mode asks.
- **Some things always ask,** in every mode: money, what you listed under **Always ask**, what you refused in the same
  request, commands OrbitBot cannot read. Directly on the Mac, *Ask* also asks before anything runs outside the lock of macOS.
  The one exception for money will be a routine with a purchase limit you approved; no shop is enabled for that yet.
- **Orbis see each other's work.** Any Orbi can search what the others did and read their chats. A run that a mail, a
  webhook or a check script started cannot, in any mode. This is not a complete barrier: what such a run writes into its
  Orbi's memory is read again later, and in your own next message the Orbi can search again.
- **Follow-ups only look.** When your main Orbi follows up by itself (*Proactive*), it can read, ask you and note a
  reminder, and nothing else, in every mode.
- **Use the dedicated forms** for passwords and payment cards. The vault encrypts saved values.
  A saved card keeps number, expiry, holder and, if you want, the security code, encrypted like the rest.
  You can leave the code empty or remove it under Settings, Vault. Card rules of banks and card schemes
  generally forbid merchants to store it; you store it on your own server for yourself. Records and
  backups from before 0.5.12 may also contain codes.
  Keep real payment data out of this beta.

Files an Orbi replaces on your Mac are first copied to `~/Library/Application Support/OrbitBot/Sicherungen`, where they stay
for at most 30 days.

And this is what you should know:

- **Approvals lower the risk. They do not remove it.** The programs run with their own permission
  prompts switched off. OrbitBot's rules check tool calls before they run, but only where the
  program supports hooks, and a rule can miss a harmful action. OrbitBot keeps the files that switch these hooks
  off out of an Orbi's reach, clears them before every run and ends a run in which a command worked although
  OrbitBot was never asked. That one command has run by then. With Codex and Cursor the run is not ended yet; the
  chat tells you that approvals do not work there.
- **A routine's check script runs without you.** It runs where the commands of its Orbi run, with no card and no AI
  check; what OrbitBot's rules would ask about is refused. The rules read the script, not the files it calls.
- **Use a separate server.** Do not install it on a computer that holds data you care about. In
  `local` mode the Orbis run as your own user and can read the server's environment. For real
  isolation use `COMPUTER=docker` (one container per Orbi, the default of the server install) or a
  separate computer over SSH. The Mac app's private Ubuntu VM on Apple silicon mounts no Mac folders
  and keeps one container per Orbi inside the VM. See
  [Architecture](architecture.md#native-macos-app-live-screen-and-takeover).
- **Directly on this Mac is the weaker protection.** An Orbi cannot read your files, your keychain, other Orbis or the vault by
  itself, and it cannot reach other programs on the Mac. But everything runs in your user account, on the computer with your
  data, and a hole in the macOS sandbox would open it. An Orbi can see that a file exists and how big it is, not what is in
  it. While a program uses a value from the vault, another program of yours on the Mac can read that value; another Orbi cannot. There is no hard limit for memory and
  processor. If that matters to you, use a separate server or the VM.
- **The Mac app opens your Mac to them.** While it is connected, also to a separate server, every Orbi can run commands and
  read and change files on that Mac as you; the approval mode decides what asks first. Reading your
  private data or login details there (SSH keys, saved logins, `.env` files) counts as such a step, but OrbitBot recognises it by the text of the
  command, so a command that hides what it does can get past it. There is no switch per Orbi. Only
  seeing the screen and clicking need an extra permission from macOS. The switch **Orbis may use this Mac** under **Settings → General** stops all of
  it and stays off after a restart; in the browser alone Orbis cannot reach your Mac.
- **An Orbi with access to your Mac can in the worst case take over your server.** The Mac app keeps the SSH key of a server
  it set up in `~/Library/Application Support/OrbitBot/ssh`, and that key signs in as root. The app refuses to read or
  change this folder for an Orbi. But while the server is elsewhere, commands on your Mac run without a sandbox, so the app
  goes by the text of the command there, and one that hides the name gets past it. The same is true of your own keys in
  `~/.ssh`. If that is too much, switch **Orbis may use this Mac** off.
- **A subscription login is shared.** If you sign in to a program with a subscription account, every
  Orbi that uses the program works with that login, and anyone who controls such an Orbi can use it.
  Claude Code stores and renews its login itself on your server; OrbitBot never reads it
  ([ADR 37](adr/0037-claude-code-keeps-its-login.md)). Directly on this Mac that does not work: there OrbitBot saves the
  one-year token of Anthropic's own command `claude setup-token` in a file on your Mac
  ([ADR 38](adr/0038-straight-on-the-mac.md)). For Codex the server stores the login and renews
  it ([ADR 17](adr/0017-server-renews-logins.md)); for Cursor and Antigravity it stores and copies it.
  Check your provider's terms before you use a subscription login this way. A provider can limit or
  close an account.
- **An API key is the safer choice.** It can be limited and revoked at the provider and it has no
  refresh token. Choose **API key** or **Use API key** in **Settings → Programs**
  (Antigravity has no such choice in the app).
  Keys are stored in the encrypted vault.
- **Keep the port closed.** The service listens on loopback. Reach it through an SSH tunnel, or put
  HTTPS and `AUTH_PASSWORD` in front of it ([Deploy](deploy.md)).

Report vulnerabilities as described in the [Security policy](../.github/SECURITY.md).

## Provider terms

The programs are not part of OrbitBot. Your server, or OrbitBot directly on your Mac, downloads them from their makers, and their terms
apply to you. As of 22 December 2026:

- **Claude Code:** Anthropic does not allow other products to offer a Claude.ai login or to collect and
  store Claude.ai credentials, and asks for an API key instead
  ([Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance)). On a server and in
  the VM, Claude Code keeps a subscription login itself; directly on a Mac, OrbitBot saves its token in a file on
  that Mac. **Use an API key for Claude Code.**
- **Codex:** OpenAI recommends an API key for automation. It describes a ChatGPT login on your own,
  trusted machine for one stream of work at a time
  ([Codex authentication](https://developers.openai.com/codex/auth)).
- **Antigravity:** Google allows its unchanged program under another interface, but not sharing one
  login between people ([Terms](https://antigravity.google/terms)).
- **Cursor:** the [Terms of Service](https://cursor.com/terms-of-service) apply.

Weather comes from [Open-Meteo](https://open-meteo.com/en/terms), whose free service is for
non-commercial use only.

This is not legal advice.

## Trademarks

OrbitBot is not affiliated with, endorsed or sponsored by Anthropic, OpenAI, Google, Cursor, Composio or
any other company whose name or logo it shows. All names and logos are trademarks of their owners. They
are used only to say which programs, services, shops and airlines OrbitBot works with or shows.

## Licence

OrbitBot is licensed under the [Apache License 2.0](../LICENSE).

## Third-party notices

The [NOTICE](../NOTICE) file lists the third-party parts and their licences, and
[THIRD-PARTY-NOTICES](../THIRD-PARTY-NOTICES) has the licence texts:

| Part | Licence |
| --- | --- |
| superbot structure | MIT |
| Avatar Lab engine (draws the Orbis) | MIT |
| Inter typeface | SIL OFL 1.1 |
| Cua Driver | MIT; six Rust packages in it MPL 2.0 |
| noVNC | MPL 2.0; pako in it MIT |
| Gravity UI Icons | MIT |
| Simple Icons (brand marks in the chat cards) | CC0 1.0 |
| Rust packages in the programs | permissive; four in the Mac app MPL 2.0 |
| HeroUI Pro look (rebuilt, no code included) | used with permission |
