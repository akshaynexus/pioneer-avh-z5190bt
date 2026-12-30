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
the gadget functions. The script uses an external Kbuild directory and compiles a static
Rust ARMv7 lab executable. All module loading happens in the VExpress guest.

The guest invokes `/bin/avh-usb-lab` after loading the functions and
`dummy_hcd`. The test requires one virtual UDC, checks the sysfs provenance of
the virtual host and both Ethernet interfaces, and never configures IP addresses.
The success marker is `AVH-USB-PASS`.

- Both configfs and legacy `g_carplay` enumerate at high speed. The host reads
  the descriptors and exchanges data through usbfs and `/dev/iap2`. The test
  covers 1, 63, 64, 511 and 512-byte packets, a short write for 513 bytes,
  exclusive open, nonblocking reads, poll, unbinding and an open descriptor
  after unbind.
- The legacy profile also exchanges complete 128-byte Ethernet frames in both
  directions between Linux's `cdc_ncm` host and the gadget using EtherType
  `0x88b5`. Both endpoints live inside the guest.
- The UAC2 test reads back stereo, 44.1 kHz, 16-bit and high-speed interval 4
  in configfs. Linux's `drivers/usb/gadget/udc/dummy_hcd.c` excludes isochronous
  endpoints. The legacy audio module builds, but binding it, matching all audio
  descriptors and streaming real audio require an ISO-capable test controller.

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
`0x5dc`. The new function uses one request per direction. These checks leave
full-speed operation, queue timing and compatibility with the complete vendor
application unverified.

## Panasonic controller tests

`panasonic_core.c` implements Linux 6.18 gadget and endpoint operations.
`panasonic_lab.c` supplies the only bus implementation, backed by RAM. In the
guest, loading `panasonic_udc.ko` requires both `vm=1` and the VExpress A9
device-tree compatible string. Without them, loading fails with `ENODEV`.
The module runs its checks during initialization and fails on a mismatch. It
does not register a hardware controller, map physical resources or request IRQs.
The USB enumeration tests above continue to use `dummy_hcd`.

The build pins the 8.11 controller module by SHA-256. `udc-reference.rs` executes
the original ARM code in Unicorn. It supplies RAM for controller registers,
emulates self-clearing reset bits, presents each FIFO word, advances a simulated
aligned transfer and returns from the vendor's kernel locking and completion
callbacks. A synthetic gadget declines delegated setup requests. The guest
replays 2,040 cases against the new driver.

| Cases | Comparison |
| ---: | --- |
| 12 | Resource records from `device_res` |
| 8 | Endpoint FIFO windows and DMA eligibility from `panasonic_usb_reinit` |
| 64 | Frame and microframe extraction |
| 1,296 | Endpoint enable results and mode registers by speed, packet size, direction and type |
| 192 | Available bytes, halt, wedge, clear and flush |
| 128 | Control setup, status, address, endpoint feature changes and rejected requests |
| 272 | Bulk packet contents, progress, overflow, zero-length behavior and interrupt masks |
| 68 | Endpoint-zero data and status stages, including 128-byte transfers and aborts |

The port checks bounds before enabling endpoints, uses a separate request list
for kernel ownership, and defers packet service until after queueing. The tests
compare selected outputs and state transitions. They do not establish complete
timing or one-to-one behavior for malformed requests, concurrent interrupts,
real DMA, successful class-driver sessions or isochronous transfers.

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

A board port still needs the physical bus backend, PHY and reset sequence,
DMA and interrupt handling including `panasonic_sdmac_start` and
`panasonic_irq_dma`, and mapping of legacy interrupts to the new kernel.
The table records observations only. No guest code programs these addresses.
