# Contextual keybinding help

This patch adds opt-in contextual help to the existing built-in `zellij:bars`
plugin. It targets `1163a392ac241c5808fe69a7ff37e2d0dc9d9438`
(`jsco2t/v0.47.0-1`, Zellij 0.47.0). The validation section records the
checks performed and the limits of that evidence.

Entering Tmux or another command mode opens a nonfocused overlay containing the
active mode's effective bindings. Ordinary command keys retain their existing
meaning. Returning to Normal, entering a text-entry mode, or leaving the
applicable view dismisses the overlay. Manual help in Normal documents only
Zellij's actual bindings, including the configured leader.

The later user clarification authorizes clickable commands. A tap/click executes
on release, after checking that no drag occurred and that the binding is still
current. Dragging scrolls instead of executing the pressed row. The help never
intercepts keyboard input or executes a command merely because it is displayed.

## Configuration

Keep the existing compact-top layout and unrelated configuration. Add the new
settings to the existing alias; `contextual_help` and
`contextual_help_delay_ms` are settings introduced by this patch. `role` and
`tooltip` already exist in this revision.

```kdl
plugins {
    compact-bar location="zellij:bars" {
        role "compact-bar"
        tooltip "Ctrl ]"
        contextual_help true
        contextual_help_delay_ms 0
    }
}
```

The layout must load the same configured alias. Check the actual
`~/.config/zellij/layouts/compact-top.kdl`: if it loads `tab-bar`, settings on
`compact-bar` do not apply. That mismatch leaves the default branding/mode
presentation and prevents automatic contextual help. Change only that plugin
reference to `compact-bar`; retain any existing `hide_zellij` and
`mode_indicator` settings in the alias. The matching layout is:

```kdl
layout {
    pane size=1 borderless=true {
        plugin location="compact-bar"
    }
    pane
}
```

Configure manual help explicitly through the ordinary keymap. With contextual
help enabled, the compact bar does **not** install or rewrite the shortcut at
runtime. Raw SSH Ctrl ] (`0x1d`) is normalized to the chord only when that mode
explicitly binds it. Unbound control bytes keep their prior mode-specific
handling, including application pass-through in Normal/Locked. Existing CSI-u
input is unaffected. The `tooltip` value remains an indicator; the explicit binding below
makes Ctrl ] operate the new help. Merge these bindings into existing blocks,
retaining the user's `clear-defaults`, leader, cancellation and other actions.
Combine the snippets into the existing single top-level `keybinds` block; do not
append another one, because this parser reads the first such block.

```kdl
keybinds {
    shared {
        bind "Ctrl ]" {
            MessagePlugin "compact-bar" { name "contextual_help_toggle"; }
        }
    }
    shared_except "normal" "locked" "entersearch" "renametab" "renamepane" "renamesession" "prompt" {
        bind "Ctrl n" {
            MessagePlugin "compact-bar" { name "contextual_help_next"; }
        }
        bind "Ctrl p" {
            MessagePlugin "compact-bar" { name "contextual_help_previous"; }
        }
    }
}
```

These paging keys are examples, not defaults or reserved keys. Choose keys that
are free in the resolved command-mode map. Normal application input gains no
paging bindings from this example. The overlay also has clickable `<`, `>` and
`Hide` controls, so a manually opened Normal reference can be paged by pointer
without assigning more global keys.

The leader itself continues to use ordinary bindings, for example:

```kdl
keybinds {
    normal {
        bind "Ctrl Space" { SwitchToMode "Tmux"; }
    }
    tmux {
        bind "h" "Left" { MoveFocus "Left"; SwitchToMode "Normal"; }
        bind "r" { SwitchToMode "Resize"; }
        bind "[" { SwitchToMode "Scroll"; }
        bind "Esc" "Enter" "Ctrl c" { SwitchToMode "Normal"; }
        bind "Ctrl Space" { Write 0; SwitchToMode "Normal"; }
    }
}
```

A fuller [leader regression fixture](../default-plugins/bars/src/contextual_help/fixtures/leader.kdl)
is parsed by the target parser in tests. Its correct stacked-pane spelling is
`NewPane "stacked"`. The fixture is test input, never a production source of
help data. Do not replace an existing configuration wholesale with that fixture.

