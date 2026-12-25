"""Check whether the latest official Brave release has Windows x64 evidence."""

import argparse
import importlib.util
import json
import re
import subprocess
from datetime import datetime
from pathlib import Path

REPOSITORY = "brave/brave-browser"
RELEASE_URL = f"https://github.com/{REPOSITORY}/releases/tag/"
TAG = re.compile(r"v[1-9][0-9]{0,3}(?:\.(?:0|[1-9][0-9]{0,4})){2}\Z")
CHROMIUM = re.compile(r"\(Chromium ([1-9][0-9]{0,3})(?:\.[0-9]{1,6}){3}\)\Z")
SHA = re.compile(r"[0-9a-f]{40}\Z")
ASSET_DIGEST = re.compile(r"sha256:([0-9a-f]{64})\Z")
MAX_EVIDENCE_BYTES = 32 * 1024 * 1024


def require(condition, message):
    if not condition:
        raise ValueError(message)


def github(endpoint):
    output = subprocess.check_output(
        ["gh", "api", f"repos/{REPOSITORY}/{endpoint}"], timeout=25,
    )
    return json.loads(output)


def windows_asset(release, tag):
    name = f"brave-{tag}-win32-x64.zip"
    assets = [asset for asset in release["assets"] if asset["name"] == name]
    require(len(assets) == 1, "Expected one official Windows x64 archive")
    asset = assets[0]
    url = f"https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"
    require(asset["state"] == "uploaded" and asset["browser_download_url"] == url,
            "Unexpected archive state or URL")
    require(type(asset["id"]) is int and asset["id"] > 0
            and type(asset["size"]) is int and asset["size"] > 0, "Invalid archive identity")
    digest = asset["digest"]
    match = ASSET_DIGEST.fullmatch(digest) if isinstance(digest, str) else None
    require(match, "Missing archive SHA-256")
    return {"id": asset["id"], "name": name, "bytes": asset["size"],
            "sha256": match.group(1), "download_url": url}


def official_release(get=github):
    release = get("releases/latest")
    tag = release["tag_name"]
    require(isinstance(tag, str) and TAG.fullmatch(tag), "Unexpected stable release tag")
    require(release["draft"] is False and release["prerelease"] is False, "Expected a stable release")
    require(release["html_url"] == RELEASE_URL + tag, "Unexpected release URL")
    require(type(release["id"]) is int and release["id"] > 0, "Invalid release ID")
    published = datetime.fromisoformat(release["published_at"])
    require(published.tzinfo is not None, "Missing release publication timezone")
    name = release["name"]
    title = name.strip() if isinstance(name, str) else ""
    require(title.startswith(f"Release {tag} "), "Expected an official stable release title")
    chromium = CHROMIUM.search(title)
    require(chromium, "Release title does not identify a Chromium build")

    ref = get(f"git/ref/tags/{tag}")
    ref_object = ref["object"]
    require(ref["ref"] == f"refs/tags/{tag}" and ref_object["type"] == "tag",
            "Expected an annotated release tag")
    tag_sha = ref_object["sha"]
    require(isinstance(tag_sha, str) and SHA.fullmatch(tag_sha), "Invalid release tag identity")
    annotated_tag = get(f"git/tags/{tag_sha}")
    verification = annotated_tag["verification"]
    commit = annotated_tag["object"]
    require(annotated_tag["sha"] == tag_sha and annotated_tag["tag"] == tag
            and commit["type"] == "commit" and isinstance(commit["sha"], str)
            and SHA.fullmatch(commit["sha"]), "Release tag identity mismatch")
    require(verification["verified"] is True and verification["reason"] == "valid",
            "GitHub could not verify the official release tag")
    return {
        "tag": tag, "release_id": release["id"], "release_url": RELEASE_URL + tag,
        "published_at": published.isoformat(), "brave_source_revision": commit["sha"],
        "windows_x64_build": f"{chromium.group(1)}.{tag[1:]}",
        "windows_x64_archive": windows_asset(release, tag),
    }


def validate_live(record):
    path = Path(__file__).with_name("validate-live-evidence.py")
    spec = importlib.util.spec_from_file_location("validate_live_evidence", path)
    validator = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(validator)
    return validator.validate(record, require_live=True)


def qualification(candidate, evidence_directory):
    build = candidate["windows_x64_build"]
    evidence_path = evidence_directory / f"{build}.json"
    result = {
        "schema_version": 1, **candidate, "platform": "windows-x64",
        "status": "qualification-required", "activation_authorized": False,
    }
    try:
        with evidence_path.open("rb") as stream:
            data = stream.read(MAX_EVIDENCE_BYTES + 1)
    except FileNotFoundError:
        return result
    require(len(data) <= MAX_EVIDENCE_BYTES, "Compatibility evidence is too large")
    record = json.loads(data.decode("utf-8-sig"))
    browser = record["browser"]
    require(browser["version"] == build
            and type(browser["upstream_release_id"]) is int
            and browser["upstream_release_id"] == candidate["release_id"]
            and browser["upstream_source_revision"] == candidate["brave_source_revision"]
            and browser["upstream_archive_sha256"] == candidate["windows_x64_archive"]["sha256"],
            "Evidence belongs to a different Brave release")
    report = validate_live(record)
    failed = [gate for gate, passed in report["gates"].items() if not passed]
    return {
        **result,
        "status": "checks-failed" if failed else "evidence-checks-passed",
        "failed_checks": failed,
        "browser_sha256": browser["sha256"].lower(),
        "adapter_sha256": browser["adapter_sha256"].lower(),
        "evidence_source_revision": record["source_revision"].lower(),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    root = Path(__file__).resolve().parents[1]
    parser.add_argument("--evidence-dir", type=Path, default=root / "native/qualification/windows-x64")
    args = parser.parse_args()
    try:
        report = qualification(official_release(), args.evidence_dir)
    except (OSError, ValueError, KeyError, TypeError, OverflowError, subprocess.SubprocessError) as error:
        parser.exit(2, f"Could not check release qualification: {error}\n")
    print(json.dumps(report, indent=2))
    return int(report["status"] == "checks-failed")


if __name__ == "__main__":
    raise SystemExit(main())
