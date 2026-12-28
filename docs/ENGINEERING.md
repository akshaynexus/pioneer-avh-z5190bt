# Engineering notes

## Two separate programs

The India 8.11 file carries the application controller and a separate Linux payload. The application header in the pinned image describes a 31 MiB region beginning at 0x20100000. The controller contains ARM startup code and the original UI, touch, dimming and calibration code. The Linux device tree identifies `panasonic,gerdac-hwe` and a Cortex-A9. A Linux media sink by itself cannot establish display ownership. The app’s logical dimensions agree with the 840 × 480 source configuration and the [manual’s display specifications](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf#page=62).

[Material 06](RECEIVER.md) is the freestanding replacement application. The default build compiles Rust with `armv7a-none-eabi` and keeps the C caller separate from the application object. The caller returns pixels and commands so that the scripted tap path exercises the delivered binary. No physical reset vector, undocumented hardware address or fabricated driver is inserted into the app. Check [the board interface](../panel/port/material_home.h) and [the entry point](../panel/src/home/owner.rs).

`src/package/controller.rs` checks a board-linked ELF against every byte of its load segments, verifies the embedded source ID and rejects changes in uncovered regions. A complete board build supplies startup, device support and the working application. A valid container cannot prove that the reset path starts the UI or that the receiver accepts another 8.11 update. The host-side test changes data across all 31 blocks in memory and reconstructs the stock file. It never writes a test update to disk.

## Firmware container

The input is the extracted Indian `CVJ2791-G.avh`, 56,409,088 bytes. SHA-256 is `f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`. See `src/package.rs` for all assumptions. All offsets below are absolute byte offsets in that exact file. Ends are exclusive.

| Region | Offset | Behavior |
| --- | --- | --- |
| Section descriptors | `0x1c8` and `0x1e8` | Original offsets and lengths retained |
| Application header and payload | `0x800` and `0x1a00` | Original 31 blocks of 1 MiB |
| Linux header and payload | `0x1f01a00` and `0x1f02a00` | Six blocks of up to 4 MiB, including the partial final block |
| Device tree | `0x225ea00` | Preserved |
| Linux filesystem slot | `0x225f400` to `0x354b400` | 19,841,024 bytes including alignment |
| Following payload | `0x354b400` to end | Preserved |

The block fields at each section header plus `0x58` are sums of little-endian 32-bit words with wrapping addition. The builder verifies all 37 and reconstructs the stock file byte for byte. The separate Material 06 assembler replaces the complete application payload only when board inputs are supplied. It leaves the entire Linux component unchanged. When inserting the Linux workbench filesystem, it permits differences only in the slot and the six corresponding Linux sum fields. It checks the candidate again after writing it, verifies that replacing the original slot restores the original file and rejects oversized images. These tests establish structural consistency. Only a device-specific updater and boot test can determine acceptance.

The builder in `src/stage.rs` preserves the 1,072 original filesystem entries, including the original init scripts. It adds the executable `/etc/init.d/S60material` to the directory scanned by rcS. It also adds `/opt/avh-lab`, the application binaries, the GStreamer adapter and header, examples, licenses and reference modules. A firmware search-path link points to the existing BCM4339 image. See `runtime-image.json` for the complete list.

Stock SquashFS uses gzip. The earlier Linux workbench image uses XZ and 128 KiB blocks to fit the same slot. `tools/xz.rs` verifies the stock SquashFS decompressor entry for ID 4 and executes its original ARM options, initialization and decode routines in Unicorn. Synthetic slab allocations, buffer heads and page arrays are local to the simulated CPU. Tests compare the output with liblzma for every XZ stream at both 1,024 and 4,096 bytes per input block. `src/compression.rs` rejects missing, overlapping, repeated or stale results. This tests decompression in isolation. It does not establish the bootloader's acceptance of the container.

The separate Linux guest runs upstream 3.14.19 on VExpress using a read-only copy of the actual runtime slot. The startup and interactive runs execute Panasonic's original `/init`, then BusyBox and rcS. An empty read-only temporary mount keeps the physical drivers off this other SoC. The integration run uses a separate initializer to exercise the isolated virtual radio, audio and installation fixtures. None of those fixtures are in the update. See [the startup and video path](STARTUP.md).

## Controls and display

* `panel/` renders an 840 × 480 Material interface with Roboto and a local subset of Material Symbols. `prototype/` contains the interactive HTML version. The shared catalog is `state/pages.json`. Its nine groups cover sound, spatial audio, speaker setup, display and touch, phone and Bluetooth, sources and radio, cameras, video and DVD, and system settings. Up to twelve favorites are stored in the profile.
* `avh-panel framebuffer` accepts a specifically selected Linux framebuffer, evdev device and local settings file. The adapter reads geometry, stride, pixel channels and touch ranges. Touch calibration offers a quick four-point correction and a 16-point grid. It can correct coordinate mapping. It cannot restore a failing digitizer or raise a hardware sampling rate.
* The optional backlight adapter writes to a named Linux backlight class, scaled to its reported maximum. No connection between a physical Z5190BT backlight and this interface is established. In the browser, dimmer changes affect the preview only. Picture and camera guides are examples. Vehicle-specific settings without hardware implementations remain stored preferences.
* The Z5190BT maps to class 4, variant 2. The display defaults in the stock profile already contain maximum values. Dimmer step 48 requests 100, and the examined path rejects requests above 100. Raising the display duty limit without a board rating is unsupported. The daylight layout favors contrast and a separate daytime setting. Physical sunlight readability still needs a luminance and hardware check.
* The stock CarPlay configuration reports 840 × 480 at 30 frames per second. This value describes incoming projected video. LCD refresh, touch sampling and end-to-end input delay are separate measurements. The analysis did not establish a higher safe panel mode.

## Audio

`controls/src/dsp` implements the signal processing used by the ARM app and WebAssembly. `audio/` provides WAV, streaming PCM and local JOC paths. Two profile slots share the settings format. The mixer supports a 13-band EQ from 50 Hz to 12.5 kHz, balance, fader, level, delay, front/rear high-pass filters, 25–250 Hz subwoofer cutoffs, phase, gain and spatial width. A stereo effect cannot recover discrete objects from a stereo mix.

```sh
target/release/avh-audio tune stereo.wav fixtures/avh-settings.json A 4.1 mix.wav
target/release/avh-audio stream fixtures/avh-settings.json 48000 4.1 < stereo.pcm > cabin.pcm
target/release/avh-audio joc fixtures/openjoc/timestamps.ec3 5.1.4 local.wav
target/release/avh-audio cabin fixtures/openjoc/timestamps.ec3 fixtures/avh-settings.json A cabin.wav
target/release/avh-audio monitor fixtures/openjoc/timestamps.ec3 fixtures/avh-settings.json > monitor.pcm
```

The file renderer requires fresh output paths. Streaming input is stereo interleaved signed 16-bit little-endian PCM. Output modes are `stereo`, `2.1`, `4.1` and `sub`. The five-channel order is front left, front right, sub, surround left and surround right. The live worker reloads a complete valid settings snapshot while keeping the requested channel count. The benchmark checks four host/ARM output pairs, channel counts and sample lengths. Floating-point test output can exceed 0 dBFS. Lower gain before listening. This is a file and PCM path with no direct Pioneer amplifier routing.

### Local Dolby Atmos and stereo

The experimental OpenJOC path accepts local raw E-AC-3 JOC clips of up to 32 MiB. The player chooses the render layout when it opens a clip. In 5.1.4 the mixer combines the center with both fronts and folds each height channel into the corresponding cabin speaker. In 5.1 there are no height channels. Trims precede the cabin processing. The LFE channel follows the subwoofer route. Disabling that route mutes it. Physical speaker outputs remain disconnected.

The monitor emits interleaved 48 kHz signed 16-bit little-endian stereo. On a settings change the mixer crossfades over 1,920 frames (40 ms). A profile can also adjust width, ambience, rear delay, seat, media level and mute for stereo input. The browser can edit these preferences and preview stereo. The ARM monitor handles object decoding. These controls do not add a codec to a connected phone.

The local OpenJOC fixture covers a synthetic E-AC-3 JOC stream. A 5.1.4 render contains ten channels and 9,248 frames at 48 kHz. The cabin mix uses a separate 4.1 output. Apple Music Atmos over projection requires a compatible source, negotiated transport and vehicle renderer. The 8.11 CarPlay format utility returned 13 mono and 16 stereo formats across 64 individual flags. The Android channel helper accepted one and two and rejected three through sixteen. Those observations do not prove a multichannel phone path. See the CSV reports and [wireless notes](WIRELESS.md).
