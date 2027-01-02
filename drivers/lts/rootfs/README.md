# Linux 6 root filesystem

`stage.sh` turns an extracted 8.11 or linux-dap root into one for 6.18.71. It
replaces `/init` and `/lib/modules` and adds the wireless firmware files. It
compares everything else with the input and stops on any other difference, so
`funcmng`, `rom_update` and the rest stay as they were.

```sh
drivers/lts/rootfs/stage.sh ROOTFS-DIR GUEST/lib NEW-DIR
drivers/lts/rootfs/test.sh NEW-DIR KERNEL-TREE BOARD-REPORT-DIR OUT
```

`GUEST/lib` is the module directory built by [../stage.sh](../stage.sh).
`build.sh linux-6` runs both commands on the stock root.

* [modules.list](modules.list) names the modules. Dependencies are added from
  each file, and `depmod` writes the tables BusyBox `modprobe` reads.
* Only one module tree may exist. Stock programs insert
  `find /lib/modules/ -name FILE`, which must return one path.
* `/lib/modules/3.14.19` is a link to the new tree. `libaapsink.so` and
  `avh-wifi-setup.sh` contain that path, and `find` does not follow it.
* [init](init) keeps the 8.11 driver order. A driver that refuses its device
  is reported and skipped, so `funcmng` still starts.

## Tested

The guest boots the staged image as its real root from emulated NOR. It runs
the new `/init` up to `exec /sbin/init`, then the unchanged `data_mounter.sh`,
`funcmng`'s module commands and the USB power files. The stock image, xz
compressed, is 17,600,512 bytes against 19,841,024 in the package.

* Blank read-only flash: the script falls back to memory, as on 8.11.
* A writable disk of the same size: it formats ext4, and a second run mounts
  it and finds the saved file. This is a loop device, not the NOR driver.

## Not covered

* Stock services do not start in this test. In one manual boot of the stock
  `/sbin/init` on this kernel, `CDP-IC`, `funcmng`, the iAP services and udev
  ran. `funcmng` aborted once and was respawned. The cause is unknown, and the
  same boot was not tried on 3.14.
* `panasonic_udc` and the EHCI ports have no device here. Both need the board.
* `stage.sh` writes a directory. No packager builds a Linux 6 image from it,
  and device nodes and file ownership must come from the packager.
* With read-only NOR and a valid `/data`, BusyBox mounts it read-only and
  settings are not saved. Boot with `gerda_nor.data_writable=1` for that.
