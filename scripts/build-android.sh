#!/usr/bin/env bash
# Build the Android app (F3) into dist/android:
#   - crates/nes-app cdylib per ABI with cargo-ndk (release, API 21)
#   - Gradle release APK and AAB
#
# Environment:
#   ANDROID_HOME / ANDROID_SDK_ROOT  Android SDK root
#   ANDROID_NDK_HOME                 NDK root (default: $ANDROID_HOME/ndk/<ndkVersion>)
#   ANDROID_ABIS                     space-separated ABIs
#                                    (default: "arm64-v8a armeabi-v7a")
#   OUT                              output directory (default: dist/android)
#   BUILD_APK=0 / BUILD_AAB=0        skip one of the two Gradle outputs
#   GRADLE_ARGS                      extra arguments for ./gradlew
#   NES_ANDROID_KEYSTORE             optional release signing; also set
#   NES_ANDROID_KEYSTORE_PASSWORD,   NES_ANDROID_KEY_ALIAS and
#   NES_ANDROID_KEY_PASSWORD         (otherwise release is debug-signed)
#   JAVA_HOME                        JDK 17+ (or java on PATH)
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${OUT:-$ROOT/dist/android}"
ANDROID_ABIS="${ANDROID_ABIS:-arm64-v8a armeabi-v7a}"
BUILD_APK="${BUILD_APK:-1}"
BUILD_AAB="${BUILD_AAB:-1}"
CARGO="${CARGO:-cargo}"

if [ -n "${JAVA_HOME:-}" ]; then
    export PATH="$JAVA_HOME/bin:$PATH"
fi
if ! command -v java >/dev/null 2>&1; then
    echo "error: java not found (set JAVA_HOME to a JDK 17+)" >&2
    exit 1
fi

if [ -z "${ANDROID_HOME:-}" ]; then
    for candidate in "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk" \
        "$HOME/.local/opt/android/sdk" "/usr/local/lib/android/sdk"; do
        if [ -n "$candidate" ] && [ -d "$candidate/platforms" ]; then
            ANDROID_HOME="$candidate"
            break
        fi
    done
fi
if [ -z "${ANDROID_HOME:-}" ] || [ ! -d "$ANDROID_HOME" ]; then
    echo "error: Android SDK not found (set ANDROID_HOME)" >&2
    exit 1
fi
export ANDROID_HOME
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$ANDROID_HOME}"

NDK_VERSION="$(sed -n "s/^[[:space:]]*ndkVersion = '\(.*\)'$/\1/p" "$ROOT/android/app/build.gradle" | head -n1)"
if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -n "${ANDROID_NDK_ROOT:-}" ]; then
    ANDROID_NDK_HOME="$ANDROID_NDK_ROOT"
fi
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
    if [ -z "$NDK_VERSION" ]; then
        echo "error: cannot read ndkVersion from android/app/build.gradle" >&2
        exit 1
    fi
    ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$NDK_VERSION"
fi
if [ ! -f "$ANDROID_NDK_HOME/source.properties" ]; then
    echo "error: Android NDK not found at $ANDROID_NDK_HOME (set ANDROID_NDK_HOME)" >&2
    exit 1
fi
export ANDROID_NDK_HOME
export NDK_HOME="$ANDROID_NDK_HOME"

if ! "$CARGO" ndk --version >/dev/null 2>&1; then
    echo "error: cargo-ndk not found (cargo install cargo-ndk --version 4.1.2 --locked)" >&2
    exit 1
fi

case "$OUT" in
    /*) ;;
    *) OUT="$ROOT/$OUT" ;;
esac

# Build the native library for each ABI and copy it straight into jniLibs.
rm -rf "$ROOT/android/app/src/main/jniLibs"
mkdir -p "$ROOT/android/app/src/main/jniLibs"
ndk_targets=()
for abi in $ANDROID_ABIS; do
    case "$abi" in
        arm64-v8a|armeabi-v7a|x86|x86_64) ndk_targets+=(-t "$abi") ;;
        *) echo "error: unsupported ABI: $abi" >&2; exit 1 ;;
    esac
done
if [ "${#ndk_targets[@]}" -eq 0 ]; then
    echo "error: ANDROID_ABIS is empty" >&2
    exit 1
fi
"$CARGO" ndk "${ndk_targets[@]}" -P 21 \
    -o "$ROOT/android/app/src/main/jniLibs" \
    build --release --locked --lib -p nes-app

gradle_tasks=()
if [ "$BUILD_APK" = "1" ]; then
    gradle_tasks+=(":app:assembleRelease")
fi
if [ "$BUILD_AAB" = "1" ]; then
    gradle_tasks+=(":app:bundleRelease")
fi
if [ "${#gradle_tasks[@]}" -eq 0 ]; then
    echo "error: both BUILD_APK and BUILD_AAB are disabled" >&2
    exit 1
fi

cd "$ROOT/android"
# shellcheck disable=SC2086
./gradlew --console=plain "${gradle_tasks[@]}" ${GRADLE_ARGS:-}

VERSION="$(sed -n "s/^def appVersion = '\(.*\)'$/\1/p" "$ROOT/android/app/build.gradle" | head -n1)"
VERSION="${VERSION:-0.5.0}"
mkdir -p "$OUT"
if [ "$BUILD_APK" = "1" ]; then
    APK="$(find "$ROOT/android/app/build/outputs/apk/release" -maxdepth 1 -type f -name '*.apk' | sort | head -n1)"
    if [ -z "$APK" ]; then
        echo "error: release APK not found under android/app/build/outputs/apk/release" >&2
        exit 1
    fi
    cp "$APK" "$OUT/NES-Emulator-$VERSION.apk"
fi
if [ "$BUILD_AAB" = "1" ]; then
    AAB="$(find "$ROOT/android/app/build/outputs/bundle/release" -maxdepth 1 -type f -name '*.aab' | sort | head -n1)"
    if [ -z "$AAB" ]; then
        echo "error: release AAB not found under android/app/build/outputs/bundle/release" >&2
        exit 1
    fi
    cp "$AAB" "$OUT/NES-Emulator-$VERSION.aab"
fi

echo "built $OUT"
ls -l "$OUT"
