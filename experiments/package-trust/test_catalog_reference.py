"""Static catalog regression tests with the real SDK and synthetic TUF roles."""
import copy
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from tuf.api.exceptions import RepositoryError
from tuf.api.metadata import Metadata, MetaFile, Snapshot, TargetFile, Timestamp

from catalog_reference import (
    CATALOG_TARGET, CatalogRefusal, build_index, canonical, decode, load_signed_test_catalog,
    parse_index, prepare_entry, sha, stage_reviewed_test_package, validate_entry, validate_listing,
)
from test_trust_reference import FixtureRepository, hashed_target, sign
from trust_reference import TrustRefusal, stage_declarative_package

ROOT = Path(__file__).resolve().parents[2]
INSPECTOR = os.environ.get("BMS_SDK_INSPECTOR")


class CatalogRepository(FixtureRepository):
    """Publish only generated, in-memory test targets with disposable keys."""

    def publish_catalog(self, version, index, entry, package, *, revoked=(),
                        delegated_catalog=False, include_package=True, wrong_index_signer=False):
        target_path = entry["packageTarget"]
        package_id = entry["preview"]["manifest"]["id"]
        self.publish(version=version, package=target_path, data=package,
                     publisher_scope=package_id, revoked=revoked, include_package=include_package)
        top = Metadata.from_bytes(self.fetcher.files[f"metadata/{version}.targets.json"]).signed
        publisher = Metadata.from_bytes(self.fetcher.files[f"metadata/{version}.publisher.json"]).signed
        index_target = TargetFile.from_data(CATALOG_TARGET, index, ["sha256"])
        if delegated_catalog:
            top.delegations.roles["publisher"].paths.append("catalog/*")
            publisher.targets[CATALOG_TARGET] = index_target
        else:
            top.targets[CATALOG_TARGET] = index_target
        roles = {"targets": top, "publisher": publisher}
        signed = {role: sign(payload, [self.wrong] if role == "targets" and wrong_index_signer
                             else self.signers[role]) for role, payload in roles.items()}
        snapshot = Snapshot(version=version, expires=self.expiry,
                            meta={role + ".json": MetaFile.from_data(version, data, ["sha256"])
                                  for role, data in signed.items()})
        signed["snapshot"] = sign(snapshot, self.signers["snapshot"])
        timestamp = Timestamp(version=version, expires=self.expiry,
                              snapshot_meta=MetaFile.from_data(version, signed["snapshot"], ["sha256"]))
        signed["timestamp"] = sign(timestamp, self.signers["timestamp"])
        for role, data in signed.items():
            name = "timestamp.json" if role == "timestamp" else f"{version}.{role}.json"
            self.fetcher.files["metadata/" + name] = data
        self.fetcher.files[hashed_target(CATALOG_TARGET, index)] = index


def listing():
    return {
        "schemaVersion": 1,
        "authors": [{"name": "Example author", "role": "author"}],
        "summary": "Synthetic compact layout",
        "description": "Test-only reviewed source snapshot.",
        "category": "tabs",
        "tags": ["layout", "tabs"],
        "repository": "example-owner/example-mod",
        "documentationPath": "README.md",
        "changelogPath": "CHANGELOG.md",
        "compatibility": {"platforms": ["windows-x64"], "testedBraveBuilds": []},
        "dataUse": "No browser data; synthetic layout only.",
        "screenshots": [],
    }


