<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="branding/cliptrail-logo-mono-light.png">
    <img src="branding/cliptrail-logo.png" alt="ClipTrail" width="420">
  </picture>
</p>

# ClipTrail

**Find what you copied. Choose what you share.** ClipTrail is an open-source clipboard history with local search, automatic categories, and optional end-to-end encrypted sync on your local network.

> **[Download ClipTrail v0.2.1](https://github.com/abhijitdalal26/cliptrail/releases/tag/v0.2.1)** for Windows, Linux, or Android. macOS support is experimental.

**New in v0.2.1.** Open **Settings → Devices → Connect phone** to sync eligible existing history and new clips in both directions with end-to-end encryption. Paired devices reconnect automatically on your local network.

**Development branch warning.** This branch upgrades local databases to schema 16. Older builds cannot reopen an upgraded profile. Use a separate `CLIPTRAIL_DATA_DIR` for testing and keep a backup before using a newer build with real history.

## Install or build from source

Start at [ClipTrail releases on GitHub](https://github.com/abhijitdalal26/cliptrail/releases). Check the owner **abhijitdalal26** and repository **cliptrail** before opening an asset. Choose a published release for your platform. Development builds in Actions are for testing.

| Platform | Installer | What to check |
| --- | --- | --- |
| Windows | `-setup.exe` or `.msi` | Check the release signing notes. An unknown publisher provides no identity verification. |
| Android | `.apk` | An update should install over your existing official app. Stop on a signing-key mismatch. |
| Linux | The package matching your distribution and CPU | Compare the asset name and architecture with the release. |
| macOS | Universal `.dmg` | Experimental, ad-hoc signed and unnotarized. Keep system protections enabled. |

If the publisher changes unexpectedly or the installer asks for your history, pairing code, recovery key or passphrase, stop. Keep the download link and [report suspected impersonation privately](https://github.com/abhijitdalal26/cliptrail/security/advisories/new). Exclude clipboard contents from screenshots.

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
- Lets Android save the current clipboard when you ask, using the **Save clipboard** Quick Settings tile or **Share → Save to ClipTrail**. Reading the clipboard on open or resume is opt-in. Android may hide the source app, so exclusions cannot catch every password-manager copy.
- Excludes password managers by default, masks detected sensitive clips and deletes them after their configured expiry. Detection is a helpful safeguard, not a replacement for a password manager.
- Uses no telemetry. Update checks are opt-in and updates are never installed without your confirmation.

## Everyday use

1. Install ClipTrail on your computer and open it. It stays in the tray while it records eligible copies.
2. Copy normally. Open the dashboard to browse, favorite or organize a clip, or press **Ctrl+Shift+Space** to search and paste one from any app.
3. On Android, open ClipTrail and save clipboard content with its tile, or use **Share → Save to ClipTrail** from another app.
4. Open **Settings → Devices → Connect phone** on your computer. Choose **Two-way history** or **Selected clips only** before scanning the QR code on Android. Compare the check codes. In selected mode, send text or links individually from their desktop preview. In two-way mode, use **Share → ClipTrail** or **Save clipboard** on Android to add clips to shared history.
5. Both devices need to be reachable on the same Wi-Fi or phone hotspot for local transfer. On Windows, approve ClipTrail's one-time local-network firewall prompt; you do not need to change the network profile. The rule is limited to ClipTrail and local-subnet devices.

For an offline rehearsal, open [practice.html](apps/desktop/practice.html) from a downloaded checkout in a browser. It uses fictional clips and makes no connections.

**Two-way history shares eligible existing history and future clips.** Pair only with your own trusted devices. Masked clips stay on their original device. **Selected clips only** sends individual text clips and links from the computer.

## Changes on this development branch

- Copied files share names and positions with paired devices. The computer checks the saved file version before sending a preview or original. Recopy older or changed files to make them available. Version checks read up to 64 MiB across a selection. Files beyond that budget stay local.
- Rich text stays local during sync. Windows marks sensitive copies to exclude history and cloud sync, and tries to clear them after a minute if the clipboard has not changed. macOS marks them concealed and transient. Other apps can ignore these hints. Linux marks the plain text with the KDE password manager hint and uses no timer.
- In **Privacy**, turn on **Keep new copies on this device** to exclude new captures from sync. The restriction follows repeated copies even if you later turn it off. It cannot recall copies already shared. This setting controls sync. Local apps with access to your history can still read ordinary clips.
- In **AI assistants**, approve the code from one running assistant for one shared collection. Access starts read-only and lasts up to an hour. Save, pin and clipboard operations each require separate permission. Live reads also require the global switch, an eligible source and a matching item in the approved collection. Revoke the session or quit ClipTrail to end access.
- In selected-send mode, the Android inbox can hold incoming text separately until you save or dismiss it. Enable review before sending. Existing paired history and earlier deliveries stay unchanged. The inbox keeps up to 32 items for 24 hours. Neither inbox items nor text with an explicit expiry is included in portable backups.
- **Skip next copy** skips the next supported desktop watcher event. Paused capture and clipboard formats the watcher ignores do not consume it. CLI capture and assistant live reads stay blocked until another supported event replaces the skipped one. Other clipboard managers and OS history have their own controls.
- Use **Find or edit once** on an ordinary text item to copy a temporary version or select a passage for a paired phone. Only original text can be sent. Preview the exact outgoing text before confirming. Private clipboard markers are advisory.
- Desktop search accepts literal text by default. Start with `? ` for terms, quoted phrases, exclusions and file extensions, for example `? notes ext:pdf -draft`. Start with `= ` to search for a literal prefix. Saved searches store only the search expression and name in the local database.
- Name a favorite to find it by name on this device. Select ordinary text clips for the temporary paste queue, then use **Paste next** in the picker or copy them as one block.
- On Windows, **Find text in image** uses locally installed OCR languages for a full-size image. Recognized text is temporary and may contain private information. It is cleared when you leave the preview.
- **Android** keeps the newest 20 imported files encrypted in the app. Use Save to keep a separate copy in Downloads. Temporary file access expires after five minutes or when the app process exits.

### Portable backup

Run `clipd backup history.ctbackup` and choose a strong passphrase. Keep it separately. Run `clipd restore history.ctbackup` to verify the archive and preview counts without changing your profile. To restore to a new directory, run `clipd restore history.ctbackup --into restored-profile`.

The archive contains eligible history including device-only clips, collections, favorite names and available images. It skips masked clips, Trash, external file references and pairing keys. Restore starts with sync disabled. Keep the original profile until you verify the restored one.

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
