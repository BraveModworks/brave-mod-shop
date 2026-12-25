"""Offline static catalog reference; no network fetch, publication or activation.

Only a trusted review harness may supply the review record and local source
snapshot. The author preview cannot grant any trust or capability.
"""
from __future__ import annotations

import hashlib
import json
import re
import stat
import subprocess
import tempfile
import unicodedata
from pathlib import Path

from tuf.api.metadata import Metadata, Targets
from tuf.ngclient import Updater, UpdaterConfig

from trust_reference import (
    ORIGIN, POLICY_LIMIT, TARGET, SHA256, _checked_target, _protect_cache,
    _remember_revocations, _revocations, _top_level_policy, stage_package,
)

CATALOG_TARGET = "catalog/index.json"
MAX_JSON = 64 * 1024
MAX_BUNDLE = 327740
MAX_INDEX = 1024 * 1024
MAX_ENTRIES = 128
# In the order the SDK reports them; one package covers both.
PLATFORMS = ["windows-x64", "linux-x64"]
REPO = re.compile(r"[A-Za-z0-9](?:[A-Za-z0-9]|-(?=[A-Za-z0-9])){0,38}/[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}\Z")
LOGIN = re.compile(r"[A-Za-z0-9](?:[A-Za-z0-9]|-(?=[A-Za-z0-9])){0,38}\Z")
DOC = re.compile(r"(?:README\.md|CHANGELOG\.md|docs/(?:[A-Za-z0-9][A-Za-z0-9_-]*/)*[A-Za-z0-9][A-Za-z0-9_-]*\.md)\Z")
LAYOUT_SETTINGS_CAPS = {"ui.layout.tabs", "settings.local"}
TAB_GROUP_CAPS = {"ui.layout.rows", "ui.layout.tabs", "ui.tab-groups"}
RESERVED = {"CON", "PRN", "AUX", "NUL", *(f"COM{i}" for i in range(1,10)), *(f"LPT{i}" for i in range(1,10))}
REVIEW_KEYS = {
    "schemaVersion", "kind", "repository", "repositoryId", "publisherId",
    "commit", "releaseId", "assetId", "packageSha256", "listingSha256",
    "previewSha256", "approvedCapabilities", "licenseReviewed",
    "sourceReviewed", "decision",
}


class CatalogRefusal(ValueError):
    pass


def require(ok, message):
    if not ok:
        raise CatalogRefusal(message)


def exact(obj, keys, optional=()):
    require(type(obj) is dict and set(keys) <= obj.keys()
            and obj.keys() <= set(keys) | set(optional), "Unexpected or missing object fields")


def integer(v, lo, hi):
    return type(v) is int and lo <= v <= hi


def digest(v):
    return type(v) is str and SHA256.fullmatch(v) is not None


def match(v, pattern, limit):
    return type(v) is str and len(v) <= limit and re.fullmatch(pattern, v) is not None


def text(v, limit, multiline=False):
    return (type(v) is str and 0 < len(v) <= limit and bool(v.strip())
            and all((c == "\n" and multiline) or unicodedata.category(c)[0] != "C" for c in v))


def unique_strings(v, maximum, predicate):
    return (type(v) is list and len(v) <= maximum and all(predicate(x) for x in v)
            and len(set(v)) == len(v))


def _unique(pairs):
    obj = {}
    for k, v in pairs:
        require(k not in obj, "Duplicate JSON key")
        obj[k] = v
    return obj


def _constant(_):
    raise CatalogRefusal("Non-finite JSON number")


def decode(raw, limit=MAX_JSON):
    require(type(raw) is bytes and 0 < len(raw) <= limit, "JSON size outside policy")
    try:
        return json.loads(raw.decode("utf-8"), object_pairs_hook=_unique, parse_constant=_constant)
    except (UnicodeError, ValueError, RecursionError) as e:
        raise CatalogRefusal("Malformed or duplicate-key JSON") from e


