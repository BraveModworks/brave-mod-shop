"""Single-request decoder. Only used in the review worker image."""
import sys

from raster import decode_pixels
from raster_contract import RasterRefusal, read_request


def main():
    try:
        raw, extension, role = read_request(sys.stdin.buffer)
        sys.stdout.buffer.write(decode_pixels(raw, extension, role))
        sys.stdout.buffer.flush()
    except (RasterRefusal, OSError):
        # Never echo untrusted source or native decoder diagnostics.
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
