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
| `0x270954` | Bus speed programming at the board's default rate |
| `0x271648` | Master transaction including address and stop handling |
| `0x271308` | FIFO setup, control and completion |
| `0x270dac` | Interrupt handler for receive, transmit and errors |

The reference substitutes register read and write helpers, division, locking,
timers, interrupt masks and wakeups. Direct register stores are also recorded.
The IRQ routine executes on a separate emulated stack at each simulated wait.
Both ends get a ready FIFO, deterministic incoming bytes, and a synthetic
negative acknowledgment at address `0x55`. No external bus is contacted.

`AVH-I2C-PASS` requires matching transfer results, payloads, and ordered
register accesses. The independent Cortex-A9 guest run matched **1,799
accesses** for clock setup and **36 transactions**. Reads and writes of 1,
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

## Platform and power management

The Linux 6 platform driver requests its interrupt from the platform device
and only unmasks it for an initialized transfer. The interrupt handler masks
the source on completion. Timeout and teardown synchronize the handler before
the client can free its buffer. The VM supplies a synthetic IRQ and register
bank. Hardware register access is never allowed on VExpress.

Each complete pass checks 183 interrupts in `/proc/interrupts` alongside
the stock register trace. The second load discards one interrupt and requires
a timeout, interrupt masking, cleared status and a successful 257-byte retry.
The third load checks the adapter's suspended gate, rejects a transfer with
the driver asleep, and restores the clock setup before repeating the stock
trace. Unbinding the platform driver must remove the adapter and IRQ. A fresh
bind must restore them and pass the trace again.

## Physical port limits

[The Linux 6 device tree](../board/gerda-linux6.dtsi) records the channel as
disabled. The MMIO path uses 32-bit registers in the 128-byte window selected
by the stock register helpers. Its clock check requires the **effective**
25 MHz timing input used in the 8.11 rate calculation at image offset
`0x27099c`. The 100 kHz programming sequence is verified. The physical clock
provider, divider chain, pins and interrupt translation remain unconfirmed.
The stock number 144 alone cannot specify a Linux 6 interrupt.

The driver refuses to start without an enabled matching device, a verified
resource window, timing clock and level-triggered IRQ. The lab leaves the
unverified clock and interrupt properties out of the board tree. Physical
startup, sleep, timeouts, external clients, bus recovery and private rate
ioctls have no bench results. The virtual register fixture contains no
accessory certificate or phone credentials.
