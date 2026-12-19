#!/usr/bin/env bash
# Fetch the third-party nestest ROM and its golden log into tests/roms/.
#
# Both files are git-ignored and are NOT redistributed with this repository.
# Each download is verified against a pinned SHA-256 checksum; if a mirror
# fails or serves an unexpected file, the next mirror is tried.

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${REPO_ROOT}/tests/roms"
FORCE=0

# Pinned checksums (verified 2026-12-19).
NESTEST_NES_SHA256="f67d55fd6b3cf0bad1cc85f1df0d739c65b53e79cecb7fea8f77ec0eadab0004"
NESTEST_LOG_SHA256="442c4dd5539c7e88b3fd73c7b732a7eadbd22b47c2cd9e58397ef147f64f6f8f"

usage() {
    cat <<'EOF'
Usage: scripts/fetch-test-roms.sh [--out-dir DIR] [--force]

Download the third-party nestest test ROM and golden log, verifying each file
against a pinned SHA-256 checksum and falling back to mirror URLs on failure.

Options:
  --out-dir DIR  Destination directory (default: <repo>/tests/roms)
  --force        Re-download even when a valid local copy already exists
  -h, --help     Show this help

Environment:
  https_proxy / http_proxy  Used by curl/wget when fetching through a proxy

Notes:
  * The files are git-ignored; do not commit them.
  * The golden log is normalized to LF line endings before verification, so
    mirrors that serve CRLF produce the same stored file and checksum.
EOF
}

while (($# > 0)); do
    case "$1" in
        --out-dir)
            if (($# < 2)); then
                echo "[error] --out-dir requires a value" >&2
                exit 2
            fi
            OUT_DIR="$2"
            shift 2
            ;;
        --force)
            FORCE=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "[error] unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
    echo "[error] neither curl nor wget is available" >&2
    exit 1
fi
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    echo "[error] neither sha256sum nor shasum is available" >&2
    exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf -- "${TMP_DIR}"' EXIT

sha256_of() {
    local file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    else
        shasum -a 256 "$file" | awk '{print $1}'
    fi
}

download() {
    local url="$1"
    local dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 --retry-delay 1 --connect-timeout 15 --max-time 300 \
            -o "$dest" "$url"
    else
        wget -q --tries=3 --timeout=60 -O "$dest" "$url"
    fi
}

# fetch_one <filename> <sha256> <normalize_crlf:0|1> <url> [url...]
fetch_one() {
    local name="$1"
    local expected="$2"
    local normalize_crlf="$3"
    shift 3

    local dest="${OUT_DIR}/${name}"
    local actual

    if [[ -f "$dest" && "$FORCE" -eq 0 ]]; then
        actual="$(sha256_of "$dest")"
        if [[ "$actual" == "$expected" ]]; then
            echo "[ok]   ${name} already present and verified"
            return 0
        fi
        echo "[warn] ${name} has an unexpected checksum; re-downloading" >&2
    fi

    local tmp="${TMP_DIR}/${name}"
    local url
    for url in "$@"; do
        echo "[try]  ${name} <- ${url}"
        if ! download "$url" "$tmp"; then
            echo "[warn] download failed: ${url}" >&2
            continue
        fi
        if [[ "$normalize_crlf" == "1" ]]; then
            tr -d '\r' < "$tmp" > "${tmp}.lf"
            mv -f -- "${tmp}.lf" "$tmp"
        fi
        actual="$(sha256_of "$tmp")"
        if [[ "$actual" == "$expected" ]]; then
            mv -f -- "$tmp" "$dest"
            echo "[ok]   ${name} downloaded and sha256 verified"
            return 0
        fi
        echo "[warn] checksum mismatch from ${url}: got ${actual}" >&2
        rm -f -- "$tmp"
    done

    echo "[error] could not obtain a valid ${name} from any mirror" >&2
    return 1
}

mkdir -p -- "$OUT_DIR"
echo "Fetching test ROMs into ${OUT_DIR}"

fetch_one nestest.nes "$NESTEST_NES_SHA256" 0 \
    "https://www.qmtpro.com/~nes/misc/nestest.nes" \
    "https://raw.githubusercontent.com/christopherpow/nes-test-roms/master/other/nestest.nes" \
    "https://raw.githubusercontent.com/doublegate/RustyNES/main/tests/roms/nestest/nestest.nes"

fetch_one nestest.log "$NESTEST_LOG_SHA256" 1 \
    "https://www.qmtpro.com/~nes/misc/nestest.log" \
    "https://raw.githubusercontent.com/christopherpow/nes-test-roms/master/other/nestest.log" \
    "https://raw.githubusercontent.com/doublegate/RustyNES/main/tests/roms/nestest/nestest.log"

echo "Done."
