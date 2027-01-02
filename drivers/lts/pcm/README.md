# Gerda PCM on Linux 6.18

The VExpress guest runs an ARM ALSA driver linked to `iscdrv.ko`. It registers five
cards with 14 playback and eight capture endpoints. Each card permits one open
stream. Even ISC channels 2 through 10 carry 28-byte commands. The adjacent odd
channels carry 8-byte replies. Each controller wait during prepare has a
250 ms timeout. Capture and device 4 playback use the peer's replies to advance
position. Capture polls once per half period, rounding odd frame counts down
before converting to nanoseconds. Every data reply updates ALSA. On devices
0–3 the elapsed playback clock schedules complete slots
from the ALSA pointer callback. Replies reclaim space in the controller window.

## Measured compatibility

The lab build pins the 8.11 module digest, extracts its text and data, then runs
its ARM prepare, copy, pointer and trigger paths in Unicorn. The harness supplies
kernel helpers and captures the bytes at the ISC send call. The guest uses
normal ALSA ioctls to generate the same packets.

* **920 of 920 prepare packets matched** with 512-frame periods. This covers
  all 22 endpoints, the 13 playback rates or six capture rates, mono and stereo,
  and S16_LE and S24_LE. The guest also checks exclusive access and rejection
  of invalid rates, formats and channel counts.
* **Thirteen capture packets matched** the stock ARM capture copy routine.
  At 48 kHz with 513-frame mono S24_LE periods, user reads of 512,
  1600, 4224 and 2112 bytes release zero, one, two and one complete 2112-byte
  slots respectively. A second trace checks nine more slots at 48 kHz with
  8179-frame stereo S24_LE periods. The last reply crosses the 523776-byte
  aligned window end. The guest checks that the unused 512 bytes are skipped.
  The reference runs the ARM timer setup and eight data callbacks through
  their ALSA notifications. The first short reply must be visible to userspace
  before the next one arrives. The stock copy helper is modeled and its unused
  route byte starts at zero on an isolated stack. Linux checks every sample.
* **Ten playback packets matched** the 8.11 ARM paths at text offsets
  `0x1fdc` (copy), `0x2498` (pointer) and `0x2aec` (trigger). On card 0,
  device 0, a 6656-byte stereo S16_LE write at 8 kHz queues no packet before
  start. Pause sends one command. Release restarts the timer without a command.
  Playback and drain send four 2048-byte slots followed by END. The guest
  preloads stale bytes to verify that the final 1536 bytes become silence
  during copy, before playback starts, and stay silent through drain.
  On card 1, device 4, two writes totaling 6144 bytes at 48 kHz queue two
  slots before start. The pointer callback submits the third, and drop sends
  the stop command. The guest also checks both playback byte patterns.
* **Twelve additional device 4 packets matched** when a period of 24,577
  stereo S16_LE frames crossed the controller ring boundary. The test
  compares the 98,304-byte slots, the short tail, zero padding and the
  skipped remainder of the ring. It checks that a short drain does not
  invent an END packet and that a drop emits one STOP.
* **Twelve timed drain packets matched** across the Android Auto and CarPlay
  devices. The 8.11 ARM timer at `.text+0x90c` truncates to microseconds,
  rounds up to frames and returns the ALSA ring position. The harness supplies
  the clock, timeval conversion and integer division. It checks the transition
  from 512 to 513 frames at 10,667 µs, a late poll at 19 ms, and wrap back to
  position zero. The guest uses blocking ALSA drains of 1, 512, 513 and 2,048
  stereo frames at 48 kHz. On return the guest checks every slot, END, all
  sample bytes and any padding, without waiting for more packets.
* A separate device 4 test checks the ARM reply loop at `.text+0x29c`.
  Four mono S16_LE replies of 2, 510, 514 and 1022 bytes advance ALSA by
  510 words. The controller discards each partial word independently.
* The capture test separately checks a 2048-byte pattern, start, stop and
  short and multi-period controller replies.

Run the LTS lab and look for `AVH-PCM-PASS`. The guest test uses
`/dev/gerda-peer0` through `/dev/gerda-peer4` for RAM access. The lab's ALSA
card numbers may differ from the receiver because VExpress has its own PL041.

## Playback deadlines

Period work runs on the kernel's high-priority workqueue because the ALSA
stream lock can sleep. During a timed drain, the timer also wakes at the
last queued frame. This saves up to one period on a short clip. Linux 6.18
issues START alone when draining a prepared stream, so a partial initial
buffer needs one check under the stream lock after ALSA commits its state.
An explicit START still gets the ordinary first tick. Device 4 continues to
advance only on replies. The timer controls wakeups and the elapsed clock
still controls delivery. The ARM comparison covers packet contents and
position calculations. The earlier final wakeup is a Linux 6 scheduling
change.

