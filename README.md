<p align="center">
  <img src="docs/assets/bravemodworks/banner.webp" alt="BraveModworks: Discover. Customize. Create." width="960">
</p>

<h1 align="center">BraveModworks</h1>

<p align="center">
  An independent platform for building and managing native UI mods for Brave.
</p>

<p align="center">
  <a href="https://github.com/BraveModworks/brave-mod-shop/actions/workflows/quality.yml"><img alt="Portable quality gates on main" src="https://github.com/BraveModworks/brave-mod-shop/actions/workflows/quality.yml/badge.svg?branch=main&amp;event=push"></a>
  <a href="docs/compatibility.md"><img alt="Target platform: Windows x64" src="docs/assets/bravemodworks/badge-windows.svg"></a>
  <a href="LICENSING.md"><img alt="Core license: Apache-2.0" src="docs/assets/bravemodworks/badge-licensing.svg"></a>
</p>

<p align="center">
  <a href="#try-the-sdk">Try the SDK</a> ·
  <a href="docs/roadmap.md">Roadmap</a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

> [!IMPORTANT]
> **Windows x64 manager** — [Download the latest stable installer](https://github.com/BraveModworks/brave-mod-shop/releases/latest/download/BraveModworks-setup.exe) or [review the release notes and checksums](https://github.com/BraveModworks/brave-mod-shop/releases/latest). The installer is unsigned. Native browser changes are experimental and require a compatible Brave Release build. Save work before restarting Brave.
>
> **Linux x64 manager** — in development, with no release yet. Applying mods to Brave is experimental and [needs a build made for the exact Brave version](docs/compatibility.md#linux). [Build the packages from source](apps/manager/README.md#build-linux-packages).

## <img src="docs/assets/bravemodworks/app-icon.png" width="24" alt=""> What we're building

- **A desktop Mod Shop** with marketplace discovery, local unsigned previews and a Developer Studio. Open a listing anywhere on its card. Review compatible mods and resolve conflicts in **Installed** before one restart.
- **An SDK for independent authors** to create, validate, test and pack six declarative templates: tabs, toolbar, theme, commands, sidebar and file chooser. All six accept grouped preview settings with twelve control types; settings do not apply native browser policy or grant browser access. One package works on Windows and Linux. Authors can host mods in their own repositories.
- **A build-matched native bridge** for narrow, host-controlled UI operations. The design keeps official Brave and its updater intact, never asks users to disable browser protections, and falls back to stock when a build is not supported. Arbitrary third-party DLLs are not the community mod model.

## Downloads

The [shop releases](https://github.com/BraveModworks/brave-mod-shop/releases) publish Windows manager installers, release notes, notices and checksums. See the [manager changelog](apps/manager/CHANGELOG.md). Authors release mods separately. The installer contains the manager and its runtime. Check the release notes for supported builds and recovery steps.

## Try the SDK

Core tracks the standalone SDK as a Git submodule at [`sdk`](sdk). Clone with
submodules to get the SDK revision used by core:

```sh
git clone --recurse-submodules https://github.com/BraveModworks/brave-mod-shop.git
cd brave-mod-shop
```

From the repository root, with Rust set up through Rustup, initialize the
submodule if needed and run the offline authoring checks. Once you have fetched
the SDK and cached the Rust dependencies, the checks also work without networking:

```sh
git submodule update --init -- sdk
cargo run --locked --manifest-path sdk/Cargo.toml -- lint sdk/examples/compact-layout
cargo run --locked --manifest-path sdk/Cargo.toml -- test --host mock sdk/examples/compact-layout
```

The `sdk/examples/theme-presets`, `sdk/examples/toolbar-presets` and
`sdk/examples/sidebar-presets` examples demonstrate author-defined settings
in the synthetic host. For pin updates and rollback, see the
[SDK dependency workflow](docs/sdk-upstream.md).

## Documentation

Read the [SDK documentation site](https://bravemodworks-docs.rrmtools.uk/) for author guides and versioned references. The checked-out SDK includes its own guides under `sdk/docs/`.

| Start here | Read more |
| --- | --- |
| **Mod authors** | [SDK documentation](https://bravemodworks-docs.rrmtools.uk/) · [Pinned SDK](sdk) |
| **Platform** | [Architecture](docs/architecture.md) · [Marketplace](docs/marketplace.md) · [Roadmap](docs/roadmap.md) |
| **Runtime and compatibility** | [Native baseline](docs/native-baseline.md) · [Adapter registry](docs/adapter-registry.md) · [Host lifecycle](docs/host-lifecycle.md) · [Compatibility](docs/compatibility.md) |
| **Security and releases** | [Security design](docs/security.md) · [Report a vulnerability privately](SECURITY.md) · [Quality and release](docs/quality-release.md) |
| **Contributors** | [Contribution guide](CONTRIBUTING.md) · [Licensing](LICENSING.md) |

## Licensing and affiliation

Core software and documentation use the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) for project credit and the [licensing guide](LICENSING.md) for SDK terms, third-party notices, and branding. BraveModworks is an independent project. Brave and its marks belong to their respective owners.
