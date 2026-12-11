#!/usr/bin/env bash
# Build, install and run the Lectica Android app without Gradle.
#
# Usage: scripts/android.sh <check|build|run|clippy|release> [--release] [--abi x86_64|arm64-v8a]
#
#   check    cargo check the app for the Android target
#   clippy   cargo clippy the Android-only code paths (-D warnings)
#   build    build an APK under target/android/<abi>/, signed with the local debug key
#   run      build, install on the running emulator/device (adb) and launch it
#   release  build an optimised (LTO, stripped) APK signed with YOUR release keystore; the
#            default ABI is arm64-v8a (phones). Never installs anything. Needs
#              LECTICA_KEYSTORE            path to the .jks/.keystore file
#              LECTICA_KEY_ALIAS           the key's alias in that keystore
#              LECTICA_KEYSTORE_PASSWORD   the keystore password
#              LECTICA_KEY_PASSWORD        the key password (defaults to the keystore password)
#            The passwords are handed to apksigner through the environment, never argv.
#
# Run it from `nix develop .#android`, which provides ANDROID_HOME, the NDK, a JDK, kotlinc and
# the Rust Android targets. See docs/ANDROID.md.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
APP_DIR="$ROOT/crates/lectica-android/android"
CMD="${1:-}"
[ -n "$CMD" ] && shift
PROFILE="debug"
CARGO_PROFILE_ARGS=()
ABI=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --release) PROFILE="release"; CARGO_PROFILE_ARGS=(--release) ;;
    --abi) shift; ABI="$1" ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

case "$CMD" in
  check|clippy|build|run) ;;
  release)
    PROFILE="release"; CARGO_PROFILE_ARGS=(--release)
    # Fail before the long build when the signing setup is incomplete.
    for var in LECTICA_KEYSTORE LECTICA_KEY_ALIAS LECTICA_KEYSTORE_PASSWORD; do
      if [ -z "${!var:-}" ]; then
        echo "release: $var is not set (see 'scripts/android.sh' usage and docs/RELEASING.md)" >&2
        exit 1
      fi
    done
    if [ ! -f "$LECTICA_KEYSTORE" ]; then
      echo "release: keystore not found: $LECTICA_KEYSTORE" >&2
      exit 1
    fi
    # A smaller, faster library than the workspace's default release profile; only for this build.
    export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
    export CARGO_PROFILE_RELEASE_STRIP="${CARGO_PROFILE_RELEASE_STRIP:-true}"
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-1}"
    ;;
  *) sed -n '2,19p' "$0"; exit 2 ;;
esac
if [ -z "$ABI" ]; then
  if [ "$CMD" = "release" ]; then ABI="arm64-v8a"; else ABI="x86_64"; fi
fi

case "$ABI" in
  arm64-v8a) TARGET="aarch64-linux-android" ;;
  x86_64) TARGET="x86_64-linux-android" ;;
  *) echo "unsupported ABI: $ABI (expected x86_64 or arm64-v8a)" >&2; exit 2 ;;
esac

SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "$SDK" ] || [ ! -d "$SDK" ]; then
  echo "ANDROID_HOME is not set; run this from 'nix develop .#android'" >&2
  exit 1
fi
NDK="${ANDROID_NDK_LATEST_HOME:-${ANDROID_NDK_HOME:-}}"
if [ ! -d "$NDK" ] && [ -d "$SDK/ndk" ]; then
  NDK="$(ls -1d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -n 1)"
fi
if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
  echo "Android NDK not found (set ANDROID_NDK_LATEST_HOME)" >&2
  exit 1
fi

# Must stay in step with minSdkVersion in crates/lectica-android/android/AndroidManifest.xml.
MIN_API=26
NDK_BIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
CC_PATH="$NDK_BIN/${TARGET}${MIN_API}-clang"
if [ ! -x "$CC_PATH" ]; then
  echo "NDK clang not found: $CC_PATH" >&2
  exit 1
fi
TARGET_ENV="${TARGET//-/_}"
TARGET_UPPER="$(printf '%s' "$TARGET_ENV" | tr '[:lower:]' '[:upper:]')"
export "CC_${TARGET_ENV}=$CC_PATH"
export "CXX_${TARGET_ENV}=${CC_PATH}++"
export "AR_${TARGET_ENV}=$NDK_BIN/llvm-ar"
export "CARGO_TARGET_${TARGET_UPPER}_LINKER=$CC_PATH"
# aws-lc-sys (rustls' crypto provider) and SQLite are compiled with the NDK's clang.
export ANDROID_NDK_ROOT="$NDK"
export ANDROID_NDK_HOME="$NDK"

cd "$ROOT"
case "$CMD" in
  check)
    exec cargo check --target "$TARGET" -p lectica -p lectica-android "${CARGO_PROFILE_ARGS[@]}"
    ;;
  clippy)
    exec cargo clippy --target "$TARGET" -p lectica -p lectica-android --lib "${CARGO_PROFILE_ARGS[@]}" -- -D warnings
    ;;
esac

PLATFORM_DIR="$(ls -1d "$SDK"/platforms/android-* | sort -V | tail -n 1)"
BUILD_TOOLS="$(ls -1d "$SDK"/build-tools/* | sort -V | tail -n 1)"
ANDROID_JAR="$PLATFORM_DIR/android.jar"

echo "Building lectica-android ($TARGET, $PROFILE)..."
cargo build --target "$TARGET" -p lectica-android "${CARGO_PROFILE_ARGS[@]}"
SO_NAME="liblectica_android.so"
SO_PATH="$TARGET_DIR/$TARGET/$PROFILE/$SO_NAME"

