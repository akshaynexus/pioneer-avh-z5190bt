# Material 06 · Portable receiver application kit

**Vendor-free relocatable application for board integration. Keep it off USB.** This guide covers the default `./build.sh` / `./build.sh receiver` output (`Builds/receiver-latest/`): a standalone ARMv7-A object, its C interface, editable source, test results and 90 real renders of the app with no Pioneer firmware files inside.

* Looking for the **native Material 07** link into the pinned local India 8.11 stock controller image (`./build.sh receiver-native`, `Builds/native-latest/`)? See [NATIVE.md](NATIVE.md), [SOURCE-ROUTING.md](SOURCE-ROUTING.md), [LIGHT.md](LIGHT.md), [NATIVE-AUDIO.md](NATIVE-AUDIO.md), and [NATIVE-WIRELESS.md](NATIVE-WIRELESS.md).
* Looking for physical rollback and failure-recovery limits? See [RECOVERY.md](RECOVERY.md) and [FLASHING.md](FLASHING.md).
* Looking for the earlier QEMU/VExpress **Linux workbench 05** (`./build.sh release`, `Builds/latest/`)? See [INSTALL.md](INSTALL.md) and [RESTORE.md](RESTORE.md).

## Build it

On Linux use Rust stable with Cargo, GNU make 4.3+, Bash, util-linux, GNU coreutils and findutils, GNU diff, grep, awk, jq, zip and unzip. Install Clang with ARM support, LLD, LLVM (including llvm-objcopy, llvm-size and llvm-nm) and qemu-arm from QEMU user mode. The tested host has Rust 1.100.1. The first build resolves Cargo.lock.

```sh
rustup target add armv7a-none-eabi
./build.sh receiver
cd Builds/receiver-latest
sha256sum --quiet --check SHA256SUMS
cat receiver.json
```

`./build.sh` defaults to `receiver`. It uses the available CPUs or the `JOBS` override. GNU make runs the target and host builds under a shared job limit. This target does not fetch a Pioneer image or compile a guest kernel. The native Material 07 local controller link is built with `./build.sh receiver-native` (`Builds/native-latest/`), and the earlier Linux workbench 05 remains available through `./build.sh release` (`Builds/latest/`).

The application archive is named `Builds/AVH-Z5190BT-Material06-<id>-application.zip`. Its identifier covers the manifest. To rebuild from the included `source.zip`, extract it into an empty folder, enter `Pioneer firmware` and run the same build. `tools/source.sh --digest` gives the source fingerprint. Only the listed source inputs are included. The fingerprint is recorded in the object as the 64 ASCII bytes of `MATERIAL_SOURCE`. It identifies inputs and is independent of any vendor authorization.

## What is inside

* `application/material-home.o` contains the freestanding Rust application for little-endian ARMv7-A, AAPCS32 soft-float calling convention. It handles navigation, rendering, touch gestures, audio processing and preferences without Linux. It contains no reset vector, device addresses or board initialization.
* `application/material_home.h` documents the C interface. `material_run` is the task entry point. The board provides `material_board_fault`. The toolchain can list `__aeabi_unwind_cpp_pr0` in exception table metadata. The independent executable must link without unresolved calls.
* `screens/` contains the ARM application’s 840 × 480 output. `verification/` records exported and imported symbols and the capture results. `receiver.json` lists the exact build, test and hardware status.
* `source.zip` contains the full project including the assembly tool, source gallery and licenses. Vendor images, personal settings, tokens and generated binaries stay outside this source archive.

## Daily controls

The five navigation shortcuts stay available on each source screen. Bluetooth audio and USB show the source owner’s title, artist, position, playback state and available controls. Scrub the progress bar to preview a position. Releasing asks the player to seek. Radio can display six presets per reported band and issue tuning, station search, band and recall commands. AUX uses local level and mute with playback on the external device. An unavailable service shows a disconnected view. The sample tracks and frequencies in the gallery come only from the capture program.

Tap a frequency on the EQ to fine-tune it. Drag vertically from the curve for a relative adjustment. Movement below the threshold stays a tap, moving sideways cancels a drag, and one release gives one undo step. EQ, subwoofer, brightness, calibration, presets and favorites use the same profile.

**Display → Sunlight** temporarily uses a white high-contrast palette and the maximum day request. Exit restores the stored choice. Night mode and headlights cancel the override, and a manual brightness edit applies the new setting. The override itself is never saved. The displayed request is independent of any measured brightness or refresh speed.

