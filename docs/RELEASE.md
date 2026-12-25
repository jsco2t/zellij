# Preparing a Tessera release

Tessera is a fork of Zellij, built on the excellent work of its authors and
contributors. Release artifacts must carry the original MIT notice and the
applicable [third-party notices](../THIRD_PARTY_LICENSES.md).

The fork currently lives at [jsco2t/zellij](https://github.com/jsco2t/zellij).
A name change in source does not publish artifacts, rename a hosted repository,
register package names or transfer upstream publishing rights.

## Verify locally

From the repository root, use the pinned Rust toolchain and build the intended
features and target:

```sh
cargo build --locked --release --bin tessera --bin tessera-terminal
cargo fmt --all -- --check
cargo xtask test
target/release/tessera --version
target/release/tessera --help
```

Use an isolated configuration and runtime directory to smoke-test launching,
creating a pane, detaching and reattaching. Check generated completions and man
pages from this binary, so their command names match the release:

```sh
target/release/tessera setup --generate-completion bash
target/release/tessera setup --generate-man-pages /tmp/tessera-man
```

Review `.github/workflows/release.yml`, installer metadata and archive contents
for the chosen target. `cargo xtask ci build-release` builds a native release;
`cargo xtask ci cross <target-triple>` is available for configured cross targets.
Linux desktop assets and validation tools are documented in
[PACKAGING_DESKTOP.md](PACKAGING_DESKTOP.md).

## Publishing requires separate maintainer work

Before publishing, select available package names and arrange registry access.
Internal crates retain their `zellij-*` names for compatibility; publishing this
fork under upstream-owned names is not implied or enabled by the rename.
Confirm version numbers and dependency resolution against the intended registry
before using any publishing workflow. Review the actual `cargo xtask publish
--help` behavior before invoking it; publishing and pushing are external actions.

Repository renaming and redirects, release hosting, package recipes, installer
feeds, signing/notarization, and fork-specific screenshots or documentation all
need separate maintainer coordination. The migration guide lists those
[external follow-ups](MIGRATION.md#desktop-identity-and-external-follow-ups).
Upstream releases and package recipes remain upstream references rather than
Tessera downloads.
