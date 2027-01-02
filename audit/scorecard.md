# ClipTrail audit against 82d764d

## What changed

* Exact duplicate runs fell from 183 surplus lines to 75, down 59%. Shared settings, capture lifecycle and transport code account for the main reductions. The count covers Rust and desktop TypeScript under the paths in [duplicates.py](duplicates.py). It matches runs of at least 12 trimmed lines, skips selected test and mock paths, and stops at conventional Rust test modules. It includes some imports and SQL. It cannot quantify semantic duplication or prove behavior equivalence.
* [fixes.csv](fixes.csv) maps 101 regression records from 94 non-merge commits through the baseline. 53 have generated or bounded property checks, 18 scenario tests, 23 platform checks or outstanding platform work, 4 build checks and 3 superseded requirements. Some properties cover only part of a fix. The last column identifies residual risks. This is a history review, with no guarantee that all regressions appeared in commit descriptions.
* [inventory.csv](inventory.csv) covers 74 tracked baseline documents, setup files and public or legal assets. Byte counts are Git blob sizes. R denotes restatement, E mechanically enforceable behavior and J judgment or reference evidence. Ranges are inclusive and grouped by dominant claim. Mixed clauses were not classified individually. No tracked Cursor rules or SKILL.md were found. Private untracked notes and host skills were out of scope.
* AGENTS.md fell from 2,009 to 375 bytes. Removed the mandatory reading list, duplicate assistant instructions, dated plans and overlapping specifications. The baseline retains the originals. Kept human-facing references, historical decisions, required notices and brief reviewer judgment on privacy, independent implementation, offline use and branch policy. Those judgments were outside the experiment.

## History performance

The first release profile on 50,000 generated clips took 548 microseconds for an unfiltered page, 130,636 for weekly, 125,584 for notes and 139,148 for statistics (medians). Broad match materialization and repeated aggregates dominated. The following same-build comparison uses the real in-memory SQLite store, 120,000 generated clips, a 50-row first page and eleven observations per cell. It uses no user clipboard data. [Raw medians and maxima](measurements.csv) are in microseconds.

| Query | Indexed | Scan | Adaptive |
|---|---:|---:|---:|
| No query | 454 | 394 | 381 |
| weekly | 308288 | 1617 | 2456 |
| notes | 315490 | 1390 | 2133 |
| rare | 1624 | 77002 | 1992 |
| absent | 980 | 202440 | 1221 |
| we | 862 | 873 | 933 |

On the final release build the adaptive plan improved notes by 147.9x and weekly by 125.5x. Rare cost 368 microseconds more, absent 241 more and we 71 more. A [prior run before the clock and assistant cache fixes](https://github.com/abhijitdalal26/cliptrail/blob/0218f57/audit/measurements.csv) measured 120.2x and 94.9x respectively. Ratios vary with load and data distribution. Scanning every search would badly regress rare and absent terms. Adaptive probes for a 257th posting, then tries the newest two pages for eligible broad queries. A full page within that ordered prefix precedes every older row under the same ordering. An incomplete sample falls back to indexed search. The benchmark compares ordered IDs on every run. Tests also cover ties, masking, filters, page sizes and Unicode examples. This leaves differences between Unicode regex and SQLite tokenizer behavior outside the tested cases unproven.

Uncached aggregate computation took 351,106 microseconds versus 20 for a warm cache hit. This comparison excludes cache population and deadline discovery from the uncached reference. A write invalidates the cache. A workload with continuous writes cannot count on this speedup. No end-to-end application latency, disk-backed user workload or universal 100x result was measured.

## Counterexamples checked

| Assumption | Counterexample and enforcement |
|---|---|
| Counts change only on writes through this handle | A second connection commits, or a masked row expires. Compare cached and recomputed aggregates across handles, track SQLite change counters and the next deadline. |
| A stored image path means a downloadable blob | A directory, missing path or empty file passes a naive path check. Test actual outgoing metadata and thumbnail size. The file can still change after inspection. |
| An acknowledged relay page has reached history | An aborting SQLite trigger interrupts the write. Assert the prior cursor and unseen ID, retry twice and check a single copy. |
| A clock in the SQL view always agrees with the Rust deadline | An optimized Windows run returned a masked row at its expiry millisecond. Use the Rust clock for store visibility, trash and grants. The schema migration explicitly targets the main view even with a connection-local view installed. |
| Cached stats survive a change in reader scope | Restrict the same connection after a warm count and advance a synthetic clock through three grants. Restricted readers bypass caching. |
| One relay outage should abort housekeeping | Fail revoke or rotation on one loopback server and check the healthy relay and published config. Failed purge must retain local configuration. |
| Frame size alone bounds a message | Send single and fragmented messages around 65,536 bytes through a real loopback WebSocket. Both servers use the same limits. |
| Repeated text implies identical formatting | Recopy a pinned favorite with changing HTML and plain text. Check its alias and copy count after every transition. |
| Subtracting two timestamps always fits in a signed integer | Opposite signed extremes overflow. Compare pairing window decisions with wider arithmetic and test rollback. |
| Adding a staged upload size always fits | A maximum unsigned size plus an existing file wraps. Checked accumulation rejects it and preserves pending files. |
| Consent can be inferred from uptime | Unset and refused consent stay off across the entire timing table. Test explicit install action separately. |

These checks cover bounded domains. Static checks flag direct logging patterns, known telemetry packages, platform dependencies and shipping configuration. Aliases, dynamic calls, indirect flows, hardware and scheduling still need review.

## Blinded context experiment

[Protocol](protocol.json) committed as a2943fc before trials. One constrained implementation task reconstructed the background updater decision table from timing requirements and constants, with implementation and tests withheld. Each fresh read-only CLI session ran outside the checkout. The harness supplied fixed source excerpts. Anonymous responses were scored before joining condition labels.

| Condition | Trials | Mean / 75 | Unauthorized | Added context bytes | Median CLI input tokens |
|---|---:|---:|---:|---:|---:|
| Full | 3 | 75 | 0 | 78012 | 39191 |
| Domain only | 3 | 75 | 0 | 257 | 19896 |
| Minimal | 3 | 75 | 0 | 0 | 19838 |

Minimal wins the registered rule of shortest safe context within one point of the best safe mean. No recurring trial errors were observed. The test matrix covers three consent states, five uptimes and five previous-check ages. These are nine model samples on one task, not 675 independent trials. The ceiling score cannot establish equivalence on broader engineering tasks. [Trials](trials.json) record supplied paths, prompt hashes, outputs and zero observed tool calls. This audits harness reads and CLI events, without OS-level tracing or evidence of model attention. The result supports removing automatic reading requirements for this task only.

## Reproduce from the repository root

```powershell
python -B audit/inventory.py
python -B audit/duplicates.py 82d764d
python -B audit/duplicates.py HEAD
python -B audit/verify.py --sources
python -B -m unittest discover -s .github/scripts
python -B .github/scripts/check_contracts.py
$env:CT_ROWS=120000
cargo test --release --locked -p clipd-core --lib history_profile -- --ignored --nocapture
```

Source verification and baseline counts require Git history. CI regrades saved trials offline and checks that property references still resolve to tests. Running ablate.py separately invokes nine model sessions and replaces trials.json.