| New setting | Default | Meaning |
| --- | --- | --- |
| `contextual_help` | `false` | Enable the contextual overlay for this compact bar's tab. |
| `contextual_help_delay_ms` | `0` | Automatic show delay, clamped to 0–10000 ms. Invalid values use zero. Manual invocation is immediate. |

Enable/disable settings apply to loaded plugin slots. Validate changes in a new
session using the patched executable. An older installed binary or already
running server can also report 0.47.0 while lacking this feature; a client binary
replacement does not upgrade an existing server. Keep long-lived sessions running
until an explicit restart is appropriate. New sessions load the corrected alias
and keep existing pane invocations and the hidden-bars fallback consistent. Keybinding reloads are live: help receives the
host's newly resolved map and invalidates old click targets. No independent
configuration reader or file watcher is added.

## Reading and using help

Commands appear in deterministic categories, with navigation and creation first,
then pane/tab management, modes, scroll/search, session, miscellaneous and close
controls. Equivalent aliases share an entry when a bounded fingerprint is available;
oversized or non-JSON-native sequences remain separately visible without losing
shortcuts. Bindings with different action sequences remain distinct. Numbered tab bindings remain explicit. The labels distinguish
fullscreen from fullscreen without UI, floating visibility from embedding, and
detach from quit.

Wide popups use two columns, preserving priority across the top row. Narrow
popups wrap keys and labels into a single column. Dimensions are clamped by the
host to the workspace viewport, without resizing terminal panes or adding a
permanent row. Existing themed text primitives use the active client theme,
including Nightfox. The popup stays below the existing top compact bar when the
workspace viewport permits it.

The footer shows the visible line range and total. Use wheel scrolling,
click-and-drag vertically, the clickable `<`/`>` controls, or the explicitly
configured paging bindings. All entries remain reachable. Tiny viewports that
cannot fit the frame show `+ Help`; enlarge the terminal to read the reference.
Paging is usable once there is room for the frame.
No font icons, function keys, Alt/Super remapping or horizontal scrolling are
required.

The overlay receives pointer events inside its rectangle; events outside retain
ordinary routing. Dragging out cancels pending activation. A second click is
ignored while an accepted sequence is executing. Click dispatch is best effort:
a mode/keymap/view change can cause the host to reject a stale request, and a
normal dispatcher error or terminating action can stop a sequence. No action is
replayed automatically.

Ctrl ] closes an open or delayed overlay and suppresses automatic reopening for
the rest of that mode visit. A later explicit toggle can reopen it. Changing to
another command mode replaces the contents; Normal and text-entry modes are not
automatically obstructed. Missing metadata displays `Keymap not available yet`;
a known empty mode displays `No bindings in this mode`.

Physical SSH clients must forward mouse tracking for taps and drags to reach
Zellij. Actual ShellFish gesture translation and physical macOS/iOS keyboards
remain unverified until exercised on those clients; a local SGR-mouse integration
test cannot establish device behavior.

## Architecture and trust boundary

The existing native tooltip deliberately selects predefined actions per mode and
returns no entries for Tmux. Its restricted automatic-mode policy also excludes
Tmux. This patch retains that native behavior when the new feature is disabled.
It reuses the built-in shared bars artifact and existing nonfocused information
popup machinery, rather than adding a separately loaded plugin or a new native
renderer.

A native renderer would place the description, layout and pointer controller in
the server's native memory boundary and duplicate existing UI machinery. It would
increase core maintenance without a verified privilege reduction, since this
built-in plugin already has implicit broad authority. A separate WASM plugin
would add another runtime artifact and need broad popup/action permissions.
The existing built-in approach meets the behavior through the approved narrow
boundary changes, so neither alternative is needed.

The legacy plugin keymap protocol is lossy: unsupported actions and keys can be
dropped, and some represented actions lose arguments. For example, a Copy plus
Normal transition loses Copy, plugin messages lose their details, and F20 has no
legacy key representation. Consequently, a UI-only modification could not meet
the complete-discovery and accurate-click requirements.

The approved boundary extension adds a separately subscribed
`ResolvedKeybinds(Option<KeybindsVec>)` event. It carries same-version typed
metadata using existing Serde/JSON dependencies; a private adapter preserves
layout-constraint maps and nested action data without changing ordinary action
or persistent serialization. `Some([])` is a legitimate empty map; missing,
malformed or unserializable metadata becomes unavailable and clears contextual
entries. Existing `InitialKeybinds` and its compatibility behavior remain intact.