class ListingTests(unittest.TestCase):
    def test_one_listing_may_name_windows_linux_or_both(self):
        for platforms in (["windows-x64"], ["linux-x64"], ["windows-x64", "linux-x64"]):
            value = listing()
            value["compatibility"]["platforms"] = platforms
            validate_listing(value)
        for platforms in ([], ["macos-arm64"], ["linux-x64", "linux-x64"], "linux-x64"):
            value = listing()
            value["compatibility"]["platforms"] = platforms
            with self.assertRaises(ValueError):
                validate_listing(value)

    def test_valid_and_invalid_listing(self):
        validate_listing(listing())
        for field, value in [
            ("schemaVersion", True), ("authors", [{"name": "x", "role": "maintainer"}]),
            ("authors", [{"name": "x", "role": "author"}, {"name": "X", "role": "author"}]),
            ("summary", "\u202eunsafe"), ("description", "x" * 8001),
            ("tags", ["a", "a"]), ("tags", ["bad tag"]), ("tags", [{}]),
            ("repository", "../private"), ("documentationPath", "docs/../README.md"),
            ("documentationPath", "docs/CON.md"), ("changelogPath", "docs/file.md:stream"),
            ("compatibility", {"platforms": ["linux"], "testedBraveBuilds": []}),
            ("screenshots", [{"path": "media/one.png", "alt": "Preview"}]),
            ("homepage", "https://example.invalid/"), ("verified", True),
        ]:
            with self.subTest(field=field, value=str(value)[:40]):
                obj = listing()
                obj[field] = value
                with self.assertRaises(CatalogRefusal):
                    validate_listing(obj)

    def test_strict_json_decode(self):
        for raw in (b'{"x":1,"x":2}', b'{"x":{"y":1,"y":2}}', b'{"x":NaN}',
                    b'{} trailing', b'\xff', b'[' * 5000, b" " * 65537):
            with self.subTest(raw=raw[:30]):
                with self.assertRaises(CatalogRefusal):
                    decode(raw)


