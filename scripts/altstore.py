#!/usr/bin/env python3
"""Writes the AltStore source (altstore.json) for a Lectica .ipa.

AltStore and SideStore read a source to list an app, install it and offer its updates
(https://faq.altstore.io/developers/make-a-source). The version, build number, bundle
identifier and minimum iOS come from the .ipa's own Info.plist, because AltStore refuses an
.ipa whose Info.plist disagrees with the source. Usage:

    python3 scripts/altstore.py --ipa dist/lectica-1.2.3-ios-unsigned.ipa \\
        --download-url https://github.com/O-Blocken/lectica/releases/download/TAG/NAME.ipa \\
        --date 2026-12-16T12:00:00Z --out altstore.json

Only the newest build is listed: nightly pre-releases (and their .ipa) are deleted after a
while, so older entries would point at downloads that no longer exist.
"""

from __future__ import annotations

import argparse
import json
import plistlib
import re
import sys
import zipfile
from pathlib import Path

REPOSITORY = "https://github.com/O-Blocken/lectica"
ICON_URL = "https://raw.githubusercontent.com/O-Blocken/lectica/main/assets/icons/lectica-512.png"
TINT = "#3B82F6"  # the icon's blue (assets/icons/lectica.svg)
DESCRIPTION = (
    "Unofficial, local-first Studica client: your schedule, homework and messages, with "
    "notifications when lessons change. Nightly builds, unsigned and untested on real "
    "devices: expect bugs."
)
# Info.plist keys whose presence AltStore makes a source declare under appPermissions.privacy.
_USAGE_KEY = re.compile(r"^NS[A-Za-z]+UsageDescription$")


class IpaError(Exception):
    """The .ipa is not an app bundle this script can describe."""


def read_info(ipa: Path) -> dict:
    """The Info.plist of the single Payload/<Name>.app in `ipa`."""
    with zipfile.ZipFile(ipa) as archive:
        plists = [
            name
            for name in archive.namelist()
            if re.fullmatch(r"Payload/[^/]+\.app/Info\.plist", name)
        ]
        if len(plists) != 1:
            raise IpaError(f"expected one Payload/<Name>.app/Info.plist, found {len(plists)}")
        return plistlib.loads(archive.read(plists[0]))


def source(info: dict, *, download_url: str, size: int, date: str) -> dict:
    """The AltStore source listing one version of the app described by `info`."""
    for key in ("CFBundleIdentifier", "CFBundleShortVersionString", "CFBundleVersion"):
        if not isinstance(info.get(key), str) or not info[key]:
            raise IpaError(f"Info.plist has no {key}")
    name = info.get("CFBundleDisplayName") or info.get("CFBundleName") or "Lectica"
    version = {
        "version": info["CFBundleShortVersionString"],
        "buildVersion": info["CFBundleVersion"],
        "date": date,
        "downloadURL": download_url,
        "size": size,
        "localizedDescription": "Nightly build.",
    }
    if isinstance(info.get("MinimumOSVersion"), str):
        version["minOSVersion"] = info["MinimumOSVersion"]
    privacy = {key: value for key, value in info.items() if _USAGE_KEY.match(key)}
    # The .ipa is unsigned, so it carries no entitlements; the installer's signing adds only
    # the two AltStore does not want listed (application-identifier and team-identifier).
    permissions = {"privacy": privacy} if privacy else {}
    return {
        "name": name,
        "subtitle": "Nightly builds of Lectica",
        "description": DESCRIPTION,
        "iconURL": ICON_URL,
        "website": REPOSITORY,
        "tintColor": TINT,
        "apps": [
            {
                "name": name,
                "bundleIdentifier": info["CFBundleIdentifier"],
                "developerName": "O-Blocken",
                "subtitle": "Unofficial Studica client",
                "localizedDescription": DESCRIPTION,
                "iconURL": ICON_URL,
                "tintColor": TINT,
                "category": "utilities",
                "versions": [version],
                "appPermissions": permissions,
            }
        ],
        "news": [],
    }


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--ipa", type=Path, required=True)
    parser.add_argument("--download-url", required=True)
    parser.add_argument("--date", required=True, help="ISO 8601, e.g. 2026-12-16T12:00:00Z")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        info = read_info(args.ipa)
        document = source(
            info,
            download_url=args.download_url,
            size=args.ipa.stat().st_size,
            date=args.date,
        )
    except (IpaError, zipfile.BadZipFile, plistlib.InvalidFileException, OSError) as error:
        print(f"altstore: {args.ipa}: {error}", file=sys.stderr)
        return 1
    args.out.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