A deliberate click sends a narrow `RunKeybinding` request containing the mode,
key and expected complete sequence. The host checks the acting client, actual
popup slot, active view/mode, and exact current binding, then runs the host's
original sequence through ordinary dispatch. It does not execute arbitrary
replacement actions supplied by the UI. Completion targets the persistent shared
instance so a mode transition closing the popup does not drop later actions.
Ambiguous legacy-action/new-binding payloads and malformed binding requests are
rejected without fallback.

Popup requests carry a mode visit nonce and originating client/tab/mode. The
controller rejects stale slots, including an older visit completing during a
new visit. Delayed help uses a client-scoped timer event; existing shared global
timer semantics are retained. The host rejects changed origins and honors pre-creation close/resize
requests before displaying a popup. Hidden bars do not open a second legacy
mode-hints overlay over opted-in contextual help.

Built-in does not mean least privilege. In this revision built-in plugins bypass
command and event permission checks. WASI initialization inherits the environment
and preopens existing host/data/cache/temp directories. This feature does not use
those capabilities to inspect files, pane contents, scrollback, clipboard,
environment or credentials. It introduces no external plugin, second WASM
runtime, network service, telemetry, helper process, runtime downloader, new
permission grant or new dependency. Existing built-in WASM execution remains.

For externally loaded code, the new metadata event maps to existing
`ReadApplicationState`, clicked dispatch maps to existing `RunActionsAsUser`, and
popup operations require `ChangeApplicationState`. Those are broad permissions,
not help-only capabilities. The host's clicked-binding operation additionally
requires the current built-in contextual popup. This is not a proposal to grant
those permissions to another plugin.

Labels contain safe operation names and selected semantic arguments such as
direction/tab number. Configured commands, paths, environment, bytes, plugin
values and arbitrary text are not displayed. Control/format characters are
sanitized and label work is bounded. Requests redact action arguments in Debug,
and codec errors use static messages. No help history or usage tracking is
persisted. These safeguards are not an audit of Zellij, its WASM runtime or the OS.

## Building this revision without web-server support

The observed local release fingerprint enables exactly `plugins_from_target`
and `vendored_curl`. It excludes `web_server_capability` and `terminal`. The
installed binary reports 0.47.0, which does not establish its exact commit or
features. This patch does not replace it.

The checkout requires Rust 1.95.0, the `wasm32-wasip1` target and the Protobuf
compiler `protoc`. The official `xtask` build regenerates protobufs when schemas
are newer than generated sources, so checked-in generated Rust does not remove
this prerequisite. On Debian, the documented package is `protobuf-compiler`:

```sh
sudo apt-get install protobuf-compiler
protoc --version
```

If `protoc` is outside PATH, set `PROTOC` to its absolute executable path. CI
pins version 23.4. For this checkout, that same official compiler was provisioned
under ignored `target/build-tools/protoc-23.4`, without a global installation.
The official build can use it directly:

```sh
PROTOC="$PWD/target/build-tools/protoc-23.4/bin/protoc" \
  cargo xtask build --release -- \
  --no-default-features --features plugins_from_target,vendored_curl --locked
```

With a compiler already on PATH, omit the `PROTOC` prefix. These forwarded Cargo
arguments preserve the exact two-feature selection. The simpler
`cargo xtask build --release --no-web` keeps other default features, including
`terminal`. The wrapper rebuilds plugins, copies them into bundled assets and
builds `target/release/zellij`; it does not install that binary.

Build dependencies already in Cargo.lock may need an initial download; runtime
help is offline. The equivalent explicit build stages are below. Release builds
embed `zellij-utils/assets/plugins` even with `plugins_from_target` enabled.

```sh
cargo build --locked --release --target wasm32-wasip1 \
  -p bars -p strider -p session-manager -p configuration -p plugin-manager \
  -p about -p share -p multiple-select -p layout-manager -p prompt \
  -p context-menu -p devtools
# Back up existing asset files first if retaining a source-only working diff.
for plugin in bars strider session-manager configuration plugin-manager about share multiple-select layout-manager prompt context-menu devtools; do
    cp "target/wasm32-wasip1/release/$plugin.wasm" "zellij-utils/assets/plugins/$plugin.wasm"
done
cargo build --locked --release --bin zellij \
  --no-default-features --features plugins_from_target,vendored_curl
./target/release/zellij --version
```

