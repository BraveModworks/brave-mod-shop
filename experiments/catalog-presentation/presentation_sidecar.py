"""Review-bound presentation sidecars; no signing authority or provider I/O.

The catalog entry still carries the media-free runtime review. The separate
presentation review must agree on every runtime/provenance field and explicitly
pin the exact derived bytes, not merely approve the original images.
"""
from catalog_reference import (
    MAX_JSON, CatalogRefusal, canonical, decode, digest, exact, integer, require, sha, text,
    validate_entry,
)
from presentation import (
    MAX_TOTAL_BYTES, PreparedPresentation, _references, literal_document,
)
from raster_contract import MAX_MEDIA_BYTES, RasterRefusal, verify_generated_png, check_dimensions

MAX_SIDECAR = 128 * 1024


def sidecar_target(entry):
    validate_entry(entry)
    return f"catalog/presentation/{sha(canonical(entry))}.json"


def _bind_review(entry, listing_bytes, preview_bytes, review_bytes):
    # This is the same narrow listing projection as the preparation stage.
    # A media author cannot change any existing package/repository identity.
    listing, preview, review = map(decode, (listing_bytes, preview_bytes, review_bytes))
    base, docs, media = _references(listing)
    exact(preview, {"schemaVersion", "kind", "manifest", "listing", "artifact", "files"})
    require(canonical(listing) == canonical(preview["listing"]), "Presentation listing differs")
    expected = entry["preview"]
    require(base == {k: v for k, v in expected["listing"].items() if k != "screenshots"}
            and all(preview[k] == expected[k] for k in ("schemaVersion", "kind", "manifest", "artifact")),
            "Presentation changed the selected catalog entry")
    require(type(preview["files"]) is list and len(preview["files"]) <= 9, "Invalid inventory")
    require(all(type(x) is dict and type(x.get("path")) is str for x in preview["files"]),
            "Invalid inventory record")
    projected_docs = [x for x in preview["files"] if x["path"] in docs]
    require(sorted(projected_docs, key=lambda x: x["path"]) == sorted(
        expected["files"], key=lambda x: x["path"]), "Presentation changed reviewed documents")
    original = entry["review"]
    exact(review, set(original))
    require(all(review[k] == original[k] for k in original
                if k not in ("listingSha256", "previewSha256"))
            and review["listingSha256"] == sha(listing_bytes)
            and review["previewSha256"] == sha(preview_bytes),
            "Presentation review differs from catalog provenance")
    return docs, media, preview["files"]


def _validate_derivative(item, role):
    common = {"sourcePath", "sourceSha256", "sourceBytes", "targetPath",
              "sha256", "bytes", "contentType"}
    if role == "document":
        exact(item, common | {"displayMode", "roles"})
        require(item["contentType"] == "text/plain; charset=utf-8"
                and item["displayMode"] == "literal-text", "Document is not literal text")
        suffix, limit = "txt", MAX_JSON
    else:
        exact(item, common | {"role", "alt", "width", "height"})
        require(item["role"] == role and item["contentType"] == "image/png"
                and text(item["alt"], 160), "Invalid reviewed raster metadata")
        try:
            check_dimensions(item["width"], item["height"], role)
        except RasterRefusal as exc:
            raise CatalogRefusal("Invalid reviewed raster dimensions") from exc
        suffix, limit = "png", MAX_MEDIA_BYTES
    require(digest(item["sha256"]) and digest(item["sourceSha256"])
            and integer(item["bytes"], 1, limit) and integer(item["sourceBytes"], 1, limit)
            and item["targetPath"] == f"presentation/{item['sha256']}.{suffix}",
            "Invalid presentation digest, size or target")


def _validate_index(entry, prepared):
    exact(prepared, {"schemaVersion", "kind", "listingSha256", "previewSha256", "reviewSha256",
                     "documents", "images", "signatureVerified", "activationAuthorized"})
    require(integer(prepared["schemaVersion"], 1, 1)
            and prepared["kind"] == "offline-prepared-presentation"
            and prepared["signatureVerified"] is False and prepared["activationAuthorized"] is False
            and all(digest(prepared[k]) for k in ("listingSha256", "previewSha256", "reviewSha256")),
            "Invalid prepared presentation identity")
    expected_docs, source_records, docs = {}, {}, {}
    listing = entry["preview"]["listing"]
    for role in ("documentation", "changelog"):
        expected_docs.setdefault(listing[role + "Path"], []).append(role)
    for item in entry["preview"]["files"]:
        source_records[item["path"]] = item
    require(type(prepared["documents"]) is list and len(prepared["documents"]) == len(expected_docs),
            "Missing or extra reviewed documents")
    for item in prepared["documents"]:
        _validate_derivative(item, "document")
        path = item["sourcePath"]
        require(type(path) is str and path in expected_docs and path not in docs
                and item["roles"] == expected_docs[path], "Invalid reviewed document role/path")
        source = source_records[path]
        require(item["sourceSha256"] == source["sha256"] and item["sourceBytes"] == source["bytes"],
                "Document source differs from current catalog")
        docs[path] = item
    require(type(prepared["images"]) is list and len(prepared["images"]) <= 7, "Invalid media count")
    # Reuse the authoritative media path/alt/count policy, also on the client.
    refs = {"icon": [], "screenshot": []}
    for item in prepared["images"]:
        require(type(item) is dict and item.get("role") in ("icon", "screenshot"), "Invalid media role")
        role = item["role"]
        _validate_derivative(item, role)
        refs[role].append({"path": item["sourcePath"], "alt": item["alt"]})
    require(len(refs["icon"]) <= 1 and len(refs["screenshot"]) <= 6, "Invalid media count")
    projected = {**listing, "screenshots": refs["screenshot"]}
    if refs["icon"]:
        projected["icon"] = refs["icon"][0]
    _references(projected)
    items = prepared["documents"] + prepared["images"]
    require(sum(item["sourceBytes"] for item in items) <= MAX_TOTAL_BYTES
            and sum(item["bytes"] for item in items) <= MAX_TOTAL_BYTES,
            "Presentation aggregate budget exceeded")
    # Content addressing may deduplicate identical outputs, never different sizes.
    targets = {}
    for item in items:
        path = item["targetPath"]
        if path in targets:
            require(all(targets[path][k] == item[k] for k in ("sha256", "bytes", "contentType")),
                    "Conflicting derivative target")
        targets[path] = item
    return targets


