# Gerda video buffer interface on Linux 6.18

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

All mapping offsets and cookies are guest tokens. The driver limits a region
to 8 MiB and total mapped backing allocations to 32 MiB. These limits are lab
choices. The stock library logs an efuse value of zero after ignoring a failed
query. The driver returns `EOPNOTSUPP` for that request and for IRQ waits.

No hardware registers or physical DMA pages are mapped. Clock state is a
software value. No firmware executes, and there is no interrupt source, codec
engine, hardware reset or suspend/resume implementation. Hardware decoding and
projection video therefore remain untested.
