# Rendering local JOC music for Pioneer USB playback

For a raw, unencrypted 48 kHz E-AC-3 JOC file up to 32 MiB, render the music on
the computer before playback. Use a new output filename.

```sh
cargo build --release --locked -p avh-audio --features joc
OPENJOC_POINT_PANNING=objects target/release/avh-audio joc-usb track.ec3 track.wav
```

The [OpenJOC speaker renderer](https://github.com/chyinan/OpenJOC/blob/v0.23.0/docs/JOC_SPATIAL_BRIDGE.md)
reconstructs the JOC signal and projects supported object positions onto front
left and right. The environment setting requires a supported binding. With
automatic selection instead, some streams use a compatibility mix. The command
reports whether it observed object panning, since the metadata entry count
alone includes beds and inactive slots. This is an experimental open decoder.
No certification or bit-for-bit match to a commercial renderer is claimed.

The WAV contains 16-bit stereo LPCM with 1 dB headroom. The stock USB player
handles the transport, volume and audio focus. The file contains the audible
stereo result, with no remaining objects or discrete rear/height channels.
Pioneer's own routing feeds the installed speakers. No second process opens
the ALSA device. The [manual](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf)
lists USB LPCM WAV through 48 kHz. The input command does not demux containers,
decode TrueHD or access streaming services.

## What was verified

* Two [synthetic inputs](../fixtures/openjoc/POSITIONS.md) differ only in object
  coordinates. The signal changes sides with identical active-channel samples
  and silence on the other side. The unit tests also check the WAV format,
  decoder tail, invalid input and incomplete timelines.
* With a local extracted India 8.11 root filesystem, run
  `tools/test-joc-usb.sh /path/to/rootfs` after the host build. Under
  `qemu-arm -cpu cortex-a9`, the stock GStreamer 0.10 `playbin2` selected
  `wavparse` and delivered the exact samples to a file sink for both positions.
  The same comparison passed on 32 consecutive access units per position,
  49,184 stereo frames including the 32-frame limiter drain. The physical
  USB browser, amplifier, speaker wiring and controls remain untested.
* In a separate test, FFmpeg remuxed synthetic JOC into an MP4 container with
  an M4A extension using stream copy. Stock `qtdemux` returned the original bytes,
  but `playbin2` stopped with `Missing element: audio/x-eac3 decoder`.
  This proves Linux can demux a supplied file. It does not establish that the
  controller's browser will offer that track. No player plugin is installed.

## ARM budget

A speed build of the pinned OpenJOC 0.23.0 used the `arm-lab` profile with
optimization level 3, Cortex-A9 and NEON, targeting `armv7-unknown-linux-musleabihf`.
A QEMU plugin counted instructions in executed translation blocks for
`joc-usb`. Subtracting a four-unit run from a 32-unit run removes startup and
drain overhead. Each extra unit contributes 1,536 frames at 48 kHz, for a
0.896-second difference. Both streams had 16 metadata slots, five active points
and continuous sequence counts.

| JOC downmix index | 4 units | 32 units | ARM instructions per audio second |
| --- | ---: | ---: | ---: |
| 2 | 268,426,809 | 2,003,212,129 | 1.94 billion |
| 3 | 329,559,723 | 2,499,764,488 | 2.42 billion |

The index-3 case needs roughly 77.5 million instructions per 32 ms period.
Tracing guest memory calls on that 256 KiB input showed around 10.2 MiB peak
additional mappings and 3,804 mmap calls. This excludes the executable,
initial stack and other applications. Longer clips also occupy input and index
memory. The decoder allocates during rendering and cannot run in the ALSA
write callback. A separate experimental build with OpenJOC 0.24.1 and local
FFT changes measured 0.51–0.57 billion instructions per audio second on the
same inputs with float output. Those changes are outside this build.

Instruction counts measure work, not clock cycles or available CPU. No
sustained on-device deadline or memory margin has been demonstrated alongside
Pioneer's player. Native real-time JOC playback remains unverified.
