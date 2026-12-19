#!/usr/bin/env bash
# Fetch the NROM PPU test ROMs used by scripts/run-ppu-test-roms.sh.
#
# These third-party ROMs are git-ignored and are NOT redistributed with this
# repository. Every download is checked against a pinned SHA-256 hash, with a
# second mirror as fallback.

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${REPO_ROOT}/tests/roms/ppu"
FORCE=0

usage() {
    cat <<'EOF'
Usage: scripts/fetch-ppu-test-roms.sh [--out-dir DIR] [--force]

Download the NROM PPU test ROMs used by scripts/run-ppu-test-roms.sh into
tests/roms/ppu (git-ignored), verifying each file against a pinned SHA-256.

Options:
  --out-dir DIR  Destination directory (default: <repo>/tests/roms/ppu)
  --force        Re-download even when a valid local copy already exists
  -h, --help     Show this help

Environment:
  https_proxy / http_proxy  Used by curl/wget when fetching through a proxy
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
    "sprite_hit_01.nes|51819e8e502bd88fe3b7244198a074dbeef2e848f66c587be04b04f1f0d4bb52|sprite_hit_tests_2005.10.05/01.basics.nes"
    "sprite_hit_02.nes|125bbb3ce1e67370f1f4559c2ad3221e52a3e98880b9789400292b5f3a8b39e6|sprite_hit_tests_2005.10.05/02.alignment.nes"
    "sprite_hit_03.nes|9dd57776bc6267fe6183c5521d67cbe3fccc6662ae545eb2c419949bf39644d3|sprite_hit_tests_2005.10.05/03.corners.nes"
    "sprite_hit_04.nes|5f7142bddb51b7577f93fa22f9f668efebbeea00346d7255089e1863acb9d46a|sprite_hit_tests_2005.10.05/04.flip.nes"
    "sprite_hit_05.nes|69b329658c17b953f149c2f0de77eb272089df22c815bd2fd3d6f43206791c13|sprite_hit_tests_2005.10.05/05.left_clip.nes"
    "sprite_hit_06.nes|8e6653fcb869e06873e29e5e4423122ea72ba0bf38f3ba9e39f471420db759a4|sprite_hit_tests_2005.10.05/06.right_edge.nes"
    "sprite_hit_07.nes|05849956f80267838c5b6556310266b794078a4300841cbb36339fd141905a0b|sprite_hit_tests_2005.10.05/07.screen_bottom.nes"
    "sprite_hit_08.nes|127fd966b6b32d6d88a53c5f59d7e938827783c9ad056091f119be1c4ab21c71|sprite_hit_tests_2005.10.05/08.double_height.nes"
    "sprite_hit_09.nes|311698c717e50150edd0b5fd0016c41de686463205c20efb5630d6adb90859fd|sprite_hit_tests_2005.10.05/09.timing_basics.nes"
    "sprite_hit_10.nes|0f36bc07bfe51c416e3cc1a5231053572aa6b15aa60e6d2fd0568be49b6dc2e9|sprite_hit_tests_2005.10.05/10.timing_order.nes"
    "sprite_hit_11.nes|5a7c121f6e76617be88a0a7035c0e402293be5c685c95b97190a8d70835736ab|sprite_hit_tests_2005.10.05/11.edge_timing.nes"
    "vbl_1.frame_basics.nes|719bf4b4ea9022aad4216b159f59846ea57f98c8bddc5069b70286f5b810e998|vbl_nmi_timing/1.frame_basics.nes"
    "vbl_2.vbl_timing.nes|39231f002784b62e5d0ab67735855198b6b62c6c6ef06b0549333cd818879fb2|vbl_nmi_timing/2.vbl_timing.nes"
    "vbl_3.even_odd_frames.nes|268d5e305ab73a29ff524906f92db7da1944763ea3de464e14a44c5b4199049e|vbl_nmi_timing/3.even_odd_frames.nes"
    "vbl_4.vbl_clear_timing.nes|8552a65de49b677cdf7fd419f5ac51f96766786e1e1442f6f9d62c87f4c15c2c|vbl_nmi_timing/4.vbl_clear_timing.nes"
    "overflow_1.Basics.nes|1a6782f63ccb3a3dd1aa6a24272036c9c3aa232c2d1ff0b21e872741a3ee4fe2|sprite_overflow_tests/1.Basics.nes"
    "overflow_5.Emulator.nes|cf994454219696de82794f0b84f2bd63458444d12a1171c85bba8697ab94acb4|sprite_overflow_tests/5.Emulator.nes"
)

mkdir -p -- "$OUT_DIR"
echo "Fetching PPU test ROMs into ${OUT_DIR}"

for entry in "${ENTRIES[@]}"; do
    IFS='|' read -r name sha path <<< "$entry"
    fetch_one "$name" "$sha" "$path"
done

echo "Done."
