"""Bind provider metadata, reviewed source bytes and an SDK rebuild (test only).

The caller supplies reviewer-owned pins and a synthetic catalog review decision.
The provider cannot grant review or activation authority. No author scripts or
binary downloads are performed by this harness.
"""
from __future__ import annotations

import base64
import binascii
import hashlib
from pathlib import Path
import tempfile

from catalog_reference import (
    MAX_BUNDLE, MAX_JSON, RESERVED, canonical, decode, read, regular,
    allowed_mod_files, prepare_entry, sha, validate_preview, validate_review,
)
from github_provenance import (
    SHA, ReviewPin, ProvenanceRefusal, get_public_json, integer, matches, obj,
    require, verify_reviewed_release,
)

MAX_REVIEW_REQUESTS = 48
MAX_TREE_ENTRIES = 1024
MAX_PATH_COMPONENTS = 8


def git_object_id(kind, data):
    # Git object identity check only. Reviewed content is bound separately by
    # SHA-256 and exact byte comparison, not by SHA-1 as a trust primitive.
    header = f"{kind} {len(data)}\0".encode("ascii")
    return hashlib.sha1(header + data, usedforsecurity=False).hexdigest()


class CommitSource:
    """Read bounded Git trees and blobs from a single pinned public commit."""

    def __init__(self, pin, request):
        self.request = request
        self.prefix = "/repos/" + pin.repository + "/git/"
        self.trees = {}
        commit = obj(request(self.prefix + "commits/" + pin.commit))
        require(commit.get("sha") == pin.commit, "Commit identity changed")
        self.root = obj(commit.get("tree")).get("sha")
        require(matches(self.root, SHA), "Missing commit tree identity")

    def tree(self, identity):
        require(matches(identity, SHA), "Invalid tree identity")
        if identity in self.trees:
            return self.trees[identity]
        response = obj(self.request(self.prefix + "trees/" + identity))
        require(response.get("sha") == identity and response.get("truncated") is False,
                "Missing, changed or truncated Git tree")
        entries = response.get("tree")
        require(type(entries) is list and len(entries) <= MAX_TREE_ENTRIES,
                "Git tree exceeds entry policy")
        result = {}
        folded = set()
        records = []
        for item in entries:
            item = obj(item)
            name, kind, mode, oid = (item.get(k) for k in ("path", "type", "mode", "sha"))
            require(type(name) is str and 0 < len(name) <= 255
                    and name not in (".", "..")
                    and not any(c in name for c in ("/", "\\", "\0", ":")),
                    "Unsafe Git tree name")
            require(name.casefold() not in folded, "Ambiguous Git tree name")
            require(matches(oid, SHA) and (kind, mode) in (
                ("tree", "040000"), ("blob", "100644"), ("blob", "100755"),
                ("blob", "120000"), ("commit", "160000")),
                "Invalid Git tree entry")
            if kind == "blob":
                require(integer(item.get("size"), 0, (1 << 53) - 1),
                        "Invalid Git blob length")
            try:
                encoded = name.encode("utf-8")
            except UnicodeError as exc:
                raise ProvenanceRefusal("Invalid Git tree name encoding") from exc
            folded.add(name.casefold())
            result[name] = item
            records.append((encoded + (b"/" if kind == "tree" else b""),
                            mode.lstrip("0").encode("ascii") + b" " + encoded
                            + b"\0" + bytes.fromhex(oid)))
        payload = b"".join(data for _, data in sorted(records))
        require(git_object_id("tree", payload) == identity, "Git tree bytes do not match identity")
        self.trees[identity] = result
        return result

    def locate(self, relative):
        parts = relative.split("/")
        require(1 <= len(parts) <= MAX_PATH_COMPONENTS
                and all(part not in ("", ".", "..") for part in parts),
                "Source path exceeds policy")
        tree_id = self.root
        for component in parts[:-1]:
            entry = self.tree(tree_id).get(component)
            require(entry is not None and entry["type"] == "tree"
                    and entry["mode"] == "040000", "Missing or non-directory source path")
            tree_id = entry["sha"]
        entry = self.tree(tree_id).get(parts[-1])
        require(entry is not None, "Missing source file")
        return entry

    def blob(self, relative):
        entry = self.locate(relative)
        require(entry["type"] == "blob" and entry["mode"] == "100644"
                and integer(entry.get("size"), 1, MAX_JSON),
                "Source file is not a bounded non-executable regular blob")
        oid = entry["sha"]
        record = obj(self.request(self.prefix + "blobs/" + oid))
        require(record.get("sha") == oid and record.get("encoding") == "base64"
                and integer(record.get("size"), 1, MAX_JSON)
                and record["size"] == entry["size"], "Git blob metadata mismatch")
        encoded = record.get("content")
        require(type(encoded) is str and len(encoded) <= 2 * MAX_JSON,
                "Oversized or missing Git blob content")
        encoded = encoded.replace("\n", "").replace("\r", "")
        try:
            data = base64.b64decode(encoded, validate=True)
        except (ValueError, binascii.Error) as exc:
            raise ProvenanceRefusal("Invalid Git blob base64") from exc
        require(base64.b64encode(data).decode("ascii") == encoded
                and len(data) == entry["size"] and git_object_id("blob", data) == oid,
                "Git blob bytes do not match identity or length")
        return data, oid

    def snapshot(self, listing, manifest):
        allowed = allowed_mod_files(manifest)
        required = {"manifest.json", manifest["entry"]["path"], "LICENSE"}
        if "settingsSchema" in manifest:
            required.add(manifest["settingsSchema"])
        mod = self.locate("mod")
        require(mod["type"] == "tree" and mod["mode"] == "040000",
                "SDK mod directory is not a Git tree")
        names = set(self.tree(mod["sha"]))
        require(required <= names <= allowed,
                "Unexpected SDK source file or missing required license/manifest/payload/settings")
        docs = [listing["documentationPath"], listing["changelogPath"]]
        require(len({name.casefold() for name in docs}) == 2, "Document paths must be distinct")
        paths = ["listing.json", *("mod/" + name for name in sorted(names)), *docs]
        return {path: self.blob(path) for path in sorted(paths)}


