"""Maintainer-side revocation candidates and actual synthetic TUF enforcement."""
import copy
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from catalog_reference import CatalogRefusal, build_index, canonical, decode, parse_index, sha
from catalog_revocation import (
    MAX_ACTIONS, MAX_REVISION, prepare_revocation_plan, verify_reviewed_revocation_plan,
)
import test_catalog_reference as catalog
from trust_reference import POLICY_TARGET, TrustRefusal, _revocations, stage_declarative_package
from test_trust_reference import hashed_target

ROOT = Path(__file__).resolve().parents[2]


def policy(values=()):
    return canonical({"schema_version": 1, "revoked_sha256": sorted(values)})


def entry(mod_id, package_digest):
    manifest = decode((ROOT / "sdk/examples/compact-layout/manifest.json").read_bytes())
    manifest["id"] = mod_id
    listing = catalog.listing()
    preview = {
        "schemaVersion": 1, "kind": "unsigned-developer-preview",
        "manifest": manifest, "listing": listing,
        "artifact": {"name": "example.bmsdev", "format": "BMSDEV01",
                     "bytes": 100, "sha256": package_digest},
        "files": [{"path": name, "bytes": 4, "sha256": sha(b"test")}
                  for name in (listing["documentationPath"], listing["changelogPath"])],
    }
    review = {
        "schemaVersion": 1, "kind": "synthetic-catalog-review",
        "repository": listing["repository"], "repositoryId": 1, "publisherId": 2,
        "releaseId": 3, "assetId": 4, "commit": "a" * 40,
        "packageSha256": package_digest, "listingSha256": sha(canonical(listing)),
        "previewSha256": sha(canonical(preview)),
        "approvedCapabilities": sorted(manifest["capabilities"]),
        "sourceReviewed": True, "licenseReviewed": True, "decision": "accept-test-only",
    }
    return {"preview": preview, "review": review,
            "packageTarget": f"mods/{mod_id}/{manifest['version']}.bms",
            "verifiedBraveBuilds": [], "activationAuthorized": False}


def decision(index, current, floor, digests):
    return {
        "schemaVersion": 1, "kind": "synthetic-revocation-decision",
        "base": {
            "revision": parse_index(index)["revision"], "indexSha256": sha(index),
            "policySha256": sha(current), "knownPolicySha256": sha(floor),
        },
        "actions": [{"packageSha256": digest, "reason": "security",
                     "evidenceSha256": sha(b"synthetic reviewed evidence")}
                    for digest in digests],
    }


def approval(plan_bytes, decision_bytes):
    return canonical({
        "schemaVersion": 1, "kind": "synthetic-revocation-approval",
        "decisionSha256": sha(decision_bytes), "planSha256": sha(plan_bytes),
        "decision": "accept-test-only",
    })


