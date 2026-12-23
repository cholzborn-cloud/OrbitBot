# 3. Rust first

Date: 2026-11-22 · Status: accepted · Decided by: the maintainer

## Decision

Rust is the runtime language for OrbitBot. The current milestone uses a small
Cargo workspace. The gateway and program inventory use the standard library.
This supersedes the TypeScript implementation in [ADR 1](0001-typescript-local-daemon.md).

## Browser exception

The demo in `crates/gateway/assets` uses HTML and CSS for markup and styling.
Plain JavaScript handles local demo interactions and renders the read-only
inventory response. The Rust binary embeds and serves these assets. Program
registration, metadata checks and hosting stay in Rust.

> **Update 2026-11-29:** the retired `crates/gateway` demo is replaced by `crates/server`. The
> exception's scope is now the web UI in `crates/server/assets` (embedded in `orbitbotd`) and
> `apps/macos/ui` (loaded by the Tauri app): HTML, CSS and thin plain JavaScript only, no
> framework and no build step (rule 3 of [ADR 7](0007-adopt-old-orbit-app-ui.md)). The server
> uses axum, tokio, rusqlite and serde ([ADR 5](0005-milestone-1-sources.md)), not only the
> standard library.
