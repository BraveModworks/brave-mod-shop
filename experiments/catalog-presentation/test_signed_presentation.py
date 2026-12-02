"""Synthetic TUF presentation publication and retrieval; no production keys."""
import copy
import os
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from tuf.api.exceptions import RepositoryError
from tuf.api.metadata import Metadata, MetaFile, Snapshot, TargetFile, Timestamp

from catalog_reference import CatalogRefusal, build_index, canonical, decode, sha
from presentation import PreparedPresentation
from presentation_sidecar import prepare_sidecar, sidecar_target, validate_sidecar, verify_derivative
from signed_presentation import load_signed_presentation
from isolated_decoder import IsolatedDecoder
from test_catalog_reference import CatalogRepository
from test_presentation import fixture, prepare, repin
from test_trust_reference import hashed_target, sign
from trust_reference import TrustRefusal


class PresentationRepository(CatalogRepository):
    def publish_presentation(self, revision, entry, package, targets, *, revoked=(),
                             remove_entry=False, delegated=False, substitute=None):
        entries = [] if remove_entry else [entry]
        self.publish_catalog(revision, build_index(revision, entries), entry, package, revoked=revoked)
        top = Metadata.from_bytes(self.fetcher.files[f"metadata/{revision}.targets.json"]).signed
        publisher = Metadata.from_bytes(self.fetcher.files[f"metadata/{revision}.publisher.json"]).signed
        for path, data in targets.items():
            raw = substitute.get(path, data) if substitute else data
            target = TargetFile.from_data(path, raw, ["sha256"])
            if delegated and path.endswith(".png"):
                top.delegations.roles["publisher"].paths.append("presentation/*")
                publisher.targets[path] = target
            else:
                top.targets[path] = target
            self.fetcher.files[hashed_target(path, raw)] = raw
        signed = {"targets": sign(top, self.signers["targets"]),
                  "publisher": sign(publisher, self.signers["publisher"])}
        snapshot = Snapshot(version=revision, expires=self.expiry,
                            meta={name + ".json": MetaFile.from_data(revision, raw, ["sha256"])
                                  for name, raw in signed.items()})
        signed["snapshot"] = sign(snapshot, self.signers["snapshot"])
        timestamp = Timestamp(version=revision, expires=self.expiry,
                              snapshot_meta=MetaFile.from_data(revision, signed["snapshot"], ["sha256"]))
        signed["timestamp"] = sign(timestamp, self.signers["timestamp"])
        for name, raw in signed.items():
            filename = "timestamp.json" if name == "timestamp" else f"{revision}.{name}.json"
            self.fetcher.files["metadata/" + filename] = raw


def make_entry(listing, preview, review):
    base = {k: v for k, v in listing.items() if k not in ("icon", "screenshots")}
    base_preview = {**preview, "listing": base,
                    "files": [item for item in preview["files"] if not item["path"].startswith("media/")]}
    base_review = {**review, "listingSha256": sha(canonical(base)),
                   "previewSha256": sha(canonical(base_preview))}
    manifest = base_preview["manifest"]
    return {"preview": base_preview, "review": base_review,
            "packageTarget": f"mods/{manifest['id']}/{manifest['version']}.bms",
            "verifiedBraveBuilds": [], "activationAuthorized": False}


def approval(entry, prepared):
    return {"schemaVersion": 1, "kind": "synthetic-presentation-review",
            "entrySha256": sha(canonical(entry)), "preparedSha256": sha(prepared.index),
            "privacyReviewed": True, "licenseReviewed": True, "decision": "accept-test-only"}


class SignedPresentationTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-presentation-trust-")
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name).resolve()
        self.metadata, self.scratch = root / "metadata", root / "scratch"
        self.metadata.mkdir()
        self.scratch.mkdir()
        self.repo = PresentationRepository()
        self.listing, self.preview, self.review, self.source = fixture()
        self.package = b"Synthetic opaque package target" * 4
        self.preview["artifact"].update(bytes=len(self.package), sha256=sha(self.package))
        self.review["packageSha256"] = sha(self.package)
        repin(self.listing, self.preview, self.review)
        self.entry = make_entry(self.listing, self.preview, self.review)
        self.prepared = prepare(self.listing, self.preview, self.review, self.source)
        self.approval = approval(self.entry, self.prepared)

    def targets(self, revision=1, **changes):
        args = dict(entry=self.entry, revision=revision, prepared=self.prepared,
                    listing_bytes=canonical(self.listing), preview_bytes=canonical(self.preview),
                    review_bytes=canonical(self.review), approval_bytes=canonical(self.approval))
        args.update(changes)
        return prepare_sidecar(**args)

    def load(self, entry=None):
        return load_signed_presentation(
            selected_entry=self.entry if entry is None else entry, metadata_dir=self.metadata,
            scratch=self.scratch, pinned_root=self.repo.pinned_root, fetcher=self.repo.fetcher)

    def publish(self, revision=1, targets=None, **kwargs):
        self.repo.publish_presentation(revision, self.entry, self.package,
                                       self.targets(revision) if targets is None else targets, **kwargs)

    def test_signed_exact_media_and_documents(self):
        self.publish()
        envelope, blobs = self.load()
        self.assertEqual(envelope["prepared"], decode(self.prepared.index))
        self.assertEqual(blobs, dict(self.prepared.blobs))
        self.assertEqual(envelope["revision"], 1)
        self.assertFalse(envelope["prepared"]["activationAuthorized"])
        self.assertEqual(list(self.scratch.iterdir()), [])

    @unittest.skipUnless(os.environ.get("BMS_DECODER_IMAGE"), "Linux CI uses the isolated decoder")
    def test_isolated_worker_to_signed_catalog(self):
        decoder = IsolatedDecoder(os.environ["BMS_DECODER_IMAGE"])
        prepared = prepare(self.listing, self.preview, self.review, self.source, decoder)
        targets = self.targets(prepared=prepared,
                               approval_bytes=canonical(approval(self.entry, prepared)))
        self.publish(targets=targets)
        envelope, blobs = self.load()
        self.assertEqual(envelope["prepared"], decode(prepared.index))
        self.assertEqual(blobs, dict(prepared.blobs))

    def test_approval_requires_exact_entry_and_derivatives(self):
        for field, value in (("privacyReviewed", False), ("licenseReviewed", False),
                             ("preparedSha256", "a" * 64), ("entrySha256", "b" * 64),
                             ("decision", "accept-production")):
            with self.subTest(field=field):
                forged = {**self.approval, field: value}
                with self.assertRaises(CatalogRefusal):
                    self.targets(approval_bytes=canonical(forged))

    def test_media_review_cannot_change_package_or_provenance(self):
        for field, value in (("publisherId", 123), ("commit", "c" * 40), ("packageSha256", "0" * 64)):
            with self.subTest(field=field):
                forged = {**self.review, field: value}
                with self.assertRaises(CatalogRefusal):
                    self.targets(review_bytes=canonical(forged))

    def test_changed_document_or_undeclared_media_refused(self):
        index = decode(self.prepared.index)
        index["documents"][0]["sourceSha256"] = "0" * 64
        changed = PreparedPresentation(canonical(index), self.prepared.blobs)
        with self.assertRaises(CatalogRefusal):
            self.targets(prepared=changed, approval_bytes=canonical(approval(self.entry, changed)))
        index = decode(self.prepared.index)
        index["images"][0]["alt"] = "Different reviewed alt"
        changed = PreparedPresentation(canonical(index), self.prepared.blobs)
        with self.assertRaises(CatalogRefusal):
            self.targets(prepared=changed, approval_bytes=canonical(approval(self.entry, changed)))

    def test_signed_role_must_bind_exact_asset_digest(self):
        targets = self.targets()
        name = next(name for name in targets if name.endswith(".png"))
        self.publish(targets=targets, substitute={name: b"wrong signed data"})
        with self.assertRaises(CatalogRefusal):
            self.load()
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_tampered_asset_refused_even_with_valid_metadata(self):
        targets = self.targets()
        name = next(name for name in targets if name.endswith(".png"))
        self.publish(targets=targets)
        raw = targets[name]
        self.repo.fetcher.files[hashed_target(name, raw)] = raw[:-1] + bytes([raw[-1] ^ 1])
        with self.assertRaises(RepositoryError):
            self.load()

    def test_delegated_media_authority_refused(self):
        self.publish(delegated=True)
        with self.assertRaises(CatalogRefusal):
            self.load()

    def test_revocation_and_withdrawal_refuse_previously_loaded_media(self):
        self.publish()
        self.load()
        self.publish(2, revoked=[sha(self.package)])
        with self.assertRaises(CatalogRefusal):
            self.load()
        self.publish(3, revoked=[])
        with self.assertRaises(CatalogRefusal):
            self.load()

    def test_withdrawn_sidecar_never_serves_cached_media(self):
        self.publish()
        self.load()
        self.publish(2, targets={})
        with self.assertRaises(CatalogRefusal):
            self.load()

    def test_stale_sidecar_revision_refused(self):
        self.publish()
        self.load()
        self.publish(2, targets=self.targets(1))
        with self.assertRaisesRegex(CatalogRefusal, "revision"):
            self.load()

    def test_removed_entry_refused(self):
        self.publish()
        self.load()
        self.publish(2, remove_entry=True)
        with self.assertRaises(CatalogRefusal):
            self.load()

    def test_revoked_during_download_returns_no_media(self):
        targets = self.targets()
        self.publish(targets=targets)
        name = next(name for name in targets if name.endswith(".png"))
        target_url = hashed_target(name, targets[name])
        original_fetch = self.repo.fetcher._fetch
        advanced = False

        def racing_fetch(url):
            nonlocal advanced
            yield from original_fetch(url)
            if not advanced and url.endswith(target_url):
                advanced = True
                self.publish(2, revoked=[sha(self.package)])

        with patch.object(self.repo.fetcher, "_fetch", side_effect=racing_fetch):
            with self.assertRaises(CatalogRefusal):
                self.load()
        self.assertTrue(advanced)
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_derived_png_rejects_signed_arbitrary_bytes(self):
        index = decode(self.prepared.index)
        item = index["images"][0]
        malicious = b"not a generated PNG"
        item.update(sha256=sha(malicious), bytes=len(malicious),
                    targetPath=f"presentation/{sha(malicious)}.png")
        with self.assertRaises(CatalogRefusal):
            verify_derivative(item, malicious)

    def test_sidecar_canonical_and_selection_binding(self):
        raw = self.targets()[sidecar_target(self.entry)]
        with self.assertRaises(CatalogRefusal):
            validate_sidecar(raw + b" ", self.entry, 1)
        other = copy.deepcopy(self.entry)
        other["review"]["releaseId"] += 1
        with self.assertRaises(CatalogRefusal):
            validate_sidecar(raw, other, 1)


if __name__ == "__main__":
    unittest.main()
