# Private alpha packaging and acceptance

The **Windows developer preview package** workflow builds and verifies an x64 setup EXE on standard GitHub-hosted Windows. The setup EXE is the manager binary itself, built by `apps/manager/scripts/package-windows.ps1`, so the workflow checks that both have the same SHA-256. For private runs, it checks repository visibility again before uploading the setup EXE and `evidence.json` as a seven-day Actions artifact. The evidence records the exact source revision, product, executable, setup size and SHA-256.

For private runs, the workflow uses the source commit of a same-repository pull request when its packaging workflow, packaging script, setup code, Tauri configuration or icons change. For a development candidate, dispatch the workflow from the trusted candidate branch and confirm the recorded revision matches the intended commit. Record the Actions run and retain the artifact with its evidence before the artifact expires.

To check the Windows build in the public repository, manually run the workflow on a project branch. A successful `Record exact setup evidence` step confirms the source revision and that the setup matches the built executable. Public runs leave the setup EXE and evidence on the disposable runner.

The preview setup installs per user into `%LOCALAPPDATA%\BraveModworks Developer Preview`. Its setup window, Settings › Apps entry and Start menu shortcut use **BraveModworks Developer Preview**, its program is `bms-manager-preview.exe`, and its data identifier is `community.bravemodworks.preview`. Running it over an earlier NSIS-based preview install updates that install in place and replaces its uninstaller. The preview's data identity separates the mod store and preferences under `%APPDATA%\community.bravemodworks.preview` and the WebView2 data under `%LOCALAPPDATA%\community.bravemodworks.preview`. Use a disposable Windows VM for installation tests and a separate synthetic Brave profile for browser tests.

## Clean Windows acceptance

Use a fresh Windows x64 VM snapshot and a standard user with no existing manager installation or data. Keep host profiles and user folders unmounted. Run the checklist on the exact setup EXE planned for alpha distribution.

1. Record the Windows build, WebView2 runtime version or absence, source revision and build provenance. Match the setup name, byte length and SHA-256 against the build evidence with `Get-Item` and `Get-FileHash -Algorithm SHA256`.
2. Run the setup EXE using the default destination. Confirm installation succeeds for the standard user without an elevation prompt and creates the expected Installed apps and Start menu entries. Confirm the installed program has the setup EXE's SHA-256. Exercise cancellation, an open manager during setup, and any WebView2 prerequisite errors in a fresh snapshot. If Windows already includes WebView2, record missing-runtime coverage as pending until tested in a suitable VM.
3. Launch from the Start menu. Complete the first-run setup, verify the manager renders without an error, and confirm Installed shows zero mods before importing any package. Close and relaunch to verify setup persistence. For a development preview, confirm its executable and data directories match the preview identity and the standard manager directories are untouched.
4. With the manager open, run setup again and choose Update. Confirm setup
   asks whether to close the manager automatically or manually before changing
   files. Cancel and confirm the manager and installed files remain unchanged.
   Repeat with manual closure and Retry, then with automatic closure. Confirm
   a blocked close offers explicit end-process consent. Exercise a headless
   installed manager process and confirm cancellation leaves it untouched,
   while consent closes only that exact process and resumes installation.
   In the SDK native preview, run setup with an active session. Confirm setup
   asks to stop the session and leaves the manager open. Stop it through the
   manager, then retry, let setup close the manager and confirm the update
   completes.
   Close the manager window with a session active. Confirm the manager's icon
   stays in the notification area, the mods stay on in Brave, and both the icon
   and the Start menu shortcut bring the window back. Close the window again
   and confirm setup can close the manager from there. Confirm **Quit** in the
   icon's menu ends the manager and turns the mods off.
   Hold a temporary exclusive lock after the manager window closes:
   setup should wait for release and resume without prompting again, or report
   the persistent lock after the bounded wait. Confirm other installed editions
   and Brave remain open. Check the installed executable hash after the update.
5. Check that the installed application directory contains the project's
   Apache-2.0 license and attribution files under
   `licenses\BraveModworks`.
6. Uninstall through Installed apps. Verify the entry, shortcuts and executable are removed. Record whether **Also remove my mods, settings and downloaded packages** was selected and whether the preview data was kept or removed as expected. Record any errors and revert to the clean snapshot when done.

## Alpha release gates

- Required CI, dependency and security review pass. Retain the disposable Windows AppContainer qualification as separate release evidence.
- The x64 candidate passes clean Windows acceptance. Retain the source revision, setup hash, VM test evidence and any blockers.
- The manager connects to the real marketplace and independently verifies its catalog and exact mod release bytes.
- Fetch and explicitly install Stack Tabs and Quick Upload as separate packages. Exercise enable, disable, update, remove, restart and revocation with an isolated Brave profile. For Stack Tabs, verify that the active group appears on a second row and that disabling the mod restores stock tab layout.
- Unsupported browser builds, partial activation, crash recovery and failed restoration return to stock or block further activation. The official Brave updater continues to work.
- Trusted catalog publication, independent security review, compatibility evidence and known limitations satisfy the [release channel policy](quality-release.md).

The packaging workflow records development build evidence. Installation, native activation and release approval require separate evidence.
