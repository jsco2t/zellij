# Contributing to Tessera

Tessera is a fork of [Zellij](https://github.com/zellij-org/zellij), built on the
excellent work of its authors and contributors. Please discuss Tessera changes
and report bugs in [this fork's repository](https://github.com/jsco2t/zellij/issues).
Upstream community channels and roadmaps describe upstream work.

Read our [Code of Conduct](CODE_OF_CONDUCT.md) before contributing. Keep changes
focused, describe the observed behavior and verification, and discuss larger
changes with the fork maintainers before starting.

## Building

To build Tessera, we're using cargo xtask. This is a standalone package shipped
inside the repository, so you don't have to install additional dependencies.

Plain Cargo builds use checked-in protocol definitions. [`protoc`](https://github.com/protocolbuffers/protobuf#protobuf-compiler-installation) is needed when regenerating those definitions, including xtask workflows that detect newer protocol sources. Native components call Rust interfaces directly.

Here are some of the commands currently supported by the build system:

```sh
# Format code, build, then run tests
cargo xtask
# You can also perform these actions individually
cargo xtask format
cargo xtask build
cargo xtask test
# Run Tessera (optionally with additional arguments)
cargo xtask run
cargo xtask run -- -l strider
# Install Tessera to some directory
cargo xtask install /path/of/tessera/binary
```

You can see a list of all commands (with supported arguments) with `cargo xtask
--help`. For convenience, `xtask` may be shortened to `x`: `cargo x build` etc.

To run `test`, you will need the package `pkg-config` and a version of `openssl`.

### Make target families

From the repository root, GNU Make provides a common entry point to Cargo and
the existing xtask workflows. It requires a POSIX shell (on Windows, use an
environment such as MSYS2). `make` and `make help` list targets grouped by family.
Plain Make builds use Cargo's debug or release profile and the checked-in protocol
definitions; `cargo xtask build` retains its optimized development profile.

| Family | Targets | Purpose |
| --- | --- | --- |
| Build and run | `build`, `build-release`, `build-cli`, `build-check`, `build-e2e`, `run` | Build default binaries, CLI-only or SSH-test binaries; check workspace targets; launch Tessera. |
| Test | `test`, `test-unit`, `test-integration`, `test-integration-debug`, `test-desktop`, `test-e2e`, `test-smoke`, `test-packaging`, `test-fish` | Choose unit, whole-app, desktop, SSH, PTY, packaging or shell integration coverage. |
| Lint and format | `lint`, `lint-format`, `lint-clippy`, `format` | Check formatting and Clippy, or explicitly apply formatting. |
| Dependencies | `dependencies`, `dependencies-tools`, `dependencies-test` | Fetch locked Rust dependencies; install toolchain format/lint components or cargo-nextest. |
| Generate | `generate-proto`, `generate-manpages`, `generate-icons` | Regenerate protocol bindings, man pages or application artwork. |
| Clean | `clean`, `clean-release` | Remove Cargo artifacts, optionally only the release profile. |

`make build` produces `target/debug/tessera` and `tessera-terminal` (with `.exe`
on Windows). `make build-release` uses `target/release`. Native components are
linked automatically. `build-cli` omits the desktop terminal while keeping
vendored curl. `CARGO_TARGET_DIR` selects another output directory and is also
used by the smoke, packaging and Fish targets.

`make test` aliases `test-unit`: it tests workspace crates while excluding the
whole-app integration package. Ordinary ignored tests stay ignored. Integration
targets require **cargo-nextest** to keep each case in its own process; install it
with `make dependencies-test`. They reuse xtask's optimized development profile;
`test-integration-debug` uses the ordinary debug profile. Desktop tests require
Linux, Xvfb and the desktop libraries described in the CI workflow; `test-desktop`
requires that environment rather than silently accepting skipped desktop cases.

`test-e2e` builds the platform-specific test binary and runs the **five active root
SSH cases**. Start the disposable Docker or Podman SSH container as described
[below](#running-the-end-to-end-tests) first. Its bind mount must expose the selected
Cargo target directory at `/usr/src/tessera`. This target does not run the separately
ignored legacy server plugin tests. `test-smoke` uses Unix PTYs, `test-packaging`
needs Python 3.11+ and Debian's `dpkg-deb`, and `test-fish` needs Python 3 and Fish.
These three targets build the current debug binaries before checking them.

Use variables to pass arguments to the underlying tools:

```sh
make build ARGS='--jobs 4'
make build-release CARGO_FLAGS='--locked --offline'
make run ARGS='--session work'
make test TEST_ARGS='socket_recovery_keeps_the_tessera_namespace --nocapture'
make test-unit TEST_SCOPE='-p zellij-utils --lib'
make test-integration ARGS="--test app_panel"
make lint-clippy ARGS='-p zellij-utils'
make test-fish FISH=/path/to/fish
make test-smoke CARGO_TARGET_DIR=/tmp/tessera-build
```

`ARGS` supplies extra Cargo options for build, unit-test and Clippy targets,
application arguments for `run`, or nextest arguments for integration targets.
`TEST_ARGS` goes after Cargo's `--` for unit and SSH tests; `CLIPPY_ARGS` goes after
`--` for Clippy and defaults to `-D warnings`. `TEST_SCOPE` overrides the default workspace selection for unit
tests, for example to choose one package. `CARGO_FLAGS` defaults to `--locked` for
direct Cargo commands and the xtask bootstrap. Set `CARGO_NET_OFFLINE=true` when
every nested Cargo command in an xtask workflow must run offline.
`CARGO`, `RUSTUP`, `PYTHON` and `FISH` can
select tool executables. Dependency targets do not install operating-system
packages: Rust/rustup, GNU Make and any platform libraries must already be available.
Protocol generation needs `protoc`; SSH-test builds need the musl/zig prerequisites
described below. `make lint` checks formatting and rejects all Clippy warnings across
workspace targets. Use the pinned toolchain so local and CI diagnostics agree.

### Native components and distribution packaging

Bundled components (`bars`, `strider`, configuration screens and others) are ordinary
Rust library crates linked into the application. Cargo rebuilds them when their source
changes; no separate target, binary asset staging, or runtime plugin directory is needed.

```sh
cargo build --release --bin tessera
cargo test -p bars
```

Custom distributions supply a native component descriptor through
`Distribution::with_plugin`, alongside bundled configuration and layouts. See
`example/distribution` for a factory-based example. Builtins can be removed or replaced
using `without_plugin` and a descriptor under the same name.

Plain `cargo build` uses checked-in protocol definitions. `protoc` is required for
`cargo x proto`, the `regenerate_protobuf` feature, and xtask workflows when protocol
sources are newer than generated files.
The `terminal` and `vendored_curl` features are optional and
may be dropped with `--no-default-features`.

### Linux release builds

The Linux releases ship two builds per architecture. The `*-unknown-linux-musl` builds are
fully static and run anywhere, but cannot open the desktop terminal, because a static binary
cannot load Wayland, X11, OpenGL or fontconfig. The `*-unknown-linux-gnu` builds can, and still
start on machines without those libraries. They are built against glibc 2.17 with
[`cargo-zigbuild`](https://github.com/rust-cross/cargo-zigbuild), so they run on practically
every glibc-based distribution. To build one locally, install `zig` and
`cargo install --locked cargo-zigbuild`, then run:

```sh
cargo xtask ci cross x86_64-unknown-linux-gnu
bash .github/scripts/check-gnu-binary.sh target/x86_64-unknown-linux-gnu/release/tessera
```

## Running the end-to-end tests
Tessera includes some end-to-end tests which test the whole application as a black-box from the outside.
These tests connect over SSH to a disposable container containing the Tessera binary, send commands, and compare the terminal output against predefined snapshots. Docker and Podman both work: the Rust harness uses SSH rather than either runtime's API. The container isolates test cleanup, including killing Tessera processes and clearing temporary files.

<details>
<summary>macOS prerequisites (expand here):</summary>

The build uses `cargo-zigbuild` to cross-compile a native musl binary (arm64 on Apple Silicon, amd64 on Intel) so the Docker container runs without emulation on any Mac.

1. `cargo install cargo-zigbuild`
2. `brew install zig`
</details>


With Docker and Docker Compose installed, run these commands in the repository root:

1. `docker compose up -d` will start up the docker container
2. `cargo xtask ci e2e --build` will build the Tessera binary in the target folder, which is shared with the container
3. `cargo xtask ci e2e --test` will run the tests

To re-run the tests after you've changed something in the code base, be sure to repeat steps 2 and 3.

For rootless Podman on Linux, replace step 1 with the following command; Compose is not required. The user mapping lets the SSH test account write to `target` while preserving host file ownership. The test port is exposed only on localhost. Run only one of the Docker or Podman containers at a time.

```sh
mkdir -p target
podman run -d --name tessera-e2e --hostname tessera-e2e \
  --userns=keep-id --user 0:0 \
  -e PUID="$(id -u)" -e PGID="$(id -g)" -e TZ=Europe/Vienna \
  -e PASSWORD_ACCESS=true -e USER_PASSWORD=test -e USER_NAME=test \
  -v "$PWD/target:/usr/src/tessera" \
  -v "$PWD/src/tests/fixtures:/usr/src/tessera/fixtures:ro" \
  -p 127.0.0.1:2222:2222 ghcr.io/linuxserver/openssh-server
```

On Linux, the build also needs `musl-gcc` (provided by `musl-tools` on Debian). After testing, remove the disposable container with `podman rm -f tessera-e2e`, or use `docker compose down` for Docker. Never direct this harness at a host SSH server: its cleanup assumes a disposable filesystem and process namespace.

## Debugging / Troubleshooting while developing
Tessera uses the excellent [`log`](https://crates.io/crates/log) crate to handle its internal logging. The output of these logs will go to `/$temp_dir/tessera-<UID>/tessera-log/tessera.log` which `$temp_dir` refers to [std::env::temp_dir()](https://doc.rust-lang.org/std/env/fn.temp_dir.html). On most of operating systems it points to `/tmp`, but there are exceptions, such as `/var/folders/dr/xxxxxxxxxxxxxx/T/` for Mac.

Example:
```rust
let my_variable = some_function();
log::info!("my variable is: {:?}", my_variable);
```

Logs rotate at 16 MiB per file, controlled by `LOG_MAX_BYTES` in
[zellij-utils/src/logging.rs](zellij-utils/src/logging.rs).

When running Tessera with the `--debug` flag, Tessera will dump a copy of all bytes received over the pty for each pane in: `/$temp_dir/tessera-<UID>/tessera-log/tessera-<pane_id>.log`. These might be useful when troubleshooting terminal issues.

## Toolchain Versions and MSRV

Development aims to track the current stable Rust toolchain version, although
with a slight delay. The reason behind this is that users running `cargo
install --path . --locked` will use whatever toolchain version they have
installed locally and we cannot influence this (except for terminating
compilation on a "mismatch" from our expectation). By using current toolchain
versions we hope to ensure that bugs are caught before users experience them.
It hopefully also ensures that (at least for a certain time after a release has
been made) the binary obtained by installation from source doesn't deviate
(much at least) from the pre-built binaries attached as release assets. The
delay in toolchain updates is due to a certain amount of manual testing that is
performed afterward.

At this point in time, there is no MSRV policy. As our resources are limited,
we try to focus on making the code work with whatever development toolchain is
currently mentioned in `rust-toolchain.toml`. While it may still be possible to
compile Tessera with older Rust versions, we cannot offer support in such
situations.

For questions about the toolchain, open an issue in this fork's repository.


## Looking for something to work on?

Review [this fork's issues](https://github.com/jsco2t/zellij/issues) and discuss
the intended behavior and verification before taking on a larger change.
Internal crate paths retain their `zellij` spelling. Rust source consumers must
follow the API cleanup notes in [migration](docs/MIGRATION.md#rust-source-consumers).

## Tips for Code Contributions

### Prefer returning `Result`s instead of `unwrap`ing

- Add `use zellij_utils::errors::prelude::*;` to the file
- Make the function return `Result<T>`, with an appropriate `T` (Use `()` if there's nothing to return)
- Append `.context()` to any `Result` you get with a sensible error description (see [the docs][error-docs-context])
- Generate ad-hoc errors with `anyhow!(<SOME MESSAGE>)`
- *Further reading*: [See here][error-docs-result]

### Logging errors

- When there's a `Result` type around, use `.non_fatal()` on that instead of `log::error!`
- When there's a `Err` type around, use `Err::<(), _>(err).non_fatal()`
- Also attach context before logging!
- *Further reading*: [See here][error-docs-logging]

### Adding Concrete Errors, Handling Specific Errors

- Add a new variant to `zellij_utils::errors::ZellijError`, if needed
- Use `anyhow::Error::downcast_ref::<ZellijError>()` to recover underlying errors
- *Further reading*: [See here][error-docs-zellijerror]

[error-docs-context]: docs/ERROR_HANDLING.md#attaching-context
[error-docs-result]: docs/ERROR_HANDLING.md#converting-a-function-to-return-a-result-type
[error-docs-logging]: docs/ERROR_HANDLING.md#logging-errors
[error-docs-zellijerror]: docs/ERROR_HANDLING.md#adding-concrete-errors-handling-specific-errors


## Filing Issues

Bugs and enhancement suggestions are tracked as GitHub issues.

### Lacking API for plugin in Tessera?

Native components are linked into the executable; standalone WASM plugins are
not loaded by this fork. If an API is missing for a native component, open
[an issue][plugin-issue] describing the required behavior.

[plugin-issue]:
https://github.com/jsco2t/zellij/issues/new

### How Do I Submit A (Good) Bug Report?

After you've determined which repository your bug is related to and that the
issue is still present in the latest version of the master branch, create an
issue on that repository and provide the following information:

- Use a **clear and descriptive title** for the issue to identify the problem.
- Explain which **behavior you expected** to see instead and why.
- Describe the exact **steps to reproduce the problem** in as many details as
  necessary.
- When providing code samples, please use [code blocks][code-blocks].

### How Do I Submit A (Good) Enhancement Suggestion?

Instructions are similar to those for bug reports. Please provide the following
information:

- Use a **clear and descriptive title** for the issue to identify the
  suggestion.
- Provide a **description of the suggested enhancement** in as many details as
  necessary.
- When providing code samples, please use [code blocks][code-blocks].

[code-blocks]:
https://help.github.com/articles/creating-and-highlighting-code-blocks/

## Submitting Pull Requests

Instructions are similar to those for bug reports. Please provide the following
information:

- If this is not a trivial fix, consider **creating an issue to discuss first**
  and **later link to it from the PR**.
- Use a **clear and descriptive title** for the pull request.
    - Follow [Conventional Commit
      specification](https://www.conventionalcommits.org/en/v1.0.0/) where
      sufficiently large or impactful change is made.
- Provide a **description of the changes** in as many details as necessary.

Before submitting your pull request, also make sure that the following
conditions are met:

- Your new code **adheres to the code style** through running `cargo fmt`.
- Your new code **passes all existing and new tests** through running `cargo
  test`.
