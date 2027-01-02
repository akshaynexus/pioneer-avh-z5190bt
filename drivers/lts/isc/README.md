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

Each stock library call opens and closes its own file. Message closes now
skip the memory mutex and the 128-descriptor scan. A write copies from
userspace directly into the bounded transmit record. A final FIFO record
for the requested channel can use a free slot as scratch when there is no
older message for that channel. The header is checked against the snapshot
before the head moves, including on this path.

### Application exchange and timings

In the 8.11 `/usr/bin/funcmng` image, Thumb code at `0xd6c6` reads up to
128 bytes on channel 1 and compares the result with a halfword at byte 6.
At `0xd492` it copies 40 bytes starting at byte 8, then calls attach at
`0xd4dc`, detach at `0xd55c` and free at `0xd566`. The send at `0xda5c`
uses destination 0, channel 0 and the same length field. The allocation at
`0x13dac` rounds up to a whole page. The stock `mediaplay` allocation at
`0xfecc` also rounds a payload plus eight bytes up to a whole page.

[The funcmng check](funcmng.rs) runs those isolated 8.11 Thumb sequences
in Unicorn, stopping at each library call. It checks the branch taken on
short input, the three length/offset pairs at packet bytes 34 through 39,
the page rounding, the unrounded read length, cleanup after a failed
attach and the original send arguments. A separate CPU runs
the original ISC module for the corresponding operations. The buffers
contain synthetic data. The application startup, wider message dispatch
and controller OS are outside this check. Success prints
`AVH-ISC-FUNCMNG-PASS` during the build.

`AVH-ISC-HANDOFF-PASS` repeats the resulting exchange using all six
exported `libisc.so` functions across two guest processes. A 48-byte
message carries the block ID and 4,104-byte payload length without a
virtual address. The receiver checks all three slices and the data across
the page boundary, detaches, frees the Linux-owned allocation and replies
on channel 0. For a held block with a stale positive length, stock FREE
checks for holds first and returns `-3`. ATTACH checks the length first
and returns `-1`. The ARM module and guest test both cases.

`AVH-ISC-IPC-PASS` covers 64 round trips between two live processes.
Each process maps the same block, checks and modifies data, detaches
and sends a notification. This uses two distinct interrupt classes.
A final descriptor sent just before its creator exits must still be
readable and releasable by the receiver. `AVH-ISC-IPC-TIMING` reports
the guest median, 95th percentile and total microseconds, including
both mapping lifetimes, the messages and the data checks.

`AVH-ISC-TIMING` reports guest monotonic microseconds for the 2,064 stock
message pairs including payload checks, and separately for 388 allocator
calls in the descriptor-limit test, including its expected errors. These
timings are diagnostic. Compare repeated runs with the same guest,
library and emulator settings. Host load can affect emulated wall time.

### Original libcom service

[The ARM service test](com-test.c) uses the original 8.11 `libcom.so`,
`libisc.so`, GLib and pthreads. The guest loads the same private copies
as the OMX test via `LD_LIBRARY_PATH=/vpu-omx:/lib`. No service function
is replaced. In this library the constructor at `0x1334` stores its last
pointer at offset `0x210b4`. Initialization at `0x1544` creates the queue
and both worker threads. Deletion at `0x146c` disables the queue, joins
both threads and clears the service for reuse.

`AVH-ISC-COM-PASS` requires 11 init/delete cycles on one object and 44
exchanges. The service writes 27-byte records on channels 2, 4, 6, 8 and
10 and 41-byte records on channel 12. The test peer reads each message
through ISC and sends an eight-byte release on the next odd channel.
The first five streams also run in the other mode with 27-byte replies.
Each receives one malformed format value, reports error 2 through the
original callback, then successfully decodes a corrected reply. The
test also checks outgoing format rejection, timestamps, final records
and the service's one-retry response to a full FIFO (`0x40`) followed by
a successful send after draining it.

`AVH-ISC-COM-TIMING` measures enqueue through callback receipt for the
39 ordinary exchanges. It excludes the five malformed-and-retry pairs.
The times include the stock polling sleeps and the synthetic peer.
These tests use control records without mapping media buffers. They
do not run the companion OS or measure hardware delivery.

## Notifications

`isc_system_init` at `0x68c` requests five interrupts. The ARM store at
`0xa40` writes the class mask to offset `0x11c`. The handler at `0x0`
acknowledges the same mask at `0x19c` and wakes the corresponding wait queue.
Classes 1 through 5 use bits 11, 12, 29, 30 and 31 respectively. Class 0
and rejected sends leave the notification page unchanged.

The VM registers five Linux IRQ handlers on synthetic descriptors backed
by the built-in dummy chip. The physical path checks the translated GIC IDs independently of Linux
IRQ numbering. After a handler runs, a sequence counter lets a reader
detect an interrupt between checking its channel and going to sleep.
The original `isc_notify_wait` at `0x5c0` uses a shared pending flag and an
uninterruptible one-jiffy timeout. Linux 6 uses interruptible waits and
retries after the same one-jiffy interval. This covers a message sent
without a notification. When all 128 slots are occupied and data remains
in the FIFO, readers can also sleep on a local slot generation. Releasing
a slot advances the generation under the queue lock and wakes these
readers without waiting for the timeout or altering IRQ counters.

