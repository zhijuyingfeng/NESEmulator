#!/usr/bin/env python3
"""Generate the NES Emulator application icon in PNG/ICO/ICNS/raw RGBA forms.

The icon is drawn procedurally (no external image libraries) as a simple NES
controller: rounded dark background, light controller body, D-pad, A/B buttons
and Select/Start pills. Run from the repository root:

    python3 scripts/gen-icons.py

Outputs under assets/icon/:
    nes-app-16.png ... nes-app-1024.png, nes-app.png (256px),
    nes-app.ico (Windows, PNG-compressed entries),
    nes-app.icns (macOS, PNG chunks),
    nes-app-64.rgba (raw RGBA8 for the SDL window icon, embedded in the app).
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "icon"

# Palette
BG = (0x20, 0x24, 0x48, 0xFF)
BG_EDGE = (0x4A, 0x52, 0x8C, 0xFF)
BODY = (0xD9, 0xDB, 0xE3, 0xFF)
BODY_EDGE = (0x8E, 0x92, 0xA6, 0xFF)
DPAD = (0x2A, 0x2C, 0x38, 0xFF)
BTN = (0xD6, 0x2F, 0x3A, 0xFF)
BTN_EDGE = (0x8E, 0x1B, 0x24, 0xFF)
PILL = (0x86, 0x8A, 0x9C, 0xFF)


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else hi if v > hi else v


def mix(a, b, t: float):
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(4))


def round_rect_sdf(px, py, cx, cy, hw, hh, r):
    dx = abs(px - cx) - (hw - r)
    dy = abs(py - cy) - (hh - r)
    ox = max(dx, 0.0)
    oy = max(dy, 0.0)
    outside = math.hypot(ox, oy)
    inside = min(max(dx, dy), 0.0)
    return outside + inside - r


def circle_sdf(px, py, cx, cy, r):
    return math.hypot(px - cx, py - cy) - r


def over(dst, src, sdf, aa):
    """Composite src over dst with coverage from a signed distance."""
    cov = clamp(0.5 - sdf / aa)
    if cov <= 0.0:
        return dst
    return mix(dst, src, cov)


def shade(x: float, y: float) -> tuple[int, int, int, int]:
    """Colour of the icon at normalized coordinates (0..1, y down)."""
    c = (0, 0, 0, 0)

    # Background plate with a subtle vertical gradient and border.
    sdf = round_rect_sdf(x, y, 0.5, 0.5, 0.47, 0.47, 0.16)
    bg = mix(BG, (0x2B, 0x30, 0x60, 0xFF), clamp(y))
    c = over(c, bg, sdf, 0.012)
    c = over(c, BG_EDGE, abs(sdf) - 0.014, 0.012)

    # Controller body.
    body_sdf = round_rect_sdf(x, y, 0.5, 0.53, 0.36, 0.21, 0.11)
    c = over(c, BODY_EDGE, body_sdf, 0.012)
    c = over(c, BODY, body_sdf + 0.018, 0.012)

    # D-pad cross.
    dpad_h = round_rect_sdf(x, y, 0.315, 0.53, 0.105, 0.036, 0.022)
    dpad_v = round_rect_sdf(x, y, 0.315, 0.53, 0.036, 0.105, 0.022)
    c = over(c, DPAD, min(dpad_h, dpad_v), 0.012)

    # A / B buttons.
    c = over(c, BTN_EDGE, circle_sdf(x, y, 0.675, 0.56, 0.062), 0.012)
    c = over(c, BTN, circle_sdf(x, y, 0.675, 0.56, 0.046), 0.012)
    c = over(c, BTN_EDGE, circle_sdf(x, y, 0.775, 0.47, 0.062), 0.012)
    c = over(c, BTN, circle_sdf(x, y, 0.775, 0.47, 0.046), 0.012)

    # Select / Start pills.
    c = over(c, PILL, round_rect_sdf(x, y, 0.52, 0.655, 0.042, 0.018, 0.018), 0.012)
    c = over(c, PILL, round_rect_sdf(x, y, 0.63, 0.655, 0.042, 0.018, 0.018), 0.012)

    # Small highlight on the body's top-left corner.
    c = over(c, (0xFF, 0xFF, 0xFF, 0x50), round_rect_sdf(x, y, 0.30, 0.36, 0.10, 0.018, 0.018), 0.02)
    return c


def render(size: int) -> bytes:
    """Render the icon at `size` x `size` RGBA8 with supersampling."""
    ss = 4 if size <= 256 else 2
    big = size * ss
    out = bytearray(size * size * 4)
    for py in range(size):
        for px in range(size):
            r = g = b = a = 0
            for sy in range(ss):
                for sx in range(ss):
                    x = (px * ss + sx + 0.5) / big
                    y = (py * ss + sy + 0.5) / big
                    cr, cg, cb, ca = shade(x, y)
                    # Premultiply for the average, then un-premultiply.
                    r += cr * ca
                    g += cg * ca
                    b += cb * ca
                    a += ca
            n = ss * ss
            if a == 0:
                continue
            i = (py * size + px) * 4
            out[i] = min(255, round(r / a))
            out[i + 1] = min(255, round(g / a))
            out[i + 2] = min(255, round(b / a))
            out[i + 3] = round(a / n)
    return bytes(out)


def png_bytes(size: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    raw = bytearray()
    stride = size * 4
    for y in range(size):
        raw.append(0)  # filter: none
        raw.extend(rgba[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def ico_bytes(images: dict[int, bytes]) -> bytes:
    entries = []
    payload = bytearray()
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size in sorted(images):
        data = images[size]
        dim = 0 if size >= 256 else size
        entries.append(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset))
        payload.extend(data)
        offset += len(data)
    return header + b"".join(entries) + bytes(payload)


def icns_bytes(images: dict[int, bytes]) -> bytes:
    chunks = []
    # PNG chunks supported by modern macOS.
    types = {
        16: b"icp4",
        32: b"icp5",
        64: b"icp6",
        128: b"ic07",
        256: b"ic08",
        512: b"ic09",
        1024: b"ic10",
    }
    for size, tag in types.items():
        if size in images:
            data = images[size]
            chunks.append(tag + struct.pack(">I", 8 + len(data)) + data)
    body = b"".join(chunks)
    return b"icns" + struct.pack(">I", 8 + len(body)) + body


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    sizes = [16, 32, 48, 64, 128, 256, 512, 1024]
    images: dict[int, bytes] = {}
    for size in sizes:
        print(f"rendering {size}x{size}...", flush=True)
        rgba = render(size)
        images[size] = rgba
        png = png_bytes(size, rgba)
        (OUT / f"nes-app-{size}.png").write_bytes(png)
        if size == 256:
            (OUT / "nes-app.png").write_bytes(png)
        if size == 64:
            (OUT / "nes-app-64.rgba").write_bytes(rgba)

    ico_sizes = [16, 32, 48, 64, 128, 256]
    ico_images = {s: png_bytes(s, images[s]) for s in ico_sizes}
    (OUT / "nes-app.ico").write_bytes(ico_bytes(ico_images))

    icns_sizes = [16, 32, 64, 128, 256, 512, 1024]
    icns_images = {s: png_bytes(s, images[s]) for s in icns_sizes}
    (OUT / "nes-app.icns").write_bytes(icns_bytes(icns_images))

    print("wrote", OUT)


if __name__ == "__main__":
    main()
