"""Unit tests for scripts/altstore.py.

Every .ipa here is a synthetic zip built in a temporary directory. Run from the repository
root with:

    python -I -m unittest discover -s scripts/tests
"""

from __future__ import annotations

import contextlib
import io
import json
import plistlib
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import altstore  # noqa: E402  (path set up above)

INFO = {
    "CFBundleDisplayName": "Lectica",
    "CFBundleIdentifier": "dk.lectica.app",
    "CFBundleShortVersionString": "1.2.3",
    "CFBundleVersion": "42",
    "MinimumOSVersion": "15.0",
}
URL = "https://example.invalid/lectica.ipa"


class AltStoreTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.tmp = Path(temporary.name)

    def ipa(self, info: dict | None = INFO, extra: dict[str, bytes] | None = None) -> Path:
        path = self.tmp / "app.ipa"
        with zipfile.ZipFile(path, "w") as archive:
            if info is not None:
                archive.writestr("Payload/Lectica.app/Info.plist", plistlib.dumps(info))
            archive.writestr("Payload/Lectica.app/lectica", b"\0" * 64)
            for name, data in (extra or {}).items():
                archive.writestr(name, data)
        return path

    def run_main(self, ipa: Path) -> tuple[int, str]:
        out = self.tmp / "altstore.json"
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            code = altstore.main(
                ["--ipa", str(ipa), "--download-url", URL, "--date", "2026-12-16T12:00:00Z",
                 "--out", str(out)]
            )
        return code, stderr.getvalue()

    def test_versions_come_from_the_ipa(self) -> None:
        ipa = self.ipa()
        code, _ = self.run_main(ipa)
        self.assertEqual(code, 0)
        document = json.loads((self.tmp / "altstore.json").read_text())
        app = document["apps"][0]
        self.assertEqual(app["bundleIdentifier"], "dk.lectica.app")
        self.assertEqual(app["appPermissions"], {})
        self.assertEqual(
            app["versions"],
            [
                {
                    "version": "1.2.3",
                    "buildVersion": "42",
                    "date": "2026-12-16T12:00:00Z",
                    "downloadURL": URL,
                    "size": ipa.stat().st_size,
                    "localizedDescription": "Nightly build.",
                    "minOSVersion": "15.0",
                }
            ],
        )
        for key in ("name", "developerName", "localizedDescription", "iconURL"):
            self.assertTrue(app[key], key)

    def test_usage_descriptions_are_declared(self) -> None:
        info = dict(INFO, NSCameraUsageDescription="Scan a QR code.", NSOtherKey="x")
        code, _ = self.run_main(self.ipa(info))
        self.assertEqual(code, 0)
        app = json.loads((self.tmp / "altstore.json").read_text())["apps"][0]
        self.assertEqual(
            app["appPermissions"], {"privacy": {"NSCameraUsageDescription": "Scan a QR code."}}
        )

    def test_missing_build_number_is_refused(self) -> None:
        info = {key: value for key, value in INFO.items() if key != "CFBundleVersion"}
        code, stderr = self.run_main(self.ipa(info))
        self.assertEqual(code, 1)
        self.assertIn("CFBundleVersion", stderr)
        self.assertFalse((self.tmp / "altstore.json").exists())

    def test_ipa_without_an_app_is_refused(self) -> None:
        code, stderr = self.run_main(self.ipa(None))
        self.assertEqual(code, 1)
        self.assertIn("found 0", stderr)

    def test_nested_plists_are_not_the_app(self) -> None:
        nested = {"Payload/Lectica.app/Frameworks/X.framework/Info.plist": plistlib.dumps({})}
        code, _ = self.run_main(self.ipa(extra=nested))
        self.assertEqual(code, 0)

    def test_not_a_zip_is_refused(self) -> None:
        path = self.tmp / "broken.ipa"
        path.write_bytes(b"not a zip")
        code, stderr = self.run_main(path)
        self.assertEqual(code, 1)
        self.assertIn("broken.ipa", stderr)


if __name__ == "__main__":
    unittest.main()
