"""Exercise the Linux release download with synthetic releases and archives."""

import hashlib
import io
import tempfile
import unittest
import zipfile
from pathlib import Path

from test_brave_release_qualification import BUILD, TAG, intake, responses
from test_quality_evidence import load

linux = load("download-brave-linux")

PROGRAM = f"brave-browser-{TAG[1:]}-linux-amd64.zip"
SYMBOLS = f"brave-{TAG}-linux-x64-symbols.zip"
MEMBER = f"brave.breakpad.syms/brave/{'0A' * 16}0/brave.sym"


def asset(name, data):
    return {
        "name": name, "id": 14, "size": len(data), "state": "uploaded",
        "browser_download_url": f"https://github.com/{intake.REPOSITORY}/releases/download/{TAG}/{name}",
        "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
    }


def release(*assets):
    mock = responses()
    latest = mock["releases/latest"]
    latest["assets"].extend(assets)
    mock[f"releases/tags/{TAG}"] = latest
    return mock


def archive(path, *members):
    with zipfile.ZipFile(path, "w") as files:
        for name, data in members:
            files.writestr(name, data)


class LinuxDownloadTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def test_finds_the_program_and_symbols_of_a_verified_release(self):
        mock = release(asset(PROGRAM, b"program"), asset(SYMBOLS, b"symbols"))
        for tag in (None, TAG):
            found = linux.linux_release(tag, mock.__getitem__)
            self.assertEqual((found["tag"], found["build"]), (TAG, BUILD))
            self.assertEqual(found["program"]["name"], PROGRAM)
            self.assertEqual(found["symbols"]["sha256"], hashlib.sha256(b"symbols").hexdigest())

    def test_a_release_without_symbols_is_refused(self):
        with self.assertRaisesRegex(ValueError, "symbols"):
            linux.linux_release(None, release(asset(PROGRAM, b"program")).__getitem__)

    def test_a_download_must_match_its_published_size_and_digest(self):
        good = {"name": PROGRAM, "bytes": 4, "sha256": hashlib.sha256(b"data").hexdigest(),
                "download_url": "https://example.invalid/"}
        get = lambda data: lambda url, timeout: io.BytesIO(data)
        linux.download(good, self.folder / "good", get(b"data"))
        self.assertEqual((self.folder / "good").read_bytes(), b"data")
        for name, data in (("short", b"dat"), ("long", b"data!"), ("changed", b"atad")):
            with self.subTest(name), self.assertRaisesRegex(ValueError, "SHA-256"):
                linux.download(good, self.folder / name, get(data))
        with self.assertRaisesRegex(ValueError, "larger"):
            linux.download({**good, "bytes": linux.MAX_ARCHIVE + 1}, self.folder / "big", get(b"data"))

    def test_only_the_expected_file_leaves_the_archive(self):
        path = self.folder / "symbols.zip"
        archive(path, (MEMBER, b"MODULE"), ("brave.breakpad.syms/libX11.so.6/0/libX11.so.6.sym", b"other"),
                ("../brave.sym", b"outside"))
        linux.extract(path, linux.SYMBOLS, self.folder / "brave.sym")
        self.assertEqual((self.folder / "brave.sym").read_bytes(), b"MODULE")
        with self.assertRaisesRegex(ValueError, "Expected one brave "):
            linux.extract(path, linux.PROGRAM, self.folder / "brave")


if __name__ == "__main__":
    unittest.main()
