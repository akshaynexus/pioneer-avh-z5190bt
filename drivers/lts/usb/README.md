# Gerda USB gadget transport for Linux 6.18.71

This ARM port moves opaque packets between the stock application's character device
and a USB host. It retains the two original module entry points. `g_carplay` pairs
the iAP interface with Linux CDC-NCM. `g_iap2` pairs it with Linux UAC2. Either
profile can also be assembled under configfs with the `iap2` function first.
The application still owns session setup and authentication. Passing this test
does not establish a phone session, wireless projection or a physical USB connection.

## Build and test

The parent `stage.sh` invokes `build.sh GUEST-ROOT KERNEL-TREE STOCK-ROOT`.
The third argument enables binary comparisons against the extracted
8.11 modules and builds the Panasonic controller lab. Omitting it builds only
the gadget functions. The script uses an external Kbuild directory and checks
strict ARM alignment on every kernel object and module. The separate static
Rust ARMv7 lab executable uses the target's standard Linux musl runtime.
All module loading happens in the VExpress guest.

The guest invokes `/bin/avh-usb-lab` after loading the functions and
`dummy_hcd`. The test requires one virtual UDC, checks the sysfs provenance of
the virtual host and both Ethernet interfaces, and never configures IP addresses.
The success marker is `AVH-USB-PASS`.

- Configfs enumerates at full and high speed. Legacy `g_carplay` enumerates
  at high speed. The host checks negotiated speeds and endpoint descriptors
  and exchanges data through usbfs and `/dev/iap2`. The test covers 1, 63,
  64, 65, 511 and 512-byte transfers, a short write for 513 bytes and
  explicit zero-length termination of a full-speed packet. It exercises
  exclusive open, short reads, nonblocking reads, poll, `SET_INTERFACE`,
  unbinding and a stale file descriptor across the next bind.
- The legacy profile also exchanges complete 128-byte Ethernet frames in both
  directions between Linux's `cdc_ncm` host and the gadget using EtherType
  `0x88b5`. Both endpoints live inside the guest.
- The configfs UAC2 check reads back stereo, 44.1 kHz, 16-bit and high-speed
  interval 4. Linux's `dummy_hcd` excludes isochronous endpoints. The full
  stock-backed build also tests the legacy audio profile through the
  Panasonic RAM controller. That test emits `AVH-UDC-IRQ-PASS` and `AVH-UAC2-PASS` before
  `AVH-USB-PASS`.

## USB audio through the Panasonic controller

[The ARM guest test](uac2.rs) temporarily unloads `dummy_hcd`. Opening
`/dev/avh-pan-host` registers one USB device controller on the Linux gadget
bus. The host is a synchronous test client. It submits setup and data
packets through a VM-only ioctl. Each event enters the Linux IRQ subsystem
through a dynamically allocated software interrupt using `dummy_irq_chip`.
The controller handles status, reads and writes RAM FIFO words, services
EP0 and completes Linux gadget requests. Closing the host frees the IRQ and
unregisters the controller. The test checks interrupt counts in
`/proc/interrupts`, verifies the entry disappears on close, unloads
`panasonic_udc` and restores `dummy_hcd` for the AOA suite.

At both full and high speed the client enumerates `g_iap2`, reads its
descriptors and checks its two clock sources. For each of 44.1 and 48 kHz it
selects the streaming alternate, sends 60 one-millisecond stereo S16_LE
packets and compares the captured data from the gadget's ALSA card byte for
byte across a ring-buffer wrap. It also reads and writes `/dev/iap2` during
capture. An oversized packet must fail, and stopping the stream must disable
the endpoint. The test covers 240 packets and 11,052 stereo frames in total.
Between the two rates the client suspends the bus with an iAP2 IN request
queued and checks that the same packet arrives after resume. It then issues
a USB reset with ISO and bulk requests queued, checks hangup and default
device state, and re-enumerates the same gadget. The next stream starts
with empty bulk queues on the host side. At high speed the client also
disconnects with ISO and bulk requests still queued. Both teardown paths
verify that the controller released every allocated USB request.

The test controls packet order and contents. It does not measure scheduling,
clock drift, latency or sound at the speakers. The host client supplies no USB
host controller, phone stack or authentication.

### Legacy audio profile

