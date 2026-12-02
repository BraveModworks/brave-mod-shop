# Standalone SDK dependency

Core tracks one commit of the [standalone SDK submodule](../sdk). Git records
the pin at `sdk`. The checkout supplies the Rust crate and CLI, schemas,
examples, and authoring guides from the same revision.

## Set up a local checkout

From the core checkout, initialize the pinned SDK and verify the build:

```sh
git submodule update --init -- sdk
git submodule status -- sdk
cargo build --workspace --locked
cargo test --manifest-path sdk/Cargo.toml --workspace --all-targets --locked
```

With the submodule initialized and Cargo dependencies cached, use
`--offline` for Cargo commands. Run `git submodule update --init -- sdk`
after switching branches or pulling a change to the pin.

## Update or roll back the pin

1. Submit SDK changes upstream. Select a reviewed commit from its main branch.
2. Start on a clean core task branch and check that the SDK worktree has no
   local changes. Fetch upstream main and check out the exact commit:

   ```sh
   git -C sdk status --short
   git -C sdk fetch origin main
   git -C sdk merge-base --is-ancestor <reviewed-commit> origin/main
   git -C sdk switch --detach <reviewed-commit>
   git add sdk
   git diff --cached --submodule=log
   ```

3. Run the platform and SDK tests, update affected Cargo lockfiles if needed,
   and open a core PR. To roll back, apply the same steps with the previous
   reviewed commit.

Core CI reads the gitlink, verifies that the pinned commit is on SDK main,
and sends a source archive to the build jobs. Public runs fetch SDK source on a
GitHub-hosted runner with the standard read-only workflow token. During private
development, trusted runs use a dedicated runner and a read-only SDK App token.
Build jobs verify the archive against the gitlink.

## SDK reference publication

Use the `reviewed-sdk-reference` artifact from the standalone SDK's successful
main workflow. To regenerate it for the pinned commit, run
`node tools/export-sdk-reference.mjs HEAD <new-directory>` from the SDK checkout.
Submit the verified data snapshot through a reference-repository PR. The
[public SDK docs](https://bravemodworks-docs.rrmtools.uk/) consume the approved
reference snapshot.

For platform-specific behavior, see the [manager guide](../apps/manager/README.md),
[local preview settings](local-preview-manager.md),
[file chooser policy](file-chooser-capability.md),
[synthetic row capability](row-capability.md), and
[native command dispatch](native-command-runtime.md).
