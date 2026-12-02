"""Real SDK and test TUF integration with synthetic GitHub API responses."""
import base64
from copy import deepcopy
from dataclasses import replace
import os
from pathlib import Path
import subprocess
import shutil
import tempfile
import unittest

from catalog_reference import (
    CatalogRefusal, build_index, canonical, decode, load_signed_test_catalog,
    sha, stage_reviewed_test_package,
)
from github_provenance import ProvenanceRefusal, ReviewPin
from catalog_review_binding import (
    MAX_REVIEW_REQUESTS, bind_reviewed_test_entry, git_object_id,
)
from test_catalog_reference import CatalogRepository, listing

ROOT = Path(__file__).resolve().parents[2]
INSPECTOR = os.environ.get("BMS_SDK_INSPECTOR")
COMMIT = "a" * 40


def blob_record(raw):
    oid = git_object_id("blob", raw)
    return oid, {"sha": oid, "size": len(raw), "encoding": "base64",
                 "content": base64.encodebytes(raw).decode("ascii")}


class GitFixture:
    def __init__(self, pin, files, modes=None):
        self.pin = pin
        self.prefix = "/repos/" + pin.repository
        self.responses = {}
        self.calls = []
        modes = modes or {}
        root = {}
        for path, raw in files.items():
            node = root
            parts = path.split("/")
            for component in parts[:-1]:
                node = node.setdefault(component, {})
            node[parts[-1]] = (raw, modes.get(path, "100644"))

        def tree(node):
            entries = []
            records = []
            for name, value in node.items():
                if type(value) is dict:
                    oid = tree(value)
                    entry = {"path": name, "type": "tree", "mode": "040000", "sha": oid}
                else:
                    raw, mode = value
                    oid, blob = blob_record(raw)
                    self.responses[self.prefix + "/git/blobs/" + oid] = blob
                    entry = {"path": name, "type": "blob", "mode": mode, "sha": oid, "size": len(raw)}
                entries.append(entry)
                encoded = name.encode("utf-8")
                records.append((encoded + (b"/" if entry["type"] == "tree" else b""),
                                entry["mode"].lstrip("0").encode("ascii") + b" " + encoded
                                + b"\0" + bytes.fromhex(entry["sha"])))
            oid = git_object_id("tree", b"".join(raw for _, raw in sorted(records)))
            self.responses[self.prefix + "/git/trees/" + oid] = {
                "sha": oid, "tree": entries, "truncated": False}
            return oid

        self.root = tree(root)
        self.commit_path = self.prefix + "/git/commits/" + pin.commit
        self.ref_path = self.prefix + "/git/ref/tags/" + pin.tag
        self.release_path = self.prefix + f"/releases/{pin.release_id}"
        asset = {"id": pin.asset_id, "name": pin.asset_name, "state": "uploaded",
                 "size": pin.package_bytes, "digest": "sha256:" + pin.package_sha256}
        self.responses.update({
            self.prefix: {"full_name": pin.repository, "id": pin.repository_id,
                          "owner": {"id": pin.publisher_id, "login": pin.repository.split("/")[0]},
                          "private": False, "visibility": "public", "disabled": False, "archived": False},
            self.release_path: {"id": pin.release_id, "tag_name": pin.tag, "draft": False,
                                "prerelease": False, "immutable": True, "published_at": "2026-01-01",
                                "assets": [deepcopy(asset)]},
            self.ref_path: {"ref": "refs/tags/" + pin.tag,
                            "object": {"type": "commit", "sha": pin.commit}},
            self.commit_path: {"sha": pin.commit, "tree": {"sha": self.root}},
            self.prefix + f"/releases/assets/{pin.asset_id}": asset,
        })

    def get(self, path):
        self.calls.append(path)
        return deepcopy(self.responses[path])


