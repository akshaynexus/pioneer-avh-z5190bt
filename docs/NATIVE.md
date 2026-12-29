# Material 07 · Native Home for the Pioneer AVH-Z5190BT

[Explore 69 screens](native/README.md) · [Find a setting](SETTINGS.md) · [Versioning & updater](VERSIONING.md) · [Build checks](#required-build-checks) · [Build locally](#host-prerequisites-x86-64-linux) · [Reconstruct the stock file](#reconstruct-the-pinned-stock-811-file-locally)

> [!WARNING]
> **Engineering build. Keep all outputs off USB.** Do not rename or install `CVJ2791-G.avh.candidate`. Physical cold boot, abnormal restart, camera and call priority, and recovery remain unverified. [Recovery limits](RECOVERY.md)

Material 07 links a dark Rust Home screen directly into the ARM32 controller in a local copy of [Pioneer India 8.11](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) for AVH-Z5190BT/XNID. You can inspect the UI and run its checks on a development PC without connecting a receiver.

## From Pioneer Home to Material and back

Material waits for **two uninterrupted seconds** on an eligible Pioneer Home screen. It checks the display buffers and waits out popups and service screens. Touching Pioneer Home during the wait keeps factory Home for that boot. In Material, tap **Pioneer** on Sources or the main Settings screen for the same result.

Selecting an available source hands the display to Pioneer. The hardware Home action brings back Pioneer Home, then Material starts on Sources after the wait. Popups, other windows and busy graphics can interrupt drawing. A three-second presentation timeout, stack guard failure or panic retires Material for the boot.

The [touch adapter](NATIVE-TOUCH.md) handles the full 840 × 480 surface and the center 800 × 480 crop with a 20-pixel offset. The stock Home input coordinator repeats held touches every 125 ms. LCD refresh remains unmeasured.

**Returning to Pioneer depends on a working kernel and UI task.** These controls cannot recover an interrupted update or a receiver that never reaches Home.

## Which settings reach Pioneer

All [61 settings pages](native/README.md#all-61-settings-pages) are available. The [Task 31 adapters](../panel/port/avh811/) read current values when available. Opening or resuming Material sends no sound or brightness changes. Leaving Material does not reverse earlier requests.

| Control | What the native code does |
| --- | --- |
| [Sources](SOURCE-ROUTING.md) | Opens available Bluetooth audio, Radio, USB or AUX through Pioneer. CarPlay and Android Auto require an existing, permitted wired USB session. Blocked or absent sessions show status only. |
| [Graphic EQ](NATIVE-AUDIO.md) | Reads the active Custom1 or Custom2 curve. Edits to the 13-band curve wait for confirmation and preserve untouched bands. |
| Subwoofer | Requests on/off, level, cutoff, phase and supported slopes. Changing cutoff preserves the slope. Unknown or unlisted slopes show no selection and survive reset. The three speaker shortcuts show level in dB, cutoff in Hz and local delay in ms. |
| Stage | Balance and fader require valid readings and permission. Network mode or rear output assigned to the subwoofer allows balance only. A single-axis edit preserves the other axis. Listening position and ambience stay local. |
| Tone | Bass boost, Loudness, Auto level control and Sound Retriever each send only the requested change. Missing readings and locked controls are labeled separately. Preamp stays local. |
| [Brightness](LIGHT.md) | Day starts at 48/48 and Night at 14/48. Sunlight temporarily requests 48/48. Pioneer applies its own thermal limit. The UI separates requested brightness from reported drive duty. |
| Clock | Reads Pioneer time without writing the receiver clock. An invalid reading or more than 90 seconds without a minute change hides the clock and pauses scheduling. Time offsets affect Material only. |

A detected lock during a Stage or tone press cancels the edit. Loading a sound profile or resetting preferences preserves live Stage and tone values and restrictions. Those actions can still change EQ and subwoofer settings. Display reset and active-source dimmer changes can request brightness. [See the control details](SETTINGS.md).

The [Dark and Sunlight comparison](LIGHT.md#dark-and-sunlight-under-the-same-simulated-limit) uses a **simulated 60% cap**. Both request 100% and report 60% after settling. All eight reference caps for this model are 100%. The test measures drive duty in emulation. Physical luminance, thermal response and panel refresh are unknown.

### Session and hardware limits

* Favorites (up to 12), tile order and local preferences stay in RAM for this boot. Pioneer’s retention of changes across restarts is unverified.
* Use Pioneer for transport, pairing, calls, steering controls, master volume and mute, Auto EQ measurement, receiver time and firmware information. Material sends no volume or mute commands.
* [Stock 8.11 has no enabled Wi-Fi or wireless projection](NATIVE-WIRELESS.md). The physical Wi-Fi chipset is unknown. Projection preferences in Material are local.
* Spatial and Atmos controls are preview settings only. Material has no active native mix path. The examined CarPlay, Android Auto and Linux-to-DSP ALSA paths carry one or two channels. Apple Music Dolby Atmos over projection is unsupported. Local E-AC-3 JOC decoding belongs to the separate offline tools.

## Controller changes and memory

The [assembler](../src/package/controller/native.rs) places Home in an unused 2 MiB slot in the 31 MiB controller payload of the 56,409,088-byte stock file. The link binds **72 stock services**. Outside the slot it changes **five integration sites** (one pre-kernel initializer, two UI-loop calls and two display calls) and 31 controller block sums. Reset, kernel task tables and stacks, the stock allocator, diagnostics, updater metadata, Linux payload and 8.11 trailer stay unchanged on disk.

[Startup](NATIVE-STARTUP.md) makes **one early reservation** with `stock_morecore(0x1d0038)` before tasks start. The exact range is checked before use. It includes alignment padding, 64 KiB of local storage including a 48 KiB stack, and a 1,835,008-byte arena including the 1,612,800-byte RGBA surface. Material makes no later stock allocation. Even opting out leaves the reservation in place, with 2,552,064 bytes available above it for Pioneer. First activation requires at least 1 MiB of unused stock heap.

Peak stock heap use on hardware is unknown. An abnormal restart could retain both a stale cookie and heap position. The runtime checks alone cannot prove the reservation is fresh.

## Required build checks

The [native build](../tools/native.sh) requires strict ARM alignment. It uses `-mno-unaligned-access` and checks the controller, task and compact harness objects and linked controller ELF with `llvm-readelf -A`. The CPU attribute must report unaligned access as **Not Permitted**.

All **19 [ARM controller scenarios](../tools/native-check.rs)** must pass. They cover brightness, clock, sound, sources, settings, touch and navigation, Home bypass, delayed input, interrupted gestures, graphics contention, stale frames, popups and camera priority, compact cropping, timeouts and clock wrap, low memory, guard faults, residual memory and service safety, and invalid display formats.

Use the logs from the package you are inspecting. Paths below are relative to `Builds/native-latest/`.

| Evidence | What to check |
| --- | --- |
| `image.json`, `logs/native-assemble.log` | Service addresses, controller size, all 37 block sums and byte-exact stock file reversal |
| `logs/native-check.log` | Individual controller cases, seven captures and scenario-specific stack and arena measurements |
| `logs/light-check.log`, `logs/sound-check.log`, `logs/sources-check.log` | Separate stock service tests for dimming, audio and routing |
| `logs/compact-stress.log` | [Compact ARM stress run](../panel/examples/compact_stress.rs) with page, choice and render counts, peak heap, non-surface bytes, remaining margin and stack use |
| `logs/encode-native.log`, `logs/compact-gallery.log` | Seven controller frames and 62 separate QEMU captures with demo inputs, including Home with a clock and all 61 detail pages |
| `logs/sections.txt`, `logs/controller.su` | Linked sections and compiler stack estimates per function |
| `logs/build-inputs.txt`, `logs/package-tests.log` | Build inputs and packaging tests |

The compact tests require at least 64 KiB of free arena space and at most 40 KiB of stack use. The stress run includes all 12 Favorites and repeated suspension and resumption.

### Measured results

One Material 07 engineering build passed all **19 ARM scenarios**, including the audio permission and daylight checks. All **122 package checksums** matched. The controller occupied 1,161,712 bytes of its 2 MiB slot. All 37 block sums matched, and [local reconstruction](#reconstruct-the-pinned-stock-811-file-locally) reproduced the original India 8.11 file byte for byte.

The compact ARM stress run covered **61 pages and 71 choice lists in 1,029 renders**. Peak heap use was 1,705,964 bytes, including 93,164 bytes beyond the drawing surface. That left 129,044 bytes free in the arena. Stack use peaked at 16,388 bytes out of 49,152. These measurements apply to the tested build and the compact stress run only.

The emulator cannot establish physical boot, LCD and touch behavior, speaker output, source switching, steering controls, reverse camera or hands-free call priority, persistence or recovery.

## Build and offline rebuild from `source.zip`

### Host prerequisites (x86-64 Linux)

* Rust stable (`rustc`, `cargo`, `rustup target add armv7a-none-eabi`), Clang with ARM support, LLD, LLVM (`llvm-objcopy`, `llvm-size`, `llvm-nm`, `llvm-readelf`), GNU make 4.3+, Bash, `util-linux` (`flock`), GNU coreutils/findutils/diff/grep/awk/sed, `jq`, `zip`, `unzip`, `bsdtar` (libarchive), and `qemu-arm` (plus `curl` when fetching inputs online).
* Local inspection tools (`tools/get-tools.sh --inspect-only`) extract pinned x86-64 Arch packages under `tools/` and expect compatible host shared libraries.

### Standard build (networked or cached)

```sh
rustup target add armv7a-none-eabi
./build.sh receiver-native
(cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
```

Optionally set the build and ARM scenario worker counts with `JOBS=32 AVH_NATIVE_JOBS=4 ./build.sh receiver-native`.

Running `./build.sh receiver-image` without `AVH_BOARD` builds the same native target. Setting `AVH_BOARD` to a board directory runs the external full-board integrator assembler ([RECEIVER.md](RECEIVER.md#when-a-complete-board-build-exists)).

`Builds/native-latest/` contains `source.zip` (editable project source without vendor firmware), `CVJ2791-G.avh.candidate` (keep off USB), `image.json`, `controller.elf`, `controller.bin`, `DO-NOT-FLASH.txt`, `SHA256SUMS`, `logs/`, and emulated captures under `screens/` and `screens/details/`.

### Offline rebuild from `source.zip`

`source.zip` excludes vendor files, downloaded tool packages, and Cargo crate archives. For a fully offline rebuild, prepare the following inputs.

1. Install the host toolchain above and ensure the locked crates from `Cargo.lock` are already cached in `CARGO_HOME` (pre-fetched with `cargo fetch --locked` or provided through a local Cargo vendor directory).
2. Populate an `AVH_CACHE` directory with **six pinned files**.
   * Three files from `tools/get-firmware.sh` — `CVJ2791-G.zip` (extracts `CVJ2791-G.avh`, `CVJ2791-G.md5`, and `Readme.txt`), `Pioneer-update-instructions.pdf`, and `Pioneer-AVH-Z5190BT-manual.pdf`.
   * Three files from `tools/packages.txt` — `binwalk-3.1.0-2-x86_64.pkg.tar.zst`, `squashfs-tools-4.7.5-1-x86_64.pkg.tar.zst`, and `unicorn-2.1.4-2-x86_64.pkg.tar.zst`.
3. Extract `source.zip` into a fresh directory and build with network fallback disabled.

```sh
unzip -q source.zip -d rebuild
cd "rebuild/Pioneer firmware"
AVH_CACHE="/path/to/avh-cache" AVH_STRICT_OFFLINE=1 CARGO_NET_OFFLINE=true ./build.sh receiver-native
(cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
```

### Reconstruct the pinned stock 8.11 file locally

After a successful native build, run these commands from the project root. The original `firmware/` directory is optional.

```sh
cargo run --offline --locked --release -p pioneer -- native-original
(cd Builds/AVH-Z5190BT-8.11-stock-reconstructed-f7521771fb45 && sha256sum --check SHA256SUMS)
```

This reads the completed local `Builds/native-latest/` and writes `CVJ2791-G.avh`, `STOCK-RECONSTRUCTION.txt` and `SHA256SUMS` under `Builds/AVH-Z5190BT-8.11-stock-reconstructed-f7521771fb45/`. For the tested build, the reconstructed 56,409,088-byte file matched the pinned India 8.11 original byte for byte. Both files had SHA-256 `f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`.

This verifies local file reversal only. It provides no backup of the receiver’s installed version, downgrade, same-version reinstall or proven physical recovery. Keep reconstructed files off USB.

The physical unit’s suffix and current version are unknown. Use Pioneer to check the installed version. [Official stock verification and update instructions](FLASHING.md) apply only to [Pioneer India’s unmodified 8.11 download](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) for a confirmed AVH-Z5190BT/XNID running an older version. See [recovery limits](RECOVERY.md).

## Other build targets

* `./build.sh` or `./build.sh receiver` builds the [vendor-free Material 06 kit](RECEIVER.md) in `Builds/receiver-latest/` with a relocatable ARMv7-A object, C header, settings reference, source archive, reports and [90 historical captures](receiver/README.md).
* `./build.sh release` builds [Linux workbench 05](INSTALL.md) in `Builds/latest/`. Its QEMU/VExpress Linux 3.14 environment, GStreamer, virtual wireless and audio tests and [local restore](RESTORE.md) are separate from the native controller.
