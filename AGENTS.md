# Instructions for AI coding agents

## Fresh start rule

OrbitBot is its own project. Use only the requirements and references the
maintainer explicitly authorizes. [ADR 2](docs/adr/0002-fresh-start.md) lists the
adopted items; [ADR 5](docs/adr/0005-milestone-1-sources.md) records milestone 1; [ADR 7](docs/adr/0007-adopt-old-orbit-app-ui.md) adopts the old Orbit app UI; [ADR 8](docs/adr/0008-figma-app-one-to-one.md) adopts the Figma design; [ADR 9](docs/adr/0009-orbi-controls-the-mac.md) adopts Cua Driver; [ADR 15](docs/adr/0015-clarity-before-figma.md) puts clear use before Figma 1:1. [ADR 22](docs/adr/0022-auftraege.md) records the Aufträge (plans, finish reminder, Mac wait). [ADR 23](docs/adr/0023-chat-as-messages.md) makes progress and handoffs chat messages, not cards. [ADR 24](docs/adr/0024-orbis-use-the-app.md) lets Orbis use the app like the user (`botctl app`); every new user route needs a class in `app_bridge.rs`. [ADR 29](docs/adr/0029-step-7-scope.md) is the step 7 scope (mail triggers, shopping, travel, teach) and [ADR 30](docs/adr/0030-routines-buy-within-limits.md) lets routines buy within an approved limit. [ADR 31](docs/adr/0031-pay-card-in-chat.md) makes the pay card in the chat the one money approval of a purchase: the user types the card there and the server fills the checkout (pay recipe, else the Orbi's own browser with guard rails, else the live screen). [ADR 32](docs/adr/0032-own-map.md): the server draws the map of the chat cards itself. [ADR 34](docs/adr/0034-batch-approvals.md) asks several approvals on one card (`botctl approve --all`). [ADR 36](docs/adr/0036-fast-computer-use.md) runs several Mac steps in one call and lets a small model do simple goals (`botctl mac steps`, `mac operate`).

## Current scope

The web UI and the native macOS app share the server API. Mac setup supports a new
server, an existing installation and a private Ubuntu VM on Apple silicon. Follow the
[roadmap](docs/roadmap.md) for outstanding acceptance checks. Distinguish checks with
fixtures from runs with real accounts and record version changes in the
[changelog](docs/CHANGELOG.md).

## Working rules

- Read [README.md](README.md), [CONTRIBUTING.md](.github/CONTRIBUTING.md) and
 [docs/architecture.md](docs/architecture.md) first.
- Rust first. HTML, CSS and thin browser JavaScript are the exception in [ADR 3](docs/adr/0003-rust-first.md).
- Stay harness agnostic: harness-specific code lives only in its adapter.
- Prompt wording in `share/prompts/` comes from Orbit 1:1; say in the commit where a changed wording comes from.
- Keep changes small and ask the maintainer before adding dependencies. The
  maintainer has approved test-only dependencies for
  backend step 1.
- If the maintainer suggests a feature, change, or idea that already exists
  (in code, docs, roadmap, or ADRs), say so right away, point to where it
  lives, and do not rebuild it. Only then ask whether to extend or change it.
- Verify with the commands in [CONTRIBUTING.md](.github/CONTRIBUTING.md) and report what each check proves.
- Keep credentials, server IPs, domains, local paths and runtime data out of Git.
- Use Conventional Commits in English, without a version number in the first line: GitHub shows it beside every file for as long as the file stays unchanged.
- Versions: the last number rises with every release (0.5.14 → 0.5.15), also with new features. It may go
  as high as it likes (0.5.40), and so may the middle one (0.15.0). 1.0 comes only when the maintainer says the beta is over.
- Before every release, propose the version number and say why in one sentence. The normal case is the last
  number. Propose the next middle number (0.6.0) only when it fits: a large new area of the app, a rebuild
  users notice everywhere, or a change after which an existing installation needs a step by hand. Never raise
  the middle or first number without the maintainer's yes.
- Keep `Cargo.toml`, `apps/macos/Cargo.toml` and `apps/macos/tauri.conf.json` on the same version.

## Go deep, plan finely, prove the goal works

The maintainer wants thorough work, every time.

- **Look deep.** Before changing anything, read the affected code, docs, ADRs and
  callers until you understand the whole path, not just the line you touch. Find the
  root cause; do not patch symptoms.
- **Look for existing building blocks first.** Before building a new feature, check
  whether a maintained open-source project already solves it, the way
  [Cua Driver](docs/adr/0009-orbi-controls-the-mac.md) covers computer use. Compare
  fit, license, maintenance and size, then propose it to the maintainer instead of
  rebuilding it. Adding it still needs the maintainer's approval (see Working rules).
- **Plan finely.** Break every change and every plan into small, concrete steps:
  which files, what changes, which edge cases, how each step is checked. No vague
  steps like "fix the UI".
- **Prove the goal works.** "Done" means the goal the maintainer gave works cleanly
  in the real app or on a running server, not only that the code compiles or the tests
  pass. Run it, use it like the maintainer would, check the edge cases, and show the
  proof (command output, screenshot). If something could not be verified, say so
  plainly.

## Keep your change complete

- Before starting and before finishing, run `git status` and `git stash list`. Commit only the files
  you changed yourself, and never files that hold credentials or runtime data.
- A change is finished when the code, the tests, the documentation and the
  [changelog](docs/CHANGELOG.md) say the same.
- Work on a branch and open a pull request as described in
  [CONTRIBUTING.md](.github/CONTRIBUTING.md). Do not push to `main`, publish or deploy to any server
  unless the person you work for asks for it.
- Ask before spending money, deleting data for good or changing anything outside this repository.

## Talking to the person you work for

- Keep answers short and in plain language. Explain a technical term in one short sentence.
- Say exactly what is done, what is still open or unchecked and what the next concrete step is.
- Prefer short sentences and lists over long paragraphs.

## Skills

Project skills live in `.agents/skills/` (linked into `.claude/skills/`). Third-party
skills are pinned in [`skills-lock.json`](skills-lock.json); restore with `npx skills experimental_install`,
update with `npx skills update -p`. Do not edit them by hand.

Load a skill only when the task matches its row. Never load all of them at once; for
backend-only work load no design skill.

| Skill | Load when | What it does |
| --- | --- | --- |
| `rust-best-practices` (Apollo) | Writing or changing Rust in `crates/` or `apps/macos/src` | Idiomatic ownership, errors, async, tests, Clippy, performance |
| `rust-code-review` (Apollo) | Reviewing a Rust diff or PR before handing it over | Review checklist: correctness, safety, errors, concurrency |
| `emil-design-eng` (Emil Kowalski) | Polishing a UI detail or deciding whether something should animate | Design-engineering judgement: polish, interaction, motion choices |
| `animate` | Building a new animation or transition | Purpose, properties, curve, duration, interruption, exit |
| `review-animations` | Checking existing motion after a UI change | Strict review against Emil's motion rules |
| `improve-animations` | Asked to improve motion across a screen or the app | Read-only motion audit with a prioritized fix plan; it does not edit code |
| `animation-performance` | Jank, dropped frames, or animating many elements | Compositor-only properties, layout thrash, measuring |
| `apple-design` | Native-feeling Mac interactions: sheets, drag, springs, materials, typography | Apple HIG motion and design translated to the web |
| `impeccable` | Auditing, critiquing, hardening or polishing an existing screen | Design audit: hierarchy, spacing, type, a11y, states, edge cases |
| `frontend-design` (Anthropic) | Designing a genuinely new screen or surface | Aesthetic direction; must still follow `core/tokens.css` and ADR 7/8 |
| `design-taste-frontend` | Building or reviewing a website or landing page, or a requested frontend redesign | Layout, typography and browser review within the project's design decisions |
| [`app-audit`](.agents/skills/app-audit/SKILL.md) (own) | Only when the maintainer asks for a full app audit | Systematic audit of the whole app, root-cause fixes, verification, report |

Design skills advise. Follow ADRs 7, 8 and 15 and the [HeroUI Pro rebuild](docs/adr/0019-heroui-pro-rebuild.md).
Keep the existing design unless the maintainer asks for a change.

## Tools

| Tool | Status | Use it for |
| --- | --- | --- |
| [rustfmt](https://github.com/rust-lang/rustfmt) | Rust toolchain | Formatting all Rust. Claude Code runs it after every `.rs` edit ([`.claude/settings.json`](.claude/settings.json)) |
| [Clippy](https://doc.rust-lang.org/clippy/) | Rust toolchain | Rust linting with `-D warnings` |
| [cargo test](https://doc.rust-lang.org/cargo/commands/cargo-test.html) | Rust toolchain | Unit and integration tests in each crate ([`crates/server/tests`](crates/server/tests)) |
| [Biome 2](https://biomejs.dev) | [`biome.json`](biome.json), [`package.json`](package.json) (dev only) | Linting JS, CSS and HTML in `crates/server/assets`, `apps/macos/ui`, `tests/web` and the root `*.config.js`. Formatter is off so existing files keep their style; vendored `novnc.min.js` and bundled `orbicore.js` are excluded |
| [Vitest 5](https://vitest.dev/guide/browser/) (browser mode) | [`vitest.config.js`](vitest.config.js) (dev only) | Unit tests for the ES modules in `crates/server/assets/core`, run in real Chromium: [`tests/web/unit`](tests/web/unit) |
| [Playwright](https://playwright.dev) | [`playwright.config.js`](playwright.config.js) (dev only) | End-to-end checks against a real `orbitbotd` with throwaway data: [`tests/web/e2e`](tests/web/e2e). Also for screenshots of the rendered UI |
| [Gravity UI Icons](https://github.com/gravity-ui/icons) | 2.24.0, vendored in [`core/icons.js`](crates/server/assets/core/icons.js) under MIT | Copy new glyphs from the revision in the file header. Do not add the npm package. |
| Motion system | Already in [`core/motion.css`](crates/server/assets/core/motion.css), [`core/tokens.css`](crates/server/assets/core/tokens.css), [`core/ui.js`](crates/server/assets/core/ui.js) | All motion uses these tokens and helpers (`fadeOut`, `flyTo`, `ghost`, `reducedMotion`) |

Not installed, on purpose:

- **[Motion](https://motion.dev)**: would add a runtime JS library to a thin-JS UI (ADR 3). The CSS
  motion tokens and helpers already cover springs, FLIP and reduced motion.
- **[Tailwind CSS](https://tailwindcss.com)**: needs a build step and would duplicate the token system in
  `core/tokens.css`; converting would change the architecture.
- **[Radix UI](https://www.radix-ui.com)**: React-only; the UI is plain ES modules. Build accessible widgets with the
  `core/ui.js` building blocks and the [WAI-ARIA Authoring Practices](https://www.w3.org/WAI/ARIA/apg/).

Node is only needed for these dev checks. The server and the app ship without it.

## Required checks per change

[CONTRIBUTING.md](.github/CONTRIBUTING.md) is the single list of checks; this table is the same
list. [CI](.github/workflows/ci.yml), `package.json` and the pull request template use it too.
Run what matches the files you touched, then report what each check proves.

| Change | Required |
| --- | --- |
| Always | `git diff --check` |
| Rust in `crates/` | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`; before handover also `cargo build --release --locked` |
| Rust in `apps/macos` | `npm run check:mac` (the `--manifest-path apps/macos/Cargo.toml` fmt, Clippy and test commands from CONTRIBUTING.md); `cargo tauri build` on the Mac |
| API routes or JSON shapes | Rust checks, `docs/api.md` updated, `npm run test:e2e` |
| JS, CSS or HTML in `crates/server/assets`, `apps/macos/ui` or `tests/web` | `npm run check:web` (lint, fixtures, unit tests and end-to-end tests) and a screenshot of each changed screen |
| Animations | The JS/CSS checks, `review-animations`, and one pass with reduced motion on |
| Shell scripts | `npm run check:shell` (ShellCheck and `bash -n` for `*.sh` in `share/deploy`, `share/dev`, `share/release`, `apps/macos` and `.github/scripts`; ShellCheck in `sh` mode for `tests/web/fixtures/bin/*` and the sandbox scripts `share/deploy/sandbox/orbitbot-browser` and `orbitbot-desktop`, which also get `sh -n`) |
| Pay container (`crates/server/src/shop/pay_*.rs`, the sandbox image) | `npm run check:docker` (needs docker and the image `orbitbot-sandbox:step7test`; not part of `npm run check`) |
| Markdown, links between docs | `npm run check:docs` (relative links and heading anchors in tracked Markdown outside `.agents/` and `.claude/`) |
| Everything before release | `npm run check` (`git diff --check`, Rust, web, shell and link checks and the release build), plus `npm run check:mac` and `cargo tauri build` on the Mac |

`npm run check` does not run the macOS app checks (they need a Mac) or take screenshots.
CI runs on every push to `main` and every pull request; a newer push cancels the older run, and so does the first failed job. It runs the Rust checks on Ubuntu and macOS, `cargo check` on Rust 1.90, the macOS app
checks, shell and Markdown checks, lint and web tests. The macOS jobs start after the Linux jobs passed. In a private copy the macOS jobs run only when CI is started by hand, because
they use up the account's monthly allowance about ten times as fast.

## Modell-Aufteilung

Sonnet setzt um. Opus (`planer`, `pruefer`) plant und prüft. Haiku (`rechercheur`) recherchiert Code, Doku und Bibliotheken. Die Subagenten liegen in [`.claude/agents/`](.claude/agents) und haben nur Lese-Werkzeuge. Je teurer ein Fehler, desto eher plant und prüft Opus.

| Fall | plant | setzt um | prüft |
| --- | --- | --- | --- |
| Neues Feature | Opus | Sonnet | Opus |
| Großer Umbau | Opus | Sonnet | Opus |
| Kleiner, klarer Bugfix | niemand, direkt | Sonnet | Sonnet (Checks) |
| Kniffliger Bugfix | Opus | Sonnet | Opus |
| Refactoring | Sonnet | Sonnet | Opus |
| Tests | Sonnet | Sonnet | Sonnet |
| Code-Review | – | – | Opus |
| Sicherheit | Opus | Sonnet | Opus |
| Datenbank/Migrationen | Opus | Sonnet | Opus |
| UI | Sonnet | Sonnet | Sonnet (Screenshot, Skill-Review) |
| Performance | Opus | Sonnet | Opus |
| Doku | Sonnet | Sonnet | Sonnet |
| Recherche | Haiku | – | Sonnet |

Dazu gilt:

- **Eskalation:** Scheitert Sonnet zweimal an derselben Sache (Test oder Build bleibt rot), übernimmt Opus.
- **Recherche zuerst:** Muss erst im Code, in der Doku oder in einer Bibliothek gesucht werden, macht das Haiku.
- **Grenzen:** Bestehende Dateien werden ergänzt, nicht überschrieben. Bei Widersprüchen fragt Sonnet den Maintainer. Keine Keys in Dateien, `.env` wird nicht gelesen. Datenlöschende Migrationen und alles Unumkehrbare nur mit Freigabe des Maintainers.
- Die Checks aus „Required checks per change“ gelten für jede Rolle unverändert.
