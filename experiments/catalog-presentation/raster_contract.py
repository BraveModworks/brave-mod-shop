"""Pure-stdlib raster wire contract. No image decoder in the trusted host."""
from dataclasses import dataclass
import struct
import zlib

MAX_MEDIA_BYTES = 4 * 1024 * 1024
MAX_OUTPUT_PIXELS = 1280 * 720
MAX_REPLY = 12 + 4 * MAX_OUTPUT_PIXELS
FORMATS = {"png": "PNG", "jpg": "JPEG", "jpeg": "JPEG", "webp": "WEBP"}
EXTENSIONS = tuple(FORMATS)
ROLES = ("icon", "screenshot")
REQUEST = struct.Struct(">4sBBI")
REPLY = struct.Struct(">4sII")


class RasterRefusal(ValueError):
    pass


def require(ok, message):
    if not ok:
        raise RasterRefusal(message)


@dataclass(frozen=True)
class Raster:
    data: bytes
    width: int
    height: int


def check_source(raw, extension, role):
    require(type(raw) is bytes and 0 < len(raw) <= MAX_MEDIA_BYTES,
            "Raster source exceeds byte limit")
    require(extension in EXTENSIONS and role in ROLES, "Unsupported raster format or role")


def check_dimensions(width, height, role):
    require(role in ROLES and type(width) is int and type(height) is int
            and width > 0 and height > 0, "Invalid output dimensions")
    box = (256, 256) if role == "icon" else (
        (1280, 720) if width >= height else (720, 1280)
    )
    require(width <= box[0] and height <= box[1], "Output dimensions exceed policy")


def encode_request(raw, extension, role):
    check_source(raw, extension, role)
    return REQUEST.pack(b"BMR1", EXTENSIONS.index(extension), ROLES.index(role), len(raw)) + raw


def read_request(stream):
    header = stream.read(REQUEST.size)
    require(len(header) == REQUEST.size, "Incomplete raster request")
    magic, extension, role, size = REQUEST.unpack(header)
    require(magic == b"BMR1" and extension < len(EXTENSIONS) and role < len(ROLES)
            and 0 < size <= MAX_MEDIA_BYTES, "Invalid raster request")
    raw = stream.read(size + 1)
    require(len(raw) == size, "Invalid raster request length")
    return raw, EXTENSIONS[extension], ROLES[role]


def encode_reply(width, height, pixels, role):
    check_dimensions(width, height, role)
    require(type(pixels) is bytes and len(pixels) == width * height * 4,
            "Invalid RGBA pixel length")
    return REPLY.pack(b"BMP1", width, height) + pixels


def _chunk(kind, payload):
    return (struct.pack(">I", len(payload)) + kind + payload
            + struct.pack(">I", zlib.crc32(kind + payload)))


def raster_from_reply(reply, role):
    """Only fixed-length RGBA crosses the worker boundary; construct our PNG."""
    require(type(reply) is bytes and REPLY.size < len(reply) <= MAX_REPLY,
            "Invalid raster response size")
    magic, width, height = REPLY.unpack_from(reply)
    require(magic == b"BMP1", "Invalid raster response header")
    check_dimensions(width, height, role)
    pixels = reply[REPLY.size:]
    require(len(pixels) == width * height * 4, "Invalid raster response length")
    stride = width * 4
    scanlines = b"".join(b"\0" + pixels[i:i + stride] for i in range(0, len(pixels), stride))
    data = (b"\x89PNG\r\n\x1a\n"
            + _chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
            + _chunk(b"IDAT", zlib.compress(scanlines, level=6))
            + _chunk(b"IEND", b""))
    require(len(data) <= MAX_MEDIA_BYTES, "Raster derivative exceeds byte limit")
    return Raster(data, width, height)


def verify_generated_png(data, width, height, role):
    """Verify the closed generated-PNG subset without a general image decoder."""
    check_dimensions(width, height, role)
    require(type(data) is bytes and 0 < len(data) <= MAX_MEDIA_BYTES
            and data.startswith(b"\x89PNG\r\n\x1a\n"), "Invalid generated PNG")
    offset = 8
    chunks = []
    for kind in (b"IHDR", b"IDAT", b"IEND"):
        require(offset + 12 <= len(data), "Truncated generated PNG")
        length, actual = struct.unpack_from(">I4s", data, offset)
        end = offset + 12 + length
        require(actual == kind and end <= len(data), "Unexpected generated PNG chunk")
        payload = data[offset + 8:end - 4]
        require(zlib.crc32(actual + payload) == struct.unpack_from(">I", data, end - 4)[0],
                "Generated PNG CRC mismatch")
        chunks.append(payload)
        offset = end
    require(offset == len(data) and chunks[2] == b""
            and chunks[0] == struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0),
            "Invalid generated PNG structure")
    stride = width * 4 + 1
    expected = stride * height
    try:
        decompressor = zlib.decompressobj()
        pixels = decompressor.decompress(chunks[1], expected + 1)
    except zlib.error as exc:
        raise RasterRefusal("Invalid generated PNG pixel stream") from exc
    require(len(pixels) == expected and decompressor.eof
            and not decompressor.unconsumed_tail and not decompressor.unused_data,
            "Generated PNG pixel stream exceeds or differs from dimensions")
    require(all(pixels[i] == 0 for i in range(0, expected, stride)),
            "Unsupported generated PNG row filter")
