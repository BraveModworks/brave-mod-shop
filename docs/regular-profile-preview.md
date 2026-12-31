# Regular-profile SDK development candidate

The separately compiled Windows x64 `regular-profile-preview` feature
adds a native runtime path for the installed official Brave and its normal
profile. The desktop manager can opt into this development mode using its
separate `regular-profile-dev` feature and reviewed first-party build assets.
It is not enabled by default or approved for marketplace use. It is a
review candidate, not qualified everyday use.

The trusted host must independently pin the installed executable, exact
browser image, first-party launcher, adapter and supervisor. The package
is the same declarative SDK bundle. A signed registry binding must
explicitly select both `interactive: true` and `regular_profile: true`.
Neither a disposable binding nor a community package grants this mode.
The development console creates local ephemeral metadata; no production
signing infrastructure is required.

## Import a mod in the development manager

The mod remains a declarative `.bmsdev` bundle; it contains no native
module, launcher, or browser executable. The manager owns the shared runtime.
For a manager build with embedded first-party assets, import the bundle from
**Installed > Import**. Use the switches in the list or detail view to stage changes.
The SDK has one exclusive tab-strip slot. Choosing a replacement stages the
old layout off and the new layout on. Review both in the pending bar, then
choose **Discard** or **Restart Brave to apply**. Staging is local to the
open manager. A changed package, store revision or session invalidates the plan.
The manager asks for restart consent in its Rust-owned prompt, bound to the exact package
digest, version, capabilities, and current session generation. Cancel leaves
the browser alone. Confirm checks the supported installed build, stops any
active native session with authenticated restoration, requests normal
closure of the verified Brave executable's windows, waits for browser and
runtime processes to exit, stages the reviewed runtime, and launches the
approved policy. Switching between compatible imported native policies uses
the same restart flow. Applying an off-only selection requests authenticated Stop. If an exact runtime
is available and restart is approved, stock Brave reopens if it was open. The manager reports active status
only after observing the authenticated native session. Save work before
confirming; browser session settings determine whether tabs reopen. The
manager brings verified Brave windows forward before requesting closure.
If Brave shows its own **Close all tabs?** or unsaved-work confirmation,
respond in Brave. The manager does not accept that confirmation for you.
A refused or unanswered request times out without force termination.
No separate program needs to be downloaded or started by the user.

After approval, the progress dialog follows actual controller events. Only the
steps needed for the current operation appear. Cancellation leaves changes
pending. Activation is confirmed only when the selected session is running.

### Windows sign-in

In an installed copy, open **Settings > Brave installations** and enable
**Start BraveModworks when I sign in**. To have the manager start a supported
Brave Release after it is ready, also enable **Open Brave after the manager is ready**.
Disable other Brave sign-in entries yourself to keep this order. The manager
does not edit those entries or close a browser that started independently.

The manager remembers the identifier and digest of the last confirmed mod
on this device. A matching installed mod is offered for approval at sign-in.
If there is no match, the manager can open stock Brave. Safe mode, recovery,
or a missing compatible runtime blocks the automatic launch. Cancelling a
prompt leaves Brave closed. Disable the first setting to remove the manager’s
per-user Startup shortcut. Uninstalling also removes the owned shortcut.

Only SDK tab policies with both row and group declarations, the three tab
capabilities, and either no settings or `settings.local` bound solely to a
supported tab-group integer limit (`maxMembersSetting`, 2–512) are admitted
by this mode. Configured local setting overrides are validated against the
bundle's immutable settings schema and carried over the authenticated runtime
activation offer. Selection is revision-bound and checked again after consent. Mutations of
the preview store are blocked while a native session is active; safe mode
requests stop. On Windows, closing the window leaves the manager running in
the notification area, so mods stay on. Quitting the manager from its icon
closes its private control pipe and requests restoration. An authenticated
completion marker allows recovery after a clean stop; otherwise the manager
requires explicit recovery with Brave and the first-party workers closed. No
process is forcibly closed.

The instance holding the preview store writer lock also owns native
session polling, Stop, and recovery. Other manager instances cannot
change its recovery markers. While recovery is required, the manager
blocks preview mutations and exposes **Recover and restart** in a persistent
banner, even if the associated bundle is absent. Confirming recovery requests
normal closure of the verified Brave image, waits for all relevant processes,
and acknowledges the pending recovery only after they exit. Stock Brave
reopens if it was open. If the browser build has changed or a process refuses
to exit, close Brave normally and retry. A missing marker is not proof of
restoration. The UI continues polling during recovery so a delayed authenticated
completion marker can clear a stale banner. A failed controller spawn with no
child does not leave a new recovery marker. No force termination is used;
real runtime faults still require recovery. Native settings remain subject to
the supported exact-policy contract; disabling a mod is required before editing
or importing its replacement.

## Build-time runtime assets