@unittest.skipUnless(INSPECTOR, "Set BMS_SDK_INSPECTOR to the trusted built SDK")
class BindingTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="bms-bound-review-test-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.scratch = self.root / "scratch"
        self.scratch.mkdir()
        self.inspector = Path(INSPECTOR)
        self.mod = ROOT / "sdk" / "examples" / "compact-layout"
        self.artifact = self.root / "compact-layout.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(self.mod), str(self.artifact)],
                       check=True, capture_output=True, timeout=15)
        self.package = self.artifact.read_bytes()
        self.listing = listing()
        self.manifest = decode((self.mod / "manifest.json").read_bytes())
        self.files = {
            "listing.json": canonical(self.listing),
            "README.md": b"Reviewed documentation.\n",
            "CHANGELOG.md": b"Reviewed release notes.\n",
        }
        self.files.update({"mod/" + p.name: p.read_bytes() for p in self.mod.iterdir() if p.is_file()})
        self.p = {
            "schemaVersion": 1, "kind": "unsigned-developer-preview",
            "manifest": self.manifest, "listing": self.listing,
            "artifact": {"name": self.artifact.name, "format": "BMSDEV01",
                         "bytes": len(self.package), "sha256": sha(self.package)},
            "files": [{"path": name, "bytes": len(self.files[name]), "sha256": sha(self.files[name])}
                      for name in ("README.md", "CHANGELOG.md")],
        }
        self.preview = self.root / "preview.json"
        self.preview.write_bytes(canonical(self.p))
        self.review = {
            "schemaVersion": 1, "kind": "synthetic-catalog-review", "decision": "accept-test-only",
            "repository": self.listing["repository"], "repositoryId": 100, "publisherId": 200,
            "commit": COMMIT, "releaseId": 300, "assetId": 400,
            "packageSha256": sha(self.package), "listingSha256": sha(self.files["listing.json"]),
            "previewSha256": sha(self.preview.read_bytes()),
            "approvedCapabilities": sorted(self.manifest["capabilities"]),
            "sourceReviewed": True, "licenseReviewed": True,
        }
        version = self.manifest["version"]
        self.pin = ReviewPin(self.listing["repository"], 100, 200, COMMIT, version, "v" + version,
                             300, 400, self.artifact.name, len(self.package), sha(self.package))
        self.fixture = GitFixture(self.pin, self.files)

    def bind(self, *, pin=None, getter=None):
        return bind_reviewed_test_entry(
            pin=pin or self.pin, artifact=self.artifact, preview=self.preview,
            review_bytes=canonical(self.review), inspector=self.inspector,
            scratch=self.scratch, _get=getter or self.fixture.get)

    def test_provider_to_sdk_to_signed_test_catalog_and_revocation(self):
        entry, package, evidence = self.bind()
        self.assertEqual(package, self.package)
        self.assertEqual(evidence["entrySha256"], sha(canonical(entry)))
        self.assertEqual(evidence["reviewSha256"], sha(canonical(self.review)))
        self.assertEqual(evidence["commitTree"], self.fixture.root)
        self.assertEqual({f["path"]: f["sha256"] for f in evidence["sourceFiles"]},
                         {path: sha(raw) for path, raw in self.files.items()})
        self.assertTrue(evidence["artifactBytesVerified"])
        self.assertTrue(evidence["sdkRebuildMatched"])
        self.assertFalse(evidence["activationAuthorized"])
        self.assertFalse(evidence["signatureVerified"])
        self.assertFalse(entry["activationAuthorized"])
        self.assertLessEqual(len(self.fixture.calls), MAX_REVIEW_REQUESTS)
        self.assertEqual(list(self.scratch.iterdir()), [])
        self.assertEqual(self.bind(), (entry, package, evidence))
        repo = CatalogRepository()
        metadata = self.root / "metadata"
        staging = self.root / "staging"
        metadata.mkdir()
        staging.mkdir()
        index = build_index(1, [entry])
        repo.publish_catalog(1, index, entry, package)
        common = dict(metadata_dir=metadata, scratch=self.scratch,
                      pinned_root=repo.pinned_root, fetcher=repo.fetcher)
        self.assertEqual(load_signed_test_catalog(**common)["entries"], [entry])
        staged = stage_reviewed_test_package(selected_entry=entry, inspector=self.inspector,
                                             staging_dir=staging, **common)
        self.assertEqual(staged.path.read_bytes(), package)
        self.assertFalse(staged.activation_authorized)
        repo.publish_catalog(2, build_index(2, [entry]), entry, package, revoked=[sha(package)])
        self.assertEqual(load_signed_test_catalog(**common)["entries"], [])
        with self.assertRaises(CatalogRefusal):
            stage_reviewed_test_package(selected_entry=entry, inspector=self.inspector,
                                        staging_dir=staging, **common)

    def switch_to_chooser(self):
        self.mod = self.root / "chooser-source"
        shutil.copytree(ROOT / "sdk" / "examples" / "file-chooser", self.mod)
        (self.mod / "LICENSE").write_bytes(b"Synthetic test license.\n")
        self.artifact = self.root / "chooser.bmsdev"
        subprocess.run([str(self.inspector), "pack", str(self.mod), str(self.artifact)],
                       check=True, capture_output=True, timeout=15)
        self.package = self.artifact.read_bytes()
        self.manifest = decode((self.mod / "manifest.json").read_bytes())
        self.files = {path: raw for path, raw in self.files.items() if not path.startswith("mod/")}
        self.files.update({"mod/" + p.name: p.read_bytes() for p in self.mod.iterdir() if p.is_file()})
        self.p.update(manifest=self.manifest, artifact={
            "name": self.artifact.name, "format": "BMSDEV02",
            "bytes": len(self.package), "sha256": sha(self.package)})
        self.preview.write_bytes(canonical(self.p))
        self.review.update(kind="synthetic-host-chooser-review",
                           approvedCapabilities=["ui.file-chooser"],
                           packageSha256=sha(self.package),
                           previewSha256=sha(self.preview.read_bytes()))
        version = self.manifest["version"]
        self.pin = replace(self.pin, version=version, tag="v" + version,
                           asset_name=self.artifact.name, package_bytes=len(self.package),
                           package_sha256=sha(self.package))
        self.fixture = GitFixture(self.pin, self.files)

    def test_chooser_source_binding_preserves_review_boundary(self):
        self.switch_to_chooser()
        entry, package, evidence = self.bind()
        self.assertTrue(package.startswith(b"BMSDEV02"))
        self.assertEqual(package, self.package)
        self.assertFalse(entry["activationAuthorized"])
        self.assertFalse(evidence["activationAuthorized"])
        self.assertTrue(evidence["sdkRebuildMatched"])
        self.assertIn("mod/file-chooser.json", {f["path"] for f in evidence["sourceFiles"]})
        self.review["kind"] = "synthetic-catalog-review"
        self.fixture.calls.clear()
        with self.assertRaises(CatalogRefusal):
            self.bind()
        self.assertEqual(self.fixture.calls, [])

    def test_chooser_source_rejects_wrong_payload_and_settings(self):
        self.switch_to_chooser()
        for name in ("layout.json", "settings.schema.json"):
            files = dict(self.files)
            files["mod/" + name] = b"{}"
            self.fixture = GitFixture(self.pin, files)
            with self.subTest(name=name), self.assertRaisesRegex(ProvenanceRefusal, "Unexpected SDK source"):
                self.bind()
        files = dict(self.files)
        del files["mod/file-chooser.json"]
        self.fixture = GitFixture(self.pin, files)
        with self.assertRaisesRegex(ProvenanceRefusal, "Unexpected SDK source"):
            self.bind()

    def test_pin_mismatch_refused_before_network(self):
        for changed in (replace(self.pin, repository_id=101), replace(self.pin, publisher_id=201),
                        replace(self.pin, release_id=301), replace(self.pin, asset_id=401),
                        replace(self.pin, commit="b" * 40),
                        replace(self.pin, version="9.0.0", tag="v9.0.0"),
                        replace(self.pin, package_sha256="d" * 64)):
            with self.subTest(pin=changed), self.assertRaises(ProvenanceRefusal):
                self.bind(pin=changed)
        self.assertEqual(self.fixture.calls, [])

    def test_review_or_preview_tampering_refused_before_network(self):
        self.review["sourceReviewed"] = False
        with self.assertRaises(CatalogRefusal):
            self.bind()
        self.review["sourceReviewed"] = True
        self.preview.write_bytes(self.preview.read_bytes() + b"\n")
        with self.assertRaises(ProvenanceRefusal):
            self.bind()
        self.assertEqual(self.fixture.calls, [])

    def test_release_bytes_tampered_before_network(self):
        self.artifact.write_bytes(self.package[:-1] + bytes([self.package[-1] ^ 1]))
        with self.assertRaisesRegex(ProvenanceRefusal, "artifact bytes"):
            self.bind()
        self.assertEqual(self.fixture.calls, [])

    def test_changed_git_listing_docs_or_layout_rejected(self):
        for path in ("listing.json", "README.md", "mod/layout.json"):
            with self.subTest(path=path):
                changed = dict(self.files)
                if path == "mod/layout.json":
                    layout = decode(changed[path])
                    layout["tabHeightPx"] = 48 if layout["tabHeightPx"] != 48 else 28
                    changed[path] = canonical(layout)
                else:
                    changed[path] += b"\n"
                self.fixture = GitFixture(self.pin, changed)
                with self.assertRaises((ProvenanceRefusal, CatalogRefusal)):
                    self.bind()
                self.assertEqual(list(self.scratch.iterdir()), [])

    def test_unexpected_or_missing_source_files(self):
        for change in ("extra", "license"):
            files = dict(self.files)
            if change == "extra":
                files["mod/extra.bin"] = b"synthetic"
            else:
                del files["mod/LICENSE"]
            self.fixture = GitFixture(self.pin, files)
            with self.subTest(change=change), self.assertRaises(ProvenanceRefusal):
                self.bind()

    def test_symlink_or_executable_refused(self):
        for mode in ("120000", "100755"):
            self.fixture = GitFixture(self.pin, self.files, {"mod/layout.json": mode})
            with self.subTest(mode=mode), self.assertRaisesRegex(ProvenanceRefusal, "regular blob"):
                self.bind()

    def test_case_alias_and_unsafe_tree_name(self):
        for name in ("readme.md", "untrusted:stream"):
            files = dict(self.files)
            files[name] = b"synthetic"
            self.fixture = GitFixture(self.pin, files)
            with self.subTest(name=name), self.assertRaises(ProvenanceRefusal):
                self.bind()

    def test_tree_truncated_or_tampered(self):
        path = self.fixture.prefix + "/git/trees/" + self.fixture.root
        self.fixture.responses[path]["truncated"] = True
        with self.assertRaisesRegex(ProvenanceRefusal, "truncated"):
            self.bind()
        self.fixture.responses[path]["truncated"] = False
        self.fixture.responses[path]["tree"][0]["sha"] = "b" * 40
        with self.assertRaisesRegex(ProvenanceRefusal, "tree bytes"):
            self.bind()

    def test_blob_invalid_base64_or_substituted_bytes(self):
        oid, _ = blob_record(self.files["listing.json"])
        path = self.fixture.prefix + "/git/blobs/" + oid
        original = self.fixture.responses[path]["content"]
        for value in ("!!!!", base64.b64encode(b"x" * len(self.files["listing.json"])).decode("ascii")):
            self.fixture.responses[path]["content"] = value
            with self.subTest(value=value[:10]), self.assertRaises(ProvenanceRefusal):
                self.bind()
        self.fixture.responses[path]["content"] = original

    def test_provider_withdrawal_after_rebuild_refuses(self):
        def get(path):
            record = self.fixture.get(path)
            if path == self.fixture.release_path and self.fixture.calls.count(path) >= 3:
                record["immutable"] = False
            return record
        with self.assertRaises(ProvenanceRefusal):
            self.bind(getter=get)
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_commit_tree_changed_after_rebuild_refuses(self):
        def get(path):
            record = self.fixture.get(path)
            if path == self.fixture.commit_path and self.fixture.calls.count(path) >= 4:
                record["tree"]["sha"] = "e" * 40
            return record
        with self.assertRaisesRegex(ProvenanceRefusal, "Commit tree changed"):
            self.bind(getter=get)
        self.assertEqual(list(self.scratch.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
