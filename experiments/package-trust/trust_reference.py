"""Offline TUF interoperability experiment. This never installs or activates mods."""

from __future__ import annotations

import json
import hashlib
import os
import re
import stat
import subprocess
import tempfile
from dataclasses import dataclass
from contextlib import contextmanager
from pathlib import Path
from typing import Callable

from tuf.api.metadata import Metadata, Targets
from tuf.ngclient import Updater, UpdaterConfig
from tuf.ngclient.fetcher import FetcherInterface

ORIGIN = "https://packages.invalid/"
POLICY_TARGET = "policy/revocations.json"
PACKAGE_LIMIT = 16 * 1024 * 1024
POLICY_LIMIT = 256 * 1024
METADATA_LIMIT = 1_048_576
CHECKPOINT_LIMIT = 64 * 1024
SHA256 = re.compile(r"[0-9a-f]{64}\Z")
ID_SEGMENT = r"[a-z][a-z0-9]*(?:-[a-z0-9]+)*"
TARGET = re.compile(rf"mods/({ID_SEGMENT}(?:\.{ID_SEGMENT}){{2,}})/((?:0|[1-9][0-9]{{0,8}})\.(?:0|[1-9][0-9]{{0,8}})\.(?:0|[1-9][0-9]{{0,8}}))\.bms\Z")


class TrustRefusal(ValueError):
    pass


@dataclass(frozen=True)
class InstalledFloor:
    package_id: str
    version: tuple[int, int, int]
    sha256: str


@dataclass(frozen=True)
class StagedPackage:
    path: Path
    package_id: str
    version: tuple[int, int, int]
    sha256: str
    activation_authorized: bool = False


def _no_duplicates(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise TrustRefusal("Duplicate revocation policy field")
        obj[key] = value
    return obj


def _revocations(data: bytes) -> set[str]:
    try:
        obj = json.loads(data.decode("utf-8"), object_pairs_hook=_no_duplicates)
    except (UnicodeError, json.JSONDecodeError) as exc:
        raise TrustRefusal("Malformed revocation policy") from exc
    if (not isinstance(obj, dict) or set(obj) != {"schema_version", "revoked_sha256"}
            or type(obj["schema_version"]) is not int or obj["schema_version"] != 1):
        raise TrustRefusal("Unsupported revocation policy")
    values = obj["revoked_sha256"]
    if (not isinstance(values, list) or len(values) > 2048
            or not all(isinstance(v, str) and SHA256.fullmatch(v) for v in values)
            or len(set(values)) != len(values)):
        raise TrustRefusal("Malformed revocation entries")
    return set(values)


def _require_regular_directory(path: Path) -> None:
    info = path.lstat()
    if not stat.S_ISDIR(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
        raise TrustRefusal("Expected trusted regular directory")


def _bounded_regular_bytes(path: Path, limit: int) -> bytes:
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400
            or info.st_size > limit):
        raise TrustRefusal("Invalid cached trust file")
    with path.open("rb") as f:
        data = f.read(limit + 1)
    if len(data) > limit:
        raise TrustRefusal("Oversized cached trust file")
    return data


def _cache_inventory(metadata_dir: Path) -> dict[str, str]:
    """Bounded integrity inventory of the single-writer reference cache.

    python-tuf may discard an invalid cached role and reload remote metadata.
    Refuse accidental local loss/corruption instead of silently losing a floor.
    This is not authentication against an attacker who controls local storage.
    """
    files = {}

    def record(path: Path, limit: int = METADATA_LIMIT, source: Path | None = None):
        if len(files) >= 128:
            raise TrustRefusal("Metadata cache exceeds reference file limit")
        data = _bounded_regular_bytes(source or path, limit)
        # Only metadata files created by the library and the local policy file
        # belong here. Refuse incomplete JSON after a failed write.
        try:
            json.loads(data, object_pairs_hook=_no_duplicates)
        except (UnicodeError, json.JSONDecodeError) as exc:
            raise TrustRefusal("Corrupt cached trust metadata") from exc
        files[path.relative_to(metadata_dir).as_posix()] = hashlib.sha256(data).hexdigest()

    for path in metadata_dir.iterdir():
        if path.name == "root_history":
            _require_regular_directory(path)
            for root in path.iterdir():
                if not re.fullmatch(r"[1-9][0-9]*\.root\.json", root.name):
                    raise TrustRefusal("Unexpected root history entry")
                record(root, 512_000)
        elif path.name == "bms-local-policy":
            _require_regular_directory(path)
            for policy in path.iterdir():
                if policy.name == "revocations.json":
                    record(policy, POLICY_LIMIT)
                elif policy.name != "cache-checkpoint.json":
                    raise TrustRefusal("Unexpected local policy entry")
        elif path.name == "root.json" and path.is_symlink():
            # python-tuf uses a relative symlink on Unix and a regular hard
            # link on Windows without symlink privileges. Allow only its
            # canonical root-history link, never an arbitrary link target.
            link = Path(os.readlink(path))
            if (len(link.parts) != 2 or link.parts[0] != "root_history"
                    or not re.fullmatch(r"[1-9][0-9]*\.root\.json", link.name)):
                raise TrustRefusal("Unexpected cached root link")
            _require_regular_directory(metadata_dir / "root_history")
            record(path, 512_000, metadata_dir / link)
        elif path.name.endswith(".json"):
            record(path)
        else:
            raise TrustRefusal("Unexpected metadata cache entry")
    roots = [key for key in files if key.startswith("root_history/")]
    if roots:
        latest = max(roots, key=lambda key: int(Path(key).name.split(".")[0]))
        if files.get("root.json") != files[latest]:
            raise TrustRefusal("Cached root pointer does not match latest verified root")
    elif "root.json" in files:
        raise TrustRefusal("Cached root history missing")
    return files


def _write_atomic_json(path: Path, payload: dict) -> None:
    temp_path = None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".checkpoint-", delete=False) as f:
            temp_path = Path(f.name)
            f.write(json.dumps(payload, sort_keys=True).encode("utf-8"))
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp_path, path)
    finally:
        if temp_path is not None:
            temp_path.unlink(missing_ok=True)


