#!/usr/bin/env bash
# Build macOS release artifacts: a .app bundle inside a zip and a .dmg.
#
# Environment:
#   VERSION          override the version (default: workspace version)
#   OUTDIR           output directory (default: dist/macos)
#   TARGET           Rust target triple (default: rustc host triple)
#   SKIP_BUILD=1     do not run cargo build
#   MACOS_SIGN_IDENTITY   Developer ID Application identity; signs when set
#   MACOS_CERTIFICATE / MACOS_CERTIFICATE_PASSWORD
#                    optional base64 .p12 and password: imported into a
#                    temporary keychain when set
#   MACOS_NOTARY_APPLE_ID / MACOS_NOTARY_TEAM_ID / MACOS_NOTARY_PASSWORD
#                    when all set (plus a signing identity), submit the zip
#                    and dmg to notarytool and staple the results
#
# The script must run on macOS (uses iconutil-free prebuilt .icns, codesign,
# ditto, hdiutil, xcrun).
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}"
OUTDIR="${OUTDIR:-$ROOT/dist/macos}"
TARGET="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
SKIP_BUILD="${SKIP_BUILD:-0}"
APP_NAME="NES Emulator"
BUNDLE_ID="io.github.zhijuyingfeng.nesemulator"

if [ "$(uname -s)" != "Darwin" ]; then
    echo "error: package-macos.sh must run on macOS" >&2
    exit 1
fi
case "$VERSION" in
    "" | *[!0-9A-Za-z._-]*)
        echo "error: VERSION must contain only [0-9A-Za-z._-]: $VERSION" >&2
        exit 1
        ;;
esac

case "$TARGET" in
    aarch64-apple-darwin) ARCH=arm64 ;;
    x86_64-apple-darwin) ARCH=x86_64 ;;
    *)
        echo "error: unsupported macOS target: $TARGET" >&2
        exit 1
        ;;
esac

if [ "$SKIP_BUILD" != "1" ]; then
    cargo build --release -p nes-app --manifest-path "$ROOT/Cargo.toml" --target "$TARGET"
fi
BIN="$ROOT/target/$TARGET/release/nes-app"
if [ ! -x "$BIN" ] && [ "$SKIP_BUILD" = "1" ] && [ -x "$ROOT/target/release/nes-app" ]; then
    # Plain `cargo build --release` (no --target) output.
    BIN="$ROOT/target/release/nes-app"
fi
if [ ! -x "$BIN" ]; then
    echo "error: missing binary: $BIN" >&2
    exit 1
fi

if [ -z "$OUTDIR" ] || [ "$OUTDIR" = "/" ] || [ "$OUTDIR" = "$HOME" ]; then
    echo "error: refusing to clean unsafe OUTDIR: $OUTDIR" >&2
    exit 1
