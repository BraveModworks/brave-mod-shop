"""Independent reviewed-package fixture construction for native trust tests."""
import subprocess

from catalog_reference import canonical, decode, sha
from test_catalog_reference import listing


def pack_reviewed(sdk, source, output, kind):
    subprocess.run([sdk, "pack", str(source), str(output)], check=True,
                   capture_output=True, timeout=20)
    raw = output.read_bytes()
    manifest = decode((source / "manifest.json").read_bytes())
    info = listing()
    info["compatibility"]["testedBraveBuilds"] = []
    preview = {
        "schemaVersion": 1, "kind": "unsigned-developer-preview",
        "manifest": manifest, "listing": info,
        "artifact": {"name": output.name, "format": kind,
                     "bytes": len(raw), "sha256": sha(raw)},
        "files": [
            {"path": name, "bytes": 1, "sha256": sha(b"x")}
            for name in ("README.md", "CHANGELOG.md")
        ],
    }
    review = {
        "schemaVersion": 1, "kind": ("synthetic-host-chooser-review"
                                    if kind == "BMSDEV02" else "synthetic-catalog-review"),
        "repository": info["repository"], "repositoryId": 100,
        "publisherId": 200, "commit": "a" * 40, "releaseId": 300,
        "assetId": 400, "packageSha256": sha(raw),
        "approvedCapabilities": sorted(manifest["capabilities"]),
        "licenseReviewed": True, "sourceReviewed": True,
        "decision": "accept-test-only",
        "previewSha256": sha(canonical(preview)),
        "listingSha256": sha(canonical(info)),
    }
    return {
        "preview": preview, "review": review,
        "packageTarget": f"mods/{manifest['id']}/{manifest['version']}.bms",
        "verifiedBraveBuilds": [], "activationAuthorized": False,
    }, raw


def publish_reviewed(repo, entry, package, version, *, entries=None, revoked=()):
    raw = canonical({"schemaVersion": 1, "kind": "offline-test-catalog",
                     "revision": version,
                     "entries": [entry] if entries is None else entries})
    repo.publish_catalog(version, raw, entry, package, revoked=revoked)
    return {
        "indexSha256": sha(raw),
        "id": entry["preview"]["manifest"]["id"],
        "packageSha256": entry["preview"]["artifact"]["sha256"],
    }
