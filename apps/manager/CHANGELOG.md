# Changelog

## 0.4.0 - 2026-12-31

### Features

- Close the window and keep your mods on. On Windows the manager stays in the notification area next to the clock. Click its icon to open the window again, or right-click it and choose **Quit** to end the manager and turn mods off.
- Find mod updates automatically. The manager checks when it opens, every six hours, or daily and after a Brave update. Choose in **Settings › Updates** or during setup, or turn automatic checks off. Updates never install on their own.
- See available mod updates in the sidebar count, in **Installed** and on the mod's own page. **Updates** shows when the last check ran.
- Save your mod list to a file and install the same mods on another PC from **Settings › Storage and backups**. The list holds names, IDs and versions. Mod settings aren't included.
- Apply mods to Brave on Linux x64. This release has no Linux packages.

### Fixes

- Show versions and updates on every Discover card. Lookups ran at the same time and most of them were refused.
- Report mods that couldn't be checked instead of calling them up to date. One failed mod no longer stops the whole check.
- Offer the highest published version, whatever order the marketplace lists releases in.
- Say before an update that the mod's settings return to their defaults.
- Show a readable message when a marketplace install fails.
- Find **Local crash logging** from the command palette.
- Keep long labels and folder paths inside their rows in narrow windows.
- Remove backup and rollback controls that had no effect in the desktop app.
- Uninstalling says when the manager is still running. It used to say Windows had locked a file.

### Privacy

- Automatic checks send the ID of each installed mod to the marketplace, including mods you imported yourself. **Settings › Privacy** says so.

### Distribution

- Windows x64 only.
- Includes runtime revision 3 for Brave Release 159.1.101.68. The manager downloads newer runtimes by itself.

## 0.3.1 - 2026-12-25

### Features

- Start Brave with the mods you last used in one click. When Brave is closed, the manager says so and offers to start it instead of asking for a restart.
- Discover shows listings as cards, with search beside the title and the safety notice above them. Listings and icons from the last visit appear at once and refresh in the background.
- A page that fails to draw shows a message with **Try again**. The rest of the manager keeps working.
- Run the manager on Linux x64: browse, install, set up and create mods, start at sign-in, and see which Brave build is installed. The manager can't apply mods to Brave on Linux yet.

### Performance

- Draw the window outline and saved theme first, then load the current page and language. Other pages load while the manager is idle.
- Open the mod store, the bundled runtime and preferences without holding up the window.
- Measure each installed Brave build once instead of hashing its browser image on every check.
- Stop redrawing the window while nothing changes, and stop checking for changes while it is minimized with mods off.

### Fixes

- Theme mods keep working with new Brave runtimes. The manager reads theme support from the official runtime release. Until now each new runtime needed a manager update first.
- Mods stay on until you turn them off, close Brave or close the manager. They used to stop after eight hours. Needs the next Brave runtime update.
- Mods no longer stop and ask for recovery after a day of heavy tab use. The runtime gave up once its own log passed 256 KB, after roughly 1,000 to 2,700 tab clicks. Needs the next Brave runtime update.
- Closing Brave with mods on is a normal end of the session. It no longer asks you to recover and restart. A real crash is reported as one, and clearing it leaves a closed Brave closed.
- Agreeing to start Brave never closes a Brave window you opened in the meantime.
- Remove the runtime copies that every activation left behind. The newest three sessions and any session that needs recovery are kept.
- Load every bundled font in the packaged app. Its content policy blocked the smallest files.

### Distribution

- Windows x64 only. The scripts for deb, rpm, AppImage and Arch packages are ready, but this release has no Linux packages.
- Includes runtime revision 1 for Brave Release 159.1.101.68. The manager downloads newer runtimes by itself.

## 0.3.0 - 2026-12-23

### Features

- Open a marketplace listing by clicking its icon, description or empty space. Install, Update and Open in Installed keep their own actions. Keyboard navigation uses a single details button with a full-row focus ring.

### Fixes

- Keep the manager in place when a confirmation opens. The background dims without zooming, blurring or moving the page. Reduced motion skips the fade.
- Stable installations check GitHub for newer stable versions and skip prereleases.

### Distribution

- First stable Windows x64 manager release. Beta users can upgrade in **Updates**. The installer remains unsigned.
- Experimental stack themes retain support for Brave Release 159.1.101.68 with the included runtime and 159.1.101.67 with downloadable revision 3.

## 0.3.0-beta.4 - 2026-12-22

### Features

