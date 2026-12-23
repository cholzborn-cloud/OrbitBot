# 4. Platform, model access, languages and publishing

Date: 2026-11-22 · Status: historical product direction · Decided by: the maintainer

The [current milestone](../architecture.md) is a private web demo with local program
inventory. Desktop plans, model access and further app languages belong to future work.

> **Update 2026-11-29:** the "private web demo" is now a self-hosted server with a full web UI
> (milestone 1, [ADR 5](0005-milestone-1-sources.md)) and the Tauri macOS app from the
> Desktop decision below exists in `apps/macos` ([ADR 7](0007-adopt-old-orbit-app-ui.md)).

## Decisions

- **Desktop:** Tauri 2 with a Rust core and a web UI, so the interface can look polished.
- **Platform:** macOS first. Linux and Windows follow later as ports. Code should avoid
  needless macOS-only shortcuts so the port stays cheap.
- **Model access:** both API keys and existing subscriptions.
  - API: Anthropic (Claude), more API providers later.
  - Subscriptions through their command-line tools: Claude Code, Codex, Gemini CLI and Cursor.
- **App languages:** English and German, selectable in the app. More languages later.
  Repository texts (code, docs, commits) stay English.
- **Publishing:** the repository becomes public on GitHub once the maintainer decides a
  version is ready for testers. Until then everything is kept publish-ready
  (see [publishing instructions](../publishing.md)).
