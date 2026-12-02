"""Independent Python TUF fixtures exercised by the networkless Rust verifier."""
import copy
import json
import os
import subprocess
import tempfile
import unittest
from datetime import UTC, datetime, timedelta
from pathlib import Path

from securesystemslib.signer import CryptoSigner
from tuf.api.metadata import Metadata, MetaFile, Snapshot, TargetFile, Timestamp

from catalog_reference import CATALOG_TARGET, canonical, sha
from test_catalog_reference import CatalogRepository
from test_trust_reference import hashed_target, sign
from trust_reference import POLICY_TARGET

PROBE = os.environ.get("BMS_NATIVE_TUF_PROBE")
PACKAGE_TARGET = "mods/org.example.compact/1.0.0.bms"
ENTRY = {"packageTarget": PACKAGE_TARGET, "preview": {"manifest": {"id": "org.example.compact"}}}
PACKAGE = b"opaque synthetic package, not installed"
REVOKED = "a" * 64


def index(version, entries=()):
    return canonical({"schemaVersion": 1, "kind": "offline-test-catalog",
                      "revision": version, "entries": list(entries)})


def roles(repo, version):
    return {name: Metadata.from_bytes(repo.fetcher.files[f"metadata/{version}.{name}.json"]).signed
            for name in ("targets", "publisher")}


def republish_roles(repo, version, payloads, *, wrong=None, expired=None):
    """Resign a fully bound repository after changing the selected fixture."""
    for role in payloads:
        if expired == role:
            payloads[role].expires = datetime.now(UTC) - timedelta(days=1)
    signed = {name: sign(payload, [repo.wrong] if wrong == name else repo.signers[name])
              for name, payload in payloads.items()}
    expiry = datetime.now(UTC) - timedelta(days=1) if expired == "snapshot" else repo.expiry
    snapshot = Snapshot(version=version, expires=expiry,
                        meta={name + ".json": MetaFile.from_data(version, data, ["sha256"])
                              for name, data in signed.items()})
    signed["snapshot"] = sign(snapshot, [repo.wrong] if wrong == "snapshot" else repo.signers["snapshot"])
    expiry = datetime.now(UTC) - timedelta(days=1) if expired == "timestamp" else repo.expiry
    timestamp = Timestamp(version=version, expires=expiry,
                          snapshot_meta=MetaFile.from_data(version, signed["snapshot"], ["sha256"]))
    signed["timestamp"] = sign(timestamp, [repo.wrong] if wrong == "timestamp" else repo.signers["timestamp"])
    for name, data in signed.items():
        filename = "timestamp.json" if name == "timestamp" else f"{version}.{name}.json"
        repo.fetcher.files["metadata/" + filename] = data


