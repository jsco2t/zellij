<h1 align="center">
  <img src="assets/logo.svg" alt="Tessera mosaic panes" width="160">
  <br>Tessera
</h1>

**Tessera is a fork of [Zellij](https://github.com/zellij-org/zellij), built on the excellent work of the Zellij authors and contributors. We gratefully acknowledge their foundational work.**

Tessera is a terminal workspace with tiled, floating and stacked panes, persistent
sessions, a session sidebar, and an optional desktop terminal. It carries this
fork's changes forward under a distinct identity. The executable is `tessera`;
`tessera terminal` opens the desktop terminal, and `tessera-terminal` is its launcher.

[Install](#installation) · [Migration from Zellij](docs/MIGRATION.md) ·
[Contributing](CONTRIBUTING.md) · [Licensing](LICENSING.md)

## Origin of the name

A [tessera](https://en.wikipedia.org/wiki/Tessera) is an individual mosaic tile;
the plural is *tesserae*. Terminal panes are individual pieces composing a complete
workspace. The name keeps the mosaic theme of
[Zellij's name](https://github.com/zellij-org/zellij#origin-of-the-name), which
refers to geometric mosaic tilework, while giving this fork its own identity.

## Installation

Build and install from this checkout with the Rust toolchain specified in
`rust-toolchain.toml`:

```sh
cargo install --path . --locked
```

Or clone the current fork repository first:

```sh
git clone https://github.com/jsco2t/zellij.git tessera
cd tessera
cargo install --path . --locked
```

The repository URL still contains `zellij`. Repository renaming, registry names
and operating-system package registrations are separate maintainer actions;
this documentation does not assume a published Tessera package or release.
Upstream Zellij packages and the upstream download/launch script install Zellij.
See [installation and packaging](docs/THIRD_PARTY_INSTALL.md) for details.

## Start a workspace

```sh
tessera
tessera --session work
tessera attach work
tessera --new-session-with-layout sidebar
tessera terminal
```

Use the on-screen keybinding help to create panes, navigate, and detach. Detaching
keeps the session running; `tessera attach work` reconnects to the named session.
The [sidebar](docs/sidebar.md), [contextual help](docs/contextual-keybinding-help.md),
[window titles](docs/window-title.md), and [bar customization](CUSTOMIZATIONS.md)
documents describe changes in this fork.

## Configuration and compatibility

Start with `tessera setup --check` to see the actual configuration and cache
locations. On Linux, the usual configuration file is
`~/.config/tessera/config.kdl`. To generate a fresh configuration:

```sh
mkdir -p ~/.config/tessera
tessera setup --dump-config > ~/.config/tessera/config.kdl
```

Review an existing configuration before replacing it. Existing users should read
the [migration guide](docs/MIGRATION.md): default state paths are separate, live
Zellij sessions are not transferred, and inherited legacy environment overrides
need attention. The `ZELLIJ*` environment variables, `zellij:` builtin URLs and
some Rust API names remain intentional compatibility interfaces.

Tessera's bundled UI components are statically linked Rust components. This fork
does not load standalone WebAssembly plugins. Layout syntax and aliases for
bundled components remain compatible; upstream plugin documentation may describe
features unavailable here.

Generate shell completions and startup integration from the installed executable:

```sh
tessera setup --generate-completion bash
tessera setup --generate-auto-start bash
tessera setup --generate-man-pages /tmp/tessera-man
```

Replace `bash` with your supported shell; see `tessera setup --help`.

## Development

From a source checkout, GNU Make provides grouped build and test commands:

```sh
make help
make build
make test
make lint
```

The existing Cargo and xtask commands remain available:

```sh
cargo xtask run
cargo xtask test
cargo fmt --all -- --check
```

See [CONTRIBUTING.md](CONTRIBUTING.md#make-target-families) for Make target families,
arguments, prerequisites and native component development, and
[docs/RELEASE.md](docs/RELEASE.md) for release preparation.

## Relationship to upstream

The [upstream Zellij project](https://github.com/zellij-org/zellij) created the
foundation on which Tessera is built. Its [documentation](https://zellij.dev/documentation/)
and [tutorials](https://zellij.dev/screencasts/) are useful background for shared
concepts. They describe upstream Zellij and may differ from this fork.

Report Tessera issues to [this fork's repository](https://github.com/jsco2t/zellij/issues).
Upstream maintainers, community channels and sponsors do not imply support for or
endorsement of Tessera. [GOVERNANCE.md](GOVERNANCE.md) preserves the upstream
governance record as historical context. [CHANGELOG.md](CHANGELOG.md) retains
historical release names and links.

## License

Tessera retains the upstream MIT license, including
`Copyright (c) 2020 Zellij contributors`. See [LICENSE.md](LICENSE.md) for the
unaltered upstream grant and disclaimer, [LICENSING.md](LICENSING.md) for provenance,
and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) for third-party notices.
