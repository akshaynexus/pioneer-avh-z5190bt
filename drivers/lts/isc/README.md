# Gerda ISC on Linux 6.18

The VExpress guest loads `iscdrv.ko vm=1` and runs the receiver's
`libisc.so` with its own glibc. [The reference](reference.rs) executes
the pinned ARM 8.11 module in Unicorn. It supplies RAM, a notification
page and stubs for kernel mapping, spinlock, IRQ and scheduling helpers.
The guest compares the resulting operations through the normal library
calls on `/dev/isc`.

## Startup and peer

The reference runs `isc_start` at text offset `0xd7c` with CPU 1 affinity
and a synthetic control page. The ARM routine checks signature `0x1062`,
uses the two FIFO offsets at bytes 12 and 14, initializes 128 pending
slots and sets the local receive state to 3. Its three mapping requests
are checked against the pinned module and redirected to Unicorn RAM.

The VM has two distinct 4 KiB FIFOs inside a 16 KiB control window. A
synchronous peer consumes each complete CPU 0 record and returns it through
the CPU 1 FIFO. Both FIFOs must have room before either cursor moves.
For comparison the reference runs the original send and receive routines
with alternating CPU IDs. This exercises both directions without assuming
how the controller OS implements the peer.

The ARM routines at `0xf58` and `0x1048` acquire and release the destination
bit in control byte 8. The reference checks that the other destination's bit
survives each send. Linux takes bit 0 for CPU 0 and bounds the number of
retries while local interrupts are disabled. The VM reserves both bits
while it writes the two FIFOs.

## Messages

The ARM `isc_send` and `isc_receive` routines at text offsets `0x8b8`
and `0xc9c` supply 2,064 write and read pairs. They cover 32 channels,
payloads of 0 through 128 bytes, truncation and all six notification
classes. A further 33-message burst splits a two-byte header at byte
4,095 and leaves just two free bytes. An empty message would make the
tail equal the head, so both implementations reject it with `-4`.

Each accepted record is shorter than the FIFO. Its cursor can wrap only
once, so the driver uses a comparison and subtraction to avoid software
division while holding the queue lock. `AVH-ISC-MESSAGES-PASS` also checks
blocking reads, out-of-order channel selection and progress after all
128 pending message slots fill.

## Notifications

`isc_system_init` at `0x68c` requests five interrupts. The ARM store at
`0xa40` writes the class mask to offset `0x11c`. The handler at `0x0`
acknowledges the same mask at `0x19c` and wakes the corresponding wait queue.
Classes 1 through 5 use bits 11, 12, 29, 30 and 31 respectively. Class 0
and rejected sends leave the notification page unchanged.

The VM registers five Linux IRQ handlers on synthetic descriptors backed
by the built-in dummy chip. The original Linux IRQ numbers are checked only
in the ARM reference. After a handler runs, a sequence counter lets a reader
detect an interrupt between checking its channel and going to sleep.
The original `isc_notify_wait` at `0x5c0` uses a shared pending flag and an
uninterruptible one-jiffy timeout. Linux 6 uses interruptible waits and
retries after the same one-jiffy interval. This also covers a message sent
without a notification and progress after a pending slot becomes free.

`AVH-ISC-IRQ-PASS` checks sends and acknowledgements against the ARM
reference for every class. For each class the guest also waits until a
child has retried an empty read, sends an unnotified message and checks
the child received it with no IRQ count change. The VM-only readout at
`/sys/class/isc/isc/vm_state` reports the TX and RX head and tail pairs,
lock byte, last send and acknowledgement masks in hex, five interrupt
counts and total timed retries. It exposes no message data or addresses.

## Shared memory

The reference calls `memblock_init` at `0x1844`, then `isc_alloc_mem`
and `isc_free_mem` at `0x108c` and `0x1158`. Its synthetic 256-page
table reserves page zero. The ARM code returns the starting page as the
block ID. It picks the smallest suitable free range, prefers the newest
among equal ranges and merges adjacent frees. The guest checks 22
operations including multi-page allocations, fragmentation and an ID
above 128. Each allocation is mapped and checked for zeroed ends.

Allocation requires a whole number of pages. For attach, detach and free,
`memblock_check` at `0x1768` rounds the supplied byte length up to pages.
An 8 KiB block accepts payloads from 4,097 through 8,192 bytes. Twelve
reference cases exercise the boundaries for 1, 2 and 33 pages through
the ARM attach, detach, post and free routines. The guest checks that a
full-length reattachment retains data written using the payload length.

The VM keeps the existing 16 MiB and 128 live block limits. These are
lab limits. Each block has separate zeroed backing. The page ID forms
an mmap token and never identifies physical memory. `AVH-ISC-MEMORY-PASS`
also tests the descriptor limit, reuse of 64 isolated holes, rejection
of an interior page as a block ID and the two-phase attach and detach
protocol across processes.

## Hardware boundary

The physical path requires a matching Gerda machine, an explicit ISC
device-tree node, a reserved control window and five mapped interrupts.
The stock device tree does not establish those bindings. Controller memory
ownership, cache coherency and shared locking on the board remain unverified.
The memory ioctls and the synthetic peer are restricted to the VM.
