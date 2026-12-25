#!/usr/bin/env python3
"""Exercise the installed command and real PTYs in disposable, isolated state.

Run after `cargo build --bins`: python3 tests/tessera_smoke.py target/debug/tessera
The child server needs permission to bind local IPC sockets.
"""
import fcntl
import json
import os
from pathlib import Path
import select
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time


class TerminalClient:
    def __init__(self, command, env, cwd):
        self.output = bytearray()
        self.master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 120, 0, 0))

        def controlling_terminal():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.process = subprocess.Popen(
            command, stdin=slave, stdout=slave, stderr=slave, env=env, cwd=cwd,
            preexec_fn=controlling_terminal,
        )
        os.close(slave)
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        try:
            while select.select([self.master], [], [], 0.1)[0] or self.process.poll() is None:
                if not select.select([self.master], [], [], 0.1)[0]:
                    continue
                chunk = os.read(self.master, 65536)
                if not chunk:
                    break
                self.output.extend(chunk)
                if b"\x1b[c" in chunk:
                    os.write(self.master, b"\x1b[?1;2c")
                if b"\x1b[6n" in chunk:
                    os.write(self.master, b"\x1b[1;1R")
                if b"\x1b]10;?" in chunk:
                    os.write(self.master, b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\")
                if b"\x1b]11;?" in chunk:
                    os.write(self.master, b"\x1b]11;rgb:0000/0000/0000\x1b\\")
        except OSError:
            pass

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        self.reader.join(timeout=2)
        os.close(self.master)


def wait_for(description, check, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError("Timed out waiting for " + description)


def main():
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/tessera").resolve()
    assert binary.name == "tessera", binary
    with tempfile.TemporaryDirectory(prefix="tessera-smoke-") as scratch:
        root = Path(scratch)
        env = {k: v for k, v in os.environ.items() if not k.startswith("ZELLIJ")}
        for name, relative in [("HOME", "home"), ("XDG_CONFIG_HOME", "home/.config"),
                               ("XDG_CACHE_HOME", "cache"), ("XDG_DATA_HOME", "data"),
                               ("XDG_RUNTIME_DIR", "runtime"), ("TMPDIR", "tmp")]:
            path = root / relative
            path.mkdir(parents=True, exist_ok=True)
            path.chmod(0o700)
            env[name] = str(path)
        env.update(TERM="xterm-256color", SHELL="/bin/sh", ZELLIJ_DESKTOP_INTEGRATION="off")
        # Representative existing config: old namespace and legacy native URL/alias.
        old_config = root / "home/.config/zellij"
        old_config.mkdir()
        (old_config / "config.kdl").write_text('''show_startup_tips false
show_release_notes false
default_shell "/bin/sh"
session_serialization true
serialization_interval 1
keybinds {
    normal {
        bind "Ctrl d" { Detach; }
    }
}
plugins {
    migrated-bar location="zellij:bars" {
        role "tab-bar"
    }
}
''')
        new_config = root / "home/.config/tessera"
        shutil.copytree(old_config, new_config)
        original = (old_config / "config.kdl").read_bytes()
        old_runtime = root / "runtime/zellij/contract_version_1"
        old_runtime.mkdir(parents=True)
        (old_runtime / "upstream-marker").write_text("leave upstream state alone")
        layout = root / "layout.kdl"
        layout.write_text('''layout {
    pane
    pane size=1 borderless=true {
        plugin location="migrated-bar"
    }
}
''')
        state = root / "data/tessera"
        state.mkdir(parents=True)
        (state / "desktop_integration.json").write_text(json.dumps({"flags": ["SetupNeverShow"]}))
        session = "tessera-smoke"
        clients = []

        def cli(*args, check=True):
            result = subprocess.run([str(binary), *args], env=env, cwd=root,
                                    capture_output=True, text=True, timeout=15)
            if check:
                assert result.returncode == 0, (args, result.stdout, result.stderr)
            return result

        def action(*args):
            return cli("--session", session, "action", *args)

        def panes():
            result = cli("--session", session, "action", "list-panes", "--json", check=False)
            return json.loads(result.stdout) if result.returncode == 0 and result.stdout.strip() else None

        try:
            assert cli("--version").stdout.startswith("tessera ")
            assert "Usage: tessera" in cli("--help").stdout
            setup = cli("setup", "--check").stdout
            assert str(new_config) in setup, setup
            assert "/cache/tessera" in setup, setup
            for shell in ["bash", "fish", "zsh", "powershell", "elvish"]:
                completion = cli("setup", "--generate-completion", shell).stdout
                assert "tessera" in completion and "zellij " not in completion, shell
            for shell in ["bash", "fish", "zsh"]:
                startup = cli("setup", "--generate-auto-start", shell).stdout
                assert "tessera" in startup and "zellij " not in startup, shell
            clients.append(TerminalClient([str(binary), "--session", session, "--new-session-with-layout", str(layout)], env, root))
            before = wait_for("session and native component", panes)
            print("Initial panes:", len(before), flush=True)
            identity_file = root / "session-id"
            action("write-chars", "--pane-id", "terminal_0", 'printf "%s" "$ZELLIJ_SESSION_ID" > ' + shlex.quote(str(identity_file)) + "\n")
            wait_for("shell session identity", lambda: identity_file.exists() and identity_file.read_text())
            identity = identity_file.read_text()
            assert len(identity) == 12, identity
            assert (root / "runtime/tessera/contract_version_1" / identity).exists()
            created = action("new-pane", "--direction", "right", "--name", "Rebrand smoke pane").stdout.strip()
            assert "terminal_" in created, created
            wait_for("new pane", lambda: len(panes() or []) > len(before))
            os.write(clients[0].master, b"\x04")
            assert clients[0].process.wait(timeout=10) == 0
            assert session in cli("list-sessions", "--short", "--no-formatting").stdout
            clients.append(TerminalClient([str(binary), "attach", session], env, root))
            wait_for("reattached workspace", lambda: b"Rebrand smoke pane" in clients[-1].output)
            same_identity = root / "session-id-after"
            action("write-chars", 'printf "%s" "$ZELLIJ_SESSION_ID" > ' + shlex.quote(str(same_identity)) + "\n")
            wait_for("reattached shell identity", lambda: same_identity.exists() and same_identity.read_text())
            assert same_identity.read_text() == identity
            assert any(b"Tessera" in c.output for c in clients), "Tessera brand was not rendered"
            assert (old_config / "config.kdl").read_bytes() == original
            assert [p.name for p in old_runtime.iterdir()] == ["upstream-marker"]
            print("PASS: launch, legacy config/native URL, new pane, detach/reattach, stable session ID, namespace isolation and shell generation")
        except BaseException:
            for client in clients:
                print("Terminal exit:", client.process.poll(), "output:", bytes(client.output[-6000:]).decode(errors="replace"), file=sys.stderr)
            print("Sessions:", cli("list-sessions", check=False), file=sys.stderr)
            raise
        finally:
            cli("kill-session", session, check=False)
            for client in clients:
                client.close()


if __name__ == "__main__":
    main()
