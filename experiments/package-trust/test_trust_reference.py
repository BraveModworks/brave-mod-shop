"""Generated in-memory TUF repositories; no network or real signing keys."""

import copy
import hashlib
import json
import os
import subprocess
import tempfile
import unittest
from datetime import UTC, datetime, timedelta
from pathlib import Path
from urllib.parse import unquote, urlsplit

from securesystemslib.signer import CryptoSigner
from tuf.api.exceptions import DownloadHTTPError, DownloadLengthMismatchError, RepositoryError
from tuf.api.metadata import DelegatedRole, Delegations, Metadata, MetaFile, Root, Snapshot, TargetFile, Targets, Timestamp
from tuf.ngclient.fetcher import FetcherInterface

from trust_reference import InstalledFloor, POLICY_TARGET, TrustRefusal, stage_declarative_package, stage_package

PACKAGE = "mods/org.example.compact/1.0.0.bms"
PAYLOAD = b"synthetic declarative bundle; never executable"


class FixtureFetcher(FetcherInterface):
    def __init__(self):
        self.files = {}
        self.requests = []

    def _fetch(self, url):
        parsed = urlsplit(url)
        if parsed.scheme != "https" or parsed.netloc != "packages.invalid" or parsed.query or parsed.fragment:
            raise AssertionError("Unexpected network destination")
        self.requests.append(url)
        path = unquote(parsed.path).lstrip("/")
        if path not in self.files:
            raise DownloadHTTPError("Synthetic target not found", 404)
        yield self.files[path]


def sign(payload, signers):
    metadata = Metadata(payload)
    for signer in signers:
        metadata.sign(signer, append=True)
    return metadata.to_bytes()


def hashed_target(name, data):
    parent, filename = name.rsplit("/", 1)
    return "targets/" + parent + "/" + hashlib.sha256(data).hexdigest() + "." + filename


class FixtureRepository:
    def __init__(self):
        self.fetcher = FixtureFetcher()
        self.signers = {role: [CryptoSigner.generate_ed25519() for _ in range(2 if role in ("root", "targets") else 1)]
                        for role in ("root", "targets", "snapshot", "timestamp", "publisher")}
        self.wrong = CryptoSigner.generate_ed25519()
        self.expiry = datetime.now(UTC).replace(microsecond=0) + timedelta(days=7)
        root = Root(expires=self.expiry, consistent_snapshot=True)
        for role in ("root", "targets", "snapshot", "timestamp"):
            root.roles[role].threshold = len(self.signers[role])
            for signer in self.signers[role]:
                root.add_key(signer.public_key, role)
        self.root = root
        self.pinned_root = sign(root, self.signers["root"])
        self.fetcher.files["metadata/1.root.json"] = self.pinned_root

    def publish(self, version=1, *, package=PACKAGE, data=PAYLOAD, revoked=(),
                policy_data=None, include_package=True, wrong_role=None, expired_role=None,
                publisher_scope="org.example.compact", delegated_policy=False):
        expiry = lambda role: (datetime.now(UTC).replace(microsecond=0) - timedelta(days=1)
                               if expired_role == role else self.expiry)
        keys = self.signers["publisher"]
        paths = [f"mods/{publisher_scope}/*"]
        if delegated_policy:
            paths.append("policy/*")
        delegated = Delegations({k.public_key.keyid: k.public_key for k in keys},
                                {"publisher": DelegatedRole("publisher", [k.public_key.keyid for k in keys],
                                                            1, True, paths=paths)})
        policy = (json.dumps({"schema_version": 1, "revoked_sha256": list(revoked)}).encode()
                  if policy_data is None else policy_data)
        target = TargetFile.from_data(package, data, ["sha256"])
        policy_target = TargetFile.from_data(POLICY_TARGET, policy, ["sha256"])
        top = Targets(version=version, expires=expiry("targets"),
                      targets={} if delegated_policy else {POLICY_TARGET: policy_target},
                      delegations=delegated)
        delegated_targets = {package: target} if include_package else {}
        if delegated_policy:
            delegated_targets[POLICY_TARGET] = policy_target
        publisher = Targets(version=version, expires=expiry("publisher"),
                            targets=delegated_targets)
        roles = {"targets": top, "publisher": publisher}
        signed = {}
        for role, payload in roles.items():
            signed[role] = sign(payload, [self.wrong] if wrong_role == role else self.signers[role])
        snapshot = Snapshot(version=version, expires=expiry("snapshot"),
                            meta={role + ".json": MetaFile.from_data(version, value, ["sha256"])
                                  for role, value in signed.items()})
        signed["snapshot"] = sign(snapshot, [self.wrong] if wrong_role == "snapshot" else self.signers["snapshot"])
        timestamp = Timestamp(version=version, expires=expiry("timestamp"),
                              snapshot_meta=MetaFile.from_data(version, signed["snapshot"], ["sha256"]))
        signed["timestamp"] = sign(timestamp, [self.wrong] if wrong_role == "timestamp" else self.signers["timestamp"])
        for role, value in signed.items():
            filename = "timestamp.json" if role == "timestamp" else f"{version}.{role}.json"
            self.fetcher.files["metadata/" + filename] = value
        self.fetcher.files[hashed_target(POLICY_TARGET, policy)] = policy
        if include_package:
            self.fetcher.files[hashed_target(package, data)] = data


class TrustTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-tuf-test-")
        self.addCleanup(self.tmp.cleanup)
        self.metadata = Path(self.tmp.name) / "metadata"
        self.staging = Path(self.tmp.name) / "staging"
        self.metadata.mkdir()
        self.staging.mkdir()
        self.repo = FixtureRepository()

    def stage(self, name=PACKAGE, floor=None, root=None):
        return stage_package(metadata_dir=self.metadata, staging_dir=self.staging,
                             pinned_root=self.repo.pinned_root if root is None else root,
                             fetcher=self.repo.fetcher, target_path=name, installed_floor=floor)

    def assert_no_staging(self):
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_verified_delegated_package_is_idempotently_staged(self):
        self.repo.publish()
        staged = self.stage()
        self.assertEqual(staged.path.read_bytes(), PAYLOAD)
        self.assertEqual(staged.sha256, hashlib.sha256(PAYLOAD).hexdigest())
        self.assertFalse(staged.activation_authorized)
        self.assertEqual(self.stage(), staged)
        self.assertEqual(list(self.staging.iterdir()), [staged.path])

    def test_tampered_target_never_published(self):
        self.repo.publish()
        self.repo.fetcher.files[hashed_target(PACKAGE, PAYLOAD)] = b"tampered"
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()

    def test_tampered_metadata_never_published(self):
        self.repo.publish()
        self.repo.fetcher.files["metadata/1.publisher.json"] += b" "
        with self.assertRaises(DownloadLengthMismatchError):
            self.stage()
        self.assert_no_staging()

    def test_same_length_metadata_tampering(self):
        self.repo.publish()
        raw = self.repo.fetcher.files["metadata/1.publisher.json"]
        self.repo.fetcher.files["metadata/1.publisher.json"] = raw.replace(b"1.0.0.bms", b"1.0.1.bms")
        self.assertNotEqual(raw, self.repo.fetcher.files["metadata/1.publisher.json"])
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()

    def test_wrong_delegated_signer(self):
        self.repo.publish(wrong_role="publisher")
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()

    def test_wrong_timestamp_signer(self):
        self.repo.publish(wrong_role="timestamp")
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()

    def test_root_threshold_not_met(self):
        self.repo.publish()
        root = sign(self.repo.root, self.repo.signers["root"][:1])
        with self.assertRaises(RepositoryError):
            self.stage(root=root)
        self.assert_no_staging()

    def test_expired_timestamp(self):
        self.repo.publish(expired_role="timestamp")
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()

    def test_expired_delegated_metadata(self):
        self.repo.publish(expired_role="publisher")
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()

    def test_persisted_metadata_rollback(self):
        self.repo.publish(version=1)
        old_timestamp = self.repo.fetcher.files["metadata/timestamp.json"]
        self.repo.publish(version=2)
        good = self.stage()
        self.repo.fetcher.files["metadata/timestamp.json"] = old_timestamp
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assertEqual(good.path.read_bytes(), PAYLOAD)

    def test_corrupt_cached_timestamp_cannot_erase_rollback_floor(self):
        self.repo.publish(version=1)
        old_timestamp = self.repo.fetcher.files["metadata/timestamp.json"]
        self.repo.publish(version=2)
        good = self.stage()
        (self.metadata / "timestamp.json").write_bytes(b"damaged timestamp")
        self.repo.fetcher.files["metadata/timestamp.json"] = old_timestamp
        requests = list(self.repo.fetcher.requests)
        with self.assertRaises(TrustRefusal):
            self.stage()
        self.assertEqual(self.repo.fetcher.requests, requests)
        self.assertEqual(good.path.read_bytes(), PAYLOAD)

    def test_missing_cached_snapshot_cannot_erase_rollback_floor(self):
        self.repo.publish(version=1)
        self.stage()
        (self.metadata / "snapshot.json").unlink()
        with self.assertRaisesRegex(TrustRefusal, "checkpoint"):
            self.stage()

    def test_missing_checkpoint_does_not_rebootstrap_existing_cache(self):
        self.repo.publish()
        self.stage()
        (self.metadata / "bms-local-policy" / "cache-checkpoint.json").unlink()
        with self.assertRaisesRegex(TrustRefusal, "checkpoint missing"):
            self.stage()

    def test_root_rotation_requires_old_and_new_thresholds(self):
        self.repo.publish()
        old_root_signers = self.repo.signers["root"]
        new_root_signers = [CryptoSigner.generate_ed25519() for _ in range(2)]
        root = copy.deepcopy(self.repo.root)
        root.version = 2
        for signer in old_root_signers:
            root.revoke_key(signer.public_key.keyid, "root")
        for signer in new_root_signers:
            root.add_key(signer.public_key, "root")
        self.repo.fetcher.files["metadata/2.root.json"] = sign(root, new_root_signers)
        with self.assertRaises(RepositoryError):
            self.stage()
        self.assert_no_staging()
        self.repo.fetcher.files["metadata/2.root.json"] = sign(root, old_root_signers + new_root_signers)
        good = self.stage()
        self.assertEqual(good.path.read_bytes(), PAYLOAD)
        self.assertEqual(Metadata.from_file(str(self.metadata / "root.json")).signed.version, 2)
        # A mirror cannot hide a root rotation already learned by the client.
        self.repo.fetcher.files.pop("metadata/2.root.json")
        self.assertEqual(self.stage(), good)
        self.assertEqual(Metadata.from_file(str(self.metadata / "root.json")).signed.version, 2)

    def test_equal_version_metadata_cannot_replace_cached_authorization(self):
        self.repo.publish()
        good = self.stage()
        self.repo.publish(version=1, data=b"equivocating package at same metadata version")
        result = self.stage()
        self.assertEqual(result, good)
        self.assertEqual(good.path.read_bytes(), PAYLOAD)

    def test_revoked_digest_blocks_even_cached_package(self):
        self.repo.publish()
        good = self.stage()
        self.repo.publish(version=2, revoked=(good.sha256,))
        with self.assertRaisesRegex(TrustRefusal, "revoked"):
            self.stage()
        self.assertEqual(good.path.read_bytes(), PAYLOAD)
        self.assertFalse(good.activation_authorized)

    def test_revocation_is_sticky_even_if_new_policy_omits_digest(self):
        self.repo.publish()
        good = self.stage()
        self.repo.publish(version=2, revoked=(good.sha256,), include_package=False)
        with self.assertRaises(TrustRefusal):
            self.stage()
        # The authenticated revocation must have been learned even though the
        # target disappeared. A later signed catalog cannot resurrect it.
        self.repo.publish(version=3)
        with self.assertRaisesRegex(TrustRefusal, "revoked"):
            self.stage()
        self.assertEqual(list(self.staging.iterdir()), [good.path])

    def test_corrupted_persisted_revocations_fail_closed(self):
        self.repo.publish()
        good = self.stage()
        (self.metadata / "bms-local-policy" / "revocations.json").write_bytes(b"invalid state")
        with self.assertRaises(TrustRefusal):
            self.stage()
        self.assertEqual(good.path.read_bytes(), PAYLOAD)

    def test_removed_target_cannot_be_staged(self):
        self.repo.publish()
        self.stage()
        self.repo.publish(version=2, include_package=False)
        with self.assertRaises(TrustRefusal):
            self.stage()

    def test_delegation_scope_and_traversal(self):
        other = "mods/org.example.other/1.0.0.bms"
        self.repo.publish(package=other)
        for name in (other, "mods/../1.0.0.bms", "mods/org.example.compact/../../escape.bms"):
            with self.subTest(name=name), self.assertRaises(TrustRefusal):
                self.stage(name=name)
        self.assert_no_staging()

    def test_bad_revocation_policy_refused(self):
        self.repo.publish(policy_data=b'{"schema_version":1,"revoked_sha256":[],"revoked_sha256":[]}')
        with self.assertRaises(TrustRefusal):
            self.stage()
        self.assert_no_staging()

    def test_publisher_cannot_supply_top_level_revocation_policy(self):
        self.repo.publish(delegated_policy=True)
        with self.assertRaisesRegex(TrustRefusal, "top-level targets"):
            self.stage()
        self.assert_no_staging()

    def test_oversized_package_is_rejected_before_download(self):
        from unittest.mock import patch

        self.repo.publish()
        with patch("trust_reference.PACKAGE_LIMIT", 8), self.assertRaises(TrustRefusal):
            self.stage()
        self.assertFalse(any(hashed_target(PACKAGE, PAYLOAD) in url for url in self.repo.fetcher.requests))
        self.assert_no_staging()

    def test_package_version_floor_and_same_version_replacement(self):
        self.repo.publish()
        good = self.stage()
        newer_floor = InstalledFloor(good.package_id, (2, 0, 0), good.sha256)
        with self.assertRaises(TrustRefusal):
            self.stage(floor=newer_floor)
        self.repo.publish(version=2, data=b"different bytes at same version")
        with self.assertRaises(TrustRefusal):
            self.stage(floor=InstalledFloor(good.package_id, good.version, good.sha256))
        self.assertEqual(list(self.staging.iterdir()), [good.path])

    def test_corrupted_cached_stage_is_never_reused(self):
        self.repo.publish()
        good = self.stage()
        good.path.write_bytes(b"corrupt")
        with self.assertRaises((TrustRefusal, RepositoryError)):
            self.stage()
        self.assertEqual(good.path.read_bytes(), b"corrupt")


