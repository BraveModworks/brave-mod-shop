"""Wire-policy tests everywhere, real OCI worker qualification in Linux CI."""
import io
import os
import random
import struct
import subprocess
import sys
import unittest
import zlib
from unittest.mock import patch

from raster_contract import (
    MAX_MEDIA_BYTES, MAX_REPLY, RasterRefusal, encode_request, encode_reply,
    raster_from_reply, read_request, verify_generated_png, _chunk,
)
from isolated_decoder import IsolatedDecoder, OWNER_LABEL, _command, _exchange
from test_presentation import image_bytes, png_chunks


class WireTests(unittest.TestCase):
    def test_request_roundtrip_and_strict_length(self):
        req = encode_request(b"sample", "png", "icon")
        self.assertEqual(read_request(io.BytesIO(req)), (b"sample", "png", "icon"))
        for raw in (req[:-1], req + b"x", b"junk", b"BMR1\xff\x00\x00\x00\x00\x01x"):
            with self.assertRaises(RasterRefusal):
                read_request(io.BytesIO(raw))

    def test_output_is_constructed_from_pixels_not_decoder_png(self):
        reply = encode_reply(2, 1, bytes(range(8)), "icon")
        raster = raster_from_reply(reply, "icon")
        self.assertEqual((raster.width, raster.height), (2, 1))
        self.assertEqual(png_chunks(raster.data), [b"IHDR", b"IDAT", b"IEND"])
        for raw in (reply + b"x", reply[:-1], b"\x89PNG" + reply[4:],
                    struct.pack(">4sII", b"BMP1", 257, 1) + b"\0" * 1028,
                    struct.pack(">4sII", b"BMP1", 0, 1) + b"x",
                    b"x" * (MAX_REPLY + 1)):
            with self.assertRaises(RasterRefusal):
                raster_from_reply(raw, "icon")

    def test_worst_case_pixel_length_and_byte_limit(self):
        pixels = random.Random(0).randbytes(1280 * 720 * 4)
        result = raster_from_reply(encode_reply(1280, 720, pixels, "screenshot"), "screenshot")
        self.assertLessEqual(len(result.data), MAX_MEDIA_BYTES)
        verify_generated_png(result.data, 1280, 720, "screenshot")

    def test_png_verifier_rejects_extra_chunks_and_unbounded_pixel_stream(self):
        png = raster_from_reply(encode_reply(1, 1, b"\0" * 4, "icon"), "icon").data
        verify_generated_png(png, 1, 1, "icon")
        start = png[:33]  # signature and IHDR only
        end = _chunk(b"IEND", b"")
        for raw in (
            png + b"x",
            png[:-1],
            start + _chunk(b"tEXt", b"Author\0example") + png[33:],
            start + _chunk(b"IDAT", zlib.compress(b"\0" * 100000)) + end,
            start + _chunk(b"IDAT", zlib.compress(b"\x01" + b"\0" * 4)) + end,
            start + _chunk(b"IDAT", zlib.compress(b"\0" * 5) + b"x") + end,
        ):
            with self.assertRaises(RasterRefusal):
                verify_generated_png(raw, 1, 1, "icon")

    def test_refuse_mutable_image_ref(self):
        for value in ("latest", "python:3.11", "sha256:123", None):
            with self.assertRaises(RasterRefusal):
                IsolatedDecoder(value)

    def test_worker_process_protocol(self):
        from pathlib import Path
        script = Path(__file__).with_name("decoder_worker.py")
        command = [sys.executable, "-B", "-S", str(script)]
        raw = image_bytes("PNG")
        result = subprocess.run(command, input=encode_request(raw, "png", "icon"),
                                capture_output=True, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stderr, b"")
        self.assertEqual(raster_from_reply(result.stdout, "icon").width, 120)
        bad = subprocess.run(command, input=b"malformed", capture_output=True, timeout=10)
        self.assertNotEqual(bad.returncode, 0)
        self.assertEqual(bad.stdout, b"")


@unittest.skipUnless(os.environ.get("BMS_DECODER_IMAGE") and os.environ.get("BMS_PROBE_IMAGE"),
                     "Linux CI qualifies pinned local worker and probe images")
class ContainerTests(unittest.TestCase):
    def setUp(self):
        self.image = os.environ["BMS_DECODER_IMAGE"]
        self.probe = os.environ["BMS_PROBE_IMAGE"]

    def test_isolation_probe(self):
        with patch.dict(os.environ, {"BMS_HOST_ONLY_CANARY": "synthetic"}):
            self.assertEqual(_exchange(self.probe, b"probe"), b"isolated")

    def test_no_network_worker_real_formats_and_invalid_input(self):
        decoder = IsolatedDecoder(self.image)
        for fmt, ext in (("PNG", "png"), ("JPEG", "jpg"), ("WEBP", "webp")):
            with self.subTest(format=fmt):
                result = decoder(image_bytes(fmt, size=(320, 180)), ext, "icon")
                self.assertEqual((result.width, result.height), (256, 144))
                self.assertEqual(png_chunks(result.data), [b"IHDR", b"IDAT", b"IEND"])
        with self.assertRaises(RasterRefusal):
            decoder(b"not an image", "png", "icon")

    def test_bounded_output_timeout_cpu_and_memory_limit(self):
        before = _command("ps", "-aq", "--filter", f"label={OWNER_LABEL}").stdout
        with self.assertRaisesRegex(RasterRefusal, "response exceeds"):
            _exchange(self.probe, b"overflow")
        with patch("isolated_decoder.WALL_SECONDS", 1):
            with self.assertRaisesRegex(RasterRefusal, "wall timeout"):
                _exchange(self.probe, b"hang")
        with self.assertRaises(RasterRefusal):
            _exchange(self.probe, b"cpu")
        with self.assertRaises(RasterRefusal):
            _exchange(self.probe, b"memory")
        after = _command("ps", "-aq", "--filter", f"label={OWNER_LABEL}").stdout
        self.assertEqual(before, after)
