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
**Installed > Import**, select it, and use **Use in Brave**. The manager
asks for restart consent in its Rust-owned prompt, bound to the exact package
digest, version, capabilities, and current session generation. Cancel leaves
the browser alone. Confirm checks the supported installed build, stops any
active native session with authenticated restoration, requests normal
closure of the verified Brave executable's windows, waits for browser and
runtime processes to exit, stages the reviewed runtime, and launches the
approved policy. Switching between compatible imported native policies uses
the same restart flow. Turning the switch off requests authenticated Stop,
then restarts stock Brave if it was open. The manager reports active status
only after observing the authenticated native session. Save work before
confirming; browser session settings determine whether tabs reopen. The
manager brings verified Brave windows forward before requesting closure.
If Brave shows its own **Close all tabs?** or unsaved-work confirmation,
respond in Brave. The manager does not accept that confirmation for you.
A refused or unanswered request times out without force termination.
No separate program needs to be downloaded or started by the user.

Only SDK tab policies with both row and group declarations, the three tab
capabilities, and either no settings or `settings.local` bound solely to a
supported tab-group integer limit (`maxMembersSetting`, 2–512) are admitted
by this mode. Configured local setting overrides are validated against the
bundle's immutable settings schema and carried over the authenticated runtime
activation offer. Selection is revision-bound and checked again after consent. Mutations of
the preview store are blocked while a native session is active; safe mode
requests stop. Closing the manager closes its private control pipe and
requests restoration. An authenticated completion marker allows recovery
after a clean stop; otherwise the manager requires explicit recovery with
Brave and the first-party workers closed. No process is forcibly closed.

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

Starting with the 0.2.4 SDK preview, BraveModworks checks its official GitHub
releases on launch and every 30 minutes while open. A runtime prerelease uses
the tag `runtime-v1-brave-<full-version>-r<revision>` and contains `runtime.json`,
`runtime-controller.exe`, `runtime-launcher.exe`, and `runtime-adapter.dll`.
Publish all four assets together. Use a new revision for each change to the
runtime files or manifest. The `v1` tag prefix identifies the manager's runtime
protocol, while the full version identifies the exact Brave build.

The manager checks HTTPS release metadata for the exact asset URLs, lengths,
and SHA-256 digests from GitHub. It also checks the component digests against
`runtime.json` and verifies the installed Brave executable and image. This
first-party preview feed relies on the official GitHub repository and HTTPS as
its publisher trust boundary. The checksums protect asset integrity. A party
with release publishing access can publish new assets and matching checksums.

The manager downloads and caches compatible runtime files in the background.
It rechecks cached bytes against fresh release metadata before using them in a
new manager session. An offline manager launch can use its embedded runtime
when the installed Brave build matches. The runtime starts with the selected
mod on the next consented restart through BraveModworks. If a mod is active,
the ready banner offers **Restart Brave**. The update uses the existing Stop,
restart and recovery checks. A failed runtime startup still requires normal
recovery to stock Brave.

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

The local session requires explicit operator consent and has an eight-hour
upper limit. The regular controller bounds admission and the authenticated
activation exchange to 60 seconds. Confirmed activation starts a separate
20-second scope-observation interval, still bounded by the signed lease and
Stop reserve. A slow startup cannot consume that interval; absent scope or
retirement still fails closed. The v2 regular-profile adapter supports up to
32 concurrent regular Brave windows and up to 512 tabs per window (with
compressed overlap placement on crowded rows), while keeping private/Incognito
windows untouched. Initially restored or maximized windows are eligible at 100%
scaling if the remaining stock-layout and geometry checks pass, and window
resizing no longer retires the session. Brave owns the pinned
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
