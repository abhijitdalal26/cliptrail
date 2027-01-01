import hashlib
import tempfile
import unittest
from pathlib import Path

import check_licenses as licenses
from check_clients import pom_license
import verify_draft as draft


class Checks(unittest.TestCase):
    def test_license_drift(self):
        self.assertTrue(licenses.approved("MIT OR GPL-3.0"))
        self.assertFalse(licenses.approved("Apache-2.0 AND GPL-3.0"))
        self.assertFalse(licenses.approved(None))
        self.assertTrue(licenses.check({"x@2": "GPL-3.0"}, {"x@1": "GPL-3.0"}))
        self.assertTrue(licenses.check({"x@1": None}, {}))

    def test_spdx_groups_and_exceptions(self):
        self.assertTrue(licenses.approved("(MIT OR Apache-2.0) AND BSD-3-Clause"))
        self.assertTrue(licenses.approved("Apache-2.0/MIT"))
        self.assertTrue(licenses.approved("Apache-2.0 WITH LLVM-exception OR MIT"))
        for expression in (
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            "Apache-2.0 WITH LLVM-exception",
            "MIT AND CC0-1.0 AND Unlicense AND (CC0-1.0 OR Apache-2.0)",
            "MIT OR (",
            "MIT OR",
            "MIT OR unknown/term",
            "MIT AND (Apache-2.0 OR ISC",
        ):
            self.assertFalse(licenses.approved(expression), expression)

    def test_missing_or_ambiguous_metadata(self):
        with self.assertRaises(ValueError):
            licenses.inventory([
                {"name": "example", "version": "1", "license": "MIT"},
                {"name": "example", "version": "1", "license": "MPL-2.0"},
            ])

    def test_android_parent_licenses_and_missing_data(self):
        with tempfile.TemporaryDirectory() as folder:
            cache = Path(folder)
            coords = ("demo", "child", "1")
            self.assertIsNone(pom_license(cache, coords))
            parent = "<parent><groupId>demo</groupId><artifactId>base</artifactId><version>1</version></parent>"
            child = cache.joinpath(*coords, "hash")
            child.mkdir(parents=True)
            (child / "child.pom").write_text(f"<project>{parent}</project>")
            base = cache / "demo/base/1/hash"
            base.mkdir(parents=True)
            pom = base / "base.pom"
            pom.write_text(f"<project>{parent}</project>")
            self.assertIsNone(pom_license(cache, coords))
            for label, expected in [("Apache 2.0", "Apache-2.0"), ("MPL-2.0", "MPL-2.0")]:
                pom.write_text(f'<project xmlns="urn:pom"><licenses><license><name>{label}</name></license></licenses></project>')
                self.assertEqual(pom_license(cache, coords), expected)
            self.assertIsNone(pom_license(cache, ("..", "child", "1")))

    def test_draft(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            tag = "v1.2.3"
            for ext in ["-setup.exe", ".msi", ".AppImage", ".deb", ".dmg"]:
                (root / ("ClipTrail_1.2.3" + ext)).write_bytes(b"fixture")
            for name in draft.required(tag):
                (root / name).write_bytes(b"fixture")
                digest = hashlib.sha256(b"fixture").hexdigest()
                (root / (name + ".sha256")).write_text(digest + "  " + name)
            latest = root / "latest.json"
            latest.write_text('{"version":"1.2.3"}')
            draft.verify(root, tag)
            latest.write_text('{"version":"2.0.0"}')
            with self.assertRaises(ValueError):
                draft.verify(root, tag)
            latest.write_text('{"version":"1.2.3"}')
            next(root.glob("*.zip.sha256")).unlink()
            with self.assertRaises(FileNotFoundError):
                draft.verify(root, tag)
