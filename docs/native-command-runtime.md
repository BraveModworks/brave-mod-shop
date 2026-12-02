# Native command dispatch boundary (developer preview)

Command and sidebar packages can declare five fixed browser actions:
zoom in, zoom out, reset zoom, toggle the bookmarks bar, and Find.
Authors use the existing [command and sidebar schemas](https://bravemodworks-docs.rrmtools.uk/reference/schemas/).
There is no new author permission, manifest format, script, or arbitrary
native command ID.

The host-only `bms_broker::native_command_runtime` now coordinates these
declarations with a synchronous trusted adapter port. It does not itself
render a button, launch Brave, or execute a real browser action.

## Lifecycle

1. The trusted supervisor independently verifies the exact package bytes,
   compatibility, profile and explicit consent. Construct a runtime from the
   approved developer bundle digest and non-private window scope.
2. Use its validated policy to render host-owned controls; opening a sidebar
   also requires an explicit trusted gesture and a free slot. No guest
   receives a runtime token or native callback.
3. On a real control activation, the adapter supplies its current scope,
   lifetime token, target generation, strictly increasing event ID and
   attested gesture. The SDK rejects undeclared, replayed, disabled, private
   and stale activations before the native port is called.
4. `CommandPort::dispatch_if_current` must synchronously revalidate the
   live UI target, control visibility, gesture, private state and native
   enabled state on the browser UI thread, then execute only the approved
   typed action. No queued or arbitrary commands.
5. Advance the generation on target changes. Revoke on closure, consent
   loss, unsupported state or sidebar slot loss; remove host-owned controls.

| Port outcome | Runtime result |
| --- | --- |
| Executed | Success; the event is consumed |
| Refused | Definitely no command executed; the event is consumed |
| Retired | Target gone; terminal revocation |
| Fault | Outcome uncertain; terminal revocation and recovery required |

Never retry an uncertain command. A recovery-required result obliges the
supervisor to stop its owned preview and use its durable recovery mechanism.
Closing the runtime does not clear this state.

## Testing and remaining native gates

Run:

```sh
cargo test --locked -p bms-broker --test native_command_runtime
```

Fixtures verify exact digest consent, package kind, private/profile/window
scope, target generations, button declarations, event replay, native
refusal, retirement, uncertain outcomes and sidebar reopening. They use a
synthetic port; they are not evidence of a real browser command execution.

The first-party native UI-thread implementation, mapped-image/peer identity
and durable recovery wiring, real Brave control rendering and dispatch tests,
independent accessibility/security review and signed installation remain
separate gates. The unsigned developer digest is not a signature or activation
authority. No new capabilities are exposed through the guest protocol.
