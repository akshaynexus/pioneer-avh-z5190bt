# Gerda video buffers and interrupts on Linux 6.18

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
* Query the 3 MiB video range with `0x5608`. Query the existing instance pool
  and common buffer using output-only descriptors. The common buffer and
  private DMA buffers share the video allocation budget. The instance pool
  has its own range.
* Reject a short firmware record, then call `vdi_set_bit_firmware_to_pm` with
  512 synthetic words. The kernel stages a 1036-byte power management record
  for core zero in guest RAM. The test checks the recorded length and verifies
  cleanup on the last close.
* Exercise the VDI clock switch and its shared readback. Check the shadow
  clock mask, reject a bad pointer and confirm the stock reset request returns
  success without changing register state.

## AVC input and decoder commands

Both VExpress guests produced `AVH-VPU-AVC-PASS` before and after unloading
and reloading the module. The [decoder probe](avc-test.c) uses the unchanged
8.11 ARM library. It first checks that the VM-only interrupt fixture is
present. The library stages its own firmware through the driver and copies
all 94,208 words from `bit_code` to the mapped code buffer. The probe verifies
each four-word group, the final download write and the 1036-byte PM record.
Cold initialization returns zero and a second initialization returns 12.

The [input helper](avc-stream.h) queues bytes directly to the live input
mapping. It checks both cursor addresses, leaves the stock 2049-byte margin
and rounds the available space down to a multiple of 512. A full ring
returns immediately. Wrapping requires two copies and one cursor update.
The guest exercises writes both before and during a pending command. It
checks recovery from a rejected sequence, then splits a 59-byte Annex B
access unit across the ring boundary and checks both parts in RAM.

The guest supplies **simulated register responses** for initialization,
sequence metadata, frame registration, picture completion and close. The
ARM library checks the descriptor count and stride, registers two 64 × 64
frame buffers and issues the picture command. The test requires the
no-picture result, with both frame indices at −1 and decode success clear.
No VPU firmware runs in QEMU. This tests the ARM client, mapping, IRQ and
command paths. It supplies no evidence of pixel decoding or hardware speed.

| 8.11 Thumb location | Behavior used by the probe |
| --- | --- |
| `libvpu` `0x4234`, `0x4570`, `0xd3d0`, `0xd440` | Code, work and parameter addresses come from the exported 96-byte decoder workspace. The code loader adds the userspace bias at byte 68. |
| `0x47cc`, `0xd638`, `0x76fc`, `0x77d0` | Open copies 80 bytes. The start must be 512-byte aligned and the size a multiple of 1024. The pending instance uses the read and write registers at 0x120 and 0x124. |
| `0x5b50`, `0x5e64`, `0x6560`, `0x7650` | Sequence issue and completion use the same pending slot. Frame descriptors are 48 bytes. AVC registration also needs a 0x17e800-byte slice workspace. |
| `0x7d04`, `0x86ac`, `0x4da4` | Submit a picture command, read back its status and close the sequence. The client releases its attached slice, motion-vector and parameter-set buffers. |

The direct VDI probe partitions the common buffer into code, work and parameters,
obtains private VDI buffers for the other slots and attaches anonymous RAM
for the additional slice workspace. Its VM token is outside the video
pool and grants no driver mapping or release rights. The probe verifies
that close unmaps it and that the private allocation budget is reusable.

### Sustained input, end of stream and restart

`AVH-VPU-STREAM-PASS` exercises 120 picture submissions through the original
ARM library. The [six-picture sequence](avc-moving.h) moves an eight-pixel
vertical stripe across a 64 × 64 image. Luma is 176 inside the stripe and
48 elsewhere. U and V are 96 and 208. The Baseline stream was encoded at
60/1 with libx264, QP 12, one reference, no B pictures, AUDs and no SEI.
Repeating it 20 times gives 20 IDR and 100 P pictures. Each access unit
includes a filler-data NAL to complete a 1024-byte transfer. The test checks
all 122880 bytes in the actual ring, including three exact wraps and four
transfers split between the end and start of the ring.

The probe flushes the previous bitstream and verifies a timed-out interrupt
wait leaves the submitted picture pending. At each 60th submission it
marks EOS using a zero-length update. The [input helper](avc-stream.h)
blocks additional data until restart. It checks the pending instance
before entering the library's reset path, which can acquire a mutex still
held by the submitting thread. Once the no-picture completion releases
that instance, restart clears EOS and resets both cursors. Publication
resumes only after the library returns the requested positions.

