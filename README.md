# Lectica AltStore source

This branch holds only `altstore.json`, the [AltStore](https://altstore.io) and
[SideStore](https://sidestore.io) source for Lectica's iOS nightly builds. The nightly
workflow (`.github/workflows/nightly.yml` on `main`) rewrites it with
`scripts/altstore.py` whenever the iOS build succeeds. Do not edit it by hand.

Add this source in AltStore or SideStore (Sources, then +):

    https://raw.githubusercontent.com/O-Blocken/lectica/altstore/altstore.json

The .ipa is unsigned and has never run on a device; AltStore or SideStore signs it with
your own Apple ID when it installs it.
