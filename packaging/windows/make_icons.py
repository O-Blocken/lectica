#!/usr/bin/env python3
"""Render the Lectica app and tray icons from the SVG sources in assets/icons/.

The SVGs are the source of truth; this script rasterises them to the PNG sizes Windows
and Rune need and packs the app sizes into a multi-size ``lectica.ico`` for the embedded
executable resource (``packaging/windows/build.rs``).

Requirements (both installed via scoop or pip):

- ``resvg`` (``scoop install resvg``) to rasterise SVG -> PNG
- Pillow (``python -m pip install pillow``) for the verification pass

Usage (from the repository root, any shell)::

    python packaging/windows/make_icons.py           # render + verify
    python packaging/windows/make_icons.py --check   # verify only (CI-style gate)

Outputs (deterministic: same inputs give the same bytes)::

    assets/icons/lectica-16.png ... lectica-512.png   (16, 24, 32, 48, 64, 128, 256, 512)
    assets/icons/lectica.ico                           (16, 24, 32, 48, 64, 128, 256)
    assets/icons/tray-idle-16.png ... -32.png          (16, 20, 24, 32)
    assets/icons/tray-alert-16.png ... -32.png         (16, 20, 24, 32)
"""

from __future__ import annotations

import argparse
import struct
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
ICONS = REPO_ROOT / "assets" / "icons"

APP_SVG = "lectica.svg"
TRAY_SVG = {"idle": "tray-idle.svg", "alert": "tray-alert.svg"}
APP_SIZES = (16, 24, 32, 48, 64, 128, 256, 512)
ICO_SIZES = (16, 24, 32, 48, 64, 128, 256)
TRAY_SIZES = (16, 20, 24, 32)


def render(svg: Path, size: int, out: Path) -> None:
    """Rasterise one SVG to one PNG with resvg (no background: alpha is kept)."""
    subprocess.run(
        ["resvg", "-w", str(size), "-h", str(size), str(svg), str(out)],
        check=True,
    )


def png_bytes(path: Path) -> bytes:
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path} is not a PNG")
    return data


def write_ico(path: Path, entries: list[tuple[int, bytes]]) -> None:
    """Pack PNG blobs into a Windows .ico container (PNG-compressed entries).

    Windows Vista and later load PNG-compressed icon entries at every size, which keeps
    the small sizes pixel-identical to the resvg renders instead of resampling them.
    """
    offset = 6 + 16 * len(entries)
    directory = b""
    blobs = b""
    for size, data in entries:
        dimension = 0 if size >= 256 else size  # 0 means 256 in the ICO directory
        directory += struct.pack(
            "<BBBBHHII", dimension, dimension, 0, 0, 1, 32, len(data), offset
        )
        offset += len(data)
        blobs += data
    header = struct.pack("<HHH", 0, 1, len(entries))
    path.write_bytes(header + directory + blobs)


def verify() -> None:
    """Open every generated file and check it is the expected non-blank image."""
    from PIL import Image  # Pillow is only needed for this pass

    expected = (
        [(ICONS / f"lectica-{size}.png", size) for size in APP_SIZES]
        + [(ICONS / f"tray-{state}-{size}.png", size) for state in TRAY_SVG for size in TRAY_SIZES]
    )
    for path, size in expected:
        with Image.open(path) as image:
            if image.size != (size, size):
                raise SystemExit(f"{path.name}: {image.size} != {(size, size)}")
            rgba = image.convert("RGBA")
            # Histogram of the alpha channel: how many pixels are not fully transparent.
            opaque = sum(rgba.getchannel("A").histogram()[1:])
            if opaque < size * size // 8:
                raise SystemExit(f"{path.name}: looks blank ({opaque} opaque pixels)")
            print(f"  {path.name}: {size}x{size}, {opaque} opaque pixels")
    ico_path = ICONS / "lectica.ico"
    with Image.open(ico_path) as icon:
        sizes = sorted(icon.info.get("sizes", set()))
        if sizes != sorted({(s, s) for s in ICO_SIZES}):
            raise SystemExit(f"lectica.ico sizes {sizes} != {sorted({(s, s) for s in ICO_SIZES})}")
        print(f"  lectica.ico: {len(sizes)} sizes, {ico_path.stat().st_size} bytes")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify only, do not render")
    args = parser.parse_args()

    if not args.check:
        for size in APP_SIZES:
            render(ICONS / APP_SVG, size, ICONS / f"lectica-{size}.png")
        write_ico(
            ICONS / "lectica.ico",
            [(size, png_bytes(ICONS / f"lectica-{size}.png")) for size in ICO_SIZES],
        )
        for state, svg in TRAY_SVG.items():
            for size in TRAY_SIZES:
                render(ICONS / svg, size, ICONS / f"tray-{state}-{size}.png")
        print(f"rendered {len(APP_SIZES) + 2 * len(TRAY_SIZES)} PNGs and lectica.ico")

    verify()
    print("all icons verified")


if __name__ == "__main__":
    sys.exit(main())