def _validate_approval(entry, raw, approval):
    exact(approval, {"schemaVersion", "kind", "entrySha256", "preparedSha256",
                     "privacyReviewed", "licenseReviewed", "decision"})
    require(integer(approval["schemaVersion"], 1, 1)
            and approval["kind"] == "synthetic-presentation-review"
            and approval["entrySha256"] == sha(canonical(entry))
            and approval["preparedSha256"] == sha(raw)
            and approval["privacyReviewed"] is True and approval["licenseReviewed"] is True
            and approval["decision"] == "accept-test-only", "Missing exact derivative review")


def validate_sidecar(raw, entry, revision):
    validate_entry(entry)
    envelope = decode(raw, MAX_SIDECAR)
    exact(envelope, {"schemaVersion", "kind", "revision", "prepared", "approval"})
    require(integer(envelope["schemaVersion"], 1, 1)
            and envelope["kind"] == "offline-test-presentation"
            and integer(envelope["revision"], 1, (1 << 53) - 1)
            and envelope["revision"] == revision and raw == canonical(envelope),
            "Presentation revision or canonical encoding differs")
    prepared = envelope["prepared"]
    _validate_approval(entry, canonical(prepared), envelope["approval"])
    targets = _validate_index(entry, prepared)
    return envelope, targets


def verify_derivative(item, data):
    require(type(data) is bytes and len(data) == item["bytes"] and sha(data) == item["sha256"],
            "Presentation derivative bytes changed")
    if item["contentType"] == "image/png":
        try:
            verify_generated_png(data, item["width"], item["height"], item["role"])
        except RasterRefusal as exc:
            raise CatalogRefusal("Presentation is not a generated PNG") from exc
    else:
        require(literal_document(data) == data, "Noncanonical literal document")


def prepare_sidecar(*, entry, revision, prepared: PreparedPresentation,
                    listing_bytes, preview_bytes, review_bytes, approval_bytes):
    """Return exact synthetic targets after explicit review of derived pixels/text."""
    validate_entry(entry)
    _, media, records = _bind_review(entry, listing_bytes, preview_bytes, review_bytes)
    index = decode(prepared.index)
    require(prepared.index == canonical(index), "Prepared metadata is not canonical")
    _validate_index(entry, index)
    require(index["listingSha256"] == sha(listing_bytes) and index["previewSha256"] == sha(preview_bytes)
            and index["reviewSha256"] == sha(review_bytes), "Prepared source review differs")
    approval = decode(approval_bytes)
    envelope = canonical({"schemaVersion": 1, "kind": "offline-test-presentation",
                          "revision": revision, "prepared": index, "approval": approval})
    _, targets = validate_sidecar(envelope, entry, revision)
    actual_refs = [{"path": x["sourcePath"], "alt": x["alt"], "role": x["role"]}
                   for x in index["images"]]
    require(actual_refs == media, "Derived media differs from reviewed listing")
    items = index["documents"] + index["images"]
    actual_inventory = [{"path": x["sourcePath"], "bytes": x["sourceBytes"], "sha256": x["sourceSha256"]}
                        for x in items]
    require(len(records) == len(items) and sorted(records, key=lambda x: x["path"]) == sorted(
        actual_inventory, key=lambda x: x["path"]), "Derived inventory differs from reviewed preview")
    blobs = dict(prepared.blobs)
    require(len(blobs) == len(prepared.blobs) and blobs.keys() == targets.keys(),
            "Missing or extra derivative blobs")
    # Check every use, including repeated content with different roles/dimensions.
    for item in items:
        verify_derivative(item, blobs[item["targetPath"]])
    return {sidecar_target(entry): envelope, **blobs}
