#!/usr/bin/env python3
"""Build a Linux AppImage with the repository's pinned toolchain and dependencies."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

PACKAGING = Path(__file__).resolve().parent
REPO = PACKAGING.parents[1]
APP_ID = "dk.lectica.app"


def build() -> Path:
    command = [
        "cargo", "build", "--locked", "-p", "lectica", "--release",
        "--features", "rune/tooling", "--message-format=json-render-diagnostics",
    ]
    executable = None
    with subprocess.Popen(command, cwd=REPO, stdout=subprocess.PIPE, text=True) as cargo:
        for line in cargo.stdout:
            message = json.loads(line)
            if (
                message["reason"] == "compiler-artifact"
                and message["target"]["name"] == "lectica"
                and message["executable"]
            ):
                executable = Path(message["executable"])
        if cargo.wait():
            raise subprocess.CalledProcessError(cargo.returncode, command)
    if executable is None:
        raise ValueError("Cargo did not report the release executable")
    return executable


def architecture(executable: Path) -> str:
    # e_machine in the ELF header. Both supported AppImage targets are 64-bit little-endian.
    with executable.open("rb") as binary:
        header = binary.read(20)
    if header.startswith(b"\x7fELF\x02\x01"):
        machine = int.from_bytes(header[18:20], "little")
        if machine == 62:
            return "x86_64"
        if machine == 183:
            return "aarch64"
    raise ValueError("The release executable must be a Linux x86_64 or aarch64 ELF binary")


def stage(appdir: Path, executable: Path) -> None:
    def copy(source: Path, destination: str) -> None:
        target = appdir / destination
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)

    desktop = f"{APP_ID}.desktop"
    copy(executable, "usr/bin/lectica")
    copy(PACKAGING / desktop, f"usr/share/applications/{desktop}")
    copy(PACKAGING / f"{APP_ID}.metainfo.xml", f"usr/share/metainfo/{APP_ID}.metainfo.xml")
    copy(REPO / "LICENSE", "usr/share/doc/lectica/LICENSE")

    icons = REPO / "assets/icons"
    icon_root = "usr/share/icons/hicolor"
    copy(icons / "lectica.svg", f"{icon_root}/scalable/apps/{APP_ID}.svg")
    for icon in icons.glob("lectica-*.png"):
        size = int(icon.stem.removeprefix("lectica-"))
        copy(icon, f"{icon_root}/{size}x{size}/apps/{APP_ID}.png")

    (appdir / "AppRun").symlink_to("usr/bin/lectica")
    (appdir / desktop).symlink_to(f"usr/share/applications/{desktop}")
    (appdir / f"{APP_ID}.png").symlink_to(f"{icon_root}/256x256/apps/{APP_ID}.png")
    (appdir / ".DirIcon").symlink_to(f"{APP_ID}.png")


def main() -> None:
    if sys.platform != "linux":
        raise ValueError("Build the AppImage on Linux")
    tool = shutil.which(os.environ.get("APPIMAGETOOL", "appimagetool"))
    if tool is None:
        raise ValueError("Install appimagetool or set APPIMAGETOOL to its executable path")

    if shutil.which("appstreamcli") is None:
        raise ValueError("Install appstreamcli to validate the AppDir metadata")

    executable = build()
    arch = architecture(executable)
    with (REPO / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["workspace"]["package"]["version"]

    dist = REPO / "dist"
    dist.mkdir(exist_ok=True)
    name = f"lectica-{version}-linux-{arch}.AppImage"
    with tempfile.TemporaryDirectory(prefix=".appimage-", dir=dist) as temp:
        staging = Path(temp)
        appdir = staging / "Lectica.AppDir"
        stage(appdir, executable)
        subprocess.run(["appstreamcli", "validate-tree", "--no-net", str(appdir)], check=True)
        image = staging / name
        subprocess.run(
            # appimagetool checks only the legacy .appdata.xml filename.
            [str(Path(tool).resolve()), "--no-appstream", str(appdir), str(image)],
            env={**os.environ, "ARCH": arch, "VERSION": version},
            check=True,
        )
        output = dist / name
        image.replace(output)
    print(f"{output.relative_to(REPO)} ({output.stat().st_size:,} bytes)")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Packaging failed: {error}")