@unittest.skipUnless(INSPECTOR, "Set BMS_SDK_INSPECTOR to the trusted built SDK")
class CatalogTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-catalog-test-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.source = self.root / "source"
        self.scratch = self.root / "scratch"
        self.metadata = self.root / "metadata"
        self.staging = self.root / "staging"
        for directory in (self.source, self.scratch, self.metadata, self.staging):
            directory.mkdir()
        self.inspector = Path(INSPECTOR)
        shutil.copytree(ROOT / "sdk" / "examples" / "compact-layout", self.source / "mod")
        self.listing = listing()
        self.listing_path = self.source / "listing.json"
        self.listing_path.write_bytes(canonical(self.listing))
        (self.source / "README.md").write_bytes(b"Reviewed test documentation.\n")
        (self.source / "CHANGELOG.md").write_bytes(b"Synthetic test release.\n")
        self.artifact = self.root / "compact-layout.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(self.source / "mod"), str(self.artifact)],
                       check=True, capture_output=True, timeout=15)
        self.package = self.artifact.read_bytes()
        self.preview = {
            "schemaVersion": 1, "kind": "unsigned-developer-preview",
            "manifest": decode((self.source / "mod" / "manifest.json").read_bytes()),
            "listing": self.listing,
            "artifact": {"name": self.artifact.name, "format": "BMSDEV01",
                         "bytes": len(self.package), "sha256": sha(self.package)},
            "files": [{"path": name, "bytes": len((self.source / name).read_bytes()),
                       "sha256": sha((self.source / name).read_bytes())}
                      for name in ("README.md", "CHANGELOG.md")],
        }
        self.preview_path = self.root / "preview.json"
        self.review = {
            "schemaVersion": 1, "kind": "synthetic-catalog-review",
            "repository": self.listing["repository"], "repositoryId": 100,
            "publisherId": 200, "commit": "a" * 40, "releaseId": 300, "assetId": 400,
            "approvedCapabilities": sorted(self.preview["manifest"]["capabilities"]),
            "sourceReviewed": True, "licenseReviewed": True, "decision": "accept-test-only",
            "packageSha256": sha(self.package), "listingSha256": sha(self.listing_path.read_bytes()),
            "previewSha256": "",
        }
        self.sync_preview()
        self.repo = CatalogRepository()

    def sync_preview(self):
        self.preview_path.write_bytes(canonical(self.preview))
        self.review["previewSha256"] = sha(self.preview_path.read_bytes())

    def prepare(self):
        return prepare_entry(source=self.source, artifact=self.artifact, preview=self.preview_path,
                             review_bytes=canonical(self.review), inspector=self.inspector,
                             scratch=self.scratch)

    def load(self):
        return load_signed_test_catalog(metadata_dir=self.metadata, scratch=self.scratch,
                                        pinned_root=self.repo.pinned_root, fetcher=self.repo.fetcher)

    def stage(self, entry):
        return stage_reviewed_test_package(selected_entry=entry, inspector=self.inspector,
                                           metadata_dir=self.metadata, staging_dir=self.staging,
                                           scratch=self.scratch, pinned_root=self.repo.pinned_root,
                                           fetcher=self.repo.fetcher)

    def test_actual_rebuild_and_canonical_catalog(self):
        entry, package = self.prepare()
        self.assertEqual(package, self.package)
        self.assertEqual(self.prepare(), (entry, package))
        index = build_index(1, [entry])
        self.assertEqual(parse_index(index)["entries"], [entry])
        self.assertFalse(entry["activationAuthorized"])
        self.assertEqual(entry["verifiedBraveBuilds"], [])
        self.assertEqual(list(self.scratch.iterdir()), [])
        with self.assertRaises(CatalogRefusal):
            build_index(1, [entry, entry])
        with self.assertRaises(CatalogRefusal):
            parse_index(index + b"\n")

    def test_review_required_and_bound_to_exact_bytes(self):
        for key, value in (("decision", "approved"), ("sourceReviewed", False),
                           ("licenseReviewed", False), ("repository", "other-owner/other-mod"),
                           ("repositoryId", True), ("commit", "0" * 40),
                           ("approvedCapabilities", []), ("previewSha256", "b" * 64),
                           ("listingSha256", "b" * 64), ("packageSha256", "b" * 64)):
            with self.subTest(field=key):
                old = self.review[key]
                self.review[key] = value
                with self.assertRaises(CatalogRefusal):
                    self.prepare()
                self.review[key] = old

    def test_prepared_review_binds_canonical_projection_of_reviewed_source(self):
        listing = json.dumps(self.listing, indent=2).encode()
        preview = json.dumps(self.preview, indent=2).encode()
        self.listing_path.write_bytes(listing)
        self.preview_path.write_bytes(preview)
        self.review.update(listingSha256=sha(listing), previewSha256=sha(preview))

        entry, package = self.prepare()
        expected = dict(self.review, listingSha256=sha(canonical(self.listing)),
                        previewSha256=sha(canonical(self.preview)))
        self.assertEqual(package, self.package)
        self.assertEqual(entry["review"], expected)

    def test_author_cannot_forge_catalog_fields(self):
        self.preview["activationAuthorized"] = True
        self.sync_preview()
        with self.assertRaises(CatalogRefusal):
            self.prepare()

    def test_changed_listing_or_document_refused(self):
        path = self.source / "README.md"
        original = path.read_bytes()
        path.write_bytes(b"Changed documentation.")
        with self.assertRaises(CatalogRefusal):
            self.prepare()
        path.write_bytes(original)
        self.listing_path.write_bytes(canonical(self.listing) + b" ")
        with self.assertRaises(CatalogRefusal):
            self.prepare()

    def test_duplicate_or_extra_document_inventory_refused(self):
        self.preview["files"] = [self.preview["files"][0]] * 2
        self.sync_preview()
        with self.assertRaises(CatalogRefusal):
            self.prepare()

    def test_changed_source_even_with_forged_review_digests_refused(self):
        layout_path = self.source / "mod" / "layout.json"
        layout = decode(layout_path.read_bytes())
        layout["tabHeightPx"] = 48 if layout["tabHeightPx"] != 48 else 28
        layout_path.write_bytes(canonical(layout))
        with self.assertRaisesRegex(CatalogRefusal, "not reproducible"):
            self.prepare()

    def test_wrong_package_even_with_matching_claims_refused(self):
        bad = self.package[:-1] + bytes([self.package[-1] ^ 1])
        self.artifact.write_bytes(bad)
        self.preview["artifact"]["sha256"] = sha(bad)
        self.review["packageSha256"] = sha(bad)
        self.sync_preview()
        with self.assertRaisesRegex(CatalogRefusal, "not reproducible"):
            self.prepare()

    def test_extra_source_entry_refused(self):
        (self.source / "mod" / "unexpected.exe").write_bytes(b"synthetic non-executable")
        with self.assertRaises(CatalogRefusal):
            self.prepare()

    @unittest.skipIf(os.name == "nt", "Unix symlink creation; Windows reparse checks in code")
    def test_linked_document_refused(self):
        outside = self.root / "elsewhere.md"
        outside.write_bytes((self.source / "README.md").read_bytes())
        (self.source / "README.md").unlink()
        (self.source / "README.md").symlink_to(outside)
        with self.assertRaises(CatalogRefusal):
            self.prepare()

    def test_index_rejects_unknown_or_authorized_fields(self):
        entry, _ = self.prepare()
        for field, value in (("activationAuthorized", True), ("verifiedBraveBuilds", ["1.2.3"]),
                             ("packageTarget", "../other.bms"), ("unreviewed", True)):
            with self.subTest(field=field):
                modified = copy.deepcopy(entry)
                modified[field] = value
                with self.assertRaises(CatalogRefusal):
                    validate_entry(modified)

    def switch_to_chooser(self):
        # The directory is a task-owned synthetic fixture created in setUp.
        shutil.rmtree(self.source / "mod")
        shutil.copytree(ROOT / "sdk" / "examples" / "file-chooser", self.source / "mod")
        self.artifact = self.root / "chooser.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(self.source / "mod"), str(self.artifact)],
                       check=True, capture_output=True, timeout=15)
        self.package = self.artifact.read_bytes()
        self.preview["manifest"] = decode((self.source / "mod" / "manifest.json").read_bytes())
        self.preview["artifact"] = {"name": self.artifact.name, "format": "BMSDEV02",
                                    "bytes": len(self.package), "sha256": sha(self.package)}
        self.review.update(kind="synthetic-host-chooser-review",
                           approvedCapabilities=["ui.file-chooser"],
                           packageSha256=sha(self.package))
        self.sync_preview()

    def test_chooser_signed_catalog_stage_and_revoke(self):
        self.switch_to_chooser()
        entry, package = self.prepare()
        self.assertTrue(package.startswith(b"BMSDEV02"))
        self.assertFalse(entry["activationAuthorized"])
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package)
        self.assertEqual(self.load()["entries"], [entry])
        staged = self.stage(entry)
        self.assertEqual(staged.path.read_bytes(), package)
        self.assertFalse(staged.activation_authorized)
        self.repo.publish_catalog(2, build_index(2, [entry]), entry, package,
                                  revoked=[staged.sha256])
        self.assertEqual(self.load()["entries"], [])
        with self.assertRaisesRegex(CatalogRefusal, "no longer reviewed"):
            self.stage(entry)

    def test_chooser_requires_specific_review_and_exact_format(self):
        self.switch_to_chooser()
        entry, _ = self.prepare()
        for edit in (
            lambda e: e["review"].update(kind="synthetic-catalog-review"),
            lambda e: e["review"].update(approvedCapabilities=["ui.layout.tabs"]),
            lambda e: e["preview"]["artifact"].update(format="BMSDEV01"),
            lambda e: e["preview"]["manifest"]["capabilities"].append("ui.layout.tabs"),
            lambda e: e["preview"]["manifest"].update(settingsSchema="settings.schema.json"),
            lambda e: e["preview"]["listing"]["compatibility"].update(testedBraveBuilds=["158.1.100.59"]),
            lambda e: e.update(activationAuthorized=True),
        ):
            changed = copy.deepcopy(entry)
            edit(changed)
            with self.assertRaises(CatalogRefusal):
                validate_entry(changed)

    def test_chooser_rejects_unreviewed_policy_bytes(self):
        self.switch_to_chooser()
        policy_path = self.source / "mod" / "file-chooser.json"
        policy = decode(policy_path.read_bytes())
        policy["maxRecentSuggestions"] = 1
        policy_path.write_bytes(canonical(policy))
        with self.assertRaisesRegex(CatalogRefusal, "not reproducible"):
            self.prepare()

    def test_chooser_cannot_disguise_tab_bundle(self):
        tab_package = self.package
        self.switch_to_chooser()
        entry, _ = self.prepare()
        entry["preview"]["artifact"].update(bytes=len(tab_package), sha256=sha(tab_package))
        entry["review"]["packageSha256"] = sha(tab_package)
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, tab_package)
        with self.assertRaisesRegex(CatalogRefusal, "Unsupported catalog package format"):
            self.stage(entry)
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_new_sdk_formats_and_capabilities_not_implicitly_approved(self):
        entry, _ = self.prepare()
        unsupported = copy.deepcopy(entry)
        unsupported["preview"]["artifact"]["format"] = "BMSDEV02"
        with self.assertRaises(CatalogRefusal):
            validate_entry(unsupported)
        unsupported = copy.deepcopy(entry)
        unsupported["preview"]["manifest"]["capabilities"].append("ui.layout.rows")
        unsupported["review"]["approvedCapabilities"].append("ui.layout.rows")
        with self.assertRaises(CatalogRefusal):
            validate_entry(unsupported)

    def test_signed_catalog_cannot_mislabel_new_bundle_format(self):
        entry, _ = self.prepare()
        chooser = self.root / "chooser"
        shutil.copytree(ROOT / "sdk" / "examples" / "file-chooser", chooser)
        manifest = decode((chooser / "manifest.json").read_bytes())
        manifest["id"] = entry["preview"]["manifest"]["id"]
        manifest["version"] = entry["preview"]["manifest"]["version"]
        (chooser / "manifest.json").write_bytes(canonical(manifest))
        artifact = self.root / "chooser.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(chooser), str(artifact)],
                       check=True, capture_output=True, timeout=15)
        package = artifact.read_bytes()
        self.assertTrue(package.startswith(b"BMSDEV02"))
        # Even a validly signed synthetic index and target with matching
        # identity/version/digest cannot disguise a chooser as a tab layout.
        entry["preview"]["artifact"].update(bytes=len(package), sha256=sha(package))
        entry["review"]["packageSha256"] = sha(package)
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package)
        self.assertEqual(self.load()["entries"], [entry])
        with self.assertRaisesRegex(CatalogRefusal, "Unsupported catalog package format"):
            self.stage(entry)
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_signed_catalog_cannot_mislabel_actual_bundle_manifest(self):
        entry, _ = self.prepare()
        manifest_path = self.source / "mod" / "manifest.json"
        manifest = decode(manifest_path.read_bytes())
        manifest["name"] = "Different actual manifest"
        manifest_path.write_bytes(canonical(manifest))
        artifact = self.root / "other.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(self.source / "mod"), str(artifact)],
                       check=True, capture_output=True, timeout=15)
        package = artifact.read_bytes()
        entry["preview"]["artifact"].update(bytes=len(package), sha256=sha(package))
        entry["review"]["packageSha256"] = sha(package)
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package)
        with self.assertRaisesRegex(CatalogRefusal, "manifest differs from review"):
            self.stage(entry)
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_signed_catalog_stage_and_durable_revocation(self):
        entry, package = self.prepare()
        index = build_index(1, [entry])
        self.repo.publish_catalog(1, index, entry, package)
        self.assertEqual(self.load()["entries"], [entry])
        staged = self.stage(entry)
        self.assertEqual(staged.path.read_bytes(), package)
        self.assertEqual(staged.sha256, entry["preview"]["artifact"]["sha256"])
        self.assertFalse(staged.activation_authorized)
        # Keep the old catalog entry and package in a newer repository:
        # current revocation policy takes precedence over the cached listing.
        self.repo.publish_catalog(2, build_index(2, [entry]), entry, package,
                                  revoked=[staged.sha256])
        self.assertEqual(self.load()["entries"], [])
        with self.assertRaisesRegex(CatalogRefusal, "no longer reviewed"):
            self.stage(entry)
        # An accidental removal from revocation policy cannot revive it.
        self.repo.publish_catalog(3, build_index(3, [entry]), entry, package)
        self.assertEqual(self.load()["entries"], [])
        with self.assertRaisesRegex(CatalogRefusal, "no longer reviewed"):
            self.stage(entry)
        # Even bypassing the display layer cannot stage a revoked digest.
        with self.assertRaises(TrustRefusal):
            stage_declarative_package(inspector=self.inspector, metadata_dir=self.metadata,
                                      staging_dir=self.staging, pinned_root=self.repo.pinned_root,
                                      fetcher=self.repo.fetcher, target_path=entry["packageTarget"])
        self.assertEqual(staged.path.read_bytes(), package)

    def test_delegated_catalog_is_refused(self):
        entry, package = self.prepare()
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package, delegated_catalog=True)
        with self.assertRaisesRegex(CatalogRefusal, "top-level"):
            self.load()

    def test_catalog_target_bytes_and_package_metadata_binding(self):
        entry, package = self.prepare()
        index = build_index(1, [entry])
        self.repo.publish_catalog(1, index, entry, package)
        self.repo.fetcher.files[hashed_target(CATALOG_TARGET, index)] = index.replace(b"tabs", b"xxxx")
        with self.assertRaises(RepositoryError):
            self.load()
        self.repo.publish_catalog(2, build_index(2, [entry]), entry, package + b"x")
        with self.assertRaisesRegex(CatalogRefusal, "authenticated target"):
            self.load()
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_missing_target_and_wrong_catalog_signer(self):
        entry, package = self.prepare()
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package, include_package=False)
        with self.assertRaises(TrustRefusal):
            self.load()
        self.repo.publish_catalog(2, build_index(2, [entry]), entry, package, wrong_index_signer=True)
        with self.assertRaises(RepositoryError):
            self.load()

    def test_old_signed_catalog_metadata_cannot_replay(self):
        entry, package = self.prepare()
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package)
        self.assertEqual(self.load()["revision"], 1)
        old = self.repo.fetcher.files["metadata/timestamp.json"]
        self.repo.publish_catalog(2, build_index(2, [entry]), entry, package)
        self.assertEqual(self.load()["revision"], 2)
        self.repo.fetcher.files["metadata/timestamp.json"] = old
        with self.assertRaises(RepositoryError):
            self.load()

    def test_new_metadata_cannot_reuse_old_catalog_revision(self):
        entry, package = self.prepare()
        self.repo.publish_catalog(2, build_index(1, [entry]), entry, package)
        with self.assertRaisesRegex(CatalogRefusal, "revision differs"):
            self.load()

    def test_selected_entry_must_match_current_review(self):
        entry, package = self.prepare()
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package)
        selected = copy.deepcopy(entry)
        selected["preview"]["listing"]["summary"] = "Changed local display selection"
        with self.assertRaisesRegex(CatalogRefusal, "no longer reviewed"):
            self.stage(selected)
        self.assertEqual(list(self.staging.iterdir()), [])

    def test_removed_catalog_listing_refuses_old_selection(self):
        entry, package = self.prepare()
        self.repo.publish_catalog(1, build_index(1, [entry]), entry, package)
        self.assertEqual(self.load()["entries"], [entry])
        # Publisher still has its target, but the trusted catalog removed it.
        self.repo.publish_catalog(2, build_index(2, []), entry, package)
        with self.assertRaisesRegex(CatalogRefusal, "no longer reviewed"):
            self.stage(entry)
        self.assertEqual(list(self.staging.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
