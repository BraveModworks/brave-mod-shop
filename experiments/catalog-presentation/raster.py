"""Native raster decoder used by the isolated worker or synthetic tests."""
from io import BytesIO
import warnings

from PIL import Image, ImageFile, ImageOps, __version__ as pillow_version

from raster_contract import (
    FORMATS, RasterRefusal, check_source, encode_reply, raster_from_reply, require,
)

PINNED_PILLOW = "13.0.0"
MAX_SCREEN_PIXELS = 2560 * 1440
MODES = {"1", "L", "LA", "P", "RGB", "RGBA", "CMYK"}


def _validate_header(image, role):
    width, height = image.size
    max_side = 1024 if role == "icon" else 2560
    max_pixels = 1024 * 1024 if role == "icon" else MAX_SCREEN_PIXELS
    require(0 < width <= max_side and 0 < height <= max_side
            and width * height <= max_pixels, "Raster dimensions exceed policy")
    require(getattr(image, "n_frames", 1) == 1, "Animated media is not accepted")
    require(not getattr(image, "is_animated", False), "Animated media is not accepted")
    require(image.mode in MODES, "Unsupported raster pixel mode")


def _convert(raw, expected, role):
    # verify() catches malformed PNG chunks; reopening and loading validates
    # the actual pixels (verify alone is insufficient for JPEG and WebP).
    with Image.open(BytesIO(raw), formats=[expected]) as image:
        _validate_header(image, role)
        image.verify()
    with Image.open(BytesIO(raw), formats=[expected]) as image:
        _validate_header(image, role)
        image.load()
        with ImageOps.exif_transpose(image) as oriented, oriented.convert("RGBA") as rgba:
            box = (256, 256) if role == "icon" else (
                (1280, 720) if rgba.width >= rgba.height else (720, 1280)
            )
            rgba.thumbnail(box, Image.Resampling.LANCZOS)
            # Transfer only fixed-length pixel data, not image container bytes
            # or any decoder-supplied metadata, to the trusted encoder.
            return encode_reply(rgba.width, rgba.height, rgba.tobytes(), role)


def decode_pixels(raw: bytes, extension: str, role: str) -> bytes:
    check_source(raw, extension, role)
    require(pillow_version == PINNED_PILLOW and not ImageFile.LOAD_TRUNCATED_IMAGES
            and Image.MAX_IMAGE_PIXELS is not None,
            "Unexpected raster decoder configuration")
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("error", Image.DecompressionBombWarning)
            return _convert(raw, FORMATS[extension], role)
    except RasterRefusal:
        raise
    except (OSError, ValueError, SyntaxError, EOFError, OverflowError,
            Image.DecompressionBombWarning, Image.DecompressionBombError) as exc:
        raise RasterRefusal("Invalid, truncated or oversized raster source") from exc


def sanitize_raster(raw: bytes, extension: str, role: str):
    """In-process synthetic fixture helper; never use for author uploads."""
    return raster_from_reply(decode_pixels(raw, extension, role), role)