| 8.11 `libvpu` Thumb location | Probe observation |
| --- | --- |
| `0x7806..0x7872` | A zero update sets bit 2 of the current stream parameter at register 0x114. |
| `0x7874..0x7938` | An update of −1 takes the lock, clears bit 2 and issues command 6. |
| `0x9fb0..0xa0de` | Bitstream flush issues command 8 and restores both cursors to the ring base. |
| `0xa0e8..0xa286` | SetRdPtr can modify the read pointer before the pending-instance check. Passing 1 for the update flag also sets the write pointer. |

After VDI closes, the [software check](software-check.h) pipes the bytes
captured from the ring to the ARM FFmpeg sink. Both virtual boards passed
before and after module reload with Adler-32 `49653d87` over 737280 visible
YUV bytes. Each VM picture response has both indices at −1 and success
clear. The software comparison tests the input stream independently.
Physical interrupts, delayed-picture output, hardware draining and playback
throughput remain unverified.

## Stock OpenMAX AVC component

The [OpenMAX probe](omx-test.c) runs in a separate guest process. The
8.11 `libgstomx.so` factory record at `.data+4` names `omx_h264dec`,
`libomxil-bellagio.so.0` and `OMX.vpu.video_decoder.avc`. The build checks
the pointers and strings in that binary. The guest uses the stock ARM
loader, Bellagio and the VPU portion of the stock registry. It enumerates
20 component names and checks the `video_decoder.avc` role before asking
Bellagio to load the unmodified `libomxvpu.so.0.0.0`.

The component constructor at `+0x26ac` expects a 56 MiB board window at
`0xa2800000`. After checking the VM-only IRQ fixture, this test process
handles that one request with guarded anonymous RAM. It never opens
`/dev/mem`. VDI uses the real Linux 6 driver. A peer acknowledges
the boot request in the register shadow. The test checks the component's
code, work and parameter addresses and final workspace unmap.

Bellagio expects a 112-byte port definition and an 88-byte buffer header.
The guest checks rejection of a 96-byte definition and port 2. It negotiates
64 × 64 video with four 16 KiB AVC inputs and six 6144-byte outputs.
The default 1920 × 1088 buffers exceed the remaining VDI allocation budget.
The same handle runs two Loaded → Idle → Executing → Pause → Executing →
Idle → Loaded cycles. The first uses `AllocateBuffer` and ten VDI mappings.
The second uses `UseBuffer`. The component calls `g_free` on supplied
input storage at `+0x989c`. Output payload storage stays with the caller.

While paused, each port is queued and flushed separately. The test requires
each original header back once, intact AVC input, empty output, an idle
command register and all 36 spare VDI units reusable after each cycle.
`AVH-VPU-OMX-PASS` covers the component lifecycle and queue behavior on
VExpress and Gerda before and after reloading the driver.

## Stock GStreamer input and software pixels

The [GStreamer probe](gst-test.c) follows the 8.11 screen-stream caller.
In `libScreenStream.so`, `ScreenStreamStart` at `+0x1294` creates
`appsrc ! queue ! h264parse ! omx_h264dec ! omx_videosink`. It disables
reordering at `+0x1324` and sets a 60/1 filter after the parser at
`+0x1372`. `ScreenStreamProcessData` packs width and height into
`resolution_size` at `+0x14b6`. The [build](build-test.sh) checks those
instructions, factory strings and the original library digest. The caller
stays outside the guest. A private `appsink` terminates the test graph
without opening a display device.

The guest loads five original plug-ins including `libgstcoreindexers.so`,
required by the parser. The stock ARM loader initialized every staged
dependency in a Gerda run with `LD_DEBUG=libs`. Fresh processes negotiate
840 × 480 at 30/1 and 60/1 and reach PLAYING. Both read back the packed
resolution and disabled reordering. The decoder's sink pad probe copies
the parser's output and forwards the original buffer. It checks the
timestamp, 33333333 or 16666666 ns duration, byte-stream format,
access-unit alignment and parsed caps. The component and the direct OMX
probe share the [RAM workspace adapter](omx-vm.c).

