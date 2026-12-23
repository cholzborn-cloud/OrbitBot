# 1. TypeScript monorepo with a local daemon

Date: 2026-11-22 · Status: historical, superseded by [ADR 3](0003-rust-first.md)

This record describes the original proposal. See the [current architecture](../architecture.md)
for the Rust gateway and demo.

> **Update 2026-11-29:** the gateway and demo are now the `crates/server` service with its
> bundled web UI and the `apps/macos` app. This record keeps the original proposal.

## Context

OrbitBot needs an always-on service (bots keep working without a window), a desktop UI,
and an ecosystem of plugins written by other people.

## Decision

- **One TypeScript codebase** on Node.js 24, npm workspaces, run without a build step
  (Node type stripping). TypeScript is the most common language for agent tooling and
  lets the UI share types with the daemon.
- **A local daemon** (`orbitbotd`) owns all state and the agent loop. Clients use HTTP + SSE.
- **SQLite via `node:sqlite`**: no native dependency, one file, easy backups.
- **Few dependencies**: runtime code uses the Node standard library; provider SDKs live in
  their own plugin packages. Tooling: TypeScript, Biome, `node:test`.
- **Apache-2.0** license (explicit patent grant, common for infrastructure projects).

## Consequences

- Packages are `private` for now. Publishing to npm will need a build step, because Node
  does not strip types inside `node_modules`.
- The desktop shell (e.g. Tauri) is a separate app that talks to the daemon; it does not
  embed the agent loop.
