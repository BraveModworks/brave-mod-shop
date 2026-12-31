# Product roadmap and delivery gates

## Vision

BraveModworks aims to make browser UI customization accessible to community authors without giving each mod direct native browser access. Keep an official, unmodified Brave installation and preserve browser ownership of tabs, sessions, navigation and security features.

## Priorities

- P0: safe compatibility, reversible changes, original-browser fallback, and native tab stacking parity.
- P1: discoverable mod APIs, useful declarative layouts, a local manager, reproducible package installation and development tools.
- P2: approved community catalog, trustworthy updates, accessibility and wider build/platform coverage.

Non-goals for the initial release: arbitrary third-party native modules, page content/script modification, browser credential/history access, profile synchronization, hosted accounts, telemetry, unrestricted file/network APIs, Brave binary redistribution, automatic compatibility guesses, bypassing browser sandbox or integrity protections, applying mods to Brave on Linux, and macOS. The manager and SDK run on Linux; [Compatibility](compatibility.md#linux) lists what applying mods there needs.

## Phases (dependency order; gates are not dates)

| Phase | Outcome | Exit gate |
| --- | --- | --- |
| 0 — Feasibility | Freeze a reference preview and inspect component boundaries, dependencies, IP and browser policies. | Reproducible isolated Windows run; prove a supported safe fallback. |
| 1 — Engine | Extract launcher, identity verification, audited adapter, layout ownership and recovery. | Exact-build rejection, clean shutdown, safe mode, original UI restored and no personal profiles. |
| 2 — Independent reference mod | Move stack-specific state and gestures into a separately maintained mod using the same documented interface planned for community use. | Native grouping preserved; full live regression matrix; no visible flash, incorrect grouping or broken controls; no preinstalled mods. |
| 3 — SDK alpha | Manifest/schema, capability broker, deterministic mock host, sample declarative mods and bounded guest runtime experiment. | Authors build and test a mod without native knowledge; permission-denied, invalid and hostile input tests pass. |
| 4 — Local manager | Install, enable/disable, configure, inspect permissions, resolve conflicts and roll back signed packages. | Empty initial mod inventory, explicit installation from verified repository releases, atomic install, corrupted-package refusal, offline fallback, keyboard/high contrast and recovery tests. |
| 5 — Catalog beta | Publish static signed index and packages, review submissions, support reporting/revocation and updates. | Reproducible artifacts, verified metadata, reviewer separation, revocation and rollback protection drills. |
| 6 — Community release | Public SDK/docs, initial trusted mods, stable update process, support and disclosure process. | Security review, license/name review, independent Windows acceptance and recovery/compatibility evidence. |

## Current development checkpoint

The offline SDK supports six fixed declarative templates and grouped v2 settings for each. The local manager supports read-only marketplace discovery, unsigned previews, saved settings, project editing/export, diagnostics, preferences, and first-run setup. Trusted-package verification, recovery and native row projection have separate automated fixtures; these are not equivalent to a signed public installer or live Brave compatibility acceptance. The public marketplace and SDK documentation sites are available, but marketplace distribution and native activation remain gated. See [private alpha acceptance](private-alpha-acceptance.md) for the evidence required to ship.

Phase 0–2 can proceed against an isolated preview. Community executable code stays disabled until the sandbox/broker review in phase 3 passes. Daily-profile integration is a separate go/no-go gate, not a default feature. If safe native integration cannot be established on an updated Brave build, disable the native features rather than weaken the browser.

## Product success metrics

- Independent author can create, validate and test a layout mod with the SDK and example alone.
- Official mod produces no unintended group mutations and preserves native browser actions.
- Unsupported browser builds start stock Brave or offer stock launch, with an understandable reason.
- Install/update failures preserve last known good package; crash safe mode is available without entering the modified browser.
- No private browsing, credential, history, URL or title collection by the manager/catalog or community guest.
- Benchmarks meet the provisional budgets in [Quality and release](quality-release.md).

## Sequencing

Start with the baseline extraction and acceptance matrix. Stabilize the official mod before abstracting broad APIs. Only expose operations backed by tested native adapters. Start with offline local packages and a mock SDK; keep their authoring and test workflow independent of hosting. The separately deployed marketplace preview does not activate packages or replace the signed catalog and release gates.
