# Migrating from Zellij to Tessera

Tessera is a fork of [Zellij](https://github.com/zellij-org/zellij), built on the
excellent work of the Zellij authors and contributors. The rename gives this
fork a distinct public identity while preserving upstream attribution and
selected interfaces that existing configurations and components use.

Tessera starts its own application version sequence at **0.1.0**. Earlier fork
builds used the upstream **0.47.0** version; the lower number starts independent
Tessera releases. Replace those early builds explicitly: automatic upgrade checks
compare version numbers and will not offer 0.1.0 over 0.47.0.

## Install and switch commands

Build from this checkout with `cargo install --path . --locked`. The application
is `tessera`; the desktop terminal command is `tessera terminal` and its separate
launcher is `tessera-terminal`. No `zellij` executable alias is installed.
Update shell aliases, launchers, scripts, editor integrations and command panes
that call `zellij` to call `tessera` when you want this fork. Upstream package
names and download scripts still select upstream Zellij.

A running server continues to use the executable and native components it started
with. Detaching and starting a new client does not upgrade that server. Quit old
sessions cleanly after saving work before switching versions.

## Start from a fresh environment

Default Tessera paths are separate from Zellij's. **An explicit legacy environment
override still wins.** `ZELLIJ_SOCKET_DIR` can point either executable at the same
socket directory, and inherited session names, IDs and pane IDs can affect action
routing. Sharing a runtime directory or attaching one executable to the other's
server is unsupported, even if their displayed version numbers match.

Switch from a fresh shell outside the old session. If necessary, clear the
following inherited values before starting Tessera:

```sh
unset ZELLIJ ZELLIJ_SOCKET_DIR ZELLIJ_SESSION_NAME ZELLIJ_SESSION_ID ZELLIJ_PANE_ID
tessera setup --check
tessera --session work
```

In PowerShell, remove the corresponding `Env:` entries before launching. Review
`ZELLIJ_CONFIG_FILE`, `ZELLIJ_CONFIG_DIR` and `ZELLIJ_LAYOUT_DIR` separately: keep
them only when deliberately reusing those locations. A persistent shell profile
can set these again; update that profile too. For an intentional socket override,
choose a new Tessera-only directory. Never copy socket or named-pipe files.

## Configuration, data and cache paths

`tessera setup --check` reports the actual directories for the current process.
The following table lists defaults; platform environment settings, compile-time
`PREFIX`, `--config`, `--config-dir`, `--data-dir` and legacy environment overrides
can change them.

| Purpose | Zellij location | Tessera location |
| --- | --- | --- |
| Unix home configuration (checked first when present) | `~/.config/zellij` | `~/.config/tessera` |
| Linux XDG configuration | `$XDG_CONFIG_HOME/zellij` or `~/.config/zellij` | `$XDG_CONFIG_HOME/tessera` or `~/.config/tessera` |
| Linux user data | `$XDG_DATA_HOME/zellij` or `~/.local/share/zellij` | `$XDG_DATA_HOME/tessera` or `~/.local/share/tessera` |
| Linux cache | `$XDG_CACHE_HOME/zellij` or `~/.cache/zellij` | `$XDG_CACHE_HOME/tessera` or `~/.cache/tessera` |
| Unix system configuration | `/etc/zellij` | `/etc/tessera` |
| Unix system data | `<PREFIX>/share/zellij`, normally `/usr/share/zellij` | `<PREFIX>/share/tessera`, normally `/usr/share/tessera` |
| macOS platform configuration and data | `~/Library/Application Support/org.Zellij-Contributors.Zellij` | `~/Library/Application Support/org.tessera.Tessera` |
| macOS cache | `~/Library/Caches/org.Zellij-Contributors.Zellij` | `~/Library/Caches/org.tessera.Tessera` |
| Windows configuration | `%APPDATA%\Zellij\config` | `%APPDATA%\Tessera\config` |
| Windows user data | `%APPDATA%\Zellij\data` | `%APPDATA%\Tessera\data` |
| Windows cache | `%LOCALAPPDATA%\Zellij\cache` | `%LOCALAPPDATA%\Tessera\cache` |
| Windows system configuration and data | `C:\ProgramData\Zellij` and its `data` subdirectory | `C:\ProgramData\Tessera` and its `data` subdirectory |

On macOS, the Unix home configuration directory is checked before the platform
Application Support directory. On Linux, runtime sockets normally live below
`$XDG_RUNTIME_DIR/tessera/contract_version_1`, falling back to
`<temporary-directory>/tessera-<uid>/contract_version_1`. macOS uses that temporary
fallback. Windows uses its temporary `tessera/contract_version_1` namespace with
named-pipe transport. The old namespaces use `zellij` in place of `tessera`.
Unix logs are under `<temporary-directory>/tessera-<uid>/tessera-log/tessera.log`;
Windows logs use `<temporary-directory>/tessera/tessera-log/tessera.log`.

### Reuse settings explicitly

Back up both old and new directories first. To copy the common Unix settings,
without overwriting any existing Tessera files:

```sh
mkdir -p ~/.config/tessera
cp -an ~/.config/zellij/. ~/.config/tessera/
tessera setup --check
```

Use your platform's copy tool for the paths in the table. Copy `config.kdl`,
`layouts/`, `themes/` and keybinding presets as needed. Review embedded absolute
paths and command lines after copying. Existing KDL option names, session names,
layout syntax, aliases and `zellij:` component URLs are retained. A copied option
such as `hide_zellij` keeps that spelling while controlling Tessera's branding.

Alternatively, `tessera --config-dir /path/to/old/config setup --check` deliberately
uses the old settings without moving them. A shared configuration can be rewritten
by configuration UI actions; use separate copies if both applications remain in
use. This flag does not migrate runtime sockets or attach to an old server.

## Sessions and saved state

Live processes and their PTYs cannot transfer from a running Zellij server to
Tessera. Save work and quit the old sessions; then start new Tessera sessions.
Session names remain arbitrary user text. This fork retains short session IDs,
cache filenames and the client/server contract format, but puts them under the
Tessera cache/runtime roots. Normal Tessera detach/reattach preserves the session's
identity. Matching format numbers do not establish compatibility with every
upstream release.

For users of an earlier build of **this fork** with the same persisted format,
optional saved-layout migration is possible after all old and new servers have
stopped. Back up both caches. The contract directory under the cache contains
`session_info/<session-id>/session-layout.kdl`, metadata, and
`session_index.sqlite`. Copy that saved contract directory as a unit into the new
cache only when the destination is empty. Retain the IDs and matching index;
do not merge two indexes or replace an active database. A socket override can
produce a `session_index-<suffix>.sqlite` file tied to that socket directory;
start fresh rather than renaming such an index to guess a match.

Inspect saved layouts for obsolete commands, paths and unsupported plugins before
using `tessera list-sessions` and `tessera attach <name>` to resurrect one. A
resurrected layout starts new processes; it does not restore process memory or
unsaved shell/program state. A failed or incompatible resurrection should leave
your backup available; use a fresh session and migrate the layout manually.
Tessera does not automatically copy, delete or convert Zellij caches.

The plugin permission cache `permissions.kdl` also moves with the cache root.
Retain it only if the relevant component identities and trust decisions still
apply. Review permissions rather than blindly importing another installation's
trust settings.

## Plugins, native components and Rust API compatibility

This fork supports **statically linked native components**, registered with
`Distribution::with_plugin` and a Rust component descriptor. Standalone WASM,
file and downloaded plugin execution is unsupported. The upstream plugin API
and plugin catalogue therefore do not guarantee that an upstream plugin runs
here; port a required plugin to a native component and rebuild the distribution.

The compatibility URL prefix is still `zellij:`. For example,
`plugin location="zellij:bars"` and aliases for `tab-bar`, `status-bar` and
`compact-bar` still select bundled components. Do not mechanically rewrite these
to `tessera:`. Existing aliases and native component names retain their spelling.

Internal workspace crates and source directories remain named `zellij-client`,
`zellij-server`, `zellij-utils`, `zellij-tile`, `zellij-terminal` and
`zellij-integration-tests`. The root package is `tessera`; its Rust library is
still `zellij`, including `run_zellij` and `Distribution::zellij` compatibility
entry points. A custom distribution can keep its source imports with a Cargo
alias such as:

```toml
zellij = { package = "tessera", path = "../path/to/checkout" }
```

This alias selects a local package; it is not a claim that a registry package has
been published. Protocol names and types such as `ZellijError` are retained.
Review and rebuild native components against this checkout when upgrading.

## Environment and shell integration

The application deliberately retains the `ZELLIJ*` environment namespace,
including `ZELLIJ`, `ZELLIJ_SESSION_NAME`, `ZELLIJ_SESSION_ID`, `ZELLIJ_PANE_ID`,
`ZELLIJ_SOCKET_DIR`, `ZELLIJ_CONFIG_FILE`, `ZELLIJ_CONFIG_DIR`,
`ZELLIJ_LAYOUT_DIR` and `ZELLIJ_DESKTOP_INTEGRATION`. Existing scripts and native
component interfaces rely on these values. No automatic `TESSERA_*` aliases are
introduced. The values identify the current Tessera process/session when set by
Tessera; their legacy spelling does not mean an upstream server owns them.

Regenerate completions and auto-start integration with the new executable:

```sh
tessera setup --generate-completion bash
tessera setup --generate-auto-start bash
```

Install each generated script in the appropriate location for your shell and
remove or disable old `zellij` auto-start hooks. Commands emitted by Tessera use
`tessera`, while environment and component URL compatibility names stay stable.

## Desktop identity and external follow-ups

The new application ID is `org.tessera.Tessera`, used by the Linux desktop entry,
Wayland app ID, X11 class and icons, and by the macOS bundle and notifications.
Windows shortcuts and notification registration use the AppUserModelID
`tessera.terminal`. The desktop names
are Tessera and Tessera.app. Existing default-terminal selections, pinned launchers,
shortcuts and window rules can still refer to `dev.zellij.Zellij`, `Zellij.app`
or the old executable; update them explicitly. Upstream and Tessera launchers
can coexist because the identities differ. Do not delete an upstream launcher
as part of installing Tessera. See [desktop packaging](PACKAGING_DESKTOP.md).

The current fork repository is [jsco2t/zellij](https://github.com/jsco2t/zellij).
External actions remain separate maintainer work:

- Rename the hosted repository and update redirects/links if desired.
- Select and register available Cargo and OS-package names, including any
  internally named crates, before publishing; upstream registrations do not
  grant publishing rights for this fork.
- Publish Tessera release artifacts, update package recipes and installer feeds,
  and arrange platform signing/notarization where required.
- Publish fork-specific documentation, screenshots/demo recordings and support
  destinations before advertising them as available.

Upstream documentation, historical release links, authors and sponsors continue
to identify upstream Zellij. They do not imply endorsement or fork support.

## Remaining Zellij references

Repository searches intentionally retain these categories:

| Category | Examples and reason |
| --- | --- |
| Attribution and legal | Original MIT notice, third-party license texts, contributor names and upstream acknowledgment. |
| History and recorded content | Historical CHANGELOG entries, upstream governance record, recorded terminal fixtures and snapshot provenance. |
| Compatibility | `ZELLIJ*`, `zellij:` URLs, KDL options, Rust crate/module/type/API names and generated protocol names. |
| Real source locations and upstream background | The current `jsco2t/zellij` repository URL and explicitly labeled upstream docs, commits and issue links. |

Current CLI invocations, help, visible application branding and distribution
artifacts use Tessera. The retained names above must be reviewed by meaning,
rather than removed with a global substitution.

## Rust source consumers

The lint cleanup changes Rust source APIs. Rebuild native components and update
callers when rebasing code onto this checkout. Crate names remain `zellij-*`.

Long argument lists now use named inputs such as `PluginPaneInit`, `PaneCreation`,
`LayoutApplication`, `GridResources` and `SessionStartup`. Construct these records
with the corresponding fields at the call site. Read-only helpers accept slices,
`&Path` or `&dyn Pane`; pass `box_value.as_ref()` when borrowing a boxed pane.

Large diagnostic and message payloads now use `Box<T>` (or `Option<Box<T>>`).
Construct these with `Box::new(payload)` and dereference when taking ownership
from a matched variant. Prefer the existing configuration error constructors or
`From<KdlError>` over directly constructing diagnostic variants. Serde tags,
protobuf field numbers, KDL syntax and session metadata text retain their existing
formats; the boxed payload contracts have regression tests.

Builder and conversion names follow Rust conventions: `into_setup_step`,
`entry_from_values` and the pane-frame builder's `with_pinned` replace their old
spellings. `SessionInfo` implements `Display`, so `.to_string()` continues to work.
The Rust parser variants `SyncOutput::Dcs` and `SyncOutput::Csi` retain the serialized
names `DCS` and `CSI` and the same terminal escape sequences.