- Select a tab layout and a static theme in **Installed**, then review the entire set before one Brave restart. The theme colors stack drop targets and available stack outlines.
- Resolve competing layouts and theme colors by choosing which mod to keep. Remember a decision for those exact packages or prefer the active mod. Paused mods stay installed.
- Combine one shared surface with one shared accent. The manager checks the resulting contrast before activation. Existing full themes retain both slots.

### Fixes

- Verify each package again after consent. Confirm a themed set only when the runtime reports a ready layout and the approved colors match.
- Restore the complete last confirmed selection for sign-in review. If a member changed or went missing, the manager cannot start a subset automatically.

### Distribution

- Windows x64 Beta includes runtime revision 1 for Brave Release 159.1.101.68. Brave Release 159.1.101.67 can download revision 3 through the manager. Both support stack themes.
- The Windows setup asset is available to the in-app GitHub updater as `BraveModworks-setup.exe`.

## 0.3.0-beta.3 - 2026-12-21

### Features

- Turn mods on or off in **Installed**, review the pending layout change and apply it with one confirmed Brave restart. Only one layout can own the tab strip.
- Follow the actual restart steps, including any wait for Brave to close and confirmation that the selected mod is active. The progress display respects reduced motion.
- Start the installed manager at Windows sign-in and optionally let it open Brave once ready. The last confirmed mod still requires approval. An existing Brave session is left alone.

### Fixes

- Recheck the selected package, store revision and active session before applying staged changes. Cancelling leaves the selection available for review.
- Show runtime compatibility for the installed Brave Release build and reuse verified files during runtime updates.

### Distribution

- Windows x64 Beta with embedded runtime revision 1 for Brave Release 159.1.101.67. Other builds require a matching verified runtime.

## 0.2.7-sdk-preview.1 - 2026-12-09

### Features

- Support multiple regular Brave windows concurrently (up to 32 windows per session), including restored multi-window startups, new `Ctrl+N` windows, independent window closure, window resizing, and per-window fullscreen/minimize/Private-window handling without retiring other open windows.
- Support up to 512 tabs and 255 tab groups per window with compressed overlap row layout when crowded, removing the 32-item row cap and 64px minimum tab width refusal.
- Support mod-declared `maxMembersSetting` (`settings.local`) in native tab policies so mods such as Stack Tabs can expose a configurable per-stack tab cap (2–512) through BraveModworks' Settings page and apply the saved value on activation.

### Fixes

- Preserve embedded runtime revisions against accidental downgrades to older first-party runtime releases.

### Distribution

- Windows x64 SDK native development preview for isolated testing on official Brave 158.1.100.62 with embedded runtime revision 2. Mods are installed separately.

## 0.2.6-sdk-preview.1 - 2026-12-09

### Fixes

