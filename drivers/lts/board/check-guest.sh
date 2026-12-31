#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-only
# Sourced by each isolated Gerda PID 1 before loading the test drivers.
# QEMU's only online logical processor must correspond to MPIDR 1.
busybox grep -q 'panasonic,gerdac-hwe' /proc/device-tree/compatible
busybox grep -q 'Gerda-C boot test on VExpress' /proc/device-tree/model
busybox grep -Eq '^Hardware[[:space:]]*: Panasonic GERDA-C [(]Device Tree[)]$' /proc/cpuinfo
busybox grep -qx 0 /sys/devices/system/cpu/online
[ /sys/devices/system/cpu/cpu0/of_node -ef /proc/device-tree/cpus/cpu@1 ]
[ ! -e /proc/device-tree/cpus/cpu@0 ]
[ "$(busybox grep ' : System RAM$' /proc/iomem)" = '60000000-69bfffff : System RAM' ]
[ -b /dev/mtdblock1 ]
[ "$(busybox cat /sys/class/mtd/mtd1/name)" = rootfs ]
