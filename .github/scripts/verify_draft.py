"""Check downloaded draft assets locally. Never modifies the GitHub release."""
import hashlib
import json
import sys
from pathlib import Path

TARGETS = ["x86_64-pc-windows-msvc.zip", "x86_64-unknown-linux-gnu.tar.gz",
           "aarch64-unknown-linux-gnu.tar.gz"]


def required(tag):
    return [f"clipd-{tag}-{t}" for t in TARGETS] + [f"ClipTrail_{tag.removeprefix('v')}_android-arm64.apk"]


def verify(root, tag):
    version = tag.removeprefix("v")
    update = json.loads((root / "latest.json").read_bytes())
    if update["version"].removeprefix("v") != version:
        raise ValueError("Updater version differs from tag")
    for name in required(tag):
        fields = (root / (name + ".sha256")).read_text().split()
        with (root / name).open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        if fields != [digest, name]:
            raise ValueError(f"Incorrect checksum for {name}")
    names = [p.name for p in root.iterdir() if p.is_file() and p.stat().st_size]
    for ext in ["-setup.exe", ".msi", ".AppImage", ".deb", ".dmg"]:
        if not any(name.endswith(ext) and version in name for name in names):
            raise ValueError(f"Missing installer for {version} {ext}")


if __name__ == "__main__":
    verify(Path(sys.argv[1]), sys.argv[2])
