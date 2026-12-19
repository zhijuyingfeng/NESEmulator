#!/usr/bin/env bash
# Fetch the mapper test ROM subset used by scripts/run-mapper-test-roms.sh.
#
# Third-party ROMs are git-ignored and not redistributed with this repository.

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${REPO_ROOT}/tests/roms/mapper"
FORCE=0

usage() {
    cat <<'EOF'
Usage: scripts/fetch-mapper-test-roms.sh [--out-dir DIR] [--force]

Download the MMC1/CNROM/MMC3 test ROM subset used by
scripts/run-mapper-test-roms.sh into tests/roms/mapper (git-ignored),
verifying every file against a pinned SHA-256.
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
        curl -fsSL --retry 3 --retry-delay 1 --connect-timeout 15 --max-time 120 \
            -o "$dest" "$url"
    else
        wget -q --tries=3 --timeout=60 -O "$dest" "$url"
    fi
}

fetch_one() {
    local name="$1"
    local expected="$2"
    local path="$3"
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
    local base
    for base in \
        "https://raw.githubusercontent.com/christopherpow/nes-test-roms/master" \
        "https://github.com/christopherpow/nes-test-roms/raw/master"; do
        local url="${base}/${path}"
        echo "[try]  ${name} <- ${url}"
        if ! download "$url" "$tmp"; then
            echo "[warn] download failed: ${url}" >&2
            continue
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

# name|sha256|path-in-nes-test-roms
ENTRIES=(
    "apu_1-len_ctr.nes|aacf86c1d773badd11392e54506a43a06a3dd0b67a4c255909d1daf770a4a1e2|apu_test/rom_singles/1-len_ctr.nes"
    "apu_2-len_table.nes|c002ff1483b4dfb36a6eb004d49739cd58a2dff16e0bac167d5a7c12235caeeb|apu_test/rom_singles/2-len_table.nes"
    "apu_3-irq_flag.nes|dd888551665937391a2d691b1f96d1858316dbfce4951306146e9e396367f079|apu_test/rom_singles/3-irq_flag.nes"
    "ppu_read_buffer.nes|230a52fc557c098eba163801d1b6bbf9f57fe8c5ff79a3f968c804dedb1290ba|ppu_read_buffer/test_ppu_read_buffer.nes"
    "mmc3_1-clocking.nes|57c77c66edde8c45e17bda02691dd3c7fd0b270c1ec024dff4e11a7778dfaa37|mmc3_test/1-clocking.nes"
    "mmc3_2-details.nes|89e1f16514aafeee90b5ab849dd73dbf1456dbd363ec2e3b798461125a33068a|mmc3_test/2-details.nes"
    "mmc3_3-A12_clocking.nes|dc6779b3d64e27b8d3b2b6dee7a1b528b9b6401ac0e6a9a1d5ab928dcd8ad6bb|mmc3_test/3-A12_clocking.nes"
    "mmc3_4-scanline_timing.nes|0474550dbf811bf1acda2178bf355edd5c100088479a09d881f84994c1690b82|mmc3_test/4-scanline_timing.nes"
)

mkdir -p -- "$OUT_DIR"
echo "Fetching mapper test ROMs into ${OUT_DIR}"
for entry in "${ENTRIES[@]}"; do
    IFS='|' read -r name sha path <<< "$entry"
    fetch_one "$name" "$sha" "$path"
done
echo "Done."
