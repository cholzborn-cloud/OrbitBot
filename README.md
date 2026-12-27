<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/hero-dark.svg"><img src="docs/assets/readme/hero-light.svg" alt="OrbitBot. Your own team of AI assistants." width="100%"></picture>

<p align="center">Chat with several AI assistants, called Orbis. Each one has its own job and its own memory.<br>
OrbitBot runs on your Mac or your own server and uses the AI account you already have.</p>

<p align="center"><a href="https://github.com/cholzborn-cloud/OrbitBot/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/download-dark.svg"><img src="docs/assets/readme/download-light.svg" alt="Download for Mac" width="224"></picture></a></p>

## What they can do

- **Work as a team.** They ask each other, hand work on and bring you the result.
- **Work without you.** Routines run on a schedule or when a mail comes in.
- **Use your apps.** Gmail, calendars and many more, through [Composio](https://composio.dev) or your own MCP servers.
- **Answer with cards.** Flights, places, products or your day, ready to click.
- **Ask when it matters.** Money always needs your yes. You choose how much else does.

[Take the tour](docs/tour.md)

## Install

You need an account for Claude Code, Codex, Cursor or Antigravity.

**Mac** (Apple silicon, macOS 13 or newer, tested on macOS 27 only)

1. Open the [DMG](https://github.com/cholzborn-cloud/OrbitBot/releases) and drag OrbitBot to Applications.
2. Apple has not notarized the app, so macOS blocks the first start. Click **Done**, not **Move to Trash**. Then open
   **System Settings → Privacy & Security**, scroll down to **Security**, click **Open Anyway** next to OrbitBot and
   confirm with your Mac password. The button is there for about an hour.
3. Choose where it runs: [directly on this Mac](docs/install.md#directly-on-this-mac) (Claude Code or Codex only), in a
   private Linux VM (8 GB of memory, 30 GB free) or on your server. On a Mac, Orbis work only while it is awake.

**Server** (fresh Ubuntu 24.04, 4 GB of memory, 20 GB free)

The Mac app can do this for you: choose **New server**. It needs an empty server that lets you sign in as `root`. By hand,
the commands build OrbitBot from source, which takes a good 20 minutes.

```sh
sudo apt-get update && sudo apt-get install -y git
git clone https://github.com/cholzborn-cloud/OrbitBot.git orbitbot && cd orbitbot
sudo ./share/deploy/install-server.sh orbitbot
sudo systemctl start orbitbotd.service
```

Next: [open, update or remove it](docs/install.md). Before you delete the Mac app, read
[Uninstall](docs/install.md#uninstall): the Trash alone leaves several GB behind.

## Before you start

- **Early beta.** Approvals lower the risk, they do not remove it. Keep valuable data away from it. Directly on your Mac is
  less protected than the VM or a separate server.
- **Mac access is on from the start** while the Mac app is open. Switch it off with **Orbis may use this Mac** under
  **Settings → General**.
- **The AI costs extra.** OrbitBot is free, but all Orbis use your AI account and its limits. A provider can limit or close it.
- **Paying is experimental.** Use test data only.
- **Your data:** chats and memory stay on your machine. What an Orbi reads goes to your AI provider.

[Security](docs/legal.md) · [Privacy](PRIVACY.md) · [How it is built](docs/architecture.md) · [Roadmap](docs/roadmap.md) ·
[Changelog](docs/CHANGELOG.md) · [Contributing](.github/CONTRIBUTING.md) · [Support](.github/SUPPORT.md)

[Apache 2.0](LICENSE). Parts and thanks are in [NOTICE](NOTICE). Not affiliated with Anthropic, OpenAI, Google or Cursor.