In the pinned 8.11 `g_iap2.ko`, the full- and high-speed descriptor lists
at `.data+0x294` and `+0x2d4` end after the OUT streaming interface. Both
contain an adaptive 192-byte endpoint, with interval 1 at full speed and
4 at high speed. The IN endpoint templates exist separately. The stock
module still allocates three audio interface numbers, two clock sources and
both ALSA directions. The default Linux 6.18 profile keeps the third
interface's inactive alternate so its allocated number remains valid. It
advertises just the host-to-gadget stream and keeps Linux's calculated
AudioControl header length. The configfs function retains its independent
configuration.

The build pins both original modules by SHA-256 and checks the audio
descriptor relocations. [The clock reference](uac2-reference.rs) executes
`afunc_setup` at `.text+0x1c8` and the registered `audio_ep0_complete` at
`+0xd9c` in Unicorn with an emulated EP0 queue and memory copy. The guest
replays 17 requests at each speed. They include abbreviated and complete
rate lists, clock validity, switching clock 5 to 48 kHz, ignoring an
unsupported 32 kHz rate and switching back to 44.1 kHz. Clock 6 stays at
44.1 kHz throughout. The checks use the default module parameters.

## Stock evidence and boundaries

`check-stock.sh` compares the raw device descriptors, all 21 parameter names
and types across the two legacy modules, and six stream defaults from the
3.14.19 ARM modules. The original device descriptor defaults to `0525:a4a1`.
The stock application's overrides remain available through composite options.

In `usb_f_iap2.ko` the interface at `.data+0x08` and association at `+0x14`
use class/subclass/protocol `ff/f0/00`. The full-speed bulk endpoint templates
start at `+0x1c` and `+0x28`. High-speed templates at `+0x34` and `+0x40`
specify 512 bytes. Controller-assigned endpoint numbers may vary. The port
retains the `USB iap2 gadget` character-device registration name. The original
`.text` offsets for exclusive open, write and read are `0x308`, `0x444` and
`0x5dc`. The new function uses one request per direction.

The 8.11 `iap2_poll` routine at `.text+0x54..0x70` reports readiness by
USB direction. The two legacy profiles retain those event masks. A
configfs instance uses conventional Linux file readiness. Blocking calls
wait on the underlying transfer state in both profiles.

| State | Legacy poll mask | Configfs poll mask |
| --- | --- | --- |
| Gadget can send an IN packet | `0x041` | `0x104` |
| Host OUT packet ready to read | `0x104` | `0x041` |

`check-stock.sh` verifies the original poll instructions. The guest checks
the masks and actual transfer directions while connected. On unbind the
new driver reports hangup and stale reads and writes return `ENODEV`.
Physical queue timing and compatibility with the complete vendor application
remain unverified.

## Panasonic controller tests

`panasonic_core.c` implements Linux 6.18 gadget and endpoint operations.
`panasonic_lab.c` supplies the only bus implementation, backed by RAM. In the
guest, loading `panasonic_udc.ko` requires both `vm=1` and the VExpress A9
device-tree compatible string. Without them, loading fails with `ENODEV`.
The module runs its checks during initialization and fails on a mismatch. It
does not register a hardware controller, map physical resources or use board IRQs.
The host device appears only after the comparisons pass.

The build pins the 8.11 controller module by SHA-256. `udc-reference.rs` executes
the original ARM code in Unicorn. It supplies RAM for controller registers,
emulates self-clearing reset bits, presents each FIFO word, advances a simulated
aligned transfer and returns from the vendor's kernel locking and completion
callbacks. A synthetic gadget declines delegated setup requests. The guest
replays 2,480 cases against the new driver.

| Cases | Comparison |
| ---: | --- |
| 12 | Resource records from `device_res` |
| 8 | Endpoint FIFO windows and DMA eligibility from `panasonic_usb_reinit` |
| 64 | Frame and microframe extraction |
| 1,296 | Endpoint enable results and mode registers by speed, packet size, direction and type |
| 192 | Available bytes, halt, wedge, clear and flush |
| 128 | Control setup, status, address, endpoint feature changes and rejected requests |
| 272 | Bulk packet contents, progress, overflow, zero-length behavior and interrupt masks |
| 20 | FIFO service for endpoints configured as isochronous, both directions and speeds, 0, 4, 176, 180 and 192 bytes |
| 68 | Endpoint-zero data and status stages, including 128-byte transfers and aborts |
| 192 | All 16 combinations of global interrupt bits, four enable masks and three speed states |
| 192 | Queued transfers on endpoints 1–8 in both directions, including masking, readiness, status clearing and reset |
| 36 | Internal DMA FIFO reset polling and residual word counts for both channels |

