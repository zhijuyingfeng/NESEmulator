#!/usr/bin/env bash
# Build Linux release artifacts: a .deb package and (when appimagetool is
# available or downloadable) an .AppImage.
#
# Environment:
#   VERSION        override the version (default: workspace version)
#   OUTDIR         output directory (default: dist/linux)
#   BIN            path to the release binary (default: target/release/nes-app)
#   SKIP_BUILD=1   do not run cargo build
#   SKIP_APPIMAGE=1  only build the .deb
#   APPIMAGETOOL   path to an appimagetool AppImage
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}"
OUTDIR="${OUTDIR:-$ROOT/dist/linux}"
BIN="${BIN:-$ROOT/target/release/nes-app}"
SKIP_BUILD="${SKIP_BUILD:-0}"
SKIP_APPIMAGE="${SKIP_APPIMAGE:-0}"

if [ "$SKIP_BUILD" != "1" ]; then
    cargo build --release -p nes-app --manifest-path "$ROOT/Cargo.toml"
fi
if [ ! -x "$BIN" ]; then
    echo "error: missing binary: $BIN" >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64 | amd64) DEB_ARCH=amd64; APPIMAGE_ARCH=x86_64 ;;
    aarch64 | arm64) DEB_ARCH=arm64; APPIMAGE_ARCH=aarch64 ;;
    armv7l | armhf) DEB_ARCH=armhf; APPIMAGE_ARCH=armhf ;;
    *)
        echo "error: unsupported architecture: $(uname -m)" >&2
        exit 1
        ;;
esac

rm -rf "$OUTDIR"
mkdir -p "$OUTDIR"

# ---------------------------------------------------------------- .deb
PKG="$OUTDIR/deb-root"
install -Dm755 "$BIN" "$PKG/usr/bin/nes-app"
install -Dm644 "$ROOT/assets/linux/nes-app.desktop" \
    "$PKG/usr/share/applications/nes-app.desktop"
install -Dm644 "$ROOT/assets/linux/nes-app.xml" \
    "$PKG/usr/share/mime/packages/nes-app.xml"
for size in 16 32 48 64 128 256 512; do
    install -Dm644 "$ROOT/assets/icon/nes-app-$size.png" \
        "$PKG/usr/share/icons/hicolor/${size}x${size}/apps/nes-app.png"
done
mkdir -p "$PKG/DEBIAN"
installed_size="$(du -sk "$PKG/usr" | cut -f1)"
cat > "$PKG/DEBIAN/control" <<EOF
Package: nes-app
Version: $VERSION
Section: games
Priority: optional
Architecture: $DEB_ARCH
Maintainer: NES Emulator contributors <nes-emulator@users.noreply.github.com>
Installed-Size: $installed_size
Depends: libc6
Recommends: libasound2t64 | libasound2, libpulse0, libx11-6, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, libgl1, libegl1, libudev1, libdbus-1-3, libibus-1.0-5
Description: NES emulator with an SDL3 + egui desktop frontend
 An NES (iNES and NES 2.0) emulator core written in Rust with an SDL3 + egui
 desktop frontend. Supports NROM, UxROM, CNROM, MMC1 and MMC3 cartridges,
 save states, keyboard and gamepad input, and 2A03 audio.
EOF
cat > "$PKG/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
exit 0
EOF
cp "$PKG/DEBIAN/postinst" "$PKG/DEBIAN/postrm"
chmod 0755 "$PKG/DEBIAN/postinst" "$PKG/DEBIAN/postrm"
DEB="$OUTDIR/nes-app_${VERSION}_${DEB_ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKG" "$DEB" >/dev/null
rm -rf "$PKG"
echo "built $DEB"

# ---------------------------------------------------------------- .AppImage
if [ "$SKIP_APPIMAGE" != "1" ]; then
    APPDIR="$OUTDIR/NES-Emulator.AppDir"
    install -Dm755 "$BIN" "$APPDIR/usr/bin/nes-app"
    install -Dm644 "$ROOT/assets/linux/nes-app.desktop" \
        "$APPDIR/usr/share/applications/nes-app.desktop"
    install -Dm644 "$ROOT/assets/icon/nes-app-256.png" \
        "$APPDIR/usr/share/icons/hicolor/256x256/apps/nes-app.png"
    cp "$APPDIR/usr/share/applications/nes-app.desktop" "$APPDIR/nes-app.desktop"
    cp "$ROOT/assets/icon/nes-app-256.png" "$APPDIR/nes-app.png"
    cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/nes-app" "$@"
EOF
    chmod 0755 "$APPDIR/AppRun"

    TOOL="${APPIMAGETOOL:-}"
    if [ -z "$TOOL" ]; then
        TOOL="$ROOT/.cache/appimagetool-$APPIMAGE_ARCH.AppImage"
        if [ ! -x "$TOOL" ]; then
            mkdir -p "$ROOT/.cache"
            url="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${APPIMAGE_ARCH}.AppImage"
            if curl -fsSL --retry 3 -o "$TOOL" "$url"; then
                chmod +x "$TOOL"
            else
                echo "warning: could not download appimagetool; skipping AppImage" >&2
                rm -f "$TOOL"
                TOOL=""
            fi
        fi
    fi
    if [ -n "$TOOL" ]; then
        APPIMAGE="$OUTDIR/NES-Emulator-${VERSION}-${APPIMAGE_ARCH}.AppImage"
        ARCH="$APPIMAGE_ARCH" "$TOOL" --appimage-extract-and-run --no-appstream \
            "$APPDIR" "$APPIMAGE"
        rm -rf "$APPDIR"
        echo "built $APPIMAGE"
    else
        rm -rf "$APPDIR"
    fi
fi

echo "artifacts in $OUTDIR:"
ls -l "$OUTDIR"