def canonical(obj):
    try:
        return json.dumps(obj, sort_keys=True, ensure_ascii=False, separators=(",", ":"),
                          allow_nan=False).encode("utf-8")
    except (ValueError, UnicodeError, RecursionError, TypeError) as e:
        raise CatalogRefusal("Cannot encode canonical JSON") from e


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def bundle_format(manifest):
    # The manifest must be independently validated before deriving its kind.
    validate_manifest(manifest)
    return "BMSDEV02" if manifest["entry"]["path"] == "file-chooser.json" else "BMSDEV01"


def allowed_mod_files(manifest):
    """The closed file policy for the explicitly supported catalog formats."""
    kind = bundle_format(manifest)
    allowed = {"manifest.json", manifest["entry"]["path"], "README.md", "LICENSE"}
    if kind == "BMSDEV01" and set(manifest["capabilities"]) != TAB_GROUP_CAPS:
        allowed.add("settings.schema.json")
    return allowed


def review_kind(manifest):
    return ("synthetic-host-chooser-review" if bundle_format(manifest) == "BMSDEV02"
            else "synthetic-catalog-review")


def check_bundle_manifest(raw, manifest):
    # Bind the actual first bundle entry to the selected reviewed manifest,
    # not just the ID/version reported by the broader SDK inspector. The SDK
    # still validates the complete bundle structure, checksum and semantics.
    require(60 <= len(raw) <= MAX_BUNDLE and raw.startswith(bundle_format(manifest).encode("ascii")),
            "Unsupported catalog package format")
    length = int.from_bytes(raw[8:12], "little")
    require(0 < length <= MAX_JSON and 12 + length <= len(raw) - 32,
            "Invalid catalog bundle manifest length")
    require(decode(raw[12:12 + length]) == manifest, "Catalog bundle manifest differs from review")


def regular(path: Path, directory=False):
    require(path.is_absolute(), "Use explicit absolute fixture paths")
    # Walk all ancestors, not only the final component. The caller must keep
    # the reviewed snapshot read-only/single-writer; no hostile concurrent FS claim.
    for p in (*reversed(path.parents), path):
        m = p.lstat()
        is_directory = p != path or directory
        require((stat.S_ISDIR(m.st_mode) if is_directory else stat.S_ISREG(m.st_mode))
                and not getattr(m, "st_file_attributes", 0) & 0x400,
                "Non-regular or linked source path")
    return path


def read(path, limit):
    try:
        regular(path)
        require(path.stat().st_size <= limit, "Oversized fixture file")
        with path.open("rb") as f:
            raw = f.read(limit + 1)
        require(0 < len(raw) <= limit, "File size outside policy")
        return raw
    except OSError as e:
        raise CatalogRefusal("Missing or inaccessible fixture file") from e


def doc_path(v):
    return (type(v) is str and len(v) <= 160 and DOC.fullmatch(v) is not None
            and all(p.split(".")[0].upper() not in RESERVED for p in v.split("/")))


def repo_name(v):
    return type(v) is str and len(v) <= 141 and REPO.fullmatch(v) is not None and not v.endswith(".")


def validate_listing(obj):
    exact(obj, {"schemaVersion", "authors", "summary", "description", "category",
                "tags", "repository", "documentationPath", "changelogPath",
                "compatibility", "dataUse"}, {"screenshots"})
    require(integer(obj["schemaVersion"], 1, 1), "Unsupported listing version")
    # This first increment intentionally refuses media and homepage links rather
    # than accepting a file or link whose sanitization is not yet implemented.
    require(obj.get("screenshots", []) == [], "Media not supported in offline catalog")
    authors = obj["authors"]
    require(type(authors) is list and 1 <= len(authors) <= 16, "Invalid authors")
    author_ids = set()
    for author in authors:
        exact(author, {"name", "role"}, {"github"})
        require(text(author["name"], 80) and author["role"] in ("author", "maintainer", "contributor"),
                "Invalid author attribution")
        if "github" in author:
            require(match(author["github"], LOGIN, 39), "Invalid GitHub claim")
        key = (author["name"].casefold(), author["role"], author.get("github", "").lower())
        require(key not in author_ids, "Duplicate author")
        author_ids.add(key)
    require(any(a["role"] == "author" for a in authors), "Missing author")
    require(text(obj["summary"], 160) and text(obj["description"], 8000, True)
            and text(obj["dataUse"], 1000, True), "Invalid listing text")
    require(obj["category"] in ("tabs", "toolbar", "appearance", "productivity",
                               "accessibility", "other"), "Unknown category")
    require(unique_strings(obj["tags"], 10, lambda s: match(s, r"[a-z0-9]+(?:-[a-z0-9]+)*", 32)),
            "Invalid tags")
    require(repo_name(obj["repository"]) and doc_path(obj["documentationPath"])
            and doc_path(obj["changelogPath"]), "Invalid repository or document path")
    compat = obj["compatibility"]
    exact(compat, {"platforms", "testedBraveBuilds"})
    require(compat["platforms"]
            and unique_strings(compat["platforms"], len(PLATFORMS), lambda s: s in PLATFORMS)
            and unique_strings(compat["testedBraveBuilds"], 32,
                               lambda s: match(s, r"[0-9]+(?:\.[0-9]+){2,3}", 40)),
            "Invalid claimed compatibility")


