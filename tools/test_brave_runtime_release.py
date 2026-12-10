"""Unit tests for automated Brave runtime release planning."""

import tempfile
import unittest
from pathlib import Path

from test_brave_release_qualification import ARCHIVE_SHA, BUILD, TAG, responses
from test_quality_evidence import load

planner = load("plan-brave-runtime-release")


class RuntimeReleasePlanTests(unittest.TestCase):
    def test_plans_revision_1_when_no_runtime_exists_for_build(self):
        existing = [
            {"tag_name": "runtime-v1-brave-158.1.100.59-r2", "draft": False, "prerelease": True},
            {"tag_name": f"runtime-v1-brave-{BUILD}-r1", "draft": True, "prerelease": True},
            {"tag_name": f"runtime-v1-brave-{BUILD}-r0", "draft": False, "prerelease": True},
            {"tag_name": f"runtime-v1-brave-{BUILD}-r01", "draft": False, "prerelease": True},
            {"tag_name": f"runtime-v1-brave-{BUILD}-r3", "draft": False, "prerelease": False},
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

    def test_skips_when_runtime_already_published_unless_forced(self):
        existing = [
            {"tag_name": f"runtime-v1-brave-{BUILD}-r1", "draft": False, "prerelease": True},
            {"tag_name": f"runtime-v1-brave-{BUILD}-r2", "draft": False, "prerelease": True},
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
