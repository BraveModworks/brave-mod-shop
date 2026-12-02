"""New offline SDK formats cannot implicitly become catalog-approved."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from catalog_reference import CatalogRefusal, check_bundle_manifest, decode, validate_manifest


ROOT = Path(__file__).resolve().parents[2]
SDK = os.environ.get("BMS_SDK_INSPECTOR")


@unittest.skipUnless(SDK, "requires the built SDK inspector")
class HostPolicyCatalogTests(unittest.TestCase):
    def test_new_host_policy_bundles_are_not_catalog_eligible(self):
        allowed = [
            decode((ROOT / "sdk" / "examples" / name / "manifest.json").read_bytes())
            for name in ("compact-layout", "file-chooser")
        ]
        with tempfile.TemporaryDirectory(prefix="bms-host-policy-") as scratch:
            for name, magic in (("chrome-theme", b"BMSDEV04"),
                                ("chrome-commands", b"BMSDEV05"),
                                ("reading-sidebar", b"BMSDEV06")):
                with self.subTest(name=name):
                    source = ROOT / "sdk" / "examples" / name
                    output = Path(scratch) / (name + ".bmsdev")
                    subprocess.run([SDK, "pack", str(source), str(output)],
                                   check=True, capture_output=True, timeout=20)
                    raw = output.read_bytes()
                    self.assertTrue(raw.startswith(magic))
                    manifest = decode((source / "manifest.json").read_bytes())
                    with self.assertRaisesRegex(CatalogRefusal, "Unsupported mod kind"):
                        validate_manifest(manifest)
                    for older in allowed:
                        with self.assertRaisesRegex(CatalogRefusal, "Unsupported catalog package format"):
                            check_bundle_manifest(raw, older)
