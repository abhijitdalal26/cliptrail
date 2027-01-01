# ClipTrail reliability branch

This is a development checklist. Each entry describes the scope of the change.
The checks at the end still matter before shipping.

| Review item | Implementation |
| --- | --- |
| CT-01 | Scope first enrollment to eligible history at a publication boundary. Preserve established peers' cursors. |
| CT-02 | Explain two-way sharing and selected sends before pairing. |
| CT-03 | Bind clear confirmation to the reviewed set. |
| CT-04 | Recheck protection and retention when deleting. |
| CT-05 | Stop opening the store for writes on a failed legacy migration. |
| CT-06 | Refresh capture policy for CLI and assistant access. Require a separate live clipboard opt-in. |
| CT-07 | Encrypt retained Android imports and grant temporary read access through a provider. |
| CT-08 | Make capture on open a user choice. |
| CT-09 | Invalidate stale picker selections during search. |
| CT-10 | Stage settings changes before activating them. |
| CT-11 | Apply sensitive deadlines on reads as well as cleanup. |
| CT-12 | Persist capture pauses. |
| CT-13 | Coordinate startup, unlock and listener shutdown. |
| CT-14 | Replicate restores after deletion. |
| CT-15 | Handle interrupted publication and replay. |
| CT-16 | Read live updates in persisted sequence order. |
| CT-17 | Retain winning edits during compaction. |
| CT-18 | Bound batches by bytes and isolate oversized transfers. |
| CT-19 | Resume initial publication and count distinct eligible clips. |
| CT-20 | Distinguish same-name phones by identity. |
| CT-21 | Protect unconsumed journal entries during downtime. |
| CT-22 | Refresh loaded pages and preserve scroll position. |
| CT-23 | Avoid a second clipboard write on paste fallback. |
| CT-24 | Reset capture state after save failure so the item can be retried. |
| CT-25 | Move deletion to the backend and clarify Trash behavior. |
| CT-26 | Carry the selected file index through copy and request full resolution. |
| CT-27 | Look up older file references outside the recent page. |
| CT-28 | Fix Trash pagination and stale collection links. |
| CT-29 | Surface stopped watchers in the dashboard and tray. |
| CT-30 | Improve keyboard focus, modal navigation and accessible names. |
| CT-31 | Seek timeline pages using a composite timestamp and ID index. |
| CT-32 | Avoid rewriting unchanged full-text entries on repeat capture. |
| CT-33 | Suspend unnecessary work in hidden windows. |
| CT-34 | Avoid repeating the full image migration on open. |
| CT-35 | Check Rust, Android runtime and production frontend licenses. See [dependency review](dependency-review.md) for open findings. |
| CT-36 | Add frontend, Android JVM and isolated clipboard CI checks. |
| CT-37 | Check draft assets before publication. No release is needed for fixture tests. |
| CT-38 | Handle short searches and superseded queries. |
| CT-39 | Index file membership for preview validation. |
| CT-40 | Bound image work and screenshot matching. Capture still has synchronous work. |
| CT-41 | Report partial imports and avoid redundant PNG encoding. |
| CT-42 | Coordinate competing image downloads. |
| CT-43 | Apply relay quotas across batches. |
| CT-44 | Seed and replay an event across a relay restart. |
| CT-45 | Add device and collection filters to the picker. |
| CT-46 | Add date navigation and combined mobile filters. |
| CT-47 | Show match context without changing the copied body. |
| CT-48 | Show connectivity, local transfer counts and retry controls. These do not confirm remote delivery. |
| CT-49 | Offer selected sends over LAN alongside two-way history. |
| CT-50 | Keep restricted hashes and derived content local. Previously delivered copies cannot be recalled. |
| CT-51 | Queue ordinary text in memory for explicit sequential paste or joining. |
| CT-52 | Store favorite names locally and search them offline. |
| CT-53 | Verify encrypted archives offline. Restore into a separate profile with sync off. |
| CT-54 | Search one full-size image at a time with installed Windows OCR. No background index. |

## Local verification

