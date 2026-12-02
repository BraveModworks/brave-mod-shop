# Private alpha packaging and acceptance

The **Windows developer preview package** workflow builds an unsigned x64 NSIS installer on a trusted private Windows runner. It uploads the installer and `evidence.json` as a seven-day Actions artifact. The evidence identifies the exact source revision, product, executable, installer size, SHA-256 and Authenticode status.

The workflow uses the source commit of a same-repository pull request when its packaging workflow, Tauri configuration or installer artwork changes. For a development candidate, dispatch the workflow from the trusted candidate branch and confirm the recorded revision matches the intended commit. Record the Actions run and retain the artifact with its evidence before the artifact expires.

The preview installer is per-user. Its installer and Start menu entry use **BraveModworks Developer Preview**, its program is `bms-manager-preview.exe`, and its data identifier is `community.bravemodworks.preview`. The preview retains the standard manager's installer artwork. The preview's data identity separates the mod store and preferences under `%APPDATA%\community.bravemodworks.preview` and the WebView2 data under `%LOCALAPPDATA%\community.bravemodworks.preview`. Use a disposable Windows VM for installation tests and a separate synthetic Brave profile for browser tests.

## Clean Windows acceptance

Use a fresh Windows x64 VM snapshot and a standard user with no existing manager installation or data. Keep host profiles and user folders unmounted. Run the checklist on the exact signed candidate before alpha distribution. An unsigned preview can exercise the installer and manager steps for development.

1. Record the Windows build, WebView2 runtime version or absence, source revision and Actions run. Match the installer name, byte length and SHA-256 against `evidence.json` with `Get-Item`, `Get-FileHash -Algorithm SHA256` and `Get-AuthenticodeSignature`. Verify the trusted first-party publisher and signature for a signed alpha.
2. Run the installer interactively using the default destination. Confirm installation succeeds for the standard user and creates the expected Installed apps and Start menu entries. Exercise cancellation and any WebView2 prerequisite errors in a fresh snapshot. If Windows already includes WebView2, record missing-runtime coverage as pending until tested in a suitable VM.
3. Launch from the Start menu. Complete the first-run setup, verify the manager renders without an error, and confirm Installed shows zero mods before importing any package. Close and relaunch to verify setup persistence. For a development preview, confirm its executable and data directories match the preview identity and the standard manager directories are untouched.
4. Check that the installed application directory contains the project's
   Apache-2.0 license and attribution files under
   `licenses\BraveModworks`.
5. Uninstall through Installed apps. Verify the entry, shortcuts and executable are removed. Record the selected app-data option and whether it retained or removed the preview data as expected. Record any errors and revert to the clean snapshot when done.

## Alpha release gates

- Required CI, dependency and security review pass. Retain the disposable Windows AppContainer qualification as separate release evidence.
- The signed x64 candidate passes clean Windows acceptance. Retain exact source, installer hash, signer, VM test evidence and any blockers.
- The manager connects to the real marketplace and independently verifies the signed catalog and exact release bytes.
- Stacked Tabs and Quick Upload are fetched and explicitly installed separately. Exercise enable, disable, update, remove, restart and revocation with an isolated Brave profile.
- Unsupported browser builds, partial activation, crash recovery and failed restoration return to stock or block further activation. The official Brave updater continues to work.
- First-party signing, trusted catalog publication, independent security review, compatibility evidence and known limitations satisfy the [release channel policy](quality-release.md).

The packaging workflow records development build evidence. Installation, native activation and release approval require separate evidence.
