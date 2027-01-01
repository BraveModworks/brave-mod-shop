"""Generate deterministic, synthetic signed TUF fixtures for the lease tests.

Run with Python and cryptography installed. The keys below are public test
seeds; they must never be used outside fixtures. No network access is needed.
"""
import hashlib
import json
import struct
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

EXPIRY = "2099-01-01T00:00:00Z"
MOD_ID = "dev.example.tab-groups"
ROLES = ("root", "targets", "snapshot", "timestamp", "publisher")


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


SIGNERS = {
    role: Ed25519PrivateKey.from_private_bytes(bytes([index + 1]) * 32)
    for index, role in enumerate(ROLES)
}
KEYS = {
    role: {"keytype": "ed25519", "scheme": "ed25519",
           "keyval": {"public": signer.public_key().public_bytes_raw().hex()}}
    for role, signer in SIGNERS.items()
}
KEY_IDS = {role: sha(canonical(key)) for role, key in KEYS.items()}


def sign(role, body):
    signature = SIGNERS[role].sign(canonical(body)).hex()
    return canonical({"signed": body, "signatures": [{"keyid": KEY_IDS[role], "sig": signature}]})


def role_fields(kind, version):
    return {"_type": kind, "version": version, "spec_version": "1.0.31", "expires": EXPIRY}


def role_keys(role):
    return {"keyids": [KEY_IDS[role]], "threshold": 1}


def root():
    top = ROLES[:-1]
    return sign("root", dict(
        role_fields("root", 1), consistent_snapshot=True,
        keys={KEY_IDS[role]: KEYS[role] for role in top},
        roles={role: role_keys(role) for role in top},
    ))


def bundle(version, mod_id=MOD_ID):
    manifest = {
        "schemaVersion": 1, "id": mod_id, "name": "Tab Group Layout Fixture",
        "version": version, "sdk": ">=0.1.0 <0.2.0",
        "entry": {"kind": "declarative", "path": "layout.json"},
        "capabilities": ["ui.layout.tabs", "ui.layout.rows", "ui.tab-groups"],
        "slots": [{"id": "tab-strip", "mode": "exclusive"}], "license": "Apache-2.0",
    }
    layout = {
        "tabHeightPx": 36, "tabGapPx": 3,
        "rowPolicy": {"version": 1, "rules": [{"group": "activeGroup", "minMembers": 2, "row": 1}]},
        "tabGroupPolicy": {"version": 1, "restoreLastActive": True},
    }
    payload = b"BMSDEV01"
    for entry in (canonical(manifest), canonical(layout), None, None, None):
        payload += struct.pack("<I", len(entry) if entry is not None else 0xFFFFFFFF)
        if entry is not None:
            payload += entry
    return manifest, payload + hashlib.sha256(payload).digest()


def reviewed_entry(manifest, package):
    listing = {
        "schemaVersion": 1, "authors": [{"name": "Example author", "role": "author"}],
        "summary": "Synthetic tab layout", "description": "Test-only reviewed source snapshot.",
        "category": "tabs", "tags": ["layout", "tabs"], "repository": "example-owner/example-mod",
        "documentationPath": "README.md", "changelogPath": "CHANGELOG.md",
        "compatibility": {"platforms": ["windows-x64"], "testedBraveBuilds": []},
        "dataUse": "No browser data; synthetic layout only.", "screenshots": [],
    }
    preview = {
        "schemaVersion": 1, "kind": "unsigned-developer-preview", "manifest": manifest,
        "listing": listing,
        "artifact": {"name": "fixture.bmsdev", "format": "BMSDEV01",
                     "bytes": len(package), "sha256": sha(package)},
        "files": [{"path": name, "bytes": 1, "sha256": sha(b"x")}
                  for name in ("README.md", "CHANGELOG.md")],
    }
    review = {
        "schemaVersion": 1, "kind": "synthetic-catalog-review",
        "repository": listing["repository"], "repositoryId": 100, "publisherId": 200,
        "commit": "a" * 40, "releaseId": 300, "assetId": 400, "packageSha256": sha(package),
        "approvedCapabilities": sorted(manifest["capabilities"]),
        "licenseReviewed": True, "sourceReviewed": True, "decision": "accept-test-only",
        "previewSha256": sha(canonical(preview)), "listingSha256": sha(canonical(listing)),
    }
    return {"preview": preview, "review": review,
            "packageTarget": f"mods/{manifest['id']}/{manifest['version']}.bms",
            "verifiedBraveBuilds": [], "activationAuthorized": False}


def binding(data):
    return {"length": len(data), "hashes": {"sha256": sha(data)}}


def target_path(name, data):
    parent, leaf = name.rsplit("/", 1)
    return f"targets/{parent}/{sha(data)}.{leaf}"


def revision(number, version, revoked=False, expired=False):
    manifest, package = bundle(version)
    entry = reviewed_entry(manifest, package)
    policy = canonical({"schema_version": 1, "revoked_sha256": [sha(package)] if revoked else []})
    index = canonical({"schemaVersion": 1, "kind": "offline-test-catalog",
                       "revision": number, "entries": [entry]})
    payloads = {"policy/revocations.json": policy, "catalog/index.json": index}
    top = sign("targets", dict(role_fields("targets", number),
        targets={name: binding(data) for name, data in payloads.items()},
        delegations={"keys": {KEY_IDS["publisher"]: KEYS["publisher"]},
                     "roles": [dict(role_keys("publisher"), name="publisher",
                                    terminating=True, paths=[f"mods/{MOD_ID}/*"])]}))
    publisher = sign("publisher", dict(role_fields("targets", number),
        targets={entry["packageTarget"]: binding(package)}))
    snapshot = sign("snapshot", dict(role_fields("snapshot", number), meta={
        name + ".json": dict(binding(data), version=number)
        for name, data in (("targets", top), ("publisher", publisher))
    }))
    timestamp = sign("timestamp", dict(role_fields("timestamp", number),
        expires="2000-01-01T00:00:00Z" if expired else EXPIRY,
        meta={"snapshot.json": dict(binding(snapshot), version=number)}))
    files = {f"metadata/{number}.{name}.json": data.hex()
             for name, data in (("targets", top), ("publisher", publisher), ("snapshot", snapshot))}
    files["metadata/timestamp.json"] = timestamp.hex()
    payloads[entry["packageTarget"]] = package
    files.update({target_path(name, data): data.hex() for name, data in payloads.items()})
    return {"index_sha256": sha(index), "package_sha256": sha(package), "files": files}


def main():
    data = {"root": root().hex(), "id": MOD_ID, "revisions": [
        revision(1, "1.0.0"),
        revision(2, "2.0.0"),
        revision(3, "2.0.0", revoked=True),
        revision(4, "2.0.0"),
        revision(5, "1.0.0"),
        revision(6, "1.0.0", expired=True),
    ]}
    Path(__file__).with_name("preview_lease.json").write_text(
        json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
