#!/usr/bin/env bash
# Builds Lectica.app for Intel and Apple silicon and zips it into dist/.
#
#   packaging/macos/package.sh
#
# Needs macOS with Xcode (lipo, iconutil, codesign, ditto) and the x86_64-apple-darwin and
# aarch64-apple-darwin Rust targets. The bundle is signed ad hoc only: Apple silicon refuses to
# run arm64 code with no signature at all, but there is no Developer ID, so Gatekeeper still
# quarantines the download (docs/RELEASING.md, Nightly builds).
set -euo pipefail
cd "$(dirname "$0")/../.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"

for target in x86_64-apple-darwin aarch64-apple-darwin; do
  cargo build --locked -p lectica --release --features rune/tooling --target "$target"
done

app=dist/Lectica.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/lectica" \
  target/x86_64-apple-darwin/release/lectica \
  target/aarch64-apple-darwin/release/lectica
lipo -info "$app/Contents/MacOS/lectica"
lipo "$app/Contents/MacOS/lectica" -verify_arch x86_64 arm64

# The .icns from the committed PNGs; iconutil wants each size under its iconset name.
iconset=$(mktemp -d)/Lectica.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  cp "assets/icons/lectica-$size.png" "$iconset/icon_${size}x${size}.png"
  double=$((size * 2))
  if [ -f "assets/icons/lectica-$double.png" ]; then
    cp "assets/icons/lectica-$double.png" "$iconset/icon_${size}x${size}@2x.png"
  fi
done
iconutil -c icns -o "$app/Contents/Resources/Lectica.icns" "$iconset"
rm -rf "$(dirname "$iconset")"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Lectica</string>
    <key>CFBundleExecutable</key>
    <string>lectica</string>
    <key>CFBundleIconFile</key>
    <string>Lectica</string>
    <key>CFBundleIdentifier</key>
    <string>dk.lectica.app</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Lectica</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.education</string>
    <key>LSMinimumSystemVersion</key>
    <string>${MACOSX_DEPLOYMENT_TARGET}</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"

codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --verbose=2 "$app"

zip="dist/lectica-$version-macos-universal.zip"
rm -f "$zip"
# ditto keeps the bundle's symlinks, permissions and signature intact, unlike zip(1).
ditto -c -k --keepParent "$app" "$zip"
echo "$zip"
