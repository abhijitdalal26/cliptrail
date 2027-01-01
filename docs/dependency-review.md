# Rust dependency review

## Current remediation

The standard library now supplies both hash table implementations through
private adapters. A patched dirs-sys uses Option equality for XDG lookups.
These changes remove both upstream foldhash packages and option-ext.
The Linux tray now resolves dynamic symbols via the existing MIT-licensed
dlopen2 library. The lockfile selects flate2 1.1.9 with miniz_oxide and system-deps 6.0.4
for GTK build scripts. This removes the unused zlib-rs edge and target-lexicon.
The private clipd-css-number adapter replaces upstream dtoa-short with
the existing Ryū formatter. It emits round-trip decimals, so the number of
digits can differ from the previous formatter. cssparser retains control of
integer versus decimal token type. The full metadata check now flags 28 packages. No exceptions were granted.
Run `python -B .github/scripts/check_licenses.py --strict` for the outstanding
list. CI also checks that a resolved entry cannot quietly return.

## Client dependencies

The desktop client now uses system fonts and MIT Tabler icons in place of the
two bundled OFL fonts and ISC Lucide. All ten locally resolved production npm
package versions pass the strict inventory. Counts can differ with pnpm layout.
The debug Android runtime resolves 83 Maven modules with Apache 2.0
declarations, including two inherited from parent POMs. These figures cover
declarations only. They exclude test frameworks, the build toolchain,
standalone site assets and undeclared components inside bundled files.

CI checks these graphs after dependency installation. Run
`python -B .github/scripts/check_clients.py frontend --strict` and
`python -B .github/scripts/check_clients.py android --strict` locally.
Missing Android declarations and ambiguous POMs fail the check.

## Scope

At commit `ca00837`, Cargo metadata listed 645 packages. The 35 package
versions below fell outside the project's MIT, Apache-2.0 and BSD policy.
This is a historical inventory, not a list of approvals. Recheck the current
lockfile after any change. No license can be inferred from a parent crate.

I compared the resolved package manifests with the files in each downloaded
crate. The evidence is the crate's `LICENSE` unless the table names another
file. The final column identifies what has to change before removing each
group from the dependency graph.

| Package versions | Declared license | Evidence and remediation |
| --- | --- | --- |
| `cssparser@0.37.0`, `cssparser-macros@0.7.1`, `dtoa-short@0.3.5`, `selectors@0.38.0` | MPL-2.0 | See the header in `selectors/lib.rs`. Both `tauri-utils` and `wry` bring in `dom_query`. Replace the CSS and selector parser path in both consumers and test HTML injection, CSP and asset loading. |
| `foldhash@0.1.5` | Zlib | Linux Wayland capture uses `wl-clipboard-rs → tree_magic_mini → petgraph → hashbrown@0.15.5`. Replace the default hasher in that path and test MIME selection. |
| `foldhash@0.2.0` | Zlib | Change `hashbrown@0.17.1` default-hasher users, `serde_json` with preserve_order, and the direct use in `dom_query`. Test ordered serialization, SQLite caching and desktop HTML processing. |
| `icu_collections@2.4.0`, `icu_locale_core@2.4.0`, `icu_normalizer@2.4.0`, `icu_normalizer_data@2.4.0`, `icu_properties@2.4.0`, `icu_properties_data@2.4.0`, `icu_provider@2.4.0` | Unicode-3.0 | Replace both `url → idna → idna_adapter`'s ICU backend and `tauri-utils → urlpattern`'s independent dependency on ICU properties. Test internationalized URLs and origin matching on each target. |
| `litemap@0.8.3`, `potential_utf@0.1.6`, `tinystr@0.8.5`, `writeable@0.6.4`, `yoke@0.8.4`, `yoke-derive@0.8.4`, `zerofrom@0.1.8`, `zerofrom-derive@0.1.8`, `zerotrie@0.2.5`, `zerovec@0.11.9`, `zerovec-derive@0.11.7` | Unicode-3.0 | These support the two ICU paths above. Verify their removal together after replacing those backends. |
| `libloading@0.7.4` | ISC | Linux `tray-icon → libappindicator → libappindicator-sys` loads native libraries. Replace its loader or tray backend and test both tray startup and shutdown. |
| `option-ext@0.2.0` | MPL-2.0 | See `LICENSE.txt`. Both `dirs@6.0.0` and `dirs@7.0.0` resolve `dirs-sys@0.5.0`. Replace the option helper in the shared implementation and verify existing data directories are unchanged. |
| `ring@0.17.14`, `rustls-webpki@0.103.16`, `untrusted@0.9.0` | Apache-2.0 AND ISC for ring, ISC for the others | See also `ring/LICENSE-BoringSSL`, `ring/LICENSE-other-bits` and `untrusted/LICENSE.txt`. Replacing the ring provider alone leaves the certificate verifier. Review TLS across sync, HTTP, WebSocket and updater consumers. Test rejection of invalid certificates as well as successful connections. |
| `webpki-roots@1.0.11`, `webpki-root-certs@1.0.11` | CDLA-Permissive-2.0 | The former provides the explicit sync trust anchors in `relay_link.rs`. The latter comes from `reqwest → rustls-platform-verifier` on wasm32 only. Use a verified platform trust path for each supported target, including Android, and check the separate wasm edge. |
| `sqlite3mc-src@206.1.0+sqlite3mc-2.6.1-sqlite-3.54.0` | MIT AND CC0-1.0 AND Unlicense AND (CC0-1.0 OR Apache-2.0) | The crate README describes additional licenses inside the C amalgamation. The patched `libsqlite3-sys` compiles it into the product. Replace the affected source components or migrate to a compliant encrypted engine. Test old encrypted profiles, wrong keys and interrupted migration. |
| `target-lexicon@0.12.16` | Apache-2.0 WITH LLVM-exception | Linux GTK build scripts use `system-deps → cfg-expr` with target support. Replace that target resolver and test cross compilation. The exact expression differs from plain Apache-2.0. |
| `unicode-ident@1.0.27` | (MIT OR Apache-2.0) AND Unicode-3.0 | See `LICENSE-MIT`, `LICENSE-APACHE` and `LICENSE-UNICODE`. The Unicode term applies to both alternatives. Replace the identifier tables in the macro stack including `syn` and `proc-macro2`, and check `wasm-bindgen-shared` separately. Test non-ASCII identifiers. |
| `zlib-rs@0.6.8` | Zlib | Optional `flate2` dependency. The default Rust backend selected `miniz_oxide`. Keep the active backend and use a compatible manifest without the unused edge to remove this entry from metadata. |

## Reproducing the distinction between metadata and builds

Run these commands at the repository root. Use the package's `manifest_path`
from the JSON to locate its evidence. Repeat the inverse tree for each package
and target of interest.

```sh
cargo metadata --locked --format-version 1
cargo tree --workspace --locked --target all --prefix none --format '{p}'
cargo tree --workspace --locked --target x86_64-unknown-linux-gnu -i foldhash@0.1.5
```

The baseline workspace trees included build and test dependencies. They
contained 30 of the 35 findings for each of `x86_64-pc-windows-msvc`,
`aarch64-linux-android` and `aarch64-apple-darwin`. The
`x86_64-unknown-linux-gnu` tree added three more, namely `foldhash@0.1.5`,
`libloading@0.7.4` and `target-lexicon@0.12.16`. The all-target tree also
included the wasm32 certificate bundle. Only `zlib-rs` was absent from that
tree despite appearing in metadata. These are dependency graphs. They do
not prove which code a particular executable contains.
