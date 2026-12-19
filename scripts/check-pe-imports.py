#!/usr/bin/env python3
"""List (and optionally validate) the DLL imports of a Windows PE file.

Usage:
    check-pe-imports.py file.exe [--shipped DIR] [--allow DLL ...]

Exits non-zero when an imported DLL is neither a known Windows system DLL
(api-ms-win-*, ext-ms-win-*, and the usual kernel/user/shell/COM DLLs) nor
found in the directory given by --shipped (for app-local runtime DLLs).
The SYSTEM_DLLS allowlist is maintained by hand; add new inbox DLLs here if a
future SDL3 or toolchain update starts importing them.
"""

from __future__ import annotations

import argparse
import struct
import sys
from pathlib import Path

# DLLs that ship with Windows 10+ (or are API-set forwarders resolved by the OS).
SYSTEM_DLLS = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "combase.dll", "comctl32.dll",
    "comdlg32.dll", "crypt32.dll", "d3d11.dll", "d3dcompiler_47.dll", "dwmapi.dll",
    "dxgi.dll", "gdi32.dll", "hid.dll", "imm32.dll", "kernel32.dll", "kernelbase.dll",
    "mfplat.dll", "mfreadwrite.dll", "mmdevapi.dll", "msacm32.dll", "msvcrt.dll",
    "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll", "powrprof.dll",
    "propsys.dll", "rpcrt4.dll", "sechost.dll", "setupapi.dll", "shell32.dll",
    "shlwapi.dll", "user32.dll", "userenv.dll", "uxtheme.dll", "version.dll",
    "winmm.dll", "winspool.drv", "ws2_32.dll", "wtsapi32.dll", "xinput1_4.dll",
}


def is_system_dll(name: str) -> bool:
    lower = name.lower()
    return (
        lower in SYSTEM_DLLS
        or lower.startswith("api-ms-win-")
        or lower.startswith("ext-ms-win-")
    )


def rva_to_offset(rva: int, sections) -> int | None:
    for va, vsize, raw_ptr, raw_size in sections:
        size = max(vsize, raw_size)
        if va <= rva < va + size:
            return raw_ptr + (rva - va)
    return None


def read_cstr(data: bytes, offset: int) -> str:
    end = data.index(b"\0", offset)
    return data[offset:end].decode("ascii", "replace")


def imports(path: Path) -> list[str]:
    data = path.read_bytes()
    if data[:2] != b"MZ":
        raise ValueError("not a PE file (missing MZ)")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("not a PE file (missing PE signature)")
    coff = pe + 4
    machine, num_sections, _, _, _, opt_size, _ = struct.unpack_from("<HHIIIHH", data, coff)
    opt = coff + 20
    magic = struct.unpack_from("<H", data, opt)[0]
    if magic == 0x20B:  # PE32+
        dd_off = opt + 112
        num_dd = struct.unpack_from("<I", data, opt + 108)[0]
    elif magic == 0x10B:  # PE32
        dd_off = opt + 96
        num_dd = struct.unpack_from("<I", data, opt + 92)[0]
    else:
        raise ValueError(f"unknown optional header magic 0x{magic:x}")
    sections = []
    sec_off = opt + opt_size
    for i in range(num_sections):
        off = sec_off + i * 40
        vsize, va, raw_size, raw_ptr = struct.unpack_from("<IIII", data, off + 8)
        sections.append((va, vsize, raw_ptr, raw_size))
    if num_dd <= 1:
        return []
    import_rva, import_size = struct.unpack_from("<II", data, dd_off + 8)
    if import_rva == 0:
        return []
    off = rva_to_offset(import_rva, sections)
    if off is None:
        raise ValueError("import directory outside sections")
    names = []
    while True:
        (orig_first_thunk, timestamp, forwarder, name_rva, first_thunk) = struct.unpack_from(
            "<IIIII", data, off
        )
        if name_rva == 0:
            break
        name_off = rva_to_offset(name_rva, sections)
        if name_off is None:
            raise ValueError("import name outside sections")
        names.append(read_cstr(data, name_off))
        off += 20
    return sorted(set(names), key=str.lower)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("file", type=Path)
    parser.add_argument("--allow", nargs="*", default=[], help="allowed DLL names")
    parser.add_argument("--shipped", type=Path, help="directory with app-local DLLs")
    args = parser.parse_args()
    found = imports(args.file)
    print(f"{args.file}: {len(found)} imports")
    for name in found:
        print(f"  {name}")
    if args.allow or args.shipped:
        allowed = {name.lower() for name in args.allow}
        shipped = set()
        if args.shipped:
            shipped = {p.name.lower() for p in args.shipped.glob("*.dll")}
        bad = [
            name
            for name in found
            if not is_system_dll(name) and name.lower() not in allowed and name.lower() not in shipped
        ]
        if bad:
            print("error: unexpected imports not shipped with the app:", ", ".join(bad))
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
