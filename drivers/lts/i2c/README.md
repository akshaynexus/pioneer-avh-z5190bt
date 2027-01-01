# Gerda MN I²C adapter

The stock 8.11 kernel lists `i2c-mn` as built in. Its board data at image
offset `0x5b7c48` points to a platform device for channel 3. The device refers
to a resource record at `0x5ccce0` with base `0x9c059100`, interrupt 144 and
rate field 10. The probe passes that field to the speed routine as 100 kHz.
These resources come from platform data, so searching the DTB alone misses
the adapter.

The ARM Linux 6.18 lab registers one adapter named `MN I2C Adapter(ch3)`.
The platform driver claims adapter 3, matching the path used by the 8.11
wired accessory helper. A collision fails registration. The test checks
the device name, parent, numbered node and VM mode before using `I2C_FUNCS` and `I2C_RDWR`. The root-only `mn_trace` attribute reports
the most recent register sequence. Each line encodes write/read in bit 31,
byte offset in bits 16–30, and the value in bits 0–15. The trace is capped at
384 operations, above the longest case in the test.

## Comparison with 8.11

The parent build calls `build.sh GUEST-ROOT KERNEL-TREE STOCK-ROOT AVH`.
It pins the original package, verifies the built-in module list and executes
these stock ARM image paths in Unicorn.

| Image offset | Operation |
| --- | --- |
| `0x27089c` | FIFO reset and ready polling |
| `0x270954` | Bus speed programming from 50 to 400 kHz |
| `0x270b50` | Private command dispatch and divider readback |
| `0x271648` | Master transaction including address and stop handling |
| `0x271308` | FIFO setup, control and completion |
| `0x270dac` | Interrupt handler for receive, transmit and errors |
| `0x271960` | Inactivity timer callback and progress check |

The reference substitutes register read and write helpers, division, locking,
timer scheduling, interrupt masks and wakeups. Direct register stores are also recorded.
The IRQ routine executes on a separate emulated stack at each simulated wait.
Both ends get a ready FIFO, deterministic incoming bytes, and a synthetic
negative acknowledgment at address `0x55`. No external bus is contacted.

`AVH-I2C-PASS` requires matching transfer results, payloads, and ordered
register accesses. The independent Cortex-A9 guest run matched **2,053
accesses** for clock setup and **44 transactions**. Reads and writes of 1,
2, 7, 8, 9, 16, 17 and 32 bytes cover FIFO boundaries. The other tests cover
write then read, consecutive writes, a write continuation without START,
empty messages, repeated one-byte reads and failures in a later message.
The 8.11 transfer routine skips empty payloads. At `0x27152c` it sets the
read-mode register for a one-byte read after a repeated START.

The comparison covers `I2C_M_NO_RD_ACK`, `I2C_M_REV_DIR_ADDR` and
`I2C_M_IGNORE_NAK`. The reverse-address test models a slave that accepts an
inverted direction bit and still exchanges the requested payload. Both sides
record the address actually written. The stock handler still rejects a
latched error flag of `0x402` even with `I2C_M_IGNORE_NAK`. The adapter
continues to advertise the stock `I2C_FUNC_I2C` capability mask.

### Readiness and interrupt recovery

At `0x27166c..0x27170c` the stock master waits for status bit 12 to
clear, waits for the bus to become idle and, if needed, resets the FIFO
with value 6 and waits for the ready bits. Each stage has a 65,536-read
limit with a scheduling point after each unsuccessful read. The Linux
driver uses the same bounds and returns `-EAGAIN` on exhaustion.

At `0x270de0` an interrupt without an IFCT event leaves the transfer
pending. At `0x270f60` the receive continuation uses the event bits
even if BUSY has dropped since the address phase. Tests include both
conditions, a late write NACK and an address status failure with and
without `I2C_M_IGNORE_NAK`. Only the VM register fixture assigns these
conditions to synthetic addresses `0x32` through `0x39`.

The 8.11 timer compares the FIFO position against the previous sample.
The ARM reference executes the callback after one byte and again without
progress. The first expiration rearms the timer and the second reports
`-ETIMEDOUT`. Linux samples the IRQ's published position at each
expiration. A spurious IRQ alone cannot extend the wait.

## Channel controls

The [private i2c-dev patch](mn-control.patch) dispatches the three 8.11
requests only when an adapter supplies the MN callback. The adapter locks
the bus across each operation and preserves the selected rate over resume.

| Request | Argument |
| --- | --- |
| `0x730` | Pointer to two 16-bit values for the delay in microseconds and the number of reset attempts |
| `0x731` | Nonzero scalar in 10 kHz units, clamped to 5 through 40 |
| `0x732` | Pointer to a 32-bit result in the same units, calculated from the programmed divider |

`AVH-I2C-CONTROL-PASS` checks 89 calls and 303 ordered register accesses
against the 8.11 ARM routines. The guest also checks invalid user pointers
and null arguments. The port rejects a total requested reset delay over
100 ms and treats a zero divider as an I/O error.

## Platform and power management

The Linux 6 platform driver requests its interrupt from the platform device
and only unmasks it for an initialized transfer. The interrupt handler masks
the source on completion. Timeout and teardown synchronize the handler before
the client can free its buffer. The VM supplies a synthetic IRQ and register
bank. Hardware register access is never allowed on VExpress.

Each complete pass checks 204 interrupts in `/proc/interrupts` alongside
the stock register trace. The second load discards one interrupt and requires
a timeout, interrupt masking, cleared status and a successful 257-byte retry.
The guest uses the standard `I2C_TIMEOUT` ioctl to select 100 ms during
the fixture checks and restores the one-second default afterwards.
`AVH-I2C-TIMER-PASS` checks a stall after one byte, an unchanged user
buffer on error and a successful transfer across a timer renewal.
`AVH-I2C-IO-PASS` additionally selects slaves with `I2C_SLAVE` and uses
ordinary `read` and `write` calls. A permanently busy bus issues no START,
a rejected address returns `-EREMOTEIO`, and a subsequent write and
read on the same file deliver the expected byte and IRQ counts.

The third load checks the adapter's suspended gate, rejects a transfer with
the driver asleep, and restores the clock setup before repeating the stock
trace. Unbinding the platform driver must remove the adapter and IRQ. A fresh
bind must restore them and pass the trace again.

## Physical port limits

[The Linux 6 device tree](../board/gerda-linux6.dtsi) records the channel as
disabled. The MMIO path uses 32-bit registers in the 128-byte window selected
by the stock register helpers. Its clock check requires the **effective**
25 MHz timing input used in the 8.11 rate calculation at image offset
`0x27099c`. Both GIC translators map SPI 112 to hardware
interrupt 144. Actual timing, the physical clock provider, divider chain
and pins still need verification.

The driver requires an enabled matching device, the expected resource
window, timing clock and level-triggered interrupt. The derived tree omits
the clock provider. The virtual register fixture contains no accessory
certificate or phone credentials. No external client or physical bus has
been tested.
