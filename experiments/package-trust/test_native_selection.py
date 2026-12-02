"""Verify exact package selections using independent signed test repositories."""
import copy
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

from catalog_reference import canonical, sha
from test_catalog_reference import CatalogRepository
from native_package_fixture import pack_reviewed, publish_reviewed
from test_native_tuf import roles, republish_roles
from test_trust_reference import hashed_target

ROOT = Path(__file__).resolve().parents[2]
PROBE = os.environ.get("BMS_NATIVE_TUF_PROBE")
SDK = os.environ.get("BMS_SDK_INSPECTOR")


@unittest.skipUnless(PROBE and SDK, "requires native verifier and SDK")
class NativeSelectionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-native-selection-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.repo = CatalogRepository()
        self.cache = self.root / "cache"
        self.cache.mkdir()
        self.entry, self.package = self.fixture("compact-layout", "BMSDEV01")
        self.target = self.entry["packageTarget"]

    def fixture(self, name, kind):
        source = ROOT / "sdk" / "examples" / name
        output = self.root / (name + ".bmsdev")
        return pack_reviewed(SDK, source, output, kind)

    def publish(self, version=1, *, entries=None, package=None, revoked=()):
        self.selection = publish_reviewed(
            self.repo, self.entry, self.package if package is None else package,
            version, entries=entries, revoked=revoked)

    def invoke(self, mode="init", *, selection=True, success=True):
        fixture = {"root_hex": self.repo.pinned_root.hex(),
                   "files": {k: v.hex() for k, v in self.repo.fetcher.files.items()}}
        if selection:
            fixture["selection"] = self.selection
        result = subprocess.run([PROBE, mode, str(self.cache)],
                                input=json.dumps(fixture).encode(),
                                capture_output=True, timeout=45)
        if not success:
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(result.stdout, b"")
            return None
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        report = json.loads(result.stdout)
        self.assertFalse(report["activationAuthorized"])
        self.assertFalse((self.cache / "refresh.pending").exists())
        return report

    def test_exact_layout_retrieval_and_reopen(self):
        self.publish()
        manifest = self.entry["preview"]["manifest"]
        expected = {
            "id": manifest["id"], "version": manifest["version"],
            "sha256": sha(self.package), "bytes": len(self.package),
            "activationAuthorized": False,
        }
        self.assertEqual(self.invoke(), expected)
        self.assertEqual(self.invoke("open"), expected)

    def test_exact_chooser_retrieval(self):
        self.entry, self.package = self.fixture("file-chooser", "BMSDEV02")
        self.publish()
        report = self.invoke()
        self.assertEqual(report["sha256"], sha(self.package))

    def test_package_tampering_fails_closed_and_persists_revocations(self):
        self.publish()
        self.invoke()
        known = "b" * 64
        self.publish(2, revoked=(known,))
        path = hashed_target(self.target, self.package)
        self.repo.fetcher.files[path] = b"x" * len(self.package)
        self.invoke("open", success=False)
        self.assertFalse((self.cache / "refresh.pending").exists())
        self.publish(3)
        report = self.invoke("open", selection=False)
        self.assertEqual(report["revokedSha256"], [known])

    def test_revoked_package_never_requalifies_after_policy_omission(self):
        self.publish(revoked=(sha(self.package),))
        self.invoke(success=False)
        self.assertFalse((self.cache / "refresh.pending").exists())
        self.publish(2)
        self.invoke("open", success=False)

    def test_changed_index_requires_fresh_explicit_selection(self):
        self.publish()
        self.invoke()
        old = self.selection.copy()
        self.publish(2)
        current = self.selection.copy()
        self.selection = old
        self.invoke("open", success=False)
        self.selection = current
        self.assertEqual(self.invoke("open")["sha256"], sha(self.package))

    def test_signed_publisher_bytes_must_match_catalog(self):
        self.publish(package=b"y" * len(self.package))
        self.invoke(success=False)

    def test_broader_publisher_scope_is_refused(self):
        self.publish()
        payloads = roles(self.repo, 1)
        payloads["targets"].delegations.roles["publisher"].paths = ["mods/*"]
        republish_roles(self.repo, 1, payloads)
        self.invoke(success=False)

    def test_rollback_and_same_version_replacement(self):
        self.publish()
        self.invoke()
        manifest = self.entry["preview"]["manifest"]
        floor = {"id": manifest["id"], "version": "999.0.0",
                 "sha256": sha(self.package)}
        self.selection["installedFloor"] = floor
        self.invoke("open", success=False)
        floor["version"] = manifest["version"]
        floor["sha256"] = "b" * 64
        self.invoke("open", success=False)
        floor["sha256"] = sha(self.package)
        self.assertEqual(self.invoke("open")["sha256"], sha(self.package))

    def test_full_manifest_binding_not_only_identity(self):
        self.entry["preview"]["manifest"]["name"] = "Different reviewed name"
        self.entry["review"]["previewSha256"] = sha(canonical(self.entry["preview"]))
        self.publish()
        self.invoke(success=False)

    def test_invalid_review_and_duplicate_catalog_ids(self):
        for mutation in ("activation", "review", "capability", "duplicate"):
            with self.subTest(mutation=mutation):
                entry = copy.deepcopy(self.entry)
                if mutation == "activation":
                    entry["activationAuthorized"] = True
                elif mutation == "review":
                    entry["review"]["sourceReviewed"] = False
                elif mutation == "capability":
                    entry["review"]["approvedCapabilities"] = ["ui.command"]
                entries = [entry, entry] if mutation == "duplicate" else [entry]
                # Different exclusive cache for each independently signed case.
                self.cache = self.root / ("cache-" + mutation)
                self.cache.mkdir()
                self.repo = CatalogRepository()
                self.publish(entries=entries)
                self.invoke(success=False)

    def test_signed_native_policy_does_not_expand_catalog_allowlist(self):
        for name, kind in (("toolbar-spacing", "BMSDEV03"),
                           ("chrome-theme", "BMSDEV04"),
                           ("chrome-commands", "BMSDEV05"),
                           ("reading-sidebar", "BMSDEV06")):
            with self.subTest(kind=kind):
                self.entry, self.package = self.fixture(name, kind)
                self.cache = self.root / ("cache-" + kind)
                self.cache.mkdir()
                self.repo = CatalogRepository()
                self.publish()
                self.invoke(success=False)