The component requests a firmware version and starts sequence
initialization. The guest leaves the version unavailable. It checks that
the decoder ring contains the complete 178-byte access unit and zero
padding out to the 1024-byte write cursor. The VM dispatches an interrupt
with sequence success clear. `AVH-VPU-GST-PASS` requires EOS, a clean
return to NULL, zero open instances, all spare VDI units recovered and
the component workspace unmapped. The stock library prints two
`invalid buffer to free address = 0x0` diagnostics on this rejection
path. Its empty lookup at `libvpu+0x16c66` logs and returns at `+0x16c7c`
before the release ioctl at `+0x16c8e`.

For `AVH-VPU-SOFTWARE-PASS`, the captured parser bytes go to the
[ARM FFmpeg sink](../projection/video/README.md) in `--check` mode.
The stock WebLink wrapper `libFrameDecoderOpenH264.so` imports
`WelsCreateDecoder` and `WelsDestroyDecoder`. The extracted 8.11
libraries did not supply these functions. The software sink decodes
one [two-color frame](avc-panel.h) per profile and computes Adler-32 over
604800 visible Y, U and V bytes in order. Independently encoding both
rates gave identical pictures and a single SPS timing-byte difference
at offset 24. The source planes give `519c4570` for both. The two
profiles passed on VExpress and Gerda before and after reloading the
driver. These are negotiated frame rates. Sustained playback throughput,
hardware pixel decoding, physical timing and panel output remain unverified.

## Video memory

The [reference](reference.rs) executes the pinned ARM module's
`vmem_init`, `vmem_alloc` and `vmem_free` at text offsets `0xb54`,
`0xce8` and `0xf28`. Unicorn provides RAM for allocator metadata and
substitutes the kernel's vmalloc and vfree helpers. Each guest run checks
21 allocations, frees and failures against the resulting relative offsets.
These cover 16 KiB rounding, best-fit placement, merging adjacent free
ranges, an exact 3 MiB allocation, exhaustion and reuse.
When the pool is full the guest also checks the distinct ioctl errors
for common (`EFAULT`) and private (`ENOMEM`) allocations.

In the original module the jump table at `.text+0x1478` selects
`.text+0x148c` for the 16-byte `s_video_memory` descriptor. The guest
reports the same capacity with an aligned token base. Individual allocations
have separate zeroed backing. A query grants no permission to map the whole
range across live buffers. A retired allocation keeps its token reserved
until its final mapping closes.

## Interrupt path

The ARM guest also produced `AVH-VPU-IRQ-PASS`. The module allocates a virtual
IRQ descriptor and registers a handler with Linux. Only the VExpress guest
exposes the injection attribute. A privileged test writes `1` to
`/sys/class/misc/vpu/vm_irq` to dispatch the IRQ. This does not create a
codec result. The test supplies its own status and reason words in RAM.

The test exercises an interrupt before a firmware record is staged, an
inactive status word, an active status word, SIGIO delivery, two events
coalescing, immediate and timed waits, and cleanup on final close. A child
process dispatches an IRQ while the parent calls the factory
`VPU_WaitInterrupt`. The wrapper reads back the supplied reason, acknowledges
it, and `VPU_ClearInterrupt` clears the reason.

The virtual IRQ uses Linux's built-in dummy chip. The descriptor carries
no reference to the VPU module, so its own IRQ request cannot prevent
unload. In the ARM guest an open `/dev/vpu` still holds the module in use.
After the final close, unloading removes the IRQ and sysfs entry. The
original library passed the buffer and interrupt checks again after reload.

The following offsets are from the 8.11 binaries pinned in
[build-test.sh](build-test.sh). Module addresses are section relative.
Library addresses are Thumb instruction addresses.

| Stock location | Observed behavior used by the port |
| --- | --- |
| `vpu.ko` `.text+0x704` | A staged core with nonzero status at +0x10 gets 1 at +0x0c. Notify async readers, set the shared event flag and wake the wait queue. |
| `.text+0x1910`, `+0x1e00` and `+0x1f1c` | Request 0x5602 takes milliseconds by value. The interruptible wait returns −ETIME on timeout and −ERESTARTSYS on interruption. A successful wait consumes the flag. |
| `.text+0x1984` and `+0x1d74` | Request 0x5603 takes a pointer to a 32-bit value. Set or clear bits 0x180 in the clock word at bank offset 0x1010. |
| `.text+0x1468` → `+0x14e0` | Request 0x5604 is a no-op in this build. |
| `libvpu.so.0.0.0` `0x17008`, `0x3d50`, `0x3da0` | VDI passes the timeout to ioctl. The higher-level wrapper reads +0x174 and writes 1 to +0x0c on success. Clear writes 0 at +0x174. |

