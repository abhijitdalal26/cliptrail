# Cutting a release

For published versions and installer downloads, see [GitHub Releases](https://github.com/abhijitdalal26/cliptrail/releases).

1. Bump the version in `Cargo.toml` (`workspace.package.version`),
   `apps/desktop/src-tauri/tauri.conf.json` and `apps/desktop/package.json`.
   The Android versionCode is derived from it by the Tauri CLI.
2. Add the changelog entry in `site/_src/pages.py` (`CHANGELOG`) and run
   `python site/_src/build.py`.
3. Merge to `main`, then tag: `git tag v0.1.0 && git push origin v0.1.0`.
4. The Release workflow builds Windows / Linux / macOS installers, the
   Android APK and the CLI archives into a **draft** release. Check it,
   then publish. Untick "pre-release" for versions installed desktop apps
   should be offered as an update.
5. The download page (`site/assets/download.js`) picks up the newest
   published release by itself.

## Signing keys (keep backups)

| What | Where (maintainer machine) | GitHub secret |
| --- | --- | --- |
| Desktop updater key | `%USERPROFILE%\.tauri\cliptrail-updater.key` (+ `.password`) | `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` |
| Android release keystore | `%USERPROFILE%\.cliptrail-release\cliptrail-release.jks` (+ `android-keystore.password`), alias `cliptrail` | `ANDROID_KEYSTORE_B64` (base64 of the .jks), `ANDROID_KEYSTORE_PASSWORD` |

The APK is not on the Play Store; people install it directly. Android only
installs an update signed with the **same** key, so losing the keystore
means every user has to uninstall (losing their phone history) to move to a
new one. Keep an offline backup of both files. The repository's GitHub
Actions secrets for Android signing and desktop updater signing are
configured; never print or copy their values into logs.

Local signed build: `apps/desktop/src-tauri/gen/android/keystore.properties`
(gitignored) with `storeFile`, `storePassword`, `keyAlias`, `keyPassword`;
then `pnpm tauri android build --apk --target aarch64` in `apps/desktop`.

## Current pairing checks

- [ ] Use disposable profiles with existing ordinary and masked clips on both sides. Confirm Connect phone explains two-way sharing before scanning and confirming. Check eligible old and new clips in both directions, masked exclusions, file references, reconnect and revocation.
- [ ] Clear local history before first pairing. Verify a fresh phone receives only eligible current history. An existing offline peer must keep its independent copies after a local-only clear.
- [ ] Separately test a legacy selected-send profile. Confirm zero automatic history transfer and delivery of just the explicitly sent text or link.
- [ ] Repeat the build, upgrade, hotspot, artifact and manual publication checks below with the appropriate pairing mode.

## Historical v0.2.0 selected-send release checklist

- [ ] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` pass on the supported CI platforms.
- [ ] `pnpm build` and `python site/_src/build.py` pass; generated site output matches the source.
- [ ] Build the signed arm64 APK with the configured release keystore. Install it as an update over the existing ClipTrail app so Android verifies the signing key and preserves phone history.
- [ ] On Windows, pair over the phone hotspot while its network profile remains Public. Approve the app-specific local-subnet firewall prompt, scan the QR, compare the check code, and confirm pairing imports zero existing history.
- [ ] Send one selected text/link. Verify that item arrives on Android, a second unsent clip remains on Windows, and no unrelated history arrives.
- [ ] Test Android Save clipboard, Share → ClipTrail, app resume and reconnect after a network change. Record device/OS and results.
- [ ] Review release artifacts, checksums, updater signatures, docs, and the draft release before publishing.

The release workflow creates a draft marked as a pre-release. After all
gates pass, review the draft and remove the pre-release flag if the desktop
auto-updater should offer it as the latest stable version. The GitHub
SignPath organization variable is not currently configured, so Windows
installers will be unsigned unless Windows signing is set up before release.

## macOS

The `.dmg` is a universal build (`--target universal-apple-darwin`) that is
ad-hoc signed (`bundle.macOS.signingIdentity: "-"`) but **not** signed with a
Developer ID or notarized, so Gatekeeper asks users to confirm on first launch
(Privacy & Security → Open Anyway, or `xattr -dr com.apple.quarantine`). To ship a
notarized build later, add the `APPLE_CERTIFICATE`,
`APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
`APPLE_PASSWORD` and `APPLE_TEAM_ID` secrets, pass them to tauri-action in
`release.yml`, and drop the ad-hoc `signingIdentity`.

## Windows code signing

See `docs/code-signing.md`. Once SignPath is set up, every release waits
for you to approve the signing request in SignPath before the draft gets the
signed installers.
