# BraveModworks manager UI prototype

The UI and accessibility prototype for the local manager (#7) on Windows and Linux, built with Tauri 2 (Rust) and Svelte 5 + TypeScript, Vite, Tailwind 4, shadcn-svelte and Lucide. It covers Discover, mod details, Installed, Updates, Settings and Developer Studio.

Unsigned developer previews run through `bms-manager` and `bms-sdk` in the synthetic SDK host. The standard app never launches Brave, opens a profile, installs or trusts a signed package, or activates anything natively. Screens whose backend doesn't exist yet run on placeholder data. They're marked **Sample** or **Not connected**, with the tracking issue number.

An opt-in native QA build can install signed **test-only** packages in a
separate disabled store. The standard manager and shipping setup retain
discovery-only catalog behavior and expose no signed installation or
activation controls. See [signed test qualification](#signed-test-qualification).

## Run it

Needs Node 20+, the pinned Rust toolchain (`rust-toolchain.toml`) and the WebView2 runtime that ships with Windows 11. On Linux, install the [build libraries](#build-linux-packages) instead of WebView2.
Run these commands from the repository root to fetch the pinned SDK and start the manager.

```powershell
git submodule update --init -- sdk
cd apps/manager
npm ci
npm run tauri dev
```

To try a real bundle, pack an example from the repository root, then use **Installed › Import bundle…**:

```powershell
cargo run --locked --manifest-path sdk/Cargo.toml -- pack sdk/examples/compact-layout compact-layout.bmsdev
```

## Build Windows setup

From `apps/manager`, after `npm ci`, run `./scripts/package-windows.ps1` to
build the Windows x64 setup EXE. The script prints the setup path. Use a
standard-user Windows VM with WebView2 for the
[setup acceptance checklist](../../docs/private-alpha-acceptance.md).

Closing the window on Windows leaves the manager running in the notification
area, because mods stay on only while it runs. **Quit** in the icon's menu ends
it. If the icon can't be created, closing the window quits the manager.

Before updating an existing installation, setup checks the running manager,
background process and executable file lock separately. Choose **Try to close
automatically** to ask the manager to quit, with or without its window open, or
quit it yourself and choose **I've closed it - retry**. Setup polls for up to
30 seconds for the manager to quit and the file to become writable. If the
manager is still running, setup offers a separate **End manager process** confirmation,
warning that unsaved manager changes may be lost. Only the exact registered
manager executable owned by the current user is eligible. Active native
runtime workers prevent forced closure; setup never terminates Brave, those
workers, another edition, or an unrelated process holding a file lock.
Existing recovery markers remain intact.

## Build Linux packages

The Linux x64 manager installs, sets up and creates mods, and
[applies them to Brave](../../docs/compatibility.md#linux). No release includes
Linux packages so far.

On Ubuntu or Debian, install the build libraries:

```sh
sudo apt install build-essential file libgtk-3-dev librsvg2-dev libssl-dev libwebkit2gtk-4.1-dev rpm xdg-utils
```

Applying mods needs a runtime for one exact Brave version. Building it also needs
`clang`, `jq` and access to the native repository. From the root of this
repository, download Brave and its symbols, then build the runtime:

```sh
tools/download-brave-linux.py --target-tag v1.101.68 /tmp/brave
tools/build-linux-runtime.sh ../brave-stack-tabs-native /tmp/brave/brave /tmp/brave/brave.sym /tmp/linux-runtime
```

From `apps/manager`, after `npm ci`, run the script. It prints the output folder:

```sh
scripts/package-linux.sh stable "$PWD/linux-packages" /tmp/linux-runtime/manager-assets
```

Without the last argument, the packages contain no runtime. The manager then
looks for a published one for the installed Brave. A runtime is published by
hand: a prerelease tagged `runtime-linux-v1-brave-<build>-r<number>` with the two
files from `release-assets`.

| File | For | Install |
|---|---|---|
| `BraveModworks-amd64.deb` | Ubuntu 22.04, Debian 12 and later | `sudo apt install ./BraveModworks-amd64.deb` |
| `BraveModworks-x86_64.rpm` | Fedora | `sudo dnf install ./BraveModworks-x86_64.rpm` |
| `PKGBUILD` | Arch Linux and derivatives | `makepkg -si`, once the release it names is published |
| `BraveModworks-x86_64.AppImage` | Other distributions | Mark it executable and run it |

To try the `PKGBUILD` before a release, copy the deb beside it as
`BraveModworks-<version>.deb` first.

Packages need at least the glibc of the system that built them. Build releases
on Ubuntu 22.04, as `.github/workflows/manager-linux-package.yml` does. Started by
hand, that workflow also builds the runtime for the latest stable Brave. Then
publish all files under these exact names on the release tagged `v<version>`.
A release without the AppImage isn't offered as an update on Linux.

If the window stays blank with an NVIDIA driver, start the manager with
`WEBKIT_DISABLE_DMABUF_RENDERER=1`.

## Signed test qualification

Use only a disposable QA host and an independently provisioned test root.
The host operator must supply the trusted root's exact SHA-256 from the
independent provisioning channel, not from the mirror or a catalog listing.
Choose absolute paths to a new empty directory named `signed-test-store`,
the root file, and the offline mirror directory. Keep them separate.
The mirror contains the raw `metadata/` and `targets/` tree with the
consistent-snapshot filenames described in
[the native verifier contract](../../docs/native-tuf-verifier.md).

From the repository root, build with the opt-in feature and launch one
operation. The following PowerShell variables stand for the operator's
independently verified paths and exact lowercase digests.

```powershell
cargo run --locked --manifest-path apps/manager/src-tauri/Cargo.toml --features signed-test-qualification -- --signed-test-qualification init $store $rootFile $rootSha256 $mirror
cargo run --locked --manifest-path apps/manager/src-tauri/Cargo.toml --features signed-test-qualification -- --signed-test-qualification install $store $rootFile $rootSha256 $mirror $modId $indexSha256 $packageSha256
cargo run --locked --manifest-path apps/manager/src-tauri/Cargo.toml --features signed-test-qualification -- --signed-test-qualification status $store $rootFile $rootSha256 $mirror
cargo run --locked --manifest-path apps/manager/src-tauri/Cargo.toml --features signed-test-qualification -- --signed-test-qualification remove $store $rootFile $rootSha256 $mirror $modId $packageSha256
```

Initialization is explicit and refuses a nonempty directory. Install
authenticates the exact signed index and package bytes before the native
dialog displays the ID, version, SHA-256, index digest and requested
capabilities. After confirmation the mirror is read again and verified.
Refusal, expiration, changed selection or learned revocation blocks install.
Removal checks the exact indexed package and its index revision; it also
allows removal of known-revoked packages. Status shows cached inventory and
known revocations, not current online availability. Every package stays
disabled and removal retains the durable version/digest floor.

This QA mode uses the native dialog and prints a JSON status; it has no
webview, no browser launch or profile access, and no public UI controls.
The English qualification prompts follow the existing native diagnostics
convention. It does not accept a root or a confirmation boolean from a
webview. Do not package or distribute this feature in production.

## Checks

- `npm run check` checks Svelte and TypeScript.
- The manager screens, including setup, Discover, Installed, preview consent, Studio and update dialogs, use the same four ICU catalogs. Setup offers language selection before completion. Raw native validation diagnostics and mod-supplied content remain unchanged.
- `npm run check:locales` checks ICU messages and argument parity, locale-aware formatting, Settings search, newly introduced literal template text and mod catalog projection. See [localization](../../docs/localization.md).
- `npm run build`.
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --locked -- -D warnings`.
- `cargo test --manifest-path src-tauri/Cargo.toml --locked`.

## Applying several mods in the Windows manager

In **Installed**, select one supported tab layout. Add one static theme or up to two
[shared theme parts](../../sdk/docs/declarative-sdk.md#share-a-static-theme).
A single part supplies its fallback palette. With both parts, the surface colors
the drop target and the accent colors its frame and supported stack outlines.
Other browser surfaces keep their existing colors. The manager enables this
combination when the official runtime release reports `ui.theme` in
`runtime-compat-v2.json`. Two runtimes from before that file also support it:
revision 1 for Brave Release 159.1.101.68 and revision 3 for 159.1.101.67.

To try both parts, import the optional [Midnight Surface](examples/midnight)
and [Marigold Accent](examples/marigold) developer bundles from [Beta 4](https://github.com/BraveModworks/brave-mod-shop/releases/tag/v0.3.0-beta.4)
before starting a session. Select both alongside a supported tab layout. A stack
drop target uses a deep blue fill and gold frame. Removing either part restores
the other package's full palette.

Resolve each conflict in the pending changes before restarting Brave. Remembered
choices apply only to matching package digests and slots. **Settings → Conflicts**
lets you clear those choices or prefer an active owner. A paused package stays
installed. Turn off all members to restore stock Brave. Sign-in still requires
consent and cannot restart an already running browser.

The manager checks the complete selection before and after consent. It only
confirms the set after the layout is ready and the runtime acknowledges the
exact palette. The regular-window and high-contrast checks still apply.
If a package changes, discard the stale plan and review the new selection.

## What's real

| Area | Backed by |
|---|---|
| Desktop Discover | The native client reads public listings from the fixed HTTPS marketplace origin. Discover reports empty and unavailable results separately. [Desktop marketplace discovery](../../docs/desktop-marketplace-discovery.md) |
| Installed › developer previews | `PreviewManager`: import (native dialog in Rust, 512 KiB bound), remove, digest-bound preview consent, one exclusive preview, safe-mode blocking |
| A mod's settings page (from Installed) | Real bundles carry SDK scalar v1 or grouped v2 settings. Values are validated and saved for the exact bundle; editing stops an active synthetic preview, while active native previews require disabling the mod first. Supported `tabGroupPolicy.maxMembersSetting` values (`2–512`) are applied on the next consented native activation. Sample mods use the same grouped form renderer. |
| Developer Studio › Settings schema | `form_settings::validate_form_schema`, the same validator as `bms settings-lint` |
| Developer Studio › Check a bundle | `bms_sdk::inspect_file`: the SDK's own validation and digest, without importing |
| Settings › Diagnostics › Preview store and safe mode | `PreviewManager` reports store availability and revision, and persists safe mode. A native save dialog exports a local JSON report of app version, preview ID/version inventory and preview-store status. |
| Settings › Storage › location, space used, open folder, cleanup | `storage_usage`, `open_store_folder`, and `plan_cleanup`/`run_cleanup`: you review the exact orphan bundles before they're deleted |
| Settings › Brave installations | Detects Release, Beta and Nightly. Installed copies can opt in to starting the manager at sign-in. Native builds can also open a supported Brave Release after the manager is ready. |
| Appearance, Discover sort, sidebar state and update policy | `bms_manager::preferences` stores values in the app-data directory with revision-checked writes. Diagnostics and recovery offers a typed reset for all manager preferences. |
| Mod updates | `updateSchedule.ts` decides when a check is due from the saved mode and frequency. `modUpdates.svelte.ts` reads the listing of each installed mod in turn and compares versions. The last result stays in the webview's local storage. Installing goes through the native download, SHA-256 check and consent prompt. |
| Settings › Storage › mod list | `export_mod_list` and `read_mod_list` (native dialogs in Rust, 128 mods and 128 KiB at most) write and read `bravemodworks.mod-list` v1: mod IDs, names and versions, without settings. Restoring looks each mod up in the marketplace and installs through the same consent prompt. |
| Developer Studio › Projects, edit, export, and Preview in Installed | Native folder selection and a persistent project registry. The SDK validates manifest edits and edits to an existing settings schema. It packs the same source for local unsigned export or synthetic preview. |
| First-run setup (Welcome, Brave check, Options, Set up, Finish) | `store_status`, `detect_brave`, `storage_usage` and the revision-checked preference writes. A failed step stops the run and can be retried; a missing Brave is a warning, not a failure. Shown once per setup version, and again from **Settings › About › Run setup again**. |
| Windows setup and uninstall (Welcome, Options, Install, Finish) | The manager binary is its own installer: saved as `…-setup.exe`, it opens a setup window instead of the manager (`src-tauri/src/installer`). It installs per user without admin rights, verifies the copy by SHA-256, adds Start menu and optional desktop shortcuts and a Settings › Apps entry, and rolls every change back if a step fails. The Apps entry runs `--uninstall`, which removes only the files setup recorded and keeps mods and settings unless you choose to delete them. Build with `scripts/package-windows.ps1`. |
| Command palette (Ctrl K), Ctrl B, Ctrl , and Settings search (Ctrl F) | Frontend |

The **Installed** screen offers an explicit upgrade for a valid legacy preview
store. The upgrade prompt preserves bundles, version history, and safe
mode. An unreadable store is surfaced as an error. Grouped text and site-list
values are saved in the application's preview store alongside bundle settings.

## Placeholder (Sample / Not connected)

| Area | Issue |
|---|---|
| Browser-only Discover, sample mod pages, and trusted install / update / roll back of catalog mods | #47 (catalog client), #49 (lifecycle) |
| Catalog mod statuses, load order and rollback | #49 |
| Installing updates without asking, pausing incompatible mods, pre-release choice, and backups before updates (browser sample only) | #49, #50 |
| Brave-profile settings, native font/CSS/image rendering, theme matching, and live shortcut ownership | #51 |
| Studio live reload in isolated Brave, author listing editor, signing and catalog submission | #52 |
| Full screen and native validation-message translation | #54 |
| Engine status, Brave profiles, and other unconnected security preferences | #53 |

The [marketplace privacy policy](../../docs/marketplace.md#community-features-and-privacy) applies to the prototype. Signed publisher identity and package verification are pending catalog integration.

## Local settings and recovery

The desktop app saves manager preferences in its app-data directory. On first
load after upgrade it imports the supported sidebar and Discover choices from
the old webview data when the native fields are unset. The app retires the
webview copy after a successful read and any required native write. Sample
lifecycle controls last for the session.

Under **Settings → Diagnostics**, save a JSON report to check the app version
and preview-store state. On the SDK native preview, turn on **Local crash
logging** before reproducing a problem. The manager keeps up to 64 recent events
on this PC, including general activity and native session events grouped by mod
ID and version. The report includes the detected Brave and Windows builds,
activation and recovery stages, and the runtime controller's exit code when
available. In an installed native mod's detail view, **Save mod diagnostics**
exports general diagnostics and that mod's entries.

The manager uploads nothing. Reports omit profile data, paths, raw error text,
and crash dumps. Turning crash logging off clears the local log. Type `RESET`
to restore manager preferences.
That action affects the preference store only.

The current runtime can detect standard Brave installation folders and manage
bundles in the app-owned preview store. Channel and profile management, support
for additional installation paths, storage relocation, engine startup and
restart, engine logs, and app updates require services that the app has not
connected. The UI shows the capabilities available today. Package signature
verification and sensitive permission approval belong to the trusted install
flow. Developer Studio chooses project folders through native dialogs. Issue #53
tracks the remaining service integration and broader reset design.

## Structure

- **Mod settings:** each installed mod has its own settings page, opened from Installed (or the command palette). The app's Settings screen lists no mods, so it scales to any number of them.
- **`src/lib/sample.ts`:** every placeholder record, with the issue numbers. Shapes follow `docs/mod-listing.md`: author claims are separate from publisher verification, and requested capabilities from approved ones. Capability IDs are the SDK's.
- **`src/lib/fields.ts` and `components/SchemaForm.svelte`:** one field model and form for all 12 control types, matching the SDK's grouped schema. SDK v1 fields map onto it.
- **`src-tauri`:** its own Cargo workspace, outside the root workspace. Tauri uses WebView2 on Windows, WebKitGTK on Linux, and `.github/workflows/manager-ui.yml` checks both. Linux-only code is in `src/linux`. The quality workflow verifies its Cargo lockfile SBOM separately from the root workspace.
- **`capabilities/default.json`:** grants only this app's commands (one `allow-<command>` each) plus minimize, maximize, close and window dragging. There's no shell, filesystem, generic HTTP or opener plugin. Marketplace reads use the fixed-origin native command. On Windows, the only process the app starts is File Explorer on its own store folder. On Linux, it starts `xdg-open` for that folder or the release page, and `fc-list` to list fonts.
- **`capabilities/prompt.json` and `src-tauri/src/prompt.rs`:** confirmations the manager asks before changing local state, such as upgrading the preview store, open in their own `prompt-<id>` window laid over the manager and drawn in the app's design. Rust chooses every message key and value, disables the manager until the person answers and accepts the answer only from that prompt's window. The prompt window can only report that it has drawn and send its answer; the manager webview can neither open nor answer a prompt. File pickers stay native.
- **Untrusted input:** the webview never sends a path, and author text is rendered as text, never as HTML.

## Interface language

Choose English (United States), Portuguese (Portugal), Spanish, or German in Settings › Appearance. The selection is saved in the manager. Navigation, the command palette, Settings pages and search, Updates controls, and primary page headings use the selected language. Remaining content on other screens and native validation messages are tracked in #54. Mod-supplied text stays in its original language.

Add or edit the corresponding key in all four files under src/lib/locales. Run npm run check:locales to check missing keys, interpolation parameters, literal references and localized Settings search, and npm run check to validate references in source.

## Manager release versioning and updates

Manager releases use Semantic Versioning (`MAJOR.MINOR.PATCH`): breaking changes increment major, compatible features increment minor, and compatible fixes increment patch. While the manager is pre-1.0, minor releases may also introduce explicitly documented breaking changes. Previews add a channel suffix and sequence, for example `0.2.0-sdk-preview.1`; tags use the `v` prefix. The Cargo and npm base version and base Tauri configuration must agree. The SDK native preview overlay must use that base plus the preview suffix. Release tags use the full version, including any preview suffix.

The native preview and Beta channels check for an exact runtime when Brave Release changes. **Updates** shows compatibility, verification source and any missing group outlines. A staged update can be applied with a confirmed restart or selected on the next activation in **Installed**. If the installed build has no verified runtime, **Stop mod** restores stock behavior without requesting browser closure.

Use the switches in **Installed** to stage a layout change. The pending bar lists what will turn off and on. Choose **Discard** to undo the selection or **Restart Brave to apply** to review one native prompt. The SDK permits one native tab layout at a time. See [regular profile preview](../../docs/regular-profile-preview.md) for restart and Windows sign-in behavior.

The opt-in SDK native development preview asks before restarting Brave to enable, disable, or switch compatible imported policies. It requests normal window closure and waits for browser/runtime processes, without forcing a shutdown or changing profile files. Save work before confirming. The recovery banner offers the same bounded restart flow; real restoration failures stay fail-closed. See [Regular-profile SDK development candidate](../../docs/regular-profile-preview.md) for limitations and the manual fallback.

The manager and SDK native preview check the official Shop GitHub releases when the manager opens after setup. To check manually, go to **Updates > Check for updates** or **Settings > About**. Stable installations accept only newer stable releases. Beta installations can upgrade to newer numbered Betas and stable releases. The SDK native preview accepts only its own preview channel.

For a stable Windows release, use `scripts/package-windows.ps1 -Stable` with `-RuntimeAssets` and `-RuntimeManifestSha256`. The `tauri.stable.json` overlay keeps the Beta application identity and uses the base Tauri version. Publish `BraveModworks-setup.exe` on a non-prerelease GitHub release tagged `v<version>`. Verify the downloaded installer against the published size and SHA-256 digest. The **Windows developer preview package** workflow builds this installer when you give it a published runtime tag. It also writes `NOTICES.txt` and `SHA256SUMS.txt`, then upgrades the previous stable release on the build machine and opens the result. It uploads the files as an artifact and publishes nothing. An included runtime needs an entry in `STACK_PALETTES` to support stack colors before the manager has checked for updates. The [latest Windows installer](https://github.com/BraveModworks/brave-mod-shop/releases/latest/download/BraveModworks-setup.exe) follows the stable release.

For a Windows Beta, run `scripts/package-windows.ps1 -Beta` with the reviewed runtime assets and manifest hash. The default output is `setup/<version>/BraveModworks-setup.exe` under the target release directory. Publish it under that exact filename on a GitHub prerelease tagged `v<version>` matching `src-tauri/tauri.beta.json`. Check the uploaded asset size and GitHub SHA-256 digest. Versioned filenames, draft releases and installers over 96 MiB are ineligible.

On Linux, an AppImage replaces its own file after the same size and SHA-256 checks and reopens. A copy installed by a package manager never replaces itself: the update button opens the release page.

Stop or recover any active native session before choosing **Update now**. After confirmation the manager downloads the selected installer, checks the exact GitHub URL, size and digest, and verifies the staged file again under a read lock. The manager closes only after launching setup. Setup keeps its normal confirmation and rollback flow.

Publish the installer, notices, provenance and SHA256SUMS.txt on the shop release only after the applicable validation and qualification checks. The canonical installer filename makes a published SDK native prerelease eligible for updates; use a draft or separate non-update asset name for unqualified test candidates. This development channel relies on HTTPS and GitHub release-account security plus checksum integrity, not an independent publisher signature or production package trust. Mod signatures, catalog verification and native runtime authorization remain separate and unchanged.
