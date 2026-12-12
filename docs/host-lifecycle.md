# Persistent host lifecycle prototype

The supervisor now provides two independent building blocks: a durable local
host store and a Windows-only stock-process controller. Production activation remains
disabled; no state value or simulated acknowledgement grants authority to load
an adapter.

The [coordinator and bridge protocol](coordinator-bridge.md) connect the durable
store to the simulated lifecycle and establish authenticated control messages.
The separate opt-in [isolated tab qualification controller](native-tab-session.md)
binds its private channel to measured peers and requires authenticated
restoration and job drain. It is not a desktop activation endpoint.

The [verified stock lifecycle](verified-stock-lifecycle.md) adds live
root-process ownership, pinned file identities, read-only loaded-module
path verification and explicit natural/forced exit outcomes. Native activation
remains disabled.

## Durable host state

- First provisioning requires a new absolute directory. Opening existing state
  never silently creates a fresh checkpoint, lock or recovery latch.
- The exclusive OS file lock enforces a single cooperative writer. The versioned,
  size-limited snapshot binds the independently supplied public key's SHA-256,
  accepted registry checkpoint, observed clock floor and recovery latch.
- Registry signatures and metadata are verified before the new checkpoint is
  committed. Writes use a temporary file in the same directory, sync, atomic
  replacement and sync of the installed file. A write error poisons the current
  store rather than returning a clean state. Unix also syncs the directory.
- A caller must arm recovery before any future modified process start. Restoring
  the simulated supervisor retains the latch and checkpoint without loading
  registry metadata or automatically launching anything. Explicit trusted
  acknowledgement is required to clear the latch after confirmed shutdown.
- The directory must be trusted and protected from untrusted writers. The
  current implementation detects missing/corrupt state and redirects, but is not
  a race-proof filesystem sandbox or protection from a same-user attacker
  restoring an old valid snapshot. It does not supply an independent trusted
  clock, production key provisioning, ACL hardening or guaranteed power-loss
  persistence on every filesystem. Those remain production gates.

## Stock-only process ownership

The host selects an explicitly trusted copied Brave executable and an existing
disposable workspace. It creates a fresh isolated profile, uses fixed headless
arguments, and launches into an unnamed Windows job object atomically at process
creation. The job is kill-on-close, is not inherited as a handle and contains
only the owned process tree. No PID/name search, native module loading, user
arguments, changes to browser installation or disabled sandbox flags are used.

The controller waits for both empty job accounting and the root process handle
to signal. Stop is **forced termination for a disposable smoke session**, not
graceful browser shutdown. The generated profile is retained for inspection
and explicit cleanup. Job-list assignment failure aborts launch; there is no
unowned-process fallback.

The trusted caller must verify the executable and installation provenance. The
controller does not implement Authenticode or mapped-image attestation itself.
Default native activation in daily profiles remains disabled. The separate trusted
`Coordinator::launch_regular_stock` API supports normal-profile **stock
fallback** without using the disposable controller's terminating job.
It launches an independently pinned executable with no profile or browser
switches, observes only its direct child, and releases image pins after
the initial identity check so the updater remains independent. If Brave
hands off to an existing instance, the child exit is not proof of another
process's identity or recovery. Neither dropping this session nor a failed
identity observation terminates Brave or clears a native recovery latch.
This API is not a native activation endpoint and does not attach to an
existing browser. An isolated profile and Windows job are process/data-
separation tools, not a native-code security sandbox.

The opt-in [regular-profile development candidate](regular-profile-preview.md)
uses a retained, non-terminating job and distinct authenticated registry binding.
The separate manager build feature owns the runtime; ordinary manager
builds without reviewed embedded assets remain stock/synthetic only.

## Verification

Run `cargo test --workspace --locked`, formatting and Clippy with warnings
denied. The persistent state tests exercise reopen, wrong key, single writer,
missing/corrupt state, rollback, equivocation, clock rollback, invalid signature,
recovery and write failure. Windows tests exercise argument quoting and actual
owned-child creation/termination.

An explicit live stock smoke can be run on Windows with:

```powershell
cargo run -p bms-supervisor --example stock_smoke --locked -- <trusted-copied-brave.exe> <existing-disposable-workspace>
```

On Windows x64, the copied Brave 158.1.100.59 executable had a valid
Authenticode signature from Brave Software. One isolated headless stock launch
observed seven owned processes after three seconds; forced shutdown drained the
job to zero and the root process reported exit code 1 (the requested termination
code). No native mod was activated. This demonstrates stock process ownership and
termination, not renderer correctness, graceful shutdown, general compatibility
or safety with personal profiles.

## Next gates

Connect the tested coordinator to actual process ownership and independently
attested peers; add protected trust provisioning and independent time/rollback
policy. Verify graceful isolated browser shutdown, mapped-image identity and
production IPC/key provisioning before any first-party native adapter can run.
The existing native tab-stacking prototype is unchanged.
