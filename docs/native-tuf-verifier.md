# Native signed-catalog verification (offline experiment)

`bms-catalog-trust` is a separate private Rust crate for qualifying the
maintained `tough` TUF client against independently generated Python TUF
repositories. It runs in dedicated offline tools and the disabled test install
coordinator. The shipping manager UI, Brave process and production trust
configuration require separate integration.

## Verification boundary

The trusted Rust caller explicitly initializes or opens the dedicated
`TrustCache` using the same authenticated out-of-band root bytes. Each refresh
receives an immutable, bounded map of repository bytes. The verifier's
transport serves the fixed `https://packages.invalid/` origin from memory.
The qualification client can fill that map from the fixed HTTPS marketplace.
The ordinary refresh reads only metadata and the two fixed top-level targets.
The explicitly selected-package verification path may additionally read one
exact package, after current catalog, publisher, digest and revocation checks.
The transport translates the allowed names to the Python reference's
hash-prefixed basename, preserving the digest; arbitrary paths are never fetched.

The upstream TUF library performs signature, threshold, role, root-rotation,
rollback, expiry and target digest validation. The narrow offline repository
profile additionally requires consistent snapshots, exact metadata length
and SHA-256 bindings, canonical role names, at most 16 terminating first-level
delegations, bounded role/target/key counts, 32 root rotations, 64 transport
requests, 256 fixture files, 1 MiB per file and 32 MiB total. JSON duplicate
members and non-integer numbers are refused. This is a conservative subset,
not an alternative signature protocol. Any refused request other than a
genuinely absent next root invalidates metadata verification, even if the
upstream loader treats the request as the end of the root chain.

Cached root bytes are selected only after the exact checkpoint inventory and
original root binding have been verified. Cached clock syntax and monotonicity
are checked; the upstream expiry checks remain enabled. Previously
checkpointed signed role bodies must not change at the same version or move
backward. This conservative rule also refuses key-recovery fast-forward
resets until a reviewed recovery protocol exists.

The verifier consumes the entire authenticated target stream before use and
requires exact signed target length. Both `policy/revocations.json` and
`catalog/index.json` must be owned by top-level targets. The policy schema
is strict and bounded to 2048 unique lowercase SHA-256 digests per refresh;
the protected cache preserves the monotonic union. The index envelope must be
the offline test format, schema 1, with revision equal to the authenticated
targets role version and at most 128 entries. The low-level
`AuthenticatedIndex` supplies authenticated envelope bytes only. Use
`refresh_catalog` and `catalog_view` for reviewed listing data. The ordinary
index refresh never reads a delegated package.

## Offline Discover and update findings

`OfflineVerifier::refresh_catalog` validates the canonical index, bounded text,
author claims, review digests, required document inventory and every unrevoked
entry's exact delegated package metadata. It publishes a plain-text projection
only after committing the accepted index and its verification time and expiry
together with the protected metadata and revocations. Render strings as literal
text. Review-owned publisher IDs and capabilities describe synthetic review
evidence. Author-supplied Brave build lists remain claims.

`catalog_view` reads the protected projection without connecting to a mirror.
It includes the last successful sync time and an explanation for stale or
unavailable data. If a newer authenticated policy is committed while an index
is refused, the previous projection becomes stale and reflects newly learned
revocations. An interrupted trust refresh leaves the existing recovery marker.
A running verifier can still display its last validated projection as stale
while reopening the interrupted cache requires recovery.

`catalog_updates` reports newer test entries that need a decision and
explicitly reports revoked digests, downgrades and same-version replacements.
It compares approved capabilities with installed grants supplied by the native
manager. The offline install coordinator derives installed versions and
digests from its protected package store. Discovery and explicitly confirmed
disabled installs share the same trust checkpoint. The test format carries
one current version per mod and no verified Brave builds, minimum build,
release timestamps, history or media. Author
claims never qualify a build for automatic updates. Production discovery and
distribution still require a shipping catalog profile, compatibility and
presentation evidence, a production trust root and an authorized transport.

## Exact selected package verification

A trusted test caller supplies the previously selected index SHA-256, mod ID,
package SHA-256 and optional installed-version floor. The verifier refreshes
metadata and revocations, checks that exact current index, and finds a unique
matching entry. It verifies explicit test-only review, immutable provenance,
canonical preview/listing review digests, the approved capability list, the
existing BMSDEV01/BMSDEV02 format allowlist, and the exact signed package path,
length and SHA-256. The publisher must own the target through exactly its
mod-ID scope; ambiguous, direct top-level or broadly scoped ownership is
refused. The complete TUF target is authenticated before the actual Rust SDK
validates it and compares its entire manifest to the selected review.

