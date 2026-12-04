# Synthetic capability broker and guest boundary (v0.1)

The `bms-broker` Rust crate implements a synthetic, in-memory policy model.
It is deliberately **not a native adapter, authenticated IPC transport, WASM
runtime, production sandbox or permission to execute community code**. It
depends on the validated offline SDK rather than a real browser. The
supervisor's trusted native-bridge protocol is a separate boundary.

## Trust boundary and data flow

- A trusted host validates a package, determines compatibility and obtains
  explicit consent. For this prototype the package is a validated offline
  developer fixture. A guest cannot create sessions or choose grants. A
  host-owned, random 128-bit session key binds requests to the caller.
- A session is attached to one synthetic public window. The host issues a
  random 128-bit opaque handle; scope is checked against that session, not
  against a guest-supplied mod identity. Private windows are never registered.
  Closing a window invalidates its sessions. Disable/revoke removes grants,
  settings, subscription and pending events and restores stock layout if the
  session owned the slot. Session keys never appear in guest JSON.
- Guest inputs are bounded JSON bytes; replies contain only numeric synthetic
  layout geometry/revisions, schema-validated local setting values or typed
  errors. No URLs, tab titles, history, credentials, private-window state,
  files, network, arbitrary commands, native pointers or browser profiles are
  accepted or exposed. Settings are per synthetic session and initialized
  from defaults; no persistence, telemetry or logging of request content.
- The host receives coalesced layout events, scoped to a subscribed session.
  There is no guest polling operation. Trusted transport must deliver events
  only to the owning peer; one pending event per subscription is retained.

## Experimental operations

Trusted consent can grant `LayoutTabs` (declared `ui.layout.tabs`),
`SettingsLocal` (requires declared settings schema), and the synthetic
`LayoutEvents` companion to `LayoutTabs` (separately opted in by the host;
not a production manifest capability). A session with no grant has no access.
The separately declared and granted experimental `LayoutRows` capability
is described in [row-layout capability](row-capability.md). All other
capability candidates remain unsupported.

A version-1 frame contains only `version: 1`, nonzero, strictly increasing
u64 `requestId`, and the typed `action` object. Session identity is supplied
by a trusted transport adapter, never parsed from the frame. Unknown or
duplicate fields, unknown actions, invalid types, malformed/trailing JSON and
unsupported versions are rejected. For example, after host issuance:

```json
{
  "version": 1,
  "requestId": 1,
  "action": {
    "op": "claimLayout",
    "handle": "<32 lowercase hexadecimal digits issued by host>",
    "revision": 1,
    "tabHeightPx": 32,
    "tabGapPx": 2
  }
}
```

| Action | Required grant | Checks |
| --- | --- | --- |
| readLayout | LayoutTabs | Scoped handle |
| claimLayout | LayoutTabs | Scoped handle, current revision, 28-48 height, 0-8 gap, exclusive slot owner |
| readSetting | SettingsLocal | Declared key in own namespace |
| writeSetting | SettingsLocal | Declared key, valid type and bounds in own namespace |
| subscribeLayout | LayoutEvents | Scoped handle, explicit subscription |
| unsubscribeLayout | LayoutEvents | Scoped handle, drop pending event |

Successful mutation increments layout revision when state changes. A second
owner is rejected, not silently overridden. Only explicit revocation or
trusted window closure relinquishes ownership. Duplicate/older valid request
IDs (including denied valid envelopes) cannot replay operations. Failed
validation does not alter layout or settings. Settings are independent of
layout in this version. No native geometry or accessibility guarantee.

## Bounds and abuse handling

- Maximum 1 KiB per request, 16 windows and 32 active sessions.
- Monotonic host-supplied milliseconds; backwards time fails closed. Each
  active session has a 16-request burst and one credit per 100 ms; global
  admission has a 128-request burst and one credit per 10 ms. Malformed
  messages and unknown peers consume global admission; active peers also
  consume their own credits. Real transport must additionally bound connection
  admission and read frame lengths before allocation.
- Settings and handles are bounded by validated SDK and window/session caps.
  One coalesced event per subscribed session; no unbounded queue or polling.
- The data-only worker prototype accepts at most 16 KiB of JSON with at most
  16 bounded request frames. It interprets only a finite sequence of messages
  through the broker. It has no loops, imports, guest execution, ambient I/O or
  access to the host clock. It stops on first denial; prior accepted operations
  are not a transaction. The host can revoke the session to restore stock.
  This demonstrates a restricted declarative evaluation path, **not OS
  confinement of an executable guest**.

## Authenticated guest connection and Windows isolation probe

