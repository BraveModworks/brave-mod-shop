# Compatibility and performance evidence

This is a qualification procedure, not a list of supported builds. Passing portable tests, producing a diagnostic binary or recognizing an exact reference does not authorize activation. No real browser execution occurs in the portable CI workflow.

## Compatibility matrix

| Target | Identity evidence | Native UI | Recovery | Activation eligibility |
| --- | --- | --- | --- | --- |
| Windows x64 Brave 158.1.100.59 | Read-only reference recognition; see [native baseline](native-baseline.md) | Not requalified | Simulated only | Disabled |
| Changed image with reference CodeView identity | Synthetic rejection regression | Not applicable | Stock fallback required; live not tested | Disabled |
| Unknown build or malformed image | Synthetic rejection regression | Not applicable | Stock fallback required; live not tested | Disabled |
| Linux CI runner | Portable Rust tests only | Not supported | Not applicable | Disabled |

Record each new qualification against the actual source revision, exact executable and mapped-image identity, signed adapter ID/version, operating system/architecture and isolated test fixture. An unknown, expired, revoked, mismatched or otherwise unauthenticated identity must never be activated. Only independently reviewed live evidence can move a build into an eligible state; even then it needs the runtime trust gates.

## Repeatable Windows live procedure (pending native integration)

1. Use an isolated disposable Brave test profile, synthetic local pages, a pinned browser image, and the same hardware, OS build, display settings and power mode for stock and modified runs. Never use a personal browser profile or disable browser security features.
2. Establish the stock baseline first. Record exact browser/adapter identities and source revision. Start each measured run from the same fixture and initial state. Randomize or alternate stock/mod run order to reduce warm-up and thermal bias.
3. Verify browser ownership of navigation, native grouping, drag/drop, moving tabs out of a group, tab switching, close/minimize/maximize, focus, keyboard accessibility, DPI changes and multi-window behavior. Record both expected and actual results; keep screenshots or traces limited to synthetic fixture data.
4. Exercise unsupported/modified builds, invalid/expired/revoked metadata, failed startup, crash recovery, safe mode and clean stop/disable. Confirm no unsupported activation, stock UI restoration and preservation of the synthetic profile. Repeat each case at least three times from a clean fixture; report every failure.
5. Measure event latency, full-strip flashes, idle wakeups, queue depth and incremental manager/supervisor memory. Collect at least 30 comparable event samples per condition after a documented warm-up, and at least three equal-duration idle runs per condition. Report sample counts, median, P95 (nearest-rank), maximum, units and the sampling method; for counts report totals and observation duration. Record hardware and instrumentation overhead, and compare against the provisional [performance budgets](quality-release.md). A missing measurement is not a pass.
6. Store sanitized evidence and record pass/fail/not-run for every case. Review exact identities, recovery and the privacy/security gates independently before any native release. Keep the stock fallback available when qualification is incomplete.

### Brave release qualification intake

The **Brave release qualification intake** workflow checks the official stable
release daily and on demand. It checks GitHub's verification of the upstream
release tag, records the Windows x64 build, source commit and SHA-256 of the
upstream Windows archive, and publishes a JSON report in the run artifacts.
The check uses public release metadata and requires no project-managed signing
keys.

Run the same check locally with an authenticated GitHub CLI:

```sh
python3 -B tools/check-brave-release-qualification.py
```

For each new build, the report starts at `qualification-required`. Record
the full live evidence in `native/qualification/windows-x64/<build>.json`
after a Windows test run. Include the official GitHub release ID, tagged source
commit, and verified archive digest as `browser.upstream_release_id`,
`browser.upstream_source_revision`, and `browser.upstream_archive_sha256`.
Also record the exact browser image and adapter digests. The intake checks that
the evidence matches this release and that all recorded checks pass, including
clean stop and stock restoration. Every report has `activation_authorized: false`.

The declarative SDK bundle can be reused across releases when the SDK contract
is unchanged. Each new Brave image still needs its own qualified host adapter
and independently verified Windows evidence.

### Automated tab-group smoke test

Run `tools/measure-tab-group-compatibility.ps1` from an interactive Windows x64
Hyper-V guest with its network disconnected. Stage a reviewed automated
tab-group preview fixture on a guest-local drive. It needs the preview launcher,
module, matching Brave application files and the three synthetic pages. Use a
fresh fixture directory without a profile. Obtain the expected SHA-256 values
for the launcher, module, Brave executable and `chrome.dll` from the trusted
fixture build and the package digest from the immutable release.

