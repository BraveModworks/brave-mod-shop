"""Unit tests for Brave Beta/Nightly early-warning ABI preflight planner."""

import tempfile
import unittest
from pathlib import Path

from test_brave_release_qualification import COMMIT, TAG_SHA
from test_quality_evidence import load

planner = load("plan-brave-channel-preflight")
intake = load("check-brave-release-qualification")


def channel_release(tag, name, *, prerelease=False, draft=False, with_zip=True, sha="5" * 64):
    archive_name = f"brave-{tag}-win32-x64.zip"
    assets = (
        [
            {
                "name": archive_name,
                "id": 99,
                "size": 1234,
                "state": "uploaded",
                "browser_download_url": f"https://github.com/{intake.REPOSITORY}/releases/download/{tag}/{archive_name}",
                "digest": "sha256:" + sha,
            }
        ]
        if with_zip
        else []
    )
    return {
        "id": 200,
        "tag_name": tag,
        "draft": draft,
        "prerelease": prerelease,
        "html_url": intake.RELEASE_URL + tag,
        "published_at": "2026-12-10T01:02:03Z",
        "name": name,
        "assets": assets,
    }


def channel_mock(releases):
    data = {"releases?per_page=30": releases}
    for r in releases:
        tag = r["tag_name"]
        data[f"releases/tags/{tag}"] = r
        data[f"git/ref/tags/{tag}"] = {"ref": f"refs/tags/{tag}", "object": {"type": "tag", "sha": TAG_SHA}}
    data[f"git/tags/{TAG_SHA}"] = None
    return data


class ChannelPreflightTests(unittest.TestCase):
    def test_picks_newest_uploaded_beta_skipping_nightly_stable_draft_and_empty(self):
        releases = [
            channel_release("v1.103.27", "Nightly v1.103.27 (Chromium 160.0.8195.11)\r\n", prerelease=True),
            channel_release("v1.102.67", "Beta v1.102.67 (Chromium 159.0.8154.59)", draft=True),
            channel_release("v1.102.66", "Beta v1.102.66 (Chromium 159.0.8154.59)", prerelease=False, with_zip=False),
            channel_release("v1.101.63", "Release v1.101.63 (Chromium 159.0.8154.59)", prerelease=False),
            channel_release("v1.102.65", "Beta v1.102.65 (Chromium 159.0.8154.59)", prerelease=True, sha="a" * 64),
        ]

        def get(endpoint):
            if endpoint == f"git/tags/{TAG_SHA}":
                return {
                    "sha": TAG_SHA,
                    "tag": "v1.102.65",
                    "object": {"type": "commit", "sha": COMMIT},
                    "verification": {"verified": True, "reason": "valid"},
                }
            return channel_mock(releases)[endpoint]

        plan = planner.plan_preflight(channel="beta", get_brave=get)
        self.assertEqual(plan["channel"], "beta")
        self.assertEqual(plan["brave_tag"], "v1.102.65")
        self.assertEqual(plan["brave_build"], "159.1.102.65")
        self.assertEqual(plan["chromium_major"], 159)
        self.assertEqual(plan["windows_x64_archive"]["sha256"], "a" * 64)

    def test_selects_nightly_and_validates_target_tag_channel(self):
        nightly = channel_release("v1.103.27", "Nightly v1.103.27 (Chromium 160.0.8195.11)", prerelease=True, sha="b" * 64)
        stable = channel_release("v1.101.63", "Release v1.101.63 (Chromium 159.0.8154.59)", prerelease=False)

        def get(endpoint):
            if endpoint == f"git/tags/{TAG_SHA}":
                return {
                    "sha": TAG_SHA,
                    "tag": "v1.103.27",
                    "object": {"type": "commit", "sha": COMMIT},
                    "verification": {"verified": True, "reason": "valid"},
                }
            return channel_mock([nightly, stable])[endpoint]

        plan = planner.plan_preflight(channel="nightly", target_tag="v1.103.27", get_brave=get)
        self.assertEqual(plan["brave_build"], "160.1.103.27")
        self.assertEqual(plan["chromium_major"], 160)

        with self.assertRaises(ValueError):
            planner.plan_preflight(channel="beta", target_tag="v1.101.63", get_brave=get)

        with self.assertRaises(ValueError):
            planner.plan_preflight(channel="beta", target_tag="../bad", get_brave=get)

    def test_rejects_unverified_tag_signature(self):
        beta = channel_release("v1.102.66", "Beta v1.102.66 (Chromium 159.0.8154.59)")

        def get(endpoint):
            if endpoint == f"git/tags/{TAG_SHA}":
                return {
                    "sha": TAG_SHA,
                    "tag": "v1.102.66",
                    "object": {"type": "commit", "sha": COMMIT},
                    "verification": {"verified": False, "reason": "unsigned"},
                }
            return channel_mock([beta])[endpoint]

        with self.assertRaises(ValueError):
            planner.plan_preflight(channel="beta", get_brave=get)

    def test_writes_github_outputs_and_rejects_newlines(self):
        plan = {
            "channel": "beta",
            "brave_tag": "v1.102.66",
            "brave_build": "159.1.102.66",
            "chromium_major": 159,
            "release_url": intake.RELEASE_URL + "v1.102.66",
            "windows_x64_archive": {
                "name": "brave-v1.102.66-win32-x64.zip",
                "download_url": "https://example.invalid/brave.zip",
                "sha256": "c" * 64,
                "bytes": 42,
            },
        }
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out.txt"
            planner.write_github_outputs(out, plan)
            text = out.read_text(encoding="utf-8")
            self.assertIn("channel=beta\n", text)
            self.assertIn("brave_build=159.1.102.66\n", text)
            self.assertIn("chromium_major=159\n", text)

            bad = {**plan, "brave_tag": "v1.102.66\ninjected=1"}
            with self.assertRaises(ValueError):
                planner.write_github_outputs(out, bad)


if __name__ == "__main__":
    unittest.main()
