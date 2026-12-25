# Mod listing contract v1

Status: author-facing preview contract, not a signed catalog or installable package.

A mod source repository provides **listing.json** at its root, alongside its
mod directory and tests. The [listing schema](https://bravemodworks-docs.rrmtools.uk/sdk/current/schemas/mod-listing.schema.json)
is separate from the runtime manifest so the SDK's strict executable contract
does not have to change whenever presentation metadata evolves.

| Field / source | Purpose |
| --- | --- |
| manifest.json (inside verified bundle) | Stable mod ID, display name, version, license, SDK range, requested capabilities and slots. Never duplicate or override these in listing.json. |
| authors | 1–16 credited public names, author/maintainer/contributor roles, optional GitHub login. These are **claims**, not verified accounts. At least one author is required. No private contact information. |
| summary, description, category, tags | Plain-text listing card, details and local search/filtering. |
| repository | Claimed GitHub owner/repository. Canonical source, issues, releases and commit links must be derived from the reviewed repository. |
| homepage, documentationPath, changelogPath | Optional HTTPS homepage and repository-relative Markdown files. |
| compatibility | Intended platforms (`windows-x64`, `linux-x64` or both, for the same package) and author-reported exact Brave test builds, which may be empty. This is not the supported-build matrix. |
| dataUse | Author disclosure of requested access and data handling, independently reviewed against code and manifest. |
| icon, screenshots | Optional repository-relative PNG/JPEG/WebP assets under media/ with alt text; use a default icon if missing. |

## Author tooling and review

Validate the schema locally and in CI, reject unknown fields, duplicate JSON
keys, unsafe paths, unexpected types, control characters, oversized inputs,
missing referenced files, and invalid HTTPS links. Only bounded regular files
from the reviewed source tree may be used. Do not include the listing or
presentation assets in the current strict BMSDEV01 source directory.

After the authoritative SDK has linted, mock-tested, packed and verified a new
unsigned developer bundle, author tooling can produce a separate
[preview metadata record](https://bravemodworks-docs.rrmtools.uk/sdk/current/schemas/mod-preview-metadata.schema.json):
the validated manifest from the actual bundle, listing object, exact artifact
filename, format, SHA-256 and length, and SHA-256/length/path of referenced
documentation, changelog and media files. Both embedded objects must be
validated against their own schemas and semantic rules, not just the outer
preview schema. SHA-256 detects changes, not authorship. The preview is neither
a release nor a trust decision; never read it as activation authority.

## Trusted catalog ingestion

For an eventual community submission, the trusted reviewer/release job must:

1. Resolve the actual public repository and immutable commit using the hosting
   provider. Record stable repository and publisher account IDs (not just
   mutable names), canonical repo URL, exact commit, immutable release/asset
   identity and reviewed author attribution. Reject mismatched or placeholder
   identities, source links, absent license rights and unexpected transfers.
   The [GitHub release provenance reference](github-release-provenance.md)
   provides a bounded read-only provider preflight for reviewer-pinned metadata;
   it does not authenticate artifact bytes or grant catalog approval.
2. Rebuild from reviewed source, compare package identity/version, requested
   capabilities, SDK range, license, byte length and digest against the
   authoritative manifest and artifact. Recalculate the preview record and
   reference file hashes independently. Require reviewed provenance and
   permissions. An unsigned author preview is not an approved package.
3. Resolve documentation and media only relative to the approved commit;
   validate content type, image dimensions and byte/pixel limits, safely
   sanitize or render Markdown, and use bounded sanitized raster media.
   No remote HTML, scripts, SVG, arbitrary URL fetching or automatic link
   following. Open optional external homepage links only on explicit user
   action; reject credentials, non-HTTPS, malformed or unsafe URLs.
4. Add separate **catalog-owned** verified publisher identity, release and
   artifact URL/hash/length, approved capabilities and exact compatibility,
   review status, signing/deprecation/revocation state, and authenticated
   release notes. Author submissions cannot set these or grant themselves a
   verified badge. Version and sign the resulting catalog index using the
   reviewed update trust model; bind listings, media and packages to exact
   reviewed bytes. Check revocation before activation.

Clients use the signed cached index for local search and display, never
arbitrary repository metadata or user activity telemetry. Show authors and
publisher verification separately; distinguish intended platforms from
verified compatibility, requested from granted permissions, and signature
validity from human review. Missing/invalid metadata must not weaken package
verification. Keep repository renames and transfers subject to explicit review;
keep mod IDs stable. Unknown schema versions require deliberate migration or
refusal, not silent permissive parsing.

No catalog importer, public distribution, trusted signing or native activation
is provided by this contract alone.
