# Hostname in terminal window titles

To identify the machine running Zellij in your terminal window title, add this to
your `config.kdl`:

```kdl
window_title_hostname true
```

Zellij prefixes the complete existing title with the server machine's OS hostname
in brackets, followed by one space. For hostname `foo.bar`, the title
`Normal Window Title` becomes `[foo.bar] Normal Window Title`. Existing session and
pane title text stays intact, and later title updates keep the prefix.

The setting is disabled by default. Omit it or set `window_title_hostname false`
to retain the normal title. You can also change **Hostname in window title** in
the configuration screen under **Appearance → Interface**. Changes apply to the
session's window titles, including attached clients and watchers.

Over SSH, the prefix identifies the machine running the Zellij server. Zellij uses
the OS hostname without a DNS lookup; it does not expand short names to fully
qualified names. If no hostname is available, Zellij keeps the normal title.
