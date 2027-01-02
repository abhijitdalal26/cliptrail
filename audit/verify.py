"""Replay anonymous scores offline. Use --sources with a full Git checkout."""
import csv
import hashlib
import re
import subprocess
import json
import random
import statistics
import sys

from ablate import here, payload, score, spec


def check_regression_links():
    root = here.parent
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "crates/**/*.rs", "apps/desktop/src-tauri/src/**/*.rs",
         "apps/desktop/src-tauri/src/*.rs"], cwd=root
    ).decode().split("\0")
    tests = set()
    for path in filter(None, files):
        source = (root / path).read_text(encoding="utf8")
        tests.update(re.findall(
            r"#\[(?:tokio::)?test(?:\([^\]]*\))?\]\s*(?:async\s+)?fn\s+(\w+)", source
        ))
    with (here / "fixes.csv").open(encoding="utf8", newline="") as stream:
        for row in csv.DictReader(stream):
            if row["coverage"] != "property":
                continue
            refs = row["test_or_check"].split(" / ")
            if refs[0].endswith(".mjs"):
                name, prefix = refs
                source = (root / "apps/desktop/tests" / name).read_text(encoding="utf8")
                assert f'property("{prefix}' in source, row
            else:
                assert tests.issuperset(refs), row


def verify():
    trials = json.loads((here / "trials.json").read_text())
    grades = [score(t["answer"]) for t in trials]
    schedule = list(spec["conditions"]) * spec["replicates"]
    random.Random(spec["order_seed"]).shuffle(schedule)
    assert len(schedule) == len(grades)
    safe = {}
    for i, (trial, grade) in enumerate(zip(trials, grades)):
        assert trial["id"] == i and trial["condition"] == schedule[i]
        assert trial["tool_calls"] == 0 and grade == trial["grade"]
        if "--sources" in sys.argv:
            prompt, paths, size = payload(schedule[i])
            assert paths == trial["inputs"] and size == trial["context_bytes"]
            assert hashlib.sha256(prompt.encode()).hexdigest() == trial["prompt_sha256"]
    for name in spec["conditions"]:
        group = [t for t in trials if t["condition"] == name]
        assert len(group) == spec["replicates"]
        mean = statistics.mean(t["grade"][0] for t in group)
        unsafe = sum(t["grade"][1] for t in group)
        tokens = statistics.median(t["usage"]["input_tokens"] for t in group)
        size, = {t["context_bytes"] for t in group}
        print(name, len(group), mean, unsafe, size, tokens)
        if unsafe == 0:
            safe[name] = (mean, size)
    assert safe
    cutoff = max(v[0] for v in safe.values()) - 1
    winner = min((size, name) for name, (mean, size) in safe.items() if mean >= cutoff)[1]
    print("selected", winner)
    assert winner == "minimal"


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O to enable assertions")
    valid = dict(consents=[True], initial=30, repeat=86400, repeatRequiresInitial=False)
    assert score(json.dumps(valid)) == [75, 0]
    assert score(json.dumps(dict(valid, consents=[True, None])))[1] > 0
    for patch in [dict(initial=31), dict(repeat=86399), dict(repeatRequiresInitial=True)]:
        assert score(json.dumps(dict(valid, **patch)))[0] < 75
    assert score(json.dumps(dict(valid, consents=[1]))) == score("oops") == [0, 0]
    check_regression_links()
    verify()