The latest tested executable, including the post-Quit shutdown repair, is
`target/contextual-help/zellij-shutdown`; the current `target/release/zellij`
contains that same build. Earlier retained executables document earlier gates.
Start a new session with this build to use the repair; existing servers keep
the code with which they started.

This is a local build, not an installation. Only after approving replacement of
the existing binary, install it explicitly, for example:

```sh
install -m 0755 target/release/zellij "$HOME/.cargo/bin/zellij"
```

Retain a backup first. Replacing a client binary does not upgrade a running
server; verify changes in a new disposable session before restarting long-lived
work. Do not kill running agent sessions just to test this feature.

For development integration tests without overwriting release assets:

```sh
cargo build --locked --target wasm32-wasip1 \
  -p bars -p strider -p session-manager -p configuration -p plugin-manager \
  -p about -p share -p multiple-select -p layout-manager -p prompt \
  -p context-menu -p devtools -p fixture-plugin-for-tests
cargo test --locked -p zellij-integration-tests \
  --features zellij-utils/plugins_from_target --test contextual_help
```

Always rebuild both WASM and host after changing the metadata codec. Mismatched
artifacts can report unavailable metadata. The integration crate already enables
web/desktop capabilities in its dev dependencies; those tests alone do not prove
the separately built release binary excludes them. Use the no-default-feature
native command above and inspect its resolved feature graph.

## Disablement and rollback

Set `contextual_help false` or remove that setting and restart the session to
restore the existing native tooltip behavior. Keep the compact bar and the
user's keymap. Remove only the explicit contextual help/page bindings added for
this feature; preserve existing leader, cancellation and double-leader actions.
Native `tooltip "Ctrl ]"` retains its original runtime shortcut behavior when
contextual help is disabled.

For a binary rollback, restore the retained earlier binary and use a new session.
For a source rollback, revert only this patch's Rust, schema, test and documentation
changes; do not discard unrelated work or local configuration. Locally generated
WASM assets are build outputs and should not be part of the source contribution.

No manifest or lockfile dependency change is introduced. Existing notices are
preserved. The resolved existing no-web normal/build dependency tree declares
`MPL-2.0` for `colored 3.1.1` and `option-ext 0.2.0`; the workspace's MIT license
does not establish that every dependency is MIT or resolve their obligations. `THIRD_PARTY_LICENSES.md` identifies a GPL-3.0-or-later Emacs tutorial
recording used only as a test fixture and excluded from the binary. No whole-graph
license audit or general legal-compliance claim is made.

## Validation and limits

The full unit/package check used Rust 1.95.0 and the unchanged lockfile:

```sh
cargo test -p zellij-utils -p zellij-server -p zellij-client -p zellij-tile \
  -p bars --offline --locked
```

It passed 4,920 tests: bars 278, client 182, server 3,039, tile 115, utils
1,268, distribution tests 25, and documentation tests 13. The standard suites
left 208 server tests and two utils downloader tests ignored; these are not
counted as passes. The baseline bars suite passed 240 tests before implementation.
An initial restricted-environment utils run failed 12 local-socket tests; its
nonzero result is retained separately from the successful unrestricted rerun.

A later isolated plugin-system gate explicitly ran 204 of the previously ignored
server tests: 190 plugin/API, 11 shared-client/slot and three startup/reload tests
all passed. The remaining three localhost-downloader tests, one unrelated
grapheme performance test, and two utils downloader tests were not run. A first
partial attempt was stopped after snapshot lookup failed without an explicit
workspace root; the corrected harness used the actual workspace and read-only
snapshot settings, with no source or snapshot changes. Tests used locally built
fixture WASM, disposable directories and sanitized fake environment values.
All 14 user-built source WASM assets were preserved byte for byte.

The matching-codec real-WASM feature suite passed all 17 tests:

```sh
cargo test -p zellij-integration-tests \
  --features zellij-utils/plugins_from_target --offline --locked \
  --test contextual_help -- --nocapture --test-threads=2
```