class RevocationPlanTests(unittest.TestCase):
    def setUp(self):
        self.remove = entry("org.example.remove", "a" * 64)
        self.keep = entry("org.example.keep", "b" * 64)
        self.index = build_index(5, [self.remove, self.keep])
        self.current = policy(["c" * 64, "d" * 64])
        self.floor = policy(["c" * 64])
        self.decision = decision(self.index, self.current, self.floor, ["a" * 64, "e" * 64])

    def inputs(self, **changes):
        return {**dict(index_bytes=self.index, policy_bytes=self.current,
                       known_policy_bytes=self.floor, decision_bytes=canonical(self.decision)), **changes}

    def test_plan_is_monotonic_deterministic_and_preserves_other_entries(self):
        result = prepare_revocation_plan(**self.inputs())
        self.assertEqual(result, prepare_revocation_plan(**self.inputs()))
        self.assertEqual(parse_index(result.index), parse_index(build_index(6, [self.keep])))
        self.assertEqual(_revocations(result.policy), {letter * 64 for letter in "acde"})
        manifest = decode(result.manifest)
        self.assertEqual(manifest["removedEntries"], [{
            "packageTarget": self.remove["packageTarget"], "packageSha256": "a" * 64,
            "entrySha256": sha(canonical(self.remove)),
        }])
        self.assertEqual(manifest["addedSha256"], ["a" * 64, "e" * 64])
        self.assertEqual(manifest["indexSha256"], sha(result.index))
        self.assertEqual(manifest["policySha256"], sha(result.policy))
        self.assertFalse(manifest["signatureVerified"])
        self.assertFalse(manifest["activationAuthorized"])
        self.assertNotIn(b"evidenceSha256", result.serialize())
        raw = result.serialize()
        self.assertEqual(verify_reviewed_revocation_plan(
            plan_bytes=raw, approval_bytes=approval(raw, canonical(self.decision)), **self.inputs()
        ), result)

    def test_historical_digest_without_current_entry(self):
        self.decision["actions"] = self.decision["actions"][1:]
        result = prepare_revocation_plan(**self.inputs())
        self.assertEqual(parse_index(result.index)["entries"], parse_index(self.index)["entries"])
        self.assertEqual(decode(result.manifest)["removedEntries"], [])
        self.assertIn("e" * 64, _revocations(result.policy))

    def test_already_revoked_catalog_entry_is_removed(self):
        self.current = policy(["a" * 64, "c" * 64])
        self.decision = decision(self.index, self.current, self.floor, ["e" * 64])
        result = prepare_revocation_plan(**self.inputs())
        self.assertEqual(parse_index(result.index)["entries"], [self.keep])

    def test_floor_cannot_be_dropped_even_when_decision_repinned(self):
        self.current = policy(["d" * 64])
        self.decision = decision(self.index, self.current, self.floor, ["e" * 64])
        with self.assertRaisesRegex(CatalogRefusal, "dropped"):
            prepare_revocation_plan(**self.inputs())

    def test_stale_state_and_noncanonical_input(self):
        for changes in (
            {"index_bytes": build_index(6, [self.remove, self.keep])},
            {"policy_bytes": policy(["c" * 64, "d" * 64, "f" * 64])},
            {"known_policy_bytes": policy(["c" * 64, "d" * 64])},
            {"decision_bytes": canonical(self.decision) + b" "},
            {"decision_bytes": b'{"schemaVersion":1,"schemaVersion":1}'},
            {"policy_bytes": b'{"schema_version":1,"schema_version":1,"revoked_sha256":[]}'},
        ):
            with self.subTest(changes=list(changes)), self.assertRaises((CatalogRefusal, TrustRefusal)):
                prepare_revocation_plan(**self.inputs(**changes))

    def test_refuse_untrusted_fields_duplicate_or_unsafe_actions(self):
        for edit in (
            lambda d: d.update(reporter="private"),
            lambda d: d.update(schemaVersion=True),
            lambda d: d.update(kind="report"),
            lambda d: d.update(actions=[]),
            lambda d: d.update(actions=d["actions"] * MAX_ACTIONS),
            lambda d: d["actions"].append(d["actions"][0]),
            lambda d: d["actions"][0].update(packageSha256="c" * 64),
            lambda d: d["actions"][0].update(packageSha256="A" * 64),
            lambda d: d["actions"][0].update(packageSha256="0" * 64),
            lambda d: d["actions"][0].update(reason="free-form allegation"),
            lambda d: d["actions"][0].update(reason=[]),
            lambda d: d["actions"][0].update(evidenceSha256=""),
            lambda d: d["actions"][0].update(url="https://example.invalid"),
            lambda d: d["base"].update(revision=True),
        ):
            changed = copy.deepcopy(self.decision)
            edit(changed)
            with self.assertRaises(CatalogRefusal):
                prepare_revocation_plan(**self.inputs(decision_bytes=canonical(changed)))

    def test_policy_capacity_and_revision_exhaustion(self):
        full = policy([f"{i:064x}" for i in range(1, 2049)])
        self.current, self.floor = full, full
        self.decision = decision(self.index, full, full, ["a" * 64])
        with self.assertRaisesRegex(CatalogRefusal, "capacity"):
            prepare_revocation_plan(**self.inputs())
        self.index = build_index(MAX_REVISION, [self.keep])
        self.decision = decision(self.index, full, full, ["a" * 64])
        with self.assertRaisesRegex(CatalogRefusal, "revision exhausted"):
            prepare_revocation_plan(**self.inputs())

    def test_exact_plan_and_approval_required(self):
        result = prepare_revocation_plan(**self.inputs())
        raw = result.serialize()
        decision_bytes = canonical(self.decision)
        good = approval(raw, decision_bytes)
        forged = decode(raw, len(raw))
        forged["manifest"]["activationAuthorized"] = True
        for candidate, approved in (
            (raw + b" ", approval(raw + b" ", decision_bytes)),
            (canonical(forged), approval(canonical(forged), decision_bytes)),
            (raw, canonical({**decode(good), "decision": "accept-production"})),
            (raw, canonical({**decode(good), "planSha256": "f" * 64})),
            (raw, canonical({**decode(good), "decisionSha256": "f" * 64})),
            (raw, b"{}"),
        ):
            with self.assertRaises(CatalogRefusal):
                verify_reviewed_revocation_plan(plan_bytes=candidate, approval_bytes=approved, **self.inputs())

    def test_cli_extract_requires_review_and_never_overwrites(self):
        with tempfile.TemporaryDirectory(prefix="revocation-cli-") as tmp:
            root = Path(tmp).resolve()
            args = []
            for name, data in (("index", self.index), ("policy", self.current),
                               ("known-policy", self.floor), ("decision", canonical(self.decision))):
                path = root / (name + ".json")
                path.write_bytes(data)
                args += ["--" + name, str(path)]
            script = Path(__file__).with_name("revocation_cli.py")
            command = [sys.executable, "-B", "-S", str(script)]
            plan_path, output, review_path = [root / name for name in ("plan.json", "new.json", "review.json")]
            plan_cmd = command + ["plan", *args, "--output", str(plan_path)]
            self.assertEqual(subprocess.run(plan_cmd, capture_output=True, timeout=15).returncode, 0)
            raw = plan_path.read_bytes()
            self.assertNotEqual(subprocess.run(plan_cmd, capture_output=True, timeout=15).returncode, 0)
            self.assertEqual(plan_path.read_bytes(), raw)
            extract = command + ["extract", *args, "--plan", str(plan_path),
                                 "--approval", str(review_path), "--target", "policy", "--output", str(output)]
            review_path.write_bytes(b"{}")
            self.assertNotEqual(subprocess.run(extract, capture_output=True, timeout=15).returncode, 0)
            self.assertFalse(output.exists())
            review_path.write_bytes(approval(raw, canonical(self.decision)))
            self.assertEqual(subprocess.run(extract, capture_output=True, timeout=15).returncode, 0)
            self.assertEqual(output.read_bytes(), prepare_revocation_plan(**self.inputs()).policy)


