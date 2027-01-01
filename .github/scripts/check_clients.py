"""Check pnpm production and Android runtime license declarations after a build."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from xml.etree import ElementTree

from check_licenses import check, inventory

HERE = Path(__file__).resolve().parent
APP = HERE.parents[1] / "apps/desktop"
APACHE = {
    "Apache 2.0", "Apache License, Version 2.0",
    "The Apache Software License, Version 2.0", "The Apache License, Version 2.0",
}


def frontend():
    result = subprocess.check_output(
        [shutil.which("pnpm") or "pnpm", "licenses", "list", "--prod", "--json"], cwd=APP
    )
    return [
        dict(name=item["name"], version=v, license=item.get("license"))
        for items in json.loads(result).values() for item in items for v in item["versions"]
    ]


def pom_license(cache, coords, seen=frozenset()):
    if coords in seen or len(seen) >= 10 or len(coords) != 3 or not all(
        re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.+-]*", part) for part in coords
    ):
        return None
    files = list(cache.joinpath(*coords).glob("*/*.pom"))
    if len(files) != 1:
        return None
    root = ElementTree.parse(files[0])
    names = [el.text for el in root.findall("./{*}licenses/{*}license/{*}name")]
    if names:
        return " AND ".join("Apache-2.0" if n in APACHE else n or "UNKNOWN" for n in names)
    parent = tuple(root.findtext("./{*}parent/{*}" + k, "") for k in ("groupId", "artifactId", "version"))
    return pom_license(cache, parent, seen | {coords})


def android():
    gradle = Path(os.environ.get("GRADLE_USER_HOME", Path.home() / ".gradle"))
    cache = gradle / "caches/modules-2/files-2.1"
    cwd = APP / "src-tauri/gen/android"
    wrapper = [str(cwd / "gradlew.bat")] if os.name == "nt" else ["bash", "gradlew"]
    result = subprocess.check_output(
        wrapper + ["--offline", "--no-configuration-cache", "--init-script",
                   str(HERE / "android-modules.gradle"), ":app:reportCtModules"],
        cwd=cwd, text=True, encoding="utf8", errors="replace",
    )
    packages = []
    for line in result.splitlines():
        if line.startswith("CTMODULE "):
            group, artifact, version = line.split()[1].split(":")
            packages.append(dict(name=f"{group}:{artifact}", version=version,
                                 license=pom_license(cache, (group, artifact, version))))
    return packages


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("client", choices=["frontend", "android"])
    parser.add_argument("--strict", action="store_true")
    args = parser.parse_args()
    baseline = {}
    if args.client == "frontend":
        packages = frontend()
        if not args.strict:
            baseline = json.loads((HERE / "frontend-review-required.json").read_text())
    else:
        packages = android()
    if not packages:
        raise SystemExit("Empty dependency inventory")
    debt = inventory(packages)
    print(f"{len(packages)} {args.client} packages, {len(debt)} requiring review")
    changes = check(debt, baseline)
    for name, license_id in sorted(changes.items()):
        print(f"{name} requires license review ({license_id})")
    raise SystemExit(bool(changes))
