"""Prepare review-bound static presentation derivatives without filesystem I/O.

The trusted caller supplies exact source bytes and a separate reviewer-owned
synthetic decision. The result is not signed catalog metadata or approval.
"""
from __future__ import annotations

from dataclasses import dataclass
import re
import unicodedata

from catalog_reference import (
    MAX_JSON, RESERVED, CatalogRefusal, canonical, decode, digest, exact,
    integer, require, sha, text, validate_listing, validate_preview, validate_review,
)
from raster_contract import MAX_MEDIA_BYTES, RasterRefusal

MAX_TOTAL_BYTES = 16 * 1024 * 1024
MAX_PATH_COMPONENTS = 8
MAX_DOC_LINES = 2048
MAX_LINE_CHARS = 4096
MEDIA = re.compile(r"media/(?:[A-Za-z0-9][A-Za-z0-9_-]*/)*"
                   r"[A-Za-z0-9][A-Za-z0-9_-]*\.(?:png|jpg|jpeg|webp)\Z")


@dataclass(frozen=True)
class PreparedPresentation:
    index: bytes
    blobs: tuple[tuple[str, bytes], ...]


def _media_ref(item, role):
    exact(item, {"path", "alt"})
    path = item["path"]
    require(type(path) is str and len(path) <= 160 and MEDIA.fullmatch(path) is not None
            and len(path.split("/")) <= MAX_PATH_COMPONENTS
            and all(part.split(".")[0].upper() not in RESERVED for part in path.split("/")),
            "Invalid media path")
    require(text(item["alt"], 160), "Missing or invalid media alt text")
    return {"path": path, "alt": item["alt"], "role": role}


def _references(listing):
    require(type(listing) is dict, "Invalid author listing")
    # Reuse the current catalog's strict non-media policy; this experiment does
    # not change the signed catalog contract or widen runtime capabilities.
    base = {key: value for key, value in listing.items() if key not in ("icon", "screenshots")}
    validate_listing(base)
    docs = {}
    for role in ("documentation", "changelog"):
        path = base[role + "Path"]
        require(len(path.split("/")) <= MAX_PATH_COMPONENTS, "Document path too deep")
        docs.setdefault(path, []).append(role)
    screenshots = listing.get("screenshots", [])
    require(type(screenshots) is list and len(screenshots) <= 6,
            "Too many screenshots")
    media = []
    if "icon" in listing:
        media.append(_media_ref(listing["icon"], "icon"))
    media.extend(_media_ref(item, "screenshot") for item in screenshots)
    paths = [*docs, *(item["path"] for item in media)]
    require(len({path.casefold() for path in paths}) == len(paths),
            "Duplicate or ambiguous presentation path")
    return base, docs, media


def _inventory(files, docs, media, source_files):
    paths = set(docs) | {item["path"] for item in media}
    require(type(files) is list and len(files) == len(paths) <= 9,
            "Invalid presentation file inventory")
    require(type(source_files) is dict and len(source_files) == len(paths)
            and source_files.keys() == paths, "Missing or extra presentation source bytes")
    records = {}
    total = 0
    for item in files:
        exact(item, {"path", "bytes", "sha256"})
        path = item["path"]
        require(type(path) is str and path in paths and path not in records,
                "Unknown or duplicate inventory path")
        limit = MAX_JSON if path in docs else MAX_MEDIA_BYTES
        raw = source_files[path]
        require(type(raw) is bytes and integer(item["bytes"], 1, limit)
                and len(raw) == item["bytes"] and digest(item["sha256"]),
                "Invalid presentation source length or digest")
        total += len(raw)
        require(total <= MAX_TOTAL_BYTES, "Presentation source byte budget exceeded")
        require(sha(raw) == item["sha256"], "Reviewed presentation bytes changed")
        records[path] = item
    require(records.keys() == paths, "Incomplete presentation inventory")
    return records


