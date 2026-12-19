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
#   REQUIRE_APPIMAGE=1  fail when the AppImage cannot be built
#   APPIMAGETOOL   path to an appimagetool AppImage
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}"
OUTDIR="${OUTDIR:-$ROOT/dist/linux}"
BIN="${BIN:-$ROOT/target/release/nes-app}"
SKIP_BUILD="${SKIP_BUILD:-0}"
SKIP_APPIMAGE="${SKIP_APPIMAGE:-0}"
REQUIRE_APPIMAGE="${REQUIRE_APPIMAGE:-0}"

if [ "$SKIP_BUILD" != "1" ]; then
    cargo build --release -p nes-app --manifest-path "$ROOT/Cargo.toml"
fi
if [ ! -x "$BIN" ]; then
    echo "error: missing binary: $BIN" >&2
    exit 1
fi

# Detect the packaged binary's architecture (fall back to the host).
case "$(file -b "$BIN" 2>/dev/null || true)" in
    *x86-64*) BIN_ARCH=x86_64 ;;
    *aarch64*) BIN_ARCH=aarch64 ;;
    *) BIN_ARCH="$(uname -m)" ;;
esac
case "$BIN_ARCH" in
    x86_64 | amd64) DEB_ARCH=amd64; APPIMAGE_ARCH=x86_64 ;;
    aarch64 | arm64) DEB_ARCH=arm64; APPIMAGE_ARCH=aarch64 ;;
    *)
        echo "error: unsupported architecture: $BIN_ARCH" >&2
        exit 1
        ;;
esac

if [ -z "$OUTDIR" ] || [ "$OUTDIR" = "/" ] || [ "$OUTDIR" = "$HOME" ]; then
    echo "error: refusing to clean unsafe OUTDIR: $OUTDIR" >&2
    exit 1
fi

# Minimum glibc required by the binary (max versioned GLIBC_* symbol), so the
# deb's Depends matches how new the build host's toolchain was.
glibc_required() {
    local version=""
    if command -v readelf >/dev/null 2>&1; then
        version="$(readelf --version-info "$BIN" 2>/dev/null |
            grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -n 1)"
    elif command -v objdump >/dev/null 2>&1; then
        version="$(objdump -T "$BIN" 2>/dev/null |
            grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -n 1)"
    fi
    if [ -z "$version" ]; then
        echo "warning: could not determine the glibc requirement (install binutils); assuming 2.35" >&2
        version=2.35
    fi
    echo "$version"
}
GLIBC_MIN="${GLIBC_MIN:-$(glibc_required)}"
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
Depends: libc6 (>= $GLIBC_MIN)
Recommends: libasound2t64 | libasound2, libpulse0, libx11-6, libxext6, libxrandr2, libxcursor1, libxi6, libxss1, libxtst6, libxfixes3, libxinerama1, libxdamage1, libxrender1, libx11-xcb1, libxmu6, libxt6, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, libgl1, libegl1, libudev1, libdbus-1-3, libibus-1.0-5, shared-mime-info, desktop-file-utils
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
        case "$APPIMAGE_ARCH" in
            x86_64) TOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0" ;;
            aarch64) TOOL_SHA256="f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158" ;;
            *) TOOL_SHA256="" ;;
        esac
        if [ ! -x "$TOOL" ]; then
            mkdir -p "$ROOT/.cache"
            url="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-${APPIMAGE_ARCH}.AppImage"
            if curl -fsSL --retry 3 -o "$TOOL" "$url"; then
                chmod +x "$TOOL"
            else
                echo "warning: could not download appimagetool; skipping AppImage" >&2
                rm -f "$TOOL"
                TOOL=""
            fi
        fi
        if [ -n "$TOOL" ] && [ -n "$TOOL_SHA256" ]; then
            if command -v sha256sum >/dev/null 2>&1; then
                actual="$(sha256sum "$TOOL" | awk '{print $1}')"
            else
                actual="$(shasum -a 256 "$TOOL" | awk '{print $1}')"
            fi
            if [ "$actual" != "$TOOL_SHA256" ]; then
                echo "error: appimagetool checksum mismatch (got $actual)" >&2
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
        if [ "$REQUIRE_APPIMAGE" = "1" ]; then
            echo "error: appimagetool unavailable and REQUIRE_APPIMAGE=1" >&2
            exit 1
        fi
    fi
fi

echo "artifacts in $OUTDIR:"
ls -l "$OUTDIR"
