"""Synthetic fixtures only; no live browser, repository fetch or image display."""
import copy
import io
import json
import struct
import unittest
from unittest.mock import patch
import zlib

from PIL import Image, PngImagePlugin

from catalog_reference import CatalogRefusal, canonical, sha
from presentation import literal_document, prepare_presentation
from raster import sanitize_raster
from raster_contract import MAX_MEDIA_BYTES, Raster, RasterRefusal


def image_bytes(fmt, size=(120, 80), **options):
    output = io.BytesIO()
    with Image.new("RGB", size, (22, 49, 100)) as image:
        image.save(output, format=fmt, **options)
    return output.getvalue()


def png_chunks(raw):
    # Inspect the generated file, independently of Pillow's metadata API.
    if not raw.startswith(b"\x89PNG\r\n\x1a\n"):
        raise AssertionError("PNG signature missing")
    offset, types = 8, []
    while offset < len(raw):
        length, kind = struct.unpack_from(">I4s", raw, offset)
        end = offset + length + 12
        if end > len(raw):
            raise AssertionError("Malformed PNG output")
        crc = struct.unpack_from(">I", raw, end - 4)[0]
        if crc != zlib.crc32(raw[offset + 4:end - 4]):
            raise AssertionError("Invalid PNG output CRC")
        types.append(kind)
        offset = end
    if not types or types[-1] != b"IEND":
        raise AssertionError("Incomplete PNG output")
    return types


def fixture():
    source = {
        "README.md": b"# Example\r\n<script>alert(1)</script>\r\n![remote](https://example.invalid/a.png)\r\n",
        "CHANGELOG.md": b"# Changes\n- Compact tabs\n",
        "media/icon.png": image_bytes("PNG", size=(360, 360)),
        "media/screenshot.jpg": image_bytes("JPEG", size=(1600, 900)),
        "media/portrait.webp": image_bytes("WEBP", size=(900, 1600)),
    }
    listing = {
        "schemaVersion": 1,
        "authors": [{"name": "Example Author", "role": "author"}],
        "summary": "A synthetic mod",
        "description": "Fixture",
        "category": "tabs",
        "tags": ["tabs"],
        "repository": "example/mod",
        "documentationPath": "README.md",
        "changelogPath": "CHANGELOG.md",
        "compatibility": {"platforms": ["windows-x64"], "testedBraveBuilds": []},
        "dataUse": "No data",
        "icon": {"path": "media/icon.png", "alt": "Example icon"},
        "screenshots": [
            {"path": "media/screenshot.jpg", "alt": "Landscape"},
            {"path": "media/portrait.webp", "alt": "Portrait"},
        ],
    }
    manifest = {
        "schemaVersion": 1, "id": "org.example.layout", "name": "Example layout",
        "version": "1.0.0", "sdk": ">=0.1.0 <0.2.0",
        "entry": {"kind": "declarative", "path": "layout.json"},
        "capabilities": ["ui.layout.tabs"],
        "slots": [{"id": "tab-strip", "mode": "exclusive"}],
        "license": "MIT",
    }
    preview = {
        "schemaVersion": 1, "kind": "unsigned-developer-preview",
        "manifest": manifest, "listing": listing,
        "artifact": {"name": "example.bmsdev", "format": "BMSDEV01", "bytes": 100, "sha256": "a" * 64},
        "files": [{"path": path, "bytes": len(raw), "sha256": sha(raw)}
                  for path, raw in source.items()],
    }
    review = {
        "schemaVersion": 1, "kind": "synthetic-catalog-review",
        "repository": listing["repository"], "repositoryId": 1, "publisherId": 2,
        "commit": "b" * 40, "releaseId": 3, "assetId": 4,
        "packageSha256": "a" * 64, "listingSha256": sha(canonical(listing)),
        "previewSha256": sha(canonical(preview)), "approvedCapabilities": ["ui.layout.tabs"],
        "licenseReviewed": True, "sourceReviewed": True, "decision": "accept-test-only",
    }
    return listing, preview, review, source


def prepare(listing, preview, review, source, decoder=sanitize_raster):
    return prepare_presentation(listing_bytes=canonical(listing), preview_bytes=canonical(preview),
                                review_bytes=canonical(review), source_files=source, decoder=decoder)


