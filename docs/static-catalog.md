# Static catalog ingestion and review (offline reference)

Status: test-only, consumes the [author listing contract](mod-listing.md) and the
[offline TUF reference](package-update-trust.md). This is not the public mod shop,
a production signing service, or an installer.

## Boundary and inputs

The trusted review harness supplies a frozen local snapshot of an already
reviewed source commit, a separately supplied unsigned `*.bmsdev` artifact and
preview JSON, a separate **review-owned** record, the locally built SDK inspector
and private task scratch directory. It never clones an author-selected URL or
executes build scripts, package content or author CI. The source snapshot has
`listing.json`, a strict SDK `mod/` directory, and the referenced documentation
and changelog. Reviewer input must come from the trusted review workflow, never
from the submitted repository, package, preview, or a claimed author identity.
The test uses invented repository, publisher, commit, release and asset IDs.

Review record v1 (see `$defs.review` in
`sdk/schemas/catalog-index.schema.json` in the [pinned SDK](../sdk)) binds immutable
repository/publisher/release/asset IDs and commit, exact raw listing/preview
SHA-256, package SHA-256, approved capability list and explicit source/license
review. These are **assertions by a trusted test reviewer**, not provider
verification, a signature by the author, or a runtime permission grant.
Production must resolve the real public provider IDs, transfer and release
provenance; this experiment does not perform that step.

The reference rejects unknown and duplicate JSON fields, unbounded inputs,
invalid paths, reparse points/symlinks, undeclared files in the SDK directory,
forged approval flags, unreviewed capability changes and changed document
hashes. All source paths are bounded regular files in a trusted immutable
snapshot (not a defense against a hostile concurrent filesystem writer).
Only bounded UTF-8 Markdown references are supported; there is no Markdown
rendering, media ingestion, homepage opening or remote asset fetch. Until
reviewed sanitization exists, nonempty screenshots, icons and homepage fields
are refused, even if valid in the broader author schema.

The separate [offline presentation preparation experiment](catalog-presentation.md)
tests reviewed raster and literal-text derivatives without widening this
signed index's acceptance policy. Production media integration remains gated.

Using the trusted SDK, the harness rebuilds the bundle from reviewed source,
requires byte-identical output, runs the mock host and inspects the actual
rebuilt bundle. The inspector result must match the source manifest ID/version
and exact package digest. After checking the review digests against the source
files, the harness records canonical listing and preview digests in the index
so readers can verify the embedded objects. The catalog keeps native activation
disabled and the verified Brave build list empty.

## Static signed test index

`catalog/index.json` is a deterministic, canonical UTF-8 JSON target with
schemaVersion 1, kind `offline-test-catalog`, positive revision and up to
128 entries sorted by mod ID (one version per ID, at most 1 MiB overall).
Each entry contains the author's validated preview, separate review record,
canonical package target (`mods/<id>/<version>.bms`), empty verified build
list and `activationAuthorized: false`. The catalog JSON Schema
describes shape; the reference additionally enforces semantic relationships
and bounds. The test catalog accepts reviewed BMSDEV01 tab layouts, including
the exact `ui.layout.rows`, `ui.layout.tabs`, and `ui.tab-groups` combination
with an exclusive `tab-strip` slot and no settings. BMSDEV02 chooser policies
require a separate `synthetic-host-chooser-review` and exactly `ui.file-chooser`,
with no settings, tab capability or native compatibility claims. Staging
compares the actual bundle header and embedded
manifest against the reviewed entry; broader SDK support alone never
expands catalog policy. Neither signed test format grants activation.

The TUF test publisher uses only disposable generated keys. The index and
revocation policy must be signed by top-level targets, not a delegated
publisher. Catalog revision must equal that signed role's version. The client
refreshes against its out-of-band pinned test root, checks the top-level
revocation policy, verifies the catalog target bytes, validates the schema
semantics and checks each unrevoked package target's authenticated length and
digest. Revocations take precedence and are remembered by the existing
reference checkpoint even if later omitted by mistake. An absent or
mismatched unrevoked target refuses the catalog.

A selected entry is revalidated against the current signed catalog before
staging. The staging inspector checks the exact selected length, digest,
identity and version; the catalog is refreshed again before returning the
opaque staged file. If review is withdrawn or the package is revoked, the
operation is refused. Already staged bytes remain immutable and never confer
activation authority. This multi-refresh test harness is deliberately not
a production atomic authorization snapshot; a production transaction must
coordinate catalog, trust state, installation, permission and recovery
under one protected manager operation.

## Submission and CI

Use the [catalog submission PR template](../.github/PULL_REQUEST_TEMPLATE/catalog_submission.md)
to gather immutable provenance, reproduction instructions, capabilities,
review evidence and license/abuse information. Submissions are reviewed,
not automatically published. Never supply secrets, real browser profiles,
personal browsing data or unreviewed executable dependencies.

The existing offline package-trust workflow runs the catalog regression
suite on Windows and Linux using the hash-locked test dependencies and the
actual Rust SDK. The in-memory fetcher never connects to a remote repository.
It verifies deterministic rebuild/index output, forged and malformed metadata
refusal, signed target binding, catalog ownership, replay protection, staging,
withdrawn review and durable revocation. No production publishing credentials
are supplied. Report suspected vulnerabilities privately according to
[SECURITY.md](../SECURITY.md); ordinary listing defects can use the issue tracker.

Remaining before issue #9 production acceptance: provider identity resolution
and transfer policy, independent source/license/permissions review, sanitized
media/Markdown, isolated reproducible review infrastructure, native TUF client,
protected atomic catalog/manager transaction, actual install/disable/revocation
and stock fallback, authorized publication, and independent security/Windows
acceptance. There are no accounts, telemetry, ratings, or browser-data collection.
