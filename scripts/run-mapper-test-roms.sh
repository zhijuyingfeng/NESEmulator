#!/usr/bin/env bash
# Run the MMC1/CNROM/MMC3 test ROM subset and require status code 0 at $6000.

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
ROMS_DIR="${REPO_ROOT}/tests/roms/mapper"
BIN="${1:-${REPO_ROOT}/target/release/nes-headless}"

if [[ ! -x "$BIN" ]]; then
    echo "[error] nes-headless binary not found/executable: $BIN" >&2
    echo "        build it with: cargo build --release -p nes-headless" >&2
    exit 1
fi

run_one() {
    local name="$1"
    local frames="$2"
    local rom="${ROMS_DIR}/${name}"
    if [[ ! -f "$rom" ]]; then
        echo "[missing] ${name} (run scripts/fetch-mapper-test-roms.sh)" >&2
        return 1
    fi
    if ! output="$("$BIN" --rom "$rom" --frames "$frames" \
        --expect 0x6000=0x00 --expect 0x6001=0xDE --expect 0x6002=0xB0 2>&1)"; then
        echo "[fail]  ${name}" >&2
        printf '%s\n' "$output" | tail -3 >&2
        return 1
    fi
    echo "[ok]    ${name} (${frames} frames)"
}

failed=0
run_one apu_1-len_ctr.nes 300 || failed=1
run_one apu_2-len_table.nes 300 || failed=1
run_one apu_3-irq_flag.nes 300 || failed=1
run_one ppu_read_buffer.nes 2000 || failed=1
run_one mmc3_1-clocking.nes 120 || failed=1
run_one mmc3_2-details.nes 120 || failed=1
run_one mmc3_3-A12_clocking.nes 120 || failed=1
run_one mmc3_4-scanline_timing.nes 300 || failed=1

if ((failed)); then
    exit 1
fi
echo "All mapper test ROMs passed."