`AVH-ISC-SLOT-PASS` fills the pending slots with channel 1 while channel 2
waits in the FIFO. A separate process must retry the blocked read before
the test makes space. `AVH-ISC-SLOT-TIMING` measures 16 intervals from
the releasing library call until the other process receives its message.
The guest checks that each release advances the local generation exactly
once and leaves all five interrupt counters untouched. No intervening
write or interrupt supplies the missing progress.

`AVH-ISC-IRQ-PASS` checks sends and acknowledgements against the ARM
reference for every class. For each class the guest also waits until a
child has retried an empty read, sends an unnotified message and checks
the child received it with no IRQ count change. The VM-only readout at
`/sys/class/isc/isc/vm_state` reports the TX and RX head and tail pairs,
lock byte, last send and acknowledgement masks in hex, five interrupt
counts, total timed retries and the slot generation. It exposes no
message data or addresses.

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

The VM keeps a 16 MiB payload limit. Both paths limit Linux to 128 live
block descriptors. These are port limits. Each block has separate zeroed backing. The page ID forms
an mmap token and never identifies physical memory. `AVH-ISC-MEMORY-PASS`
also tests the descriptor limit, reuse of 64 isolated holes, rejection
of an interior page as a block ID and the two-phase attach and detach
protocol across processes.

### Shared page table

Both paths use [the 8.11 allocator layout](table.h). The physical path
takes bit 0 of control byte 9, separately from the transmit lock in byte 8.
It snapshots the metadata and checks all runs and the full ordered free list
before modifying it. A cycle, out-of-range link, inconsistent allocation bit
or attachment on a free page rejects the operation. No userspace access,
allocation or sleeping wait occurs under the shared lock.

Validation and marking operate on 32-bit bitmap words with masks at both
run boundaries. PRE publishes one CPU 1 pending word. POST publishes the
corresponding attached and pending words. Only allocation and free publish
the full set of links and bitmaps. The stock comparison checks both the
private snapshot and the published metadata after all 241 transitions.
Additional host tests flip each of the six bits for each page in 4,096
run layouts and check the exact PRE and POST write sets across a word boundary.
The VM's private allocator metadata has no external writer. Its index of
run heads is built on initialization and maintained on splits and merges
under the memory mutex. The host compares it with an independent full
scan after every stock transition and 8,192 more fragmentation steps.
All user IDs, spans and holds are still checked. Physical tables are
copied and fully validated on every operation under the peer lock.

| Stock ISC module offset | Interpretation |
| --- | --- |
| `+0xdb4..+0xdc4`, `+0x1844` | Control word 4 gives the byte length of the metadata prefix at `0xa2000000`. Header halfwords 0 and 2 give the page shift and count. The first usable page is prefix length shifted right by the page shift. |
| `+0x1848..+0x18a4`, `+0x118c..+0x1204` | After eight header bytes come two 16-bit links per page, then six bitmaps rounded to 32-bit words. They hold allocation, singleton, CPU 0 and CPU 1 attachment, CPU 0 and CPU 1 transaction bits. |
| `+0x15d0`, `+0x164c`, `+0x16dc`, `+0x18ac`, `+0x1a20` | Entry zero anchors the sorted free list. Longer runs keep their page count in the second and last entries. Splits and two-sided merges update both the links and the bitmaps. |
| `+0x124c..+0x15cc` | ATTACH computes the CPU's FIFO word at byte 8 plus the block ID shifted by the page shift. Both PRE operations set the pending bit. POST publishes the attachment state and clears pending. Free checks both CPUs. |

[reference.sh](reference.sh) runs the pinned module in Unicorn, then
[table-test.c](table-test.c) compares every word of synthetic metadata after
241 transitions, including bitmap boundaries, peer holds, exhaustion and
two-sided merges. It also injects invalid links, a cycle, a bad run length
and a stale pending bit. A separate 4097-page test reserves five prefix
pages and exercises the final bitmap word. Success prints `AVH-ISC-TABLE-PASS`.
The ARM guest's `AVH-ISC-MAP-GUARD-PASS` additionally checks the wrong fd,
page zero, interior pages, wrong sizes, private and executable mappings,
a POST without a mapping and rollback on close.

The driver tracks unfinished PREs on the file that issued them.
`AVH-ISC-ROLLBACK-PASS` checks an out-of-order POST and abandoned attach
and detach operations on two files. If a process exits after attaching,
the last VMA close performs a validated detach pair under the peer lock.
It leaves the allocation and controller bits alone. A pending explicit
detach keeps its usual POST responsibility. `AVH-ISC-EXIT-PASS` checks
partial unmap, exit and reattachment by a second process. To keep the
lock order safe, allocation and attach resolve user write faults before
taking the local memory mutex and perform a no-fault copy under it.
`AVH-ISC-COPYOUT-PASS` covers a descriptor crossing into a read-only page.