A trusted Windows manager build with `regular-profile-dev` may set
`BMS_REGULAR_RUNTIME_ASSETS` to a directory of independently reviewed
first-party assets: `runtime.json`, `bms-regular-host.exe`,
`Brave Stack Tabs Preview.exe` and `native-module.dll`. The manifest
binds the exact installed version, browser executable and chrome image
digests, and the three runtime artifact digests. The build embeds these
bytes into the manager; it does not fetch or execute code from a package.
The host verifies the embedded asset digests before staging them. With no
assets, the development runtime remains unavailable. This is a local
development build contract, not production signing or publication.

## First-party runtime updates

The SDK native preview and Beta update channels watch the supported Brave
Release installation while the manager is running. The manager reads the version
of `brave.exe` and checks for its matching `chrome.dll`. Leftover version
directories cannot select a runtime. File metadata triggers revalidation.
Only an exact match of both browser image digests allows activation.

After two stable observations, the manager checks its official GitHub releases.
It checks again after a build change, every 30 minutes while running, and after
two minutes on a failed lookup. Automatic checks are at least 15 seconds
apart. **Updates** also offers a manual check and distinguishes a pending
lookup, a failed lookup and a completed check with no verified match.

An update never replaces the runtime of a live session. With a matching
runtime ready, use **Restart Brave** to review and confirm the current mod,
or choose a mod in **Installed** if no session is active. When the new build
has no compatible runtime, **Stop mod** requests authenticated restoration
and leaves Brave open. Restart stock Brave normally when ready. An unconfirmed
restoration still requires recovery. A changed installation, newly staged
runtime or ended session invalidates pending consent.

### Release and compatibility metadata

A runtime prerelease uses `runtime-v1-brave-<full-version>-r<revision>`.
Publish `runtime.json`, `runtime-controller.exe`, `runtime-launcher.exe`
and `runtime-adapter.dll` together, with a new revision for each change.
The manager checks the official asset URLs, length and SHA-256 from GitHub,
then compares the binary digests with the exact manifest.

A release may also include `runtime-compat.json` (up to 16 KiB) and
`runtime-compat.sig`. Schema 1 binds `version`, `revision`, the SHA-256
of the raw manifest (`manifest_sha256`), a unique list of `capabilities`
and the optional visual feature flag `group_border`. The current capability
vocabulary is `ui.layout.tabs`, `ui.layout.rows`, `ui.tab-groups` and
`settings.local`. A missing required capability blocks activation before
any restart. A missing group outline only changes the warning and visuals.
The host still enforces the SDK policy and settings contract independently.

Set `BMS_RUNTIME_COMPAT_PUBLIC_KEY` at manager compile time to a separately
reviewed Ed25519 public key (64 lowercase hexadecimal characters) to require
signed metadata on every downloaded runtime. The detached 64-byte signature
covers ASCII `BMW-RUNTIME-COMPAT-V1`, a zero byte and the exact sidecar
bytes. A malformed pin or a missing or invalid signature fails verification.
Without a pin, the official repository and HTTPS remain the publisher trust
boundary. The UI labels that source as GitHub even if a signature is present.
A legacy v1 release without a sidecar uses the existing host capabilities and
reports outline support as unknown. Embedded assets retain their build-time
trust and do not require a network connection.

### Reuse and fallback

The local cache shares binaries across builds by SHA-256. A per-build
receipt rejects earlier revisions and replacement of recorded manifest or
compatibility digests at the same revision. The cache cannot authorize a
launch. Downloaded runtimes require current release metadata after the
manager restarts. Every reused file must satisfy its expected size and digest.

An optional `runtime-delta.bin` (up to 4 MiB) can reduce transfer size when
it is smaller than the missing files. The manager reconstructs complete
outputs in memory from matching embedded or cached bases. It bounds each
output to 32 MiB and accepts at most 65,536 ordered, non-overlapping ranges
per output. Missing bases, failed downloads, malformed ranges and mismatched
outputs fall back to the missing full files. No installed file or running
session is patched in place.

### Automated Brave runtime CI pipeline

`.github/workflows/brave-runtime-auto-build.yml` checks Brave's official stable
release feed on a schedule (every six hours) and on manual `workflow_dispatch`:

1. `tools/plan-brave-runtime-release.py` verifies Brave's latest official stable
   tag, annotated Git signature, and Windows x64 archive SHA-256, and skips the
   build immediately if a `runtime-v1-brave-<build>-r*` prerelease already exists
   (unless `force_revision` is requested).
2. On `ubuntu-24.04`, the workflow downloads the verified Brave archive and
   matching official `chrome.dll.pdb` from `brave-symbols.s3.brave.com`, then
   runs `generate-native-bindings.mjs --auto-verify-abi` from
   `Beelzebub2/brave-stack-tabs-native`. It structurally verifies all required
   C++ symbols, vtable slots, inheritance offsets, `std::__Cr::optional` storage
   layouts, `gfx` geometry types, and bounded member offsets. If Brave changed
   any tab-strip symbol or ABI, the check fails closed before starting any
   Windows runner.
3. On `windows-2022`, `tools/build-regular-runtime.ps1` builds the pinned
   `bms-supervisor` controller, `bms-native-layout` static library, native
   adapter DLL, and launcher, runs the C++ unit tests and manifest validation,
   and publishes `runtime-v1-brave-<build>-r<revision>` (unless `dry_run` is
   enabled).

