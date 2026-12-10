<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="branding/cliptrail-logo-mono-light.png">
    <img src="branding/cliptrail-logo.png" alt="ClipTrail" width="420">
  </picture>
</p>

# ClipTrail

**Find what you copied. Choose what you share.** ClipTrail is an open-source clipboard history with local search, automatic categories, and optional end-to-end encrypted sync on your local network.

> **[Download ClipTrail v0.2.0](https://github.com/abhijitdalal26/cliptrail/releases/tag/v0.2.0)** for Windows, Linux, or Android. macOS support is experimental.

**New in v0.2.0.** It adds a separate **Send to my phone** flow for selected text and links. Pairing this way does not copy or sync existing history; only items you select and send leave the PC. Full history sync remains a separate, explicit choice.

## Install or build from source

Installers are attached to [Releases](https://github.com/abhijitdalal26/cliptrail/releases) and linked from the [download page](https://abhijitdalal26.github.io/cliptrail/download.html).

**macOS (experimental, universal `.dmg`):** the build is not notarized. Drag ClipTrail to Applications, then on first launch go to System Settings → Privacy & Security → **Open Anyway** (macOS 14 and earlier: right-click the app → **Open**). If macOS says the app "is damaged", run `xattr -dr com.apple.quarantine /Applications/ClipTrail.app`.

To build from source instead:

```sh
# Requirements: Rust (pinned via rust-toolchain.toml), Node 22 + pnpm, and on Windows the
# MSVC build tools; on Linux the Tauri system packages (see .github/workflows/ci.yml).

# Desktop app
cd apps/desktop
pnpm install
pnpm tauri dev          # or: pnpm tauri build

# Command-line tool
cargo run -p clipd-cli -- watch           # capture everything you copy (Ctrl+C to stop)
cargo run -p clipd-cli -- search "deploy" # substring search over your history
cargo run -p clipd-cli -- list --kind link
cargo run -p clipd-cli -- stats
```

Set `CLIPTRAIL_DATA_DIR` to keep a throwaway history while experimenting. The quick picker opens with **Ctrl+Shift+Space**; press **?** in the dashboard for every shortcut.

## What it does

- Saves eligible clipboard text, links, code, images and file references to an encrypted local history. You control exclusions and retention.
- Sorts clips into useful categories and lets you search by text, date, type, device and source app. Favorites and collections help keep important items close.
- Opens a quick picker with **Ctrl+Shift+Space** so you can find and paste a previous clip without leaving the app you are using.
- Syncs history between paired devices over your local network with end-to-end encryption. Pairing is explicit; there is no account or cloud history service.
- Sends one selected text clip or link from Windows to a paired Android phone. This private send mode has its own encrypted space and starts empty.
- Lets Android save the current clipboard when you ask, using the **Save clipboard** Quick Settings tile or **Share → Save to ClipTrail**. Android does not silently monitor the clipboard.
- Excludes password managers by default, masks detected sensitive clips and deletes them after their configured expiry. Detection is a helpful safeguard, not a replacement for a password manager.
- Uses no telemetry. Update checks are opt-in and updates are never installed without your confirmation.

## Everyday use

1. Install ClipTrail on your computer and open it. It stays in the tray while it records eligible copies.
2. Copy normally. Open the dashboard to browse, favorite or organize a clip, or press **Ctrl+Shift+Space** to search and paste one from any app.
3. On Android, open ClipTrail and save clipboard content with its tile, or use **Share → Save to ClipTrail** from another app.
4. To send a PC item to Android, pair the phone once from **Settings → Devices → Send to my phone**. Scan the QR code and compare the short check code. Then select a text clip or link on Windows and choose **Send to my phone** in its preview.
5. Both devices need to be reachable on the same Wi-Fi or phone hotspot for local transfer. On Windows, approve ClipTrail's one-time local-network firewall prompt; you do not need to change the network profile. The rule is limited to ClipTrail and local-subnet devices.

The first pairing does not import history. Use **Sync with my devices → Share history and pair** only if you want to share eligible history and future clips.

## Docs

| Doc | What's in it |
| --- | --- |
| [docs/product-spec.md](docs/product-spec.md) | The original product spec — goals, data model, classifier, dashboard, Android capture |
| [docs/market-research.md](docs/market-research.md) | What users say about every existing tool + the feature asks that keep recurring |
| [docs/technical-blueprint.md](docs/technical-blueprint.md) | Tech stack, codebase study notes, feature priorities, UI design, technical landmines |
| [docs/system-design.md](docs/system-design.md) | Architecture: components, capture pipeline, data model, sync protocol, crypto, platform matrix |
| [docs/build-plan.md](docs/build-plan.md) | The 3-day MVP plan and this repo's structure |
| [docs/reference-codebases.md](docs/reference-codebases.md) | External repos to study — what each teaches, license, reuse vs read-only |
| [docs/feature-candidates.md](docs/feature-candidates.md) | Final sweep: missed products + every user ask, marked A/B/C for review |
| [Android setup](https://abhijitdalal26.github.io/cliptrail/docs/android.html) | Install the APK, save clipboard content, pair and reconnect |
| [Sync and pairing](https://abhijitdalal26.github.io/cliptrail/docs/sync.html) | Local network setup, private sends, history sync and firewall permissions |
| [docs/release.md](docs/release.md) | Build, signing and release process |

## Architecture

![ClipTrail system overview](docs/images/architecture.png)

```
crates/clipd-core      clip model · encrypted SQLite + FTS5 · classifier · transforms · capture pipeline
crates/clipd-capture   OS clipboard capture, write-back and paste-back
crates/clipd-sync      pairing, encrypted local sync and private phone-send spaces
crates/clipd-cli       the `clipd` command-line tool
crates/clipd-mcp       local MCP server for AI assistant search
apps/desktop           Tauri 2 app: dashboard, quick picker, tray and settings
apps/desktop/src-tauri/gen/android  Kotlin Android shell, share target and Save clipboard controls
site/                  project website and documentation (GitHub Pages)
```

Rust core shared across clients · Tauri 2 + React desktop · Kotlin Android shell · QR pairing · optional encrypted LAN sync · no telemetry.

## Code signing policy

Windows code signing through [SignPath Foundation](https://signpath.org) has been applied for (free code signing provided by SignPath.io, certificate by SignPath Foundation). Installers are built from this repository by GitHub Actions and every signed release is approved by the maintainer. Roles, privacy statement and status: [code signing policy](https://abhijitdalal26.github.io/cliptrail/code-signing.html).

## License

[MIT](LICENSE).