## Board integration

The controller owns the display layer, touch queue and receiver services. Linux runs separately. The [Material 07 link](NATIVE.md) in `panel/port/avh811/` targets the pinned India 8.11 controller. It uses stock services for [brightness](LIGHT.md), [EQ, subwoofer, Stage and tone](NATIVE-AUDIO.md) and [source routing](SOURCE-ROUTING.md). Its CPU checks do not establish hardware operation. Keep the native candidate off USB.

The following steps apply to **portable Material 06**. Its vendor-free kit leaves Pioneer addresses, startup vectors and board files to the external integrator.

1. Link the ARM object into a compatible board build. Reserve a permanent private, 16-byte-aligned arena of at least 6 MiB. Call `material_memory` once. Provide a nonreturning `material_board_fault` which yields the layer to independent board supervision without reentering the app or allocating memory. Reserve task stack, display buffers and a separate 64 KiB profile scratch buffer outside the arena. The recorded peak is a test measurement.
2. Initialize `material_port` with the ABI, size, callbacks and context from the header. Load profile bytes into scratch or use length zero for defaults. Pass local minutes since 1970, up to 2099, and an illumination state. Run `material_run` from one task. Keep all buffers and callbacks live until return. Do not call this code from interrupt context.
3. The board’s `next` callback fills a message. Put a grant on the queue only after display ownership is confirmed. For touch messages use the grant’s focus token, native x and y in `first` and `second`, and a wrapping monotonic millisecond timestamp in `ms`. Keys use zero coordinates. A new grant has a fresh token. Events from the previous grant cannot commit changes.
4. Handle the `output` flags. For `MATERIAL_FRAME` use `material_blit` with the supplied focus, frame token, buffer capacity and row stride. Choose RGBA, BGRA, RGB565 LE, BGR565 LE or packed BT.601 UYVY 4:2:2. Use a row stride in bytes, at least 3,360 for the 32-bit formats and 1,680 otherwise. Do cache management and presentation on the board. Recheck ownership before presenting. Return `MATERIAL_STALE` if ownership was revoked. Do not draw over a camera, call, warning or priority source. The board hides the layer immediately, discards queued pixels and sends `MATERIAL_RELEASE`. `hide` must tolerate repeated calls.
5. Route `MATERIAL_SELECT_SOURCE` and `MATERIAL_POLICY` requests through board services. The policy value uses 1 for Apple or 2 for Android in the low byte and bit 8 for admission. A `MATERIAL_PHONE` event uses the current focus token and packs configured, allowed, active and step into successive low-to-high bytes of `first`. The service is the authority on connection state. A missing service reports offline. A Wi-Fi firmware file does not prove a populated radio, usable calibration or wireless projection.
6. For `MATERIAL_TIME` supply local minutes and the lights value in `first` and `second`. `MATERIAL_LIGHT` reports a requested percentage. The owner applies brightness within panel limits. Dark is the default palette. The day profile requests 48/48. A `MATERIAL_DISPLAY_REPORT` message with the current focus carries actual backlight from 0 to 100 (or UINT32_MAX for unknown) and measured refresh in millihertz (or zero for unknown). No PWM, timing or refresh register is programmed here.
7. Queue `MATERIAL_FLUSH` after a pause in edits. `store` must commit settings atomically and preserve the last good copy on error. `MATERIAL_EXIT` hides the layer and flushes dirty preferences. Quiesce audio before stopping. The caller handles errors and recovery. The low-level lifecycle functions in the header are also available for an existing event loop. Use one ownership model at a time.

### Source and settings interface

