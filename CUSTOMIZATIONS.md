# Bar branding and responsive mode indicator

This fork adds two configuration options to the built-in `zellij:bars` plugin,
for both the `tab-bar` and `compact-bar` roles. No dependencies or server changes
are required.

| Plugin option | Behavior |
| --- | --- |
| `hide_zellij true` | Remove the ` Zellij ` prefix and reclaim its columns. Defaults to `false`. |
| `mode_indicator true` | Put a responsive, colored mode indicator at the start of the bar, after branding if branding is enabled. |
| `mode_indicator false` | Hide the mode indicator, including the compact bar's original mode label. |
| `mode_indicator` omitted | Preserve upstream behavior: no mode in tab-bar, original mode label in compact-bar. |

The indicator uses at most a quarter of the available bar width and shrinks
further when the active tab and session attention indicator need space. For
example, ` NORMAL ` becomes ` NORM ` and then `N`; ` RESIZE ` becomes ` RSZ `
and then `R`. The single character has no padding. On extremely narrow bars,
tabs yield to the mode indicator. Resizing back restores the longer label.

The colors come from the active theme: emphasis 2 for Normal, emphasis 3 for
Locked, and emphasis 0 for command modes. Nested sessions retain their dimmed
appearance. No powerline font is needed for the indicator.

| Mode | Single character |
| --- | --- |
| Normal / Locked | `N` / `L` |
| Resize / Move | `R` / `M` |
| Pane / Tab | `P` / `T` |
| Scroll / EnterSearch / Search | `S` / `/` / `?` |
| RenameTab / RenamePane / RenameSession | `t` / `p` / `r` |
| Session / Prompt / Tmux | `s` / `!` / `C` |

For a customized bar, the shortest session attention indicator is reserved
before allocating space to labels and tabs, provided it fits alongside the
minimum prefix. Tab attention markers retain their existing rendering. In the
compact bar, attention takes precedence over the tooltip shortcut and nesting
hint; in tab-bar, it takes precedence over transient hints. Existing mouse
regions follow the resized prefix, including the compact bar's mode click
action, which returns to the base mode.

## Configuration

These are plugin options inside an alias or layout plugin block, rather than
top-level Zellij options. For a layout that loads `plugin location="tab-bar"`,
add this alias to the existing `plugins` block in `~/.config/zellij/config.kdl`:

```kdl
plugins {
    tab-bar location="zellij:bars" {
        role "tab-bar"
        hide_zellij true
        mode_indicator true
    }
    compact-bar location="zellij:bars" {
        role "compact-bar"
        hide_zellij true
        mode_indicator true
        tooltip "Ctrl ]"
    }
}
```

The local `compact-top.kdl` layout loads the `tab-bar` alias, so changing only
the `compact-bar` alias will not affect that layout. Keep existing aliases and
other configuration settings. Set `mode_indicator false` to hide both branding
and the mode label while keeping `hide_zellij true`. Options are per plugin
slot; all attached clients render their own current input mode and width.

## Build and install without the web server

From the checkout root, rebuild the modified WASM plugin and copy it into the
assets that release builds embed before installing:

```sh
rustup target add wasm32-wasip1
cargo build -p bars --target wasm32-wasip1 --release --locked
cp target/wasm32-wasip1/release/bars.wasm zellij-utils/assets/plugins/bars.wasm
cargo install --path . --locked --no-default-features \
    --features plugins_from_target,vendored_curl --force
```

`plugins_from_target` only selects target-directory plugins for debug builds.
Release builds, including `cargo install`, embed `zellij-utils/assets/plugins`.
Installing directly from a fork tag therefore requires that tag to contain the
rebuilt `bars.wasm` asset. Repeat the plugin build and asset copy after changing
the bar source. Alternatively, `cargo xtask install --no-web /path/to/zellij`
rebuilds and stages all built-in plugins before building the executable.

Start a fresh session with the new executable to validate the change. An
existing server continues running its previously loaded plugin.

## Validation

```sh
cargo test -p bars --locked
cargo fmt --all -- --check
```

The bars tests cover all 15 modes, Unicode tab names, attention, optional
branding and mode display, resize behavior down to one column, RGB and indexed
theme colors, mode updates, and click regions. Upstream snapshots remain
unchanged when the options are omitted.
