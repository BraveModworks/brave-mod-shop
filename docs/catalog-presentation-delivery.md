# Isolated review and signed presentation delivery (test reference)

This builds on the offline [presentation preparation](catalog-presentation.md)
and [static catalog](static-catalog.md) experiments. The review service is
deliberately Linux x64; Windows clients only need verified, generated raster
bytes and literal text. There is no production publication service, public
root, native activation, browser profile access or user telemetry.

## Decoder trust boundary

A trusted reviewer obtains exact source bytes and checks the author preview
against separate review pins before decoding. `prepare_presentation` requires
an explicit decoder; its in-process Pillow helper is only for synthetic
fixtures. `IsolatedDecoder` takes an immutable local image ID (not a tag or an
author-selected registry reference). The trusted workflow builds the worker
from the digest-pinned official Python 3.11 slim image and the hash-locked
Pillow wheel, using a closed Docker build context.

Each original image gets one disposable non-root Linux container, no network,
no host bind mounts or device grants, no Docker socket, no inherited host
environment variables, read-only root, no added capabilities, all capabilities
dropped, no-new-privileges and Docker's default seccomp policy. Runtime
configuration is inspected before starting. Limits: 128 MiB memory including
swap, one CPU, three CPU seconds, eight processes, 32 file descriptors,
no core dumps, 15-second attached-process wall deadline. The host bounds
input to 4 MiB, response to 12 bytes plus 3,686,400 RGBA bytes, and stderr to
4 KiB. Timeout, refusal, excessive output or unsuccessful worker exit returns
no derivative; the unique owned container is removed, including failure paths.
The trusted daemon must not accept untrusted workloads or credentials and is
not exposed to the worker.

The binary protocol accepts one exact bounded source image, allowlisted
format and role, and returns only a width, height and exact RGBA pixels.
Neither PNG metadata nor compressed streams from the native decoder cross
that boundary. The trusted process constructs a fresh PNG with only IHDR,
IDAT and IEND, fixed RGBA8, no interlace and zero-filter scanlines. The client
verifies that closed structure, CRCs, dimensions, exact bounded decompression,
row filters and digest using the standard library. It does not need Pillow.

The Linux CI job builds the actual worker and a separate synthetic probe image.
The probe tests UID/capabilities/seccomp/no-new-privileges, lack of external
network and Docker socket, read-only root, rlimits and host-secret canary
isolation. Separate probes exercise timeout, output flooding, CPU and memory
limits and cleanup. The build logs inventory the bundled decoder libraries.
These checks qualify this specific hosted fixture, not the Docker daemon,
host kernel, arbitrary uploaded code or a production security review.
No real author upload is decoded in CI. Before public operation, independently
review deployment isolation, container runtime/host patching, image and wheel
advisories, bundled libraries, and operational resource/concurrency limits.

## Reviewed derivative sidecar

Keep the media-free runtime catalog entry and its provenance/capability
approval unchanged. An expanded presentation preview can add only the reviewed
media inventory. Its manifest, artifact, repository/publisher/release/asset
IDs, commit, capabilities, other listing fields and document source hashes
must match the exact selected entry. A separate reviewer decision
`synthetic-presentation-review` pins the SHA-256 of the canonical catalog entry
and the exact canonical prepared presentation index, with explicit privacy
and license review of the **derived** pixels and text. These are synthetic
review assertions, not evidence of a real independent reviewer.

`prepare_sidecar` validates this binding, complete source inventory, every
derivative digest/length/content type and strict generated PNG or literal
text. It returns only targets for a trusted test publisher. The sidecar is
`catalog/presentation/<entry-sha256>.json`, bound to the current top-level
TUF targets revision. Each derivative is content-addressed under
`presentation/<sha256>.png` or `.txt`. The publisher must authenticate the
sidecar and every derivative under top-level targets, never a mod publisher's
delegated authority.

`load_signed_presentation` authenticates the current catalog entry and
package target using the existing TUF reference and persistent revocation
checkpoint. It refreshes the protected role, requires the identical verified
top-level metadata and revision, validates the sidecar and retrieves each
bounded exact authenticated target. It verifies the closed PNG structure or
literal text, then refreshes the catalog again and refuses a change,
withdrawal or revocation before returning any bytes. The reference assumes
a trusted single writer and does not authorize installation or activation.
It does not return stale cached media on errors. Temporary files are private
task scratch and automatically removed. A future manager needs protected
atomic trust/cache transactions and a native UI that clears old presentation
when trust or selection changes; do not render documents as HTML/Markdown
or turn embedded URLs into links.

The Windows/Linux presentation suite exercises synthetic signed delivery,
delegation refusal, signed hash/length mismatches, tampering, stale revisions,
withdrawal, mid-download revocation, malformed generated PNGs, and worker
protocol limits. Linux CI additionally exercises real container-to-signed
catalog delivery. Provider-side immutable media acquisition, protected
production trust state, actual native display and independent security and
license/privacy review remain production gates. No public publishing,
production keys or native install/activation is enabled.
