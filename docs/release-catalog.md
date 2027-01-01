# Release catalog trust boundary

The native catalog verifier has separate test and release profiles. The
release profile is an integration boundary, not a deployed marketplace or
authorization to modify a running browser.

## Root provisioning

A trusted host constructs `ReleaseRoot` from the exact initial TUF root and
its independently authenticated SHA-256 pin. Do not derive the expected pin
from an untrusted download or webview request. The release root must use
distinct Ed25519 public keys for the four first-party TUF roles. Root and
targets require a threshold of at least two; snapshot and timestamp require
at least one each. Every intermediate root rotation must preserve that
policy. Delegated publisher keys must be distinct from first-party keys.
The verifier checks public key separation, not the physical custody of keys.
An authorized signing operation must keep the respective private keys under
independent control; the repository contains no production signing material.

## Verified release data

Use the existing TUF repository layout, bounded canonical JSON, exact
manifest and package digest checks, publisher target delegation, review
binding and cumulative revocations described in
[Native TUF verification](native-tuf-verifier.md).

For the release profile:

- The authenticated index uses `kind: "release-catalog"`.
- Each package ID must be the canonical `github.repository.r<repository-id>`
  matching the independently reviewed numeric GitHub repository ID. Legacy
  IDs remain readable for offline previews and historical test fixtures;
  they cannot be admitted under the release profile. Renames do not change
  package identity; publisher transfers still require independent review.
- Each exact review uses `decision: "accept-release"` and
  `kind: "release-catalog-review"` (BMSDEV01) or
  `kind: "release-host-chooser-review"` (BMSDEV02).
- `reviewEvidenceSha256` in the review is a nonzero lowercase SHA-256
  digest of the independently retained review evidence. It is an authenticated
  evidence reference, not a proof that a review actually happened.
- `activationAuthorized` remains false and `verifiedBraveBuilds` remains
  empty. The separately signed adapter registry and live qualification
  determine whether a native feature can run on a browser build.

`ReleaseVerifier::verify_complete_release_catalog` checks the entire
catalog and every unrevoked target before producing a
`VerifiedReleaseCatalog`. Consumers must apply separately returned
authenticated revocations even when the catalog fails validation. Test
catalogs and their review records cannot satisfy this release profile.

## Installation

`ReleaseInstallStore` uses the existing durable package transaction with
a separate release-purpose binding. Its trust checkpoint is also bound to
the release profile, so opening a test checkpoint with the same root cannot
grant release trust. Existing test stores are unchanged.

A trusted desktop host may refresh the catalog and review an exact
index/package selection, then present native user consent. Use
`review_marketplace_install` and `install_marketplace_reviewed` for the
fixed marketplace origin. The second operation checks the original consent
binding and independently refreshes metadata and verifies the exact
selection again. Removal also requires exact native consent. Persistent
version floors, immutable package bytes and learned revocations survive
removal.

The release store exposes no test lease, launcher or activation method.
Installed packages remain disabled. Local storage assumes a protected
single writer; it does not prevent wholesale privileged local rollback.

## Integration and release gates

The new profile is exercised using reproducible synthetic signatures and
negative tests. Those fixtures are public test keys and must never be
provisioned in a shipping client. Before deployment, provision the real
independently authenticated root, establish protected signing custody,
integrate the verified catalog with the production publication service
and native manager, and qualify the complete normal-profile lifecycle.
Do not expose an install or activation command to the webview based on
these library interfaces alone.
