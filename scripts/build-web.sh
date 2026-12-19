#!/usr/bin/env bash
# Build the Web (F2) frontend into dist/web:
#   - crates/nes-web compiled for wasm32-unknown-unknown
#   - wasm-bindgen JS glue (--target web)
#   - optional wasm-opt optimization
#   - static shell from web/
#
# Environment:
#   OUT            output directory (default: dist/web; relative paths are
#                  resolved against the repository root)
#   WASM_BINDGEN   path to the wasm-bindgen CLI (default: wasm-bindgen in PATH)
#   SKIP_WASM_OPT=1  skip wasm-opt even if available
#   CARGO_TARGET_DIR  cargo target directory (default: <repo>/target)
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${OUT:-$ROOT/dist/web}"
WASM_BINDGEN="${WASM_BINDGEN:-wasm-bindgen}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

if ! command -v python3 >/dev/null 2>&1; then
    echo "error: python3 is required (used to resolve paths portably)" >&2
    exit 1
fi
abspath() { python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$1"; }

case "$OUT" in
    /*) ;;
    *) OUT="$ROOT/$OUT" ;;
esac
OUT="$(abspath "$OUT")"
ROOT_REAL="$(abspath "$ROOT")"
HOME_REAL="$(abspath "$HOME")"

# Never let a typo in OUT delete the repository, the home directory, or an
# ancestor of either.
if [ -z "$OUT" ] || [ "$OUT" = "/" ] || [ "$OUT" = "$HOME_REAL" ] || [ "$OUT" = "$ROOT_REAL" ]; then
    echo "error: refusing to clean unsafe OUT: $OUT" >&2
    exit 1
fi
case "$ROOT_REAL/" in
    "$OUT"/*) echo "error: OUT must not contain the repository: $OUT" >&2; exit 1 ;;
esac
case "$HOME_REAL/" in
    "$OUT"/*) echo "error: OUT must not contain the home directory: $OUT" >&2; exit 1 ;;
esac

EXPECTED_BINDGEN="$(sed -n 's/^wasm-bindgen = "=\(.*\)"$/\1/p' "$ROOT/crates/nes-web/Cargo.toml")"
if ! command -v "$WASM_BINDGEN" >/dev/null 2>&1; then
    echo "error: wasm-bindgen CLI not found (install wasm-bindgen-cli ${EXPECTED_BINDGEN:-0.2})" >&2
    exit 1
fi
ACTUAL_BINDGEN="$("$WASM_BINDGEN" --version | awk '{print $2}')"
if [ -n "$EXPECTED_BINDGEN" ] && [ "$ACTUAL_BINDGEN" != "$EXPECTED_BINDGEN" ]; then
    echo "error: wasm-bindgen CLI $ACTUAL_BINDGEN does not match crates/nes-web's pinned $EXPECTED_BINDGEN" >&2
    exit 1
fi

cargo build --locked --release -p nes-web --target wasm32-unknown-unknown \
    --manifest-path "$ROOT/Cargo.toml" --target-dir "$TARGET_DIR"
WASM="$TARGET_DIR/wasm32-unknown-unknown/release/nes_web.wasm"

rm -rf "$OUT"
mkdir -p "$OUT/pkg"
"$WASM_BINDGEN" --target web --out-dir "$OUT/pkg" --out-name nes_web "$WASM"

if [ "${SKIP_WASM_OPT:-0}" != "1" ] && command -v wasm-opt >/dev/null 2>&1; then
    wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int \
        "$OUT/pkg/nes_web_bg.wasm" -o "$OUT/pkg/nes_web_bg.wasm"
fi

cp "$ROOT/web/index.html" "$ROOT/web/app.js" "$ROOT/web/style.css" \
    "$ROOT/web/audio-worklet.js" "$OUT/"
cp "$ROOT/assets/icon/nes-app-256.png" "$OUT/icon.png"

echo "built $OUT"
ls -l "$OUT" "$OUT/pkg"