fi
rm -rf "$OUTDIR"
mkdir -p "$OUTDIR"
APP="$OUTDIR/$APP_NAME.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/nes-app"
chmod 0755 "$APP/Contents/MacOS/nes-app"
sed "s/@VERSION@/$VERSION/g" "$ROOT/assets/macos/Info.plist.in" > "$APP/Contents/Info.plist"
cp "$ROOT/assets/icon/nes-app.icns" "$APP/Contents/Resources/AppIcon.icns"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# Optionally import a signing certificate into a temporary keychain. The
# original default keychain is restored and the p12 removed on exit.
KEYCHAIN=""
P12=""
ORIGINAL_DEFAULT=""
cleanup() {
    if [ -n "$KEYCHAIN" ]; then
        if [ -n "$ORIGINAL_DEFAULT" ]; then
            security default-keychain -s "$ORIGINAL_DEFAULT" >/dev/null 2>&1 || true
        fi
        security delete-keychain "$KEYCHAIN" >/dev/null 2>&1 || true
    fi
    if [ -n "$P12" ]; then
        rm -f "$P12"
    fi
}
trap cleanup EXIT
if [ -n "${MACOS_CERTIFICATE:-}" ] && [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
    ORIGINAL_DEFAULT="$(security default-keychain 2>/dev/null | sed -e 's/^[[:space:]]*"//' -e 's/"$//')"
    KEYCHAIN="$OUTDIR/build.keychain-db"
    P12="$OUTDIR/cert.p12"
    (umask 077 && echo "$MACOS_CERTIFICATE" | base64 -D > "$P12")
    security create-keychain -p "" "$KEYCHAIN"
    security default-keychain -s "$KEYCHAIN"
    security unlock-keychain -p "" "$KEYCHAIN"
    security import "$P12" -k "$KEYCHAIN" -P "${MACOS_CERTIFICATE_PASSWORD:-}" \
        -T /usr/bin/codesign >/dev/null
    security set-key-partition-list -S apple-tool:,apple: -s -k "" "$KEYCHAIN" >/dev/null
    rm -f "$P12"
    P12=""
fi

SIGNED=0
if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
    echo "signing with: $MACOS_SIGN_IDENTITY"
    codesign --force --deep --options runtime --timestamp \
        --sign "$MACOS_SIGN_IDENTITY" "$APP"
    codesign --verify --deep --strict --verbose=2 "$APP"
    SIGNED=1
else
    # Ad-hoc sign so the bundle is internally consistent on Apple Silicon.
    codesign --force --deep --sign - "$APP"
    echo "note: ad-hoc signed (no Developer ID identity provided)"
fi

ZIP="$OUTDIR/NES-Emulator-${VERSION}-macos-${ARCH}.zip"
DMG="$OUTDIR/NES-Emulator-${VERSION}-macos-${ARCH}.dmg"

make_zip() {
    rm -f "$ZIP"
    ditto -c -k --keepParent "$APP" "$ZIP"
}

make_dmg() {
    local stage="$OUTDIR/dmg-stage"
    rm -rf "$stage" "$DMG"
    mkdir -p "$stage"
    cp -R "$APP" "$stage/"
    ln -s /Applications "$stage/Applications"
    hdiutil create -quiet -volname "$APP_NAME" -srcfolder "$stage" -ov -format UDZO "$DMG"
    rm -rf "$stage"
    if [ "$SIGNED" = "1" ]; then
        codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$DMG"
        codesign --verify --verbose=2 "$DMG"
    fi
}

notarize() {
    local file="$1"
    if [ -z "${MACOS_NOTARY_APPLE_ID:-}" ] || [ -z "${MACOS_NOTARY_TEAM_ID:-}" ] || \
        [ -z "${MACOS_NOTARY_PASSWORD:-}" ]; then
        return 1
    fi
    echo "submitting $file for notarization..."
    xcrun notarytool submit "$file" \
        --apple-id "$MACOS_NOTARY_APPLE_ID" \
        --team-id "$MACOS_NOTARY_TEAM_ID" \
        --password "$MACOS_NOTARY_PASSWORD" \
        --wait
}

make_zip
NOTARY_CONFIGURED=0
if [ -n "${MACOS_NOTARY_APPLE_ID:-}" ] && [ -n "${MACOS_NOTARY_TEAM_ID:-}" ] && \
    [ -n "${MACOS_NOTARY_PASSWORD:-}" ]; then
    NOTARY_CONFIGURED=1
fi
if [ "$SIGNED" = "1" ] && [ "$NOTARY_CONFIGURED" = "1" ]; then
    notarize "$ZIP" || { echo "error: notarization of the zip failed" >&2; exit 1; }
    # Staple the ticket to the .app and rebuild both artifacts from it.
    xcrun stapler staple "$APP"
    xcrun stapler validate "$APP"
    make_zip
    make_dmg
    notarize "$DMG" || { echo "error: notarization of the dmg failed" >&2; exit 1; }
    xcrun stapler staple "$DMG"
    xcrun stapler validate "$DMG"
else
    make_dmg
fi

if [ "$SIGNED" = "1" ]; then
    echo "signed (and notarized when credentials were provided)"
else
    echo "note: ad-hoc signed build, not notarized (set MACOS_SIGN_IDENTITY to sign/notarize)"
fi
echo "artifacts in $OUTDIR:"
ls -l "$OUTDIR"
