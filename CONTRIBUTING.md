# Contributing to BraveModworks

**Building a mod?** Start with the [SDK quickstart](https://bravemodworks-docs.rrmtools.uk/quickstart/). Use the SDK checkout or a matching CLI.

Thank you for helping build BraveModworks, an independent mod platform for Brave. The project is in developer preview, with Windows x64 as its first target. Contributions should make customization safer, more reliable, accessible and performant.

Read the [architecture](docs/architecture.md), [roadmap](docs/roadmap.md), [security design](docs/security.md) and [quality and release plan](docs/quality-release.md) before proposing a substantial change. Draft contracts and prototypes are not production guarantees.

## Community and licensing

- Follow the [Code of Conduct](CODE_OF_CONDUCT.md) in issues, reviews and other project spaces.
- For help and bug triage, see [Support](SUPPORT.md). For vulnerabilities, follow [Security](SECURITY.md) instead of opening a public issue.
- See [Licensing](LICENSING.md) for the Apache-2.0 core and the terms for SDK components. Submit original contributions under the license of the component you are changing.
- Submit only material you have the right to contribute. Preserve upstream copyright and license notices; identify reused code, assets and dependencies with their provenance and license. Do not copy proprietary browser code, assets or confidential materials.

## Before starting

1. Search open and closed issues and pull requests for duplicates or overlapping work. Coordinate on the issue before starting a large feature, cross-cutting refactor, native bridge change or public API proposal.
2. Describe the problem, desired behavior, scope, acceptance criteria, affected platforms, security implications and compatibility risks. Use synthetic examples.
3. Agree on design tradeoffs for new capabilities, permissions, breaking changes or dependencies before implementing them.
4. Keep unrelated changes in separate pull requests. Prefer a small reviewable change over a large speculative rewrite.

## Development setup

Use Git, the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml), and the committed dependency lockfile. A Windows x64 environment is required for native Windows integration and real-browser acceptance; portable tests also run on Linux. Native work may require MSVC and the Windows SDK as documented by the relevant component. Use a disposable test profile and a separate development workspace, not an everyday browser profile.

Create a branch from the current target branch (normally `main`):

```sh
git fetch origin
git switch -c feat/example origin/main
git submodule update --init -- sdk
cargo build --workspace --locked
```

Refresh remote refs and review overlapping open PRs before editing and again before publishing. Never overwrite another contributor's work, force-push shared branches, or discard unrelated working-tree changes. If a PR depends on another unmerged PR, explain that dependency and target its branch deliberately; retarget or integrate against main when appropriate.

Submit SDK changes to the standalone SDK repository. Update core's submodule in a separate reviewed PR using the [SDK dependency workflow](docs/sdk-upstream.md).

## Branches, commits and pull requests

Use conventional, descriptive branch names and commit/PR titles. For example, `fix/tab-layout` and `fix(tabs): preserve focus when switching groups`.

| Type | Purpose |
| --- | --- |
| `feat` | New behavior or capability |
| `fix` | Bug or regression fix |
| `perf` | Measured performance improvement |
| `refactor` | Internal restructuring without intended behavior change |
| `docs` | Documentation |
| `test` | Tests and fixtures |
| `build`, `ci` | Build tooling and automation |
| `chore`, `revert` | Maintenance or a deliberate revert |

- Use the appropriate existing label (for example, enhancement, bug, documentation or ci) or coordinate with maintainers on a new type label.
- Make focused commits with an imperative summary. Do not commit generated build outputs, browser binaries, private logs, credentials, caches, personal profiles or large debugging symbols.
- Open a draft PR for work that is not ready for review. Link the relevant issue, use the PR template, describe the behavior and rationale, and include actual validation and known limitations.
- Keep the target branch current and resolve conflicts carefully. Address review feedback, resolve discussions, and rerun affected checks after changes.
- Submit changes via PRs; do not push directly to protected main or bypass checks. Maintainers decide when a PR may merge. Review, passing CI and a merge do not authorize a release.

## Engineering standards

- Follow existing component structure and style. Keep platform-specific code behind explicit boundaries; prefer typed errors, bounded resources, deterministic behavior and straightforward interfaces.
- Use Rust formatting and Clippy; keep C++ native changes narrowly scoped, warning-clean and explicit about ABI, lifetime, thread ownership and error handling. Justify unsafe code and document the invariants that make it sound.
- Treat external input as untrusted. Validate manifests, paths, IPC messages, package sizes, capability requests and version ranges. Test malformed inputs, failure paths and recovery, not only successful cases.
- Keep dependencies minimal; justify new dependencies, pin versions where appropriate, update lockfiles intentionally, and document relevant advisories, license and provenance findings.
- Do not introduce unnecessary services, polling, background processes, blocking UI-thread operations, unbounded queues or hidden persistent storage.
- UI changes must preserve keyboard navigation, focus, screen-reader labels, adequate contrast, DPI scaling and stock window controls. Update all affected existing translations together; follow the [localization convention](docs/localization.md).
- Update public contracts, schemas, examples, migration guidance and compatibility documentation when behavior changes. New APIs require versioning, misuse tests, a documented capability boundary and a mock implementation.
- Contributors are responsible for understanding and validating all submitted changes, including generated code. Never submit unreviewed generated output or feed private profiles, credentials or proprietary source into external tools.

