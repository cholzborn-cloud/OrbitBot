# 5. Milestone 1: server on a VPS, Orbit prompt and approvals

Date: 2026-11-23 · Status: accepted · Decided by: the maintainer

> **Amended 2026-11-24:** live screens and takeover are no longer out of scope; the maintainer
> selected them in the step-3 follow-up (D5/W26). See
> [architecture](../architecture.md).

## Decision

- OrbitBot becomes a self-hosted service on a Linux VPS. Orbis run on existing
  coding-agent CLIs (Claude Code, Codex, Pi) instead of an own agent loop.
- The backend follows the structure of [superbot](https://github.com/davidondrej/superbot)
  (MIT): SQLite, a per-Orbi task queue, harness adapters, SSE, routines and a
  `botctl` CLI. This adds axum, tokio, rusqlite and serde as dependencies.
- Computer use is a headless browser on the Orbis' computer. Live screens are
  out of scope. The computer is either the server host or a separate VPS over SSH.
- Orbit's Orbi system prompt is adopted word for word and split into
  `share/prompts/CORE.md` (always loaded) and `share/prompts/modules/*.md` (read on demand).
- Orbit's approval rules (seven reasons: money, publishing, messages in the
  user's name, permanent deletion, credentials, system, permanent change) are
  ported to `crates/approvals` and enforced before tool calls where the harness allows it.
- The web frontend stays open. The demo is a placeholder on top of the API.

## Consequences

- The service is no longer read-only. It runs agents with permission prompts off,
  so the computer must be treated as the Orbis' machine, not the user's.
- Non-loopback binding requires a password. See `docs/deploy.md`.
- Supersedes the read-only gateway scope of [ADR 3](0003-rust-first.md); Rust-first still applies.
