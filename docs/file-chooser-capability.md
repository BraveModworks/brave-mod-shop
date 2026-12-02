# Host-owned file chooser policy (offline alpha)

The declarative SDK accepts a distinct file-chooser.json entry, the exact
ui.file-chooser declaration and the exclusive file-chooser slot. It may also
declare settings.local with a fixed [grouped settings v2](https://bravemodworks-docs.rrmtools.uk/reference/grouped-settings/)
schema for offline developer previews. It does not accept arbitrary paths,
file access grants or executable payloads. The unsigned BMSDEV02 developer
format contains five bounded UTF-8 slots in order: manifest, file chooser policy, optional settings,
README, LICENSE. BMSDEV01 remains byte-for-byte compatible for layout mods.
Older validators must reject BMSDEV02. This is not a catalog or install format.

The policy toggles whether the **trusted host** can offer recent completed
downloads, explicitly requested clipboard images, and explicitly requested
copied files. Suggestions are bounded to 24; the host supports at most 16
selected files and always retains Browse and Cancel. It cannot contain file
names, locations, clipboard values, commands, browser IDs or network endpoints.
No background clipboard inspection is authorized.

The synthetic ChooserSession checks independent consent and profile/window
scope. It requires a trusted user gesture, rejects private windows and
directory/Save As requests, coalesces duplicates and invalidates superseded
generations. A scope-bound token is consumed exactly once; navigation/revoke
returns only the token that needs cancellation. A stale or invalid choice
cannot authorize data access. The model accepts source/count only; it does
not prove that a browser actually completed a request or grant a guest access.
All input IDs and generations must be supplied by an attested native adapter.

The guest broker explicitly rejects these packages. The offline mock and
unsigned pack/verify tools do not activate them. Catalog ingestion and signed
distribution remain separate gates; current catalog review still refuses
file chooser bundles with settings. Do not submit BMSDEV02 to an older catalog.

Real integration requires independently reviewed exact-build adapter identity,
trusted active-window/frame/profile lifetime checks, actual completed-download
metadata scoped to the profile, explicit clipboard source actions, Chromium's
original accept/security checks and exactly-once native completion/cancel or
stock Browse fallback. The host owns any materialized clipboard image until
the browser releases it; no paths or contents are sent to guests, logs, telemetry
or services. A malformed request, private window, unsupported build, shutdown
or grant revocation must fall back safely. Native activation is not implemented.

See [host-owned runtime boundary](chooser-runtime.md) for digest-scoped
consent and native callback coordination. Actual Brave activation remains gated.