def repin(listing, preview, review):
    preview["listing"] = listing
    review["listingSha256"] = sha(canonical(listing))
    review["previewSha256"] = sha(canonical(preview))


class RasterTests(unittest.TestCase):
    def test_formats_and_output_bounds(self):
        for fmt, ext in (("PNG", "png"), ("JPEG", "jpg"), ("WEBP", "webp")):
            with self.subTest(fmt=fmt):
                raw = image_bytes(fmt, size=(1600, 900))
                result = sanitize_raster(raw, ext, "screenshot")
                self.assertEqual((result.width, result.height), (1280, 720))
                self.assertLessEqual(len(result.data), MAX_MEDIA_BYTES)
                self.assertEqual(set(png_chunks(result.data)), {b"IHDR", b"IDAT", b"IEND"})
                self.assertEqual(sanitize_raster(raw, ext, "screenshot"), result)

    def test_strip_metadata_and_apply_exif_orientation(self):
        info = PngImagePlugin.PngInfo()
        info.add_text("Author", "Synthetic private metadata")
        png = image_bytes("PNG", pnginfo=info, dpi=(123, 123))
        result = sanitize_raster(png, "png", "icon")
        self.assertEqual(set(png_chunks(result.data)), {b"IHDR", b"IDAT", b"IEND"})
        self.assertNotIn(b"Synthetic private metadata", result.data)
        exif = Image.Exif()
        exif[274] = 6
        exif[315] = "Synthetic author"
        jpeg = image_bytes("JPEG", size=(120, 80), exif=exif)
        result = sanitize_raster(jpeg, "jpeg", "screenshot")
        self.assertEqual((result.width, result.height), (80, 120))
        with Image.open(io.BytesIO(result.data)) as decoded:
            self.assertEqual(decoded.getexif(), {})
            self.assertEqual(decoded.info, {})

    def test_disallow_misidentified_and_unsupported_formats(self):
        for raw, ext in ((image_bytes("JPEG"), "png"), (image_bytes("PNG"), "webp"),
                         (b"<svg><script/></svg>", "png"), (image_bytes("GIF"), "png"),
                         (image_bytes("PNG"), "svg"), (b"not an image", "jpg")):
            with self.subTest(ext=ext, raw=raw[:12]):
                with self.assertRaises(RasterRefusal):
                    sanitize_raster(raw, ext, "screenshot")

    def test_truncated_images(self):
        for fmt, ext in (("PNG", "png"), ("JPEG", "jpeg"), ("WEBP", "webp")):
            with self.subTest(fmt=fmt):
                raw = image_bytes(fmt)
                with self.assertRaises(RasterRefusal):
                    sanitize_raster(raw[:len(raw) // 2], ext, "screenshot")

    def test_header_bounds_and_input_byte_budget(self):
        with self.assertRaises(RasterRefusal):
            sanitize_raster(image_bytes("PNG", size=(1025, 1)), "png", "icon")
        with self.assertRaises(RasterRefusal):
            sanitize_raster(image_bytes("PNG", size=(2561, 1)), "png", "screenshot")
        with self.assertRaises(RasterRefusal):
            sanitize_raster(image_bytes("PNG", size=(2000, 2000)), "png", "screenshot")
        with self.assertRaises(RasterRefusal):
            sanitize_raster(b"x" * (MAX_MEDIA_BYTES + 1), "png", "icon")

    def test_refuse_animations(self):
        for fmt, ext in (("PNG", "png"), ("WEBP", "webp")):
            with self.subTest(fmt=fmt), Image.new("RGB", (32, 32), "red") as frame1, \
                    Image.new("RGB", (32, 32), "blue") as frame2:
                stream = io.BytesIO()
                frame1.save(stream, format=fmt, save_all=True, append_images=[frame2],
                            duration=100, loop=0)
                with self.assertRaises(RasterRefusal):
                    sanitize_raster(stream.getvalue(), ext, "screenshot")

    def test_never_upscale(self):
        result = sanitize_raster(image_bytes("PNG", size=(17, 21)), "png", "icon")
        self.assertEqual((result.width, result.height), (17, 21))

    def test_webp_metadata_not_carried_to_png(self):
        exif = Image.Exif()
        exif[315] = "Synthetic author"
        raw = image_bytes("WEBP", exif=exif, xmp=b"<xmpmeta>synthetic</xmpmeta>")
        with Image.open(io.BytesIO(raw)) as image:
            self.assertIn("exif", image.info)
            self.assertIn("xmp", image.info)
        result = sanitize_raster(raw, "webp", "screenshot")
        self.assertEqual(set(png_chunks(result.data)), {b"IHDR", b"IDAT", b"IEND"})


class PresentationTests(unittest.TestCase):
    def test_bound_derivatives_and_literal_documents(self):
        listing, preview, review, source = fixture()
        result = prepare(listing, preview, review, source)
        self.assertEqual(result, prepare(listing, preview, review, source))
        index, blobs = json.loads(result.index), dict(result.blobs)
        self.assertEqual(index["kind"], "offline-prepared-presentation")
        self.assertFalse(index["activationAuthorized"])
        self.assertFalse(index["signatureVerified"])
        self.assertEqual(index["reviewSha256"], sha(canonical(review)))
        self.assertEqual(len(index["documents"]), 2)
        self.assertEqual(len(index["images"]), 3)
        for item in [*index["documents"], *index["images"]]:
            output = blobs[item["targetPath"]]
            self.assertEqual(item["sourceSha256"], sha(source[item["sourcePath"]]))
            self.assertEqual(item["sourceBytes"], len(source[item["sourcePath"]]))
            self.assertEqual(item["sha256"], sha(output))
            self.assertEqual(item["bytes"], len(output))
            self.assertIn(sha(output), item["targetPath"])
        readme = next(item for item in index["documents"] if item["sourcePath"] == "README.md")
        self.assertEqual(readme["displayMode"], "literal-text")
        self.assertEqual(readme["contentType"], "text/plain; charset=utf-8")
        self.assertEqual(blobs[readme["targetPath"]], source["README.md"].replace(b"\r\n", b"\n"))
        self.assertIn(b"<script>", blobs[readme["targetPath"]])
        self.assertEqual([(x["role"], x["width"], x["height"]) for x in index["images"]],
                         [("icon", 256, 256), ("screenshot", 1280, 720), ("screenshot", 720, 1280)])
        self.assertEqual(index["images"][0]["alt"], listing["icon"]["alt"])

    def test_no_media_and_shared_document(self):
        listing, preview, review, source = fixture()
        listing.pop("icon")
        listing.pop("screenshots")
        listing["changelogPath"] = "README.md"
        source = {"README.md": source["README.md"]}
        preview["files"] = [preview["files"][0]]
        repin(listing, preview, review)
        result = json.loads(prepare(listing, preview, review, source).index)
        self.assertEqual(result["images"], [])
        self.assertEqual(result["documents"][0]["roles"], ["documentation", "changelog"])

    def test_author_cannot_change_reviewed_listing_or_metadata(self):
        for change in ("listing", "preview", "review"):
            with self.subTest(change=change):
                listing, preview, review, source = fixture()
                if change == "listing":
                    listing["icon"]["alt"] = "Unreviewed"
                elif change == "preview":
                    preview["artifact"]["name"] = "different.bmsdev"
                else:
                    review["decision"] = "approve"
                with self.assertRaises(CatalogRefusal):
                    prepare(listing, preview, review, source)

    def test_reject_different_source_bytes_missing_extra_or_duplicates(self):
        for change in ("tamper", "missing", "extra", "duplicate", "wrong-size", "unknown"):
            with self.subTest(change=change):
                listing, preview, review, source = fixture()
                if change == "tamper":
                    raw = source["media/icon.png"]
                    source["media/icon.png"] = raw[:-1] + bytes([raw[-1] ^ 1])
                elif change == "missing":
                    source.pop("media/icon.png")
                elif change == "extra":
                    source["extra.md"] = b"Unexpected"
                elif change == "duplicate":
                    preview["files"][1] = copy.deepcopy(preview["files"][0])
                elif change == "wrong-size":
                    preview["files"][0]["bytes"] += 1
                else:
                    preview["files"][0]["path"] = "unknown.md"
                repin(listing, preview, review)
                with self.assertRaises(CatalogRefusal):
                    prepare(listing, preview, review, source)

    def test_unsafe_paths_alt_and_forged_fields(self):
        for field, value in (
            ("path", "../icon.png"), ("path", "https://example.invalid/icon.png"),
            ("path", "media/CON.png"), ("path", "media/a/b/c/d/e/f/g/h.png"),
            ("path", "media/a%2Ficon.png"), ("path", "media/icon.svg"),
            ("alt", "\u202eExample"), ("alt", ""), ("verified", True),
        ):
            with self.subTest(field=field, value=value):
                listing, preview, review, source = fixture()
                listing["icon"][field] = value
                repin(listing, preview, review)
                with self.assertRaises(CatalogRefusal):
                    prepare(listing, preview, review, source)

    def test_case_collisions_and_media_count(self):
        for change in ("case", "same", "count"):
            with self.subTest(change=change):
                listing, preview, review, source = fixture()
                if change == "case":
                    listing["screenshots"][0]["path"] = "media/Icon.png"
                elif change == "same":
                    listing["screenshots"][0]["path"] = listing["icon"]["path"]
                else:
                    listing["screenshots"] *= 4
                repin(listing, preview, review)
                with self.assertRaises(CatalogRefusal):
                    prepare(listing, preview, review, source)

    def test_source_aggregate_budget_before_decode(self):
        listing, preview, review, source = fixture()
        raw = b"x" * MAX_MEDIA_BYTES
        listing["screenshots"] = [
            {"path": f"media/s{i}.png", "alt": f"Screenshot {i}"} for i in range(4)
        ]
        source = {k: v for k, v in source.items() if not k.startswith("media/")}
        source["media/icon.png"] = raw
        source.update({x["path"]: raw for x in listing["screenshots"]})
        preview["files"] = [{"path": k, "bytes": len(v), "sha256": sha(v)} for k, v in source.items()]
        repin(listing, preview, review)
        with self.assertRaisesRegex(CatalogRefusal, "source byte budget"):
            prepare(listing, preview, review, source)

    def test_all_source_and_review_checks_precede_decoder(self):
        for change in ("late-file", "review"):
            with self.subTest(change=change), patch("test_presentation.sanitize_raster") as decoder:
                listing, preview, review, source = fixture()
                if change == "late-file":
                    source["media/portrait.webp"] += b"x"
                else:
                    review["sourceReviewed"] = False
                with self.assertRaises(CatalogRefusal):
                    prepare(listing, preview, review, source, decoder)
                decoder.assert_not_called()

    def test_output_aggregate_budget(self):
        listing, preview, review, source = fixture()
        budget = sum(map(len, source.values()))
        # Inject a bounded derivative to exercise the aggregate accounting
        # without allocating a many-megabyte fixture or depending on compression.
        with patch("presentation.MAX_TOTAL_BYTES", budget), patch(
            "test_presentation.sanitize_raster", return_value=Raster(b"x" * budget, 1, 1)
        ) as decoder:
            with self.assertRaisesRegex(CatalogRefusal, "derivative byte budget"):
                prepare(listing, preview, review, source, decoder)

    def test_document_bounds_and_control_characters(self):
        self.assertEqual(literal_document(b"# Title\r\n\ttext\n"), b"# Title\n\ttext\n")
        for raw in (b"", b" \n", b"\xff", b"a\0b", b"a\rb", b"a\x1b",
                    "\u202eSpoof".encode(), b"x" * 4097, b"x\n" * 2049, b"x" * 65537):
            with self.subTest(raw=raw[:20]):
                with self.assertRaises(CatalogRefusal):
                    literal_document(raw)

    def test_refuse_homepage_and_new_runtime_capabilities(self):
        for change in ("homepage", "capability"):
            with self.subTest(change=change):
                listing, preview, review, source = fixture()
                if change == "homepage":
                    listing["homepage"] = "https://example.invalid/"
                else:
                    preview["manifest"]["capabilities"].append("ui.layout.rows")
                    review["approvedCapabilities"].append("ui.layout.rows")
                repin(listing, preview, review)
                with self.assertRaises(CatalogRefusal):
                    prepare(listing, preview, review, source)


if __name__ == "__main__":
    unittest.main()
