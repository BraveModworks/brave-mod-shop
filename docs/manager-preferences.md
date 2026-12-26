# Application preference storage (v1)

The Rust manager owns application preferences separately from preview package
state. The storage API in `bms_manager::preferences` advances #53 and the
preference portion of #50; it is not an engine, updater, or browser launcher.

## Wire contract

A valid JSON preference document has two groups. This example includes both optional desktop fields:

```json
{
  "appearance": {
    "theme": "dark",
    "density": "compact",
    "reducedMotion": "system",
    "collapseNarrowSidebar": true,
    "locale": "en-US",
    "sidebarCollapsed": false,
    "discoverSort": "updated"
  },
  "updates": {
    "mode": "notifyOnly",
    "frequency": "onOpen"
  }
}
```

- Theme: dark, light, system. Density: compact, comfortable. Reduced motion:
  system, always, never. The interface offers `en-US`, `pt-PT`, `es`, and `de`
  for navigation, Settings, Updates and grouped mod settings controls. The manager README describes translation coverage.
- Optional desktop fields are `sidebarCollapsed` (default false) and
  `discoverSort` (updated or name, default updated). Missing values remain
  absent when serializing v1 snapshots so previous checksums still verify.
- Update mode: installCompatible, downloadThenAsk, notifyOnly, disabled.
  Frequency: onOpen, daily, sixHours. The desktop manager uses them only to
  decide when to look for newer marketplace versions while it is open. Daily
  also checks after the detected Brave Release changes. Disabled suppresses
  automatic checks; a check the user starts still runs. It must never suppress
  revocation checks required for an explicit trusted operation.
- The desktop offers notifyOnly and disabled. It treats installCompatible and
  downloadThenAsk as notifyOnly: there is no unattended download, automatic
  installation, compatibility override, or native activation.
- Unknown or duplicate fields, missing required fields, and invalid enum values are rejected.
  No unsigned install, signature override, unknown-build activation,
  permission bypass, network origin, profile path, telemetry or account setting
  is exposed. Pausing unsupported mods remains mandatory, not a preference.
- The returned `PreferenceSnapshot` carries schemaVersion 1 and a monotonically
  increasing revision bounded to exact JavaScript integers.

## Manager and UI integration

The trusted host chooses a dedicated application-owned regular directory,
separate from the preview store and retained independently of UI installation.
It explicitly calls `PreferenceStore::initialize` for a new empty directory or
`PreferenceStore::open` for an existing store. Never silently reinitialize an
existing, partially initialized or corrupted directory. Host ACLs and the
application's data-directory policy remain necessary: this is not protection
against a malicious local writer.

`snapshot` rereads the bounded, checksummed snapshot and rejects external
changes. `replace(expected_revision, preferences)` validates the current
revision and commits before reporting success. An unchanged edit is idempotent;
stale edits are refused. `reset(expected_revision, group)` resets appearance,
updates, or both; no package or browser data is removed. The host may expose
these typed requests through narrow validated IPC. No paths are received from
the webview. Do not expose raw diagnostics as localized end-user copy.

Snapshots reuse the manager's exclusive writer lock, same-directory staging,
flush, and atomic replacement. Missing, unsupported, oversized, or corrupted
state fails closed. Failed mutations caused by I/O or external changes latch
the writer until reopen. As with the preview manager, the checksummed format is
for corruption detection, not adversarial authentication, and power-loss
guarantees depend on the filesystem. The host must choose a trusted path;
reparse points and symlinks are rejected. There is no remote sync, logging,
analytics, browser access or new dependency.

## Remaining work

The desktop UI stores settings here, including manual sidebar collapse and
Discover sort. The one-time webview migration imports those two supported
choices when absent and keeps the already-stored native settings. The webview
copy is removed after the app successfully reads the native snapshot and
writes any migrated choices. Browser demo preferences remain browser-local.
The desktop reset command requires the exact confirmation `RESET` to reset all
manager preferences. Per-page reset continues to use the corresponding group.

Engine lifecycle, managed profiles, storage relocation, backups, or a broader
app-data reset require further integration. Keep issues #50 and #53 open.
Native-window reinstall behavior and the mod update schedule remain unqualified
on Windows.
Requested update preferences carry no installation authority.