## Physical binding and limits

The physical path requires a Gerda machine with local MPIDR low bits 1,
an enabled `panasonic,gerda-isc` node, an exact 16 KiB `no-map` control
reservation at `0x00104000` (`0x00104000..0x00108000`) and one 4 KiB
doorbell page at `0x60400000`. The five OF interrupts must resolve in
order to level-high GIC IDs 235, 236, 253, 254 and 255 (SPIs 203, 204,
221, 222 and 223). The translation is described in [GAPS.md](../GAPS.md).
The driver checks all five before registering handlers. FIFO cursor
barriers also apply on uniprocessor kernels because the controller runs
outside Linux.

Part 0 controller ROM (`CVJ2791-G.avh`, VMA = file offset + `0x200fe600`)
proves the exact CPU 0/CPU 1 memory layout and cacheability attributes:

* **MMU & SCU (`0x2010022c..0x201002fc`, `0x20100480..0x201004bc`)**:
  CPU 0 enables the Cortex-A9 SCU (`0x60000000`) and `ACTLR.SMP` (bit 6),
  aliases `VA 0x00200000..0x00300000 -> PA 0x00100000` with section
  attribute `0x0001100e` (Normal Inner/Outer WB-WA, Shareable `S=1`), and
  maps `VA 0xa0000000..0xa8000000 -> PA 0xa0000000` with `0x0001100e`.
  Both CPUs use `ldrexb`/`strexb` on `PA 0x00104008..0x00104009` with
  local IRQs disabled (`0x20157a2c` on CPU 0; `isc_spin_lock_raw` in
  `iscdrv.ko`).
* **Control window (`0x20101fb0..0x20102030`)**: CPU 0 initializes `PA
  0x00104000..0x00108000` (`16 KiB` via `VA 0x00204000`) with signature
  `0x1062`, `count = 2`, `bytes = 0x2000` (8 KiB metadata prefix),
  `offset = {0x0010, 0x2008}`, two `0x1fec`-byte (8,172-byte) FIFOs, and
  `memory_base = 0xa2000000` in both rings. (CPU 0's pre-MMU stack at
  `0x00107fc0` and one-time CPU 1 boot mailbox write at `0x00107fc4`
  occur strictly before Linux boots.)
* **Shared pool (`0x20101f0c..0x20101fac`)**: CPU 0 zeroes `0xa2000000..0xa2002000`
  and initializes `header = {12, 1536, 768}` — an exact **6 MiB
  (`0x00600000`, 1,536 × 4 KiB pages)** pool at `0xa2000000..0xa2600000`
  with 2 prefix pages (`first = 2`) and 1,534 usable data pages, strictly
  disjoint from CPU 0 private RAM (`0xa0000000..0xa2000000`), media/VPU
  buffers (`0xa2800000..0xa59fffff`), PCM (`0xa5a00000..0xa5e00000`), and
  Linux System RAM (`0xa6000000..0xafc00000`).
* **Matching Linux attributes**: Stock 3.14.19 `iscdrv.ko` (`CONFIG_SMP=y`)
  maps `0x00104000` (16 KiB) and `0xa2000000` (8 KiB) with `MT_MEMORY_RW`
  (`kind = 10`, Normal WB-WA Shareable) and `iscdrv_mmap` passes unmodified
  `vma->vm_page_prot` to `remap_pfn_range`. The Linux 6.18 port matches
  this with `MEMREMAP_WB` in [peer.c](peer.c) and [memory.c](memory.c),
  cacheable `remap_pfn_range` in `isc_map()`, and `local_irq_save()` around
  the cross-CPU `lock[1]` critical section. [controller_boot.rs](controller_boot.rs)
  executes CPU 0's `0x20101f0c` in Unicorn, feeds its raw 16 KiB control
  and 8 KiB metadata pages into stock `iscdrv.ko`, verifies `iscdrv_mmap`,
  and emits a 1,536-page trace verified word-for-word by [table-test.c](table-test.c)
  (`AVH-ISC-CONTROLLER-BOOT-PASS`).

An absent or disabled `panasonic,gerda-isc-memory` leaves only the message
transport. Enabling this separate node requires one exact **6 MiB**
`no-map` reservation at `0xa2000000` (`0x00600000`). The port requires
4 KiB pages, both TX and RX `memory_base` equal to `0xa2000000`, and
`header[1] == 1536`. It maps only the metadata prefix into the kernel.
An inconsistent enabled node fails initialization. The VM alone seeds a
new table.

Physical memory operations require `CAP_SYS_RAWIO`. A mapping needs the
same file's active attachment, a validated start and length, and an
unchanged pending bit. No arbitrary PFN is accepted. Linux can attach
a controller-created block but only frees allocations it made itself.
Unload leaves shared blocks alone. A failed peer transaction may require
controller recovery. Physical SCU coherency, `ldrexb`/`strexb` contention
with live µITRON, and physical GIC delivery of the five doorbell lines
still require bench verification on hardware.
