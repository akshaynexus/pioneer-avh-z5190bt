# Gerda GPIO

The 8.11 machine code maps the power latch at `0x9c016070`. Its setup
sets bit 22, requests interrupt ID 122 on a rising edge and passes the
mapped word to the handler. Restart sets the raw value of GPIO 150 to zero.
The original interrupt handler writes the cleared word until power drops.
Linux 6 masks the interrupt immediately and clears the latch once under
the GPIO lock. The board owns line 150 without changing its boot direction.
The physical device tree node stays disabled.

## Register comparison

`registers.rs` runs the original ARM instructions in the verified 8.11
image. The GPIO checks include the probe's callback table, base and line
count, the backup IRQ request and the restart call. Scalar checks cover
offsets 0 through 194 in both directions. The isolated register model
includes the board-owned latch in those checks.

`AVH-GERDA-GPIO-BANKS-PASS` compares one grouped write and read with the
corresponding stock scalar callbacks for five masks and three direction
patterns. It checks the complete access sequence and preservation of
neighbors, including the 29 unused positions in the last word. The grouped
path reads direction once per selected bank. It updates the output word
once per selected bank. The access counts in `registers.log` describe
this test set only. They do not predict wall-clock speed on the receiver.

## Virtual board

The board test uses QEMU SRAM at `0x48003000` and a separate select word
at `0x48003108`. The guest checks the VM's compatible string before using
its GPIO character device.

* `AVH-GERDA-GPIO-IRQ-PASS` exercises the installed kernel handler through
  VExpress SPI 58 (GIC ID 90). A guest-only module pends the interrupt,
  checks the bank and hardware mask, and verifies that a second edge stays
  pending. It observes the SRAM through reads alone. The guest unbinds the
  driver, verifies removal of the IRQ, binds it again and repeats the test.
* `AVH-GERDA-GPIO-CDEV-PASS` verifies the 195 offsets, the board's exclusive
  claim, cleanup after a failed group request and rejection of a per-line
  edge request. The stock GPIO chip provides no per-line interrupt mapping.
* `AVH-GERDA-GPIO-VECTOR-PASS` exercises 64 lines across all seven banks.
  QEMU seeds three high inputs. The test checks mixed directions, active-low
  conversion, partial masks and rejected writes to inputs.
* `AVH-GERDA-GPIO-SMP-PASS` runs two processes pinned to different virtual
  CPUs. Each checks 256 writes and reads on alternate bits of two banks.

The tests cannot establish electrical pin effects, physical interrupt
delivery, power removal, restart behavior on the board or signal timing.
