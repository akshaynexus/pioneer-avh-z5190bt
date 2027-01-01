# Android Open Accessory on Linux 6.18.71

The host driver binds an accessory bulk interface with class, subclass and
protocol `ff/ff/00` on `18d1:2d00`, `2d01`, `2d04` and `2d05`. It does not
probe arbitrary phones or change their USB mode. A userspace client controls
the initial mode switch. The ARM guest includes a client and a synthetic
endpoint for testing that exchange on the virtual USB bus. On VExpress the
driver accepts only `dummy_hcd.0`. Physical binding requires a Gerda machine
(`panasonic,gerdac-hwe`) and explicit `physical=1`. It defaults off.

[The integrated receiver](../projection/README.md) also drives a complete
test media session through the accessory character device. The USB status
command checks the class, driver, major and minor without opening the
endpoint. Only the session owner starts bulk transfers. After disconnect,
Material must resume with the same Home frame and accept input again.

## Host ABI

- `/dev/aoaACS0` uses the USB major and minor base 192. The lab checks
  `180:192` under `/sys/class/usbmisc`. The suffix follows the USB core's
  minor allocation. A kernel built with `CONFIG_USB_DYNAMIC_MINORS` instead
  allocates from zero.
- `/dev/aoaHID0` has the matching suffix and a dynamically allocated
  `aoahid` major. The lab checks the major against `/proc/devices`.
- The first ACS open submits a ten-packet bulk read. Other opens share
  the stream, including partial reads. Closing the last descriptor stops
  reception. A new enumeration receives its own state, even if the old
  descriptors outlive disconnect and the device numbers are reused.
- Writes return after USB submission. Full packets use `URB_ZERO_PACKET`.
  At most 16 buffers of 64 KiB can be outstanding per device. A larger
  write can return a short count. When the queue fills, nonblocking writes
  return `EAGAIN` and blocking writers wait. The cap bounds memory use
  if a phone stops consuming data.
- Poll reports readable data, free write capacity, asynchronous errors
  and unplug. It uses Linux's conventional normal-read and normal-write
  bits. The stock poll routine at image offset `0x263918` also sets the
  normal-read bit on an idle writable port. The default keeps an idle read set
  asleep. The optional `legacy_poll=1` reproduces masks 0x44 when writable
  and 0x45 with data ready. Reset preserves open files and reports
  `EPIPE` once before resuming transfers.
- A completed bulk transfer that stalls leaves an endpoint halted. The
  next read or write reports the saved error once, quiesces that pipe and
  clears its halt. This is a recovery extension to the observed 8.11 error
  path. A failed clear stays pending. The driver never replays a failed
  write. Neither HID errors nor reset notifications trigger this clear.
- Suspend drains ACS writes, cancels the pending read and drains HID
  reports. An open stream keeps its unread bytes across ordinary resume.
  A failed resume submission is reported to the open file and logged.
  Autosuspend testing is limited to the VExpress dummy bus. The physical
  host keeps the original system-sleep policy.
- The ARM32 HID ioctls are `0x40045000` for register, `0x40085001` for
  descriptor and `0x40045002` for unregister. HID writes consume a two-byte
  ID followed by report bytes and return the report length. By default
  descriptor chunks use byte offsets in `wIndex`. The read-only module
  option `legacy_hid_index=1` selects the original 8.11 packet numbers.
  For a 141-byte descriptor and 64-byte endpoint zero the respective
  sequences are `0, 64, 128` and `0, 1, 2`.
- HID report writes submit asynchronous control requests with eight slots.
  When all are occupied, nonblocking writes return `EAGAIN`. A stalled
  report produces `EPIPE` on the next write. Other transfer errors produce
  `EIO`. Reset records independent ACS and HID errors. HID flush drains
  outstanding reports for up to one second, cancels the remainder and clears
  its saved error. Unregister consumes the two-byte ID despite the ioctl
  encoding a four-byte argument.

## Evidence and replay

The parent staging script runs `stock.rs` against the verified 8.11 kernel.
It checks the USB class record, file-operation pointers, product and
interface IDs, and selected ARM instructions in the original driver.
Offsets `0x2640cc` and `0x2640d0` multiply the IN endpoint's maximum packet
size by ten. The branch at `0x2643ec` starts reception on first open.
The descriptor loop at `0x264eb8` passes the packet index and increments
it at `0x264ed8`. These checks establish specific observations about the
old implementation. They do not establish complete binary equivalence.

The stock ARM kernel uses a nonblocking slot check at `0xc026c8f0`,
error handling at `0xc026c9cc`, a two-byte unregister fetch at `0xc026cd58`
and eight report slots at `0xc026cf30`. HID flush at `0xc026c838` and reset
at `0xc026d1a4` manage the independent error state. The host check also
executes the original ARM callbacks in Unicorn. `callbacks.rs` substitutes
kernel helpers and verifies the drain order, timeout cancellations,
receive URB fields on resume, error mapping, independent reset state,
HID slot exhaustion and report setup bytes.

The existing `/bin/aoa-test` entry point runs after `g_avh_lab` loads.
That gadget requires a VExpress A9 guest and `dummy_udc`. The test also
verifies the host-side sysfs paths belong to `dummy_hcd.0`. Only the
virtual endpoint receives the following transactions.

1. Test a device already in accessory mode. Verify shared reads, polling,
   a 65,537-byte transfer split at the 64 KiB limit, USB reset, queue
   saturation and unplug. Exercise two USB runtime suspend cycles, with
   partial data and with a blocked reader (`AVH-AOA-PM-PASS`). Stall each
   bulk endpoint on the dummy controller, consume one `EPIPE` and verify
   the returned bytes on the same handle (`AVH-AOA-HALT-PASS`).
2. Start a synthetic pre-accessory device. Confirm that premature START
   stalls. Send GET_PROTOCOL (51), six NUL-terminated identification
   strings (52) and START (53) via usbfs. The fixture checks the contents,
   disconnects and reconnects as an accessory. Exercise versions 1 and 2
   and all four accessory product IDs across the suite.
3. Exchange HID requests 54–57 and verify 141-byte and 128-byte descriptors
   in each indexing mode, a stale-ID stall, a 16-bit ID and eight ordered
   reports spanning 1 to 255 bytes. Disconnect with a blocking read in progress. An
   in-flight USB error can reach the reader as `EIO` before Linux's hub
   disconnect callback. After removal, stale descriptors must give
   `ENODEV`, including after the next attach.

The success marker is `AVH-AOA-PASS`. The fixture supplies a bulk loopback
and the control requests above. It does not supply ADB, audio interfaces,
an Android Auto session, real suspend/resume hardware or a physical host
controller. The mode-switch client runs only in the guest test.