```powershell
& .\tools\measure-tab-group-compatibility.ps1 -FixtureRoot $fixture -Package $bundle `
    -PackageSha256 $bundleHash -LauncherSha256 $launcherHash -AdapterSha256 $adapterHash `
    -BraveSha256 $braveHash -ChromeSha256 $chromeHash -BraveBuild $build
```

The legacy mode checks that the module embeds the exact declarative bundle.
For a runtime-selected fixture, additionally supply `-RuntimeSupervisor`
and `-SupervisorSha256` with the independently reviewed supervisor executable
and its SHA-256 digest. This mode refuses an adapter containing the package
bytes and transfers the exact package through the authenticated isolated
controller. It requires verified retirement and a drained owned job. Both
modes start the fixture with a fresh profile and wait for nine ordered
observations from the live browser. The observations cover the second row, count badge, collapse,
remembered selection, drag and transfer behavior, and stock restoration. The
motion result reports either a completed animation or that the fixture respected
the Windows motion preference. The JSON report binds the observations to the
browser, module and package hashes.
An identity mismatch, launcher failure or timeout fails the smoke test.

Run this using an operator-prepared fixture and independently obtained hashes.
The smoke result covers the isolated development fixture. The full qualification
procedure above still covers unsupported builds, crash and recovery, performance,
and release acceptance.

### Machine-readable evidence validation

On Windows, run `py -3 -B tools/validate-live-evidence.py path/to/sanitized-record.json --require-live`. The tool accepts schema version 1 and the following fields (see the explicitly synthetic fixture in `tools/test_quality_evidence.py` for the exact structure):

- `evidence_kind` (`live` or `synthetic`), `source_revision`, `browser` (exact PE identity, measured SHA-256 of the actual mapped backing file, separate mapped-image attestation reference, adapter version/hash and independent trust evidence reference), and `environment` (OS, non-identifying hardware, display, power mode, fixture, warmup and method). The backing-file digest must match the audited image; a raw in-memory PE digest is not interchangeable with a file hash because of relocation and mapping. The attestation itself needs separate verification.
- `stock` and `modified`: `event_latency_ms` samples, `full_strip_flashes`, `flash_observed_events`, and `idle_runs` with `duration_s`, `manager_supervisor_mib`, `mod_wakeups`, `queue_start`, `queue_end` and `queue_peak`. Use equal sample counts and equal idle durations; capture only attributable mod wakeups. Collect `modified_broker_ms` separately from native rendering.
- `regressions`: all named cases listed in the validator, each with at least three `pass`, `fail` or `not-run` results. Preserve the sanitized expected/observed detail and evidence separately for review.

The validator reports nearest-rank P95 and median/max, checks provisional limits including peak-to-peak incremental idle memory, rejects incomplete and inconsistent observations and returns nonzero for failed gates. It cannot attest that input is real, prove queue boundedness, or approve activation; synthetic records are explicitly rejected in live mode and all reports state `activation_authorized: false`.

## Evidence record template

| Field | Required value |
| --- | --- |
| Source commit, date, OS/architecture | Exact values |
| Browser version, PE identity, SHA-256 | Exact values; mapped-image verification separately |
| Adapter version, signature/trust state | Exact values; no signing secrets |
| Hardware/display/power mode, fixture | Non-identifying reproducibility details |
| Stock and modified measurements | Sample count, median, P95, max, units, duration, method |
| Regression and recovery results | Case, expected, observed, repetitions, pass/fail/not-run |
| Evidence references and reviewer | Sanitized artifacts, review result, unresolved blockers |

## CI evidence boundary

The portable workflow runs locked Rust formatting, linting, tests and development builds on Windows and Linux. It records toolchain and revision, lockfile hash, a resolved package/license inventory and the SHA-256 of every expected workspace development binary. A separate Ubuntu job runs checksum-pinned cargo-deny for dependency advisories, license allowlisting and dependency sources; Gitleaks scans reachable Git history with redacted output; Syft generates a CycloneDX JSON SBOM from Cargo.lock, checked against the locked registry dependency set. The SBOM covers the source dependency graph, not a full inventory of native or distributed binaries. The policy allowlists permissive dependency licenses and excludes unpublished workspace crates from the license check; it does not grant distribution rights or replace a human licensing review. Scanner binaries are pinned, while the advisory database is refreshed so new findings can fail CI. No signing credentials are used. Signed release provenance, stock-versus-mod measurements and native recovery qualification remain open gates.