## Native browser safety

Native integration is a first-party, security-sensitive boundary. See [Compatibility](docs/compatibility.md), [Native baseline](docs/native-baseline.md) and [Compatibility evidence](docs/compatibility-evidence.md).

- Keep official Brave binaries, updater, sandbox, and OS/browser protections intact. Do not require users to disable protections or downgrade their browser.
- Match the exact audited adapter identity and browser build before activating native functionality; reject unsupported or ambiguous configurations. Fail closed and preserve a usable stock-browser path.
- Do not introduce arbitrary third-party native modules or unreviewed native hooks. Native bridge, IPC, signing, trust and isolation changes need explicit security review, negative tests and relevant exact-build evidence.
- Test live browser behavior using disposable synthetic profiles and data. Verify graceful disable, recovery, stock fallback, clean shutdown and update behavior as applicable. Never test with a user's real profile or claim daily-profile safety based on CI alone.
- Compare performance against the same stock build, hardware and synthetic scenario. Report sample count, median and P95 where relevant; do not silently relax budgets or claim improvements without measurements.

## Community mods and catalog

Read the [SDK author guides](https://bravemodworks-docs.rrmtools.uk/) and the [marketplace plan](docs/marketplace.md).

- Develop community mods in independent source repositories. The intended distribution model is discovery of verified release packages and installation only after explicit user action; trusted installation remains release-gated. Mods are not bundled, silently installed or preinstalled with the shop.
- Use documented, granted capabilities and supported declarative interfaces. Request the minimum permissions required, handle denials safely, and disclose compatibility and conflicts.
- Do not bypass the capability broker, package verification, isolation or revocation checks, load arbitrary native code, or collect browsing data, credentials or clipboard contents outside authorized scope.
- A future catalog submission must include source, license, manifest, immutable release reference, package hash, reproducible build instructions, declared permissions, test evidence, and release notes. Obfuscated or undeclared code and dependencies are not accepted.
- Catalog acceptance, package signing and publication require the corresponding review and readiness gates; successful offline SDK tests do not establish production trust.

## Tests and validation

Run the relevant local checks before requesting review. The portable quality workflow in [.github/workflows/quality.yml](.github/workflows/quality.yml) runs the pinned toolchain on Windows and Linux:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test --manifest-path sdk/Cargo.toml --workspace --all-targets --locked
cargo build --workspace --release --locked
```

For dependency, secret, SBOM and compatibility checks, follow the [quality plan](docs/quality-release.md). Add regression tests for fixes and tests for new behavior, including denied permissions, malformed input and failure recovery when relevant. For native changes, attach redacted exact-build and real-browser acceptance evidence, including the test setup and limitations. UI changes should include sanitized before/after evidence when helpful.

Report commands actually run and their results, plus skipped checks and why. Never mark a check passed that was not run. Documentation-only changes should verify links and rendered Markdown; code tests are required when executable behavior changes. Required hosted checks still apply.

## Privacy and security

Use synthetic test data. Do not include personal browsing history, profile paths, real clipboard contents, cookies, credentials, private source, access tokens, raw memory dumps or confidential infrastructure information in commits, logs, screenshots, issues or PRs. Redact and minimize evidence; report suspected vulnerabilities privately per [SECURITY.md](SECURITY.md).

Changes that process data must document what is accessed, why, for how long, and how consent, least privilege and deletion or recovery are handled. Do not add hidden telemetry, tracking or data transfer. CI for untrusted contributions must not receive signing keys or publishing credentials.

## Review and release

A change is ready for merge when its scope is clear, relevant tests and required checks pass, review feedback is resolved, compatibility and security implications are documented, and any remaining limitations are explicit. Security-sensitive changes require appropriate maintainer review and acceptance evidence.

Maintain separately versioned public interfaces and compatibility contracts; follow existing versioning and release-note conventions. Document breaking changes, migration and rollback. Do not create release tags, publish artifacts, sign packages, change visibility, or claim production readiness without maintainer authorization and the applicable release gates.

Thank you for keeping the project safe, maintainable and useful.
