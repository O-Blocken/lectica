#!/usr/bin/env bash
# Builds an unsigned Lectica.ipa for iPhone and iPad (arm64) into dist/.
#
#   packaging/ios/package.sh
#
# Needs macOS with Xcode and the iOS SDK, the aarch64-apple-ios Rust target, and jq. The desktop
# `lectica` binary is the app: on iOS, Rune's `App::run` registers its UIKit app and scene
# delegates and calls `UIApplicationMain`. Bundling, Info.plist (with Rune's scene delegate),
# icon and .ipa come from Rune's own `scripts/ios-app`, taken from the pinned Rune checkout so
# they always match the Rune this binary links.
#
# The .ipa is not signed: there is no Apple developer account. It installs only after a
# sideloading tool re-signs it with the installer's own Apple ID (docs/RELEASING.md, Nightly
# builds). Nothing here has run on a device.
set -euo pipefail
cd "$(dirname "$0")/../.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-15.0}"
target=aarch64-apple-ios

cargo build --locked -p lectica --release --target "$target"

# crates/rune/Cargo.toml inside the pinned checkout; scripts/ sits at the checkout's root.
rune_manifest=$(cargo metadata --locked --format-version 1 \
  | jq -r '.packages[] | select(.name == "rune" and (.source // "" | startswith("git+"))) | .manifest_path' \
  | head -n1)
[ -n "$rune_manifest" ] || { echo "the pinned Rune checkout was not found" >&2; exit 1; }
ios_app="$(dirname "$(dirname "$(dirname "$rune_manifest")")")/scripts/ios-app"
[ -x "$ios_app" ] || { echo "Rune's scripts/ios-app is missing: $ios_app" >&2; exit 1; }

ipa="dist/lectica-$version-ios-unsigned.ipa"
mkdir -p dist
rm -f "$ipa"
"$ios_app" \
  --package lectica \
  --bin lectica \
  --binary "target/$target/release/lectica" \
  --target device \
  --release \
  --name Lectica \
  --display-name Lectica \
  --bundle-id dk.lectica.app \
  --version "$version" \
  --build-number "${GITHUB_RUN_NUMBER:-1}" \
  --deployment-target "$IPHONEOS_DEPLOYMENT_TARGET" \
  --icon assets/icons/lectica-512.png \
  --out target/ios \
  --no-sign \
  --ipa-out "$ipa"

# An .ipa is a zip of Payload/<Name>.app; check the executable inside is an arm64 iOS binary.
check=$(mktemp -d)
unzip -q "$ipa" -d "$check"
lipo "$check/Payload/Lectica.app/lectica" -verify_arch arm64
vtool -show-build "$check/Payload/Lectica.app/lectica" | grep -q 'platform IOS$'
plutil -lint "$check/Payload/Lectica.app/Info.plist"
rm -rf "$check"
echo "$ipa"
