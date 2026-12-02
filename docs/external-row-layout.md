# External mod row-layout boundary

The pure Rust host planner (shared through the SDK) accepts bounded placement intents for existing,
opaque UI items. Each intent specifies row, preferred/minimum width, row
height and gaps. It produces deterministic rectangles, preserves item order
within each row, preserves fixed-width items, shrinks flexible items within
bounds, and rejects duplicates, invalid rows and insufficient space. A
rejected plan yields no layout; the future native host must keep stock
behavior.

The planner does not select an active group, interpret tab membership, open or
close tabs, change group state, or perform any native calls. It has no
built-in tab-stacking policy or automatically activated mods. Group selection
and other mod-specific decisions belong to separately distributed mods.

The offline row_plan example accepts one bounded synthetic JSON intent over
stdin and emits a plan or exits nonzero. Its input is NOT a new mod package
format or a production IPC capability. It exists to test the host geometry
boundary independently of the package manager and browser adapter.

A separate reference mod repository can generate synthetic intents and
exercise them against this tool. Production packages must use the signed
catalog and standard package/SDK validation; do not execute repository
source or accept arbitrary native DLLs. Fresh shop installs must have zero
installed or enabled mods. Only trusted generic adapter operations belong
in the core. The source-only SDK examples are development fixtures, not
bundled installations.

## Required before live integration

- The [experimental SDK/broker row capability](row-capability.md) now
  implements synthetic scoped handles, model revisions, grants and
  exclusive slot arbitration. Real native handle ownership and live
  model revision integration still require independent verification.
- Reconcile current native group/layout behavior and unfinished fixes; audit
  source/dependency licenses and per-build bindings before reuse.
- Ensure all real UI operations run on the browser UI thread; revalidate
  native lifetime and membership, and restore stock layout on failure,
  disable or uninstall. Verify accessibility, resizing, overflow and drag
  behavior in disposable profiles.
- Establish actual mapped-image/peer attestation and protected trust
  provisioning before activating a native adapter.

No browser code is loaded by this increment. The existing SDK and broker
contracts are unchanged; the fixture is not an installable mod.
