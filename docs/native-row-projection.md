# Native row projection boundary

Development-only host interface; no browser process is accessed. The
trusted adapter is responsible for collecting the actual current visible
views on its owning UI thread, verifying a supported public window, and
issuing non-reused lifetime tokens. Do not use raw pointers or stable
browser identifiers as these tokens.

The host publishes a strictly increasing window-local generation via
publish_native_rows. The capture is tied to the exact broker window, an
ordered visible RowModel, and one unique nonzero host-only token per
position. An expanded group has a leading primary-only header and
contiguous members. A collapsed group has a fixed header with flag bit
3 and no visible members. Invalid fresh captures and unavailable models
revoke the old row plan; duplicate or older generations cannot replace
current state. The guest sees only the ordinary revision and RowModel,
with the existing grants, transport and frame limits.

After an authorized claim, resolve_native_rows requires the current
generation, broker revision and an exact fresh observation of the model
and lifetime tokens. It checks the owning session and returns the
complete geometry in observation order. The caller must use it
synchronously and revalidate live view lifetimes before mutation; a
successful return is not a durable token permitting later execution.
No claim means stock. On stale/invalid observation the caller must
restore stock and publish the new generation or mark the model absent.
Synthetic replacement, release, revocation and window closure cannot
retain native row authority.

A window that becomes private or otherwise ineligible must be removed
with close_window, revoking all capabilities, not just row assignments.

## Synchronous apply and recovery contract

The trusted-host reconcile_native_target operation holds exclusive broker
access while obtaining a fresh NativeObservation, resolving the current
claim, and asking the target to commit the complete plan or verify stock
layout. Its target methods must run synchronously on the owning UI thread,
refuse reentrancy, and verify lifetimes immediately before mutation. An
observation describes the native model, not previously modified rectangles.

A new generation invalidates the old claim and requires successful stock
restoration before returning ModelRefreshed. With no row claim, the target
must verify stock. Same-generation drift, an unavailable/invalid capture,
or commit failure removes the entire window and all its grants before
attempting restoration. Restoration failure returns RecoveryRequired,
with the window already removed and no automatic retry. The trusted
controller must stop the owned preview. The row reconciliation API
applies only the authorized row plan.

The [durable coordinator](coordinator-bridge.md) exercises this contract
with a dedicated preview broker. It accepts reconciliation only in the
running simulation after the recovery latch is durable. If stock
restoration fails, it clears every window and grant in that preview and
requires stop confirmation before stock can be selected. After restart,
the armed latch keeps isolated preview in safe mode until a trusted host
explicitly acknowledges recovery. Stop confirmation in this simulation
represents an owned stop. A live controller must verify that the entire
owned process tree has exited.

The offline row_broker_fixture --native-projection exercises this
boundary with invented tokens and a collapsed header, without exporting
the tokens. The separate author policy handles the same snapshot and
returns only revision-scoped row assignments. No native authorization is
inferred from the value-only C++ ABI, and no mod-specific policy is
embedded in the core.

## Windows compatibility evidence

Broker and coordinator tests cover stale observations, partial commit
failures, verified stock, failed restoration and recovery after reopening
the host store. Live qualification requires an independently reviewed
first-party adapter build, its signed registry entry with exact size,
digest and ABI, and independently trusted launcher and browser image
identities for the target build. Verify the owned process, its actual
mapped images and the peer before provisioning an authenticated channel.

On a disposable Windows profile, qualify fresh capture and stock
restoration during resize, collapse, expansion and window transitions.
Verify identity mismatch selects stock and that an interrupted apply or
failed restoration stops only the owned preview. Confirm the next launch
honors the durable latch. Production native activation and daily profiles
remain disabled.
