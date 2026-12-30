# Gerda video buffers and interrupts on Linux 6.18

The VExpress lab loads `vpu.ko vm=1` and calls the original ARM
`libvpu.so.0.0.0` against `/dev/vpu` with the receiver's glibc and OpenMAX
library. The 8.11 driver and library digests are checked before building the test.

The ARM guest produced `AVH-VPU-PASS` for these operations.

* Initialize VDI with a 131252-byte shared instance pool, a 16384-byte
  register shadow and a 2552064-byte common buffer. Open and close four
  contexts and verify each count through the original library.
* Allocate and map two private buffers of 8193 and 4096 bytes. Check distinct
  byte patterns, shared common buffer visibility and private buffer ownership.
  Existing mappings retain their pages after a token is freed. New mappings
  of that token fail.
* Reject a short firmware record, then call `vdi_set_bit_firmware_to_pm` with
  512 synthetic words. The kernel stages a 1036-byte power management record
  for core zero in guest RAM. The test checks the recorded length and verifies
  cleanup on the last close.
* Exercise the VDI clock switch and its shared readback. Check the shadow
  clock mask, reject a bad pointer and confirm the stock reset request returns
  success without changing register state.

## Interrupt path

The ARM guest also produced `AVH-VPU-IRQ-PASS`. The module allocates a virtual
IRQ descriptor and registers a handler with Linux. Only the VExpress guest
can load this module. A privileged test writes `1` to
`/sys/class/misc/vpu/vm_irq` to dispatch the IRQ. This does not create a
codec result. The test supplies its own status and reason words in RAM.

The test exercises an interrupt before a firmware record is staged, an
inactive status word, an active status word, SIGIO delivery, two events
coalescing, immediate and timed waits, and cleanup on final close. A child
process dispatches an IRQ while the parent calls the factory
`VPU_WaitInterrupt`. The wrapper reads back the supplied reason, acknowledges
it, and `VPU_ClearInterrupt` clears the reason.

The following offsets are from the 8.11 binaries pinned in
[build-test.sh](build-test.sh). Module addresses are section relative.
Library addresses are Thumb instruction addresses.

| Stock location | Observed behavior used by the port |
| --- | --- |
| `vpu.ko` `.text+0x704` | A staged core with nonzero status at +0x10 gets 1 at +0x0c. Notify async readers, set the shared event flag and wake the wait queue. |
| `.text+0x1910`, `+0x1e00` and `+0x1f1c` | Request 0x5602 takes milliseconds by value. The interruptible wait returns −ETIME on timeout and −ERESTARTSYS on interruption. A successful wait consumes the flag. |
| `.text+0x1984` and `+0x1d74` | Request 0x5603 takes a pointer to a 32-bit value. Set or clear bits 0x180 in the clock word at bank offset 0x1010. |
| `.text+0x1468` → `+0x14e0` | Request 0x5604 is a no-op in this build. |
| `libvpu.so.0.0.0` `0x17008`, `0x3d50`, `0x3da0` | VDI passes the timeout to ioctl. The higher-level wrapper reads +0x174 and writes 1 to +0x0c on success. Clear writes 0 at +0x174. |

## Hardware boundary

All mapping offsets and cookies are guest tokens. The driver limits a region
to 8 MiB and total mapped backing allocations to 32 MiB. These limits are lab
choices. The stock library logs an efuse value of zero after ignoring a failed
query. The driver returns `EOPNOTSUPP` for that request.

The stock module hard-codes a 16 KiB register bank at `0x9c170000`, a clock
bank at `0x9c010000`, Linux IRQ 233, and 3 MiB of video memory starting at
`0xa539dc00` (`.data+0`, `.data+0x90`, and `.init.text+0x50`,
`+0x90`, `+0x1dc`). The stock Gerda DT supplies no VPU node. The IRQ number
alone does not establish a 6.18 interrupt mapping. The video pool begins
inside a page, so page ownership and DMA coherency need board evidence.
None of these addresses are mapped in the guest. The clock word is a software
shadow. No firmware runs and no video frames are decoded by this module.