def validate_manifest(m):
    exact(m, {"schemaVersion", "id", "name", "version", "sdk", "entry",
              "capabilities", "slots", "license"}, {"settingsSchema"})
    require(integer(m["schemaVersion"], 1, 1) and text(m["name"], 96)
            and m["name"] == m["name"].strip(), "Unsupported manifest")
    require(type(m["id"]) is str and len(m["id"]) <= 128
            and all(len(s) <= 48 for s in m["id"].split(".")) and type(m["version"]) is str,
            "Invalid manifest identity")
    target = f"mods/{m['id']}/{m['version']}.bms"
    require(TARGET.fullmatch(target) is not None, "Invalid package target identity")
    require(match(m["sdk"], r">=(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*) <(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", 85)
            and match(m["license"], r"[A-Za-z0-9.+-]+", 64), "Invalid SDK or license declaration")
    if m["entry"] == {"kind": "declarative", "path": "file-chooser.json"}:
        require(m["slots"] == [{"id": "file-chooser", "mode": "exclusive"}]
                and m["capabilities"] == ["ui.file-chooser"]
                and "settingsSchema" not in m, "Unsupported chooser capability declaration")
    else:
        require(m["entry"] == {"kind": "declarative", "path": "layout.json"}
                and m["slots"] == [{"id": "tab-strip", "mode": "exclusive"}], "Unsupported mod kind")
        caps = m["capabilities"]
        profiles = (LAYOUT_SETTINGS_CAPS,) if "settingsSchema" in m else (
            {"ui.layout.tabs"}, TAB_GROUP_CAPS,
        )
        require(unique_strings(caps, 3, lambda x: type(x) is str) and set(caps) in profiles,
                "Unsupported capability declaration")
        if "settingsSchema" in m:
            require(m["settingsSchema"] == "settings.schema.json", "Invalid settings schema")
    return target


def validate_files(files, listing):
    require(type(files) is list and 1 <= len(files) <= 2, "Invalid document inventory")
    paths = set()
    for item in files:
        exact(item, {"path", "bytes", "sha256"})
        require(doc_path(item["path"]) and digest(item["sha256"])
                and integer(item["bytes"], 1, MAX_JSON), "Invalid document record")
        require(item["path"] not in paths, "Duplicate document path")
        paths.add(item["path"])
    require(paths == {listing["documentationPath"], listing["changelogPath"]}, "Missing or extra document")


def validate_preview(p):
    exact(p, {"schemaVersion", "kind", "manifest", "listing", "artifact", "files"})
    require(integer(p["schemaVersion"], 1, 1) and p["kind"] == "unsigned-developer-preview",
            "Not an unsigned author preview")
    validate_manifest(p["manifest"])
    validate_listing(p["listing"])
    expected_format = bundle_format(p["manifest"])
    if expected_format == "BMSDEV02":
        require(p["listing"]["compatibility"]["testedBraveBuilds"] == [],
                "Offline chooser cannot claim native compatibility")
    a = p["artifact"]
    exact(a, {"name", "format", "bytes", "sha256"})
    require(match(a["name"], r"[A-Za-z0-9][A-Za-z0-9_.-]*\.bmsdev", 120)
            and a["format"] == expected_format and integer(a["bytes"], 60, MAX_BUNDLE)
            and digest(a["sha256"]), "Invalid preview artifact")
    validate_files(p["files"], p["listing"])


