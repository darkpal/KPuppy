#!/usr/bin/env python3
"""Checks that the webOS build of KPuppy Native can load on the TV.

- 32-bit ARM, EABI 5, soft-float ABI, loader /lib/ld-linux.so.3;
- only base-system libraries, each present in the sysroot;
- glibc symbol versions no newer than the sysroot's glibc 2.12;
- libgcc_s versions no newer than GCC_7.0.0 (webOS 5 and 6 ship GCC 8
  runtimes);
- no RPATH, and the getauxval replacement is not exported.

Usage: check-elf.py <binary> <sysroot>. Prints a short report; exits 1 on
any failure.
"""

import re
import subprocess
import sys
from pathlib import Path

ALLOWED_NEEDED = {"libc.so.6", "libm.so.6", "libpthread.so.0", "libdl.so.2", "librt.so.1", "libgcc_s.so.1"}
MAX_GLIBC = (2, 12)
MAX_GCC = (7, 0, 0)


def readelf(*args):
    return subprocess.run(["readelf", *map(str, args)], check=True, capture_output=True, text=True).stdout


def versions(text, prefix):
    found = {tuple(int(x) for x in v.split(".")) for v in re.findall(prefix + r"_([0-9]+(?:\.[0-9]+)*)", text)}
    return sorted(found)


def fmt(version):
    return ".".join(map(str, version))


def main():
    binary, sysroot = Path(sys.argv[1]), Path(sys.argv[2])
    errors = []

    header = readelf("-h", binary)
    machine = re.search(r"Machine:\s+(.*)", header).group(1).strip()
    flags = int(re.search(r"Flags:\s+(0x[0-9a-f]+)", header).group(1), 16)
    if "ELF32" not in header:
        errors.append("not a 32-bit ELF file")
    if machine != "ARM":
        errors.append(f"machine is {machine}, expected ARM")
    if flags & 0xFF000000 != 0x05000000:
        errors.append(f"EABI version is not 5 (flags {flags:#x})")
    if not flags & 0x200:
        errors.append(f"not the soft-float ABI (flags {flags:#x})")

    interp = re.search(r"Requesting program interpreter: (\S+)\]", readelf("-l", binary))
    interp = interp.group(1) if interp else None
    if interp != "/lib/ld-linux.so.3":
        errors.append(f"loader is {interp}, expected /lib/ld-linux.so.3")

    dynamic = readelf("-d", binary)
    needed = re.findall(r"\(NEEDED\)\s+Shared library: \[(.+?)\]", dynamic)
    for lib in needed:
        if lib not in ALLOWED_NEEDED:
            errors.append(f"needs {lib}, which is not a base-system library")
        elif not any((sysroot / d / lib).exists() for d in ("lib", "usr/lib")):
            errors.append(f"needs {lib}, which the sysroot does not have")
    if re.search(r"\((RPATH|RUNPATH)\)", dynamic):
        errors.append("has an RPATH or RUNPATH")

    version_info = readelf("-V", binary)
    glibc = versions(version_info, "GLIBC")
    gcc = versions(version_info, "GCC")
    if glibc and glibc[-1] > MAX_GLIBC:
        errors.append(f"needs GLIBC_{fmt(glibc[-1])}, newer than {fmt(MAX_GLIBC)}")
    if gcc and gcc[-1] > MAX_GCC:
        errors.append(f"needs GCC_{fmt(gcc[-1])}, newer than {fmt(MAX_GCC)}")

    exported = []
    for line in readelf("--dyn-syms", "-W", binary).splitlines():
        parts = line.split()
        if len(parts) >= 8 and parts[0].endswith(":") and parts[6] != "UND":
            exported.append(parts[7])
    if any(name.split("@")[0] == "getauxval" for name in exported):
        errors.append("exports getauxval (would replace the TV libc's for every library)")

    attrs = readelf("-A", binary)
    cpu = re.search(r"Tag_CPU_arch: (\S+)", attrs)
    fp = re.search(r"Tag_FP_arch: (.+)", attrs)
    simd = re.search(r"Tag_Advanced_SIMD_arch: (.+)", attrs)

    print(f"binary: {binary} ({binary.stat().st_size // 1024} KiB)")
    print(f"format: ELF32 {machine}, flags {flags:#010x} (EABI5, soft-float ABI), loader {interp}")
    print(f"cpu: {cpu.group(1) if cpu else '?'}, fp {fp.group(1).strip() if fp else 'none'}, "
          f"simd {simd.group(1).strip() if simd else 'none'}")
    print(f"needed: {', '.join(needed)}")
    print(f"max versions: GLIBC_{fmt(glibc[-1]) if glibc else '-'}, GCC_{fmt(gcc[-1]) if gcc else '-'}")
    if errors:
        print("FAILED:\n  " + "\n  ".join(errors), file=sys.stderr)
        sys.exit(1)
    print("ok: loadable on webOS with the base system libraries")


if __name__ == "__main__":
    main()
