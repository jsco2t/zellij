# Packaging Tessera for the desktop (Linux)

The release workflow prepares a separate `tessera-desktop-files.tar.gz` (with a
`tessera-desktop-files.sha256sum`) holding a `share/` folder laid out like
`/usr/share`. The binary archives hold only the binary. Install the folder's
contents alongside the `tessera` binary so the desktop app shows up in
application menus and software centres:

| File in `tessera-desktop-files.tar.gz` | Install to |
|---|---|
| `share/applications/org.tessera.Tessera.desktop` | `/usr/share/applications/` |
| `share/icons/hicolor/128x128/apps/org.tessera.Tessera.png` | `/usr/share/icons/hicolor/128x128/apps/` |
| `share/icons/hicolor/256x256/apps/org.tessera.Tessera.png` | `/usr/share/icons/hicolor/256x256/apps/` |
| `share/icons/hicolor/512x512/apps/org.tessera.Tessera.png` | `/usr/share/icons/hicolor/512x512/apps/` |
| `share/metainfo/org.tessera.Tessera.metainfo.xml` | `/usr/share/metainfo/` |

The same files are in the source tree: `assets/org.tessera.Tessera.desktop`,
`zellij-utils/assets/icons/logo128.png`, `logo256.png` and `logo512.png` (each installed as
`org.tessera.Tessera.png` in its size folder) and `assets/org.tessera.Tessera.metainfo.xml`.

Notes for packagers:

- Tessera uses its own launcher identity. Keep an upstream Zellij launcher when
  both applications are installed; do not overwrite or remove it. Update pinned
  launchers and default-terminal selections explicitly when switching.
- `Exec=tessera terminal` and `TryExec=tessera` find the binary through `PATH`, so
  `tessera` must be on `PATH` (for example `/usr/bin/tessera`).
- The "New Window" action runs `tessera terminal --new-session`, so it opens a new
  session even when the user's configuration names one with `session_name`. The
  main entry opens that configured session instead.
- The app ID is `org.tessera.Tessera`. The window's Wayland app ID and X11 class,
  the icon name and the notification sender all use it, so keep the file names.
- The launcher carries the keys `xdg-terminal-exec` reads (`X-TerminalArgExec`,
  `X-TerminalArgDir`, `X-TerminalArgHold`), so Tessera can be chosen as the default
  terminal once it is installed.
- When Tessera finds its launcher in `$XDG_DATA_DIRS/applications`, it shows it as
  "installed by your package manager" and never writes its own copy.
- A desktop entry or default-terminal setting that Tessera writes itself only ever
  runs a binary in a permanent place: a package-manager path (Nix, Homebrew,
  `cargo install`, `/usr` outside `/usr/local`), a system folder (`/usr/local`
  or `/opt`), or Tessera's own copy in `~/.local/bin`. Run from anywhere else, Tessera
  first copies itself to `~/.local/bin` (or updates an older Tessera there) and
  points the entry at that copy. A binary in one of the permanent places is never
  offered a copy.
- Check the listing with `appstreamcli validate --no-net
  org.tessera.Tessera.metainfo.xml` and the launcher with `desktop-file-validate`.
- Tessera decides whether it runs on a desktop from the server's environment: no
  `DISPLAY` or `WAYLAND_DISPLAY`, an `SSH_CONNECTION`, `SSH_CLIENT` or `SSH_TTY`,
  a container or WSL all count as "no desktop". Set
  `ZELLIJ_DESKTOP_INTEGRATION=on` to treat the environment as a desktop anyway,
  or `off` to never offer desktop items.
- Everything the setup screen does is also available from the command line:
  `tessera setup --copy-to-permanent-folder [--replace-existing]`,
  `--install-desktop-entry`, `--uninstall-desktop-entry`,
  `--make-default-terminal` and `--keybinding-preset NAME`. They use the same
  checks as the setup screen and can be combined.
