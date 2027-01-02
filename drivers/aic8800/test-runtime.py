"""Exercise the packaged ARM helper and watcher with fake USB devices."""
import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

stock, root, mock = (Path(arg).resolve() for arg in sys.argv[1:])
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
for i, code in enumerate([0, 4, 4, 4, 7, 5, 6], 1):
    # LD_PRELOAD splits on spaces, including the one in "Pioneer firmware".
    result = subprocess.run([*qemu, "-E", f"LD_PRELOAD=./{mock.name}", helper,
                             f"/dev/bus/usb/00{i}/002"], cwd=mock.parent, stdout=subprocess.PIPE)
    expected = {1: cbw + b"\xf3" + cbw + b"\xf2restored", 7: b"restored"}.get(i, b"")
    if result.returncode != code or result.stdout != expected:
        sys.exit(f"Unexpected usbfs case {i}: {result}")
print("ARMv7 stock glibc: usage, exact CBWs, over-long name strings, wrong VID, malformed descriptor, "
      "wrong class/product/driver and short transfer passed")


def test_watcher(base, parent):
    # Redirect only the test copy. Keep the production script's paths fixed.
    source = script.read_text()
    modular_cfg = "modules=/lib\n" in source
    if modular_cfg:
        source = source.replace("modules=/lib\n", f"modules={base}/lib\n")
    for path in ("/tmp/avh-bypass", "/run/avh-wifi", "/run/avh-wireless",
                 "/var/run/avh-rcv", "/sys/", "/lib/modules/", "/usr/sbin/avh-receiver",
                 "/etc/avh-wireless.json"):
        source = source.replace(path, f"{base}{path}")
    fixture = base / "watch.sh"
    fixture.write_text(source.replace("export PATH", """export PATH
sync() { echo sync >> modules; }
insmod() {
    echo "${1##*/}" >> modules
    name=${1##*/}
    case "$name" in
        usbip-core.ko) name=usbip_core ;;
        vhci-hcd.ko) name=vhci_hcd ;;
    esac
    mkdir "sys/module/${name%.ko}"
}
pidof() { return 1; }
sleep() { echo scanned >> scans; /usr/bin/sleep 0.05; }
"""))
    dev = base / "sys/bus/usb/devices/1-1"
    net = dev.with_name(parent) / "net"
    modules = base / ("lib" if modular_cfg else "lib/modules/3.14.19/extra")
    for directory in (dev, net / "eth0", dev.with_name("1-2:1.0") / "net/wlan1", modules,
                      base / "sys/module", base / "var/run", base / "run",
                      base / "tmp", base / "etc", base / "usr/sbin"):
        directory.mkdir(parents=True)
    for name, value in dict(idVendor="a69c", idProduct="8d81", busnum=1, devnum=2).items():
        (dev / name).write_text(f"{value}\n")
    for name in ("usbip-core.ko", "vhci-hcd.ko"):
        (modules / name).touch()
    if modular_cfg:
        (modules / "cfg80211.ko").touch()
    config = base / "etc/avh-wireless.json"
    config.write_bytes(Path(__file__).with_name(config.name).read_bytes())
    receiver = base / "usr/sbin/avh-receiver"
    receiver.write_text("""#!/bin/sh
echo "$@ $AVH_WPA_SUPPLICANT $AVH_WPA_CLI $AVH_UDHCPD"
# First launch simulates an early exit. Stay alive across the next USB replug.
[ -e failed-once ] || { touch failed-once; exit 1; }
while [ ! -e tmp/avh-bypass ]; do /usr/bin/sleep 0.04; done
""")
    receiver.chmod(0o755)
    bypass = base / "tmp/avh-bypass"
    log = base / "run/avh-wifi.log"
    wireless = base / "run/avh-wireless.log"
    status = base / "run/avh-wireless.status"
    lock = base / "run/avh-wifi.lock"

    def launch():
        subprocess.run([*qemu, stock / "bin/busybox", "sh", fixture],
                       cwd=base, check=True, timeout=3)

    def wait_for(predicate):
        end = time.monotonic() + 5
        while not predicate():
            if time.monotonic() > end:
                sys.exit(f"Watcher timeout: {log.read_text() if log.exists() else 'no log'}")
            time.sleep(0.02)

    bypass.touch()
    launch()
    assert not log.exists() and not lock.exists()
    bypass.unlink()
    (dev / "idVendor").unlink()
    try:
        launch()
        launch()
        wait_for(lambda: (base / "scans").exists())
        assert json.loads(status.read_text())["state"] == "NoWifiDetected"
        assert status.stat().st_mode & 0o777 == 0o600
        # An unrelated stick is reported once per plug-in, not on every scan.
        stick = dev.with_name("1-3")

        def scan_more():
            scans = len((base / "scans").read_text().splitlines())
            wait_for(lambda: len((base / "scans").read_text().splitlines()) >= scans + 3)

        for plugged in (1, 2):
            stick.mkdir()
            (stick / "idProduct").write_text("5581\n")
            (stick / "idVendor").write_text("0781\n")
            scan_more()
            assert log.read_text().count("USB seen 0781:5581") == plugged
            shutil.rmtree(stick)
            scan_more()
        (dev / "idVendor").write_text("a69c\n")
        wait_for(lambda: json.loads(status.read_text())["state"] == "RadioDetected")
        wait_for(lambda: json.loads(status.read_text())["state"] == "DriverUnavailable")
        assert not wireless.exists() and not (base / "sys/module/usbip_core").exists()
        (net / "wlan0").mkdir()
        wait_for(lambda: wireless.exists() and len(wireless.read_text().splitlines()) == 2)
        assert json.loads(status.read_text())["state"] == "ServiceUnavailable"
        assert (base / "var/run/avh-rcv").stat().st_mode & 0o777 == 0o700
        (dev / "devnum").write_text("3\n")
        wait_for(lambda: log.read_text().count("WLAN interface wlan0 present") == 2)
        scans = len((base / "scans").read_text().splitlines())
        wait_for(lambda: len((base / "scans").read_text().splitlines()) >= scans + 2)
    finally:
        bypass.touch()
        wait_for(lambda: not lock.exists())
    assert log.read_text().count("Watching for") == 1
    assert "Bypass active" in log.read_text()
    expected = ["aic_load_fw.ko"]
    if modular_cfg:
        expected.append("cfg80211.ko")
    expected.extend(["aic8800_fdrv.ko", "usbip-core.ko", "vhci-hcd.ko"])
    # The mark must be on flash before each module gets control.
    assert (base / "modules").read_text().splitlines() == [
        line for name in expected for line in ("sync", name)]
    assert wireless.read_text() == (f"pioneer {config} /usr/sbin/wpa_supplicant "
                                    "/usr/sbin/wpa_cli /usr/sbin/udhcpd\n") * 2


# The AIC driver parents wlan0 to the USB device. Others use its interface.
for parent in ("1-1", "1-1:1.0"):
    with tempfile.TemporaryDirectory() as tmp:
        test_watcher(Path(tmp), parent)
print("Stock BusyBox watcher: bypass, delayed WLAN, module order, private directory, "
      "receiver arguments, both netdev parents, helpers, retry and single live process across replug passed")
