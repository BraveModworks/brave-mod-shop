"""Reproduce release-profile tests using public, synthetic keys only.

These are not release signing keys or independently reviewed release evidence.
"""
import json
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from generate_preview_lease import (
    binding, bundle, canonical, MOD_ID, reviewed_entry, role_fields, sha, target_path,
)

RELEASE_MOD_ID = "github.repository.r100"

ROLE_KEYS = {
    "root": ("root-a", "root-b"),
    "targets": ("targets-a", "targets-b"),
    "snapshot": ("snapshot",),
    "timestamp": ("timestamp",),
    "publisher": ("publisher",),
}
SIGNERS = {
    name: Ed25519PrivateKey.from_private_bytes(bytes([index + 51]) * 32)
    for index, name in enumerate(name for keys in ROLE_KEYS.values() for name in keys)
}
KEYS = {
    name: {"keytype": "ed25519", "scheme": "ed25519",
           "keyval": {"public": signer.public_key().public_bytes_raw().hex()}}
    for name, signer in SIGNERS.items()
}
KEY_IDS = {name: sha(canonical(key)) for name, key in KEYS.items()}


def sign(role, body):
    signatures = [{"keyid": KEY_IDS[name], "sig": SIGNERS[name].sign(canonical(body)).hex()}
                  for name in ROLE_KEYS[role]]
    return canonical({"signed": body, "signatures": signatures})


def role_keys(role):
    return {"keyids": [KEY_IDS[name] for name in ROLE_KEYS[role]],
            "threshold": len(ROLE_KEYS[role])}


def root(version=1, weak=False):
    top = ("root", "targets", "snapshot", "timestamp")
    roles = {role: role_keys(role) for role in top}
    if weak:
        roles["root"]["threshold"] = 1
    return sign("root", dict(
        role_fields("root", version), consistent_snapshot=True, roles=roles,
        keys={KEY_IDS[name]: KEYS[name] for role in top for name in ROLE_KEYS[role]},
    ))


def revision(number, version, *, test_profile=False, missing_review=False,
             revoked=False, shared_publisher=False, weak_root=False,
             mod_id=RELEASE_MOD_ID):
    manifest, package = bundle(version, mod_id)
    entry = reviewed_entry(manifest, package)
    if not test_profile:
        entry["review"].update(kind="release-catalog-review", decision="accept-release")
        if not missing_review:
            entry["review"]["reviewEvidenceSha256"] = sha(b"Synthetic release review fixture")
    policy = canonical({"schema_version": 1, "revoked_sha256": [sha(package)] if revoked else []})
    index = canonical({"schemaVersion": 1,
                       "kind": "offline-test-catalog" if test_profile else "release-catalog",
                       "revision": number, "entries": [entry]})
    payloads = {"policy/revocations.json": policy, "catalog/index.json": index}
    signer = "snapshot" if shared_publisher else "publisher"
    top = sign("targets", dict(role_fields("targets", number),
        targets={name: binding(data) for name, data in payloads.items()},
        delegations={"keys": {KEY_IDS[signer]: KEYS[signer]},
                     "roles": [dict(role_keys(signer), name="publisher",
                                    terminating=True, paths=[f"mods/{mod_id}/*"])]}))
    publisher = sign(signer, dict(role_fields("targets", number),
        targets={entry["packageTarget"]: binding(package)}))
    snapshot = sign("snapshot", dict(role_fields("snapshot", number), meta={
        name + ".json": dict(binding(data), version=number)
        for name, data in (("targets", top), ("publisher", publisher))
    }))
    timestamp = sign("timestamp", dict(role_fields("timestamp", number),
        meta={"snapshot.json": dict(binding(snapshot), version=number)}))
    files = {f"metadata/{number}.{name}.json": data.hex()
             for name, data in (("targets", top), ("publisher", publisher), ("snapshot", snapshot))}
    files["metadata/timestamp.json"] = timestamp.hex()
    if weak_root:
        files["metadata/2.root.json"] = root(2, weak=True).hex()
    payloads[entry["packageTarget"]] = package
    files.update({target_path(name, data): data.hex() for name, data in payloads.items()})
    return {"index_sha256": sha(index), "package_sha256": sha(package), "files": files}


def main():
    data = {"root": root().hex(), "id": RELEASE_MOD_ID, "revisions": [
        revision(1, "1.0.0"),
        revision(2, "2.0.0"),
        revision(3, "2.0.0", missing_review=True, revoked=True),
        revision(4, "2.0.0"),
        revision(5, "1.0.0", test_profile=True),
        revision(6, "1.0.0", shared_publisher=True),
        revision(7, "1.0.0", weak_root=True),
        revision(8, "1.0.0", mod_id=MOD_ID),
        revision(9, "1.0.0", mod_id="github.repository.r101"),
    ]}
    Path(__file__).with_name("release_catalog.json").write_text(
        json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
