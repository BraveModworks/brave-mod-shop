# Graceful stock shutdown and native protocol interoperability

Development-only, Windows x64. This increment does not load native code
into Brave, install a mod, change its installation, use a daily profile,
or expose browser data.

## Windowed stock shutdown

The coordinator launches a fixed about:blank stock window with a fresh
disposable profile and background mode disabled. It verifies the expected
launcher and DLL identities and retains the owned Windows job and root
process handle. Before requesting a normal close, it verifies the loaded
module's reported path/file identity again. Only a single visible, unowned
Chromium-class window belonging to the live owned root is eligible. No
window titles are read. Missing or multiple eligible windows are refused.
The controller rechecks ownership and thread identity immediately before
posting WM_CLOSE. Window handles can be recycled; these checks are not a
security sandbox against hostile desktop software.

Completion waits for both the root exit and an empty private job.
Timeouts remain distinct from natural exit and can use the existing
bounded forced fallback. Neither path clears a native recovery latch.

With an independently verified copied browser and reference DLL:

```powershell
cargo run -p bms-supervisor --example windowed_stock_smoke --locked -- <copied-brave.exe> <reference-chrome.dll> <fresh-disposable-workspace> <trusted-launcher-sha256>
```

Live Windows x64 acceptance: copied Brave 158.1.100.59 with valid
Brave Software launcher Authenticode signature verified externally.
Expected launcher digest and DLL identity matched. The owned window
received a normal close request. Root exited naturally with code 0;
the job drained to zero without force, and the synthetic recovery
latch remained armed. Earlier headless completion timeout is not fixed.

## Standalone native protocol fixture

The first-party C++ fixture in native/bridge-control/peer_smoke.cpp
uses Windows CNG HMAC-SHA256 and binary stdin/stdout for the existing
64-byte control protocol. It accepts only the ordered Ready/Ping/Pong/
Stop/Stopped exchange, validates tag, session, direction and sequence,
and exits on invalid input. It performs no browser actions.

The Rust harness requires an independently supplied trusted fixture
digest, pins the executable, launches a direct child with private
pipes and minimal environment, and checks the actual child's reported
image path and file identity before providing fresh session material.
Keys are not logged, persisted or passed in arguments. The C++ fixture
clears its key buffer at destruction. The parent bounds waits and
attempts to terminate only its direct fixture child on failure.

From an x64 MSVC Developer Command Prompt, route build files and temp
files to an approved workspace:

```cmd
cl /nologo /std:c++17 /W4 /WX /O2 /MT /EHsc /Fo"<scratch>\peer_smoke.obj" /Fe"<scratch>\bms-native-peer-smoke.exe" native\bridge-control\peer_smoke.cpp bcrypt.lib
```

Independently obtain and verify the expected fixture hash from the
trusted build, then run:

```powershell
cargo run -p bms-supervisor --example native_peer_smoke --locked -- <absolute-fixture-path> <trusted-fixture-sha256>
```

Verified with MSVC warnings denied and Rust on Windows x64: normal
cross-language authenticated exchange, wrong executable digest refusal,
corrupted tag refusal, replay refusal. All 105 workspace tests, formatting
and Clippy with warnings denied passed.

This is standalone helper interoperability, not production IPC or
in-browser adapter authentication. It assumes a reviewed direct child
without descendants in a trusted build directory. The file/path check
does not attest actual mapped bytes or dependencies. The HMAC comparison
and full implementation need independent review. Production trust and
key provisioning, native loading, guest execution and real browser
integration remain gated.

## Next integration

Establish a trusted first-party adapter build and provenance, actual
mapped-image and peer verification, and production transport/trust
provisioning before isolated tab-stacking integration. The fixture
does not grant activation authorization.