@contextmanager
def _protect_cache(metadata_dir: Path):
    state_dir = metadata_dir / "bms-local-policy"
    checkpoint = state_dir / "cache-checkpoint.json"
    try:
        actual = _cache_inventory(metadata_dir)
        if checkpoint.exists() or checkpoint.is_symlink():
            saved = json.loads(_bounded_regular_bytes(checkpoint, CHECKPOINT_LIMIT),
                               object_pairs_hook=_no_duplicates)
            if saved != {"schema_version": 1, "files": actual}:
                raise TrustRefusal("Cached trust state differs from integrity checkpoint")
        else:
            # Never silently migrate an already used store, even if it has
            # lost all role files but still has a policy/root-history directory.
            if any(metadata_dir.iterdir()):
                raise TrustRefusal("Trust cache integrity checkpoint missing")
            state_dir.mkdir()
            _write_atomic_json(checkpoint, {"schema_version": 1, "files": actual})
    except (OSError, ValueError) as exc:
        if isinstance(exc, TrustRefusal):
            raise
        raise TrustRefusal("Invalid cached trust checkpoint") from exc
    try:
        yield
    finally:
        # The TUF client persists verified intermediate roles even if a later
        # role fails. Record that actual state, not just successful packages.
        # Abrupt termination between writes leaves a mismatch on next open.
        _write_atomic_json(checkpoint, {"schema_version": 1, "files": _cache_inventory(metadata_dir)})


