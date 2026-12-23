---
name: app-audit
description: Audit the whole OrbitBot app (Rust server, approvals crate, macOS Tauri app, web UI, API) systematically and fix the root causes of what it finds, then verify every fix in code and in the rendered app. Use only when the maintainer asks for an app audit, "app-audit", "prüfe die ganze App" or a full quality pass. Not for single features; use app-pruefen or the normal checks for those.
---

# App audit

Find real defects across OrbitBot, fix their causes, prove each fix, and report what is left.
Read `AGENTS.md`, `.github/CONTRIBUTING.md`, `docs/architecture.md` and `docs/api.md` first.
They override this skill.

## Hard rules

- Fix causes. Never silence a check: no `#[allow]`, `biome-ignore`, `@ts-ignore`, skipped or
  weakened tests, wider timeouts, `unwrap_or_default` to hide errors, or relaxed lint rules.
  If a rule is wrong for this codebase, stop and ask the maintainer.
- Keep the design. No visual, wording, layout or animation changes beyond fixing a clear defect
  (broken layout, overflow, wrong token, missing reduced-motion, jank). When unsure, list it as a
  proposal instead of changing it.
- Keep behaviour and architecture. No refactors, renames, new abstractions or new dependencies.
  ADR 3 (Rust first, thin JS) and `share/prompts/` wording stay untouched.
- Smallest correct fix per finding. One finding, one cause, one fix.
- Never touch production data, credentials or the live VPS. Use throwaway `DATA_DIR`s.
- Keep `skills-lock.json` skills unedited; they are third-party.

## Workflow

### 1. Baseline (before any change)

Run from the repository root with ShellCheck installed. Record each result. Distinguish
missing prerequisites from a failing check and record anything you could not run.

```sh
npm ci
npx playwright install chromium webkit
npm run check
```

`npm run check` stops at the first failure. Run any remaining checks separately using
`.github/CONTRIBUTING.md`. Include `npm run test:fixtures` in the web checks. `npm run check:shell`
covers Bash scripts (including `share/dev`), the two sandbox scripts and the web fixture
programs. `npm run check:docs` skips `.agents/` and `.claude/`.

On a Mac, run `npm run check:mac` from the root and `cargo tauri build -- --locked` from
`apps/macos` with the resources listed in `.github/CONTRIBUTING.md`.

### 2. Inspect, area by area

Load skills only for the area you are in, not all at once.

| Area | Look for | Skill |
| --- | --- | --- |
| Rust server, approvals, botctl, Tauri `src/` | panics (`unwrap`, `expect`, indexing, slicing on UTF-8), error paths that drop errors, blocking calls in async, lock held across `.await`, unbounded queues or buffers, task/child-process leaks, SQL injection, path traversal, command injection in `computer.rs`/`sandbox.rs`, secrets in logs, missing auth on routes, race conditions in `runner.rs` | `rust-code-review`, `rust-best-practices` |
| HTTP API and SSE | every route in `main.rs` matches `docs/api.md` (method, body, status codes, errors); input validation; auth; SSE reconnect and cleanup | `rust-code-review` |
| Web UI JS (`crates/server/assets`, `apps/macos/ui`) | uncaught promise rejections, listeners/intervals/observers never removed, stale state after navigation, double submits, XSS (unescaped `innerHTML`; use `esc`), missing loading/empty/error states, dead buttons, unfinished features (`TODO`, stubs, disabled handlers) | `impeccable` (audit, harden) |
| Layout, spacing, typography, consistency | values that bypass `core/tokens.css`, overflow and clipping, long text, small and large windows (browser 900x640, Mac app minimum 1080x700, up to 1920x1200), light and dark theme, focus rings, keyboard access, ARIA | `impeccable` (audit), `emil-design-eng` |
| Motion and rendering | animations of layout properties, missing `prefers-reduced-motion` / `data-motion="reduce"`, wrong easing or durations against `core/motion.css`, jank, forced reflow in loops, interrupted transitions | `review-animations`, `animation-performance`, `apple-design` |
| Icons | UI glyphs inconsistent with `core/icons.js` (Gravity UI Icons 2.24.0, 16 px grid). Check brand marks separately. | none |

Also search for: `TODO|FIXME|XXX|unimplemented!|todo!|panic!|console.log|debugger`.

### 3. Check the rendered app

Use the real server with the throwaway home, data, workspace and fake programs configured
in `playwright.config.js`. Choose unused ports for the server and travel fixture to avoid
reusing another process. For an interactive run, for example, use

```sh
E2E_PORT=7432 E2E_TRAVEL_PORT=7532 npx playwright test --debug
```

Use Playwright to open every screen including chat, sidebar, Orbis,
routines, plugins, search, settings, onboarding, dialogs and menus. For each: screenshot dark and
light theme at 1440x900 and 900x640, collect console errors and failed requests, tab through the
controls, and toggle reduced motion. Look at every screenshot yourself. Use `break-ui` style
worst-case data (long names, empty lists, many items) where a screen shows user data.

### 4. Fix

Order: crashes and security, data loss, broken features, error handling and concurrency, leaks
and performance, layout and accessibility, motion, lint and style. For each fix:

1. Reproduce it (failing test, command, or screenshot).
2. Fix the cause in the smallest change.
3. Add or extend a regression test when practical: Rust tests in the crate, browser module tests
   in `tests/web/unit`, rendered flows in `tests/web/e2e`.
4. Re-run the checks for that area (see the table in `AGENTS.md`).

### 5. Verify everything

Re-run the full baseline from step 1 and the rendered-app pass from step 3. Compare screenshots
with the baseline: the only visual differences allowed are intended defect fixes.
`npm run lint` runs in the CI `web` job; it must stay clean.

### 6. Report

Write a short report in plain German for the maintainer (see "Talking to the maintainer" in
`AGENTS.md`):

- Fixed: one line per finding, with file and how it was verified.
- Open: every finding not fixed, why (needs a decision, needs credentials, needs the Mac, too
  risky), and the next concrete step.
- Checks: each command and its result. Say plainly which checks were not run and why.
