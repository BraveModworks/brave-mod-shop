# Runtime-selected tab policies (development host)

The SDK is the source of truth for declarative row placement and tab-group
decisions. A first-party adapter translates native observations into the SDK
model and applies the returned intents. A mod does not need its own browser
hooks, native renderer or executable module.

The separate [regular-profile development candidate](regular-profile-preview.md)
reuses this package and SDK runtime without claiming ordinary-profile acceptance.

## Package and browser compatibility

An author supplies a normal SDK package with the declared `ui.layout.tabs`,
`ui.layout.rows` and/or `ui.tab-groups` capabilities and an exclusive
`tab-strip` slot. The package's SDK/schema compatibility is independent of
the browser-specific adapter artifact. Updating a qualified adapter need not
change a compatible package or its approval digest.

This development interface does not approve any new browser build. Match
the exact browser image and adapter to the trusted registry, independently
qualify the new build and fall back to stock when unsupported. Do not change
the official browser updater. See [browser compatibility](compatibility.md)
and [adapter registry](adapter-registry.md).

## Host planning boundary

The trusted controller admits the exact verified package bytes and approval
digest for one non-private profile, window and target generation with an
exclusive slot. It obtains these values from verified local state, not from
the mod or the native peer. The package must have a valid tab-group policy.

- `bms_broker::native_tab_group_runtime::TabGroupRuntime` evaluates typed
  group events with fresh revisions and increasing callback sequences.
  Native callbacks and application remain the adapter's responsibility.
- `bms_native_layout::tab_session::TabSession` evaluates row geometry and
  group events from that same admitted package. It does not embed a mod
  or select behavior by package identity. Retirement disables both.
- `bms_supervisor::TabGroupBridge` processes authenticated fixed-size
  group captures and returns the SDK's decision over the private bridge
  protocol. The controller must establish peer identity and session keys
  independently. No arbitrary command or guest endpoint is exposed.

The adapter must capture the native model on its owning UI thread,
translate opaque strip-local IDs and hit targets, and revalidate the
current model, lifetime, grant and user gesture immediately before
applying a result. A failed, stale, malformed or unsupported observation
must never authorize a native mutation. On retirement or transport
failure restore stock presentation and retain completed user-directed
group membership changes. If restoration cannot be verified, stop the
owned isolated preview and retain the recovery latch.

The v1 tab-group capture has 128 bounded tab and group positions. The v2
multi-window runtime ABI (`native/layout-abi/bms_runtime_tab_v2.h`,
`bms_supervised_regular_tab_v2`) expands each window's capture (`FrameV2`) and
row observation (`PolicyObservationV2`) to 512 tabs and 255 groups across up
to 32 concurrent regular windows, and carries an optional authenticated
`max_stack_members` override (`2–512`) resolved from the package's declared
`maxMembersSetting`. Neither capture contains URLs, page contents, native
addresses, titles, profile paths or credentials. The existing build-embedded
synthetic row preview is a separate qualification fixture, not the package
selection model for released mods.

## Validation

From the repository root with its pinned SDK checked out:

```sh
cargo test --locked -p bms-broker -p bms-native-layout -p bms-supervisor
```

The tests exercise package-selected row placement, dwell, drag feedback,
reorder, group transfer, removal, collapse, remembered selection, ungroup,
badge decisions, motion preferences, scope, digest and revocation. They
admit identical package bytes into independent synthetic adapter sessions
and check that another package can select a different policy. Authenticated
capture/decision tests cover malformed models, direction, replay and
tampering.

These tests do not start Brave or demonstrate live compatibility. The mod
contract and public SDK package format are unchanged.

## Opt-in Windows qualification

The `runtime-tab-preview` feature exports the development ABIs in
`native/layout-abi/bms_runtime_tab_v1.h` and
`native/layout-abi/bms_runtime_tab_v2.h`. A trusted adapter admits a
runtime-selected, digest-checked package once on its owning UI thread,
uses that session for row and group decisions, and retires it permanently
on disable or malformed group captures. The adapter must independently
verify native restoration. No package is compiled into this mode.

The supervisor's `isolated-tab-preview` feature implements an owned
disposable-fixture controller, local authenticated pipe, peer image
measurements, signed launcher/supervisor binding, bounded package transfer,
and recovery latch. The qualification executable is separate from the
desktop manager and release builds:

```sh
cargo build --locked --release -p bms-supervisor --features isolated-tab-preview --example runtime_tab_qualification
cargo build --locked --release -p bms-native-layout --features runtime-tab-preview
cargo test --locked -p bms-supervisor --features isolated-tab-preview
cargo test --locked -p bms-native-layout --features runtime-tab-preview
```

