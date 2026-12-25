# Hostname in terminal window titles

To identify the machine running Tessera in your terminal window title, add this to
your `config.kdl`:

```kdl
window_title_hostname true
```

Tessera prefixes the complete existing title with the server machine's OS hostname
in brackets, followed by one space. For hostname `foo.bar`, the title
`Normal Window Title` becomes `[foo.bar] Normal Window Title`. Existing session and
pane title text stays intact, and later title updates keep the prefix.

The setting is disabled by default. Omit it or set `window_title_hostname false`
to retain the normal title. You can also change **Hostname in window title** in
the configuration screen under **Appearance → Interface**. Changes apply to the
session's window titles, including attached clients and watchers.

Over SSH, the prefix identifies the machine running the Tessera server. Tessera uses
the OS hostname without a DNS lookup; it does not expand short names to fully
qualified names. If no hostname is available, Tessera keeps the normal title.

## Restoring the terminal title

Each terminal client saves its terminal's window and icon titles before taking
control. On quit, detach, final pane closure or a controlled error, it restores
those saved titles after leaving the alternate screen. Session switches keep the
same saved baseline, and each attached client or watcher owns its own baseline.
Nested sessions restore the enclosing pane's title, including an unset title.
This applies with or without the hostname prefix.

Restoration uses the [xterm title stack](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)
(`CSI 22;0t` to save and `CSI 23;0t` to restore). On terminals supporting this
protocol, the previous title is restored without shell prompt hooks. Before the
restore, Tessera sends an empty OSC 0 title as a fallback for terminals that do not
support the stack. Those terminals discard the stale Tessera title if they accept
OSC 0, but may show an empty title rather than their original or default title;
exact restoration requires title-stack support. Terminal settings that disable
title changes can also prevent restoration.

Cleanup cannot run after uncatchable termination such as `SIGKILL`, a process
abort, or a machine failure. Such termination can leave a title and a saved stack
entry behind; a later normal exit cannot repair an earlier unbalanced lifecycle.
