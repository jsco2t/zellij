# Sidebar

The sidebar is an optional, selectable view of running sessions, tabs, and panes. It
uses the bundled `bars` WASM plugin and can replace the horizontal bars or run beside
them.

Start a session with either bundled layout:

```sh
zellij --new-session-with-layout sidebar
zellij --new-session-with-layout sidebar-with-bars
```

To use it for new sessions, add `default_layout "sidebar"` to your configuration.
Both layouts include a default tab template, so newly created tabs retain the sidebar.
The existing default layout stays the same.

## Navigation

Use your usual pane navigation to focus the sidebar: with the default bindings,
`Ctrl p`, then `h` or Left. Up/Down pane movements, including custom bindings, move
through its entries. Right moves focus back into the content panes. In normal or
locked mode, Up/Down and `j`/`k` move through entries. The hierarchy stays expanded;
Left or `h` leaves it unchanged. Right or `l` returns to content. Home/End and PageUp/PageDown navigate longer lists.

Enter on a session, tab, or pane moves focus to that destination. Enter on the
Inbox action opens the full session manager on its Inbox tab, including when the
Inbox is empty or attention is disabled. This also works in the compact
sidebar. Navigating alone does not open a tooltip.

In Normal mode while the sidebar has keyboard focus, `r` opens a rename prompt for
the selected live session, tab, or pane. Enter confirms and Esc cancels. The prompt
identifies the target and starts with its current name; it also works from the
collapsed rail, where session and tab rows are available. `c` creates a new tab in
the selected session, or in the owning session of a selected tab or pane, without
moving focus out of the sidebar. Other live sessions can be managed this way too.
Inbox and unavailable entries cannot be renamed or receive new tabs. Older session
metadata without a stable session identity must refresh before these actions are
available.

If Zellij cannot confirm a change, reopen help to refresh the session information
before trying again. The original change may already have completed.

Activate your configured help-tooltip key while focused in the sidebar to see its
available `r` and `c` shortcuts. Help does not take keyboard focus. Entering Tmux mode
uses that mode's configured shortcuts and help instead; the sidebar-local shortcuts
resume when you return to Normal mode. Outside the sidebar, these letters keep their
normal application or configured keybinding behavior.

When you start a global tab, pane, or session rename from content, a small editing
cue identifies the target and shows the proposed name. An empty name shows
`Enter name...`. The cue stays visible even with a collapsed sidebar or hidden
pane frames and does not take keyboard focus. Enter confirms; your configured
Esc or Ctrl-C cancellation restores the original name.

The framed panel has a full-width mode header using the same mode colors as the
horizontal bars. Its `‹` control collapses the sidebar. The Inbox action has a `›`
marker and separate counts below it:

```text
Inbox:
  1 working
  5 running
```

Working counts unmuted panes actively working, including remote panes. Running
counts local sessions, including the current session and detached sessions.
A separate warning reports items needing input. Working shows `-` while attention
tracking is disabled or its first update is pending. Running stays available.
Clicking the Inbox label or either count opens the full Inbox. The Sessions
heading shows the number of running local sessions. These controls stay pinned while
the hierarchy scrolls. Below them, the tree lists running sessions, including detached
sessions, with tabs and content panes underneath. UI
bars themselves are omitted from the pane list. `*` marks the current session,
active tabs, and their focused panes; inactive tabs’ remembered pane focus is not
marked. Panes needing input use `!`. A full-row background marks the navigation
selection; active locations and urgency remain visible through `*` and `!`.
The frame accent indicates keyboard focus.

The sidebar and full session manager use the same session-tree, navigation-target,
and attention rules. An entry whose attention state is Working has an animated
marker beside its name. The animation continues without new pane-title or terminal
output updates, including after switching or attaching to a session. It stops when
the entry stops working or becomes muted; entries needing input retain their urgency.

## Collapse and configuration

While the sidebar is focused in normal or locked mode, Tab toggles between the default
22 columns and a 4-column rail. You can also click the expanded header’s `‹` or the
compact mode indicator to toggle. Compact mode shows a bracketed mode letter such as
`[N]│`, followed by the same counts:

```text
i:
1w
5r
```

Counts above 99 use `+w` or `+r`; expand the sidebar for exact values. Disabled or
pending attention tracking shows `-w`. Session and tab initials with one-based indices
follow the Inbox block. Pane entries are hidden,
and gaps separate sessions. Three cells hold each label; the fourth draws the right
boundary. Enter keeps the same activation behavior.

Working entries use a spare label cell for the animation. When the label fills all
three cells, its underline animates instead, preserving the session or tab identity.
Simplified UI uses ASCII spinner frames. Hidden views and views with no visible
working entries do not run an animation timer.