The 48 kHz phone stream retains ALSA's 100 ms blocking drain timeout.
If the host deschedules the VM past that deadline, ALSA can return
`-EIO`. The peer may see STOP before the first slot, or it may receive
both slots and a late END. A late END never overrides an ALSA error.
Keep CPU capacity available for the VM during timing measurements.

## Stream recovery

The 8.11 playback and capture routines compare ALSA's state with SETUP
at `.text+0x1d28` and `.text+0x1a38`. Only SETUP sends a PREPARE packet.
A second prepare on a prepared stream resets the cursors without another
exchange. After an underrun or overrun (XRUN), the previous transfer must
finish before the driver reuses the controller window.

The [ARM reference](stock.rs) runs the stop triggers, supplies the matching
reply at the ISC receive call and follows the timer callbacks at `0xd38`
and `0xbb4` until the pending flags clear. Both prepare routines then reset
five cursors and reach timer setup without sending another packet. The
capture trace assumes START was acknowledged and uses a zeroed stack for
the unused route byte.

In Linux 6 the timer has already stopped when recovery starts. The driver
collects the previous playback STOP (`0xffffcccc`) or capture END
(`0xffffeeee`) reply in prepare. The guest checks the following cases
on one open handle per route.

* Both projection outputs, `gerda0` devices 2 and 0, underrun after a single
  48 kHz stereo S16_LE frame. Both restart at the first slot, drain a new
  frame and leave the rest of the slot silent.
* A 16 kHz mono S16_LE capture on `gerda3` device 0 uses the ALSA XRUN
  ioctl after a partial read. A new 1,024-byte pattern starts at offset
  zero and releases one whole slot.
* Late data before the stop reply is discarded. On device 2, an unrelated
  PREPARE reply times out. A subsequent retry succeeds with STOP.

The stock ARM `libasound.so.2` also opens `hw:3,0` for 16 kHz mono
capture. The virtual peer waits 120 ms before sending 96 frames, then
sends another 416. Nonblocking `snd_pcm_readi` must return the exact
samples and release the slot only after both reads. Linux 6.18 normally
interprets a late sub-period notification as a missed ring wrap. Gerda
has an explicit producer address and byte count, so the driver timestamps
a validated short reply under the ALSA lock before reporting progress.
Four unread periods still cause a real overrun. A truncated reply also
stops capture. The test checks END, `-EPIPE`, `snd_pcm_recover` and
automatic restart on the same handle after each fault.

## Decoded stereo playback

The Linux 6.18 guest first checks all 24 bytes from one synthetic ALAC24
packet independently of ALSA. `AVH-AUDIO24-PASS` identifies that stage.
The [music test](music-test.c) repeats those three decoded stereo frames
171 times, crossing a 512-frame period. It opens the USB/local media
endpoint `hw:2,2` at 48 kHz using the original ARM `libasound.so.2`. A
guest-only ALSA configuration resolves the card ID `gerda2`.