The experimental guest channel uses a new random 256-bit HMAC-SHA-256 key for
each privately bootstrapped connection. The host binds it to one trusted
broker session; the guest cannot select a session in the wire format.
Authenticated packets include a protocol/version prefix, direction and
strictly ordered u64 sequence, a bounded body and a 32-byte tag. Requests and
responses have distinct direction tags. Authentication failures, invalid
lengths and transport replay close the channel and revoke its broker session.
The guest accepts at most one outstanding request. Authentication does not
replace the permission, scope, replay and resource checks inside the broker.
Keys are never passed via command line or environment. The protocol does
not encrypt public synthetic layout or setting data. Real connections must
have one owner per session, revoke on disconnect or timeout and never reuse
key/sequence material.

The explicit Windows-only example `windows_isolation` is a first-party
synthetic launcher, not an arbitrary guest launcher. Build both examples with
`cargo build --locked -p bms-broker --examples`. The launcher starts a copy of
the separate `windows_worker_fixture` executable (without launcher/profile
management imports) suspended with an AppContainer SID, no capability SIDs, explicit
inheritance of exactly two anonymous-pipe ends, and a child-process
restriction. It verifies the token and job assignment before resume. The job
has a single-process limit, 64 MiB committed memory limit, one second of user
CPU time, no breakaway and kill-on-close. Only synthetic test inputs are used.
The harness exercises actual HMAC request/reply, replay and tamper rejection,
revocation, denied access to a synthetic DACL-protected file, a loopback-only
listener (explicit denial or bounded timeout, with no worker connection and
successful host control connections before and after), a parent process and an unlisted inheritable event, blocked child
creation, memory exhaustion and forced timeout/CPU termination. The example
uses no real browser files, account data or external network target.

The dedicated Windows CI job creates and deletes a uniquely named temporary
AppContainer profile only on an approved disposable hosted Windows runner.
GitHub-hosted Windows is the default (`--hosted-ci`). A private same-repository
workflow can opt into Avrea's fresh Windows Server 2025 VM with `CI_USE_AVREA=true`
when `CI_WINDOWS_FALLBACK` is set to a value other than `blocked`
(`--avrea-ci`, fixed `avrea-windows-2025-2-vcpu` label). The mode checks the actual
CI environment and recognized provider runner identity, never overwrites the
runner environment, and does not accept persistent Desktop-B workers. The
provider's one-job VM isolation and actual job metadata must be reviewed;
environment checks alone are not an attestation. See [Avrea runner isolation
and labels](https://docs.avrea.com/runners/). A derived SID
alone does not register the profile required by the documented Windows
launch sequence. On a persistent Windows runner, build both examples, then run
`cargo run --locked -p bms-broker --example windows_isolation -- --fixture-only`.
This checks the exact protected DACLs of the synthetic directory, worker
executable and secret fixture, then verifies cleanup. It does not launch a
worker, create a profile or qualify process isolation. The separate
`appcontainer` CI job must pass the full probe before isolation qualification.
Neither mode falls back to an unrestricted process. ACLs are assigned only at
creation of task-owned fixtures; no system or existing project ACLs, loopback
exemptions or browser security settings are changed. See Microsoft documentation for
[AppContainer isolation](https://learn.microsoft.com/windows/win32/secauthz/appcontainer-isolation),
[launching an AppContainer](https://learn.microsoft.com/windows/win32/secauthz/implementing-an-appcontainer),
[explicit inherited handles](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)
and [job objects](https://learn.microsoft.com/windows/win32/procthread/job-objects).

## Future executable-worker integration gate

Before adopting a WASM runtime, compare maintained runtime implementations,
security updates, fuel/memory/table/stack bounds, interruption, import
allowlist and host-call accounting. Instantiate with no ambient WASI,
filesystem, network, clocks, subprocesses or browser access. Only a reviewed,
typed broker message interface may be exposed.

The Windows probe is limited to its controlled fixtures. Regular AppContainer
can still access resources granted to All Application Packages; it does not
prove that every host resource is inaccessible. Production requires reviewing
least-privileged AppContainer (LPAC), executable and dependency provenance,
package staging, explicit filesystem/registry/COM/network policy, per-peer
transport identity, resource controls, and secret non-exposure across those
boundaries. A job object alone is not a sandbox; a runtime without imports
alone does not contain an exploited engine. Deny start if any isolation
prerequisite is absent. The privileged browser bridge never executes guest code.

Required independent evidence: malicious executable fixture attempting to read
a synthetic secret file or inherited handle, open a network socket/process,
escape filesystem scope, exhaust fuel/memory/stack or spoof/replay IPC;
demonstrate termination, no leakage in logs/traffic, revocation and stock
fallback. Review OS configuration and runtime dependencies independently
before any executable community mod or live native operation. This gate
remains open; neither in-memory tests nor a successful first-party fixture
prove confinement of an arbitrary executable guest.
