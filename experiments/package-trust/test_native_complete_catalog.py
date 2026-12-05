# Verify a complete reviewed catalogue using independently signed TUF fixtures.
import copy
import json
import os
import subprocess
import tempfile
import unittest
from datetime import datetime
from pathlib import Path

from tuf.api.metadata import TargetFile

from native_package_fixture import pack_reviewed
from test_catalog_reference import CatalogRepository
from test_native_tuf import hashed_target, index, republish_roles, roles, sha


ROOT = Path(__file__).resolve().parents[2]
PROBE = os.environ.get("BMS_NATIVE_TUF_PROBE")
SDK = os.environ.get("BMS_SDK_INSPECTOR")


@unittest.skipUnless(PROBE and SDK, "requires native verifier and SDK")
class NativeCompleteCatalogTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="bms-complete-catalog-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.cache = self.root / "cache"
        self.cache.mkdir()
        self.repo = CatalogRepository()
        self.compact, self.compact_bytes = self.pack("compact-layout", "BMSDEV01")
        self.chooser, self.chooser_bytes = self.pack("file-chooser", "BMSDEV02")
        self.chooser["review"]["assetId"] += 1

    def pack(self, name, kind):
        source = ROOT / "sdk" / "examples" / name
        return pack_reviewed(SDK, source, self.root / (name + ".bmsdev"), kind)

    def publish(self, version, *, entries=None, revoked=()):
        if entries is None:
            entries = [self.compact, self.chooser]
        entries = sorted(entries, key=lambda entry: entry["preview"]["manifest"]["id"])
        raw = index(version, entries)
        self.repo.publish_catalog(version, raw, self.compact, self.compact_bytes, revoked=revoked)
        payloads = roles(self.repo, version)
        top = payloads["targets"]
        second = copy.deepcopy(top.delegations.roles["publisher"])
        second.name = "publisher-two"
        second.paths = ["mods/" + self.chooser["preview"]["manifest"]["id"] + "/*"]
        top.delegations.roles[second.name] = second
        self.repo.signers[second.name] = self.repo.signers["publisher"]
        second_name = self.chooser["packageTarget"]
        second_targets = copy.deepcopy(payloads["publisher"])
        second_targets.targets = {second_name: TargetFile.from_data(second_name, self.chooser_bytes, ["sha256"])}
        payloads[second.name] = second_targets
        republish_roles(self.repo, version, payloads)
        self.repo.fetcher.files[hashed_target(second_name, self.chooser_bytes)] = self.chooser_bytes
        return sha(raw)

    def check(self, mode="init"):
        fixture = {"root_hex": self.repo.pinned_root.hex(), "complete_catalog": True,
                   "files": {name: data.hex() for name, data in self.repo.fetcher.files.items()}}
        result = subprocess.run([PROBE, mode, str(self.cache)], input=json.dumps(fixture).encode(),
                                capture_output=True, timeout=45)
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        self.assertFalse((self.cache / "refresh.pending").exists())
        return json.loads(result.stdout)

    def test_complete_snapshot_binds_exact_bytes_provenance_and_unverified_compatibility(self):
        signed_index = self.publish(1)
        result = self.check()
        self.assertEqual(result["revision"], 1)
        self.assertEqual(result["rootVersion"], 1)
        self.assertEqual(result["rootSha256"], sha(self.repo.pinned_root))
        self.assertRegex(result["cacheInstanceId"], r"^[0-9a-f]{64}$")
        self.assertEqual(result["previousCacheInstanceId"], result["cacheInstanceId"])
        self.assertEqual(result["previousCheckpointRevision"], 1)
        self.assertEqual(result["checkpointRevision"], 2)
        catalog = result["catalog"]
        self.assertEqual(catalog["cacheInstanceId"], result["cacheInstanceId"])
        self.assertEqual(catalog["checkpointRevision"], result["checkpointRevision"])
        self.assertEqual(catalog["indexSha256"], signed_index)
        self.assertLess(datetime.fromisoformat(catalog["verifiedAt"]),
                        datetime.fromisoformat(catalog["expiresAt"]))
        expected = [(entry, package) for entry, package in
                    ((self.compact, self.compact_bytes), (self.chooser, self.chooser_bytes))]
        expected.sort(key=lambda pair: pair[0]["preview"]["manifest"]["id"])
        self.assertEqual(catalog["entries"], [
            {"id": entry["preview"]["manifest"]["id"], "target": entry["packageTarget"],
             "assetId": entry["review"]["assetId"], "sha256": sha(package),
             "compatibility": "unverified"}
            for entry, package in expected
        ])

    def test_refused_snapshot_still_checkpoints_policy_and_no_partial_package(self):
        self.publish(1)
        initial = self.check()
        denied = sha(self.compact_bytes)
        self.publish(2, revoked=(denied,))
        chooser_path = hashed_target(self.chooser["packageTarget"], self.chooser_bytes)
        self.repo.fetcher.files.pop(chooser_path)
        result = self.check("open")
        self.assertEqual(result["cacheInstanceId"], initial["cacheInstanceId"])
        self.assertEqual(result["previousCacheInstanceId"], initial["cacheInstanceId"])
        self.assertEqual(result["previousCheckpointRevision"], 2)
        self.assertEqual(result["checkpointRevision"], 3)
        self.assertEqual(result["revokedSha256"], [denied])
        self.assertIn("error", result["catalog"])
        self.assertNotIn("entries", result["catalog"])

        self.publish(3)
        recovered = self.check("open")
        self.assertEqual(recovered["cacheInstanceId"], initial["cacheInstanceId"])
        self.assertEqual(recovered["previousCheckpointRevision"], 3)
        self.assertEqual(recovered["checkpointRevision"], 4)
        self.assertEqual(recovered["catalog"]["checkpointRevision"], 4)
        self.assertEqual(recovered["revokedSha256"], [denied])
        self.assertEqual([entry["sha256"] for entry in recovered["catalog"]["entries"]],
                         [sha(self.chooser_bytes)])

    def test_signed_delegated_target_without_review_refuses_complete_snapshot(self):
        self.publish(1, entries=[self.compact])
        result = self.check()
        self.assertIn("delegated target missing from reviewed catalog", result["catalog"]["error"])

    def test_invalid_review_refuses_complete_snapshot(self):
        self.chooser["review"]["sourceReviewed"] = False
        self.publish(1)
        result = self.check()
        self.assertIn("review binding refused", result["catalog"]["error"])
