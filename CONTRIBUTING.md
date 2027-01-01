# Contributing to ClipTrail

Thanks for your interest! ClipTrail is in early days — the fastest ways to help right now:

- **Read the docs** in [`docs/`](docs/) and open issues with feedback, use-cases, or disagreements.
- **Pick a `good first issue`** — we label newcomer-friendly work.
- **Platform expertise wanted:** Wayland clipboard capture, Android IME/lifecycle quirks, macOS pasteboard internals, Windows focus/foreground behavior.

## Ground rules

- The clipboard sees passwords. Any code path that could leak clip content (telemetry, logging, sync, error reporting) is reviewed with maximum skepticism. When in doubt, don't capture it.
- No telemetry, no analytics, no phone-home. Ever.
- Use MIT, Apache or BSD dependencies only. Run `python .github/scripts/check_licenses.py` for the Rust dependency check. CI rejects new or changed unapproved Cargo entries. The existing entries in `license-review-required.json` are unresolved findings, not approved exceptions. Use `--strict` to list them. After installing frontend packages and building Android debug, run `python -B .github/scripts/check_clients.py frontend` and `python -B .github/scripts/check_clients.py android`. Both accept `--strict`. Review bundled assets, vendored notices and platform-specific releases separately.

## Dev setup

_Coming with the first code drop._ Planned: Rust toolchain (`rust-toolchain.toml` pins it), `cargo test` at the workspace root, and `docs/architecture.md` as the tour of the codebase.

## Pull requests

- Keep PRs focused; describe the "why" in the body.
- Run `cargo fmt`, `cargo clippy`, and `cargo test` before pushing — CI enforces all three.
- See `docs/build-plan.md` for the monorepo layout before adding crates or apps.