The Windows workspace suite exercises first pairing, an offline peer, same-name
devices, restore, selected sends and a loopback relay. The CLI integration test
uses a temporary profile and file key store. It checks preview, refuses reuse of
a restore destination, then reopens the restored history in another process.

- Frontend tests, TypeScript, ESLint and the Vite production build passed.
- Android JVM tests and the ARM64 Rust check passed separately.
- The relay restart fixture passed against a disposable native loopback process.
- The initial 35 Rust findings have been reduced to 29. The three frontend findings have been removed.
- On one local debug run with a million synthetic rows, six first-page queries
  took 0.57–1.07 ms with the old index and 0.21–0.49 ms with the composite index.
  The index migration took 1.39 seconds. This benchmark isolates SQLite pagination.
- A single synthetic 850 × 200 PNG passed the Windows OCR test in 592 ms cold.
  The test process peaked at approximately 33 MiB of working memory. This is a
  smoke test for one language and image size.

## Follow-up validation and privacy work

- Hosted CI ran clipboard tests on Windows, macOS, X11 and headless Wayland.
  The Docker job seeded a synthetic event, restarted the relay and verified
  replay and duplicate suppression on its persistent volume.
- An Android 16 emulator ran a local ARM64 debug APK. An ungranted provider
  query was denied. After a System UI timeout during initial startup, a repeat
  share was saved and visible after force-stop and restart. The synthetic
  marker was absent from raw database and WAL searches. This checks a single
  fixture and does not establish general encryption correctness.
- D01 brackets Windows and macOS reads with a generation counter. macOS
  attribution remains a foreground estimate for the watcher. Live reads
  cannot identify a previous owner. Linux needs separate backend checks.
- D02 and D06 scan long text for recognized secret markers, recheck older
  long rows and incoming transfers, and omit HTML from sync. The classifier
  remains heuristic. It cannot recognize every secret.
- D03 adds native sensitivity hints. Only Windows attempts timed clearing
  under a generation guard. Other apps can ignore hints.
- D04 and D05 send filenames and verify the bytes fetched by the phone
  against captured versions. Old or unverifiable files need a fresh copy.
  Local desktop media previews still follow their source files. Existing
  peer copies and old relay ciphertext cannot be recalled.
- D07 updates or removes rich formatting on repeat copy, with a regression
  test for two links with identical visible text and a later plain copy.

## Next desktop changes and limits

