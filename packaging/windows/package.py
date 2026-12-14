#!/usr/bin/env python3
"""Build the Lectica Windows release artefacts from a release binary.

Produces, into ``--dist`` (default ``<repo>/dist``):

- ``lectica-<version>-windows-<arch>-setup.exe``  - per-user NSIS installer
  (``packaging/windows/lectica.nsi``): installs to ``%LOCALAPPDATA%\\Programs\\Lectica``,
  Start Menu shortcut, optional desktop shortcut (off by default), uninstaller. No admin
  rights, no autostart registration.
- ``lectica-<version>-windows-<arch>-portable.zip`` - ``Lectica/`` folder with
  ``Lectica.exe``, ``LICENSE`` and ``README.md`` for users who want no installer.

Requirements: NSIS 3 (``makensis`` on PATH; ``scoop install nsis``), Python 3.11+
(stdlib only). Build the binary first::

    cargo build -p lectica --release

Usage (from the repository root, any shell)::

    python packaging/windows/package.py
    python packaging/windows/package.py --exe path/to/lectica.exe --dist dist

The version is read from ``[workspace.package]`` in the root ``Cargo.toml``; the release
binary must already embed the icon and version resource (``crates/lectica/build.rs``).
"""

from __future__ import annotations

import argparse
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
NSI = Path(__file__).resolve().parent / "lectica.nsi"


def read_version() -> str:
    manifest = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    version = manifest["workspace"]["package"]["version"]
    if not isinstance(version, str) or not version:
        raise SystemExit("no [workspace.package] version in Cargo.toml")
    return version


def version_4(version: str) -> str:
    """`0.1.0` / `0.1.0-rc.1` -> `0.1.0.0`, the four-part form VIProductVersion wants."""
    core = version.split("-", 1)[0].split("+", 1)[0]
    parts = core.split(".")
    if len(parts) > 4 or not all(part.isdigit() for part in parts):
        raise SystemExit(f"version {version!r} is not numeric x.y.z[.w]")
    return ".".join(parts + ["0"] * (4 - len(parts)))


def host_arch() -> str:
    machine = platform.machine().lower()
    return {"amd64": "x86_64", "x86_64": "x86_64", "arm64": "aarch64", "aarch64": "aarch64"}.get(machine, machine)


def default_exe() -> Path:
    target = os.environ.get("CARGO_TARGET_DIR")
    base = Path(target) if target else REPO_ROOT / "target"
    return base / "release" / "lectica.exe"


def run_makensis(version: str, exe: Path, dist: Path) -> Path:
    makensis = shutil.which("makensis")
    if makensis is None:
        raise SystemExit("makensis not found on PATH (install NSIS, e.g. `scoop install nsis`)")
    out = dist / f"lectica-{version}-windows-{host_arch()}-setup.exe"
    command = [
        makensis,
        f"-DLECTICA_VERSION={version}",
        f"-DLECTICA_VERSION_4={version_4(version)}",
        f"-DLECTICA_EXE={exe}",
        f"-DLECTICA_ICO={REPO_ROOT / 'assets' / 'icons' / 'lectica.ico'}",
        f"-DLECTICA_LICENSE={REPO_ROOT / 'LICENSE'}",
        f"-DLECTICA_README={REPO_ROOT / 'README.md'}",
        f"-DLECTICA_OUT={out}",
        str(NSI),
    ]
    print("+", " ".join(command))
    subprocess.run(command, check=True)
    return out


def build_portable_zip(version: str, exe: Path, dist: Path) -> Path:
    out = dist / f"lectica-{version}-windows-{host_arch()}-portable.zip"
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / "Lectica"
        folder.mkdir()
        shutil.copyfile(exe, folder / "Lectica.exe")
        shutil.copyfile(REPO_ROOT / "LICENSE", folder / "LICENSE")
        shutil.copyfile(REPO_ROOT / "README.md", folder / "README.md")
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
            for path in sorted(folder.rglob("*")):
                if path.is_file():
                    archive.write(path, Path("Lectica") / path.name)
    return out


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=None, help="release lectica.exe (default: CARGO_TARGET_DIR or target, /release/lectica.exe)")
    parser.add_argument("--dist", type=Path, default=REPO_ROOT / "dist", help="output directory (default: <repo>/dist)")
    args = parser.parse_args()

    exe = (args.exe or default_exe()).resolve()
    if not exe.is_file():
        raise SystemExit(f"{exe} not found - run `cargo build -p lectica --release` first")
    # Absolute: makensis resolves relative paths against the script's directory, not the CWD.
    args.dist = args.dist.resolve()
    version = read_version()
    args.dist.mkdir(parents=True, exist_ok=True)

    setup = run_makensis(version, exe, args.dist)
    portable = build_portable_zip(version, exe, args.dist)

    print(f"release binary : {exe} ({exe.stat().st_size:,} bytes)")
    print(f"installer      : {setup} ({setup.stat().st_size:,} bytes)")
    print(f"portable zip   : {portable} ({portable.stat().st_size:,} bytes)")


if __name__ == "__main__":
    sys.exit(main())
