"""Synthetic authenticated presentation delivery, not a production client.

Use the existing single-writer catalog checkpoint. Keep the catalog, sidecar and
derivative target role fixed to one authenticated top-level targets version.
"""
from pathlib import Path
import tempfile

from tuf.api.metadata import Metadata, Targets
from tuf.ngclient import Updater, UpdaterConfig

from catalog_reference import (
    CATALOG_TARGET, MAX_INDEX, load_signed_test_catalog, read, regular,
    require, sha, validate_entry,
)
from trust_reference import (
    ORIGIN, POLICY_LIMIT, _checked_target, _protect_cache, _remember_revocations,
    _revocations, _top_level_policy,
)
from presentation_sidecar import MAX_SIDECAR, sidecar_target, validate_sidecar, verify_derivative


def _download_direct(updater, top, name, destination, limit, expected=None):
    require(name in top.targets, "Presentation must use top-level targets")
    info, digest = _checked_target(updater, name, limit)
    direct = top.targets[name]
    require(info.length == direct.length and info.hashes == direct.hashes,
            "Presentation target differs from top-level role")
    if expected is not None:
        require(info.length == expected["bytes"] and digest == expected["sha256"],
                "Derivative differs from signed sidecar")
    updater.download_target(info, str(destination))
    return read(destination, limit)


def load_signed_presentation(*, selected_entry, metadata_dir: Path, scratch: Path,
                             pinned_root: bytes, fetcher):
    """Return only verified literal text and generated PNG bytes in memory.

    The catalog first establishes the current exact entry and package target.
    The following protected refresh must preserve the exact verified targets
    role; otherwise refuse instead of mixing catalog and presentation versions.
    No cached derivative is returned on errors. The caller owns a single-writer
    trust store; native manager atomic display/activation remains separate.
    """
    validate_entry(selected_entry)
    args = dict(metadata_dir=metadata_dir, scratch=scratch, pinned_root=pinned_root, fetcher=fetcher)
    current = load_signed_test_catalog(**args)
    require(selected_entry in current["entries"], "Selected catalog entry no longer reviewed")
    role_file = metadata_dir / "targets.json"
    role_sha = sha(read(role_file, MAX_INDEX))
    revision = current["revision"]
    with _protect_cache(metadata_dir), tempfile.TemporaryDirectory(prefix="presentation-read-", dir=scratch) as tmp:
        work = Path(tmp)
        updater = Updater(str(metadata_dir), ORIGIN + "metadata/", str(work),
                          ORIGIN + "targets/", fetcher=fetcher, bootstrap=pinned_root,
                          config=UpdaterConfig(max_root_rotations=32, max_delegations=16,
                                               root_max_length=512000, timestamp_max_length=16384,
                                               snapshot_max_length=512000, targets_max_length=1048576))
        updater.refresh()
        top = Metadata.from_file(str(role_file)).signed
        require(isinstance(top, Targets) and top.version == revision
                and sha(read(role_file, MAX_INDEX)) == role_sha
                and CATALOG_TARGET in top.targets, "Catalog changed during presentation refresh")
        policy, _ = _top_level_policy(updater, metadata_dir)
        updater.download_target(policy, str(work / "policy.json"))
        revoked = _remember_revocations(metadata_dir, _revocations(read(work / "policy.json", POLICY_LIMIT)))
        require(selected_entry["preview"]["artifact"]["sha256"] not in revoked, "Catalog package revoked")
        raw = _download_direct(updater, top, sidecar_target(selected_entry), work / "sidecar.json", MAX_SIDECAR)
        envelope, targets = validate_sidecar(raw, selected_entry, revision)
        blobs = {}
        for i, (name, item) in enumerate(sorted(targets.items())):
            blobs[name] = _download_direct(updater, top, name, work / f"asset-{i}", item["bytes"], item)
        for item in envelope["prepared"]["documents"] + envelope["prepared"]["images"]:
            verify_derivative(item, blobs[item["targetPath"]])
    # Recheck withdrawal/revocation after the downloads. The reference is still
    # a multi-refresh operation; never treat it as runtime permission.
    latest = load_signed_test_catalog(**args)
    require(latest["revision"] == revision and selected_entry in latest["entries"]
            and sha(read(role_file, MAX_INDEX)) == role_sha, "Presentation review changed during download")
    return envelope, blobs
