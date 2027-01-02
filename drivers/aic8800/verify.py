#!/usr/bin/env python3
"""Audit the exact staged objects against the stock AVH, without a reference symvers."""
import csv
import ctypes as ct
import hashlib
import re
import struct
import subprocess
import sys
import zlib
from pathlib import Path

AVH = Path(__file__).resolve().parents[2] / "firmware/CVJ2791-G.avh"
MAGIC = b"3.14.19 SMP mod_unload ARMv7 p2v8 "


def check(ok, message):
    if not ok:
        raise SystemExit(message)


def stock_exports():
    data = AVH.read_bytes()
    check(hashlib.sha256(data).hexdigest() ==
          "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269", "Wrong AVH")
    # Stock 8.11 offsets, kernel hash and ARM absolute symbol pairs from src/inspect.rs.
    pos = 0x1f04614
    check(data[pos:pos + 9] == b"\x89LZO\0\r\n\x1a\n", "Missing LZO header")
    pos += 38
    decompress = ct.CDLL("liblzo2.so.2").lzo1x_decompress_safe
    decompress.argtypes = [ct.c_char_p, ct.c_size_t, ct.c_void_p, ct.POINTER(ct.c_size_t), ct.c_void_p]
    kernel = bytearray()
    while struct.unpack_from(">I", data, pos)[0]:
        size, packed, checksum = struct.unpack_from(">III", data, pos)
        pos += 12
        check(0 < packed <= size <= 262144, "Bad LZO block")
        block = data[pos:pos + packed]
        pos += packed
        if packed < size:
            out = ct.create_string_buffer(size)
            count = ct.c_size_t(size)
            check(decompress(block, packed, out, ct.byref(count), None) == 0 and
                  count.value == size, "LZO decode failed")
            block = out.raw
        check(zlib.adler32(block) == checksum, "Bad block checksum")
        kernel.extend(block)
    check(hashlib.sha256(kernel).hexdigest() ==
          "6d860716b2c902fb57602b41706d247da892de866803eb72eddf9298fc4b3fc2", "Wrong kernel")
    exports = {}
    for addr, ptr in struct.iter_unpack("<II", kernel[0x546d48:0x551b18]):
        off = ptr - 0xc0008000
        check(0x551b18 <= off < len(kernel), "Invalid name pointer")
        name = kernel[off:kernel.index(0, off)].decode("ascii")
        check(re.fullmatch(r"[!-~]+", name) and addr and name not in exports, "Bad export")
        exports[name] = addr
    check(len(exports) == 5562, "Unexpected export count")
    # usb_queue_reset_device() is schedule_work() and nothing else, so its
    # "mov r0, #N" is the receiver's WORK_CPU_UNBOUND (NR_CPUS).
    code = struct.unpack_from("<8I", kernel, exports["usb_queue_reset_device"] - 0xc0008000)
    unbound = [word & 0xff for word in code if word & 0xffffff00 == 0xe3a00000]
    check(len(unbound) == 1, "Cannot read the stock WORK_CPU_UNBOUND")
    print(f"Stock kernel {len(kernel)} bytes, {len(exports)} exports, WORK_CPU_UNBOUND={unbound[0]}")
    return exports, unbound[0]


def output(*args):
    return subprocess.check_output(args, text=True)


def descriptor(path):
    elf = path.read_bytes()
    check(elf[:6] == b"\x7fELF\x01\x01" and elf[16:20] == b"\x01\x00\x28\x00", "Expected ARM ELF32 LE REL")
    tags = [s[9:] for s in elf.split(b"\0") if s.startswith(b"vermagic=")]
    check(tags == [MAGIC], f"{path}: incorrect vermagic {tags}")
    sections = output("readelf", "-SW", path)
    size = re.search(r"\] \.gnu\.linkonce\.this_module\s+PROGBITS\s+\w+\s+\w+\s+(\w+)", sections)
    rel = output("readelf", "-rW", path).split("'.rel.gnu.linkonce.this_module'")[1].split("\n\n")[0]
    offsets = {name: int(off, 16) for off, name in re.findall(
        r"^(\w+)\s+\w+\s+R_ARM_ABS32\s+\w+\s+(\w+)", rel, re.M)}
    layout = int(size[1], 16), offsets.get("init_module"), offsets.get("cleanup_module")
    check(layout == (376, 216, 368), f"{path}: wrong descriptor {layout}")
    print(f"{path.name} vermagic={MAGIC.decode()!r} size/init/exit={layout}")