def validate_review(r, p):
    exact(r, REVIEW_KEYS)
    require(integer(r["schemaVersion"], 1, 1) and r["kind"] == review_kind(p["manifest"])
            and r["decision"] == "accept-test-only" and r["sourceReviewed"] is True
            and r["licenseReviewed"] is True, "Missing explicit trusted test review")
    require(r["repository"] == p["listing"]["repository"] and repo_name(r["repository"]),
            "Reviewed repository mismatch")
    require(all(integer(r[k], 1, (1 << 53) - 1)
                for k in ("repositoryId", "publisherId", "releaseId", "assetId"))
            and match(r["commit"], r"[a-f0-9]{40}", 40) and r["commit"] != "0" * 40,
            "Missing immutable provenance")
    mod_id = p["manifest"]["id"]
    require(not mod_id.startswith("github.repository.")
            or mod_id == f"github.repository.r{r['repositoryId']}",
            "Package identity does not match the reviewed GitHub repository")
    require(all(digest(r[k]) for k in ("packageSha256", "listingSha256", "previewSha256"))
            and r["packageSha256"] == p["artifact"]["sha256"],
            "Review not bound to package")
    require(r["approvedCapabilities"] == sorted(p["manifest"]["capabilities"]),
            "Review capabilities do not match manifest")


def _sdk(inspector, args, cwd):
    # The trusted harness selects the executable and arguments. No author script,
    # dependency installer or arbitrary build process is run.
    try:
        proc = subprocess.run([str(inspector), *map(str, args)], cwd=cwd,
                              stdin=subprocess.DEVNULL, capture_output=True,
                              timeout=15, check=True, shell=False)
    except (OSError, subprocess.SubprocessError) as e:
        raise CatalogRefusal("Author bundle rejected by trusted SDK") from e
    require(len(proc.stdout) <= 4096, "Unexpected SDK output")
    return proc.stdout


def prepare_entry(*, source: Path, artifact: Path, preview: Path, review_bytes: bytes,
                  inspector: Path, scratch: Path):
    """Rebuild from a reviewed local source snapshot and return entry + exact bytes.

    Expected fixed source layout: listing.json, mod/ with SDK files, reviewed
    Markdown documents. Review is a separate trusted input, not read from source.
    No source-provided code runs. All paths are caller-owned immutable fixtures.
    """
    regular(source, True)
    regular(scratch, True)
    regular(inspector)
    require(scratch != source and source not in scratch.parents
            and scratch not in source.parents, "Scratch and source must be separate")
    listing_raw = read(source / "listing.json", MAX_JSON)
    listing = decode(listing_raw)
    validate_listing(listing)
    p_raw = read(preview, MAX_JSON)
    p = decode(p_raw)
    validate_preview(p)
    r = decode(review_bytes)
    validate_review(r, p)
    require(r["listingSha256"] == sha(listing_raw) and r["previewSha256"] == sha(p_raw)
            and p["listing"] == listing, "Review does not cover exact listing/preview")
    manifest = decode(read(source / "mod" / "manifest.json", MAX_JSON))
    target = validate_manifest(manifest)
    require(manifest == p["manifest"], "Preview manifest differs from reviewed source")
    package = read(artifact, MAX_BUNDLE)
    require(artifact.name == p["artifact"]["name"] and len(package) == p["artifact"]["bytes"]
            and sha(package) == p["artifact"]["sha256"], "Author package mismatch")
    actual_files = []
    for path in sorted({listing["documentationPath"], listing["changelogPath"]}):
        raw = read(source.joinpath(*path.split("/")), MAX_JSON)
        try:
            raw.decode("utf-8")
        except UnicodeError as e:
            raise CatalogRefusal("Document must be UTF-8") from e
        actual_files.append({"path": path, "bytes": len(raw), "sha256": sha(raw)})
    require(actual_files == sorted(p["files"], key=lambda x: x["path"]), "Reviewed document changed")
    regular(source / "mod", True)
    # Reject link/reparse entries before SDK access; SDK additionally enforces
    # the closed file allowlist, byte limits and layout/settings schema.
    allowed = allowed_mod_files(manifest)
    for f in (source / "mod").iterdir():
        require(f.name in allowed, "Unexpected file in mod directory")
        regular(f)
    with tempfile.TemporaryDirectory(prefix="catalog-rebuild-", dir=scratch) as temp:
        work = Path(temp)
        rebuild = work / "rebuilt.bmsdev"
        _sdk(inspector, ["pack", source / "mod", rebuild], work)
        require(read(rebuild, MAX_BUNDLE) == package, "Package is not reproducible")
        check_bundle_manifest(package, manifest)
        _sdk(inspector, ["test", "--host", "mock", source / "mod"], work)
        info = decode(_sdk(inspector, ["inspect", rebuild], work), 4096)
        require(info == {"schema_version": 1, "id": manifest["id"], "version": manifest["version"],
                         "sha256": sha(package), "platforms": PLATFORMS,
                         "signature_verified": False,
                         "activation_authorized": False}, "Authoritative SDK identity mismatch")
    # The catalog carries decoded objects. Its verifier binds their canonical
    # bytes after the source review above has checked the original files.
    catalog_review = dict(r, listingSha256=sha(canonical(listing)),
                          previewSha256=sha(canonical(p)))
    entry = {"preview": p, "review": catalog_review, "packageTarget": target,
             "verifiedBraveBuilds": [], "activationAuthorized": False}
    validate_entry(entry)
    return entry, package


