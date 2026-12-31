"""Unit tests for automated Brave runtime release planning."""

import tempfile
import unittest
from pathlib import Path

from test_brave_release_qualification import ARCHIVE_SHA, BUILD, TAG, responses
from test_quality_evidence import load

planner = load("plan-brave-runtime-release")


def runtime_release(build, revision, **changes):
    return {
        "tag_name": f"runtime-v1-brave-{build}-r{revision}",
        "draft": False,
        "prerelease": True,
        "assets": [{"name": name, "state": "uploaded"} for name in sorted(planner.REQUIRED_ASSETS)],
        **changes,
    }


class RuntimeReleasePlanTests(unittest.TestCase):
    def test_plans_revision_1_when_no_runtime_exists_for_build(self):
        existing = [
            runtime_release("158.1.100.59", 2),
            runtime_release("159.1.101.63", 1),
            runtime_release(BUILD, "0"),
            runtime_release(BUILD, "01"),
        ]
        plan = planner.plan_release(
            get_brave=responses().__getitem__,
            get_shop_releases=lambda _: existing,
        )
        self.assertTrue(plan["should_build"])
        self.assertEqual(plan["windows_x64_build"], BUILD)
        self.assertEqual(plan["existing_revision"], 0)
        self.assertEqual(plan["next_revision"], 1)
        self.assertEqual(plan["release_tag"], f"runtime-v1-brave-{BUILD}-r1")
        self.assertEqual(plan["windows_x64_archive"]["sha256"], ARCHIVE_SHA)
        self.assertEqual(plan["base_release_tag"], "runtime-v1-brave-158.1.100.59-r2")

    def test_incomplete_releases_and_tags_reserve_a_revision_without_blocking_a_retry(self):
        existing = [
            runtime_release(BUILD, 1, draft=True),
            runtime_release(BUILD, 2, assets=[]),
            runtime_release(BUILD, 3, prerelease=False),
        ]
        plan = planner.plan_release(
            get_brave=responses().__getitem__,
            get_shop_releases=lambda _: existing,
            get_shop_refs=lambda *_: [{"ref": f"refs/tags/runtime-v1-brave-{BUILD}-r4"}],
        )
        self.assertTrue(plan["should_build"])
        self.assertEqual(plan["existing_revision"], 0)
        self.assertEqual(plan["next_revision"], 5)
        self.assertEqual(plan["base_release_tag"], "")

    def test_skips_when_runtime_already_published_unless_forced(self):
        existing = [
            runtime_release(BUILD, 1),
            runtime_release(BUILD, 2),
        ]
        skipped = planner.plan_release(
            get_brave=responses().__getitem__,
            get_shop_releases=lambda _: existing,
        )
        self.assertFalse(skipped["should_build"])
        self.assertEqual(skipped["existing_revision"], 2)
        self.assertEqual(skipped["next_revision"], 3)
        self.assertEqual(skipped["release_tag"], f"runtime-v1-brave-{BUILD}-r3")

        forced = planner.plan_release(
            force_revision=True,
            get_brave=responses().__getitem__,
            get_shop_releases=lambda _: existing,
        )
        self.assertTrue(forced["should_build"])
        self.assertEqual(forced["next_revision"], 3)
        self.assertEqual(forced["base_release_tag"], f"runtime-v1-brave-{BUILD}-r2")

    def test_supports_explicit_target_tag_and_rejects_invalid_tags(self):
        mock = responses()
        mock[f"releases/tags/{TAG}"] = mock.pop("releases/latest")
        plan = planner.plan_release(
            target_tag=TAG,
            get_brave=mock.__getitem__,
            get_shop_releases=lambda _: [],
        )
        self.assertEqual(plan["tag"], TAG)
        self.assertTrue(plan["should_build"])

        with self.assertRaises(ValueError):
            planner.plan_release(
                target_tag="../bad",
                get_brave=mock.__getitem__,
                get_shop_releases=lambda _: [],
            )

    def test_refuses_beta_and_nightly_tags_marked_as_stable(self):
        for channel in ("Beta", "Nightly"):
            with self.subTest(channel=channel):
                mock = responses()
                explicit = mock.pop("releases/latest")
                explicit["name"] = f"{channel} {TAG} (Chromium 158.0.8127.108)"
                mock[f"releases/tags/{TAG}"] = explicit
                with self.assertRaisesRegex(ValueError, "official stable release title"):
                    planner.plan_release(
                        target_tag=TAG,
                        get_brave=mock.__getitem__,
                        get_shop_releases=lambda _: [],
                    )

    def test_writes_github_outputs(self):
        plan = planner.plan_release(
            get_brave=responses().__getitem__,
            get_shop_releases=lambda _: [],
        )
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "github_output.txt"
            planner.write_github_outputs(out, plan)
            text = out.read_text(encoding="utf-8")
            self.assertIn("should_build=true\n", text)
            self.assertIn(f"brave_build={BUILD}\n", text)
            self.assertIn(f"release_tag=runtime-v1-brave-{BUILD}-r1\n", text)
            self.assertIn(f"archive_sha256={ARCHIVE_SHA}\n", text)


if __name__ == "__main__":
    unittest.main()
