# Engineering, quality and release plan

## Test levels

- Unit: manifest/schema, semver, identity verifier, policy, layout arbitration, tab grouping state machine and typed errors.
- Integration: authenticated IPC, restricted guest mock, package transaction, recovery, update metadata, race/reentrancy and stale handles.
- Security/adversarial: malformed inputs, privilege boundaries, guest limits, signed update/revocation and synthetic privacy probes.
- Windows live: isolated browser smoke and compatibility matrix; compare stock versus modified behavior and capture screenshots/events without browsing data.
- Manual accessibility: keyboard and screen reader, focus, contrast, DPI, system window buttons, accessible layout after mod disable.

## Provisional performance budgets

Measure against stock Brave on the same Windows hardware/build/profile/test fixture. Report median/P95 and sample count, not claims before measurement. Initial targets: P95 broker work per UI event below 1 ms excluding native rendering; no synchronous IPC blocking UI thread; no visible full-strip flash during group switching; no recurring idle mod wakeups absent an event; no unbounded queue growth; target under 50 MiB incremental idle manager/supervisor memory when manager UI closed, excluding browser and isolated dev tools. Set guest memory/fuel/time limits before running community code. Revise targets based on documented measurements, not silently loosen them.

## CI and build

Use Windows x64 build/test jobs for Rust and C++, portable schema/mock/security tests on suitable runners, pinned toolchain/dependencies, dependency/license and vulnerability checks, secret scanning, SBOM and artifact hashes. Require exact audited adapter identity for native live tests. Keep untrusted PR checks separate from signing/release credentials. Hardware-dependent live checks recorded separately when CI cannot run them. All temporary downloads/cache/test profiles remain in an approved workspace. Never commit large symbols, browser binaries, credentials or personal profiles.

The portable Rust workflow is defined in `.github/workflows/quality.yml`. It uses the pinned `rust-toolchain.toml` and root `Cargo.lock`, runs on Windows and Linux, and publishes unsigned development evidence without signing credentials. It verifies and publishes separate CycloneDX dependency inventories for the root workspace and the desktop manager's Tauri workspace. The SBOM gate fails when a tracked Cargo lockfile lacks a corresponding scan. See [Compatibility and performance evidence](compatibility-evidence.md) for the exact-build matrix, reproducible Windows test procedure and outstanding release gates. Portable CI is not native UI qualification.

Trusted same-repository private workflows may run on dedicated Windows and Linux runners; public repositories and fork pull requests retain GitHub-hosted execution. The Windows AppContainer profile-creation qualification uses a disposable GitHub-hosted runner by default. When GitHub capacity is unavailable, the private same-repository workflow may opt into the approved fresh-VM Avrea Windows runner via `CI_USE_AVREA=true`. No persistent self-hosted machine may run the full qualification. Verify actual provider job identity, operating system, complete denial/cleanup evidence and independent review before accepting the result; the same mandatory release gate and test assertions apply. Required check names are preserved. The additional provider-specific harness mode does not impersonate GitHub-hosted CI.

See [Private alpha packaging and acceptance](private-alpha-acceptance.md) for the separate unsigned installer evidence and candidate acceptance checklist.

### Portable runner fallback

For ordinary read-only portable validation on trusted same-repository private refs, the quota controller can enable `CI_USE_AVREA=true` for Windows and `CI_USE_SENGI=true` for Linux. The Windows fallback is Avrea Windows Server 2025; the Linux fallback is Sengi Ubuntu 24.04, or Avrea Ubuntu 24.04 when `CI_LINUX_FALLBACK=avrea`. A `blocked` value in `CI_WINDOWS_FALLBACK` or `CI_LINUX_FALLBACK` retains the corresponding dedicated local runner instead of requesting paid cloud capacity. When cloud fallback is disabled, the existing dedicated runner remains the default for trusted private portable validation. Public, fork, pull_request_target, release and tag jobs are not redirected to these cloud providers. The matrix identifiers, test commands, artifact names and required checks remain unchanged; the actual runner OS is recorded in job evidence. Preview installer packaging, signing, deployment and the separate disposable AppContainer qualification are not changed by this portable-routing policy.

## Public source readiness

Before changing repository visibility:

1. Confirm the rights to publish first-party source and project artwork, and preserve applicable third-party license notices.
2. Review Git history, issues, pull requests, Actions logs, and retained artifacts for information that requires private handling. Keep unsigned installer evidence in an access-controlled location.
3. Remove access to persistent private runners and revoke SDK credentials that public CI doesn't need. Enable private vulnerability reporting for public contributors.
4. Verify the exact SDK commit is reachable without credentials.

After changing visibility, test an anonymous recursive clone and verify that public checks run on GitHub-hosted runners. Source publication and signed installer distribution have separate acceptance criteria.

## Release channels

- Development: source-only or unsigned explicitly marked isolated experiments; no catalog trust.
- Alpha: signed first-party build, tested exact compatibility, recovery available; no daily-profile guarantee.
- Beta: constrained reviewed community catalog only after security gate.
- Stable: documented compatibility, lifecycle/recovery and security review, signed reproducible release, support process and user-facing known limitations.

Separate host, SDK, catalog schema and adapter versions; use semver for public interfaces. Publish release notes with features, fixes, performance, compatibility, known limitations and rollback procedure. No fake universal support, no forced browser downgrades. Before public distribution audit licenses/NOTICE for reused native dependencies, SDK and browser marks, distribution terms, signing custody, code signing reputation and privacy statement. Verify license obligations and branding clearance for each distribution. See [Licensing](../LICENSING.md) for the source terms.

## Definition of done

Tests relevant to change pass; evidence includes real live acceptance for native UI; docs and API spec updated; unsupported builds fail closed; privacy review and dependency changes recorded; rollback tested for release changes; PR reviewed; release is separate from merge and must be explicitly authorized.
