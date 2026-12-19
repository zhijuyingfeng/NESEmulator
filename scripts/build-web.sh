#!/usr/bin/env bash
# Build the Web (F2) frontend into dist/web:
#   - crates/nes-web compiled for wasm32-unknown-unknown
#   - wasm-bindgen JS glue (--target web)
#   - optional wasm-opt optimization
#   - static shell from web/
#
# Environment:
#   OUT            output directory (default: dist/web)
#   WASM_BINDGEN   path to the wasm-bindgen CLI (default: wasm-bindgen in PATH)
#   SKIP_WASM_OPT=1  skip wasm-opt even if available
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${OUT:-$ROOT/dist/web}"
WASM_BINDGEN="${WASM_BINDGEN:-wasm-bindgen}"

if ! command -v "$WASM_BINDGEN" >/dev/null 2>&1; then
    echo "error: wasm-bindgen CLI not found (install wasm-bindgen-cli $(sed -n 's/.*wasm-bindgen = "\(.*\)"/\1/p' "$ROOT/crates/nes-web/Cargo.toml"))" >&2
    exit 1
fi

cargo build --release -p nes-web --target wasm32-unknown-unknown \
    --manifest-path "$ROOT/Cargo.toml"

if [ -z "$OUT" ] || [ "$OUT" = "/" ] || [ "$OUT" = "$HOME" ]; then
    echo "error: refusing to clean unsafe OUT: $OUT" >&2
    exit 1
fi
rm -rf "$OUT"
mkdir -p "$OUT/pkg"
"$WASM_BINDGEN" --target web --out-dir "$OUT/pkg" --out-name nes_web \
    "$ROOT/target/wasm32-unknown-unknown/release/nes_web.wasm"

if [ "${SKIP_WASM_OPT:-0}" != "1" ] && command -v wasm-opt >/dev/null 2>&1; then
    wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int \
        "$OUT/pkg/nes_web_bg.wasm" -o "$OUT/pkg/nes_web_bg.wasm"
fi

cp "$ROOT/web/index.html" "$ROOT/web/app.js" "$ROOT/web/style.css" \
    "$ROOT/web/audio-worklet.js" "$OUT/"
cp "$ROOT/assets/icon/nes-app-256.png" "$OUT/icon.png"

echo "built $OUT"
ls -l "$OUT" "$OUT/pkg"
