# Local manager foundation: offline developer preview

`bms-manager` is a portable Rust library for the local manager's persistence and synthetic lifecycle. It deliberately manages **unsigned developer preview candidates**, not installed or authenticated community mods. The production manager still needs an independently reviewed trust client and native capability broker. The crate never launches Brave, opens a profile, accesses the network, extracts arbitrary archives, or executes package content.

## State and transaction contract

- The trusted host supplies a dedicated, absolute, application-owned regular directory. Explicit initialization requires an existing empty directory. Opening a damaged or missing state never reinitializes it. Store and referenced object paths reject symlinks and Windows reparse points. A kernel file lock restricts cooperating processes to one writer; the host must separately enforce ACLs and defend against hostile local processes. The store contains package identities, preview history, and bounded local configuration. Grouped settings can include text or site entries explicitly entered in the form.
- The SDK validates bounded bundle bytes, supplies canonical manifest identity/version, and hashes the actual bytes. The object name is derived only from a validated SHA-256. The object is flushed to a fresh same-volume temporary file and published by hard link without replacing existing bytes. The index is a bounded, checksummed, versioned snapshot containing only IDs, versions, hashes, sizes, revision, safe mode, local preview-version history and schema-validated overrides. A new snapshot is flushed and atomically renamed in the same directory; Unix directories are flushed. Before committing, the manager rereads the current snapshot and refuses external changes or corruption. This provides process-crash transaction isolation on supported local filesystems, not a universal power-loss guarantee on every filesystem or a cryptographic defense against a malicious writer.
- Windows retries preview and application preference snapshot replacement for a bounded interval when the OS reports access denied or a sharing violation. Each retry revalidates the staged and destination paths under the exclusive writer lock.
- The index is the only discovery source. An interrupted operation may leave an unreferenced object or temporary file, which is never discovered as a candidate. Opening validates every referenced object against its index entry and SDK structure. Corruption fails closed, never silently deletes or resets the store. A failed snapshot commit disables synthetic preview and latches the current manager instance in faulted mode until reopened and inspected.
- Import creates a disabled, untrusted candidate. Identical reimport is idempotent. Schema 3 retains the schema-2 last accepted preview identity (ID, canonical stable version, exact digest and size), even when a candidate is removed. Downgrade and same-version/different-bytes replacement are refused across removal, cleanup and reopen. An exact same-version bundle may be imported again; a newer version updates the index and its floor in the same snapshot only after its immutable object exists. The index is capped at 128 candidates, history at 256 distinct IDs, objects at 512 entries, and saved configuration at 256 non-default overrides. The complete snapshot is bounded at 256 KiB. History is never automatically evicted. This is local accidental-rollback protection, not an authenticated installed-version floor, and a hostile writer can replace the entire local store.

## Explicit migration and maintenance

- Schema-1 and schema-2 stores remain readable by the explicit `PreviewManager::migrate_legacy` API only: normal `open` refuses a legacy snapshot without rewriting it. Migration verifies the original checksum, 128 KiB legacy size bound, identity bounds, sorted index and every referenced bundle, increments the revision, preserves safe mode and publishes a complete schema-3 snapshot atomically. It never activates a candidate. All valid schema-2 floors are preserved, including removed IDs; schema 1 can establish floors only for previously indexed entries because removed IDs were not recorded. Do not infer floors from orphan bytes. Neither legacy schema stored overrides, so the migrated configuration uses defaults. Keep the original offline store backed up before migrating if its prior state is important; do not reopen the migrated store with older software.
- `plan_cleanup` is read-only and requires a healthy store with a valid current snapshot and intact indexed objects. It enumerates at most 513 object-directory entries (the normal cap plus one possible interrupted hard-link publication). It lists only regular, SDK-valid, hash-matching, content-addressed bundles that are not indexed. Known interrupted `.pending-<pid>-<sequence>` files are counted but preserved. Unknown entries, links/reparse points, corrupt bundles or missing index objects block cleanup. Root-level pending snapshots and the lock are never included. The plan exposes exact package identities, digests, candidate bytes and the retained pending count; the UI or trusted host must review it before removal.
- `cleanup` refuses while any preview is active. It recomputes the plan under the same exclusive writer lock and requires an exact store, revision, snapshot and candidate match before deleting anything. Each candidate is revalidated immediately before its exact object pathname is removed. No recursive deletion, package-selected path or automatic cleanup. Indexed objects, version history and other files remain unchanged. The report gives logical object bytes removed, not physical disk savings (hard links may retain bytes). A mid-operation failure can leave partial deletion; the report sets `complete` false and the caller must replan before retry. This is safe for the preview cache because deleted objects are not referenced by the index and no production rollback guarantee is attached to them. Unknown/corrupt/pending files require separate reviewed repair; no automatic repair/reset is provided.

