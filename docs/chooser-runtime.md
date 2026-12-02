# Host-owned chooser runtime boundary

The trusted host can construct a window-scoped chooser coordinator from
structurally valid BMSDEV02 bytes and independently supplied exact SHA-256
consent. It does not create a guest session. This is a runtime coordination
boundary, not native loading, signature verification, or actual browser
attestation. Only the first-party adapter may implement the ChooserPort.

Before interception, the adapter supplies trusted profile/window/frame/document
and request generations, mode, and gesture evidence. Unsupported requests
remain on the original path. A duplicate coalesces; supersession first cancels
the previous owned listener. The host retains one request, checks the SDK
policy, requires nonzero distinct candidate identities and consumes a valid
choice exactly once. Navigation and grant removal cancel owned listeners.

The port owns native handles and must atomically revalidate the live request,
explicit UI choice, file lifetime, accept filters and Chromium security checks
before delivery. Refusal means no callback was delivered, so the coordinator
cancels once. A retired request needs no further callback. An indeterminate
callback or cancellation failure latches recovery and permanently refuses
more work. Do not retry; the supervisor must stop its owned preview and
persist the recovery latch. The adapter must explicitly revoke before teardown.

BrowseStock is an instruction to the trusted adapter to use the original
browser chooser, not permission for an arbitrary file path. No data content,
paths or candidate labels cross this Rust host-policy boundary. Clipboard
materialization, verified profile download access, native UI-thread ownership
and the original callback implementation remain the trusted adapter's job.

The integration tests use a synthetic callback port. They are not proof of
an in-browser callback or of production activation. Actual exact-build native
loading, mapped-image/peer attestation, recovery wiring and disposable Brave
acceptance are still required.
