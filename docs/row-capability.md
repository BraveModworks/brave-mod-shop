# Experimental row-layout capability

This alpha connects the SDK's generic row geometry to the synthetic capability
broker. It is not a native adapter or production guest runtime. No browser
process, browser data, or mod installation is accessed by this implementation.

## Declare and grant separately

A validated declarative manifest may include both ui.layout.tabs and
ui.layout.rows, plus settings.local only if its settings schema is present.
The broker requires an explicit trusted LayoutRows grant AND LayoutTabs.
Declaration is not consent. The fixed layout.json and existing exclusive
tab-strip slot remain required; the ordinary mock host still uses the
static dimensions only. No new executable entry or package format is added.

The pure geometry implementation lives in the SDK so the broker need not
depend on the Windows supervisor; the supervisor re-exports the same planner
for its existing fixture tool.

## Snapshot and intent

The existing authenticated guest channel and strict version-1 request
envelope are reused (including request IDs, bounded 1 KiB bodies, session
handle, rate limits and fail-closed transport revocation).

- readRows with the current window handle returns kind rows and a snapshot
  containing revision and model. The trusted synthetic host supplies widthPx,
  heightPx, gapPx, rowGapPx and an ordered items array (1 to 32 entries).
  Each entry is a compact tuple [preferredWidthPx, minWidthPx, flags, group].
  Flags: bit 0 primary-only, bit 1 active, bit 2 group header, bit 3
  collapsed header (its native members are not visible). A primary-only
  item must have equal preferred/minimum widths. Group zero is ungrouped;
  nonzero group ordinals are snapshot-local. A header is primary-only,
  not active, and has a unique nonzero ordinal. An expanded header has
  at least one visible member; a collapsed header has none.
  At most one item is active. No stable browser IDs, text, URLs, pointers,
  profile data or private-window state are exposed.
- claimRows with handle, revision and rows supplies exactly one row ordinal
  (0 to 3) per snapshot position. It cannot change the item count, order,
  geometry inputs or fixed items. All occupied rows must be contiguous
  starting at zero; host geometry must fit. The host computes the plan and
  arbitrates the same exclusive slot as claimLayout. The response is the
  usual layout snapshot with current revision. The actual rectangles are
  available only to the trusted host via the synthetic row_plan API.
- releaseRows with handle and revision releases the caller's row claim
  and restores stock layout. It cannot release another session's slot or
  a single-row claim. A trusted revoke or disconnect also restores stock.

A trusted model replacement advances the shared revision even for identical
metadata, discards the previous row claim and publishes the coalesced layout
event to eligible subscribers. Invalid or absent topology removes row access
until a valid replacement. Old revisions, wrong handles, invalid assignments,
overflow and competing claims are rejected without applying new geometry.
An ordinary rejected guest request does not revoke an existing valid claim;
the trusted host can revoke on fault. Authenticated transport failure revokes
the session. These are synthetic transitions, not verified native restoration.

The v1 native ABI accepts up to 32 visible items per snapshot, while the v2
multi-window runtime ABI and pure geometry planner (`plan_rows_compressed`)
support up to 512 items and 255 tab groups per window, compressing crowded rows
evenly across the available width instead of clipping or rejecting. JavaScript
author tooling must reject revisions beyond safe
integer precision, rather than rounding a revision.

## Author verification

The separate reference policy can consume the snapshot and return
{revision, rows}. The offline fixture example row_broker_fixture emits one
synthetic authenticated snapshot, accepts one bounded JSON intent on stdin,
and reports the resulting plan and post-disconnect stock state. The fixture
owns the actual broker/channel and uses synthetic public windows only. It is
not a guest process authentication mechanism or a mod loader.

Validation: 143 Windows Rust workspace tests (three internal child fixtures
ignored by the normal harness and invoked by their parent tests), nine
independent Node author tests including the Rust geometry fixture and
authenticated broker roundtrip, stale revision refusal and revoke; formatting
and Clippy passed. No native code or user profile accessed.

## Integration gates

The [native visible-row ABI](native-row-abi.md) now provides a statically
linked geometry interface for a trusted development adapter. It does not
yet connect broker-authorized snapshots or assignments to live views.

The trusted host can publish a visible projection with a window-local
generation and opaque view lifetime tokens using publish_native_rows.
resolve_native_rows only returns an authorized complete plan for a matching
fresh observation and current broker revision. The host must not transmit
those lifetime tokens to guest code. See
[native row projection](native-row-projection.md). No browser callbacks
are connected yet.

Actual native model revision/handle ownership, private-window exclusion,
trusted adapter provenance, production package verification and explicit
installation remain required before connecting to real Brave. The host
must revalidate live identities and UI-thread lifetime before applying
any plan, restore native stock behavior on failure and independently test
layout transitions, DPI, accessibility, overflow and drag semantics. Mod
repositories distribute their own signed releases; the shop contains no
preinstalled mod or bundled mod-specific policy.

## Semantic hook subscriptions (development host)

A mod with explicit tab and row layout grants may subscribe to the semantic
`tab-strip.rows` hook via a bounded authenticated request with
`op: subscribeHook`, its scoped `handle`, and `hook: tab-strip.rows`.
Use `unsubscribeHook` with the same fields to cancel. Unknown hook names,
raw symbols, mismatched handles and missing grants are refused.

The trusted host uses `Broker::take_hook_event` to drain the current
`bms_sdk::hooks::BrowserHookEvent` for the authenticated session. A new
subscription schedules one initial observation; subsequent native model
publications coalesce into one pending notification. An absent model means
keep stock. The event never contains native lifetime tokens. Use the SDK's
`claim_rows` helper and the existing revision-bound `claimRows` action to
request placement; authoritative broker checks still apply. Session revoke,
disconnect and window closure discard pending notifications.

The broker hook boundary is not a native event transport or executable mod
runtime. Actual delivery, verified native adapter callbacks, UI-thread
application, stock restoration and live qualification remain separate gates.

## Package-defined policy reconciliation

A row-enabled layout package may declare an ordered `rowPolicy` in
`layout.json`. The trusted host selects its explicitly granted session and
calls `Broker::reconcile_declared_row_target` from a native model callback.
The broker verifies the scoped target and exclusive slot, observes the model,
and evaluates the validated package rule. It independently checks row fit and
the current revision through the same claim path used by manual row requests.
A second observation guards a new claim before the adapter commits geometry.
A new generation during that observation restores stock; the next callback
may evaluate it. Policy sessions cannot replace their declared rules by
issuing manual layout or row mutations. They can still read scoped models.

No matching rule, unavailable geometry, conflict or insufficient space can
authorize a partial assignment. Revocation clears claims; the caller must
reconcile stock on disable and stop the owned preview if restoration fails.
A fault retires the window and grants using the existing recovery path.
The host selects one session explicitly; the broker never chooses a winner
by package order. This integration is tested with synthetic native targets,
not with a real Brave window or signed package.

For cross-repository offline tests, build `cargo build --locked -p bms-broker --example declared_row_fixture`. Run the fixture with a verified unsigned developer bundle path and a bounded JSON array of synthetic row models on stdin. It returns each row assignment and verifies stock restoration after revoke. It never starts Brave.

The [runtime-selected tab policy session](native-tab-session.md) combines
the SDK row planner and tab-group decisions for one approved package and
native scope. It is a trusted host development interface, not live browser
activation. Packages do not need to be embedded in the adapter.