def queue_cpus(path, unbound):
    """Every inlined schedule_work() must pass the CPU number the stock kernel tests for."""
    elf = path.read_bytes()
    sections = re.findall(r"^  \[ *\d+\] (\S+)\s+PROGBITS\s+\w+ (\w+) ", output("readelf", "-SW", path), re.M)
    start = {name: int(off, 16) for name, off in sections}
    calls = 0
    for part in output("readelf", "-rW", path).split("Relocation section '.rel")[1:]:
        section = part.split("'")[0]
        for off, kind in re.findall(
                r"^(\w+)\s+\w+\s+(R_ARM_\w+)\s+\w+\s+(?:queue_work_on|queue_delayed_work_on|mod_delayed_work_on)$",
                part, re.M):
            check(kind in ("R_ARM_CALL", "R_ARM_JUMP24"), f"{path.name}: {kind} to a workqueue call")
            at = int(off, 16)
            code = struct.unpack_from(f"<{min(at // 4, 24)}I", elf, start[section] + at - min(at // 4, 24) * 4)
            cpu = next((word & 0xfff for word in reversed(code) if word & 0xfffff000 == 0xe3a00000), None)
            check(cpu == unbound, f"{path.name}: {section}+{at:#x} queues work on CPU {cpu}, "
                                  f"the receiver expects {unbound}")
            calls += 1
    return calls


def audit(vpu, modules, report):
    exports, unbound = stock_exports()
    calls = 0
    descriptor(vpu)
    report.writerow(["module", "symbol", "source", "kernel_address"])
    firmware = modules.parents[2] / "firmware/aic8800D80"
    files = set(Path(__file__).with_name("firmware.list").read_text().splitlines())
    check({f.name for f in firmware.iterdir()} == files, "Wrong firmware set")
    # The first patch info record has six 8-byte pairs. Pair 5 specifies
    # one extension, and pair 6 selects its file suffix (index 0).
    table = (firmware / "fw_patch_table_8800d80_u02.bin").read_bytes()
    check(table.startswith(b"AICBT_PT_TAG") and struct.unpack_from("<II", table, 0x20) == (0, 6)
          and struct.unpack_from("<II", table, 0x4c) == (1, 0), "Unexpected extension table")
    loader = set()
    imports = set()
    missing = set()
    for module, pid in [("aic_load_fw", "8D80"), ("aic8800_fdrv", "8D81")]:
        path = modules / (module + ".ko")
        descriptor(path)
        calls += queue_cpus(path, unbound)
        info = path.read_bytes().split(b"\0")
        check([s for s in info if s.startswith(b"alias=")] ==
              [f"alias=usb:vA69Cp{pid}d*dc*dsc*dp*icFFiscFFipFFin*".encode()], "Wrong USB alias")
        check(b"license=GPL" in info and (b"depends=aic_load_fw" if loader else b"depends=") in info,
              "Wrong module license or dependency")
        check({s for s in info if s.startswith(b"firmware=")} ==
              {f"firmware=aic8800D80/{name}".encode() for name in files}, "Firmware metadata mismatch")
        undefined = {line.split()[1] for line in output("nm", "-u", path).splitlines()}
        check(undefined and "request_firmware" in undefined, "Missing imports or firmware_class")
        other = undefined - exports.keys()
        absent = other - loader
        print(f"{module}: {len(undefined)} imports, {len(undefined)-len(other)} kernel, "
              f"{len(other & loader)} loader, {len(absent)} missing", *sorted(absent))
        imports |= undefined
        missing |= absent
        for name in sorted(undefined):
            if name in exports:
                report.writerow([module, name, "kernel", f"{exports[name]:#010x}"])
            else:
                report.writerow([module, name, "aic_load_fw" if name in loader else "missing", ""])
        if module == "aic_load_fw":
            loader = set(re.findall(r"^\w+ [Rr] __ksymtab_(\w+)$",
                                    output("nm", "--defined-only", path), re.M))
            check(loader and not loader.intersection(exports), "Missing or duplicate loader exports")
    # Virtual USB host for wireless projection, built from the same tree.
    core = set()
    for module in ("usbip-core", "vhci-hcd"):
        path = modules / (module + ".ko")
        descriptor(path)
        calls += queue_cpus(path, unbound)
        undefined = {line.split()[1] for line in output("nm", "-u", path).splitlines()}
        other = undefined - exports.keys()
        absent = other - core
        print(f"{module}: {len(undefined)} imports, {len(absent)} missing", *sorted(absent))
        missing |= absent
        imports |= undefined
        for name in sorted(undefined):
            source = "kernel" if name in exports else "usbip-core" if name in core else "missing"
            report.writerow([module, name, source, f"{exports[name]:#010x}" if name in exports else ""])
        core |= set(re.findall(r"^\w+ [Rr] __ksymtab_(\w+)$", output("nm", "--defined-only", path), re.M))
    check(not missing, "Unresolved names")
    check(calls, "No workqueue calls found")
    print(f"{calls} workqueue calls pass CPU {unbound}")
    print(f"{len(imports)} unique imports resolved, 0 missing")


if __name__ == "__main__":
    with open(sys.argv[3], "w", newline="") as report:
        audit(Path(sys.argv[1]), Path(sys.argv[2]), csv.writer(report, lineterminator="\n"))
