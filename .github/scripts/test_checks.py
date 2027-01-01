import hashlib
import tempfile
import unittest
from pathlib import Path

import check_licenses as licenses
import verify_draft as draft


class Checks(unittest.TestCase):
    def test_license_drift(self):
        self.assertTrue(licenses.approved("MIT OR GPL-3.0"))
        self.assertFalse(licenses.approved("Apache-2.0 AND GPL-3.0"))
        self.assertFalse(licenses.approved(None))
        self.assertTrue(licenses.check({"x@2": "GPL-3.0"}, {"x@1": "GPL-3.0"}))
        self.assertTrue(licenses.check({"x@1": None}, {}))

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