# The Kotlin host comes from the pinned Rune checkout that Cargo resolved.
RUNE_DIR="$(cargo metadata --format-version 1 --locked 2>/dev/null \
  | python3 -I -c 'import json,sys,os; d=json.load(sys.stdin); print(next(os.path.dirname(p["manifest_path"]) for p in d["packages"] if p["name"]=="rune"))')"
RUNE_KOTLIN="$RUNE_DIR/android/src/main/java/dev/rune"

OUT="$TARGET_DIR/android/$ABI/$PROFILE"
rm -rf "$OUT"
mkdir -p "$OUT/dex" "$OUT/apk/lib/$ABI" "$OUT/res"

# Resources: the checked-in values plus the launcher and notification icons from assets/icons.
RES="$OUT/res-src"
cp -r "$APP_DIR/res" "$RES"
for pair in mdpi:48 hdpi:64 xhdpi:128 xxhdpi:256 xxxhdpi:256; do
  install -Dm644 "$ROOT/assets/icons/lectica-${pair#*:}.png" "$RES/mipmap-${pair%%:*}/ic_launcher.png"
done
for pair in mdpi:24 hdpi:32 xhdpi:32; do
  install -Dm644 "$ROOT/assets/icons/tray-idle-${pair#*:}.png" "$RES/drawable-${pair%%:*}/ic_stat_lectica.png"
done

echo "Compiling Kotlin (dev.rune host, dk.lectica.app, the TLS verifier component)..."
kotlinc -cp "$ANDROID_JAR" -jvm-target 11 -nowarn -d "$OUT/classes.jar" \
  "$RUNE_KOTLIN"/*.kt \
  "$APP_DIR"/src/main/java/dk/lectica/app/*.kt \
  "$APP_DIR"/src/main/java/org/rustls/platformverifier/*.kt

KOTLIN_HOME="$(cd "$(dirname "$(readlink -f "$(command -v kotlinc)")")/.." && pwd)"
KOTLIN_STDLIB=""
for candidate in "$KOTLIN_HOME"/lib/kotlin-stdlib.jar "$KOTLIN_HOME"/libexec/lib/kotlin-stdlib.jar; do
  if [ -f "$candidate" ]; then KOTLIN_STDLIB="$candidate"; break; fi
done
"$BUILD_TOOLS/d8" --lib "$ANDROID_JAR" --min-api "$MIN_API" --output "$OUT/dex" \
  "$OUT/classes.jar" ${KOTLIN_STDLIB:+"$KOTLIN_STDLIB"}

echo "Packaging APK..."
"$BUILD_TOOLS/aapt2" compile --dir "$RES" -o "$OUT/res/compiled.zip"
# Debug APKs are debuggable (`run-as`, the demo/self-test hooks in LecticaActivity).
AAPT_DEBUG=()
[ "$PROFILE" = "debug" ] && AAPT_DEBUG=(--debug-mode)
"$BUILD_TOOLS/aapt2" link -I "$ANDROID_JAR" "${AAPT_DEBUG[@]}" \
  --manifest "$APP_DIR/AndroidManifest.xml" \
  "$OUT/res/compiled.zip" \
  -o "$OUT/unaligned.apk"
cp "$OUT/dex/classes.dex" "$OUT/apk/classes.dex"
cp "$SO_PATH" "$OUT/apk/lib/$ABI/$SO_NAME"
(cd "$OUT/apk" && zip -q -r "$OUT/unaligned.apk" classes.dex "lib/$ABI/$SO_NAME")
"$BUILD_TOOLS/zipalign" -f -p 4 "$OUT/unaligned.apk" "$OUT/aligned.apk"

APK="$OUT/lectica-$ABI.apk"
if [ "$CMD" = "release" ]; then
  # The release key comes from the environment; the passwords never appear on a command line.
  export LECTICA_KEYSTORE_PASSWORD
  export LECTICA_KEY_PASSWORD="${LECTICA_KEY_PASSWORD:-$LECTICA_KEYSTORE_PASSWORD}"
  "$BUILD_TOOLS/apksigner" sign --ks "$LECTICA_KEYSTORE" --ks-key-alias "$LECTICA_KEY_ALIAS" \
    --ks-pass env:LECTICA_KEYSTORE_PASSWORD --key-pass env:LECTICA_KEY_PASSWORD \
    --out "$APK" "$OUT/aligned.apk"
  "$BUILD_TOOLS/apksigner" verify --min-sdk-version "$MIN_API" "$APK"
  echo "Built release APK: $APK ($(wc -c <"$APK") bytes)"
  echo "Signing certificate SHA-256:"
  "$BUILD_TOOLS/apksigner" verify --print-certs "$APK" | grep "SHA-256 digest"
  exit 0
fi

# One debug key per user, shared by every checkout and worktree (as Gradle's
# ~/.android/debug.keystore is): a build from another branch must still update the installed
# app in place with `adb install -r`. A different key would make Android refuse the update, and
# the only way past that is an uninstall, which deletes the app's data and saved sign-in.
KEYSTORE="${LECTICA_DEBUG_KEYSTORE:-$HOME/.android/lectica-debug.keystore}"
if [ ! -f "$KEYSTORE" ]; then
  mkdir -p "$(dirname "$KEYSTORE")"
  keytool -genkeypair -noprompt -keystore "$KEYSTORE" \
    -storepass android -keypass android -alias androiddebugkey \
    -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Lectica Debug,O=Lectica,C=DK" >/dev/null 2>&1
fi
"$BUILD_TOOLS/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android --key-pass pass:android \
  --out "$APK" "$OUT/aligned.apk"
echo "Built APK: $APK"

if [ "$CMD" = "run" ]; then
  APP_ID="dk.lectica.app"
  adb install -r "$APK"
  adb shell am start -n "$APP_ID/.LecticaActivity"
  echo "Logs: adb logcat -s Rune lectica"
fi