def bind_reviewed_test_entry(*, pin: ReviewPin, artifact: Path, preview: Path,
                             review_bytes: bytes, inspector: Path, scratch: Path, _get=None):
    """Return an offline-test entry, exact package bytes, and separate evidence.

    No real review decision is created. The review record and local artifacts
    come from the trusted review harness. The provider's public Git metadata
    and exact Git blob bytes must match them. The caller must control scratch
    and the trusted SDK executable and prevent concurrent local writes there.
    """
    pin.validate()
    regular(scratch, True)
    regular(inspector)
    require(pin.asset_name.split(".")[0].upper() not in RESERVED,
            "Reserved package filename")
    require(artifact.name == pin.asset_name, "Local artifact name differs from pin")
    preview_raw = read(preview, MAX_JSON)
    p = decode(preview_raw)
    validate_preview(p)
    review = decode(review_bytes)
    validate_review(review, p)
    expected = {
        "repository": pin.repository, "repositoryId": pin.repository_id,
        "publisherId": pin.publisher_id, "commit": pin.commit,
        "releaseId": pin.release_id, "assetId": pin.asset_id,
        "packageSha256": pin.package_sha256, "previewSha256": sha(preview_raw),
    }
    require(all(review.get(key) == value for key, value in expected.items())
            and p["manifest"]["version"] == pin.version
            and p["artifact"]["name"] == pin.asset_name
            and p["artifact"]["bytes"] == pin.package_bytes,
            "Reviewer pins, preview and review decision do not match")
    package = read(artifact, MAX_BUNDLE)
    require(len(package) == pin.package_bytes and sha(package) == pin.package_sha256,
            "Local artifact bytes differ from reviewed release digest")

    get = get_public_json if _get is None else _get
    count = 0

    def bounded_get(path):
        nonlocal count
        count += 1
        require(count <= MAX_REVIEW_REQUESTS, "Combined provider request budget exceeded")
        return get(path)

    first = verify_reviewed_release(pin, _get=bounded_get)
    source = CommitSource(pin, bounded_get)
    files = source.snapshot(p["listing"], p["manifest"])
    require(sha(files["listing.json"][0]) == review["listingSha256"],
            "Pinned Git listing differs from reviewed listing")
    inventory = [{"path": path, "bytes": len(data), "sha256": sha(data), "gitBlob": oid}
                 for path, (data, oid) in files.items()]
    with tempfile.TemporaryDirectory(prefix="catalog-bound-", dir=scratch) as name:
        root = Path(name)
        source_dir = root / "source"
        rebuild_dir = root / "rebuild"
        source_dir.mkdir()
        rebuild_dir.mkdir()
        for relative, (data, _) in files.items():
            path = source_dir.joinpath(*relative.split("/"))
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as stream:
                stream.write(data)
        artifact_copy = root / pin.asset_name
        preview_copy = root / "preview.json"
        for path, data in ((artifact_copy, package), (preview_copy, preview_raw)):
            with path.open("xb") as stream:
                stream.write(data)
        entry, rebuilt_bytes = prepare_entry(
            source=source_dir, artifact=artifact_copy, preview=preview_copy,
            review_bytes=review_bytes, inspector=inspector, scratch=rebuild_dir)
        require(rebuilt_bytes == package, "Rebuild differs from exact release bytes")
        # No authorization snapshot is implied: provider state may change after
        # this return. The catalog/manager must independently recheck trust.
        last = verify_reviewed_release(pin, _get=bounded_get)
        require(first == last, "Provider evidence changed during review")
        final_commit = obj(bounded_get(source.prefix + "commits/" + pin.commit))
        require(final_commit.get("sha") == pin.commit
                and obj(final_commit.get("tree")).get("sha") == source.root,
                "Commit tree changed during review")
        evidence = {
            "schemaVersion": 1,
            "kind": "github-catalog-binding-test-evidence",
            "provider": first,
            "commitTree": source.root,
            "sourceFiles": inventory,
            "reviewSha256": sha(review_bytes),
            "previewSha256": sha(preview_raw),
            "entrySha256": sha(canonical(entry)),
            "packageSha256": sha(package),
            "artifactBytesVerified": True,
            "sdkRebuildMatched": True,
            "signatureVerified": False,
            "activationAuthorized": False,
        }
    return entry, package, evidence
