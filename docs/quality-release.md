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

Use Windows x64 build/test jobs for Rust and C++, portable schema/mock/security tests on suitable runners, pinned toolchain/dependencies, dependency/license and vulnerability checks, secret scanning, SBOM and artifact hashes. Require exact audited adapter identity for native live tests. Keep untrusted PR checks separate from release credentials. Record hardware-dependent live checks separately when CI cannot run them. All temporary downloads/cache/test profiles remain in an approved workspace. Never commit large symbols, browser binaries, credentials or personal profiles.

The portable Rust workflow is defined in `.github/workflows/quality.yml`. It uses the pinned `rust-toolchain.toml` and root `Cargo.lock`, runs on Windows and Linux, and publishes development evidence. It verifies and publishes separate CycloneDX dependency inventories for the root workspace and the desktop manager's Tauri workspace. The SBOM gate fails when a tracked Cargo lockfile lacks a corresponding scan. See [Compatibility and performance evidence](compatibility-evidence.md) for the exact-build matrix, reproducible Windows test procedure and outstanding release gates. Native UI qualification requires a live browser test.

Windows AppContainer qualification uses a disposable GitHub-hosted Windows runner by default. A trusted same-repository private run may use the approved fresh-VM Avrea runner via `CI_USE_AVREA=true` when `CI_WINDOWS_FALLBACK` allows it. Require a disposable VM and verify the actual provider job identity, operating system, complete denial and cleanup evidence, and independent review before accepting the result. The separate `fixture-dacl` job uses GitHub-hosted Windows for private runs. AppContainer qualification requires the full probe in `appcontainer`.

See [Private alpha packaging and acceptance](private-alpha-acceptance.md) for installer evidence and the candidate acceptance checklist.

### Runner selection

Portable validation uses standard GitHub-hosted Windows Server 2022 and Ubuntu 24.04 by default. Private repositories use the organization's included Actions allowance for these jobs.

For trusted same-repository private branches, `CI_USE_AVREA=true` opts Windows validation into Avrea Windows Server 2025. `CI_USE_SENGI=true` opts Linux validation into Sengi Ubuntu 24.04. With the Linux opt-in enabled, `CI_LINUX_FALLBACK=avrea` selects Avrea Ubuntu 24.04. Setting `CI_WINDOWS_FALLBACK=blocked` or `CI_LINUX_FALLBACK=blocked` selects the corresponding standard GitHub-hosted runner. Public, fork, `pull_request_target`, release, and tag events are ineligible for these portable provider overrides. Use these overrides only with approved capacity.

## Public source readiness

Before changing repository visibility:

1. Confirm the rights to publish first-party source and project artwork, and preserve applicable third-party license notices.
2. Review Git history, issues, pull requests, Actions logs, and retained artifacts for information that requires private handling. Keep private installer evidence in an access-controlled location.
3. Remove access to persistent private runners and revoke SDK credentials that public CI doesn't need. Enable private vulnerability reporting for public contributors.
4. Verify the exact SDK commit is reachable without credentials.

After changing visibility, test an anonymous recursive clone and verify that public checks run on GitHub-hosted runners. Use the Windows acceptance checklist before distributing an installer.

## Release channels

- Development: source builds or explicitly marked previews for isolated testing.
- Alpha: first-party build, tested exact compatibility, recovery available and isolated-profile use.
- Beta: constrained reviewed community catalog only after security gate.
- Stable: documented compatibility, lifecycle/recovery and security review, reproducible release, support process and user-facing known limitations.

Version the host, SDK, catalog schema and adapter separately and use semver for public interfaces. Publish release notes with features, fixes, performance, compatibility, known limitations and rollback steps. Before public distribution, review third-party licenses and notices, distribution terms, branding clearance and the privacy statement. See [Licensing](../LICENSING.md) for the source terms.

### Brave runtime automation

The stable runtime workflow checks the latest official Windows x64 Brave release at minutes 17 and 47 each hour. Completion of the scheduled Beta preflight also triggers a stable check. GitHub schedules can be delayed. Each check plans from the current official release and published runtime revisions. Automatic attempts for the same archive are limited to one per two-hour UTC window. A manual dry run bypasses that limit and can test a different runtime source. Select `force_revision` with `dry_run` to rebuild a Brave version that already has a published runtime.

The daily Beta preflight records separate results for verified compatibility, a required ABI mismatch, and unavailable or unverifiable symbols. It opens or updates the Beta tracking issue for a confirmed required ABI mismatch and closes it after a compatible check. Manual Beta and Nightly checks report results in Actions.

Runtime prereleases keep the v1 tag, `runtime.json`, and the three full runtime binaries. `runtime-compat.json` binds capabilities and the verified group-border status to the exact manifest SHA-256. A publication step can sign those compatibility bytes with a PKCS#8 PEM Ed25519 key from `BMS_RUNTIME_COMPAT_SIGNING_KEY`. The raw signature covers `BMW-RUNTIME-COMPAT-V1`, a zero byte, and the entire sidecar. `runtime-compat-v2.json` repeats that sidecar as schema 2 and adds `ui.theme` when both the built controller and adapter can exchange stack colors. Managers up to 0.3.0 refuse unknown capabilities in v1 and ignore the v2 file. A compact `runtime-delta.bin` may accompany the full assets when the previous runtime gives a smaller verified update.

## Distribution ownership

Publish manager setup executables, manager-only notices and checksums, and exact build provenance in [shop releases](https://github.com/BraveModworks/brave-mod-shop/releases). This repository owns the manager source, shared runtime, and release distribution. Release tags identify the exact source revision. Maintain the manager changelog in `apps/manager/CHANGELOG.md`. Keep manager releases independent of mod versions and do not bundle or preinstall mods. Use SemVer (major for breaking changes, minor for features, patch for compatible fixes); preview tags use `vMAJOR.MINOR.PATCH-sdk-preview.N`. Pre-1.0 minor releases may include explicitly documented breaking changes. Any manager update feed belongs to the shop and must preserve channel isolation and signed artifact verification.

Authors publish declarative `.bmsdev` packages, version-specific changelogs and checksums in their own repositories. The shop links to or indexes independently reviewed releases. It must not publish manager-and-mod archives or grant trust based on a GitHub release alone. Preserve the existing catalog verification, compatibility, security review and acceptance gates.

## Definition of done

Tests relevant to change pass; evidence includes real live acceptance for native UI; docs and API spec updated; unsupported builds fail closed; privacy review and dependency changes recorded; rollback tested for release changes; PR reviewed; release is separate from merge and must be explicitly authorized.