def _remember_revocations(metadata_dir: Path, current: set[str]) -> set[str]:
    # Keep project policy outside TUF's role filename namespace. This is
    # single-writer fixture state, not protection against local disk rollback.
    state_dir = metadata_dir / "bms-local-policy"
    state_dir.mkdir(exist_ok=True)
    _require_regular_directory(state_dir)
    state = state_dir / "revocations.json"
    if state.exists() or state.is_symlink():
        info = state.lstat()
        if (not stat.S_ISREG(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400
                or info.st_size > POLICY_LIMIT):
            raise TrustRefusal("Invalid persisted revocation state")
        current |= _revocations(state.read_bytes())
    if len(current) > 2048:
        raise TrustRefusal("Revocation history requires a reviewed policy migration")
    payload = json.dumps({"schema_version": 1, "revoked_sha256": sorted(current)}).encode("utf-8")
    temp_path = None
    try:
        with tempfile.NamedTemporaryFile(dir=state_dir, prefix=".revocations-", delete=False) as f:
            temp_path = Path(f.name)
            f.write(payload)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp_path, state)
    finally:
        if temp_path is not None:
            temp_path.unlink(missing_ok=True)
    return current


def _checked_target(updater: Updater, name: str, limit: int):
    info = updater.get_targetinfo(name)
    if info is None or info.path != name:
        raise TrustRefusal("Target missing from current trusted metadata")
    digest = info.hashes.get("sha256", "")
    if not SHA256.fullmatch(digest) or not 0 < info.length <= limit:
        raise TrustRefusal("Target size or SHA-256 outside policy")
    return info, digest


def _top_level_policy(updater: Updater, metadata_dir: Path):
    # The refreshed, verified top-level targets cache belongs to this trusted
    # single-writer client. Never accept policy from a delegated publisher,
    # even if a future catalog accidentally grants a broad path pattern.
    top = Metadata.from_file(str(metadata_dir / "targets.json")).signed
    if not isinstance(top, Targets) or POLICY_TARGET not in top.targets:
        raise TrustRefusal("Revocation policy must be signed by top-level targets")
    info, digest = _checked_target(updater, POLICY_TARGET, POLICY_LIMIT)
    direct = top.targets[POLICY_TARGET]
    if info.length != direct.length or info.hashes != direct.hashes:
        raise TrustRefusal("Revocation policy does not match top-level targets")
    return info, digest


def _check_file(info, path: Path) -> None:
    meta = path.lstat()
    if (not stat.S_ISREG(meta.st_mode) or getattr(meta, "st_file_attributes", 0) & 0x400
            or meta.st_size != info.length):
        raise TrustRefusal("Staged file is not the expected regular file")
    with path.open("rb") as f:
        info.verify_length_and_hashes(f)


def stage_package(*, metadata_dir: Path, staging_dir: Path, pinned_root: bytes,
                  fetcher: FetcherInterface, target_path: str,
                  installed_floor: InstalledFloor | None = None,
                  _inspect: Callable[[Path, str, str, str], None] | None = None) -> StagedPackage:
    """Refresh TUF metadata and atomically stage opaque, verified package bytes.

    The test caller owns both directories and provides an out-of-band pinned
    public root and an offline fetcher. A future manager must own persistent
    state, clock policy, locking, permissions, package parsing and activation.
    """
    match = TARGET.fullmatch(target_path) if len(target_path) <= 256 else None
    if not match:
        raise TrustRefusal("Invalid package target path")
    package_id = match[1]
    if len(package_id) > 128 or any(len(part) > 48 for part in package_id.split(".")):
        raise TrustRefusal("Package ID outside SDK bounds")
    version = tuple(int(part) for part in match[2].split("."))
    _require_regular_directory(metadata_dir)
    _require_regular_directory(staging_dir)
    metadata_real, staging_real = metadata_dir.resolve(), staging_dir.resolve()
    if (metadata_real == staging_real or metadata_real in staging_real.parents
            or staging_real in metadata_real.parents):
        raise TrustRefusal("Trust state and package staging must be separate")
    if not pinned_root or len(pinned_root) > 512_000:
        raise TrustRefusal("Pinned root is missing or oversized")
    with _protect_cache(metadata_dir):
        return _stage_verified(metadata_dir=metadata_dir, staging_dir=staging_dir,
                               pinned_root=pinned_root, fetcher=fetcher, target_path=target_path,
                               package_id=package_id, version=version, version_text=match[2],
                               installed_floor=installed_floor, _inspect=_inspect)


