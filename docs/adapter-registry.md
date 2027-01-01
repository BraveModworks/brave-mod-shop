# Adapter registry and supervisor foundation

**Development-only control plane.** No production trust or default daily-profile
activation is enabled. The opt-in [isolated tab qualification controller](native-tab-session.md)
adds a bounded Windows fixture launch and peer measurement path; it does not
approve a browser build. A simulated Running state is not a real browser session.
See [persistent host lifecycle](host-lifecycle.md) for the stock-only controller.

## Signed first-party registry v1

The host supplies a pinned Ed25519 public key independently of the catalog, a trusted clock and a trusted persistent checkpoint. Verify the detached 64-byte signature over the ASCII domain BMS-ADAPTER-REGISTRY-V1 followed by a NUL byte and the exact UTF-8 JSON bytes. The verifier uses ring's Ed25519 and SHA-256 implementations. Sign exact bytes, not reserialized JSON. A community publisher cannot add entries to this first-party registry.

JSON fields:

- schema_version = 1; sequence = positive unsigned integer; issued_at_unix and expires_at_unix = seconds since Unix epoch, expiry exclusive, lifetime at most 31 days.
- adapters = up to 128 entries. Each has id (lowercase ASCII letters/digits/hyphens, 1–64 characters, alphanumeric ends), abi (positive integer; host accepts only 1), browser (machine = 34404, pdb = chrome.dll.pdb, guid = 32 uppercase hex digits, positive age, size = bytes, sha256 = 64 uppercase hex digits), adapter_size (positive bytes, at most 64 MiB), adapter_sha256 (64 uppercase hex digits).
- Registry payload at most 256 KiB; strict known fields, unique IDs and browser hashes, bounded sizes. Unknown schema and malformed or ambiguous entries are refused. An empty signed registry revokes all previous entries. No path, URL, command or module load directive is accepted.

Check the signature before decoding metadata. The checkpoint includes the sequence and SHA-256 of exact payload bytes, rejecting lower sequences and conflicting payloads at the same sequence. Identical current metadata can be retried. Invalid replacement clears the usable registry without lowering the checkpoint. An unsupported ABI or browser image, changed exact image identity, or different adapter bytes cannot produce a prepared preview plan. The reference diagnostic remains separate from this trust model.

Each signed entry approves one exact browser image and has its own ID. A first-party registry can approve the same adapter artifact for another image by adding a separate entry with the same adapter ABI, size and digest. The installed mod package can stay at the same version. The host can look up the approved artifact for the observed image and use its digest to find cached bytes. Preview preparation checks their size and digest again. If an update changes the image identity, the new image needs its own approval even when it can use the existing artifact.

The optional `supervised_preview` object contains
`launcher_sha256` and `supervisor_sha256` (both 64 uppercase hexadecimal
digits) and optional booleans `interactive` and `regular_profile` (both
default false). Regular-profile bindings require interactive mode and the
separately compiled [regular-profile development candidate](regular-profile-preview.md).
Automated, interactive disposable and regular-profile bindings cannot be
used interchangeably.
Isolated supervised launch requires this signed binding as well as
the exact browser and adapter identity. Older entries without the binding
remain valid metadata but cannot authorize supervised preview. The controller
pins the actual files and measures the executable mappings in the retained
owned peer before activation. Measurements assume cooperating trusted
first-party code remains in its pre-activation state; they are not an atomic
snapshot or a general code-integrity guarantee.

This is a small prototype protocol, not a complete signed update framework. Persistent anti-rollback storage, trustworthy time, root/key provisioning, threshold roles, rotation, revocation delivery, signing operations and independent review are separate release gates. An attacker controlling the trusted native signing key can authorize malicious metadata. No real private signing key is stored in source; tests use a synthetic key only.

## Lifecycle

- Idle -> prepare a user-selected stock or isolated-preview plan. Daily profiles are rejected unless the separate regular-profile feature and registry binding are present; stock-only is a decision, not a launched process.
- Prepared -> simulated starting only after rechecking fresh host-supplied image identity, adapter bytes and registry validity. Starting -> simulated running only while registry remains valid.
- Changed or rejected registry or expired metadata invalidates a prepared plan. For an in-progress or simulated active preview, require stop, latch recovery, and do not automatically restart. New registry metadata omitting an adapter cannot keep a stale session plan alive.
- User stop -> stop required -> simulated stop confirmation -> idle. Runtime fault or security invalidation -> stop required -> recovery required. Explicit acknowledgment can clear the latch only after stop confirmation.
- Stock-only remains available during recovery; it never clears the latch. The host must persist the checkpoint and recovery latch atomically before real activation. The [durable coordinator](coordinator-bridge.md) enforces this ordering for simulated transitions, not for an actual native process.

The trusted host must obtain fresh measurements from protected file handles and independently verify the real process/mapped image, trusted module bytes, IPC peer and isolated profile. Values passed to this model are not OS attestations. Do not wire simulated acknowledgments directly to a process launcher. A disposable profile prevents accidents but is not a security boundary against native code. The optional isolated controller requires authenticated stop acknowledgment and job drain before clearing recovery. Live qualification remains a separate evidence requirement.

## Verification

Run cargo test --workspace --locked, cargo fmt --all --check, and cargo clippy --workspace --all-targets --locked -- -D warnings. Synthetic tests cover metadata and signature tampering, wrong key, expiry/rollback/equivocation, invalid schema, unsupported builds/ABI, changed adapter data, invalid lifecycle transitions, recovery and revocation. No browser or native code is loaded by the tests.

Windows x64 validation: all 52 workspace tests passed (22 image identity and 30 registry/lifecycle tests); formatting and Clippy with warnings denied passed. Dependencies were resolved from the existing offline Cargo cache with a locked dependency graph. These results do not demonstrate a production trust store, actual recovery of a browser process, or live mod activation.
