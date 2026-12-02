"""Discover and update findings from independent signed test repositories."""
import copy
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from catalog_reference import CATALOG_TARGET, canonical, sha
from native_package_fixture import pack_reviewed, publish_reviewed
from test_catalog_reference import CatalogRepository
from test_native_tuf import republish_roles, roles
from test_trust_reference import hashed_target

ROOT = Path(__file__).resolve().parents[2]
PROBE = os.environ.get("BMS_NATIVE_TUF_PROBE")
SDK = os.environ.get("BMS_SDK_INSPECTOR")


@unittest.skipUnless(PROBE and SDK, "requires native verifier and SDK")
class NativeCatalogTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="bms-native-catalog-")
        self.addCleanup(scratch.cleanup)
        folder = Path(scratch.name).resolve()
        self.cache = folder / "cache"
        self.cache.mkdir()
        self.repo = CatalogRepository()
        self.entry, self.package = pack_reviewed(
            SDK, ROOT / "sdk" / "examples" / "compact-layout", folder / "fixture.bmsdev", "BMSDEV01"
        )
        self.id = self.entry["preview"]["manifest"]["id"]

    def publish(self, version=1, *, entry=None, package=None, revoked=()):
        return publish_reviewed(
            self.repo, self.entry if entry is None else entry,
            self.package if package is None else package, version, revoked=revoked,
        )

    def browse(self, mode="init", *, refresh=True, installed=None, brave=None, success=True):
        fixture = {
            "root_hex": self.repo.pinned_root.hex(),
            "files": {k: v.hex() for k, v in self.repo.fetcher.files.items()} if refresh else {},
            "catalog_operation": {
                "refresh": refresh, "installed": installed or [], "braveBuild": brave,
            },
        }
        proc = subprocess.run(
            [PROBE, mode, str(self.cache)], input=json.dumps(fixture).encode(),
            capture_output=True, timeout=45,
        )
        if not success:
            self.assertNotEqual(proc.returncode, 0)
            self.assertEqual(proc.stdout, b"")
            return proc.stderr.decode(errors="replace")
        self.assertEqual(proc.returncode, 0, proc.stderr.decode(errors="replace"))
        return json.loads(proc.stdout)

    def installed(self, *, version="0.0.1", sha256=None):
        return {
            "id": self.id, "version": version, "sha256": sha256 or ("d" * 64),
            "grantedCapabilities": ["ui.layout.tabs"],
        }

    @staticmethod
    def rebind(entry):
        review, preview = entry["review"], entry["preview"]
        review["previewSha256"] = sha(canonical(preview))
        review["listingSha256"] = sha(canonical(preview["listing"]))

    def test_projected_claims_and_distinct_review_survive_offline_restart(self):
        build = "158.1.100.59"
        self.entry["preview"]["listing"]["compatibility"]["testedBraveBuilds"] = [build]
        self.entry["preview"]["listing"]["description"] = "Plain text <em>only</em>."
        self.rebind(self.entry)
        selection = self.publish()
        initial = self.browse(installed=[self.installed()], brave=build)
        self.assertEqual(initial["view"]["status"]["kind"], "fresh")
        snapshot = initial["view"]["snapshot"]
        self.assertEqual(snapshot["indexSha256"], selection["indexSha256"])
        self.assertEqual(snapshot["signature"], "authenticated-test-index")
        self.assertTrue(snapshot["lastSyncedAt"].endswith("Z"))
        [entry] = snapshot["entries"]
        self.assertEqual(entry["listing"]["description"], "Plain text <em>only</em>.")
        self.assertEqual(entry["listing"]["compatibility"]["testedBraveBuilds"], [build])
        self.assertNotIn("documentationPath", entry["listing"])
        self.assertEqual(entry["review"], {
            "reviewedPublisherId": self.entry["review"]["publisherId"],
            "approvedCapabilities": ["settings.local", "ui.layout.tabs"],
            "compatibility": "unverified",
            "revoked": False,
        })
        self.assertEqual(initial["updates"][0]["finding"], {
            "kind": "needs-decision",
            "detectedBraveBuild": build,
            "newCapabilities": ["settings.local"],
        })
        self.assertEqual(self.browse("open", refresh=False, installed=[self.installed()],
                                     brave=build), initial)

    def test_signed_but_invalid_listing_cannot_replace_reviewed_snapshot(self):
        self.publish()
        first = self.browse()["view"]["snapshot"]
        bad = copy.deepcopy(self.entry)
        bad["preview"]["listing"]["summary"] = "\u202ereversed"
        self.rebind(bad)
        self.publish(2, entry=bad)
        failed = self.browse("open", installed=[self.installed()])
        self.assertEqual(failed["view"]["status"]["kind"], "stale")
        self.assertEqual(failed["view"]["snapshot"], first)
        self.assertIsNone(failed["updates"])
        self.assertEqual(self.browse("open", refresh=False)["view"]["status"]["kind"], "stale")
        self.publish(3)
        self.assertEqual(self.browse("open")["view"]["snapshot"]["revision"], 3)

    def test_missing_or_mismatched_package_binding_refuses_new_projection(self):
        self.publish(package=b"X" * len(self.package))
        stderr = self.browse(success=False)
        self.assertIn("publisher scope or package metadata mismatch", stderr)
        self.assertEqual(self.browse("open", refresh=False)["view"]["status"]["kind"], "unavailable")

    def test_tampered_index_retains_only_stale_snapshot_and_learns_revocation(self):
        self.publish()
        self.browse()
        selection = self.publish(2, revoked=(sha(self.package),))
        payload = canonical({
            "schemaVersion": 1, "kind": "offline-test-catalog",
            "revision": 2, "entries": [self.entry],
        })
        self.assertEqual(selection["indexSha256"], sha(payload))
        self.repo.fetcher.files[hashed_target(CATALOG_TARGET, payload)] = b"x" * len(payload)
        tampered = self.browse("open", installed=[self.installed()])
        self.assertEqual(tampered["view"]["status"]["kind"], "stale")
        self.assertEqual(tampered["view"]["snapshot"]["revision"], 1)
        self.assertIsNone(tampered["updates"])
        self.assertTrue(tampered["view"]["snapshot"]["entries"][0]["review"]["revoked"])
        self.assertTrue(self.browse("open", refresh=False)["view"]["snapshot"]
                        ["entries"][0]["review"]["revoked"])

    def test_replayed_and_expired_metadata_are_stale_in_running_verifier(self):
        self.publish()
        older = dict(self.repo.fetcher.files)
        self.browse()
        self.publish(2)
        self.browse("open")
        # Save the checkpoint for a separate repository refresh attempt.
        cache = self.cache
        replay_cache = cache.parent / "replay"
        shutil.copytree(cache, replay_cache)
        self.cache = replay_cache
        current = dict(self.repo.fetcher.files)
        self.repo.fetcher.files = older
        self.assertEqual(self.browse("open")["view"]["status"]["kind"], "stale")
        self.assertTrue((replay_cache / "refresh.pending").exists())
        self.cache = cache
        self.repo.fetcher.files = current
        self.publish(3)
        republish_roles(self.repo, 3, roles(self.repo, 3), expired="timestamp")
        expired = self.browse("open", installed=[self.installed()])
        self.assertEqual(expired["view"]["status"]["kind"], "stale")
        self.assertIsNone(expired["updates"])
        self.assertTrue((cache / "refresh.pending").exists())

    def test_update_refusals_and_sticky_revocations(self):
        self.publish()
        downgrade = self.browse(installed=[self.installed(version="1.0.0")])["updates"]
        self.assertEqual(downgrade[0]["finding"]["kind"], "downgrade-refused")
        equal = self.browse("open", refresh=False, installed=[self.installed(version="0.1.0")])
        self.assertEqual(equal["updates"][0]["finding"]["kind"], "same-version-replacement-refused")
        match = self.browse("open", refresh=False, installed=[
            self.installed(version="0.1.0", sha256=sha(self.package)),
        ])
        self.assertEqual(match["updates"], [])

        self.publish(2, revoked=(sha(self.package),))
        revoked = self.browse("open", installed=[self.installed()])
        self.assertEqual(revoked["updates"][0]["finding"]["kind"], "candidate-revoked")
        self.publish(3)
        retired = self.browse("open", installed=[
            self.installed(version="0.1.0", sha256=sha(self.package)),
        ])
        self.assertEqual(retired["updates"][0]["finding"]["kind"], "installed-package-revoked")

    def test_changed_checkpoint_is_refused_on_reopen(self):
        self.publish()
        self.browse()
        checkpoint = self.cache / "checkpoint.json"
        data = checkpoint.read_bytes()
        self.assertIn(b"Synthetic compact layout", data)
        checkpoint.write_bytes(data.replace(b"Synthetic compact layout", b"Modified compact layout"))
        self.assertIn("protected trust cache refused", self.browse("open", refresh=False, success=False))
