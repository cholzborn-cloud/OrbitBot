<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/hero-dark.svg"><img src="docs/assets/readme/hero-light.svg" alt="OrbitBot. Your own team of AI assistants." width="100%"></picture>

<p align="center">Chat with several AI assistants, called Orbis. Each one has its own job and its own memory.</p>

<p align="center"><a href="https://github.com/cholzborn-cloud/OrbitBot/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/download-dark.svg"><img src="docs/assets/readme/download-light.svg" alt="Download for Mac" width="224"></picture></a></p>

<p align="center"><a href="#install">Install</a> · <a href="docs/tour.md">Tour</a> · <a href="docs/architecture.md">Architecture</a></p>

## What they can do

<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-team-dark.svg"><img src="docs/assets/readme/tile-team-light.svg" alt="They work as a team. You: Launch the site on Friday. One Orbi hands out the work, two others do it and report back." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-cards-dark.svg"><img src="docs/assets/readme/tile-cards-light.svg" alt="Answers you can use. You: Flights to Lisbon on Friday? The Orbi answers with a card of two flights and says which one fits." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-routines-dark.svg"><img src="docs/assets/readme/tile-routines-light.svg" alt="They work while you sleep. Every day at 7:00 an Orbi says good morning. When a mail comes in, it puts the date in the calendar." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-apps-dark.svg"><img src="docs/assets/readme/tile-apps-light.svg" alt="They use your apps: Gmail, Calendar, Notion, Slack or your own MCP server." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-memory-dark.svg"><img src="docs/assets/readme/tile-memory-light.svg" alt="They remember you. You: I do not eat meat. Three weeks later the Orbi picks a restaurant with good vegetable dishes." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-vault-dark.svg"><img src="docs/assets/readme/tile-vault-light.svg" alt="Passwords stay out of the chat. A form in the chat puts them into an encrypted vault." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-computer-dark.svg"><img src="docs/assets/readme/tile-computer-light.svg" alt="Each has its own computer. You watch the screen live and can take control." width="408"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/tile-mac-dark.svg"><img src="docs/assets/readme/tile-mac-light.svg" alt="They can use your Mac while the Mac app is open. You can pause it, and a log notes every access." width="408"></picture>
</p>

Routines can stay quiet until there is news. Try: "Check this page every morning and tell me only when the price
changes." More examples are in the [tour](docs/tour.md#routines-that-only-speak-up-when-it-matters).

Ask any Orbi about what another one did. With **Proactive** on, your main Orbi speaks up before an
appointment that stands on a calendar card in its chat. In the Mac app you connect Calendar, Mail or Notes under **Settings → Plugins → Mac** and can dictate on the Mac itself.

## The auto review

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/review-dark.svg"><img src="docs/assets/readme/review-light.svg" alt="You ask an Orbi to clean up your inbox and buy two cinema tickets. Deleting newsletters goes on, because you asked for it. Sending your invoices is held back, because a mail told it to. Paying always asks you." width="100%"></picture>

In *Auto*, everyday work runs without asking. You get a card for money, deleting for good, publishing, login details that
leave the computer, a saved login on another site and your *Always ask* rules. Deleting or publishing that you asked for
yourself needs no card. A second small AI looks at a few other steps,
such as messages to others. It lets most through and can miss something. It runs on Claude Code or Codex; without either,
you are asked. You choose the default, and a mode of its own for any Orbi:

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/modes-dark.svg"><img src="docs/assets/readme/modes-light.svg" alt="Three modes, shown with ten risky steps. Ask: all ten ask. Auto, the default: about one asks. Allow everything: none asks. Money always asks." width="100%"></picture>

The diagram illustrates the modes. How often Auto asks depends on the task and the reviewer.
For sensitive work, choose **Ask** under **Settings → Approvals**. Purchase limits for routines are
prepared, but no shop is enabled for them yet, so every purchase asks.
Checkout is experimental. Use test data only.

