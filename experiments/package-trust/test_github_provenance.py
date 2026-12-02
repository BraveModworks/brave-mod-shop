"""Offline provider verification tests; no GitHub credentials or real submissions."""
from copy import deepcopy
from dataclasses import replace
import http.client
import json
import unittest
from unittest.mock import patch, Mock

from github_provenance import (
    API_HOST, API_VERSION, MAX_RESPONSE, ReviewPin, ProvenanceRefusal,
    get_public_json, verify_reviewed_release,
)

COMMIT = "a" * 40
TAG_SHA = "b" * 40
PIN = ReviewPin("sample-owner/compact-tabs", 100, 200, COMMIT, "1.2.3",
                "v1.2.3", 300, 400, "compact.bmsdev", 128, "c" * 64)
BASE = "/repos/" + PIN.repository
REF = BASE + "/git/ref/tags/" + PIN.tag
RELEASE = BASE + "/releases/300"
ASSET = BASE + "/releases/assets/400"
COMMIT_PATH = BASE + "/git/commits/" + COMMIT


def fixture():
    asset = {"id": 400, "name": PIN.asset_name, "size": PIN.package_bytes,
             "digest": "sha256:" + PIN.package_sha256, "state": "uploaded",
             "browser_download_url": "https://untrusted.invalid/ignored"}
    return {
        BASE: {"id": 100, "full_name": PIN.repository, "private": False,
               "visibility": "public", "disabled": False, "archived": False,
               "owner": {"id": 200, "login": "sample-owner"}},
        RELEASE: {"id": 300, "tag_name": PIN.tag, "draft": False,
                  "prerelease": False, "immutable": True, "published_at": "2026-01-01T00:00:00Z",
                  "assets": [deepcopy(asset)], "target_commitish": "untrusted-branch"},
        REF: {"ref": "refs/tags/" + PIN.tag, "object": {"type": "commit", "sha": COMMIT}},
        COMMIT_PATH: {"sha": COMMIT},
        ASSET: asset,
    }