class ExactPolicyRepository(catalog.CatalogRepository):
    """The test publisher signs the exact compiler output, not reconstructed policy."""
    next_policy = None

    def publish(self, *args, **kwargs):
        if self.next_policy is not None:
            kwargs["policy_data"] = self.next_policy
        return super().publish(*args, **kwargs)


@unittest.skipUnless(os.environ.get("BMS_SDK_INSPECTOR"), "Requires actual SDK inspector")
class SignedRevocationTests(unittest.TestCase):
    def test_generated_policy_blocks_catalog_and_direct_staging(self):
        fixture = catalog.CatalogTests("test_actual_rebuild_and_canonical_catalog")
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        repo = fixture.repo = ExactPolicyRepository()
        selected, package = fixture.prepare()
        checksum = sha(package)
        previous_index = build_index(1, [selected])
        previous_policy = policy()
        repo.next_policy = previous_policy
        repo.publish_catalog(1, previous_index, selected, package)
        self.assertEqual(fixture.load()["entries"], [selected])
        staged = fixture.stage(selected)
        self.assertEqual(staged.path.read_bytes(), package)

        raw = canonical(decision(previous_index, previous_policy, previous_policy, [checksum]))
        inputs = dict(index_bytes=previous_index, policy_bytes=previous_policy,
                      known_policy_bytes=previous_policy, decision_bytes=raw)
        candidate = prepare_revocation_plan(**inputs).serialize()
        reviewed = verify_reviewed_revocation_plan(
            plan_bytes=candidate, approval_bytes=approval(candidate, raw), **inputs)
        repo.next_policy = reviewed.policy
        # Deliberately leave the delegated package target published to prove
        # top-level revocation still wins even if removal was incomplete.
        repo.publish_catalog(2, reviewed.index, selected, package)
        self.assertEqual(repo.fetcher.files[hashed_target(POLICY_TARGET, reviewed.policy)], reviewed.policy)
        self.assertEqual(fixture.load()["entries"], [])
        with self.assertRaises(CatalogRefusal):
            fixture.stage(selected)
        with self.assertRaises(TrustRefusal):
            stage_declarative_package(
                inspector=fixture.inspector, metadata_dir=fixture.metadata,
                staging_dir=fixture.staging, pinned_root=repo.pinned_root,
                fetcher=repo.fetcher, target_path=selected["packageTarget"],
            )
        # A later mistaken signed catalog/policy cannot restore the old bytes.
        repo.next_policy = previous_policy
        repo.publish_catalog(3, build_index(3, [selected]), selected, package)
        self.assertEqual(fixture.load()["entries"], [])
        self.assertEqual(staged.path.read_bytes(), package)


if __name__ == "__main__":
    unittest.main()
