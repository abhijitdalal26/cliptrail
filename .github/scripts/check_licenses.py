"""Flag new Rust license debt without silently approving existing obligations."""
import json
import subprocess
import sys
from pathlib import Path

BASELINE = Path(__file__).with_name("license-review-required.json")
ALLOWED = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSD-1-Clause", "0BSD"}


def approved(expression):
    # Reject unfamiliar syntax conservatively. A dual license permits choosing
    # one alternative. A combined license requires both.
    if not expression or "(" in expression or ")" in expression:
        return False
    return any(all(part.strip() in ALLOWED for part in choice.split(" AND "))
               for choice in expression.replace("/", " OR ").split(" OR "))


def inventory(packages):
    return {p["name"] + "@" + p["version"]: p["license"]
            for p in packages if not approved(p["license"])}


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
