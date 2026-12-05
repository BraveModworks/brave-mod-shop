# Runtime-selected tab policies (development host)

The SDK is the source of truth for declarative row placement and tab-group
decisions. A first-party adapter translates native observations into the SDK
model and applies the returned intents. A mod does not need its own browser
hooks, native renderer or executable module.

## Package and browser compatibility

An author supplies a normal SDK package with the declared `ui.layout.tabs`,
`ui.layout.rows` and/or `ui.tab-groups` capabilities and an exclusive
`tab-strip` slot. The package's SDK/schema compatibility is independent of
the browser-specific adapter artifact. Updating a qualified adapter need not
change a compatible package or its approval digest.

This development interface does not approve any new browser build. Match
the exact browser image and adapter to the trusted registry, independently
qualify the new build and fall back to stock when unsupported. Do not change
the official browser updater. See [browser compatibility](compatibility.md)
and [adapter registry](adapter-registry.md).

## Host planning boundary

The trusted controller admits the exact verified package bytes and approval
digest for one non-private profile, window and target generation with an
exclusive slot. It obtains these values from verified local state, not from
the mod or the native peer. The package must have a valid tab-group policy.

- `bms_broker::native_tab_group_runtime::TabGroupRuntime` evaluates typed
  group events with fresh revisions and increasing callback sequences.
  Native callbacks and application remain the adapter's responsibility.
- `bms_native_layout::tab_session::TabSession` evaluates row geometry and
  group events from that same admitted package. It does not embed a mod
  or select behavior by package identity. Retirement disables both.
- `bms_supervisor::TabGroupBridge` processes authenticated fixed-size
  group captures and returns the SDK's decision over the private bridge
  protocol. The controller must establish peer identity and session keys
  independently. No arbitrary command or guest endpoint is exposed.

The adapter must capture the native model on its owning UI thread,
translate opaque strip-local IDs and hit targets, and revalidate the
current model, lifetime, grant and user gesture immediately before
applying a result. A failed, stale, malformed or unsupported observation
must never authorize a native mutation. On retirement or transport
failure restore stock presentation and retain completed user-directed
group membership changes. If restoration cannot be verified, stop the
owned isolated preview and retain the recovery latch.

The tab-group capture has 128 bounded tab and group positions. It contains
no URLs, page contents, native addresses, titles, profile paths or
credentials. The row planner continues to enforce its own visible-item
capacity. The existing build-embedded synthetic row preview is a separate
qualification fixture, not the package selection model for released mods.

## Validation

From the repository root with its pinned SDK checked out:

```sh
cargo test --locked -p bms-broker -p bms-native-layout -p bms-supervisor
```

The tests exercise package-selected row placement, dwell, drag feedback,
reorder, group transfer, removal, collapse, remembered selection, ungroup,
badge decisions, motion preferences, scope, digest and revocation. They
admit identical package bytes into independent synthetic adapter sessions
and check that another package can select a different policy. Authenticated
capture/decision tests cover malformed models, direction, replay and
tampering.

These tests do not start Brave or demonstrate live compatibility. The
first-party native UI adapter, authenticated OS transport, manager package
activation, stock restoration and live qualification on multiple exact
Brave builds remain separate work. The mod contract and public SDK package
format are unchanged.