## Further 8.11 software behavior

* The `0x560c` jump-table entry at `.text+0x1488` selects `+0x1ad0`.
  It sets bit 15 at system bank offset 4, reads the word back, reads
  offset `0x6300`, stores the latter into the user's 32-bit argument
  and returns the written gate word. The port uses a checked user copy.
  The VM models the gate in RAM with zero as the synthetic efuse value.
  The ARM reference checks three pairs of input words and preservation
  of unrelated gate bits.
* `vpu_release` at `+0x1260..+0x1318` repairs an abandoned instance.
  For the 131252-byte library pool it clears the first word of the
  corresponding 32 KiB slot, decrements the count at offset 131072 and
  writes `0xdead10cc` into each of the last four words. Linux guards a
  zero count against underflow and skips other pool layouts. Normal
  CLOSE_CTX leaves library bookkeeping to userspace. The reference
  executes all four slot cases. The ARM guest checks the two different
  close paths using a second file and a surviving pool mapping.
* `read` returns `-EPERM` (`+0x110`). Request `0x5607` reaches the
  successful no-op at `+0x1c90`. Unrecognized requests remain `ENOTTY`.

The additional guest checks print `AVH-VPU-RECOVERY-PASS`. Run
[build-test.sh](build-test.sh) through the LTS lab to generate the
reference vectors and build the guest.

The separate `AVH-VPU-RESTART-PASS` test leaves a diagnostics file open
while a client exits holding the process-shared mutex with a pending
instance. The original library retries a busy lock at `0x1649c` every
millisecond. The original four tail markers leave that mutex locked.
On the next VM mapping of an abandoned 131252-byte pool, the driver clears
the pool only if no mapping or registered context survives. The next
`vdi_init` initializes the mutexes itself. Both live-owner cases are
checked separately. Physical recovery still requires a verified way to
quiesce outstanding work.

## Physical binding and limits

The physical path requires a non-VExpress Gerda machine, an explicitly
enabled `panasonic,gerda-vpu` node and an exclusive no-map video
reservation outside System RAM. The DT must describe exactly these four
register ranges, in order.

| Address | Length | Stock evidence |
| --- | --- | --- |
| `0x9c170000` | 16 KiB | `.data+0`, `.init.text+0x50`, codec registers |
| `0x9c011010` | 4 bytes | `.init.text+0x90`, `.text+0x19b4`, clock mask `0x180` |
| `0x9c010004` | 4 bytes | `.text+0x1ae4`, query gate |
| `0x9c016300` | 4 bytes | `.text+0x1afc`, query value |

The physical clock word is also used by both USB ports. Its
[owner](../board/gerda-controls.c) serializes the read and masked write
with the USB activation and shutdown sequences. The optional efuse
gate stays separate. The RAM guest retains its private clock model.

The interrupt must translate to level-high GIC ID 233, SPI 201
(`.data+0x90`, `.init.text+0x1ac`, [GAPS.md](../GAPS.md)).
Linux arms the physical IRQ only after a valid core-zero PM record and
disables it on last close. Open never clears physical codec registers.
Physical access requires `CAP_SYS_RAWIO`. The gate and efuse words are
only claimed with `allow_efuse=1`. Otherwise a physical query returns
`-EPERM`. The default avoids the gate write. The driver never programs
an efuse. Last close clears only the VM clock shadow.

The stock mapping starts at `0xa539dc00` with length `0x300000`
(`.init.text+0x1dc`). The allocator at `.text+0xb54` rounds the base up to
`0xa53a0000` and keeps 192 units of 16 KiB. Its last unit would extend
`0x2400` bytes past the requested mapping. The physical driver requires
exactly the **191 complete units** at `0xa53a0000`, length `0x2fc000`.
It reports this reduced capacity and returns DMA addresses for live
allocations. The VM retains 192 units with guest tokens and a private
8 MiB instance pool limit. Neither path exposes a kernel pointer or
permits an arbitrary PFN mapping.

The binary does not prove ownership of these pages, the DMA address
translation, coherency, register side effects or interrupt delivery.
The binding stays disabled pending that evidence. No firmware was
executed and no frame decoding or hardware result is claimed.
