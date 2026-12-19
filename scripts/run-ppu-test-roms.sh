#!/usr/bin/env bash
# Run the fetched NROM PPU test ROMs and assert each reports result code 1 at
# CPU zero-page address $F8 (the blargg/sprite_hit result protocol).
#
# Usage: scripts/run-ppu-test-roms.sh [PATH_TO_NES_HEADLESS]

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
ROMS_DIR="${REPO_ROOT}/tests/roms/ppu"
BIN="${1:-${REPO_ROOT}/target/release/nes-headless}"

if [[ ! -x "$BIN" ]]; then
    echo "[error] nes-headless binary not found/executable: $BIN" >&2
    echo "        build it with: cargo build --release -p nes-headless" >&2
    exit 1
fi

NAMES=(
    sprite_hit_01.nes
    sprite_hit_02.nes
    sprite_hit_03.nes
    sprite_hit_04.nes
    sprite_hit_05.nes
    sprite_hit_06.nes
    sprite_hit_07.nes
    sprite_hit_08.nes
    sprite_hit_09.nes
    sprite_hit_10.nes
    sprite_hit_11.nes
    vbl_1.frame_basics.nes
    vbl_2.vbl_timing.nes
    vbl_3.even_odd_frames.nes
    vbl_4.vbl_clear_timing.nes
    overflow_1.Basics.nes
    overflow_5.Emulator.nes
)

failed=0
for name in "${NAMES[@]}"; do
    rom="${ROMS_DIR}/${name}"
    if [[ ! -f "$rom" ]]; then
        echo "[missing] ${name} (run scripts/fetch-ppu-test-roms.sh)" >&2
        failed=1
        continue
    fi

    expected_hash=""
    case "$name" in
        sprite_hit_01.nes) expected_hash="4d415fb98dc47a71" ;;
        vbl_1.frame_basics.nes) expected_hash="fca89f12905c8805" ;;
        overflow_1.Basics.nes) expected_hash="85c240bfc17a69e5" ;;
    esac

    if ! output="$("$BIN" --rom "$rom" --frames 300 --hash --expect 0x00F8=0x01 2>&1)"; then
        echo "[fail]  ${name}" >&2
        printf '%s\n' "$output" | tail -3 >&2
        failed=1
        continue
    fi
    if [[ -n "$expected_hash" ]] &&
        ! printf '%s\n' "$output" | grep -qx "frame_hash 0x${expected_hash}"; then
        echo "[fail]  ${name}: frame hash changed" >&2
        printf '%s\n' "$output" | grep '^frame_hash' >&2 || true
        failed=1
        continue
    fi
    echo "[ok]    ${name}"
done

if ((failed)); then
    exit 1
fi
echo "All ${#NAMES[@]} NROM PPU test ROMs passed."
