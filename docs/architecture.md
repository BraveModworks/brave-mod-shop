# System architecture (proposed)

## Component boundaries

    BraveModworks desktop manager
          | signed packages / policy / local settings
          v
    Rust supervisor + compatibility service
          | authenticated local IPC; per-mod capabilities
          v
    Isolated guest worker(s) / declarative evaluator
          | validated intents only
          v
    Rust capability broker / layout arbiter
          | typed, bounded native UI commands
          v
    First-party C++ native UI adapter (exact audited browser build)
          | browser UI thread only; no guest code in browser
          v
    Official Brave browser

The guest and UI adapter are distinct trust domains. The supervisor owns process lifecycle, package verification and recovery; the broker owns enforcement, opaque handles, policy and conflict arbitration. The native adapter is trusted computing base and has broad process privilege by nature; it is never distributed as a community extension point. Use the minimum native interface; prefer supported APIs whenever sufficient. Native integration is experimental and may be impossible on some builds. Never bypass platform/browser protections to force it.

## Technology choices

- Rust supervisor, broker, package verifier and CLI. Rust/C++ FFI kept small, versioned, panic-free at boundaries.
- C++ adapter for browser-native layout and tab commands; only reviewed first-party modules. Source audit and pinned third-party dependencies required.
- JSON declarative layout and settings schema first; guest runtime candidate: WebAssembly with explicit imports, no default WASI/network/files, outside the browser in a restricted worker. Evaluate runtime, OS isolation, resource accounting and broker before adopting. TypeScript tooling can generate manifests and provide mock APIs; TypeScript runtime is a later experiment, not a promise.
- Desktop manager implementation to be selected after a lightweight Windows UI/accessibility prototype. Avoid a large always-running web runtime without measured benefit.
- Static signed catalog and release-hosted packages initially; no server or database required. Evaluate public repository releases/static hosting at beta.

## Process lifecycle

1. Manager resolves enabled packages and grants; verifies signatures, hashes, versions, dependencies, conflicts and compatibility.
2. Supervisor checks actual browser image identity and exact adapter support; on unknown build offers unmodified Brave. Do not alter installed binaries, updater, protections or registry security settings.
3. Start only the authorized browser instance. Isolated synthetic profile is mandatory for early preview.
4. Load only audited first-party integration where permitted; establish authenticated local endpoint scoped to this run and expected processes. Reject stale peers, malformed frames and incompatible protocols.
5. Activate declarative and guest mods after capability grant; serialize native UI work on the browser's UI thread, coalesce events, bound queues and avoid reentrant model mutation.
6. On mod disable, revoke capabilities, cancel queued work, release subscriptions and recompute native layout. If safe live unload cannot be proven, restart unmodified.
7. On unexpected failure, quarantine suspect mod set, record minimal local error codes, restore last-known-good config, and offer stock launch. No automatic crash loops.

## UI ownership and composition

Browser model is authoritative. Mods receive synthetic opaque window/group/tab handles scoped to a session; no raw pointers or process memory. Read-only UI geometry/events are opt-in and bounded. Layout slots have deterministic owners, explicit ordering and capability checks. Incompatible claims (e.g. two exclusive tab strip owners) prevent simultaneous activation; the manager explains the conflict. A mod cannot intercept security indicators, permission prompts, certificate warnings or browser updates.

## Mod settings and appearance ownership

The manager owns the settings interface and presents validated declarative
controls. The SDK and supervisor own value validation, storage scope and
capability checks. A mod defines its own option names, default values and
appearance/behavior within the capabilities it is granted; no mod-specific
settings code belongs in the manager or core. Typed settings-to-renderer
bindings must be reviewed per capability, not per mod. The offline host policy
preset contract accepts arbitrary author-defined choices across all five host
policy kinds and validates every alternative. Fixed native consumers reject
settings-bound policies until separately qualified. This does not
permit arbitrary CSS, script, native code, or changes to protected surfaces.
The manager owns a durable registry of enrolled profile incarnations and
isolated settings. Trusted assets, verified live Brave profile identity,
native application and sandboxed guest behavior remain separate gates.

## Intended source tree

    crates/supervisor/          Rust lifecycle and recovery
    crates/compatibility/       Exact identity and signed adapter selection
    crates/broker/              Capability checks and typed IPC
    crates/package/             Manifest validation and verified installation
    crates/guest-host/          Restricted worker and limits
    crates/cli/                 Dev, lint, pack, verify, mock-run
    native/bridge/              First-party C++ bridge and generated bindings
    sdk/                        Pinned standalone SDK submodule and its schemas and fixtures
    apps/manager/               Desktop manager
    catalog/                    Metadata/submission schema and review tools
    tests/                      Unit, integration, adversarial and UI fixtures
    docs/                       Architecture decisions and contributor docs

Directories are planned, not implemented. Keep private browser data and real profiles out of fixtures.

Mods, including the first-party reference tab-stacking mod, are maintained
and released in independent repositories. Fresh installations have no
installed or enabled mods. The manager discovers approved repository releases
through the signed catalog and installs only verified packages after an
explicit user action; it never executes repository HEAD. The core contains
generic audited adapter capabilities, not built-in mod behavior. See
[external row-layout boundary](external-row-layout.md) for the first
offline geometry interface.
