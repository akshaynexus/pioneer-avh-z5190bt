# Gerda NOR verification

The normal Linux 6 boot exposes a read-only 64 MiB MTD ROM. The driver
checks all four resources, the seven partitions and the SquashFS magic
before registration. It leaves the command registers unmapped and lets
readers copy from the fixed aperture concurrently. The existing writable
option requires the physical Gerda board binding. VExpress rejects it.
`gerda_nor.data_writable=1` is narrower: program and erase work from
`0x2010000` up, and return `-EROFS` for the kernel and rootfs partitions. The
comparison runs both modes at the edges of all five writable partitions and
checks that a refused request never reaches the controller.

## Stock observations

Offsets are relative to the decompressed 8.11 kernel Image. The original
probe reads the chip ID at `0x240f58..0x241144`. The pinned chip reports
`0xc2201a`, and a multiplier of one matches the 64 MiB aperture. When both
erase opcodes already match, the branch at `0x240f4c` skips the address-mode
write. Either changed opcode requires one write to latch the settings.

The read callback starts at `0x240a34`. Programming uses the padded
eight-byte routine at `0x2406e4` and the aligned burst loop at `0x2407fc`.
Both wait for the program register to clear and then for the controller
status low nibble to clear. Sector and chip erase at `0x241460` each wait
on their own command register. The stock routines issue write-disable
after completion.

## Linux 6 behavior on failure

The first eight identification and program polls are immediate. A busy
controller then gets a sleepable poll with a one-second deadline per wait.
This is a port limit. Erase keeps the original delays and a separate
bounded wait. A stalled operation returns `-ETIMEDOUT`. Only completed
program units count towards `retlen`. Sector erase reports the failed
sector through `fail_addr`. A chip-wide failure leaves the address unknown.

Under the same device mutex, subsequent I/O checks whether the earlier
command has completed. While it is busy, callers get `-EBUSY` without
touching the aperture or sending commands. Once idle, the driver sends
write-disable exactly once before accepting new I/O. It never resubmits
an interrupted operation automatically. The header words are sampled
before MTD registration can expose writers and published only on success.

## Test scope

[The board checker](check.sh) runs [the ARM comparison](nor-reference.rs)
against the original image and the compiled Linux 6 object. It supplies
the device tree properties and platform resources, captures the MTD
registered by each probe and invokes the read, write and erase callbacks.
The model checks the four erase-opcode combinations, all four header flag
pairs, 32 guarded reads, 196 program traces and 16 erase traces. It also
injects stuck ID, program, status, sector and chip operations, checks
partial progress and retries after recovery. A synthetic clock advances
the timeout path. QEMU separately boots a read-only copy of the packaged
SquashFS and checks the partition boundaries.

These checks never access a physical flash device. Actual electrical
timing, data retention, post-program aperture coherency and power-loss
recovery remain unverified.