For an offline signed test installation, use `OfflineInstallStore::migrate_legacy` with the original pinned root. It verifies the install-store binding and opens the trust cache before migrating the package index. It accepts only schema 2, which preserves floors for removed versions, and all packages remain disabled.

## Synthetic lifecycle

`PreviewManager` exposes `entries`, `preview_floor`, `revision`, `import_preview`, `inspect_preview`, `remove_preview`, `enable_preview`, `disable_preview`, `setting`, `set_setting`, `set_safe_mode`, `preview_layout`, `active_preview`, `migrate_legacy`, `plan_cleanup` and `cleanup`. The trusted host passes the exact displayed candidate digest when requesting a synthetic preview. This binds the action to specific bytes but is **not** production user authorization. The SDK mock validates exclusive layout ownership and setting type/scope/bounds. No active preview or ephemeral mock edits are restored after reopen, any committed mutation, disable, or crash. Safe mode is persisted and must be explicitly cleared; clearing it never automatically enables a candidate. `activation_authorized()` always returns false.

`inspect_preview` revalidates one indexed candidate's bytes and returns its SDK metadata (`name`, `capabilities`, declared `settings`) for display; it changes nothing and is not trust or consent.

The UI and accessibility prototype in [`apps/manager`](../apps/manager/README.md) drives this API from a Tauri window. It shares every limit above.

## Durable preview configuration (schema 3)

- `configured_setting(id, sha256, key)` reads the current saved value or the bundle's declared default, including when disabled or in safe mode. It verifies the current snapshot and exact package bytes and uses a fresh, isolated SDK mock to validate the schema. This does not occupy the active preview slot.
- `configure_setting(id, sha256, expected_revision, key, value)` and `reset_configured_settings(id, sha256, expected_revision)` are explicit trusted-host edits. Use the current displayed revision and exact digest; stale revisions, unknown keys, cross-package digests, unsupported types and out-of-range values are rejected. Non-default boolean and integer values are persisted in the same transaction as the index, sorted by ID and key. Setting a value back to its default removes the override; resetting removes all overrides only for that candidate. Repeating the same configuration is idempotent. A successful mutation stops the active mock; re-enable requires explicit consent. Snapshot corruption detected before a configuration edit faults the writer and stops its preview. These APIs perform bounded synchronous disk verification and commits; the eventual UI must call them on its serialized manager worker, not the browser UI thread.
- On reopen and explicit enable, the SDK revalidates the actual bundle and every saved override against its schema. A checksummed but invalid override is refused, not silently coerced or reset. Reopen never activates anything. `setting` and `set_setting` remain ephemeral active-mock operations; they never change saved configuration. An explicit re-enable of the same bundle starts with its saved configuration, not its ephemeral edits.
- Updating or removing a candidate atomically discards its overrides, even if a new bundle declares identical keys. Exact idempotent reimport retains them; a later reimport after removal starts from defaults. Other mods' configuration, version floors and safe mode are not affected. Configuration in the current snapshot is readable by the local trusted host and anyone with filesystem access; the checksum is integrity checking, not encryption or authentication. Previous interrupted snapshots and user backups can retain old values. Keep credentials and other sensitive values out of preview settings.

### Grouped developer bundle settings

`configured_form_settings(id, sha256)` returns the validated version 2
schema, the current revision, and the bundle's non-default values. The
revision-checked `configure_form_setting` and `reset_configured_form_setting`
operations use the synthetic form validator. Edits to hidden fields are
refused, and resets can clear their stored overrides. The full reset accepts
either schema version. Grouped overrides share the 256-value limit and use at
most 64 KiB of serialized snapshot data. Stores containing only scalar
settings retain the existing schema-3 snapshot encoding.

For a version 2 chrome theme payload, `configured_theme(id, sha256)`
resolves the selected palette from the exact bundle and its saved settings.
After explicit synthetic enable, `preview_theme(private, accessibility_override)`
returns that palette, or stock for a private window or accessibility override.
A saved edit still disables the current preview; it does not silently resume
it. Invalid choices, stale revisions and wrong digests are refused. The
manager does not render or apply the palette to Brave.

For all host policy kinds, `configured_host_policy(id, sha256)` resolves the
selected declaration from a verified unsigned bundle without enabling it.
`preview_host_policy(private, accessibility_override)` exposes only the
active synthetic declaration, with stock fallback for private contexts and
chrome accessibility overrides. A sidebar declaration is not an open panel.
Saved edits stop the preview; neither accessor authorizes native application.

