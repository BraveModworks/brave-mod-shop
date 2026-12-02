# Security architecture and threat model

Planning document. The [adapter registry and supervisor prototype](adapter-registry.md) implements a tested subset of metadata verification and simulated recovery. Runtime isolation, production signing, persistent trust state and independent security review remain pending.

## Assets and adversaries

Protect browser credentials, cookies, history, page content, private/incognito state, existing profiles, user settings, browser integrity and update mechanism. Assume a malicious guest, malicious or compromised publisher, tampered package/cache, hostile local IPC client, malformed browser event, compromised catalog mirror, accidental incompatible adapter and unsafe dependency. A compromised trusted native adapter or operating system is outside what guest sandboxing can contain; reduce and audit that trusted code.

## Trust and data flow

- Community packages and assets are untrusted even if signed. Signatures establish provenance, not harmlessness.
- Native bridge runs with browser-process privileges and is trusted first-party code only. Never load arbitrary community DLLs or evaluate community JavaScript in that process.
- Guest worker isolation must be demonstrated against OS/resource escape; use restricted process identity, no inherited browser handles, no default network/files, minimal imports and resource limits. A WebAssembly VM alone is not the whole security boundary.
- Capability broker checks each request, authenticated peer, granted action, handle ownership and current state. Browser adapter revalidates native invariants. IPC is local, per-run, access controlled and authenticated; no unauthenticated localhost service. Bound message size and queues.
- Never expose raw browsing data, page titles/URLs, cookies, password stores, history, private-window state or screen capture to community guests. No private-window activation in initial scope. Opaque handles and user interaction only where necessary.
- Package catalog serves public metadata and package bytes over HTTPS with normal certificate validation. Server sees typical request metadata such as IP/timing; no account, analytics or upload of browser data in initial scope.
- Manager stores package cache, grants, local mod settings, compatibility identity and bounded crash codes. Do not store browser content, secrets, raw dumps or full trace by default. User-controlled cleanup/export excludes sensitive values. No server-side settings sync/backups/telemetry planned.
- No daily-profile use until separate documented review and acceptance. Disposable profile is accident prevention, not isolation from an arbitrary native module.

## Permission policy

Deny by default. Show exact capabilities and scope before install/enable, including whether mod may modify native UI or grouping. Re-consent for new grants, signer or identity change; revoke immediately on disable/uninstall. Settings namespace is isolated; no ambient network/filesystem, shell, native FFI, arbitrary selectors, process memory, arbitrary browser commands or credential APIs. No overlay of sensitive browser UI; only approved layout slots. Unrecognized capability rejects activation.

## Package/update trust

Use established signed-update framework (TUF candidate) or independently reviewed equivalent; evaluate maintained implementations. Pin trusted root keys, separate offline root and delegated publisher/release roles, threshold signing for high-impact metadata, rotation/revocation procedures and expiry. Verify signed index, identity/version/compatibility, exact file hashes and size limits before extraction or activation. Reject downgrade/replay of metadata and unauthorized signer changes. Support explicitly authorized rollback to previously verified package versions under current security policy; never restore revoked packages. Atomic install with staging, path traversal/symlink/zip bomb rejection, safe permissions and last-known-good retained until commit. No executable code hidden in assets. Verified signing keys and CI secrets must not live in the repo or be accessible to untrusted PR jobs.

## Recovery and hard stops

Stock launch always available; independent manager safe mode; bounded crash-loop detection; disable or quarantine suspect mods and restore safe configuration. Uninstall leaves official Brave binaries/updater/profile intact. Refuse unknown or changed browser image, ABI mismatch, failed signature or revoked module. Never bypass security protections, suppress updates or silently weaken sandboxing to recover a mod.

## Pre-beta tests

- Fake catalog, invalid signatures, stale/expired metadata, revocation, wrong key and rollback, truncated and malicious archives.
- Unauthorized calls, stale/cross-window handles, replay, oversize payload, flood, guest infinite loop, memory exhaustion and IPC client spoof.
- Verify guest cannot read synthetic secret files, browser handles, network, protected UI or private-window events. Verify logs and network traces contain no synthetic secrets.
- Simulate crash/kill, incomplete install, failed rollback, compatibility mismatch and failed browser launch; confirm stock fallback works.
- Independent review of trusted adapter, sandbox boundaries, packaging and update service; disclose residual privileged-bridge risk. No public arbitrary-code catalog before this gate.