No selected package is returned until the protected trust checkpoint commits.
Learned revocations remain sticky even when selection or package verification
fails. A result exposes only owned verified test bytes and identity; it is not
permission to install, render listing content, execute guest code or activate
native UI. This stricter synthetic path requires canonical preview/listing
source bytes for review-digest reconstruction; noncanonical reviews fail closed.
Production still requires a complete catalog presentation validator, persistent
manager floors and explicit verified installation transactions. The offline
catalog accepts reviewed tab-group layouts with the exact tabs, rows and
tab-groups capability set and an exclusive tab-strip slot. Other native UI
policy kinds require separate review.

A qualification host can pass `MarketplacePackages` to
`OfflineInstallStore::install_from_marketplace` to exercise the live HTTP
package contract with separately supplied metadata. The store checks consent,
the signed index, exact publisher target, version floor and revocations before
the transport requests a ticket. The transport selects a unique version with
the reviewed digest and size on the fixed HTTPS origin. It refuses redirects
and bounds the version, ticket and package responses. The verifier checks the
downloaded length, SHA-256, full manifest and SDK bundle before committing the
disabled install.

## Complete offline registry input

A trusted offline caller can use `verify_complete_test_catalog` to verify all
unrevoked entries in one pinned-root refresh. Every package must be present
in the bounded offline mirror and satisfy the signed listing and review,
exact delegated publisher scope, length, digest, manifest and SDK checks.
A signed delegated target absent from the reviewed index must already be
revoked. Each successful result contains the index revision and digest, root
version, trusted verification and expiry times, and immutable package bytes
with their reviewed listing, manifest and provider identities.

The result also returns the authenticated cumulative revocation policy after
the protected trust checkpoint commits. A valid policy can advance even when
an index or package fails verification. Consumers can persist these denials
without accepting partial catalogue data. Compatibility stays unverified and
the interface grants only offline test trust.

`OfflineVerifier::cache_binding()` validates the protected cache before a
refresh and returns a read-only `CacheBinding`. Its
`cache_instance_id()` and `checkpoint_revision()` getters identify the
local cache and the last committed checkpoint. Both
`AuthenticatedRevocations` and `VerifiedTestCatalog` expose the same getters
after a successful durable commit, even if the signed targets version has
not changed. A policy-only result still carries the committed binding.
Consumers must match both values before associating independently retained
policy and catalog data, enforce their own durable monotonic floors and
expiry, and reject a different instance. This binding is not current
authorization and does not defend against privileged full-store rollback.
See [native trust cache](native-trust-cache.md) for identity and legacy-cache
refusal.

## Marketplace metadata transport

The qualification host can call `refresh_marketplace_catalog` and
`install_marketplace_selection` to use the same origin for both catalog
metadata and package delivery. The host supplies the pinned test root when
opening the store. Its root remains local. The origin serves the following
consistent-snapshot files under `/v1/catalog/` as `application/json`.

- `metadata/timestamp.json` and numbered root, snapshot and targets metadata,
  including the current delegated roles.
- `targets/policy/<sha256>.revocations.json` and
  `targets/catalog/<sha256>.index.json` at paths derived from top-level targets.