@unittest.skipUnless(os.environ.get("BMS_SDK_INSPECTOR"), "requires locally built Rust SDK inspector")
class RealSdkIntegration(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-signed-sdk-")
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name)
        self.metadata = self.base / "metadata"
        self.staging = self.base / "staging"
        self.metadata.mkdir()
        self.staging.mkdir()
        self.repo = FixtureRepository()
        self.inspector = Path(os.environ["BMS_SDK_INSPECTOR"])
        source = Path(__file__).resolve().parents[2] / "sdk" / "examples" / "compact-layout"
        output = self.base / "example.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(source), str(output)],
                       check=True, shell=False, capture_output=True, timeout=10)
        self.bundle = output.read_bytes()
        self.target = "mods/org.example.compact-layout/0.1.0.bms"

    def stage(self, target=None):
        return stage_declarative_package(inspector=self.inspector, metadata_dir=self.metadata,
                                         staging_dir=self.staging, pinned_root=self.repo.pinned_root,
                                         fetcher=self.repo.fetcher, target_path=target or self.target)

    def test_real_sdk_bundle_verified_and_revoked(self):
        self.repo.publish(package=self.target, publisher_scope="org.example.compact-layout", data=self.bundle)
        staged = self.stage()
        self.assertEqual(staged.path.read_bytes(), self.bundle)
        self.assertFalse(staged.activation_authorized)
        self.assertEqual(self.stage(), staged)
        self.repo.publish(version=2, package=self.target, publisher_scope="org.example.compact-layout",
                          data=self.bundle, revoked=(staged.sha256,))
        with self.assertRaisesRegex(TrustRefusal, "revoked"):
            self.stage()

    def test_signed_wrong_manifest_id_is_refused_before_staging(self):
        self.repo.publish(package=PACKAGE, data=self.bundle)
        with self.assertRaisesRegex(TrustRefusal, "identity"):
            self.stage(PACKAGE)
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_signed_wrong_manifest_version_is_refused_before_staging(self):
        target = "mods/org.example.compact-layout/9.0.0.bms"
        self.repo.publish(package=target, publisher_scope="org.example.compact-layout", data=self.bundle)
        with self.assertRaisesRegex(TrustRefusal, "version"):
            self.stage(target)
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_signed_malformed_bundle_is_refused_before_staging(self):
        self.repo.publish(package=self.target, publisher_scope="org.example.compact-layout",
                          data=b"signed but not a valid declarative bundle")
        with self.assertRaisesRegex(TrustRefusal, "SDK rejected"):
            self.stage()
        self.assertEqual(list(self.staging.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
