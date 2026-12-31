# Native visible-row geometry ABI (development v1)

The first-party native adapter can statically link the same Rust row planner
used by the SDK and broker. The ABI accepts only fixed-size integer value
records: no native pointer, string, URL, browser identifier, external file,
guest code or allocation ownership crosses the boundary. It is not a
community binary plugin interface or an authorization to modify Brave.

## Contract

The C++ declaration in native/layout-abi/bms_layout_v1.h and Rust repr(C)
records are versioned together. Request and response are each 272 bytes
on the tested MSVC x64 ABI. A request includes a version, item count (1–32),
host-derived available dimensions, gaps, row count and explicit per-item row
assignment. Primary-only items stay on row zero at fixed width. Unused
slots and reserved fields must be zero. The shared SDK geometry planner
validates fit and ordering. Success returns the complete rectangles indexed
by input position; invalid requests return an entirely zeroed response.
No native view is resolved or modified by the Rust library.

Collapsed native groups may be represented by their visible header, so this
boundary operates on a host-resolved visible projection rather than pretending
hidden tabs have live layout bounds. A trusted native caller is responsible
for mapping positions to current views, validating lifetime and UI-thread
ownership, and restoring stock behavior on refusal. The ABI does not grant
permission, check a model revision, authenticate a peer, or select a group.

## Development build

Use an approved workspace and the pinned x64 Rust toolchain. With the static
CRT selected, build the library:

```powershell
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo rustc -p bms-native-layout --lib --release --locked -- --print native-static-libs
```

Use the produced bms_native_layout.lib and matching header as a trusted
build-time dependency. Compile native/layout-abi/abi_smoke.cpp using x64
MSVC with the static CRT and the system libraries emitted by Rust. The
test exercises the actual C++/Rust ABI and invalid-input refusal.

## Verification and limits

Windows x64: 157 workspace tests passed, plus MSVC/Rust ABI smoke and
separate native preview geometry adapter tests. The full opt-in native
preview module and launcher compiled and linked against matching generated
Brave bindings and the Rust static library. No browser was launched for
this increment; actual UI acceptance, including layout refusal and
restoration, is unverified. Do not distribute or activate the development
build as a production mod.

The native preview's group policy still chooses the rows locally. The
remaining integration is to connect verified native model snapshots and
broker-authorized assignments to this trusted adapter, handle UI-thread
lifetime and stock restoration, and prove adapter provenance, authenticated
transport and signed package lifecycle. This library does not load mods.

## Package-defined row policy preview

The optional development boundary in
`native/layout-abi/bms_row_policy_preview_v1.h` takes a 272-byte native
observation containing group ordinals, active/primary/header flags and
bounded dimensions. Unlike the explicit-placement ABI, it uses the SDK's
validated author-defined row policy to select rows. `plan_policy_rows`
returns an entirely zeroed response on invalid topology, missing policy,
or an unfittable assignment. The ordinary library embeds no mod.

For an explicitly selected isolated fixture only, build with the
`synthetic-row-preview` feature and set `BMS_ROW_PREVIEW_BUNDLE` to a
previously reviewed unsigned developer bundle. The builder embeds only
that bounded fixture; the Rust SDK validates it before evaluation.
Without a fixture, the optional export refuses all requests.

```powershell
$env:RUSTFLAGS = '-C target-feature=+crt-static'
$env:BMS_ROW_PREVIEW_BUNDLE = '<reviewed fixture path>'
cargo rustc -p bms-native-layout --lib --release --locked --features synthetic-row-preview -- --print native-static-libs
```

The value ABI and actual unsigned-package replay passed on Windows x64,
including active group switching and repeated fit/refusal. This is not a
production install mechanism, user grant, or authenticated broker session.
Live placement/restoration and signed adapter admission remain unqualified.

## Expanded multi-window and 512-item ABI (v2)

For high tab counts and multi-window sessions,
`native/layout-abi/bms_runtime_tab_v2.h` defines pointer-passed fixed-size
records so large observations never consume UI-thread stack space:

- `bms_layout::PolicyObservationV2` and `bms_layout::ResponseV2` (each 4,112
  bytes) hold up to 512 visible items and 255 tab groups per window.
- `bms_group::FrameV2` (12,352 bytes) captures up to 512 tabs and groups for
  `bms_runtime_tab_group_v2`.
- `bms_prepare_runtime_tab_v2`, `bms_runtime_tab_rows_v2`,
  `bms_forget_runtime_window_v2`, and `bms_retire_runtime_tab_v2` track
  independent per-window state within a single admitted package session and
  accept an optional validated `max_stack_members` override (`0` for the
  bundle default, or `2–512`).
- Crowded rows use the SDK's compressed overlap planner (`plan_rows_compressed`)
  instead of failing at a 32-item cap.

Compile `native/layout-abi/abi_smoke_v2.cpp` against `bms_native_layout.lib`
built with `--features runtime-tab-preview` to verify the C++/Rust v2 ABI
layout and refusal semantics.
