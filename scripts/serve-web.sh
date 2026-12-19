#!/usr/bin/env bash
# Serve the built Web frontend locally: http://localhost:8080/
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
PORT="${PORT:-8080}"
DIR="${DIR:-$ROOT/dist/web}"

if [ ! -f "$DIR/index.html" ]; then
    echo "error: $DIR/index.html not found; run ./scripts/build-web.sh first" >&2
    exit 1
fi
exec python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$DIR"
