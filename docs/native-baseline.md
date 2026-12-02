# Native compatibility foundation

Status: read-only development component and immutable Windows reference record.
The separate [adapter registry and lifecycle model](adapter-registry.md)
verifies signed test metadata, but no production registry, browser-process
integration, executable community mod support, daily-profile support or native
activation is enabled by this document.

## Immutable reference

The audited native reference is source revision
`e521897d7cd2e0ffa5c91de57f5743ad1162c13d`. The exact copied artifacts and
their SHA-256 values are recorded here so later qualification cannot silently
switch browser, launcher or module inputs:

| Artifact | SHA-256 |
| --- | --- |
| Preview launcher | `654A0BEE99520F6338601D2892BD826A31193CCF064EA43F9788DB45BD02E431` |
| Preview native module | `4ABBC6296445572E904FAA24191EC0F72B1E2CC9CA1E61FC1B2463420F08DC99` |
| Brave 158.1.100.59 x64 launcher | `95CE944A84A2502F8037F3FCD82C155B35E22EFF48153795EA8002D85F9D9A10` |
| Brave 158.1.100.59 `chrome.dll` | `137847B292FF14F2223C20E75FBE82C4C01489F0EBF2E99A9EBD2E8590941E0B` |

The Brave launcher carried a valid Brave Software Authenticode signature when
the reference was checked. The DLL identity is AMD64 / PE32+, with PDB
basename `chrome.dll.pdb`, CodeView GUID
`6949C5EB8447DE9A4C4C44205044422E`, age `1`, and size `338611792` bytes.
These values identify the reviewed files; they do not attest the bytes mapped
in a running process, all loaded dependencies, or native activation authority.

### Dependency and provenance boundary

The native reference was reviewed as a separately built, statically linked
development component. MinHook was checked at upstream v1.3.4 commit
`c3fcafdc10146beb5919319d0683e44e3c30d537`; the bundled license byte-matches
that upstream source and retains the required HDE attribution. This records
dependency provenance and attribution only. It does not grant broader release
rights, and it does not use a Windhawk runtime or require a Windhawk
installation.

## Historical native UI evidence

The isolated reference preview recorded Windows x64 native grouping, two tab
rows, native selection and close behavior, and collapse/restore/reorder
behavior. This historical development evidence is tied to the immutable
reference above; the current Rust diagnostic remains read-only and production
qualification is gated separately. Parallel row-policy, SDK,
toolbar and local visual work was excluded from this reference snapshot.

The current production gates remain separate: exact mapped-image and peer
verification, signed adapter trust, release provenance, clean activation and
native recovery, stock fallback, and independently reviewed live acceptance.
An unresolved native startup failure remains a failed/not-run qualification
case until reproduced evidence shows otherwise.

## Stock baseline and current qualification result

Three fresh-profile stock runs used the same pristine copied browser, a fresh
marked synthetic profile, three local pages initially ungrouped, a 10-second
ready-window warmup, and process samples at the start, five seconds and end of
the 10-second interval. Processes were counted only when their executable path
matched the exact copied browser. CPU is reported as a percentage of one
logical core; memory is the peak aggregate working set (WS) and private bytes.
The runs used Windows 11 Pro build 26300 x64 with Balanced power and ordinary
background load. The comparison machine was an i9-10900F with 20 logical
cores and approximately 32 GiB of memory; these details provide reproducible
capacity context without identifying a host.

| Trial | Interval | Owned processes | CPU | Peak WS | Peak private bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 (Alpha page) | 10.422 s | 9 | 0.000% | 484.43 MiB | 259.32 MiB |
| 2 (Beta page) | 10.444 s | 9 | 0.000% | 477.22 MiB | 271.43 MiB |
| 3 (Gamma page) | 10.440 s | 9 | 0.000% | 477.30 MiB | 274.20 MiB |
| Median | 10.440 s | 9 | 0.000% | 477.30 MiB | 271.43 MiB |

All three fresh launches showed a stock window. Each normal window-close
attempt required forced shutdown of only the owned processes. A preliminary
trial hit the 10-second close deadline and is excluded from the reported
samples. Existing [stock lifecycle](verified-stock-lifecycle.md) and [graceful
stock shutdown](graceful-stock-native-peer.md) evidence continues to define
the safe fallback and the distinction between natural and forced shutdown;
the verified supervisor `about:blank` natural-close run is a separate result.

The isolated modified launcher failed to activate on two attempts. A retry
with a standard window surfaced Windows error 126 (the specified module could
not be found) before the activation trace. The native DLL hash still matched;
process-local loading and the expected export check passed, and no policy
changes were made. A fresh native run and modified performance samples are
still required for qualification; production activation remains gated on
those results and the other independent trust and recovery checks.

## Run the diagnostic

Requires a Rust toolchain and the appropriate linker. From the workspace:

```sh
cargo test --workspace --locked
cargo run --locked -p bms-compatibility --bin bms-probe -- <path-to-chrome.dll>
```

Use an explicitly selected copied image for initial development; the tool opens it read-only, parses bounded PE metadata and hashes the entire file using RustCrypto SHA-256. No symbol download, browser launch, profile access, injection or changes to installed Brave. Windows holds a read-only sharing handle during inspection. The output includes only image metadata, never the complete PDB path or browsing data.

The recognition result can be exact-reference, changed-reference (same CodeView identity but different size/hash) or unknown. Malformed or unsupported files are refused. All outcomes explicitly disable activation; exit code 0 only means the read-only inspection completed. There is no executable mod loader or production trust anchor.

## Validation

On Windows x64 with Rust 1.100.0, all 22 synthetic identity tests passed, including malformed PE fields, overlapping mappings, truncated input and changed file content. Formatting and Clippy with warnings denied passed. The read-only CLI independently recognized the copied Brave reference above, matching the existing PE inspector and PowerShell SHA-256 result, and reported activation disabled. No live browser UI or adapter activation was tested in this phase.

## Extraction boundary

This is a Rust reimplementation of the existing read-only PE identity concept, not a copy of the native hook/launcher. The next steps are signed adapter identity and lifecycle contracts, then audited UI integration in an isolated preview. Keep the native tab-stacking model and current visual fixes intact until the baseline regression matrix is reproducible. Existing native bridge and third-party dependency provenance must be reviewed before code reuse. The new Rust dependency and its transitive licenses are also subject to public-release review.