class ProviderTests(unittest.TestCase):
    def setUp(self):
        self.data = fixture()
        self.paths = []

    def get(self, path):
        self.paths.append(path)
        return deepcopy(self.data[path])

    def verify(self, pin=PIN):
        return verify_reviewed_release(pin, _get=self.get)

    def test_lightweight_tag_and_no_trust_escalation(self):
        evidence = self.verify()
        self.assertEqual(evidence["repositoryId"], 100)
        self.assertEqual(evidence["publisherId"], 200)
        self.assertEqual(evidence["commit"], COMMIT)
        self.assertEqual(evidence["packageSha256"], PIN.package_sha256)
        self.assertTrue(evidence["providerMetadataMatched"])
        for key in ("artifactBytesVerified", "sourceReviewed", "signatureVerified", "activationAuthorized"):
            self.assertIs(evidence[key], False)
        self.assertEqual(evidence["sourceUrl"], "https://github.com/" + PIN.repository + "/tree/" + COMMIT)
        self.assertEqual(set(self.paths), set(self.data))
        self.assertEqual(self.paths.count(BASE), 2)
        self.assertEqual(self.paths.count(RELEASE), 2)
        self.assertEqual(self.paths.count(REF), 2)
        self.assertNotIn("untrusted.invalid", json.dumps(evidence))

    def test_annotated_tag(self):
        self.data[REF]["object"] = {"type": "tag", "sha": TAG_SHA}
        self.data[BASE + "/git/tags/" + TAG_SHA] = {
            "sha": TAG_SHA, "object": {"type": "commit", "sha": COMMIT}}
        self.assertTrue(self.verify()["providerMetadataMatched"])

    def test_cyclic_annotated_tag(self):
        self.data[REF]["object"] = {"type": "tag", "sha": TAG_SHA}
        self.data[BASE + "/git/tags/" + TAG_SHA] = {
            "sha": TAG_SHA, "object": {"type": "tag", "sha": TAG_SHA}}
        with self.assertRaises(ProvenanceRefusal):
            self.verify()

    def test_annotated_tag_depth_is_bounded(self):
        shas = [str(n) * 40 for n in range(1, 6)]
        self.data[REF]["object"] = {"type": "tag", "sha": shas[0]}
        for start, end in zip(shas, shas[1:]):
            self.data[BASE + "/git/tags/" + start] = {
                "sha": start, "object": {"type": "tag", "sha": end}}
        with self.assertRaises(ProvenanceRefusal):
            self.verify()

    def test_invalid_pin_never_requests(self):
        for change in ({"repository": "sample-owner/../other"}, {"repository": "owner/repo.git"},
                       {"repository": "https://example.invalid/owner/repo"}, {"repository_id": True},
                       {"publisher_id": 0}, {"commit": "main"}, {"commit": "0" * 40},
                       {"version": "01.2.3"}, {"tag": "v1.2.4"}, {"asset_name": "../x.bmsdev"},
                       {"asset_name": "x.zip"}, {"package_bytes": 327741},
                       {"package_sha256": "bad"}):
            with self.subTest(change=change), self.assertRaises(ProvenanceRefusal):
                self.verify(replace(PIN, **change))
        self.assertEqual(self.paths, [])

    def test_repository_rename_transfer_recreation_private_or_disabled(self):
        for change in ({"full_name": "different-owner/compact-tabs"}, {"id": 101},
                       {"owner": {"id": 201, "login": "sample-owner"}},
                       {"owner": {"id": 200, "login": "different-owner"}},
                       {"private": True}, {"visibility": "internal"}, {"disabled": True},
                       {"archived": True}, {"id": True}):
            with self.subTest(change=change):
                self.data = fixture()
                self.data[BASE].update(change)
                with self.assertRaises(ProvenanceRefusal):
                    self.verify()

    def test_mutable_missing_immutable_draft_prerelease_or_wrong_id(self):
        for change in ({"immutable": False}, {"immutable": 1}, {"draft": True},
                       {"prerelease": True}, {"published_at": None}, {"tag_name": "v9.0.0"},
                       {"id": 301}):
            with self.subTest(change=change):
                self.data = fixture()
                self.data[RELEASE].update(change)
                with self.assertRaises(ProvenanceRefusal):
                    self.verify()
        self.data = fixture()
        del self.data[RELEASE]["immutable"]
        with self.assertRaises(ProvenanceRefusal):
            self.verify()

    def test_release_membership_not_just_repo_asset(self):
        self.data[RELEASE]["assets"] = [{"id": 401, "name": "another.bmsdev"}]
        with self.assertRaises(ProvenanceRefusal):
            self.verify()

    def test_duplicate_asset_name_or_id_refused(self):
        for change in ({"id": 401}, {"name": "other.bmsdev"}):
            self.data = fixture()
            duplicate = deepcopy(self.data[ASSET])
            duplicate.update(change)
            self.data[RELEASE]["assets"].append(duplicate)
            with self.subTest(change=change), self.assertRaises(ProvenanceRefusal):
                self.verify()

    def test_asset_digest_name_length_state_and_id(self):
        for change in ({"digest": None}, {"digest": "sha256:" + "d" * 64},
                       {"size": 129}, {"size": True}, {"state": "starter"},
                       {"id": 401}, {"name": "other.bmsdev"}):
            with self.subTest(change=change):
                self.data = fixture()
                self.data[ASSET].update(change)
                with self.assertRaises(ProvenanceRefusal):
                    self.verify()

    def test_ref_mismatch_wrong_commit_noncommit_and_missing_commit(self):
        for change in ({"ref": "refs/heads/main"},
                       {"object": {"type": "commit", "sha": "d" * 40}},
                       {"object": {"type": "tree", "sha": COMMIT}}):
            with self.subTest(change=change):
                self.data = fixture()
                self.data[REF].update(change)
                with self.assertRaises(ProvenanceRefusal):
                    self.verify()
        self.data = fixture()
        self.data[COMMIT_PATH]["sha"] = "d" * 40
        with self.assertRaises(ProvenanceRefusal):
            self.verify()

    def test_transfer_mid_check(self):
        def get(path):
            data = self.get(path)
            if path == BASE and self.paths.count(BASE) == 2:
                data["owner"]["id"] = 999
            return data
        with self.assertRaises(ProvenanceRefusal):
            verify_reviewed_release(PIN, _get=get)

    def test_release_withdrawal_mid_check(self):
        def get(path):
            data = self.get(path)
            if path == RELEASE and self.paths.count(RELEASE) == 2:
                data["immutable"] = False
            return data
        with self.assertRaises(ProvenanceRefusal):
            verify_reviewed_release(PIN, _get=get)

    def test_ref_change_mid_check(self):
        def get(path):
            data = self.get(path)
            if path == REF and self.paths.count(REF) == 2:
                data["object"]["sha"] = "d" * 40
            return data
        with self.assertRaises(ProvenanceRefusal):
            verify_reviewed_release(PIN, _get=get)

    def test_transport_error_refuses(self):
        for exc in (TimeoutError(), http.client.HTTPException()):
            with self.assertRaises(ProvenanceRefusal):
                verify_reviewed_release(PIN, _get=Mock(side_effect=exc))

    def test_malformed_provider_response(self):
        self.data[BASE] = []
        with self.assertRaises(ProvenanceRefusal):
            self.verify()


