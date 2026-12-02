# BraveModworks desktop manager and community catalog

## Manager MVP

Local-first, no login. Views: installed mods, browse/search/filter catalog, mod details, permissions and compatibility, settings, updates, safe mode and developer tools. Show author, version, compatible SDK/browser scope, requested capabilities, verified package provenance, license, source link, release notes and review status. Distinguish package signature verification from code review and actual safety. Provide install/enable/disable/uninstall, update preview, grant changes, conflict explanation, rollback and stock Brave launch. Keep accessible focus, keyboard shortcuts, high-contrast themes, DPI and screen-reader labels. No automatic browser relaunch or surprising changes without user control.

State machine: discovered -> verified -> staged -> installed/disabled -> granted -> enabled -> active. Failures remain disabled/quarantined; revoked packages are never reactivated. Downloads and updates must not block browser UI. Prefer check-on-manager-start and optional user-enabled background check; define bounded frequency and cache. No persistent always-on service in MVP unless needed and measured.

The [package update trust reference](package-update-trust.md) defines TUF role separation, signed revocation policy, package version floors and verified staging. An authenticated staged package is still uninstalled and disabled; the manager must complete validation, permission and recovery gates separately.

The [local preview manager foundation](local-preview-manager.md) implements an offline Rust transactional cache and synthetic lifecycle for unsigned developer bundles. It never installs or activates community packages in Brave.

See [Desktop marketplace discovery](desktop-marketplace-discovery.md) for the native read-only API connection and its separate package-trust boundary.

Discover warns about dangerous mods that modify Brave directly or load native code into the browser. Only install external mods from sources you trust. Catalog review rejects arbitrary native binaries.

## Catalog

The [static catalog reference](static-catalog.md) validates reviewed author
previews against reproducible SDK packages, verifies a synthetic signed index,
and stages/revokes exact reviewed bytes. It does not publish or install mods.

Static, signed versioned index initially. Entries: ID, author identity, source URL, license, category/tags, descriptions, approved capabilities, SDK range, platform/build support, release version, package URL/hash/size, signing/review metadata, changelog, deprecation and revocation. No per-user profiles or telemetry; search locally using public index. Host package artifacts and metadata through existing public release/static infrastructure only after review. No VPS needed for private development.

Author repositories provide a versioned listing.json separate from the runtime manifest. The [mod listing contract](mod-listing.md) defines display metadata, unsigned preview metadata and the catalog-owned trust boundary.

## Submission and review

1. Author creates a source repository with license, manifest, docs, test evidence and reproducible build instructions.
2. Submit a catalog PR with immutable release reference and hash, source, declared capabilities and reviewer checklist.
3. CI validates schema, dependencies, permissions, conflicts, package limits, static analysis and mock tests. Build in isolated CI; untrusted jobs get no publishing credentials.
4. Human reviews source, provenance, permissions, risk and UI behavior. Require independent approval for high-risk capabilities; reject arbitrary native binaries, obfuscated guest code and undeclared dependencies.
5. Trusted release job rebuilds or verifies reproducibility, signs approved metadata/package, publishes atomically. Review every capability change and publisher transfer; no automatic acceptance because a package was previously reviewed.
6. Users can report abuse or defects. Maintainers investigate, revoke as necessary, publish signed remediation and notify through catalog metadata without collecting user activity.

The [catalog reporting and permanent digest revocation workflow](catalog-revocation.md)
separates ordinary public listing defects from private abuse/security intake.
Its offline maintainer helper prepares and independently binds review of an
exact unsigned next-revision index and monotonic revocation policy. It never
automatically revokes based on a report or enables public publication.

Beta starts with first-party mods and selected reviewed examples. Open submissions depend on the safety gates. Payments and remote sync are out of scope.

## Community features and privacy

The manager and catalog operate without accounts or telemetry. The marketplace excludes star ratings, user reviews and publisher replies, helpful votes, crowdsourced compatibility reports, and popularity rankings based on user activity. It collects no download or retention statistics and offers no usage-data opt-in.

Compatibility information comes from declared supported versions, publisher test evidence, and local checks when available. Users can report listing defects, abuse, and security concerns to maintainers through the [catalog reporting workflow](catalog-revocation.md). Maintainers investigate those reports and publish corrections or revocations through the catalog.
