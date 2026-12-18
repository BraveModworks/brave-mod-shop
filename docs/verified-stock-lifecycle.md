# Verified stock lifecycle

This Windows x64 development-only path verifies identity evidence on the
copied stock reference browser. It does not load an adapter, inspect page
data or modify the browser installation.

## Identity boundary

The trusted caller supplies the expected launcher SHA-256 and the exact
browser DLL identity from an independently trusted source. The verifier
rejects redirects in the supplied local directory, requires the expected
brave.exe and version-directory chrome.dll layout, and holds read-only
file handles that deny ordinary concurrent write/delete sharing.
It checks the launcher digest and complete DLL PE/CodeView/size/digest
identity. Windows volume/file-index evidence and canonical paths bind
subsequent observations to the pinned files.

The stock controller creates its root in a private kill-on-close job,
suspended until kernel job membership and the reported executable path
have been checked. The checked session also compares the root's reported
file identity with the pinned launcher. A bounded, read-only module
snapshot of that live owned root locates chrome.dll and compares its
reported path/file identity with the pinned DLL. Transient loader-startup
errors may be retried within the caller's deadline; missing, ambiguous or
mismatched evidence is not accepted.

These are file and OS-reported image-path observations, not attestation of
the actual mapped bytes, all loaded dependencies, publisher trust or peer
identity. The directory is trusted; this is not protection against a
privileged or same-user attacker modifying the process or filesystem.
The verifier does not perform Authenticode itself.

## Lifecycle

The coordinator's explicit stock launch borrows the coordinator for the
checked session lifetime. It cannot launch from a prepared or active
simulated modified session, never clears an armed native recovery latch,
and uses a fresh disposable profile. The fixed modes either observe an
about:blank stock session or request headless DOM completion. There are no
user-supplied browser flags, debugging endpoints or native activation.

Natural exit requires both the root handle to signal and the job to have
no active processes. A bounded completion wait can explicitly fall back
to forced termination of only the owned job. The result distinguishes
natural exit from forced shutdown and records the root exit status and
job count observed before the fallback. A forced result is never reported
as graceful completion.

The normal-profile stock fallback has a separate lifecycle, described in
[Persistent host lifecycle](host-lifecycle.md#stock-only-process-ownership).
It never uses this terminating job or exposes a native activation grant.

## Validation

Run the locked workspace tests, formatting and Clippy. The added synthetic
tests cover a wrong launcher hash, another file with identical contents,
write sharing refusal, natural child completion and timeout cleanup.
For the copied reference browser, verify its publisher signature and
launcher hash independently before running:

```powershell
cargo run -p bms-supervisor --example verified_stock_smoke --locked -- <copied-brave.exe> <reference-chrome.dll> <fresh-disposable-workspace> <trusted-launcher-sha256>
```

The smoke example uses a synthetic recovery state and verifies that stock
launch and shutdown do not clear it. It reports whether automatic headless
completion was natural or required forced fallback. Test profiles are
retained for explicit task-scoped cleanup.

Windows x64 validation: 105 workspace tests passed, with three internal
child fixtures intentionally ignored by the ordinary harness. Formatting
and Clippy with warnings denied passed. For the copied Brave 158.1.100.59
reference, the launcher had a valid Brave Software Authenticode signature,
and the launcher digest and DLL identity matched. The owned root reported
the pinned chrome.dll path/file identity; its two owned processes drained
to zero on explicit stop. The headless completion probe timed out with
the root still running and seven owned processes; the forced fallback
drained all seven to zero. The recovery latch remained armed.
Graceful headless completion is therefore not verified. Subsequent
[windowed stock validation](graceful-stock-native-peer.md) established
natural shutdown for a single isolated about:blank window.

## Remaining gates

Actual mapped-image attestation, production native-peer provisioning,
broader browser shutdown acceptance and production trust provisioning
remain separate gates. No native module or personal browser profile is
activated by this implementation.
