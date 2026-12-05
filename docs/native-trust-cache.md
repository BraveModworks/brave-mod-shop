# Native trust cache transaction (storage foundation)

The Rust manager's `trust_cache` module provides a bounded local datastore
transaction for the planned native TUF adapter. It does not verify TUF
signatures, fetch signed metadata, authorize installations or activate mods.

## Contract

The trusted host selects a dedicated absolute regular application-owned
directory with appropriate access controls, independent of the preview and
preference stores. The caller supplies the same authenticated out-of-band
root bytes on initialization and every open. An existing directory can only
be opened; missing, corrupt or incomplete state is never automatically reset.
The root pin hash identifies the original trust domain, not the rotated root.
A later root-distribution migration needs an explicit reviewed protocol.

The cache holds an exclusive writer lock, a checksummed atomic
`checkpoint.json`, an immutable `cache-instance` identity marker and a separate
`metadata` directory. The checkpoint binds
the exact regular-file inventory (canonical names, sizes and SHA-256 hashes),
original root pin, cache instance identity and monotonic known revocation set.
Explicit initialization generates a 256-bit identity with the operating
system's cryptographic random source; both the marker and schema-2 checkpoint
must agree on its 64-character lowercase hexadecimal encoding. A missing,
changed or invalid identity refuses opening, recovery and subsequent reads.
Older schema-1 caches without an identity are refused and preserved; they
require an explicitly reviewed migration, not automatic reinitialization.
The initial checkpoint
is empty. A complete refresh requires root, timestamp, snapshot, targets
and latest-known-time files. Only flat canonical versioned delegated role
names are supported; the native adapter must require consistent snapshots.
Inputs are bounded to 128 files, 1 MiB per file, 16 MiB total and 4096
revoked digests. The checkpoint is bounded to 512 KiB. No automatic pruning
or resetting of revocation history occurs. JSON role and clock envelope
checks are corruption guards, not a TUF parser or signature check.

1. `TrustCache::open` and `summary` validate the inventory and original root
   and instance binding before returning anything. `TrustCache::binding`
   returns the read-only instance ID and committed checkpoint revision after
   the same checks. The revision starts at 1 and increases exactly once per
   successful checkpoint commit; unchanged abort/recovery retains it.
   The summary only describes cached
   integrity/revocations; it never grants current authorization.
2. `begin_refresh` writes and flushes a marker bound to the existing
   checkpoint before handing a datastore path to the trusted verifier.
   The refresh guard exclusively borrows the cache.
3. Only after successful TUF metadata validation, authenticated top-level
   revocation policy validation and all adapter-specific consistency checks,
   the trusted caller stops all verifier writes and calls `commit`, which
   flushes the complete role inventory. The inventory and union of
   old/new revoked digests are atomically checkpointed before removing the
   marker. The verifier must validate current and rotated root continuity,
   expiry, clock and role/version floors independently.
4. If verification fails before any cached bytes change, `abort_unchanged`
   compares the entire inventory with the previous checkpoint before clearing
   the marker. If metadata changed, or the guard is dropped or the process
   terminates, the marker stays. Reopen and further refreshes fail closed.
5. After restart, the trusted host may explicitly call `recover_unchanged`
   with the original authenticated root. Under the same exclusive lock, it
   checks that the marker binds the current checkpoint and that all cached
   metadata is byte-identical to the checkpoint inventory. Success removes
   only the marker and retains the checkpoint and its revocations. A mismatch
   keeps the marker and requires an intermediate-state recovery protocol.

This design explicitly addresses non-atomic library datastore updates and
silent corrupt-cache fallback, with a conservative interruption blocker.
It assumes trusted single-writer local storage; the checksum is not an
authentication tag and cannot prevent hostile full-store deletion, replacement
or rollback. Filesystem/process-crash guarantees are inherited from the
manager's atomic write/lock helpers; platform-specific power-loss and ACL
behavior still needs acceptance. No production keys, profiles, credentials,
telemetry, network calls or webview path input are involved.

## Verification and next gate

`cargo test --locked -p bms-manager --test trust_cache` exercises explicit
bootstrap, same-pin reopen, locking, durable interruption, explicit unchanged
recovery, unchanged abort,
monotonic revocations, malformed/missing/changed metadata, invalid filename,
size, pin and marker refusal, independent cache identities, restart continuity
and changed/missing/legacy identity refusal. These are synthetic storage fixtures, not
signed repository verification. The independent Python TUF reference remains
the interoperability oracle.

The separate [offline native verifier](native-tuf-verifier.md) integrates
this cache with a TUF library and independently signed fixtures. Before
enabling live refresh, independently review the dependency graph, implement
bounded fixed-origin HTTPS transport and preserve verified intermediate
metadata safely through failed refresh/recovery. The installed package floor
and atomic install transaction remain separate. No production authorization
is introduced.