For each run a separate process sends a DAP2 message and a following
ordinary byte through stock `libisc.so` and the virtual ISC queue. The
[receiver bridge](../../../linux-dap/avh_isc_bridge.c) must consume the
settings message and return the ordinary byte. The playback process checks
the saved settings and the [DSP interceptor's](../../../linux-dap/avh_dap_alsa.c)
live format, processing state and close status. The first run uses bypass.
It first underruns a one-frame write, observes `-EPIPE` from the original
ARM `snd_pcm_writei` and calls `snd_pcm_recover` after the virtual controller
returns STOP. The same handle then plays the 513-frame fixture.
The second sets 0.1 ms left delay and 0.2 ms right delay, which round to
five and ten samples. Both runs verify the prepare, two data and end
packets. For each run, all 8,192 bytes from `/dev/gerda-peer2` must match
the independent fixture with the expected delays and 511 silent frames
of final padding. Success produces `AVH-AUDIO-BRIDGE-PASS`.

### Compare ARM userspace on both kernels

From the repository root, build each VM kernel once and run the check.

```sh
./build.sh linux-3
./build.sh linux-6
drivers/lts/pcm/check-userspace.sh
```

The [script](check-userspace.sh) verifies the Linux 6 manifest and makes
one temporary guest from its decoder, ARM libraries and test program.
Both kernels use the same guest. ALSA's file plugin writes to RAM with a
null sink. Each guest checks every sample and the host compares SHA-256
digests for both 4,104-byte files. This path uses the normal settings
writer directly. It requires no sound device or ISC kernel module.

The 3.14 VExpress VM lacks the lab's `iscdrv.ko vm=1`, `gerda_pcm.ko vm=1`
and `/dev/gerda-peer2` RAM interface. The full controller test needs those
VM implementations and ALSA PCM support compiled for its kernel. The
receiver's stock modules expect board hardware. Neither VM starts the
receiver's media clients or a phone session.

## Trigger and ownership checks

[stock.rs](stock.rs) follows the pinned ARM capture START trigger at
`.text+0x2c7c` through its ISC send, cursor resets and receive loop. After
49 unrelated PREPARE replies, START on attempt 50 reaches timer start
(`+0x2ed0`). A 50th unrelated reply sets the failure state and returns
`-EBUSY` (`+0x2ed8..+0x2ef4`). The guest exercises both outcomes and
compares the full START packet. Capture STOP and SUSPEND only send END
after an acknowledged START. A repeated stop leaves a single pending END.

The playback trigger stops the timer before PAUSE. At `+0x2bec..+0x2c04`
the stock code tests bit 2 of the reply classifier. The reference runs
all four command replies through the classifier and that test. An echoed
`0xffffdddd` yields 4 and returns `-EINVAL`. PREPARE, END and STOP yield
16, 2 and 8 and preserve a successful timer stop. Earlier data replies
still advance the consumption cursor. Linux uses sleepable ALSA callbacks
and a bounded 250 ms pause wait. On expiry it preserves the successful
timer stop. On rejection it requests XRUN recovery to avoid leaving ALSA
running without a timer. Release preserves elapsed progress and starts a
fresh timer. The precise post-pause clock phase remains unverified.

The driver retains an outstanding STOP or END across DROP, XRUN and the
next prepare. The device 4 guest test feeds a stale PREPARE after DROP,
checks the timeout and lack of traffic, then supplies STOP and PREPARE
to resume negotiation. Physical close tries to collect a pending reply
and carries a timeout into the next open. VM close resets the pending
command because its peer can exit with the test. A failed stop submit
leaves the window blocked. Drain padding cannot cross into outstanding
controller data.

## Physical binding and limits

The physical path requires an active physical ISC link and a
`panasonic,gerda-pcm` node with a single exact 4 MiB `no-map` reservation
at `0xa5a00000` (`0xa5a00000..0xa5e00000`), outside System RAM.

Part 0 controller ROM (`CVJ2791-G.avh`, VMA = file offset + `0x200fe600`)
and stock `gerda_pcm.ko` jointly prove the exact shared-ring layout and
uncached coherency model:

* **Identical 5-window partition**: Part 0 ROM table `0x20670a40..0x20670a77`
  matches stock `gerda_pcm.ko` `.data+0x364` (`gerda_resources_phy`)
  byte-for-byte: three 1 MiB playback windows (`0xa5a00000`, `0xa5b00000`,
  `0xa5c00000`, Part 0 `0x20670a60..0x20670a77`) and two 512 KiB capture
  windows (`0xa5d00000`, `0xa5d80000`, Part 0 `0x20670a40..0x20670a4f`),
  strictly disjoint from controller-internal audio buffers (`0x20670a50`:
  `0xa519bc00+0x1b000`, `0xa51b6c00+0x1b000`), the 6 MiB ISC pool
  (`0xa2000000..0xa2600000`), VPU (`0xa53a0000..0xa569c000`), and stock
  FDT Linux System RAM (`0xa6000000..0xafc00000`).
* **Shared Audio DMA rings, uncached on both sides**: CPU 0 programs
  physical `0xa5a00000..0xa5e00000` addresses into the Audio DMA engine
  (`0x9c045a20`/`0x9c045c00`, stripping the `0x08000000` uncached VA alias
  in `0x20137b48` and `0x201365ec`) and performs CPU 0 software copies
  through its uncached alias (`VA 0xadd00000`, MMU `0x00012002`, at
  `0x20133fe0` and `0x20134024`). Stock `gerda_pcm.ko` maps all five
  windows with `__arm_ioremap(start, size, 0 /* MT_DEVICE */)` (`+0x67c`,
  `+0x808`), matching Linux 6.18's `devm_ioremap_resource()` on a `no-map`
  region with `mb()`/`rmb()` around ISC slot handoffs.
* [ownership_check.rs](ownership_check.rs) verifies the Part 0 table,
  FDT disjointness, CPU 0 `0x20137b48` DMA address translation, and stock
  `gerda_pcm.ko` `MT_DEVICE` `ioremap` arguments in Unicorn
  (`AVH-PCM-OWNERSHIP-PASS`).

The VM retains the controller addresses only in its packets and uses
separate backing. Physical mode never creates the test peer devices.

The original polling loops use delay calls and retry counters. Linux
sleeps between empty reads and bounds the wait. Controller-side Audio DMA
clocks, physical latency, real-time scheduling, routing, speaker behavior,
and audio quality still require measurement on a bench unit.
