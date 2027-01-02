# Engineering notes

## Two separate programs

The India 8.11 file carries the application controller and a separate Linux payload. The application header in the pinned image describes a 31 MiB region beginning at `0x20100000`. The controller contains ARM startup code, the µITRON RTOS, and the original UI, touch, dimming and calibration code. The Linux device tree identifies `panasonic,gerdac-hwe` and a Cortex-A9. A Linux media sink by itself cannot establish display ownership. The app’s logical dimensions agree with the 840 × 480 source configuration and the [manual’s display specifications](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf#page=62).

The repository maintains three distinct build paths:

* **Material 07 ([NATIVE.md](NATIVE.md))** links the freestanding ARM32 Material Home application cooperatively into the pinned local India 8.11 stock controller image via `panel/port/avh811/` and `src/package/controller/native.rs` (`./build.sh receiver-native`, or `./build.sh receiver-image` without `AVH_BOARD`).
* **Material 06 ([RECEIVER.md](RECEIVER.md))** is the default `./build.sh` / `./build.sh receiver` target compiling Rust with `armv7a-none-eabi` into a vendor-free relocatable object with a separate C test caller ([the board interface](../panel/port/material_home.h), [the entry point](../panel/src/home/owner.rs)). `src/package/controller.rs` separately supports external full-board integration when `AVH_BOARD` supplies `application.elf` and `application.rom`.
* **Linux workbench 05 ([INSTALL.md](INSTALL.md), [RESTORE.md](RESTORE.md))** is the optional `./build.sh release` QEMU/VExpress Linux 3.14 lab image with Panasonic's original `/init`, BusyBox, `rcS`, GStreamer 0.10 adapter, and virtual wireless/audio fixtures.

## Native Material 07 controller link

The port in `panel/port/avh811/` targets the pinned India 8.11 `CVJ2791-G` (`/XNID`) controller. It leaves the reset vector, µITRON task tables and stacks, interrupts, stock allocator and `STSMNG` code, diagnostics, service RAM self-test, Linux payload, updater metadata, version and product trailer intact. Material changes memory use and timing on the stock UI path.

* **Image layout.** The link occupies the 2 MiB `0xFF`-filled XIP slot at `0x20e00000..0x21000000` (AVH offsets `0xd01a00..0xf01a00`). Five 32-bit words outside the slot connect Material to the controller. The constructor pointer at `0x00c15080` selects `avh_construct`, UI calls at `0x0031a414` and `0x0031a5a4` select `avh_dispatch` and `avh_drain`, and presentation calls at `0x0022e814` and `0x00231080` select `avh_present`.
* **Assembly checks.** `src/package/controller/native.rs` checks the ELF segments, `MATERIAL_SOURCE` and all 72 stock service addresses against `SERVICES`. It recalculates the 31 controller block word sums and checks all 37 sums. The undo check restores the five words and `0xFF` padding and requires a byte-for-byte match with the original file.
* **Boot reservation.** After `stock_constructor`, `avh_construct` checks for a zero initial `brk` and the expected linker bounds. One pre-kernel `stock_morecore(0x1d0038)` call must return `FIRST = 0xa11b0ec8` and leave `brk` at `RESERVED_END = 0xa1380f00` before Material initializes its RAM and publishes `state.cookie`. The 64 KiB from `LOCAL = 0xa11b0f00` to `STACK_TOP = 0xa11c0f00` holds data and a guarded 48 KiB stack. The `0x1c0000`-byte arena holds the 1,612,800-byte RGBA surface and 222,208 bytes of other heap. Material makes no late `stock_malloc` call. See [startup and memory checks](NATIVE-STARTUP.md).
* **Activation.** `reserved()` requires a valid cookie and `RESERVED_END <= brk <= LIMIT` (`0xa15effff`). Initial Home activation waits 2,000 ms (`STOCK_GRACE_MS`) and requires 1 MiB (`KEEP = 0x100000`) of unextended stock heap. Only `OPEN` binds `state.arena` to `STACK_TOP`. Touching factory Home during the grace window bypasses Material for that boot and leaves the arena pointer null. The reservation still leaves 2,552,064 bytes above `RESERVED_END` for stock.
* **Return to Pioneer.** Tapping **Pioneer** returns `MATERIAL_FACTORY` and switches to Pioneer mode until **Material UI** is tapped or **HOME** is held. Rust runs on the private stack via `avh_call` so `material_board_fault` can retire Material without unwinding across stock frames. `avh_present` writes to the validated inactive descriptor-9 display slot. The first frame of a grant swaps pixels so Pioneer’s picture can be restored at once. Later frames only write. Only `stock_present` flips pages.
* **[Touch and crop](NATIVE-TOUCH.md).** Compact mode displays columns 20–819 and adds 20 to touch X. Wide mode uses all 840 columns. Task 16 repeats Home touches every 125 ms (8 Hz), independently of Task 31’s 17 ms UI timer. The adapter cancels anomalous zero releases, ignores invalid holds through release and defers source feedback during presses. Deliberate lateral brightness drags allow 44 px of drift at the 32 px default. EQ presses preview immediately. Priority and partial redraw behavior remain unverified on hardware.
* **Task 31 service calls.** The stock UI task handles light, time, sound and source requests.
  * `light.h` ([LIGHT.md](LIGHT.md)) delegates explicit UI brightness and Sunlight requests to `stock_picture_adjust(4, step, 2)` (preserving stock thermal caps) and polls `stock_backlight_duty` and `stock_dimmer_mode` read-only without changing refresh rate or touching display registers.
  * `clock.h` polls `stock_datetime_get` read-only on Task 31 for local date/time and opt-in dimmer scheduling, falling back cleanly when unset, torn, or stale (> 90 s without a minute change).
  * `sound.h` reads live state on open without sending edits. It merges partial Custom1/Custom2 EQ and global subwoofer edits with stock values. Stage requires an explicit edit, permission and valid live readings. Editing one axis preserves the other. Network mode and rear subwoofer output allow balance only, even when centering. Bass Boost, Loudness, Auto level control and Sound Retriever each require an explicit change, valid feedback and permission. Both paths pace stock requests and drop denied edits without replay. Tone waits for exact feedback before sending the next field. Profiles and resets do not issue Stage or tone edits. See [native audio](NATIVE-AUDIO.md).
  * `sources.h` ([SOURCE-ROUTING.md](SOURCE-ROUTING.md)) dispatches eligible source switches unlocked on Task 31 (`avh_source_select`) and reads playback/projection status (`avh_source_playback`, `avh_source_projection`). Wired USB CarPlay and Android Auto status and handoff apply to existing, allowed sessions only (distinct from wireless projection, which is unconfigured and unsupported on stock 8.11; [NATIVE-WIRELESS.md](NATIVE-WIRELESS.md)). Unavailable sources fail closed; `state.return_home` sends `MATERIAL_HOME` on the next resume after pressing hardware Home.

Material preferences, including local preamp, stay in session RAM. Pioneer services can act on accepted edits. Their persistence and physical DSP response are unverified. Material sends no master volume or mute commands and provides no direct DSP routing, phone Atmos playback or wireless projection.

For the exact run, see [NATIVE.md](NATIVE.md). Check the package's `image.json` and `logs/native-assemble.log` for image identity and layout, `logs/native-check.log` for the candidate CPU scenarios, `logs/compact-stress.log` for ARM memory measurements and `logs/package-tests.log` for package tests. [BUILD.md](BUILD.md) explains the two capture paths and emulation limits.

**Keep `CVJ2791-G.avh.candidate` off USB.** It is not an installable update. CPU checks cannot establish cold boot, abnormal restart behavior, camera or call priority, updater acceptance or physical recovery. Neither file undo nor RAM retirement can restore a non-booting unit. [Independent recovery](RECOVERY.md) remains unverified.

### Stock CPU, MMU, and Task 31/30 execution checks

Read-only inspection of the pinned India 8.11 `CVJ2791-G` controller ROM and local ARM32 outputs established the following architectural facts; **physical hardware behavior remains unknown/unverified**, and no CPU clock, LCD clock, or IRQ changes are made:

* **CPU, CP15, and MMU permissions:** The controller runs on a Cortex-A9 in ARM SYS mode (`0x1f`, PL1) with `VBAR = 0x20100000` (all fault vectors hang in place), `ACTLR.SMP = 1` with SCU and L2 cache enabled before static constructors, and VFP enabled with boot-registered per-task/IRQ context save/restore (`[0xa0d91128] = 1`). The L1 MMU table (`TTBR0 = 0xa0000000`, all domains Manager) maps XIP `0x20000000..0x28000000` (covering Material's `0x20e00000..0x21000000` slot) as Normal write-through, main RAM `0xa0000000..0xa8000000` (`LOCAL` and arena) as Normal WBWA Shareable (`S = 1`), and both the framebuffer alias `0xa8000000..0xafc00000` (`0xa9a252e0`/`0xa9baeee0`) and `0x9c000000..0x9d000000` as Non-shareable Device. Material adds one Normal non-cacheable alias of the framebuffer at `0xb1a00000..0xb1e00000` ([startup checks and fallback](NATIVE-STARTUP.md)).
* **ISA, alignment, and atomics:** All C and Rust compiles to pure ARM32 soft-float with zero Thumb-16, zero VFP/NEON, and zero `sdiv`/`udiv` (Cortex-A9 lacks hardware IDIV). The one exception is the [hand-written pixel loops](#neon-pixel-loops). Also, and `avh_present` uses aligned 32-bit loads/stores on Device framebuffers. Stock startup inherits `SCTLR.A` from the bootloader. The native build uses strict alignment for Rust and passes `-mno-unaligned-access` to Clang for `controller.c`, `task.S` and `compact_harness.c`. `tools/native.sh` requires `llvm-readelf -A` to report `CPU_unaligned_access: Not Permitted` on those three objects and the linked `controller.elf`. Normal WBWA Shareable RAM with `ACTLR.SMP = 1` and SCU supports `LDREX`/`STREX`, though stock µITRON executes no `CLREX` in IRQ or task-switch paths; no IRQ changes are made, and presentation/render updates are handled separately in `present.h`.
* **Synchronous Task 31 presentation vs. Task 30 and stacks:** The static task table configures Task 30 (4 KiB stack, priority 83) and Task 31 (24 KiB stack, priority 83), activating both and shifting their priorities in lockstep (`83 <-> 50`). However, all 59 stock graphics command wrappers—including both `avh_present` call paths (`0x2032ce14`, `0x2032f680`)—invoke `0x20333154` synchronously on the caller's task (**Task 31**), while the sole sender to Task 30's mailbox 14 (`0x20333328`) has zero callers or table references in the 31 MiB controller ROM. Even under a hypothetical Task 30 call, the stock chain plus `avh_present`, `stock_present`, and IRQ/switch frames remains well within 4 KiB (~680 B). µITRON explicitly 8-byte-aligns allocated task stacks and performs no runtime TCB stack-bounds check that conflicts with preemption on `avh_call`'s 48 KiB private stack (`0xa11c0f00`).
* **Task 31 and timing boundaries:** Because `avh_present` executes synchronously on Task 31, never call stock UI services from `avh_present`, and keep any stock UI service that can flush presentation outside `state.busy`. Task 31's 17 ms stock UI loop timer is separate from the physical panel refresh rate (unknown; `refresh_millihz` stays `0`). Stock service calls use ARM32 AAPCS32 integer/pointer arguments with 4-byte-aligned entry points.

`src/package/controller.rs` remains available for external full-board links (`AVH_BOARD=<board-dir> ./build.sh receiver-image`), checking every byte of the ELF's load segments, verifying the embedded source ID, and rejecting uncovered changes. The host-side test changes data across all 31 blocks in memory and reconstructs the stock file without writing a test update to disk.

### NEON pixel loops

[pixels.S](../panel/port/avh811/pixels.S) holds the only VFP or NEON instructions in the controller. [kernel.rs](../panel/src/draw/kernel.rs) includes it and has an integer version of every loop.

| Symbol | Purpose |
| --- | --- |
| `avh_neon_probe` | Decides once whether the others may run |
| `avh_neon_span` | Horizontal gradient behind album art |
| `avh_neon_lerp` | Blend of two rows while scaling a cover |
| `avh_neon_blend` | One translucent color over a row, for ripples, pressed controls and new artwork |

The same file has `avh_copy_up` and `avh_copy_down`, which move rows with ordinary `LDM` and `STM`.

**Registers.** The loops may use only `d0`–`d7` and `d16`–`d31`. `d8`–`d15` belong to the caller under AAPCS, and no C or Rust code here saves them. Avoid saturating instructions, which change the sticky flag in `FPSCR`.

**Gate.** `application` in `controller.c` calls `material_native_simd` once, right after Rust starts. The loops stay off unless all of these hold:

1. `[0xa0d91128] == 1`. The stock kernel then saves VFP and NEON registers for every task and interrupt.
2. `CPACR & 0xc0f00000 == 0x00f00000`. Both coprocessors are open, with neither NEON nor `d16`–`d31` disabled.
3. `FPEXC` bit 30 is set.
4. `MVFR0 & 15 == 2`, which means 32 double registers.
5. `MVFR1` bits 8–11 and 12–15 are both nonzero, for NEON loads and integer math.

The result is in `avh_neon_on`. Host builds and user-mode tests never run the check.

**Checks.** `tools/neon-check.sh audit` disassembles the linked object and controller. It rejects VFP or NEON outside the four symbols above and any use of `d8`–`d15` inside them. `tools/neon-check.sh compare` runs both versions under `qemu-arm` on random rows and on full screens, with known values in `d8`–`d15`. The `neon-gate` scenario breaks conditions 1 to 3 one at a time and compares whole screens with the gate open and closed. `vm-native-test` confirms that the stock boot opens it. To add a loop, name it in `tools/neon-check.sh`, `tools/receiver.sh` and this table.

### Framebuffer copies

[present.h](../panel/port/avh811/present.h) moves the 840 × 480 canvas into the inactive slot in two ways.

* **Exchange.** The first frame of a grant saves Pioneer’s pixels in the canvas while drawing. If a camera, call or popup arrives before the flip, the original picture goes back immediately.
* **Write only.** Once a Material frame is on screen, the inactive slot holds nothing worth saving. Pixels go out through the write-combining window in aligned 16-byte bursts. Reads, restores and the **Material UI** pill always use the stock Device window. The copy ends with `dsb` and a Device readback before the flip. If it is interrupted, the slot is never flipped and Pioneer redraws it.

Rust reports up to three rectangles that changed since the last frame was collected. Each of the two display slots keeps its own three, because a change must reach both. Partial copies need the previous Material flip to be confirmed in the expected slot, and 16 tiles outside the changed area are compared on each frame. Any mismatch, missed frame, new grant or Pioneer draw copies the whole screen. So does a new page.

Within a page, Rust finds the changes in one of two ways.

* **Direct.** The playback position, the volume overlay, equalizer drags, pressed controls, ripples, switches and new artwork redraw only their own area. Tests compare each result with a complete render.
* **Checksums.** Anything else redraws the page. Rust keeps a 32-bit checksum for each 40 × 16 tile and reports the tiles that differ. A different tile goes unnoticed with a chance of about one in four billion. It would then show old pixels until something redraws it.

A sliding page still copies its 724 columns on every frame.

Material’s animation poll runs every 10 ms. The stock UI loop can still limit it to one frame per 17 ms. The `frame_copy` event in the [diagnostic export](../linux-dap/avh_diag.h) records how many frames used each path, the copy time, the time spent in Pioneer’s flip, the share of the screen copied and whether the window is active. Emulation proves pixels and ordering, not speed. Read this event from the receiver before claiming a frame rate.

### Display readback after a Material flip

This applies to the exchange path. While `state.busy` excludes Rust calls, `present.h` uses the top **7 KiB** of the idle 48 KiB private stack for 1,792 original 32-bit tile colors. The copy compares every pixel, including alpha. Uniform tiles use the saved color even if stock changes the display slot. Mixed tiles still read each pixel from the slot, so a stock write there can affect the restored canvas.

The `window-mapping`, `slot-damage` and `lost-partial-copy` scenarios cover the mapping, both slots and interrupted copies, with the new window and with the stock fallback. The `compact-priority-crop` fixture changes stock pixels after the flip at both gutters, the visible edges and the center. It checks that those writes survive and the full Rust canvas matches its input, including a mixed tile whose last pixel differs only in alpha. In an isolated seven-screen ARM comparison, all seven captures matched byte for byte and post-flip framebuffer reads fell from **2,822,400 to 857,190** 32-bit words (69.6%). These counts exclude the initial stock save and establish neither hardware timing nor panel refresh rate.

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

The block fields at each section header plus `0x58` are sums of little-endian 32-bit words with wrapping addition. The builder verifies all 37 and reconstructs the stock file byte for byte. Both the native Material 07 assembler (`src/package/controller/native.rs`) and the external full-board assembler (`src/package/controller.rs`) update only the application payload and its 31 sums, leaving the entire Linux component unchanged. When inserting the earlier Linux workbench 05 filesystem, the builder permits differences only in the Linux slot and its six corresponding sum fields. It checks the candidate again after writing it, verifies that replacing the original slot restores the original file and rejects oversized images. These tests establish structural consistency only; a device-specific updater, boot test, and independent recovery path ([RECOVERY.md](RECOVERY.md)) are still required before any hardware trial.

The builder in `src/stage.rs` preserves the 1,072 original filesystem entries, including the original init scripts. It adds the executable `/etc/init.d/S60material` to the directory scanned by rcS. It also adds `/opt/avh-lab`, the application binaries, the GStreamer adapter and header, examples, licenses and reference modules. A firmware search-path link points to the existing BCM4339 image. See `runtime-image.json` for the complete list.

Stock SquashFS uses gzip. The earlier Linux workbench image uses XZ and 128 KiB blocks to fit the same slot. `tools/xz.rs` verifies the stock SquashFS decompressor entry for ID 4 and executes its original ARM options, initialization and decode routines in Unicorn. Synthetic slab allocations, buffer heads and page arrays are local to the simulated CPU. Tests compare the output with liblzma for every XZ stream at both 1,024 and 4,096 bytes per input block. `src/compression.rs` rejects missing, overlapping, repeated or stale results. This tests decompression in isolation. It does not establish the bootloader's acceptance of the container.

The separate Linux guest runs upstream 3.14.19 on VExpress using a read-only copy of the actual runtime slot. The startup and interactive runs execute Panasonic's original `/init`, then BusyBox and rcS. An empty read-only temporary mount keeps the physical drivers off this other SoC. The integration run uses a separate initializer to exercise the isolated virtual radio, audio and installation fixtures. None of those fixtures are in the update. See [the startup and video path](STARTUP.md).

## Controls and display

* `panel/` renders an 840 × 480 Material interface with Roboto and a local subset of Material Symbols. `prototype/` contains the interactive HTML version. The shared catalog is `state/pages.json`. Its nine groups cover sound, spatial audio, speaker setup, display and touch, phone and Bluetooth, sources and radio, cameras, video and DVD, and system settings. Up to twelve favorites are stored in the profile.
* `avh-panel framebuffer` accepts a specifically selected Linux framebuffer, evdev device and local settings file. The adapter reads geometry, stride, pixel channels and touch ranges. Touch calibration offers a quick four-point correction and a 16-point grid. It can correct coordinate mapping. It cannot restore a failing digitizer or raise a hardware sampling rate.
* In the earlier Linux workbench, `avh-panel`'s optional backlight adapter writes to a named Linux backlight class, which has no established link to a physical Z5190BT backlight. For Material 07's native controller dimmer service adapter (`panel/port/avh811/light.h`), see [LIGHT.md](LIGHT.md). In the browser, dimmer changes affect the preview only. Picture and camera guides are examples. Vehicle-specific settings without hardware implementations remain stored preferences.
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

The file renderer requires fresh output paths. Streaming input is stereo interleaved signed 16-bit little-endian PCM. Output modes are `stereo`, `2.1`, `4.1` and `sub`. The five-channel order is front left, front right, sub, surround left and surround right. The live worker reloads a complete valid settings snapshot while keeping the requested channel count. The benchmark checks four host/ARM output pairs, channel counts and sample lengths. Floating-point test output can exceed 0 dBFS. Lower gain before listening. `avh-audio` is a standalone file/PCM tool with no direct Pioneer amplifier routing; for Material 07's native Task 31 EQ, subwoofer, Stage and tone controls, see [NATIVE-AUDIO.md](NATIVE-AUDIO.md).

### Local Dolby Atmos and stereo

The experimental OpenJOC path accepts local raw E-AC-3 JOC clips of up to 32 MiB. The player chooses the render layout when it opens a clip. In 5.1.4 the mixer combines the center with both fronts and folds each height channel into the corresponding cabin speaker. In 5.1 there are no height channels. Trims precede the cabin processing. The LFE channel follows the subwoofer route. Disabling that route mutes it. This local clip renderer does not connect to the receiver's physical speaker outputs.

The monitor emits interleaved 48 kHz signed 16-bit little-endian stereo. On a settings change the mixer crossfades over 1,920 frames (40 ms). A profile can also adjust width, ambience, rear delay, seat, media level and mute for stereo input. The browser can edit these preferences and preview stereo. The ARM monitor handles object decoding. These controls do not add a codec to a connected phone.

The local OpenJOC fixture covers a synthetic E-AC-3 JOC stream. A 5.1.4 render contains ten channels and 9,248 frames at 48 kHz. The cabin mix uses a separate 4.1 output. Apple Music Atmos over projection requires a compatible source, negotiated transport and vehicle renderer. The 8.11 CarPlay format utility returned 13 mono and 16 stereo formats across 64 individual flags, the Android channel helper accepted 1 and 2 and rejected 3 through 16, and `gerda_pcm.ko` caps Linux-to-DSP ALSA descriptors at 1–2 channels—ruling out multichannel phone projection on stock 8.11. See [NATIVE-AUDIO.md](NATIVE-AUDIO.md), [NATIVE-WIRELESS.md](NATIVE-WIRELESS.md), the CSV reports, and [WIRELESS.md](WIRELESS.md).
