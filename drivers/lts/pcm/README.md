# Gerda PCM on Linux 6.18

The VExpress guest runs an ARM ALSA driver linked to `iscdrv.ko`. It registers five
cards with 14 playback and eight capture endpoints. Each card permits one open
stream. Even ISC channels 2 through 10 carry 28-byte commands. The adjacent odd
channels carry 8-byte replies. A 250 ms prepare timeout bounds the wait for the
controller. Capture and device 4 playback use the peer's replies to advance
position. On devices 0–3 the elapsed playback clock schedules complete slots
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
* **Four fragmented capture packets matched** the stock ARM capture copy
  routine. At 48 kHz with 513-frame mono S24_LE periods, user reads of 512,
  1600, 4224 and 2112 bytes release zero, one, two and one complete 2112-byte
  slots respectively. This includes an ALSA ring wrap. The kernel copy helper
  is modeled for the stock run. The actual byte pattern is checked in Linux.
* **Ten playback packets matched** the 8.11 ARM paths at text offsets
  `0x1fdc` (copy), `0x2498` (pointer) and `0x2aec` (trigger). On card 0,
  device 0, a 6656-byte stereo S16_LE write at 8 kHz queues no packet before
  start. Pause sends one command. Release restarts the timer without a command.
  Playback and drain send four 2048-byte slots followed by END. The guest
  preloads stale bytes to verify that the final 1536 bytes become silence.
  On card 1, device 4, two writes totaling 6144 bytes at 48 kHz queue two
  slots before start. The pointer callback submits the third, and drop sends
  the stop command. The guest also checks both playback byte patterns.
* The capture test separately checks a 2048-byte pattern, start, stop and
  short and multi-period controller replies.

Run the LTS lab and look for `AVH-PCM-PASS`. The guest test uses
`/dev/gerda-peer0` through `/dev/gerda-peer4` for RAM access. The lab's ALSA
card numbers may differ from the receiver because VExpress has its own PL041.

## Remaining board work

Loading requires `vm=1` on VExpress. Packet addresses identify simulated windows.
Actual board memory reservation, cache coherency, controller interrupts,
real-time timing, audio routing and speaker output remain unverified. The ARM
reference uses deterministic elapsed frames and models empty receive queues.
It stops at the pause reply wait and the final timer callbacks. The VM uses a
nonblocking submit on pause and preserves elapsed progress on release. Timing,
pause acknowledgments, post-pause clock phase, a short drain on device 4, and
wrap of the full controller window still need comparison. The guest checks
packet order and data, without establishing receiver audio quality or 1:1 parity.