* Handle `MATERIAL_SELECT_SOURCE` as an explicit request to select a source. `MATERIAL_QUERY` only asks for current status after a display grant or profile change. For Bluetooth audio, radio, USB and AUX, echo `session` and `source` in a `material_now` record and change the nonzero `item` on each new track, input or station. Send a complete snapshot through the port mailbox with `MATERIAL_PLAYBACK` and the current focus token. Zero-initialize unused fields. Invalid metadata cannot update the app.
* Interpret `transport` and `argument` only on a `MATERIAL_TRANSPORT` output. Verify the focus token, source, session and item at dispatch. The app never assumes a command succeeded. Report the resulting state through the same playback interface. A stale source session is discarded. Track changes cancel outstanding gestures. Position updates preserve an active seek.
* For physical media keys, the owner sends the named events in `enum material_keys`. Track keys use the session and item displayed when the key was pressed. Previous and next request station search on the tuner. The three local level and mute events take two zero arguments and affect the PCM mix. The owner handles actual vehicle button decoding and amplifier volume.
* The 145 entries in `application/settings.json` include keys, types, options and ranges. Call `material_setting` with the current revision and an exact ID to read a signed setting without parsing a profile. Choices are zero-based. The stored setting remains independent of temporary Sunlight. Read the effective request from the status report. If a revision expires, discard the partial set and start again. Receiver-only status rows and actions are excluded.
* Physical source availability, Bluetooth pairing and calls, steering controls, powered amplifiers, camera, video and DVD behavior remain the responsibility of the receiver. A recorded preference is not evidence that a device has applied it. Do not use this app as the safety arbiter.

## Sound

`material_audio_prepare` accepts a sound revision, 44100 or 48000 Hz, input channels and output channels. Prepare off the audio thread at startup or on `MATERIAL_SOUND`. Edits to the same stream crossfade over 40 ms. If several edits arrive during a fade, the current fade completes and the latest pending edit follows. The control task reclaims old buffers. `material_audio` takes separate interleaved signed 16-bit PCM buffers, sample counts and 1–2048 frames. The audio thread performs no allocation. If it reports busy, the owner must handle the block without blocking the audio deadline.

Use stereo input or **already decoded** 5.1 or 5.1.4 channels in FL, FR, FC, LFE, Ls, Rs, TFL, TFR, TBL, TBR order. Omit the last four channels for 5.1. Match the speaker render setting to the input. Output is stereo or FL, FR, LFE, Ls, Rs. Spatial controls mix decoded channels into the available speakers. This application cannot turn Apple Music’s projected stereo into object audio or provide a licensed Atmos decoder. The separate Linux player has a local-file JOC experiment. No physical amplifier, wireless session or phone audio has been verified.

## What the checks establish

The independent C caller in `panel/tests/receiver_link.c` links the delivered ARM object and supplies memory, a clock and callbacks. `panel/examples/receiver_capture.rs` sends real coordinates, inspects responses and saves the returned pixels. The test executes ARM instructions with qemu-arm and uses no virtual Pioneer system. The C caller stays outside the deliverable object. Rust tests also exercise choice lists, tap filtering, EQ sweeps, saved state, channel routing and error paths. If expected images differ, the build saves fresh screens in a new directory under `out` for review before publishing.

## When a complete board build exists

Running `./build.sh receiver-image` **without** `AVH_BOARD` runs the cooperative **Material 07** native link against the pinned local India 8.11 image (`./build.sh receiver-native`, publishing `Builds/native-latest/`; see [NATIVE.md](NATIVE.md)).

Setting `AVH_BOARD=<board-dir> ./build.sh receiver-image` instead invokes the full-controller integrator assembler (`src/package/controller.rs`) for the [Pioneer India 8.11 reference](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/). The presumed `/XNID` suffix and installed version must still be checked on the unit. That full-board mode requires both of the following outputs from an external board build:

* `application.elf` must be a static ARM32 little-endian executable with symbols, startup code at the reference base 0x20100000, the Material task, its matching source tag and a fault handler. Preserve the public entry points and source tag when linking.
* `application.rom` must be the matching 31 MiB controller image including board startup, tasks, drivers, resources and the unchanged product and version trailer. Each changed byte must belong to a loadable segment and all file-backed segments must match the ROM. All other bytes must match the reference. Renaming or padding a relocatable object cannot produce these inputs.

The assembler checks the pinned stock file, replaces the complete application region, updates 31 block sums, validates all 37 sums, reads the result back and checks reconstruction of the original file. It leaves the Linux payload and version unchanged. It emits no AVH without the linked board inputs. Even successful structural checks cannot establish execution, hardware compatibility, update acceptance or rollback.

**There is no qualified custom USB installation or downgrade path.** The [official guide](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2) applies strictly to Pioneer's own matching unmodified release ([FLASHING.md](FLASHING.md)). Before any physical trial, confirm the receiver’s label and installed version, establish an independent recovery method for a dead or non-menu unit ([RECOVERY.md](RECOVERY.md)), then verify cold boot, touch, camera and call priority, audio, ignition cycles and restoration on a service bench. A local byte comparison or in-memory UI handback cannot restore a dead receiver.