Configure repository secret `NATIVE_ADAPTER_DEPLOY_KEY` (a read-only SSH deploy
key registered on `Beelzebub2/brave-stack-tabs-native`) so scheduled and manual
workflow runs on `main` can check out the private native adapter repository.
The `shop_ref` and `native_ref` inputs select the source branches or commits to
build (defaulting to `feat/multi-window-high-tabs` while regular-profile
preview remains off `main`). The workflow never triggers on pull requests.

To catch Chromium major-version C++ changes weeks before they reach Brave
Stable, `.github/workflows/brave-beta-abi-preflight.yml` runs daily on
`ubuntu-24.04` against Brave Beta (via `tools/plan-brave-channel-preflight.py`,
also manually dispatchable for Nightly). When an ABI check fails on a
pre-release channel, it opens or updates a single deduplicated GitHub issue
(`brave-abi-preflight`) and closes it automatically once updated bindings pass.

### Package an isolated SDK native development preview

Use the dedicated package mode only for synthetic default-profile tests in
a disposable Windows guest. Do not install it for everyday browsing or
use a real browser profile. It is not an alpha, marketplace, or production
release. Its separate product name is **BraveModworks SDK Native Development
Preview**, its application data identifier is
`community.bravemodworks.sdk-native-preview`, and its installed executable
is `bms-manager-sdk-native-preview.exe`. The ordinary manager and developer
preview retain their existing identities and defaults.

From `apps/manager` after installing the locked frontend dependencies,
set the following variables to the independently reviewed runtime asset
directory, the reviewed SHA-256 of its `runtime.json`, and the intended
output directory. Validate the input contract without building:

```powershell
./scripts/package-windows.ps1 -SdkNativePreview -RuntimeAssets $assets `
    -RuntimeManifestSha256 $manifestPin -OutDir $output -ValidateOnly
```

After review, repeat without `-ValidateOnly` to build the separate setup.
Use UTF-8 without a byte order mark for `runtime.json`.
The script requires the manifest pin and checks each of the three named
runtime binaries against the manifest, before building and before copying
the setup. It requires a fresh build with `regular-profile-dev` and uses
the dedicated identity; custom configurations and `-NoBuild` are refused.
Keep the reviewed assets unchanged during packaging. Hash validation
establishes input identity, not compatibility, release authorization or
successful runtime restoration. Retain the source revision, reviewed
asset hashes, setup hash and isolated guest acceptance evidence separately.
The existing automated developer-preview packaging workflow is unchanged.

Run `./scripts/test-package-windows.ps1` for the synthetic packaging
contract tests; they do not compile or run any manager or browser.

The dedicated host directory is fresh and contains only the approved
launcher, adapter, package, marker and recovery state. Diagnostics stay in
that directory, not in the browsing profile. Existing Brave processes are
refused before launch. The first-party launcher starts the installed browser
without changing its profile selection, preferences, extensions, updater or
security switches. Only the newly owned process can receive an authenticated
package grant; a normal singleton handoff cannot attach to an existing
browser. Release image pins after mapped-image attestation.

The local session requires explicit operator consent. It lasts until the mods
are turned off, Brave closes or the manager exits. Its signed lease ends after
30 days, because a signed registry can't grant more than 31. The regular controller bounds admission and the authenticated
activation exchange to 60 seconds. Confirmed activation starts a separate
20-second scope-observation interval, still bounded by the signed lease and
Stop reserve. A slow startup cannot consume that interval; absent scope or
retirement still fails closed. The v2 regular-profile adapter supports up to
32 concurrent regular Brave windows and up to 512 tabs per window (with
compressed overlap placement on crowded rows), while keeping private/Incognito
windows untouched. Initially restored or maximized windows are eligible at 100%
scaling if the remaining stock-layout and geometry checks pass, and window
resizing no longer retires the session. The adapter asks a quiet window for a
layout after activation, so mods don't wait for someone to resize it or switch
tabs. The manager refuses to start mods when no screen uses 100% scaling. If the
scope is never observed, it names scaling as the cause only when none of Brave's
windows is at 100%. Brave owns the pinned
tabs' position and behavior, and Stack Tabs places regular tabs in the remaining
width. Minimization, fullscreen, or unsupported DPI pause policy for that
window without retiring other open regular windows. Stop or loss of the
authenticated connection requests restoration across all admitted windows on the
owning UI thread. The retained
process job cannot be forcibly terminated by the controller; a successful
authenticated restoration leaves Brave open. Unverified restoration retains
the recovery latch and requires a normal browser restart. Once Stop begins,
the controller allows at most ten seconds for the authenticated Stop and
restoration acknowledgment, bounded further by the original lease. If the
peer stalls, the controller faults and retains the recovery latch. A browser
crash or incomplete layout restoration remains possible.

The normal-profile path, including the manager-owned lifecycle, needs
separate security review and acceptance before everyday use. Existing
isolated qualification is evidence for SDK behavior, not the new profile
lifecycle. No production release authority is implied.