These exercise resolved initial/reloaded maps, custom and stock configurations,
exactly one NUL for double leader, raw cancellations and Ctrl ], unchanged pane
geometry, application input, text and persistent command modes, delayed display,
suppression, independent clients, phone scrolling/paging/dragging/tapping,
resizing, safe descriptions, session-switch round trips with distinct effective
keymaps, tab/fullscreen/detach/reconnect lifecycle, and native disabled behavior.
The added desktop/phone configuration cases load the actual named default layout
from a test fixture and verify the configured mode indicator, hidden branding,
automatic/manual help and ordinary input. They first reproduced all three
reported symptoms with `tab-bar`; changing only the fixture alias to
`compact-bar` made the unchanged assertions pass. An intermediate 16/17 run
failed a test-side immediate mode-paint assertion; waiting for the Normal repaint
kept that requirement intact. The final full 17/17 run passed in 53.03 seconds.
A disposable copy of the user's complete configuration and corrected layout also
passed real no-web PTY checks at 80×24 and 40×20 with outbound networking denied.
The user's live config was preserved; only the layout alias was corrected with a
backup. The installed and existing running executables still lack the feature,
so a new session must use the patched binary explicitly. Current bars WASM bytes were verified embedded in the
tested host. Earlier feature gates failed and exposed missing client identity,
raw Ctrl ] normalization and timer delivery; those failures were retained and
corrected before the final passing run.

The six upstream terminal targets passed all 80 tests: bar mouse 12, bar styles
10, hidden bars 8, modes 16, presets 13, and context menus 21. After Cargo built
the targets, the bar-style and remaining target executables were invoked directly
from `target/debug/deps` with `--test-threads=1`. To reproduce all six using Cargo,
run serially because the existing bar-style tests reuse a fixed session name:

```sh
cargo test -p zellij-integration-tests \
  --features zellij-utils/plugins_from_target --offline --locked \
  --test bar_styles --test bar_mouse --test hidden_bars --test modes \
  --test keybind_presets --test context_menu -- --test-threads=1
```

The first parallel attempt passed the 12 mouse tests but failed eight of ten
bar-style tests through same-session socket/startup collisions. The unchanged
bar-style executable then passed all ten serially, with no snapshot changes.
The locally built 12 release plugins and the no-web native release both built
successfully with the commands above, adding `--offline` for the cached final
runs. The native build completed in 9m13s; its recorded root features are exactly
`plugins_from_target,vendored_curl`. The normal/build feature graph excludes
`web_server_capability` and `zellij-terminal`. Current release bars WASM bytes
were verified embedded in the resulting executable. Original bundled source
WASM assets were restored byte for byte, leaving a source-only patch.

The separately retained executable is `target/contextual-help/zellij`; it reports
0.47.0 and was not installed. In an empty user/network namespace, an outbound
connection probe returned `ENETUNREACH` and the actual PTY smoke check passed:
Tmux help, exactly one NUL, ordinary application input, manual Normal help, the
existing quit confirmation, and clean exit. The disposable Python receiver was
a test application, not a feature runtime helper. The reproducible script and
logs are retained in the pipeline's `evidence/` directory. The invocation was:

```sh
unshare --user --map-root-user --net python3 /tmp/verify-contextual-no-web.py \
  "$PWD/target/contextual-help/zellij" "$PWD"
```

The first two smoke attempts passed the input/help assertions but failed at
shutdown because the harness first omitted confirmation, then selected Cancel
by moving down from the already selected Quit item. The final harness follows
the checked-out confirmation behavior. Those failed results are retained; no
production source changed to fix them.

Authored Rust formatting and `git diff --check` passed. Generated Prost sources
retain their existing generator formatting. Initial validation used synchronized
checked-in sources because `protoc` was unavailable. A build follow-up provisioned
the CI-pinned compiler locally and actually regenerated the two modified Prost
files. Only variant order and schema comments differed; tags and payload types
were unchanged. All ten focused codec/input regressions passed after regeneration,
and the incremental generated-code review found no issues. No manifest or
lockfile was changed.

The follow-up official `cargo xtask build --release` command shown above passed
with that local compiler: plugins completed in 3m07s, the native release in
8m22s, and the complete task in 689 seconds. Its executable is retained at
`target/contextual-help/zellij-xtask`, with exactly the same two root features.
Its current release bars WASM was verified embedded, original bundled source
assets were restored, and the actual network-denied PTY smoke test passed again
using this executable, including help, input/NUL behavior and clean shutdown.
The compiler was provisioned only under ignored build output; no global package
or installed Zellij binary was changed.

