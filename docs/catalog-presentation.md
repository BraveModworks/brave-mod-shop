# Catalog presentation preparation (offline experiment)

The author [listing contract](mod-listing.md) allows an icon and up to six
screenshots, documentation and a changelog. The [static catalog reference](static-catalog.md)
still refuses media and homepage links. This separate preparation stage is a
test-only building block for a future reviewed catalog: it neither accepts a
mod nor changes the catalog, provider, manager or activation policy. The
[isolated review and signed presentation reference](catalog-presentation-delivery.md)
qualifies the worker and tests authenticated derivative delivery separately.

## Trust boundary

`experiments/catalog-presentation/presentation.py` receives exact immutable
source bytes in memory, the raw author listing and unsigned preview, and the
separate trusted review record defined by the static catalog reference.
It checks that the review pins both raw JSON hashes, the preview contains the
same listing, and each required document/media byte length and SHA-256 matches
the inventory. It rejects unknown fields, missing or extra files, duplicate
and case-colliding paths, Windows reserved names, traversal, URL paths,
unsafe alt text and excessive counts. The rest of the listing and preview
must still satisfy the existing restricted catalog policy; homepage links and
new runtime capabilities are not accepted.

No network, filesystem traversal, author program, remote URL, image viewer,
private profile or credentials are involved. The caller is responsible for
obtaining a frozen reviewer-owned source snapshot and a legitimate separate
review record. These synthetic review fields do not verify identity, source
ownership, license or actual human approval.

## Bounded output

| Input | Source limits | Derived output |
| --- | --- | --- |
| Icon | PNG/JPEG/WebP, 4 MiB, max 1024 x 1024 pixels | Static RGBA PNG, max 256 x 256, never upscaled |
| Screenshot (max six) | PNG/JPEG/WebP, 4 MiB, max 2560 per side and 3,686,400 pixels | Static RGBA PNG, fit within 1280 x 720 landscape or 720 x 1280 portrait, never upscaled |
| Documentation/changelog | UTF-8, 64 KiB each, max 2048 lines and 4096 chars per line | Literal text/plain UTF-8; normalize CRLF to LF |
| All input/output | 16 MiB total each | At most seven images and two documents |

Pillow 13.0.0 (CPython 3.11 x64 Windows/Linux wheels, pinned SHA-256) is a
test-only dependency. The converter allowlists formats, verifies and decodes
pixels, rejects mismatched formats, animated images, malformed/truncated files,
unsupported modes and excessive dimensions, applies EXIF orientation, scales
without upscaling, then creates a fresh pixel-only PNG. It does not forward
EXIF, ICC profiles, XMP, comments or other source metadata. The derived colors
may differ from the original color-managed image. The reviewer must inspect
the actual derived pixels; pixel content can still contain private information.

Documents remain literal text. The output must be inserted into a native text
widget or equivalent escaped text node, never treated as HTML, Markdown, an
autolink or a URL. Embedded HTML, links and image syntax are not interpreted.
Reject invalid UTF-8, empty text, control characters (except LF and tab) and
oversized display lines. Rich Markdown rendering is a distinct future gate.

The immutable in-memory result contains canonical JSON with source listing,
preview and review digests and a source/output hash, byte length, content type,
role, alt text and pixel dimensions or literal-text display mode for each
derivative. Output blobs are addressed by their own SHA-256 under
`presentation/<sha256>.png` or `.txt`; no author-selected output path exists.
Sign the exact reviewed derivative bytes in any future trusted publishing
transaction; do not reconstruct or infer authorization from the index.
The experiment always marks signature verification and activation false.
Deterministic output is tested within each pinned environment; platform wheel
decoder/encoder differences need not produce byte-identical output across OSes.

## Validation and remaining gates

The separate Windows/Linux workflow uses hash-locked Python dependencies and
synthetic fixtures only. It never fetches or decodes a real author upload.
Pillow's native decoders are a security boundary, not a sandbox. The isolated
review reference adds a pinned Linux container and a bounded RGBA protocol;
the trusted host constructs and verifies the closed PNG subset without Pillow.
The signed sidecar reference separately authenticates exactly reviewed
derivatives and refuses stale, withdrawn or revoked selections. Before
accepting third-party uploads, independently review the deployment boundary,
audit and update the pinned base image and wheel's bundled native libraries,
apply human privacy/license review to derived pixels, and integrate immutable
provider acquisition and safe client display. The current catalog remains
activation-disabled and no publication service is enabled.

See Pillow's [security guidance](https://pillow.readthedocs.io/en/stable/handbook/security.html)
for decoder and resource-limit considerations.