## How it is built

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/layers-dark.svg">
  <img src="docs/assets/readme/layers-light.svg" alt="Four layers. You, in the browser or the Mac app. orbitbotd with chats, routines, approvals and the vault. Your Orbis, each one locked in. Your server at the bottom." width="100%">
</picture>

Orbis think with the AI program you already use. Chats, files and memory stay on your machine; what an Orbi reads goes to
the AI provider you chose, and connected apps go through [Composio](https://composio.dev). [Privacy](PRIVACY.md) lists it all.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/code-dark.svg">
  <img src="docs/assets/readme/code-light.svg" alt="The parts of the code by size: server, interface, rules, Mac app and prompts." width="100%">
</picture>

[Server](crates/server/src) and [rules](crates/approvals) are Rust, the [interface](crates/server/assets) is plain HTML, CSS
and JavaScript, the [Mac app](apps/macos) is Tauri. The [prompts](share/prompts) are text files.

## Install

You need an account for Claude Code, Codex, Cursor or Antigravity. Directly on a Mac only Claude Code and Codex work.
Read the [security notes](docs/legal.md) before connecting a program.

**On a Mac** with Apple silicon and macOS 13 or newer (tested on macOS 27 only): open the [DMG](https://github.com/cholzborn-cloud/OrbitBot/releases)
and drag OrbitBot to Applications. The app is not notarized by Apple, so macOS blocks the first start: click **Done**, then
**Open Anyway** in **System Settings → Privacy & Security**. In the app you choose where OrbitBot runs: on your server, **directly on this Mac** (new, about 3 GB) or in a private Linux VM on this Mac (8 GB of memory, 30 GB free).

Directly on this Mac is quick to try, but less protected than the other two ways. Orbis work only while the Mac is awake, need Google Chrome for websites and have no live screen, and you pay
in your own browser. The [install guide](docs/install.md#directly-on-this-mac) lists what else is different.

**On a fresh Ubuntu 24.04 server** with 4 GB of memory and 20 GB of free disk space, as a user with `sudo`:

```sh
sudo apt-get update && sudo apt-get install -y git
git clone https://github.com/cholzborn-cloud/OrbitBot.git orbitbot && cd orbitbot
sudo ./share/deploy/install-server.sh orbitbot
sudo systemctl start orbitbotd.service
curl -fsS --retry 10 --retry-connrefused --retry-delay 1 http://127.0.0.1:7420/healthz
```

OrbitBot listens only on the server itself and asks for a key. The [install guide](docs/install.md) shows how to open it,
update it and remove it.

## Before you start

- **This is an early beta.** It works every day for its author. Few other people have tried it.
- **Approvals lower the risk, they do not remove it.** Use a separate server and keep valuable data off it. While the Mac app
  is open, Orbis can also run commands and use files on that Mac. This is on from the start; the switch **Orbis may use this Mac** under **Settings → General** stops it.
- **All Orbis share your login.** A provider can limit or close a subscription account. An API key is the safer choice.
- **OrbitBot is free, the AI is not.** Every answer uses your plan or your API credit.
- **Much of the code was written with AI.** The decisions are in [docs/adr](docs/adr), the checks in
  [Contributing](.github/CONTRIBUTING.md).

[Security](docs/legal.md) · [Privacy](PRIVACY.md) · [Status and roadmap](docs/roadmap.md) · [Changelog](docs/CHANGELOG.md) · [Decisions](docs/adr) ·
[Contributing](.github/CONTRIBUTING.md) · [Support](.github/SUPPORT.md)

[Apache 2.0](LICENSE). Built with ideas from [superbot](https://github.com/davidondrej/superbot) and with
[Cua Driver](https://github.com/trycua/cua), all parts are in [NOTICE](NOTICE). Not affiliated with Anthropic, OpenAI,
Google or Cursor. The pictures use fictional data and local test programs.