def _reviewed_inputs(listing_bytes, preview_bytes, review_bytes, source_files):
    listing, preview, review = map(decode, (listing_bytes, preview_bytes, review_bytes))
    exact(preview, {"schemaVersion", "kind", "manifest", "listing", "artifact", "files"})
    require(canonical(preview["listing"]) == canonical(listing), "Preview listing differs")
    base, docs, media = _references(listing)
    # Reject changed review inputs before processing potentially large media.
    require(type(review) is dict and review.get("listingSha256") == sha(listing_bytes)
            and review.get("previewSha256") == sha(preview_bytes),
            "Presentation is not covered by the separate review")
    records = _inventory(preview["files"], docs, media, source_files)
    # The projection is validation-only. Never rewrite or reinterpret the
    # source hashes or review decision to make an unsupported mod acceptable.
    validate_preview({**preview, "listing": base, "files": [records[path] for path in docs]})
    validate_review(review, preview)
    return docs, media, records


def literal_document(raw: bytes) -> bytes:
    """Normalize bounded UTF-8; never parse Markdown, HTML, links or images."""
    require(type(raw) is bytes and 0 < len(raw) <= MAX_JSON,
            "Document byte limit exceeded")
    try:
        value = raw.decode("utf-8").replace("\r\n", "\n")
    except UnicodeError as exc:
        raise CatalogRefusal("Document must be valid UTF-8") from exc
    require(bool(value.strip()) and all(
        char in ("\n", "\t") or unicodedata.category(char)[0] != "C" for char in value
    ), "Document contains disallowed control characters")
    lines = value.split("\n")
    require(len(lines) <= MAX_DOC_LINES and all(len(line) <= MAX_LINE_CHARS for line in lines),
            "Document exceeds display limits")
    return value.encode("utf-8")


def _derivative(source, output, suffix, content_type, **display):
    checksum = sha(output)
    target = f"presentation/{checksum}.{suffix}"
    return {
        "sourcePath": source["path"],
        "sourceSha256": source["sha256"],
        "sourceBytes": source["bytes"],
        "targetPath": target,
        "sha256": checksum,
        "bytes": len(output),
        "contentType": content_type,
        **display,
    }


def prepare_presentation(*, listing_bytes: bytes, preview_bytes: bytes,
                         review_bytes: bytes, source_files: dict[str, bytes],
                         decoder) -> PreparedPresentation:
    """Check all reviewed source hashes before decoding, then return derivatives.

    No network, path traversal, author program, credential or output path is
    involved. The caller must independently establish the immutable snapshot
    and reviewer identity, then review the actual derived pixels and text.
    """
    docs, media, records = _reviewed_inputs(listing_bytes, preview_bytes, review_bytes, source_files)
    documents, images, blobs = [], [], {}
    total = 0
    for path, roles in sorted(docs.items()):
        output = literal_document(source_files[path])
        item = _derivative(records[path], output, "txt", "text/plain; charset=utf-8",
                           displayMode="literal-text", roles=roles)
        documents.append(item)
        blobs[item["targetPath"]] = output
        total += len(output)
    for ref in media:
        path = ref["path"]
        try:
            raster = decoder(source_files[path], path.rsplit(".", 1)[1], ref["role"])
        except RasterRefusal as exc:
            raise CatalogRefusal("Presentation raster rejected") from exc
        item = _derivative(records[path], raster.data, "png", "image/png",
                           role=ref["role"], alt=ref["alt"], width=raster.width, height=raster.height)
        total += len(raster.data)
        require(total <= MAX_TOTAL_BYTES, "Presentation derivative byte budget exceeded")
        images.append(item)
        blobs[item["targetPath"]] = raster.data
    index = canonical({
        "schemaVersion": 1,
        "kind": "offline-prepared-presentation",
        "listingSha256": sha(listing_bytes),
        "previewSha256": sha(preview_bytes),
        "reviewSha256": sha(review_bytes),
        "documents": documents,
        "images": images,
        "signatureVerified": False,
        "activationAuthorized": False,
    })
    return PreparedPresentation(index, tuple(sorted(blobs.items())))
