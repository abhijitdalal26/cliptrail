# Contributing to ClipTrail

Thanks for your interest! ClipTrail is in early days — the fastest ways to help right now:

- **Read the docs** in [`docs/`](docs/) and open issues with feedback, use-cases, or disagreements.
- **Pick a `good first issue`** — we label newcomer-friendly work.
- **Platform expertise wanted:** Wayland clipboard capture, Android IME/lifecycle quirks, macOS pasteboard internals, Windows focus/foreground behavior.

## Ground rules

- The clipboard sees passwords. Any code path that could leak clip content (telemetry, logging, sync, error reporting) is reviewed with maximum skepticism. When in doubt, don't capture it.
- No telemetry, no analytics, no phone-home. Ever.
- Use MIT, Apache or BSD dependencies only. Run `python .github/scripts/check_licenses.py` for the Rust dependency check. CI rejects new or changed unapproved Cargo entries. The existing entries in `license-review-required.json` are unresolved findings, not approved exceptions. Use `--strict` to list them. After installing frontend packages and building Android debug, run `python -B .github/scripts/check_clients.py frontend` and `python -B .github/scripts/check_clients.py android`. Both accept `--strict`. Review bundled assets, vendored notices and platform-specific releases separately.

## Pull requests

Keep changes focused and explain why they matter. See the [build instructions](README.md#install-or-build-from-source), [workspace](Cargo.toml) and [required checks](.github/workflows/ci.yml).