def validate_entry(entry):
    exact(entry, {"preview", "review", "packageTarget", "verifiedBraveBuilds", "activationAuthorized"})
    p = entry["preview"]
    validate_preview(p)
    validate_review(entry["review"], p)
    require(entry["packageTarget"] == validate_manifest(p["manifest"])
            and entry["verifiedBraveBuilds"] == [] and entry["activationAuthorized"] is False,
            "Invalid catalog-owned activation or compatibility fields")


def build_index(revision, entries):
    require(integer(revision, 1, (1 << 53) - 1), "Invalid catalog revision")
    require(type(entries) is list and len(entries) <= MAX_ENTRIES, "Too many catalog entries")
    for entry in entries:
        validate_entry(entry)
    ordered = sorted(entries, key=lambda e: e["preview"]["manifest"]["id"])
    ids = [e["preview"]["manifest"]["id"] for e in ordered]
    require(len(set(ids)) == len(ids), "Duplicate catalog mod ID")
    result = canonical({"schemaVersion": 1, "kind": "offline-test-catalog",
                        "revision": revision, "entries": ordered})
    require(len(result) <= MAX_INDEX, "Catalog exceeds total byte limit")
    return result


def parse_index(raw):
    obj = decode(raw, MAX_INDEX)
    exact(obj, {"schemaVersion", "kind", "revision", "entries"})
    require(integer(obj["schemaVersion"], 1, 1) and obj["kind"] == "offline-test-catalog",
            "Unsupported catalog")
    require(raw == build_index(obj["revision"], obj["entries"]), "Noncanonical catalog index")
    return obj