The application-owned store saves grouped values locally in readable form.
It does not auto-fill browser sites, sync values, or apply them to Brave.
Bounded CSS declaration values are saved as inert data, not applied to a
stylesheet or browser. The Windows manager validates selected font families
against a local inventory and preserves their inert names on restart; no font
file paths are accepted or exposed. Use the manager's native picker to select
a PNG, JPEG or still WebP. The manager checks source, dimension and pixel
bounds before decoding and saves a static PNG. The decoder allocation budget is
best-effort; this is not a qualified isolated media renderer. The immutable
local image store is limited to 64 objects and 256 MiB, with an extra staged
name permitted for crash recovery. Asset identities are scoped by bundle
digest and field; only digest-matching content is restored. Original names,
paths and metadata are not stored or passed to mods. Reset, replacement and
removal detach references; the reviewed Storage cleanup deletes unused
images, while interrupted staging files are retained for inspection. CSS,
font and image rendering, live theme matching and Brave shortcut ownership
require trusted host support.

### Profile-scoped local settings

The trusted host must independently establish a stable opaque 128-bit
incarnation key for each regular Brave profile. It must not derive that key
from a display name, path, process ID, window handle or mod-supplied value.
The host creates a `ProfileContext::Regular(ProfileKey::new(key)?)`, explicitly
enrolls it with `register_profile(context, revision)`, and accesses the scoped
configuration with `profile_settings(context)?`. Private, unverified, unknown
and retired contexts are refused. The manager never opens a browser profile
or grants access based on the key itself. This is a host-only Rust API, not
an IPC endpoint or an attestation mechanism.

The existing unscoped API and values are unchanged. Every new namespace
starts from bundle defaults; it never inherits another profile's values.
Scalar and grouped edits use the exact bundle digest, schema validator and
global snapshot revision. The shared 256-override and 64 KiB grouped-value
limits cover every namespace. Successful mutations stop the synthetic
preview. Stale revisions cannot edit any namespace.

A scoped accessor can read grouped settings, resolve an inert local
`MockHost`, configure scalar or grouped values (including host-inventory-validated fonts), reset a field or bundle, or
clear that namespace's settings. Explicit `retire_profile` atomically removes
the incarnation's saved settings and leaves a tombstone. No retired key or
local ordinal can be recycled. The bounded registry retains at most 128
enrollments including retired identities; reaching the limit fails closed.
Reopen revalidates every namespace and its values against the actual indexed
bundle. Updating/removing a bundle clears its overrides across all profiles
and leaves other bundles' settings unchanged.

The schema-3 snapshot adds an optional profile registry and numeric
`profile` field on scoped overrides. Both are omitted from old unscoped
snapshots, preserving their serialization and checksum. Older builds do not
recognize scoped stores; back up before adopting scoped settings.
Profile identity keys and preferences remain local and readable in the
application-owned store. No encryption, synchronization or automated transfer
of unscoped preferences is implied.

The trusted browser adapter that supplies a stable incarnation key and
verifies live regular/private profile identity is not qualified yet. Existing
stock smoke launches use disposable profiles, and daily-profile activation
remains disabled. Profile-aware image resources and native
application require separate review and isolated-browser tests.

## Acceptance and remaining scope

Tests exercise real deterministic SDK bundles, sorted local discovery, exact-digest preview requests, mock settings, exclusive slot conflicts, idempotent import, version replacement refusal, removal, corrupt state/object refusal, path injection, interrupted publication, failed commits, persistent safe mode and abrupt child-process exit/lock recovery. Maintenance tests exercise history across removal/cleanup/reopen, explicit legacy migration, refusal of corrupt or inconsistent snapshots, stale/cross-store cleanup plans, preservation of indexed objects and interrupted files, and hard-link behavior. Configuration tests exercise restart and safe-mode behavior, exact-version and stale-revision refusal, reset/default semantics, removal and update isolation, legacy floor preservation and checksum-valid malformed settings. Linux additionally tests symlink refusal. Windows and Linux CI run the crate tests using pinned Rust. No user profiles or native browser processes are touched.

This is the storage/lifecycle increment of #7. Production work remains: authenticated TUF/manager integration and durable installed-version floors; protected per-user directory/ACL and full recovery strategy; a separate signed-package retention and rollback policy; installation/permission transactions, production settings and broker/stock-browser integration; catalog networking and revocation enforcement; Tauri UI, accessibility and real Windows acceptance. The mock preview never satisfies any of those production gates.