The transport rejects redirects, bounds each file and the total transfer, and
only follows canonical metadata names and the two fixed target names. A
missing index still lets the verifier authenticate and retain current
revocations. HTTPS supplies bytes to the existing pinned-root verifier.
Qualification still uses the test catalog profile and a disabled install store.
The optional desktop [native signed test qualification](../apps/manager/README.md#signed-test-qualification)
uses this same offline store. It verifies exact package bytes before native
confirmation, checks the unchanged protected trust and installed index
revisions, and re-verifies current mirror bytes after consent. Removal
binds confirmation to the installed package index and exact digest, including
known-revoked packages. Normal desktop discovery, production registry and
public lifecycle controls remain separate.

The library runs inside the exclusive, durable pending-refresh guard from
[the trust cache](native-trust-cache.md). It is dropped before the metadata
and policy union commit. No index bytes are returned before that commit. A
bad index cannot erase an already authenticated revocation: after successful
metadata/policy verification the verified state is checkpointed even if the
index read fails. Failed metadata/policy verification or interrupted writes
remain blocked; do not remove the marker or reset the cache. Recovery of
verified intermediate state is still a prerequisite for live operation.

## Verification

The test-only example `offline_probe` consumes bounded hex-encoded fixture
bytes on stdin and outputs only digest, size, revisions, known revocation
digests and the constant disabled activation flag. It is not a shipping CLI.
The existing offline package-trust workflow builds the example and exercises
independent Python-generated signed metadata, real threshold signatures, root
rotation/restart, expiry, same-version replacement, rollback, exact bindings,
top-level target ownership, malformed input, tamper and sticky revocations.

The dependency graph is pinned and subject to the existing advisory,
license, SBOM, format, lint and test gates. Two exact-version BSD-3-Clause
license exceptions cover `aws-lc-sys 0.47.0` (its jitter-entropy component)
and `subtle 2.6.1`; their published notices permit use subject to attribution,
disclaimer and non-endorsement requirements. Preserve all third-party
license notices and review the complete inventory before distribution.
The general license allowlist and advisory checks remain unchanged.
Production still requires an independent security/dependency review,
a reviewed fixed-origin HTTPS
transport with streaming/resource limits, reliable clock/ACL/recovery
handling, complete catalog semantics, package authorization and manager
transactions. Do not connect this experiment to a daily browser profile,
webview, real release origin or production signing infrastructure.

## Disabled offline installation store

The test-only coordinator opens a dedicated host-selected root containing
a protected TUF cache, a separate immutable package/index store and a
purpose/pinned-root binding marker. Initialization requires an existing empty
directory; incomplete initialization, a different pin, damaged state or a
pending trust refresh refuse reopening. It never reuses a developer's
unsigned-preview store or accepts package-supplied paths.

The trusted host can explicitly recover an interrupted refresh through
`recover_unchanged` when the original root, pending marker, checkpoint and
complete metadata inventory still match. Recovery preserves both checkpoint
and package state. Changed intermediate metadata remains blocked.

Installation requires an explicit confirmed selection of the exact current
index digest, package ID and package digest. The coordinator holds both writer
locks, reads the persisted per-mod version/digest floor itself (the caller
cannot supply or remove it), refreshes TUF and verifies the selected bundle
before invoking the existing atomic object/index transaction. Trust and
sticky revocations commit first. Interruption before index publication can
leave an unindexed immutable object. Once the atomic index rename occurs,
a later flush/reporting failure may leave the complete new snapshot visible.
Reopen validates the retained state; retry requires fresh trust and the
persisted floor. No interrupted or successful transaction activates a mod. Exact reinstall is idempotent for the package index.
User-confirmed removal through `remove_exact` requires the installed ID and
digest. A stale confirmation for a replaced package is refused. Removal
retains the version floor and immutable bytes. A newly learned
revocation is reflected in cached inventory even if the selected install
fails; omission from a later policy cannot restore eligibility.

All stored packages remain disabled. Cached inventory, including a successful
install, is not a freshness assertion, consent to activate or authority to
launch Brave. The isolated test store's `lease_isolated_preview` and
`lease_marketplace_preview` operations require separate explicit consent,
refresh the exact catalog selection and return a lease borrowing the
store exclusively. Reading the leased package revalidates the checkpoint,
revocations, expiry and immutable local bytes. A trusted controller must
hold the lease through verified retirement and stop by its expiry. The
Windows-only `isolated-tab-preview` feature supplies a dedicated
[qualification caller](native-tab-session.md#opt-in-windows-qualification)
that passes the verified bytes and a lease guard to the isolated supervisor.
It requires independently reviewed fixture and registry pins and does not
activate ordinary browser profiles. The lease supplies no slot or process
authorization, and no desktop activation endpoint consumes it yet. The
binding and unkeyed local checkpoints assume protected,
single-writer storage and do not defend against wholesale privileged local
rollback. Production still requires authenticated root distribution, reviewed
intermediate-refresh recovery, transport, complete catalog/presentation
validation, stronger platform storage guarantees, manager/broker activation
and independent review. The offline probe exposes only synthetic store
operations; it does not add a production installer or alter browser profiles.

Independent Python fixtures exercise confirmed install, restart/idempotency,
upgrade/removal and persistent floors, same-version replacement, stale
selection, tamper, revocation, wrong pin, damaged object, incomplete store
and interrupted trust refresh with the actual Rust SDK and verifier.

The disabled installation regression suite also exercises a BMSDEV02 file
chooser from discovery through exact consent, persisted policy inspection,
explicit update, removal and sticky revocation. A tab review cannot authorize
a chooser install. Successful offline inspection is not native activation.

For the separate release trust and exact-consent installation APIs, see
[Release catalog trust boundary](release-catalog.md). That profile does
not make the test catalog a release catalog or enable native activation.