### Controller interrupt handling

[The interrupt reference](irq-reference.rs) executes `panasonic_irq` at
`.text+0x45e8`. The handler reads status at offset `0x04` and enable bits
at `0x08` once. Bits 15, 14, 13 and 12 are acknowledged individually in
descending order regardless of the mask. They trigger reset, resume,
suspend and acknowledgement alone, respectively. The handler then visits
enabled endpoints in ascending order using the original snapshot. The test
compares the order of individual status writes and callbacks, the final
enable mask, endpoint control words, packet bytes and completion status.
The RAM bus treats each status write as clearing the indicated bits.

The original loop tests `tst r3, #255` at `.text+0x47cc`. EP8 can be
configured, but its pending bit does not reach the FIFO service path in
these traces. The port preserves that behavior and the host reports
`EAGAIN` for an unserviceable packet. The audio profile uses lower endpoints.
For EP0 the ARM vectors start in `panasonic_queue` at `+0x4044` and continue
through the interrupt entry. The Linux 6 port starts a queued response
within the SETUP interrupt, after the gadget callback returns.

On reset, queued requests complete with `ESHUTDOWN` before the gadget
callback. The registered Linux 6 gadget uses `usb_gadget_udc_reset`.
The controller resets internal DMA FIFOs at `0x80` and `0x90` in sequence,
waits for bit 4 to clear and drains residual words from `0x8c` and `0x9c`.
The reset comparisons cover 0, 1, 2, 3, 64 and 255 residual bytes per FIFO.
The Linux port limits polling to 1,024 iterations per FIFO and uses the
tested byte count in status bits 15–8. Two additional VM fault injections
check that a stuck bit returns `ETIMEDOUT`, leaves interrupts masked and
allows a subsequent reset to reprogram all eight windows. The 8.11
poll loops at `+0x600` and `+0x648` have no such bound.

The port checks bounds before enabling endpoints, uses a separate request list
for kernel ownership, and defers packet service until after queueing. The tests
compare selected outputs and state transitions. They do not establish complete
timing or one-to-one behavior for malformed requests, concurrent interrupts,
physical suspend signalling, real DMA or physical isochronous transfers.

## Physical Panasonic controller

The original `panasonic_udc.ko` identifies itself as GPL, with platform alias
`panasonic` and parameters `dma_ep`, `use_dma`, `fifo_mode` and
`enable_suspend`. Its SHA-256 is
`76974b6c577945347e6170a4deb98be6fb16cd8ec6068490cf20f89ba045081b`.
Its `device_res` symbol at `.rodata+0x1c0` contains two groups of six 28-byte
ARM resource records. Each group has three memory ranges and three IRQ entries.

| Group | Memory ranges, inclusive | Legacy IRQ starts |
| --- | --- | --- |
| 0 | `9c009000–9c0090ff`, `9c008000–9c00802f`, `9c005000–9c0052ff` | 160, 175, 176 |
| 1 | `9c039000–9c0390ff`, `9c038000–9c03802f`, `9c005000–9c0052ff` | 165, 177, 178 |

The Linux 6.18.71 tree has no matching Panasonic UDC driver. A public source
search for the embedded filenames `drivers/usb/gadget/panasonic_udc_main.c`
and `panasonic_udc_ep0.c` found no matching source archive.
[Pioneer's multimedia source catalog](https://www.oss-pioneer.com/car/multimedia/files/index.html)
is a lead for requesting the corresponding GPL sources for this exact model
and firmware. Availability for this build remains unconfirmed.

A board port still needs the physical bus backend, PHY and board reset sequence,
external DMA programming and completion handling including `panasonic_sdmac_start`
and `panasonic_irq_dma`, and mapping of legacy interrupts to the new kernel.
The table records observations only. No guest code programs these addresses.
