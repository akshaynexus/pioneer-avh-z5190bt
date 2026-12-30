# Gerda MN I²C adapter

The stock 8.11 kernel lists `i2c-mn` as built in. Its board data at image
offset `0x5b7c48` points to a platform device for channel 3. The device refers
to a resource record at `0x5ccce0` with base `0x9c059100`, interrupt 144 and
rate field 10. The probe passes that field to the speed routine as 100 kHz.
These resources come from platform data, so searching the DTB alone misses
the adapter.

The ARM Linux 6.18 lab registers one adapter named `MN I2C Adapter(ch3)`.
Linux chooses its bus number to avoid conflicting with the VExpress buses.
The guest finds the adapter by name and checks for the VM driver before
using `I2C_FUNCS` and `I2C_RDWR`. The root-only `mn_trace` attribute reports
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
register accesses. The independent Cortex-A9 guest run matched **1,254
accesses** for clock setup and **21 transactions**. Reads and writes of 1,
2, 7, 8, 9, 16, 17 and 32 bytes cover FIFO boundaries. The other tests cover
write then read, consecutive writes, a write continuation without START,
and negative acknowledgments in both directions.

## Physical port limits

Only `vm=1` on VExpress is accepted. The backend is a synthetic register
bank with synchronous events. There is no mapping of receiver registers or
real IRQ request. The board clock source, pin assignments, external clients,
interrupt timing, bus recovery, private rate ioctls and other message flags
remain unverified. The tested control flow is insufficient for a physical
bus or receiver update.