- Allow transparent Windows storage filters (OneDrive Cloud Files, Compact OS WOF, NTFS deduplication) while continuing to block symlinks, junctions, mount points, and app-exec links in host state and the preview image picker.
- Add bounded retry/backoff on transient Windows file locks (Defender/AV scans) across manager snapshot persistence, trust cache updates, and Windows setup/uninstall, and accept canonical `\\?\` local disk paths.
- Upgrade pinned file identity verification to 128-bit `FileIdInfo` (ReFS / Dev Drive safe with 64-bit fallback), verify launched browser executables while suspended before `ResumeThread`, drain job children reliably, and fix Windows pipe exit-race and PE section RVA bounds handling.
- Harden the Windows manager and setup entrypoints: single-instance mutex with existing-window focus, explicit WebView2/startup error dialogs, small-screen/high-DPI work-area clamping, shell-safe delayed temp cleanup, optional Desktop folder on uninstall, `brave.exe` + `ProgramW6432` validation in Brave detection, bounded host font enumeration (up to 2,048 families instead of emptying), case-insensitive `.bmsdev` export validation, and cached HTTP client pooling.
- Require verified `policy/revocations.json` during catalog refresh and continue TUF root rotation from the cached verified root metadata.
- Polish the desktop UI across Dark and Light themes and 800×600 viewports: fix CSS focus-outline layering inside wrapped inputs, fix secondary/disabled button contrast and hover states, add themed scrollbars and dialog/select elevation, upgrade mod thumbnails and theme swatches to crisp wireframes, fix narrow-window sidebar expand/collapse and route scroll reset, remove false Brave Beta/Nightly rows in first-run setup, and add Back/Close escape paths on setup failure.

### Distribution

- Windows x64 SDK native development preview for isolated testing on official Brave 158.1.100.62. Mods are installed separately.

## 0.2.5-sdk-preview.1 - 2026-12-08

### Features

- Save opt-in native preview crash diagnostics locally. Export a full report with general events and events grouped by mod, or export diagnostics for a single installed native mod.

### Fixes

- When a native preview is active, Windows setup explains how to stop it and retry before closing the manager.

### Distribution

- Windows x64 SDK native development preview for isolated testing on official Brave 158.1.100.62. Mods are installed separately.

## 0.2.4-sdk-preview.1 - 2026-12-08

### Features

- Download compatible first-party Brave runtime updates automatically. Use the existing **Restart Brave** confirmation to apply the next runtime while keeping the selected mod.
- Check the official release asset sizes and SHA-256 digests, the runtime's matching component hashes, and the exact installed Brave build before offering an update.

## 0.2.3-sdk-preview.1 - 2026-12-07

### Fixes

- Start Stack Tabs with pinned tabs in a supported restored or maximized Brave window. Pinned tabs keep their native positions and behavior while regular tabs can move to a second row.

### Distribution

- Manual Windows x64 SDK development preview for isolated testing on official Brave 158.1.100.62. Mods are installed separately.

## 0.2.2-sdk-preview.1 - 2026-12-07

### Features

- Ask for restart consent before enabling, disabling or switching compatible native SDK previews; close the verified Brave image normally, wait for its processes, and relaunch the selected policy or stock browser.

### Fixes

- Bring the verified Brave window forward before a consented restart, and explain how to respond to Brave's own close-tabs confirmation. A refused close still times out without force-closing the browser.
- Keep the bounded native scope-readiness interval separate from the authenticated startup deadline; retain the signed lease and recovery protections.
- Keep the preview switch synchronized with the confirmed runtime state after cancellation or failure.

- Recover and restart Brave from the manager, keep polling for authenticated completion while recovery is displayed, distinguish failed activation, and avoid phantom recovery after a failed controller spawn. Preserve recovery on uncertain restoration and stop on bounded timeouts.

- Detect manager processes that remain running without a window. Offer explicit, installation-bound process termination after normal closure fails; preserve native-session recovery and unrelated processes.

### Distribution

- Experimental Windows x64 SDK native development preview for isolated synthetic testing on official Brave 158.1.100.62. Manual-download only; everyday-profile and automatic-update qualification remain separate gates. The manager contains no preinstalled mods.

## 0.2.1-sdk-preview.1 - 2026-12-07

### Fixes

- Wait for the Windows executable lock to clear after closing the manager; distinguish persistent file locks from open windows and avoid repeating the close prompt after a failed attempt.
- Update serde_json to 1.0.157 across the SDK and manager to address RUSTSEC-2026-0649 and RUSTSEC-2026-0650.

## 0.2.0-sdk-preview.1 - 2026-12-06

### Features

- Manager update checks on startup and in Settings > About, restricted to strictly newer SDK native preview releases in the shop repository. The setup download is checked against GitHub's published SHA-256 digest and size before operator-approved installation.
- In-app confirmation dialogs for preview-store upgrades, native mod consent and recovery, and manager updates, translated into all supported languages.

### Fixes

- Allow initially maximized browser windows in the SDK-selected runtime at supported DPI and geometry; retain safe retirement and restoration for unsupported presentation changes.
- Detect running manager instances before replacing installed files and offer normal close or manual retry without terminating Brave.
- Recheck native-session and recovery state before starting verified setup; reject malformed, tampered, oversized or wrong-channel updates.

### Distribution

- Separate SDK native development-preview identity; no bundled mods. Targets the pinned official Brave 158.1.100.62 Windows x64 build.
- This experimental, unsigned preview is for isolated synthetic testing only. GitHub-hosted checksum verification is not independent publisher signing. Native activation/restoration and end-to-end update qualification remain separate release gates.

## 0.1.0-sdk-preview.2 - 2026-12-06

### Features

- Dedicated SDK-native Windows manager installer with embedded first-party runtime assets and separate application identity.
- Import independently distributed declarative developer bundles and request authenticated native sessions with explicit consent.
- Pin supported browser images and runtime assets; the preview targets official Brave 158.1.100.62 x64.

### Fixes

- Serialize native session ownership and recovery to the store writer.
- Retain failed restoration state and expose persistent recovery controls.
- Bound Stop and restoration acknowledgment to ten seconds or the remaining lease, whichever is shorter.
- Reject missing or modified runtime packaging inputs.

### Distribution

- Manager setup EXE, notices, build provenance and checksums are independent of mod releases. No mods are bundled.
- Exact source revision: `94439196cc750f10bb48aefaf0c1f4ff0e9ba05d` in BraveModworks core. The installer is published in the shop release without modifying its executable.
- Fourteen CI checks passed (two expected skips). The final installer has not completed live activation/restoration acceptance. This is an unsigned development prerelease for isolated synthetic testing only, not an alpha or everyday-profile release.
