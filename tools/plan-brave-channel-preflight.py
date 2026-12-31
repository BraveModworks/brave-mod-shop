"""Select and verify the latest Brave Beta or Nightly Windows x64 release for ABI preflight."""

import argparse
import importlib.util
import json
import subprocess
from datetime import datetime
from pathlib import Path

CHANNEL_PREFIXES = {
    "beta": "Beta ",
    "nightly": "Nightly ",
}


def load_intake():
    path = Path(__file__).with_name("check-brave-release-qualification.py")
    spec = importlib.util.spec_from_file_location("check_brave_release_qualification", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def verify_channel_release(intake, release, channel, get):
    """Verify official Brave Beta/Nightly release metadata, archive, and signed Git tag."""
    if channel not in CHANNEL_PREFIXES:
        raise ValueError(f"Unsupported Brave channel: {channel}")
    prefix = CHANNEL_PREFIXES[channel]
    intake.require(isinstance(release, dict), "Expected release JSON object")
    intake.require(release.get("draft") is False, "Expected a non-draft release")

    tag = release.get("tag_name")
    intake.require(isinstance(tag, str) and intake.TAG.fullmatch(tag), "Unexpected release tag")
    intake.require(release.get("html_url") == intake.RELEASE_URL + tag, "Unexpected release URL")
    intake.require(type(release.get("id")) is int and release["id"] > 0, "Invalid release ID")

    published = datetime.fromisoformat(release["published_at"])
    intake.require(published.tzinfo is not None, "Missing release publication timezone")

    name = release.get("name")
    stripped = name.strip() if isinstance(name, str) else ""
    intake.require(stripped.startswith(prefix), f"Release title does not belong to Brave {channel}")
    chromium = intake.CHROMIUM.search(stripped)
    intake.require(chromium, "Release title does not identify a Chromium build")

    ref = get(f"git/ref/tags/{tag}")
    ref_object = ref["object"]
    intake.require(
        ref["ref"] == f"refs/tags/{tag}" and ref_object["type"] == "tag",
        "Expected an annotated release tag",
    )
    tag_sha = ref_object["sha"]
    intake.require(isinstance(tag_sha, str) and intake.SHA.fullmatch(tag_sha), "Invalid release tag identity")
    annotated_tag = get(f"git/tags/{tag_sha}")
    verification = annotated_tag["verification"]
    commit = annotated_tag["object"]
    intake.require(
        annotated_tag["sha"] == tag_sha
        and annotated_tag["tag"] == tag
        and commit["type"] == "commit"
        and isinstance(commit["sha"], str)
        and intake.SHA.fullmatch(commit["sha"]),
        "Release tag identity mismatch",
    )
    intake.require(
        verification["verified"] is True and verification["reason"] == "valid",
        "GitHub could not verify the official release tag",
    )

    archive = intake.release_asset(release, tag, f"brave-{tag}-win32-x64.zip")
    chromium_major = int(chromium.group(1))
    return {
        "schema_version": 1,
        "channel": channel,
        "brave_tag": tag,
        "brave_build": f"{chromium_major}.{tag[1:]}",
        "chromium_major": chromium_major,
        "release_id": release["id"],
        "release_url": intake.RELEASE_URL + tag,
        "published_at": published.isoformat(),
        "brave_source_revision": commit["sha"],
        "windows_x64_archive": archive,
    }


def plan_preflight(channel="beta", target_tag=None, get_brave=None):
    """Find and verify either a specific tag or the latest Windows x64 release for the channel."""
    if channel not in CHANNEL_PREFIXES:
        raise ValueError(f"Unsupported Brave channel: {channel}")
    intake = load_intake()
    get = intake.github if get_brave is None else get_brave

    if target_tag:
        intake.require(
            isinstance(target_tag, str) and intake.TAG.fullmatch(target_tag),
            "Unexpected target Brave release tag",
        )
        release = get(f"releases/tags/{target_tag}")
        plan = verify_channel_release(intake, release, channel, get)
        intake.require(plan["brave_tag"] == target_tag, "Resolved release tag mismatch")
        return plan

    prefix = CHANNEL_PREFIXES[channel]
    releases = get("releases?per_page=30")
    intake.require(isinstance(releases, list), "Expected list of Brave releases")
    for release in releases:
        if not isinstance(release, dict) or release.get("draft") is not False:
            continue
        name = release.get("name")
        if not isinstance(name, str) or not name.strip().startswith(prefix):
            continue
        tag = release.get("tag_name")
        if not isinstance(tag, str) or not intake.TAG.fullmatch(tag):
            continue
        expected_zip = f"brave-{tag}-win32-x64.zip"
        assets = release.get("assets") or []
        if not any(isinstance(a, dict) and a.get("name") == expected_zip and a.get("state") == "uploaded" for a in assets):
            continue
        return verify_channel_release(intake, release, channel, get)

    raise ValueError(f"No uploaded Windows x64 Brave {channel} release found in recent releases")


def write_github_outputs(path, plan):
    archive = plan["windows_x64_archive"]
    lines = [
        f"channel={plan['channel']}",
        f"brave_tag={plan['brave_tag']}",
        f"brave_build={plan['brave_build']}",
        f"chromium_major={plan['chromium_major']}",
        f"release_url={plan['release_url']}",
        f"archive_name={archive['name']}",
        f"archive_url={archive['download_url']}",
        f"archive_sha256={archive['sha256']}",
        f"archive_bytes={archive['bytes']}",
    ]
    for line in lines:
        if "\n" in line or "\r" in line:
            raise ValueError("Unexpected newline in GitHub Actions output")
    with Path(path).open("a", encoding="utf-8") as stream:
        stream.write("\n".join(lines) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--channel", choices=("beta", "nightly"), default="beta")
    parser.add_argument("--target-tag", default=None)
    parser.add_argument("--github-output", type=Path, default=None)
    args = parser.parse_args()
    try:
        plan = plan_preflight(channel=args.channel, target_tag=args.target_tag or None)
        if args.github_output is not None:
            write_github_outputs(args.github_output, plan)
    except (OSError, ValueError, KeyError, TypeError, OverflowError, subprocess.SubprocessError) as error:
        parser.exit(2, f"Could not plan Brave {args.channel} preflight: {error}\n")
    print(json.dumps(plan, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
