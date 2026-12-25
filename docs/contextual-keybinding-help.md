# Contextual keybinding help

This patch adds opt-in contextual help to the existing built-in `zellij:bars`
plugin. It targets `1163a392ac241c5808fe69a7ff37e2d0dc9d9438`
(`jsco2t/v0.47.0-1`, Zellij 0.47.0).

Entering Tmux or another command mode opens a nonfocused overlay containing the
active mode's effective bindings. Ordinary command keys retain their existing
meaning. Returning to Normal, entering a text-entry mode, or leaving the
applicable view dismisses the overlay. Manual help in Normal documents only
Tessera's actual bindings, including the configured leader.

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
`~/.config/tessera/layouts/compact-top.kdl`: if it loads `tab-bar`, settings on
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
Tessera. Actual ShellFish gesture translation and physical macOS/iOS keyboards
remain unverified until exercised on those clients; a local SGR-mouse integration
test cannot establish device behavior.

## Architecture and trust boundary

The existing native tooltip deliberately selects predefined actions per mode and
returns no entries for Tmux. Its restricted automatic-mode policy also excludes
Tmux. This patch retains that native behavior when the new feature is disabled.
It reuses the built-in shared bars component and existing nonfocused information
popup machinery.

Moving the renderer into the server core would couple the description, layout and
pointer controller to the core and duplicate existing UI machinery. Built-in
components already have broad authority. A separate native component would add
another component and callback lifecycle to maintain. Keeping this UI in shared
bars preserves its state and host-service boundaries.

The former executable-plugin keymap protocol was lossy: unsupported actions and
keys could be dropped, and some represented actions lost arguments. For example,
a Copy plus Normal transition lost Copy, plugin messages lost their details, and
F20 had no legacy key representation. The feature therefore introduced richer
metadata for complete discovery and accurate clicks.

The separately subscribed `ResolvedKeybinds(Option<KeybindsVec>)` event carries
native Rust metadata to components. Serialized click requests use a private
Serde/JSON adapter to preserve layout-constraint maps and nested action data without
changing ordinary action or persistent serialization. `Some([])` is a legitimate
empty map; `None` clears contextual entries. Existing `InitialKeybinds` behavior
remains intact.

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

Native components are trusted code linked into the application. They receive explicit
host services and component filesystem locations. Contextual help does not inspect
files, pane contents, scrollback, clipboard, environment, or credentials. The host's
clicked-binding operation requires the current built-in contextual popup and revalidates
its originating client, tab, mode and binding before executing it.

Labels contain safe operation names and selected semantic arguments such as
direction/tab number. Configured commands, paths, environment, bytes, plugin
values and arbitrary text are not displayed. Control/format characters are
sanitized and label work is bounded. Requests redact action arguments in Debug,
and codec errors use static messages. No help history or usage tracking is
persisted. These safeguards are not an audit of Tessera, its component runtime or the OS.

## Building this revision

Native components are linked from the Rust workspace. Build and verify the contextual
help behavior with:

```sh
cargo build --locked --bin tessera --no-default-features --features vendored_curl
cargo test -p bars --locked
cargo test -p zellij-integration-tests --test contextual_help --locked
```

Changing component state, metadata, or rendering code requires rebuilding the host
executable. Start a fresh server session to exercise the current code.
