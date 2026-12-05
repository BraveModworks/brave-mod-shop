"""Use synthetic provider and Windows records to exercise qualification intake."""

import json
import tempfile
import unittest
from pathlib import Path

from test_quality_evidence import load, record

intake = load("check-brave-release-qualification")

TAG_SHA = "1" * 40
COMMIT = "2" * 40
TAG = "v1.100.62"
BUILD = "158.1.100.62"
ARCHIVE_SHA = "4" * 64
ARCHIVE_NAME = f"brave-{TAG}-win32-x64.zip"


def responses():
    return {
        "releases/latest": {
            "id": 29, "tag_name": TAG, "draft": False, "prerelease": False,
            "html_url": intake.RELEASE_URL + TAG, "published_at": "2026-01-02T03:04:05Z",
            "name": f"Release {TAG} (Chromium 158.0.8127.108) ",
            "assets": [{
                "name": ARCHIVE_NAME, "id": 13, "size": 42, "state": "uploaded",
                "browser_download_url": f"https://github.com/{intake.REPOSITORY}/releases/download/{TAG}/{ARCHIVE_NAME}",
                "digest": "sha256:" + ARCHIVE_SHA,
            }],
        },
        f"git/ref/tags/{TAG}": {
            "ref": f"refs/tags/{TAG}", "object": {"type": "tag", "sha": TAG_SHA},
        },
        f"git/tags/{TAG_SHA}": {
            "sha": TAG_SHA, "tag": TAG, "object": {"type": "commit", "sha": COMMIT},
            "verification": {"verified": True, "reason": "valid"},
        },
    }


class ReleaseIntakeTests(unittest.TestCase):
    def test_pins_stable_release_and_annotated_tag(self):
        release = intake.official_release(responses().__getitem__)
        self.assertEqual(release["windows_x64_build"], BUILD)
        self.assertEqual(release["brave_source_revision"], COMMIT)
        self.assertEqual(release["windows_x64_archive"]["sha256"], ARCHIVE_SHA)

    def test_prereleases_redirects_and_unverified_tags_are_refused(self):
        cases = (
            ("releases/latest", "prerelease", True),
            ("releases/latest", "tag_name", "../untrusted"),
            ("releases/latest", "html_url", "https://example.invalid/release"),
            ("releases/latest", "name", "Unrecognized name"),
            ("releases/latest", "assets", []),
            (f"git/ref/tags/{TAG}", "object", {"type": "commit", "sha": COMMIT}),
            (f"git/tags/{TAG_SHA}", "verification", {"verified": False, "reason": "unsigned"}),
            (f"git/tags/{TAG_SHA}", "tag", "v1.100.59"),
        )
        for endpoint, field, value in cases:
            with self.subTest(field=field):
                mock = responses()
                mock[endpoint][field] = value
                with self.assertRaises(ValueError):
                    intake.official_release(mock.__getitem__)

    def test_archive_must_have_a_digest_and_a_canonical_url(self):
        for field, value in (("digest", None), ("browser_download_url", "https://example.invalid/archive.zip")):
            with self.subTest(field=field):
                mock = responses()
                mock["releases/latest"]["assets"][0][field] = value
                with self.assertRaises(ValueError):
                    intake.official_release(mock.__getitem__)


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.directory = Path(scratch.name)
        self.evidence = self.directory / f"{BUILD}.json"
        self.release = intake.official_release(responses().__getitem__)

    def write_record(self, **browser_fields):
        payload = record()
        payload["evidence_kind"] = "live"  # Exercise the accepted input shape only.
        payload["browser"].update(
            version=BUILD, upstream_release_id=self.release["release_id"],
            upstream_source_revision=COMMIT, upstream_archive_sha256=ARCHIVE_SHA,
        )
        payload["browser"].update(browser_fields)
        self.evidence.write_text(json.dumps(payload), encoding="utf-8")
        return payload

    def test_missing_evidence_requires_qualification(self):
        report = intake.qualification(self.release, self.directory)
        self.assertEqual(report["status"], "qualification-required")
        self.assertFalse(report["activation_authorized"])

    def test_other_image_release_or_tag_is_refused(self):
        for browser_fields in ({"version": "158.1.100.59"}, {"upstream_release_id": 7},
                               {"upstream_source_revision": "3" * 40}, {"upstream_archive_sha256": "5" * 64}):
            with self.subTest(fields=browser_fields):
                self.write_record(**browser_fields)
                with self.assertRaises(ValueError):
                    intake.qualification(self.release, self.directory)

    def test_stock_restoration_must_pass(self):
        payload = self.write_record()
        payload["regressions"]["clean_stop_restore"][1] = "not-run"
        self.evidence.write_text(json.dumps(payload), encoding="utf-8")
        report = intake.qualification(self.release, self.directory)
        self.assertEqual(report["status"], "checks-failed")
        self.assertIn("regression:clean_stop_restore", report["failed_checks"])

    def test_passed_checks_do_not_grant_activation(self):
        self.write_record()
        report = intake.qualification(self.release, self.directory)
        self.assertEqual(report["status"], "evidence-checks-passed")
        self.assertFalse(report["activation_authorized"])


if __name__ == "__main__":
    unittest.main()