def load_signed_test_catalog(*, metadata_dir: Path, scratch: Path,
                             pinned_root: bytes, fetcher):
    """Use the same TUF reference and checkpoint as the offline package experiment.

    Return only unrevoked entries whose target identity, length and digest are
    authenticated by current metadata. No network transport or production root.
    A later staging operation must separately recheck current trust.
    """
    regular(metadata_dir, True)
    regular(scratch, True)
    require(metadata_dir != scratch and metadata_dir not in scratch.parents
            and scratch not in metadata_dir.parents, "Scratch and trust state must be separate")
    require(type(pinned_root) is bytes and 0 < len(pinned_root) <= 512000, "Missing pinned root")
    with _protect_cache(metadata_dir), tempfile.TemporaryDirectory(prefix="catalog-read-", dir=scratch) as temp:
        work = Path(temp)
        updater = Updater(str(metadata_dir), ORIGIN + "metadata/", str(work),
                          ORIGIN + "targets/", fetcher=fetcher, bootstrap=pinned_root,
                          config=UpdaterConfig(max_root_rotations=32, max_delegations=16,
                                               root_max_length=512000, timestamp_max_length=16384,
                                               snapshot_max_length=512000, targets_max_length=1048576))
        updater.refresh()
        policy, _ = _top_level_policy(updater, metadata_dir)
        policy_file = work / "policy.json"
        updater.download_target(policy, str(policy_file))
        revoked = _remember_revocations(metadata_dir, _revocations(read(policy_file, POLICY_LIMIT)))
        top = Metadata.from_file(str(metadata_dir / "targets.json")).signed
        require(isinstance(top, Targets) and CATALOG_TARGET in top.targets,
                "Catalog must be authenticated by top-level targets")
        info, _ = _checked_target(updater, CATALOG_TARGET, MAX_INDEX)
        direct = top.targets[CATALOG_TARGET]
        require(info.length == direct.length and info.hashes == direct.hashes,
                "Catalog target does not match top-level role")
        index_file = work / "index.json"
        updater.download_target(info, str(index_file))
        index = parse_index(read(index_file, MAX_INDEX))
        require(index["revision"] == top.version, "Catalog revision differs from top-level targets")
        current = []
        for entry in index["entries"]:
            artifact = entry["preview"]["artifact"]
            if artifact["sha256"] in revoked:
                continue
            target, package_sha = _checked_target(updater, entry["packageTarget"], MAX_BUNDLE)
            require(target.length == artifact["bytes"] and package_sha == artifact["sha256"],
                    "Catalog package differs from authenticated target")
            current.append(entry)
        return {"schemaVersion": 1, "kind": "offline-test-catalog",
                "revision": index["revision"], "entries": current}


def stage_reviewed_test_package(*, selected_entry, inspector: Path, metadata_dir: Path,
                                staging_dir: Path, scratch: Path, pinned_root: bytes, fetcher,
                                installed_floor=None):
    """Revalidate a selected signed catalog entry, then stage only its exact bytes.

    Multiple refreshes are deliberate in this test reference. A changed catalog
    or revocation refuses the result; any already staged immutable bytes remain
    opaque and disabled. Production needs one protected transactional snapshot,
    not this multi-refresh test orchestration.
    """
    validate_entry(selected_entry)
    regular(inspector)
    regular(staging_dir, True)
    require(staging_dir != scratch and staging_dir not in scratch.parents
            and scratch not in staging_dir.parents, "Scratch and staging must be separate")
    args = dict(metadata_dir=metadata_dir, scratch=scratch, pinned_root=pinned_root, fetcher=fetcher)

    def still_reviewed():
        current = load_signed_test_catalog(**args)
        require(selected_entry in current["entries"], "Selected catalog entry is no longer reviewed")

    still_reviewed()
    expected = selected_entry["preview"]
    artifact = expected["artifact"]
    manifest = expected["manifest"]

    def inspect(path, package_id, version, package_sha):
        raw = read(path, MAX_BUNDLE)
        require(package_id == manifest["id"] and version == manifest["version"]
                and package_sha == artifact["sha256"] and sha(raw) == package_sha
                and len(raw) == artifact["bytes"], "Staged package differs from reviewed bytes")
        check_bundle_manifest(raw, manifest)
        info = decode(_sdk(inspector, ["inspect", path], scratch), 4096)
        require(info == {"schema_version": 1, "id": package_id, "version": version,
                         "sha256": package_sha, "platforms": PLATFORMS,
                         "signature_verified": False,
                         "activation_authorized": False}, "SDK refused reviewed package identity")

    staged = stage_package(metadata_dir=metadata_dir, staging_dir=staging_dir,
                           pinned_root=pinned_root, fetcher=fetcher,
                           target_path=selected_entry["packageTarget"],
                           installed_floor=installed_floor, _inspect=inspect)
    still_reviewed()
    return staged
