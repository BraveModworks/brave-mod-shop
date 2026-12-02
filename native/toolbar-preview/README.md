# Native toolbar preview policy

This first-party preview helper is a pure transformation of stock native
toolbar insets. It neither loads a browser nor grants package authority.

Use the trusted SDK CLI to inspect an unsigned developer bundle with
bms toolbar-policy <bundle.bmsdev>. The inspection includes the digest of
the validated bytes and explicitly reports both signature_verified and
activation_authorized as false. The isolated preview build consumes only the
three validated integer fields. No community source or executable bundle
content is compiled into the adapter.

The exact-build preview supports schema 1, navigation button gap 0-8,
and horizontal padding 4-16. The gap helper changes only interior margins
between verified ordinary Back, Forward and Reload views. Outer margins,
unrelated views and nonstandard native margins are preserved. The host must
verify the native image, layout scope, public profile, window state and
accessibility constraints before applying a change. Nonstandard stock
insets are preserved. The helper never modifies vertical padding, button
dimensions or browser security controls.

padding_smoke.cpp exercises the bounds, preservation and refusal cases
at compile time. Live acceptance requires a separately launched disposable
profile on the supported build, measured native geometry, stock fallback,
recovery after widening, and a responsive browser. A successful preview is
not signed installation authority, and does not establish support for other
browser versions or other capabilities.