- D08 skips the next supported watcher event and blocks cooperating live readers until a replacement. Linux services can emit multiple events for one copy. A separate clipboard manager can still retain the copy.
- D09 requires per-process approval of a collection. Session expiration and revocation are checked on each assistant tool call. This affects existing assistant installations.
- D10 matches text, ordered files and decoded images against an 800 ms in-memory receipt. A recognized replay updates local recency once unless fixed order is enabled. It preserves rich formatting and skips the sync journal and optional copy dates. An identical independent copy within this window can be mistaken for an echo.
- D11 selected phone sends validate source text, revision, membership of the passage, and both privacy hashes. Recipients see the literal text and its own identity.
- D14 and D22 have a standalone offline exercise with fictional notes. Predictions are illustrative. Human comprehension and policy parity remain unverified.
- D16 adds independent desktop image and file exclusions and text-only application patterns. Unknown sources use the global format rules. The D22 tester runs the same format and exclusion checks as capture and previews saved pause, skip and budget decisions with fictional inputs. Destination-specific sync simulation and mixed-format hardware checks remain open.
- D19 and D29 provide local temporary text edits, passage search and private copy for manual paste. Save as new validates the source revision, keeps a separate device-only copy, reclassifies it and preserves earlier expiry. Automatic injection remains open.
- D24 and D25 add explicit search syntax and locally stored search expressions. The surrounding date and sidebar filters are excluded from saved expressions.
- D20 reports the Linux clipboard backend and the manual picker shortcut. D38 detects gaps in maintenance and retries a stopped watcher and enabled sync client. Physical sleep and compositor restarts remain untested.
- D30 supports cursor, cursor monitor and primary screen placement with bounds checks. Focused-window placement and physical mixed-DPI tests remain open.
- D32 identifies ordered multi-file selections independently. Existing set-based rows remain intact, so a first recopy can add a row. Pre-existing device-only set hashes restrict new permutations.
- D34 reviews explicit phone, email and web destinations on Android. Map intents and physical phone testing remain open. D35 adds text direction detection and local week starts where the runtime supports them. Translation and full RTL layout remain open.
- D36 adds a [synthetic trial protocol and scorecard](scorecard.md). Hardware measurements remain open.
- D37 documents the official release route and installer checks. Verified publisher names, localized prompt captures and first-time user trials remain open.
- D12 applies a future-send policy to each dedicated selected-send phone log. Changing it cannot recall queued events. Shared two-way history does not have per-recipient filters. D13 displays encrypted storage confirmations for selected sends. The sender retains up to 32 in-memory entries per phone for up to a day or until restart. Clearing this list does not recall deliveries. Offline or older recipients can remain unconfirmed. No read or remote deletion tracking.
- D28 supports filing from the queue or an independent selection of up to 20 clips, with a preview, skipped reasons and deliberate review before retry. It skips changed, pinned, masked, expiring, device-only and already filed records.
- D18 supports local deadlines for already device-only ordinary text. A deadline overrides pin and collection protection and prevents earlier age pruning. Read-time filtering precedes periodic physical deletion. Already rendered data may remain on screen until refresh. Review scheduled device-only text with `? expires:scheduled`. Deadlines are edited individually.
- D23 optionally records up to 32 local capture timestamps per item. Date filters with `? copies:all` search these timestamps. Sources that cannot be identified can still include reuse. Versions 13–16 of the local schema require this build or newer after upgrade. Use a disposable profile for development.
- D15 offers a per-session restart into the existing passphrase lock on dashboard close, shortcut hide or about five minutes of UI inactivity. It interrupts sync and clears drafts. Native preview concealment, assistive technology and physical restart checks remain unverified.
- D17 counts database files, managed originals and thumbnails. A desktop soft threshold stops subsequent image capture after measurement. It excludes exports and synced file caches. Manual measurement breaks out pinned or filed media and media referenced only by Trash. Per-kind ages and hard byte limits remain open.
- D21 is opt-in for selected-send phones. Encrypted inbox bodies are limited to 32 entries and 24 hours. Dismissal keeps a bounded encrypted replay marker. Saving to history can include an item in a future two-way pairing.
- D26 supports plain-text preferences by executable on Windows with Alt+Enter for the original format once. Unknown Windows destinations fall back to copying. App names are kept in local settings.
- D27 adds copy-only named favorites to the tray. Up to ten eligible aliases among the latest 50 pinned items appear. Three optional Ctrl+Alt+Shift+1 through 3 slots resolve stable IDs against the current unlocked store. Ineligible pins cannot copy. Clear obsolete assignments manually to free their shortcuts.
- D31 offers explicit Copy as table for rectangular TSV up to 64 KiB, 500 rows and 64 columns. It writes escaped table markup and plain text, and rejects formula-like cells. Source styling, formulas and RTF are outside this path. Native spreadsheet checks remain open.
- D33 suggests local views by kind or app. Preview before saving. Several views can match one clip without changing collections, pinning or sharing. Up to 16 local labels per item can be combined in searches such as `? label:work label:"field notes"`. Labels stay out of sync, backups and retention decisions.

## Remaining checks before a release

- Exercise foreground app exclusions, paste fallback, watcher failures and long sleep on physical machines.
- Use physical Android devices for provider expiry, partial imports, capture consent, pairing in both modes and revocation. Test offline recovery and interrupted enrollment with more than one peer.
- Review draft manifests and signatures against the intended download matrix when a release is requested.
- Resolve outstanding Rust license findings and review final packaged assets and notices.
- Measure image capture responsiveness and OCR retrieval on a larger labeled set, including unsupported languages, preview-only images, cancellation and deletion during recognition.
