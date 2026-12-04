# Provider-to-catalog review binding (test reference)

This increment composes the [GitHub provenance preflight](github-release-provenance.md)
with the [offline static catalog validator](static-catalog.md). It still cannot
publish, install or activate a mod. The caller is a trusted reviewer, not an
author submission, and supplies the reviewer-owned pins, synthetic test review
decision, trusted SDK inspector, isolated scratch directory, and local package
and preview files. No author-supplied program, Git hook or checkout filter runs.

## Exact source and artifact binding

1. Validate the unsigned preview and separate review record. Match their repository,
   publisher, commit, release and asset IDs, manifest version, artifact name,
   length and SHA-256 against reviewer-owned pins. Check the exact local package
   bytes and preview digest before contacting GitHub.
2. Reconfirm public provider metadata using the existing fixed-origin HTTPS
   resolver. Read the pinned commit's Git tree and the specific blobs from
   the same public repository. Only listing.json, the closed SDK mod directory
   and two reviewed Markdown references are materialized. Require a license file.
   Use the existing catalog format policy to select the manifest payload:
   BMSDEV01 tab or tab-group layout, or BMSDEV02 file chooser with the chooser-specific
   synthetic review and no chooser settings or native compatibility claims.
   Other SDK formats remain refused; broader SDK support does not grant
   catalog approval. Reject ambiguous names, traversal, links, executable modes, unexpected mod
   files, submodules in required paths, truncated trees, malformed or oversized
   blobs and mismatched Git object IDs. Git SHA-1 is used only for object identity
   consistency; actual artifact, review, listing and document bytes are bound
   by SHA-256 and the SDK's exact deterministic rebuild.
3. Use freshly captured bytes in an isolated temporary directory; do not execute
   or clone untrusted repository code. The authoritative SDK rebuild, mock and
   inspection must reproduce the package byte-for-byte. The existing catalog
   validator checks exact listing and document hashes and all declared permissions.
4. Reconfirm provider metadata and the commit tree before returning. The result
   is the existing offline-test catalog entry, exact package bytes and a separate
   evidence record with the commit tree, selected source-file hashes, entry/review/
   preview/package SHA-256 and explicit disabled signature/activation flags.
   The evidence keeps the original review and preview digests. The catalog
   entry carries canonical digests for the embedded preview and listing.
   No approval is inferred from provider identity, and the evidence does not
   alter the existing signed test catalog schema.

The GitHub API is the trusted source of commit-to-tree mapping; this is not an
independent cryptographic release attestation. All selected files are bounded to
64 KiB each, at most eight files, with up to eight path components, 1,024 entries
per tree, at most 48 total metadata requests and the provider's 1 MiB per-response
limit. Reject rather than silently truncate. No credentials or arbitrary URLs,
asset downloads, public publication, production signing keys, or browser data.
The caller must keep the reviewer-owned scratch directory and SDK protected
against concurrent modification.

The combined test harness publishes only a synthetic index with disposable TUF
keys, loads the reviewed entry, stages the exact bytes and rejects it after
revocation. It deliberately preserves the existing test-only review and
activation-disabled boundary. Rechecking multiple provider requests narrows
races but is not an atomic authorization snapshot; provider availability or
metadata failure stops review. Author attribution, license rights, real
release-attestation policy, media sanitization, an authorized asset acquisition
workflow and production catalog/manager trust transaction remain separate gates.

Run the existing hash-locked Windows/Linux package-trust suite with the trusted
SDK inspector. The provider responses in the regression suite are synthetic;
the tests perform no network requests and use disposable keys.
