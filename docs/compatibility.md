# Browser compatibility and native preview migration

## Evidence and limits

A standalone experimental Windows x64 native tab-stacking preview documents isolated live grouping, native second-row tab views, selection, closing and group restoration on Brave 158.1.100.59. It uses a Rust launcher and a first-party C++ module, with exact image/symbol matching. The source branch is not a production release. Multiple stacks, transitions, window controls, DPI, accessibility and daily-profile/update compatibility are not fully accepted. No evidence here supports arbitrary native mods or universal browser support.

## Policy

The initial [native baseline diagnostic](native-baseline.md) reads the AMD64 PE identity and SHA-256 of a selected image, with reference recognition separated from activation. It cannot start or modify a browser. A matching identity is not a trusted adapter or distribution signature.

Official stable Brave on Windows x64 first. Compatibility must bind to exact image identity, architecture, build/channel, adapter ABI and audited native invariants, not just version strings. Independently verify browser files and signed adapter metadata at startup. Official symbols are optional development inputs when available; cache them in an approved build workspace, do not redistribute browser binaries or symbols without permission. No guessed offsets or unverified automatic adaptation. Unknown/changed build disables native integration; maintain a stock-browser path. Never disable Brave updates.

Browser-specific adapter updates are separate from mod package updates.
The [runtime-selected tab policy session](native-tab-session.md) consumes
approved SDK package bytes without compiling the package into the adapter.
Within supported SDK/schema versions, authors should not need to rebuild
or republish a package because Brave changes. Qualification must verify
the same unchanged package on each supported exact browser build; portable
planning tests alone are not browser compatibility evidence.

## Migration order

1. Capture an immutable source baseline and isolated acceptance evidence; inspect unmerged fixes and preserve them. Audit dependency licenses and source provenance before reuse.
2. Extract image identity, validation, lifecycle and failure reporting; keep tests and strict version guards. No browser launch changes outside isolated preview.
3. Move native layout/drag/selection integration into first-party bridge; define typed handles and operations, UI-thread dispatch and lifecycle checks.
4. Implement reference stacking mod against broker semantics, preserving native group membership and session ownership. Compare against baseline and stock behavior.
5. Test isolated profiles across known supported builds; introduce a new build adapter only after static and real-browser acceptance. Automate read-only detection and test jobs, not blind patching.
6. Daily-profile readiness requires separate risk review, explicit opt-in, recovery drill and compatible tested build; never copy personal profile into a lab. No migration of data from existing personal profiles needed.

## Acceptance matrix

| Dimension | Cases |
| --- | --- |
| Tab groups | Create via dwell, reorder, cancel, add/move/remove, ungroup, last member close, saved/unnamed groups |
| Selection | Switch rapidly between two+ stacks and ordinary tabs; restore last live member; no one-frame full-strip flash |
| Layout | Tab overflow, independent row scroll, narrow/wide/maximized windows, 100/125/150/200% DPI, fullscreen |
| Native controls | Close/minimize/maximize/restore, drag title bar, context menus, keyboard traversal, focus, accessibility tree |
| Model features | Pinned/split tabs, multiselection, duplicate/restore, native group menu, separate windows |
| Lifecycle | Enable/disable, browser restart, session restore (synthetic), crash, unsupported build, adapter integrity mismatch |
| Performance | 1, 20, 100 and 500 synthetic tabs; rapid event bursts, repeated switches, CPU/memory/latency against stock |
| Safety | Private windows excluded, no credential/content access, stock fallback, uninstall, official updater untouched |

Explicitly reject unsupported interaction combinations instead of mutating the model incorrectly. Record OS, image identity, exact test build, scenario, expected/actual outcome and evidence. Do not conflate unit/CI passes with live acceptance.