@unittest.skipUnless(PROBE, "Set BMS_NATIVE_TUF_PROBE to the built offline Rust verifier")
class NativeTufTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-native-tuf-")
        self.addCleanup(self.tmp.cleanup)
        self.cache = Path(self.tmp.name).resolve()
        self.repo = CatalogRepository()

    def publish(self, version=1, *, revoked=(), raw=None, **kwargs):
        raw = index(version) if raw is None else raw
        self.repo.publish_catalog(version, raw, ENTRY, PACKAGE, revoked=revoked, **kwargs)
        return raw

    def invoke(self, mode="init", *, pin=None, success=True):
        fixture = {"root_hex": (self.repo.pinned_root if pin is None else pin).hex(),
                   "files": {name: value.hex() for name, value in self.repo.fetcher.files.items()}}
        result = subprocess.run([PROBE, mode, str(self.cache)],
                                input=json.dumps(fixture).encode(), capture_output=True, timeout=45)
        if not success:
            self.assertNotEqual(result.returncode, 0, result.stdout.decode(errors="replace"))
            self.assertEqual(result.stdout, b"", "Failure must not emit authenticated output")
            return None
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        report = json.loads(result.stdout)
        self.assertFalse(report["activationAuthorized"])
        self.assertFalse((self.cache / "refresh.pending").exists())
        return report

    def test_authenticates_index_and_sticky_revocations_across_process_restart(self):
        raw = self.publish(revoked=(REVOKED,))
        first = self.invoke()
        self.assertEqual(first["sha256"], sha(raw))
        self.assertEqual(first["bytes"], len(raw))
        self.assertEqual(first["revision"], 1)
        self.assertEqual(first["cacheRevision"], 2)
        self.assertEqual(first["revokedSha256"], [REVOKED])
        self.assertEqual(self.invoke("open")["sha256"], sha(raw))
        self.publish(2)
        second = self.invoke("open")
        self.assertEqual(second["revision"], 2)
        self.assertEqual(second["revokedSha256"], [REVOKED])

    def test_rotated_root_persisted_even_when_mirror_hides_rotation(self):
        self.publish()
        self.assertEqual(self.invoke()["rootVersion"], 1)
        old_keys = self.repo.signers["root"]
        new_keys = [CryptoSigner.generate_ed25519() for _ in range(2)]
        root = copy.deepcopy(self.repo.root)
        root.version = 2
        for signer in old_keys:
            root.revoke_key(signer.public_key.keyid, "root")
        for signer in new_keys:
            root.add_key(signer.public_key, "root")
        self.repo.fetcher.files["metadata/2.root.json"] = sign(root, old_keys + new_keys)
        self.assertEqual(self.invoke("open")["rootVersion"], 2)
        del self.repo.fetcher.files["metadata/2.root.json"]
        self.assertEqual(self.invoke("open")["rootVersion"], 2)

    def test_rotation_without_old_threshold_is_refused(self):
        self.publish()
        new_keys = [CryptoSigner.generate_ed25519() for _ in range(2)]
        root = copy.deepcopy(self.repo.root)
        root.version = 2
        for signer in self.repo.signers["root"]:
            root.revoke_key(signer.public_key.keyid, "root")
        for signer in new_keys:
            root.add_key(signer.public_key, "root")
        self.repo.fetcher.files["metadata/2.root.json"] = sign(root, new_keys)
        self.invoke(success=False)

    def test_pinned_root_threshold_is_required(self):
        self.publish()
        pin = sign(self.repo.root, self.repo.signers["root"][:1])
        self.invoke(pin=pin, success=False)
        self.assertTrue((self.cache / "refresh.pending").exists())

    def test_malformed_higher_root_is_not_treated_as_missing(self):
        self.publish()
        self.repo.fetcher.files["metadata/2.root.json"] = b"{}"
        self.invoke(success=False)

    def test_signed_metadata_rollback_is_refused_on_reopen(self):
        self.publish()
        old = dict(self.repo.fetcher.files)
        self.publish(2)
        self.invoke()
        self.repo.fetcher.files = old
        self.invoke("open", success=False)
        self.assertTrue((self.cache / "refresh.pending").exists())

    def test_same_version_equivocation_is_refused(self):
        self.publish()
        self.invoke()
        self.publish(raw=index(1) + b"\n")
        self.invoke("open", success=False)

    def test_wrong_top_level_signer_is_refused(self):
        self.publish(wrong_index_signer=True)
        self.invoke(success=False)

    def test_wrong_delegated_signer_is_refused(self):
        self.publish()
        republish_roles(self.repo, 1, roles(self.repo, 1), wrong="publisher")
        self.invoke(success=False)

    def test_missing_delegated_metadata_is_refused(self):
        self.publish()
        del self.repo.fetcher.files["metadata/1.publisher.json"]
        self.invoke(success=False)

    def test_different_root_pin_cannot_reopen_cache(self):
        self.publish()
        self.invoke()
        other = CatalogRepository()
        self.invoke("open", pin=other.pinned_root, success=False)
        self.assertFalse((self.cache / "refresh.pending").exists())

    def test_expired_timestamp_is_refused(self):
        self.publish()
        republish_roles(self.repo, 1, roles(self.repo, 1), expired="timestamp")
        self.invoke(success=False)

    def test_expired_delegated_role_is_refused(self):
        self.publish()
        republish_roles(self.repo, 1, roles(self.repo, 1), expired="publisher")
        self.invoke(success=False)

    def test_exact_bound_metadata_length_is_required(self):
        self.publish()
        timestamp = Metadata.from_bytes(self.repo.fetcher.files["metadata/timestamp.json"]).signed
        timestamp.snapshot_meta.length += 1
        self.repo.fetcher.files["metadata/timestamp.json"] = sign(timestamp, self.repo.signers["timestamp"])
        self.invoke(success=False)

    def test_tampered_catalog_bytes_are_refused_but_revocations_are_retained(self):
        self.publish()
        self.invoke()
        raw = self.publish(2, revoked=(REVOKED,))
        self.repo.fetcher.files[hashed_target(CATALOG_TARGET, raw)] = b"x" * len(raw)
        self.invoke("open", success=False)
        self.assertFalse((self.cache / "refresh.pending").exists(),
                         "Authenticated revocation policy must be checkpointed independently of the bad index")
        self.publish(3)
        self.assertEqual(self.invoke("open")["revokedSha256"], [REVOKED])

    def test_delegated_catalog_is_refused(self):
        self.publish(delegated_catalog=True)
        self.invoke(success=False)

    def test_delegated_policy_is_refused(self):
        self.publish()
        payloads = roles(self.repo, 1)
        top, publisher = payloads["targets"], payloads["publisher"]
        publisher.targets[POLICY_TARGET] = top.targets.pop(POLICY_TARGET)
        top.delegations.roles["publisher"].paths.append("policy/*")
        republish_roles(self.repo, 1, payloads)
        self.invoke(success=False)

    def test_authenticated_duplicate_policy_fields_are_refused(self):
        self.publish()
        payloads = roles(self.repo, 1)
        data = b'{"schema_version":1,"revoked_sha256":[],"revoked_sha256":[]}'
        payloads["targets"].targets[POLICY_TARGET] = TargetFile.from_data(POLICY_TARGET, data, ["sha256"])
        self.repo.fetcher.files[hashed_target(POLICY_TARGET, data)] = data
        republish_roles(self.repo, 1, payloads)
        self.invoke(success=False)

    def test_index_revision_must_match_authenticated_targets_version(self):
        self.publish(raw=index(2))
        self.invoke(success=False)

    def test_corrupt_checkpointed_role_is_refused_before_refresh(self):
        self.publish()
        self.invoke()
        (self.cache / "metadata" / "timestamp.json").write_bytes(b"damaged")
        self.invoke("open", success=False)
        self.assertFalse((self.cache / "refresh.pending").exists())
