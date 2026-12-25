#!/usr/bin/env python3
"""Check completion coexistence with Fish and an already built Tessera binary.

Run: python3 tests/tessera_fish_completions.py target/debug/tessera [fish]
Only mock session/alias providers run; no real sessions or shell config are used.
"""
from pathlib import Path
import os
import subprocess
import sys
import tempfile


def main():
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/tessera").resolve()
    fish = sys.argv[2] if len(sys.argv) > 2 else "fish"
    generated = subprocess.check_output(
        [str(binary), "setup", "--generate-completion", "fish"], text=True)
    # Upstream's global helper names are a co-installation compatibility boundary.
    upstream = """function __fish_complete_sessions
    zellij list-sessions --short --no-formatting
end
function __fish_complete_aliases
    zellij list-aliases
end
"""
    for command in ["attach", "a", "kill-session", "k", "delete-session", "d"]:
        upstream += (f'complete -c zellij -n "__fish_seen_subcommand_from {command}" '
                     '-f -a "(__fish_complete_sessions)" -d Session\n')
    with tempfile.TemporaryDirectory(prefix="tessera-fish-") as scratch:
        root = Path(scratch)
        env = os.environ.copy()
        env.update(HOME=str(root), XDG_CONFIG_HOME=str(root / "config"),
                   XDG_DATA_HOME=str(root / "data"), XDG_CACHE_HOME=str(root / "cache"))
        for name, script in [("zellij", upstream), ("tessera", generated)]:
            (root / f"{name}.fish").write_text(script)
        providers = """function zellij
    switch $argv[1]
        case list-sessions
            echo upstream-session
        case list-aliases
            echo upstream-alias
    end
end
function tessera
    switch $argv[1]
        case list-sessions
            echo tessera-session
        case list-aliases
            echo tessera-alias
    end
end
"""
        for order in [("zellij", "tessera"), ("tessera", "zellij")]:
            source = "".join(f'source "{root / (name + ".fish")}"\n' for name in order)
            for name, expected, forbidden in [
                ("zellij", "upstream-session", "tessera-session"),
                ("tessera", "tessera-session", "upstream-session"),
            ]:
                for command in ["attach", "a", "kill-session", "k", "delete-session", "d"]:
                    result = subprocess.run(
                        [fish, "--no-config", "-c",
                         providers + source + f"complete -C '{name} {command} '"],
                        env=env, text=True, capture_output=True, check=True)
                    candidates = {line.split("\t", 1)[0] for line in result.stdout.splitlines()}
                    assert expected in candidates and forbidden not in candidates, (
                        order, name, command, candidates, result.stderr)
            result = subprocess.run(
                [fish, "--no-config", "-c", providers + source + "__fish_complete_aliases"],
                env=env, text=True, capture_output=True, check=True)
            assert result.stdout.strip() == "upstream-alias", (order, result.stdout)
    print("PASS: both Fish load orders keep all six session commands isolated and preserve upstream alias completion")


if __name__ == "__main__":
    main()