class TransportTests(unittest.TestCase):
    def response(self, *, status=200, body=b'{"id":123}', headers=None):
        response = Mock()
        response.status = status
        values = {"Content-Type": "application/json; charset=utf-8"}
        values.update(headers or {})
        response.getheader.side_effect = lambda name, default=None: values.get(name, default)
        response.read.return_value = body
        return response

    @patch("github_provenance.http.client.HTTPSConnection")
    def test_fixed_host_tls_and_no_credentials(self, factory):
        connection = factory.return_value
        connection.getresponse.return_value = self.response()
        self.assertEqual(get_public_json(BASE), {"id": 123})
        args, kwargs = factory.call_args
        self.assertEqual(args, (API_HOST, 443))
        self.assertTrue(kwargs["context"].check_hostname)
        self.assertNotEqual(kwargs["context"].verify_mode, 0)
        request = connection.request.call_args
        self.assertEqual(request.args, ("GET", BASE))
        self.assertEqual(request.kwargs["headers"]["X-GitHub-Api-Version"], API_VERSION)
        self.assertNotIn("Authorization", request.kwargs["headers"])
        connection.close.assert_called_once()

    @patch("github_provenance.http.client.HTTPSConnection")
    def test_redirect_rate_limit_auth_errors_and_non_json(self, factory):
        connection = factory.return_value
        for response in (self.response(status=301, headers={"Location": "https://evil.invalid"}),
                         self.response(status=302), self.response(status=403),
                         self.response(status=404), self.response(status=429),
                         self.response(status=500), self.response(headers={"Content-Type": "text/html"}),
                         self.response(headers={"Content-Encoding": "gzip"})):
            with self.subTest(status=response.status):
                connection.getresponse.return_value = response
                with self.assertRaises(ProvenanceRefusal):
                    get_public_json(BASE)
                response.read.assert_not_called()

    @patch("github_provenance.http.client.HTTPSConnection")
    def test_bounded_and_strict_json(self, factory):
        connection = factory.return_value
        for response in (self.response(headers={"Content-Length": str(MAX_RESPONSE + 1)}),
                         self.response(body=b"x" * (MAX_RESPONSE + 1)),
                         self.response(body=b'{"id":1,"id":2}'),
                         self.response(body=b'{"id":NaN}'),
                         self.response(body=b"\xff"),
                         self.response(body=b"{}", headers={"Content-Length": "100"})):
            with self.assertRaises(ProvenanceRefusal):
                connection.getresponse.return_value = response
                get_public_json(BASE)

    @patch("github_provenance.http.client.HTTPSConnection")
    def test_endpoint_injection_refused_before_network(self, factory):
        for path in ("https://evil.invalid", "//evil.invalid", "/repos/a/b/../c",
                     "/repos/a/b?next=https://evil.invalid", "/repos/a/b%2fetc", "/repos/a/b\r\n"):
            with self.subTest(path=path), self.assertRaises(ProvenanceRefusal):
                get_public_json(path)
        factory.assert_not_called()


if __name__ == "__main__":
    unittest.main()