A clean Windows x64 guest needs the Microsoft Visual C++ x64 runtime if the
qualification controller imports it. Provision the runtime from verified
Microsoft media before starting the offline configuration. Windows reports
a missing DLL as process exit code 0xC0000135 before the controller can
write a browser trace.

In an interactive offline Windows x64 guest, use
`tools/measure-tab-group-compatibility.ps1` with its exact browser,
launcher, adapter and package pins, plus `-RuntimeSupervisor` and
`-SupervisorSha256`. Use a fresh fixture with reviewed synthetic pages
and a separately reviewed adapter and supervisor. The script refuses an
adapter containing the package in runtime mode and requires all nine
ordered observations and authenticated restoration with the owned job
drained.

If Windows reports a busy module snapshot, the supervisor repeats the
full image measurement within the original deadline. Each successful
measurement requires matching before and after snapshots. A missing,
different or unreadable image still refuses activation.

The qualification executable creates a short-lived test registry
from explicitly reviewed pins. It does not provision release trust.

### Operator-controlled isolated session

The supervisor also supports a separately built interactive fixture without
the automated acceptance driver. The independently signed adapter entry must
set `supervised_preview.interactive` to true. A binding without this field
authorizes only the automated qualification mode. Both modes retain the
same exact-image attestation, package digest, disposable-profile, and
authenticated restoration requirements.

The trusted host uses `RuntimeTabPreview::run_interactive_with_guard` with
a one-shot `InteractivePreviewControl`. It can observe the control state and
request Stop from another thread. Cancellation before activation prevents
the grant from becoming active. After activation, a Stop request follows the
authenticated restoration path. Stopped means restoration and owned job
drain succeeded; a failed check leaves recovery latched and reports Faulted.
The host reserves time for restoration before the signed or monotonic
deadline. It never extends the package lease. The scoped readiness trace
reports an observation from the attested fixture, not an authorization
source. Missing, retired or automated-fixture observations refuse the
interactive session.

For manual qualification, build a reviewed interactive adapter against the
exact example executable and use the same ten independently reviewed
arguments as the automated example, followed by `--interactive`. Run in an
offline disposable Windows guest with a real operator console; press Enter
to request Stop. A normal browser profile is never eligible. The example
uses only short-lived fixture signing material and has a 180-second upper
bound. The catalog counterpart,
`IsolatedPreviewLease::run_interactive_tab_preview`, holds the verified
installed-package lease and rechecks it throughout the operation.

Interactive controller tests exercise one-shot ownership, cancellation,
stop state and scope observation rejection. They do not replace manual
physical input, DPI, cross-window or restoration acceptance on each
interactive adapter build.

The isolated catalog store can lease exact installed bytes after a
separate activation confirmation and a fresh authenticated catalog
selection. On Windows, the opt-in `bms-catalog-trust/isolated-tab-preview`
feature connects that lease to the isolated qualification controller through
`IsolatedPreviewLease::verify_runtime_tab_preview`. The controller receives
the package bytes, digest and expiry from the verified lease, not from a
second caller-supplied selection. The lease remains held until shutdown;
its local trust checkpoint and package bytes are revalidated at lifecycle
transitions and while the pipe or observation loop is pending. Expiry or a
failed guard retires the owned session. If the Windows clock is set back, the
lease goes on with the monotonic clock and gains no time. A failed drain
is an error and does not clear recovery.

For an offline, operator-prepared qualification fixture:

```sh
cargo run --locked -p bms-catalog-trust --features isolated-tab-preview --example catalog_runtime_tab_qualification -- <trusted-config.json> <offline-mirror.json> --approve-exact-preview
```

The trusted configuration names the dedicated existing test install store,
independently obtained catalog root, reviewed fixture directory and Brave
version, executable and launcher SHA-256 pins, signed registry payload and
signature, independently pinned registry public key, recovery-state
directory, and the exact separately confirmed catalog selection. The
optional first-time state initialization is explicit; it does not reset
existing recovery state. The offline mirror supplies metadata and package
bytes, not signing authority. No remote revocation polling is performed
during this offline lease: known authenticated revocations and the signed
expiry are enforced locally.

This example remains a qualification caller, not an installer or desktop
enable command. A lease is not native activation authority. Connecting the
desktop install/enable lifecycle to a qualified controller, production
trust provisioning and qualification of multiple exact browser builds
remain release gates. Ordinary profiles and unsupported builds must not
be modified.
