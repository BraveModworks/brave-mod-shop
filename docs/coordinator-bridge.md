# Durable coordinator and authenticated control protocol

Development-only. The coordinator owns the local trust store and the simulated
supervisor together. The control protocol and synthetic pipe example exchange
no browsing data and expose no shell commands or general message payloads.
The host can also evaluate authenticated tab-group captures against an approved
package. The opt-in Windows qualification controller uses the authenticated
package/lifecycle extension below; no production activation is enabled.

## Transition ordering

- Authenticate registry metadata and commit its checkpoint before installing it
  in the model. Invalid metadata or a state failure invalidates the usable
  registry. Active simulated sessions require stop and recovery.
- On explicit preview preparation, start, confirmation and deadline checks,
  persist an advancing clock observation. Reject rollback. Equal timestamps
  avoid writes; this is a lifecycle/deadline mechanism, not a per-frame or
  high-frequency event loop. A trustworthy external clock is still needed.
- Recheck input before a simulated start and durably arm recovery before
  returning Starting. A failed persistence operation never returns a
  successful start decision.
- Normal simulated shutdown clears recovery only after stop confirmation.
  Runtime faults, expiry and revocation keep the latch armed. If clearing
  state fails, the coordinator requires recovery rather than reporting idle.
- Reopening an armed snapshot enters RecoveryRequired without loading a
  registry or starting anything. Stock-only remains available independently
  of registry or clock validity when no active session needs to stop.
  A trusted host must explicitly acknowledge recovery.

The simulated acknowledgments are not OS attestations. The caller of the
prototype must not treat a Starting or Running phase as real authorization
to load code or clear recovery based on an unverified message. The state store
still assumes a trusted directory and is not rollback-resistant against an
attacker who can restore an old snapshot. No new production keys are shipped.

## Bridge control protocol v1

Every control frame is exactly 64 bytes. Byte offsets are zero-based:

| Bytes | Meaning |
| --- | --- |
| 0-3 | ASCII BMSB |
| 4 | Version 1 |
| 5 | Direction: host=1, adapter=2 |
| 6 | Control: Ping=1, Stop=2, Ready=3, Pong=4, Stopped=5, Fault=6 |
| 7 | Reserved, zero |
| 8-23 | 16-byte session ID |
| 24-31 | Direction-local sequence, unsigned 64-bit big-endian, starting at 1 |
| 32-63 | HMAC-SHA256 over bytes 0-31 |

Host may send Ping or Stop (and Activate=9 for the compatible isolated
runtime peer); adapter may send Ready, Pong, Stopped or Fault.
An endpoint accepts only the expected peer direction and next sequence.
The full header is authenticated before decoding. Invalid length, tag,
session, version, direction, control or sequence permanently closes the
endpoint; no unauthenticated fallback or sequence reset is available.
Fresh random session ID and 256-bit MAC key come from the OS RNG. A
connection is ordered and never reuses session material across reconnects.

The development tab-group extension uses the same header and sequence with
message kind 7 (adapter capture, 3,136-byte payload) or 8 (host decision,
16-byte payload). Payload fields are fixed-width little-endian values;
the HMAC-SHA256 covers the complete header and payload. The tag is the final
32 bytes. Old control-only peers must not receive the extension. The
controller must select a compatible, independently qualified peer.
The host's [tab policy session](native-tab-session.md) admits the exact
package outside the protocol and retires on malformed input, disconnect
or revocation. An initial authenticated ready capture yields the package's
drag presentation preferences. READY is model-free (all payload fields,
including the revision, are zero except the version, event and lifetime).
An explicit CANCEL is also model-free but may carry a revision. A drag
or drop with no hit uses zero hit and target fields, a known source and
a valid fresh model; it clears dwell without retiring the session.
Invalid encodings or models cannot masquerade as cancellation.
Callbacks before ready and duplicate ready captures are refused.
DISABLE is terminal after header validation, independent of model state.
An authenticated restore response is not evidence that the native views
have actually been restored.

Kind 10 is a host-only package offer with a fixed 64-byte payload:
little-endian version and length (32 bits each), profile, window and target
generation (64 bits each), and a 32-byte SHA-256 digest. The header and offer
are authenticated before reading the bounded package body (maximum 512 KiB).
The adapter checks the exact length, digest, scope and SDK package before
accepting Activate. Ready acknowledges successful application; Stop requires
verified restoration before Stopped. Disconnect or refusal retires the
session. The Windows pipe rejects remote peers, binds to kernel-reported
process IDs, and bounds I/O using a monotonic deadline. The controller also
checks wall-clock expiry and rollback at lifecycle transitions, during its
observation loop and at bounded intervals while pipe I/O is pending. For a
catalog-backed qualification, the same controller holds the verified package
lease and checks its local trust checkpoint and bytes at these boundaries.
Pending I/O checks never extend the original monotonic deadline. A guard
failure cancels and drains the specific overlapped operation; the controller
stops only the owned job on failure, retaining recovery. This is local lease
validation, not a live remote revocation subscription.

This authenticates possession of a session key; it is not peer process
identity attestation, confidentiality or authorization of browser operations.
Production transport must bind keys to verified owned peers through a
private channel, enforce access controls, bounded reads/deadlines and
protocol lifecycle ordering, and revoke the connection on process exit.
Keys must never be logged, persisted in catalog/state or placed in command
lines or environment variables. This development transport does not itself
confer production trust or establish compatibility with any browser release.

## Validation

Windows x64: 85 workspace tests passed, including 10 coordinator tests,
8 control-protocol tests, and the Windows kill-on-close ownership test.
Two internal child fixtures are intentionally ignored in the ordinary harness
and invoked by their parent tests. Formatting and Clippy with warnings denied
passed. An abrupt synthetic host exit (without Rust destructors) preserved
the signed checkpoint and recovery latch. Closing one job handle killed its
owned synthetic process without killing a second owned job.

The explicit synthetic pipe smoke also passed:

```sh
cargo run -p bms-supervisor --example bridge_smoke --locked
```

It starts a known child executable, transfers fresh session material over
inherited private stdin, exchanges Ready, Ping/Pong and Stop/Stopped over
fixed-size frames and verifies the child exits. It has bounded parent-side
waits and no browser launch. This is not production native IPC or graceful
browser shutdown verification.

Subsequent [native peer and windowed stock validation](graceful-stock-native-peer.md)
established standalone Rust/C++ interoperability and natural exit of an
isolated stock window. Neither authenticates an in-browser adapter.

## Remaining gates

Integrate coordinator transitions with real owned process events, graceful
isolated browser shutdown and crash recovery; verify actual mapped-image
identity and peer/key provisioning. Implement and independently review the
first-party bridge without weakening browser protections. Native activation
and daily-profile use remain disabled until those gates pass.