def _stage_verified(*, metadata_dir, staging_dir, pinned_root, fetcher, target_path,
                    package_id, version, version_text, installed_floor, _inspect):
    updater = Updater(str(metadata_dir), ORIGIN + "metadata/", str(staging_dir),
                      ORIGIN + "targets/", fetcher=fetcher, bootstrap=pinned_root,
                      config=UpdaterConfig(max_root_rotations=32, max_delegations=16,
                                           root_max_length=512_000, timestamp_max_length=16_384,
                                           snapshot_max_length=512_000, targets_max_length=1_048_576))
    # Never use cached package bytes as authorization without a successful refresh.
    updater.refresh()
    policy, _ = _top_level_policy(updater, metadata_dir)
    # A same-volume private temporary directory is removed on success or failure.
    # Publish a new content-addressed file by hard link; never replace a prior file.
    with tempfile.TemporaryDirectory(prefix=".incoming-", dir=staging_dir) as temp:
        incoming = Path(temp)
        policy_path = incoming / "revocations.json"
        updater.download_target(policy, str(policy_path))
        revoked = _remember_revocations(metadata_dir, _revocations(policy_path.read_bytes()))
        target, digest = _checked_target(updater, target_path, PACKAGE_LIMIT)
        if digest in revoked:
            raise TrustRefusal("Package digest revoked")
        if installed_floor is not None:
            if (installed_floor.package_id != package_id or not SHA256.fullmatch(installed_floor.sha256)
                    or len(installed_floor.version) != 3
                    or not all(type(v) is int and 0 <= v <= 999_999_999 for v in installed_floor.version)
                    or version < installed_floor.version
                    or (version == installed_floor.version and digest != installed_floor.sha256)):
                raise TrustRefusal("Package downgrade, identity change or same-version replacement")
        final = staging_dir / (digest + ".bms")
        if final.exists() or final.is_symlink():
            _check_file(target, final)
            if _inspect is not None:
                _inspect(final, package_id, version_text, digest)
                _check_file(target, final)
        else:
            package = incoming / "package.bms"
            updater.download_target(target, str(package))
            _check_file(target, package)
            if _inspect is not None:
                _inspect(package, package_id, version_text, digest)
                _check_file(target, package)
            with package.open("rb+") as f:
                os.fsync(f.fileno())
            try:
                os.link(package, final)
            except FileExistsError:
                _check_file(target, final)
    return StagedPackage(final, package_id, version, digest)


def stage_declarative_package(*, inspector: Path, metadata_dir: Path, staging_dir: Path,
                              pinned_root: bytes, fetcher: FetcherInterface, target_path: str,
                              installed_floor: InstalledFloor | None = None) -> StagedPackage:
    """Test-only integration with the real Rust SDK. No installation or activation.

    The trusted harness supplies a locally built, absolute inspector executable;
    no repository metadata or package content can select the executable or args.
    """
    if not inspector.is_absolute() or not inspector.is_file():
        raise TrustRefusal("Trusted SDK inspector unavailable")

    def inspect(path: Path, package_id: str, version: str, digest: str) -> None:
        try:
            proc = subprocess.run([str(inspector), "inspect", str(path)], shell=False,
                                  stdin=subprocess.DEVNULL, capture_output=True, timeout=10,
                                  check=True)
            if len(proc.stdout) > 4096:
                raise TrustRefusal("Unexpected SDK inspection output")
            result = json.loads(proc.stdout, object_pairs_hook=_no_duplicates)
        except (OSError, subprocess.SubprocessError, UnicodeError, json.JSONDecodeError) as exc:
            raise TrustRefusal("SDK rejected package structure or inspection failed") from exc
        if (not isinstance(result, dict)
                or type(result.get("schema_version")) is not int or result["schema_version"] != 1
                or result.get("signature_verified") is not False
                or result.get("activation_authorized") is not False
                or result.get("id") != package_id or result.get("version") != version
                or result.get("sha256") != digest):
            raise TrustRefusal("SDK identity, version or digest differs from signed target")

    return stage_package(metadata_dir=metadata_dir, staging_dir=staging_dir, pinned_root=pinned_root,
                         fetcher=fetcher, target_path=target_path, installed_floor=installed_floor,
                         _inspect=inspect)
