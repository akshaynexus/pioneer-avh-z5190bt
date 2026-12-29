"""Run the packaged ELF with the stock dynamic linker and a fake usbfs."""
import subprocess
import sys
from pathlib import Path

stock, root, mock = map(Path, sys.argv[1:])
helper = root / "usr/sbin/aic-modeswitch"
script = root / "usr/sbin/avh-wifi-setup.sh"
headers = subprocess.check_output(["readelf", "-hAlW", helper], text=True)
for marker in ("hard-float ABI", "Tag_CPU_arch: v7", "Tag_ABI_VFP_args: VFP registers",
               "Requesting program interpreter: /lib/ld-linux-armhf.so.3"):
    if marker not in headers:
        sys.exit(f"Bad helper ABI, missing {marker}")
qemu = ["qemu-arm", "-cpu", "cortex-a9", "-L", stock, "-E", "LD_LIBRARY_PATH=/lib"]
subprocess.run([*qemu, stock / "bin/busybox", "sh", "-n", script], check=True)
if subprocess.run([*qemu, helper]).returncode != 2:
    sys.exit("Expected usage error")
cbw = bytes.fromhex("555342438765432100000000000010fd0000000000000000000000000000")
for i, code in enumerate([0, 4, 4, 4, 4, 5, 6], 1):
    result = subprocess.run([*qemu, "-E", f"LD_PRELOAD={mock}", helper,
                             f"/dev/bus/usb/00{i}/002"], stdout=subprocess.PIPE)
    expected = {1: cbw + b"\xf3" + cbw + b"\xf2restored", 7: b"restored"}.get(i, b"")
    if result.returncode != code or result.stdout != expected:
        sys.exit(f"Unexpected usbfs case {i}: {result}")
print("ARMv7 stock glibc: usage, exact CBWs, wrong VID, malformed descriptor, "
      "wrong class/product/driver and short transfer passed")
