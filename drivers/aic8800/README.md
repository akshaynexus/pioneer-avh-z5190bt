# Pioneer AIC 88M80 USB overlay

This directory builds the two ARMv7 modules and a rootfs overlay for stock
CVJ2791-G 8.11. It does not install anything, activate a boot hook, modify
the AVH, or flash a receiver.

For the complete controller and Linux build, see the [unit checklist](../../docs/UNIT-TEST.md). The native packager rebuilds the receiver and its helpers, checks the generated driver manifest and verifies executable permissions and file contents. `AVH_WITHOUT_WIFI=1` explicitly disables the wireless portion.

## Build and verify

Run `./drivers/aic8800/build.sh` from the repository root on x86-64 Linux.
It uses the three archives checked by `drivers/SHA256SUMS`, the recovered
`unit-abi.config` and `unit-abi.patch`, and the original AVH. Host tools include
GNU make, gcc, GMP development files, git, Python 3, liblzo2, GNU binutils,
tar, xz, unsquashfs and qemu-arm. Put these on PATH. Optional mksquashfs
measures the standalone overlay. With cpio, gzip, qemu-system-arm and the
existing VExpress zImage and DTB, the build also tests insertion in a guest.

The driver and matching firmware come from
[shenmintao/aic8800d80 at 0653fa1](https://github.com/shenmintao/aic8800d80/tree/0653fa1324d42681bc3cfdc5aaf649c01f229f53).
For an offline build set `AIC_SOURCE` to the absolute path of a git repository
containing that commit. The build uses a temporary checkout. Keep the scripts,
patch, manifest, tests and this document tracked. Keep generated `out/`
ignored, including vendor blobs. Check redistribution rights for those blobs
and supply corresponding GPL source before distributing a firmware build.

* `out/rootfs/` contains only the files to merge, also archived with numeric
  root ownership in `out/aic8800.tar.xz`. Preserve existing directory attributes
  when merging into Part 1. Do not add the archive or audit files to the image.
* `out/verification.txt` records the ABI and guest checks and sizes in bytes.
  Per-file XZ-6, a solid tar.xz and the 128 KiB block SquashFS compress differently.
  Confirm final free space by repacking the combined image.
* `out/symbols.csv` identifies each import and its provider. For kernel exports
  it includes the address read from the AVH. Run
  `(cd drivers/aic8800/out && sha256sum -c SHA256SUMS)` to recheck the package.

The stock kernel has neither IKCONFIG nor modversions, so `insmod` accepts a
module whose structure offsets are wrong. `unit-abi.config` and
`unit-abi.patch` reproduce the receiver's layouts, `NR_CPUS` (4) and `HZ` (250).
`unit_abi.c` checks them against values read from stock kernel code and stops
the build on any difference. `drivers/reference/` modules use another layout and are only for
the lab guest. Never stage them on the receiver.

`schedule_work()` compiles `NR_CPUS` into the module. A module built for 8 CPUs
loads, then crashes the receiver in the first USB completion. `verify.py` reads
the number from stock kernel code and checks each workqueue call in the built
modules.

## Integration

After sysfs, devtmpfs, writable /tmp and /var/run are available and the
bypass decision has been made, invoke `/usr/sbin/avh-wifi-setup.sh` once from the existing
startup path. It returns immediately. A single background watcher polls every
two seconds for one adapter. See `/run/avh-wifi.log` and kernel messages.
The stock /run points to /tmp. Creating `/tmp/avh-bypass` prevents startup
or stops subsequent watcher actions. It leaves loaded modules and running
processes alone. Set bypass before starting Bluetooth to skip both preloads.

1. For `1111:1111` the watcher requires manufacturer `AIC` and product
   `88M80`. The helper rechecks both strings and IDs on the open usbfs file,
   requires a single bulk-only storage interface and discovers its endpoints.
   It can claim an unbound interface or detach only usb-storage on that exact
   interface. The two 31-byte CBWs match the sequence in `receiver/RADIO.md`.
   It drains status replies and attempts to reattach a previously bound driver
   if the device remains. Exit codes 2–6 indicate usage, open, identity,
   ownership/claim or bulk write failure respectively. Replug to retry.
2. On `a69c:8d80` the watcher inserts `aic_load_fw.ko`. On `a69c:8d81` it
   ensures the loader is present first, then inserts `aic8800_fdrv.ko`.
   The modules bind only their respective vendor interfaces (ff/ff/ff).
   The watcher does not reset the USB bus, change roles, unload modules,
   alter gadget configuration, or configure IP or routing.
3. Only a `wlan*` interface under the operational adapter's own USB interface
   triggers receiver startup. Keep it down for the receiver's nl80211 checks.
   The watcher loads the optional USB/IP core followed by VHCI, creates
   `/var/run/avh-rcv` with mode 0700 and keeps one receiver in
   `pioneer` mode across replug. An early exit causes a delayed retry.
   The receiver locks this directory before reclaiming a stale SPP socket.
   Check `/run/avh-wireless.log` and
   `/run/avh-wireless.status`. The watcher never opens a physical phone port.

### Part 1 runtime files

Merge the generated overlay and stage the following files separately, owned
by root. Rebuild the overlay after changing the watcher, or install the
current `avh-wifi-setup.sh` at `/usr/sbin/avh-wifi-setup.sh` with mode 0755.
The standalone driver build does not package the receiver or its settings.

| Source | Destination | Mode |
| --- | --- | --- |
| Fresh ARMv7 musl build of `avh-receiver` | `/usr/sbin/avh-receiver` | 0755 |
| `linux-dap/build/arm/libavh_bt_spp.so` | `/usr/lib/avh/libavh_bt_spp.so` | 0755 |
| `linux-dap/build/arm/libavh_aap_bus.so` | `/usr/lib/avh/libavh_aap_bus.so` | 0755 |
| `linux-dap/build/arm/libavh_airplay_iface.so` | `/usr/lib/avh/libavh_airplay_iface.so` | 0755 |
| `out/airplay-info-armv7` | `/usr/sbin/airplay-info` | 0755 |
| `out/airplay-server-armv7` | `/usr/sbin/airplay-server` | 0755 |
| `out/avh-wired-mfi-armv7` | `/usr/sbin/avh-wired-mfi` | 0700 |
| `linux-dap/build/arm/libavh_accessory.so` | `/usr/lib/avh/libavh_accessory.so` | 0755 |
| `linux-dap/build/arm/wrap/AVModule_iAP` | `/usr/bin/AVModule_iAP` | 0755 |
| `out/rootfs/lib/modules/3.14.19/extra/usbip-core.ko` | `/lib/modules/3.14.19/extra/usbip-core.ko` | 0644 |
| `out/rootfs/lib/modules/3.14.19/extra/vhci-hcd.ko` | `/lib/modules/3.14.19/extra/vhci-hcd.ko` | 0644 |
| `drivers/aic8800/avh-wireless.json` | `/etc/avh-wireless.json` | 0644 |

The Linux packager derives the SPP profile mask from the validated settings.
For a manual dual-profile library build use `AVH_SPP_PROFILES=3`.
Rebuild the DAP wrappers too. The Bluetooth wrapper appends the SPP library
when installed. The receiver checks the executable inode at either the stock
location or `/usr/lib/avh/real/bluetooth`. Validate the exact binary being
staged with `qemu-arm -cpu cortex-a9 out/receiver-armv7 validate drivers/aic8800/avh-wireless.json`
after copying the fresh build there. The packaged `aic8800d80` transport
checks that the netdev belongs to the operational `a69c:8d81` USB device.
It leaves unrelated adapters alone, including after unplug.

The default configures Android Auto and experimental CarPlay. The receiver waits for an authorized
SPP event before starting a channel 36 WPA2 AP and DHCP. Stock 8.11 provides
`/usr/sbin/wpa_supplicant`, `/usr/sbin/wpa_cli` and the BusyBox symlink
`/usr/sbin/udhcpd`. AP startup requires an unused USB PHY that permits channel
36 and disabled IPv4 forwarding. AOA attaches only after phone negotiation
on a free virtual port. The stock manager accepts USB buses 1 and 2.
For higher VHCI bus numbers the receiver requires the bus adapter to be
mapped as executable in the running, relocated AAP manager.

The native Bluetooth adapter listens for the matching stock stack's
registration callbacks and checks link security before passing events to
the receiver. This differs from the generic VM integration in
`receiver/platform/avh-spp.h`. USB detection does not redirect wired
CarPlay to Wi-Fi. The [wired identity profile](../../docs/WIRELESS.md#reuse-wired-carplay-on-cvj2791-g-811)
uses the public iAP accessory fields and original 8.11 authentication library.
The packager preserves and verifies the original AVModule_iAP under
`/usr/lib/avh/real/`. Omitting the CarPlay profile leaves AVModule_iAP in place.
Successful authentication and projection require physical validation.

Run `make -C linux-dap wireless-test` for the isolated Bluetooth, USB and
interface fixtures. To run the same cases in QEMU with the extracted stock
glibc, use `make -C linux-dap wireless-arm-test ARM_SYSROOT=/absolute/path/to/stock-rootfs`.
Once the ARM artifacts and driver overlay are built,
`cargo run --release --locked -p pioneer -- native-linux-check` repacks
and reads back the Linux filesystem without exporting a firmware image.
These checks cover packaging and simulated events. Actual radio operation
and phone projection require a connected head unit.

## Firmware selection and verification limits

The normal non-IPC branch in upstream `aic_load_fw/aic_compat_8800d80.c`
uses the U02 patch table, ADID and patch. Its table names one extension,
index zero. The loader picks the H or ordinary U02 FMAC image based on
`IS_CHIP_ID_H()`. Both are staged because the USB IDs do not establish the
silicon revision. The WLAN driver reads `aic_userconfig_8800d80.txt`.
The exact set is in `firmware.list` under `/lib/firmware/aic8800D80/`.
Upstream does not supply the separate U01 family in this directory.
RF test, IPC, BLE scan, U04-specific and other device files are excluded.

The patch adapts 3.14 scalar access, acquire/release operand widths, time,
cipher declarations and regulatory APIs. It removes unused PCI objects and
registration, keeps the 5 GHz build flag consistent and narrows USB matching.
Kbuild uses modules_prepare, so its missing kernel Module.symvers warning is
expected. The independent verifier checks all imports against the decoded
stock kernel and the loader exports, the exact stock vermagic including its
trailing space, and init/exit relocations in the module descriptor.

The qemu-arm tests run the shipping ELF with Pioneer's loader and libc and
interpose fake usbfs calls. Stock BusyBox also runs the watcher against a
temporary USB tree with mock module insertion and receiver launch, including
delayed WLAN detection, bypass and replug. The VExpress test uses simulated enumeration,
a stub switch command and real guest insmod with stock BusyBox. Neither test
proves other vendor kernel structure layouts, the actual silicon revision,
firmware acceptance, USB host power, wired projection coexistence or RF
behavior. Bench-test those on the receiver, including authorized phone
pairing, actual AP status, projection handoff and wired session arbitration.
