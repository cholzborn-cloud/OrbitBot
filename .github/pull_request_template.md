## What and why

## How it was tested

The required checks are listed in [CONTRIBUTING.md](https://github.com/cholzborn-cloud/OrbitBot/blob/main/.github/CONTRIBUTING.md). No workflow runs them for now, so tick what you ran:

- [ ] `git diff --check`
- [ ] Rust in `crates/`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo build --release --locked`
- [ ] Rust in `apps/macos`: `npm run check:mac` (and `cargo tauri build` on the Mac)
- [ ] Web (`crates/server/assets`, `apps/macos/ui`): `npm run check:web` (lint, fixtures, unit and end-to-end tests), a screenshot of each changed screen
- [ ] Shell scripts: `npm run check:shell`
- [ ] Pay container: `npm run check:docker` (docker and the step 7 sandbox image)
- [ ] Markdown or links between docs: `npm run check:docs`
- [ ] API routes or JSON shapes: `docs/api.md` updated
