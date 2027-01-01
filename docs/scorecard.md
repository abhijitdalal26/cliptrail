# Local reliability scorecard

Use disposable profiles on isolated machines with no personal clipboard or accounts. Keep the commit, OS, compositor, CPU, memory and power mode in a separate local lab record. Run one machine per file. Use the same fixture sequence for each comparison. No trial data is uploaded.

| Task | Start | Stop |
| --- | --- | --- |
| capture | Copy the next numbered synthetic paragraph in the editor | Exactly one matching item appears in the dashboard |
| paste | Choose that item in the picker | The same paragraph appears at the caret in a second editor |
| reconnect | Restore the LAN after copying one new note offline | Exactly one note arrives on the paired device |
| wake | After eight hours asleep, change Wi-Fi, resume and copy one note | Exactly one note arrives on the other device |

Use 20 repetitions per task. Mark a miss for a duplicate, wrong content or no result after 30 seconds. Record zero latency for misses. Report battery saver separately. Measure idle CPU as the process average over the previous minute and resident memory at completion. For unsupported cases leave the task absent. Record degraded functionality separately. A successful automated build cannot establish any of these measurements.

Save CSV with the exact header below. Use windows, macos, x11, wayland or android and a hardware class of low, mid or high for up to 8, up to 16 or over 16 GiB of RAM. Never include text from the clipboard, paths, device names or identifiers.

```csv
platform,hardware,task,latency_ms,missed,idle_cpu_pct,rss_mib
```

Run `Get-Content trials.csv | python -B tools/scorecard.py` in PowerShell. Median and nearest-rank p95 exclude misses. Inspect missed counts first. All five platforms remain unmeasured for this protocol. Run `python -B -m unittest discover -s tools -p test_scorecard.py` to check the summarizer.