Mouse controls follow the pane click preference: with the default
`mouse_click_through false`, first click to focus the sidebar, then click the control.
With `mouse_click_through true`, a control also acts on the click that focuses it.

The pane width is shared by attached clients. Each client keeps its own selection and
scroll position. A width request that cannot fit preserves the existing layout.

The `sidebar` alias can be configured in your `plugins` block:

```kdl
plugins {
    sidebar location="zellij:bars" {
        role "sidebar"
        width "30"
        collapsed_width "4" // default; 3 keeps the legacy rail without a boundary
        toggle_key "Tab"
    }
}
```

`width` is the default expanded width in terminal columns. It defaults to `22`
and accepts values of at least `5`; missing, invalid, or smaller values use `22`.
The sidebar applies it when its pane opens, including in newly created tabs,
and uses it again when expanding from the collapsed rail.

With the bundled `sidebar` layout, the configuration above is enough to use
30 columns. Its initial layout size of 22 does not need to be edited. This sets
the opening and expansion target; live configuration resizing is not guaranteed.
Terminal size changes and automatic relayout can apply the layout's initial width
again. Collapse and expand the sidebar to reapply the configured target.

To compose your own layout, place the sidebar at the left of a vertical split. Keep it
borderless (the plugin draws its own frame) so fullscreen content and floating panes
respect the space it reserves:

```kdl
layout {
    default_tab_template {
        pane split_direction="vertical" {
            pane size=22 borderless=true {
                plugin location="sidebar"
            }
            children
        }
    }
    tab {
        pane focus=true
    }
}
```

The sidebar applies the configured width after opening even if the layout's initial
size differs. Top and bottom bars can be placed around this split, as in
`sidebar-with-bars`; neither is required.

## Automatic collapsed opening

To open the sidebar collapsed on narrow terminals, add an optional column threshold:

```kdl
plugins {
    sidebar location="zellij:bars" {
        role "sidebar"
        auto_collapse_below "80"
    }
}
```

This example opens the compact rail below 80 columns. At exactly 80 columns or above,
it preserves the existing opening state. The threshold uses the full terminal area,
including the sidebar, rather than only the columns left for content. It depends on
available columns, so it also works when connecting over SSH from a phone.

The option is off by default. Omit it or set it to `"0"` to disable it; invalid values
are ignored. The rule is evaluated when a sidebar first opens for a client, including
new sessions, new tabs, and newly attached clients. It waits until terminal dimensions
are available. Later resizes and metadata updates do not undo a manual keyboard,
mouse, or pipe toggle. A new opening or reattachment can evaluate the rule again.

Sidebar widths and collapse state are shared within a session. The effective full
terminal area follows the smallest participating attached client, so a narrow phone
attachment can collapse the sidebars for desktop clients too. A wide attachment does
not force an already collapsed sidebar to expand.

## Testing a development build

For a debug host with optimized bundled plugins, build with:

```sh
cargo build --bin zellij --no-default-features \
    --features vendored_curl,web_server_capability,terminal
```

Then start a fresh server session with `target/debug/zellij --new-session-with-layout sidebar`.
Existing servers keep the plugins they loaded at startup.

The default Cargo features include `plugins_from_target`: debug builds embed the WASM
files from `target/wasm32-wasip1/debug`, rather than the optimized bundled assets.
Rebuilding only the release WASM assets does not update that default debug executable.
Unoptimized WASM is substantially slower under the interpreter, so use the command
above when evaluating responsiveness with the bundled plugins.

The development profile also optimizes the KDL dependency: parsing the bundled
themes and configuration otherwise adds seconds to debug-build startup.

Run the sidebar integration checks serially because their inventories include all
sessions created by the test process:

```sh
ZELLIJ_TEST_SERIAL=1 cargo test -p zellij-integration-tests --test sidebar \
    --test sidebar_dynamic \
    --test sidebar_peer_inventory \
    -- --test-threads=1
```

The performance checks require startup within 1.5 seconds and the final selection
after a 33-key burst through a 12-tab, 36-pane hierarchy within 500 milliseconds.
They also measure 64 individual arrow-key movements at 256×66 across periodic
refreshes, requiring 95% of the visible selection updates within 50 milliseconds.
That check parses each incoming frame incrementally so terminal history replay
does not inflate the input-to-display measurement.

The dynamic checks also exercise those individual-arrow timings while an agent is
working in a long hierarchy. They verify that markers keep advancing without new
status updates and that switching preserves the source session and agent.

The peer-inventory check enables saved metadata and background plugins. It verifies
that internal UI plugins stay out of the tree after activating a sidebar entry.

Run the native animation checks separately:

```sh
cargo test -p bars animation_
cargo test -p session-manager
```

These check cached-frame reuse, timer lifecycle, and the absence of inventory,
preview, focus, or geometry requests during sidebar animation ticks.
