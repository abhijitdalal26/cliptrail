"""Flag new Rust license debt without silently approving existing obligations."""
import json
import re
import subprocess
import sys
from pathlib import Path

BASELINE = Path(__file__).with_name("license-review-required.json")
ALLOWED = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSD-1-Clause", "0BSD"}


def approved(expression):
    """Accept a choice only if all terms in that choice are permitted."""
    if not expression:
        return False
    # Cargo historically accepted a slash between two alternative identifiers.
    if "/" in expression:
        if not re.fullmatch(r"[A-Za-z0-9.-]+\s*/\s*[A-Za-z0-9.-]+", expression):
            return False
        expression = expression.replace("/", " OR ")
    tokens = expression.replace("(", " ( ").replace(")", " ) ").split()
    if len(tokens) > 128:
        return False
    pos = 0

    def take(token):
        nonlocal pos
        if pos < len(tokens) and tokens[pos] == token:
            pos += 1
            return True
        return False

    def term():
        nonlocal pos
        if take("("):
            result = choice()
            if not take(")"):
                raise ValueError
            return result
        if pos >= len(tokens) or tokens[pos] in ("AND", "OR", "WITH", ")"):
            raise ValueError
        name = tokens[pos]
        pos += 1
        if not re.fullmatch(r"[A-Za-z0-9.-]+", name):
            raise ValueError
        if take("WITH"):
            if pos >= len(tokens) or tokens[pos] in ("AND", "OR", "WITH") or not re.fullmatch(r"[A-Za-z0-9.-]+", tokens[pos]):
                raise ValueError
            pos += 1
            return False
        return name in ALLOWED

    def conjunction():
        result = term()
        while take("AND"):
            result &= term()
        return result

    def choice():
        result = conjunction()
        while take("OR"):
            result |= conjunction()
        return result

    try:
        return choice() and pos == len(tokens)
    except ValueError:
        return False


def inventory(packages):
    declarations = {}
    for package in packages:
        key = package["name"] + "@" + package["version"]
        license_id = package.get("license")
        if key in declarations and declarations[key] != license_id:
            raise ValueError(f"Conflicting license declarations for {key}")
        declarations[key] = license_id
    return {k: v for k, v in declarations.items() if not approved(v)}


def check(current, baseline):
    return {key: value for key, value in current.items()
            if key not in baseline or value != baseline[key]}


if __name__ == "__main__":
    data = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1"]))
    debt = inventory(data["packages"])
    print(f"{len(data['packages'])} Rust packages, {len(debt)} requiring review")
    changes = check(debt, {} if "--strict" in sys.argv else json.loads(BASELINE.read_text()))
    for name, license_id in sorted(changes.items()):
        print(f"{name} requires license review ({license_id})")
    sys.exit(bool(changes))
