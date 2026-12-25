#!/usr/bin/env python3
"""Check release identities and stage a Linux package without publishing.

Run after building: python3 tests/tessera_packaging.py target/debug/tessera
Uses Python 3.11+ and dpkg-deb when available; never installs the package.
"""
import configparser
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import xml.etree.ElementTree as ET


def main():
    repo = Path(__file__).resolve().parents[1]
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else repo / "target/debug/tessera").resolve()
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"], cwd=repo))
    package = next(p for p in metadata["packages"] if p["name"] == "tessera")
    targets = {t["name"] for t in package["targets"] if "bin" in t["kind"]}
    assert targets == {"tessera", "tessera-terminal"}, targets
    manifest = tomllib.loads((repo / "Cargo.toml").read_text())
    assert manifest["package"]["default-run"] == "tessera"
    desktop = configparser.ConfigParser(interpolation=None)
    desktop.read(repo / "assets/org.tessera.Tessera.desktop")
    entry = desktop["Desktop Entry"]
    assert entry["Name"] == "Tessera"
    assert entry["Exec"] == "tessera terminal" and entry["TryExec"] == "tessera"
    assert entry["Icon"] == "org.tessera.Tessera"
    appstream = ET.parse(repo / "assets/org.tessera.Tessera.metainfo.xml").getroot()
    assert appstream.findtext("id") == entry["Icon"]
    assert appstream.findtext("provides/binary") == "tessera"
    assert appstream.findtext("launchable") == entry["Icon"] + ".desktop"
    original_installer = ET.fromstring(subprocess.check_output(["git", "show", "HEAD:wix/main.wxs"], cwd=repo))
    installer = ET.parse(repo / "wix/main.wxs").getroot()
    ns = {"w": "http://wixtoolset.org/schemas/v4/wxs"}
    assert installer.find("w:Package", ns).get("Name") == "Tessera"
    # This protects co-installation with upstream Zellij, not a particular GUID spelling.
    upstream_upgrade = original_installer.find("w:Package", ns).get("UpgradeCode")
    current_upgrade = installer.find("w:Package", ns).get("UpgradeCode")
    # HEAD can already contain Tessera after this change is committed.
    if original_installer.find("w:Package", ns).get("Name") == "Zellij":
        assert current_upgrade != upstream_upgrade
    license_file, skip_lines = package["metadata"]["deb"]["license-file"]
    # cargo-deb applies this skip count before writing the license section.
    packaged_license = b"".join((repo / license_file).read_bytes().splitlines(keepends=True)[int(skip_lines):])
    assert b"Copyright (c) 2020 Zellij contributors" in packaged_license, "Debian license metadata drops upstream copyright"
    with tempfile.TemporaryDirectory(prefix="tessera-packaging-") as scratch:
        root = Path(scratch)
        share = root / "desktop/share"
        for source, destination in [
            (repo / "assets/org.tessera.Tessera.desktop", share / "applications/org.tessera.Tessera.desktop"),
            (repo / "assets/org.tessera.Tessera.metainfo.xml", share / "metainfo/org.tessera.Tessera.metainfo.xml"),
            *[(repo / f"zellij-utils/assets/icons/logo{size}.png",
               share / f"icons/hicolor/{size}x{size}/apps/org.tessera.Tessera.png") for size in [128, 256, 512]],
        ]:
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, destination)
        archive = root / "tessera-desktop-files.tar.gz"
        with tarfile.open(archive, "w:gz") as out:
            out.add(share, arcname="share")
        with tarfile.open(archive) as packed:
            assert len([p for p in packed.getmembers() if p.isfile()]) == 5
        stage = root / "deb"
        for asset in package["metadata"]["deb"]["assets"]:
            assert len(asset) == 3, ("Debian asset must have source, destination and mode", asset)
            source, destination, mode = asset
            relative = Path(destination)
            assert not relative.is_absolute() and ".." not in relative.parts
            source = binary if source == "target/release/tessera" else repo / source
            assert source.is_file(), source
            output = stage / relative
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, output)
            output.chmod(int(mode, 8))
        debian = stage / "DEBIAN"
        debian.mkdir()
        (debian / "control").write_text(
            f"Package: tessera\nVersion: {package['version']}\nArchitecture: {subprocess.check_output(['dpkg', '--print-architecture'], text=True).strip()}\n"
            "Maintainer: Tessera contributors\nDescription: Local Tessera packaging smoke test\n")
        (stage / "usr/share/doc/tessera/copyright").write_bytes(packaged_license)
        if shutil.which("dpkg-deb"):
            deb = root / "tessera-smoke.deb"
            subprocess.run(["dpkg-deb", "--root-owner-group", "--build", str(stage), str(deb)], check=True, capture_output=True)
            listing = subprocess.check_output(["dpkg-deb", "--contents", str(deb)], text=True)
            assert "./usr/bin/tessera" in listing and "./usr/share/doc/tessera/MIGRATION.md" in listing
            unpacked = root / "unpacked"
            subprocess.run(["dpkg-deb", "--extract", str(deb), str(unpacked)], check=True)
            assert (unpacked / "usr/share/doc/tessera/copyright").read_bytes() == (repo / "LICENSE.md").read_bytes()
            assert (unpacked / "usr/bin/tessera").stat().st_mode & 0o111
        else:
            raise RuntimeError("dpkg-deb is required to verify the Linux package round trip")
    print("PASS: executable and desktop identities, Debian asset schema/package round trip, licensing and desktop archive")


if __name__ == "__main__":
    main()