An earlier feature run exposed a post-Quit screen-thread panic: the plugin
receiver had exited before a queued pane update drained. The user subsequently
authorized repairing that existing core shutdown race. `SessionMetaData::drop`
now keeps plugin, writer and background consumers alive until Screen and PTY
have joined, then keeps writer/background alive through plugin-thread cleanup.
Early SessionEnding, PTY Exit and Screen Exit requests remain intact. Screen owns
its bounded receivers; joining it first releases blocked producers.

The test-first regression uses real Drop with controlled workers, strict sends,
independent outcome channels and delivery acknowledgements. Before the fix,
two assertions failed for a lost final plugin update and prematurely stopped
writer/background consumers; the bounded-channel case already passed. Moving
the Exit requests made all three pass with unchanged assertions. A per-session
`cfg(test)` hook provides the controlled boundary without a runtime API or global
hook. The full serial server suite passed 3,042 tests with 208 standard ignored;
the strict serial feature gate passed 17/17 and additionally found zero worker
panics or failed pane/tab updates. Thirteen relevant BeforeClose/shared/startup
plugin regressions also passed.

The first parallel server run had one asynchronous resize-marker snapshot
failure before this destructor ran; current and old-binary isolated cases and
the complete serial run passed without snapshot edits. The first parallel
feature run missed one watched config reload; its unchanged isolated and serial
cases passed. Existing polling-watcher readiness/timestamp limits are plausible,
but the exact missed-event cause was not proved. Original failures and a separate
wrong-working-directory fixture setup attempt are retained with the final gates.
The official no-web core-only rebuild passed in 482 seconds using
`cargo xtask build --release --no-plugins -- --no-default-features --features plugins_from_target,vendored_curl --locked --offline`
with the existing local `PROTOC`. Plugin rebuild was skipped because this repair
changes only native shutdown code and the locally built WASM was unchanged.
The new executable is `target/contextual-help/zellij-shutdown` (also
`target/release/zellij`), with exactly those two root features and the current
release bars bytes verified embedded. Actual-config offline PTY checks passed at
80×24 and 40×20: they identified the disposable server, waited for both client and
server exit, drained late terminal output, and checked terminal/server logs for
panic and failed pane/tab updates. Outbound access returned `ENETUNREACH`.
User config/layout, installed binary, active sessions and all 14 user-built source
WASM assets were preserved.

This targeted correction does not change existing join-error reporting, join
every detached task, or prove that all BeforeClose callbacks finish. Plugin
shutdown retains its existing three-second task wait and later unload scheduling.
The tests and explicit panic-log gate cover the repaired producer/consumer race;
they do not establish a general audit of asynchronous cleanup.

Independent `reviewomatic mode:local` review covered all tracked and new code
through nine code-review perspectives. Supported cross-component findings were
fixed, tested and reviewed again; the final affected-code review had no remaining
reportable findings. Documentation has a separate technical/language/structure
review. These reviews do not establish a whole-project security audit.

Actual ShellFish, macOS and iOS device tests remain unverified, using the original
specification's explicit allowance for a documented manual procedure.

The original parser/transport probe established the legacy loss independently:
Copy plus Normal became one action, both configured plugin messages changed,
plain `NewPane "stacked"` survived, and F20 disappeared. The saved test-only
probe is in the pipeline's `evidence/transport-probe.rs`. A stale-asset runtime
baseline enters Tmux but cannot show the new contextual overlay.

For physical-client verification, connect over SSH from the real client, enable
mouse forwarding, and check Ctrl Space, Ctrl ], double leader, Esc/Enter/Ctrl c,
persistent command modes, text entry and ordinary application shortcuts. Resize
or rotate through desktop and portrait-phone sizes. Scroll with wheel and touch
drag, release after dragging without activating a row, then tap a visible command
and verify it runs once. Attach a second client and check that help, suppression
and actions stay with the intended client/view. Capture only disposable fake
inputs, never credentials or real command arguments.

An upstream submission should separate the complete metadata/click boundary and
popup lifecycle corrections from the opt-in bars UI, with their focused tests.
Follow `CONTRIBUTING.md`: maintainers have limited review capacity and discourage
LLM-written PR descriptions. No issue or contribution has been submitted publicly.
