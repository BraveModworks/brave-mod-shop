"""Decide whether a new first-party Brave runtime prerelease should be built."""

import argparse
import importlib.util
import json
import re
import subprocess
from pathlib import Path

SHOP_REPOSITORY = "BraveModworks/brave-mod-shop"
CANONICAL_SHOP = re.compile(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+\Z")
RUNTIME_TAG = re.compile(
    r"runtime-v1-brave-([1-9][0-9]{0,3}(?:\.(?:0|[1-9][0-9]{0,4})){3})-r([1-9][0-9]{0,9})\Z"
)
MAX_REVISION = 0xFFFFFFFF
REQUIRED_ASSETS = {"runtime.json", "runtime-controller.exe", "runtime-launcher.exe", "runtime-adapter.dll"}


def load_intake():
    path = Path(__file__).with_name("check-brave-release-qualification.py")
    spec = importlib.util.spec_from_file_location("check_brave_release_qualification", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def gh_json(endpoint, paginate=False):
    cmd = ["gh", "api"]
    if paginate:
        cmd.extend(["--paginate", "--slurp"])
    cmd.append(endpoint)
    output = subprocess.check_output(cmd, timeout=30)
    data = json.loads(output)
    if paginate:
        merged = []
        for page in data:
            merged.extend(page)
        return merged
    return data


def official_release_for_tag(intake, target_tag=None, get=None):
    """Verify either Brave's latest stable release or a specific stable tag."""
    if get is None:
        get = intake.github
    if not target_tag:
        return intake.official_release(get)
    intake.require(
        isinstance(target_tag, str) and intake.TAG.fullmatch(target_tag),
        "Unexpected target Brave release tag",
    )

    def routed_get(endpoint):
        if endpoint == "releases/latest":
            return get(f"releases/tags/{target_tag}")
        return get(endpoint)

    release = intake.official_release(routed_get)
    intake.require(release["tag"] == target_tag, "Resolved release tag mismatch")
    return release


def parse_runtime_tag(tag):
    match = RUNTIME_TAG.fullmatch(tag) if isinstance(tag, str) else None
    if match is None or int(match[2]) > MAX_REVISION:
        return "", 0
    return match[1], int(match[2])


def published_runtime(release):
    if release.get("draft") is not False or release.get("prerelease") is not True:
        return False
    assets = [asset.get("name") for asset in release.get("assets", []) if asset.get("state") == "uploaded"]
    return all(assets.count(name) == 1 for name in REQUIRED_ASSETS)


def highest_runtime_revision(releases, build):
    versions = (parse_runtime_tag(release.get("tag_name")) for release in releases if published_runtime(release))
    return max((revision for version, revision in versions if version == build), default=0)


def preceding_runtime_tag(releases, build):
    """Prefer the nearest published runtime for this or an earlier Brave build."""
    target = tuple(map(int, build.split(".")))
    candidates = []
    for release in releases:
        tag = release.get("tag_name")
        version, revision = parse_runtime_tag(tag)
        if not version or not published_runtime(release):
            continue
        parts = tuple(map(int, version.split(".")))
        if parts <= target:
            candidates.append((parts, revision, tag))
    return max(candidates)[2] if candidates else ""


def plan_release(
    shop_repo=SHOP_REPOSITORY,
    target_tag=None,
    force_revision=False,
    get_brave=None,
    get_shop_releases=None,
    get_shop_refs=None,
):
    if not isinstance(shop_repo, str) or not CANONICAL_SHOP.fullmatch(shop_repo):
        raise ValueError("Invalid shop repository name")
    intake = load_intake()
    candidate = official_release_for_tag(intake, target_tag=target_tag, get=get_brave)
    if get_shop_releases is None:
        releases = gh_json(f"repos/{shop_repo}/releases?per_page=100", paginate=True)
    else:
        releases = get_shop_releases(shop_repo)
    build = candidate["windows_x64_build"]
    existing = highest_runtime_revision(releases, build)
    should_build = existing == 0 or bool(force_revision)
    occupied_tags = [release.get("tag_name") for release in releases]
    if should_build:
        if get_shop_refs is None and get_shop_releases is None:
            get_shop_refs = lambda repo, target: gh_json(
                f"repos/{repo}/git/matching-refs/tags/runtime-v1-brave-{target}-r"
            )
        if get_shop_refs is not None:
            occupied_tags.extend(ref["ref"].removeprefix("refs/tags/") for ref in get_shop_refs(shop_repo, build))
    occupied = (parse_runtime_tag(tag) for tag in occupied_tags)
    next_rev = max((revision for version, revision in occupied if version == build), default=0) + 1
    if should_build and next_rev > MAX_REVISION:
        raise ValueError("No compatible runtime revision remains for this Brave build")
    return {
        "schema_version": 1,
        "shop_repository": shop_repo,
        "tag": candidate["tag"],
        "release_id": candidate["release_id"],
        "release_url": candidate["release_url"],
        "published_at": candidate["published_at"],
        "brave_source_revision": candidate["brave_source_revision"],
        "windows_x64_build": build,
        "windows_x64_archive": candidate["windows_x64_archive"],
        "existing_revision": existing,
        "next_revision": next_rev,
        "release_tag": f"runtime-v1-brave-{build}-r{next_rev}",
        "should_build": should_build,
        "base_release_tag": preceding_runtime_tag(releases, build) if should_build else "",
    }


def write_github_outputs(path, plan):
    archive = plan["windows_x64_archive"]
    lines = [
        f"should_build={'true' if plan['should_build'] else 'false'}",
        f"brave_tag={plan['tag']}",
        f"brave_build={plan['windows_x64_build']}",
        f"archive_name={archive['name']}",
        f"archive_url={archive['download_url']}",
        f"archive_sha256={archive['sha256']}",
        f"archive_bytes={archive['bytes']}",
        f"existing_revision={plan['existing_revision']}",
        f"next_revision={plan['next_revision']}",
        f"release_tag={plan['release_tag']}",
        f"base_release_tag={plan['base_release_tag']}",
    ]
    for line in lines:
        if "\n" in line or "\r" in line:
            raise ValueError("Unexpected newline in GitHub Actions output")
    with Path(path).open("a", encoding="utf-8") as stream:
        stream.write("\n".join(lines) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--shop-repo", default=SHOP_REPOSITORY)
    parser.add_argument("--target-tag", default=None)
    parser.add_argument("--force-revision", action="store_true")
    parser.add_argument("--github-output", type=Path, default=None)
    args = parser.parse_args()
    try:
        plan = plan_release(
            shop_repo=args.shop_repo,
            target_tag=args.target_tag or None,
            force_revision=args.force_revision,
        )
        if args.github_output is not None:
            write_github_outputs(args.github_output, plan)
    except (OSError, ValueError, KeyError, TypeError, OverflowError, subprocess.SubprocessError) as error:
        parser.exit(2, f"Could not plan runtime release: {error}\n")
    print(json.dumps(plan, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
