# Material 07 · Native Home for the Pioneer AVH-Z5190BT

[Explore 73 screens](native/README.md) · [Find a setting](SETTINGS.md) · [Versioning & updater](VERSIONING.md) · [Build checks](#required-build-checks) · [Build locally](#host-prerequisites-x86-64-linux) · [Reconstruct the stock file](#reconstruct-the-pinned-stock-811-file-locally)

> [!WARNING]
> **Engineering build. Keep all outputs off USB.** Do not rename or install `CVJ2791-G.avh.candidate`. Physical cold boot, abnormal restart, camera and call priority, and recovery remain unverified. [Recovery limits](RECOVERY.md)

Material 07 links a dark Rust Home screen directly into the ARM32 controller in a local copy of [Pioneer India 8.11](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) for AVH-Z5190BT/XNID. You can inspect the UI and run its checks on a development PC without connecting a receiver.

## From Pioneer Home to Material and back

Material takes over after **two uninterrupted seconds** on an eligible Pioneer Home screen. The timer restarts after a window change. Touching Pioneer Home during the startup wait bypasses Material for that boot. The **Pioneer** button inside Material switches interfaces without setting that bypass.

From factory Home or its expanded source grid, tap **Material UI** or hold **HOME** to return. Material keeps its own player for ordinary supported sources. Composite [AV](NATIVE-VIDEO.md#composite-av) is selected in Material and its picture opens in Pioneer on request. Live camera video, microphone measurement, projection, priority windows and installation still use the appropriate receiver service. A three-second presentation timeout, stack guard failure or panic retires Material for the boot.

The [touch adapter](NATIVE-TOUCH.md) handles the full 840 × 480 surface and the center 800 × 480 crop with a 20-pixel offset. The stock Home input coordinator repeats held touches every 125 ms. LCD refresh remains unmeasured.

**Returning to Pioneer depends on a working kernel and UI task.** These controls cannot recover an interrupted update or a receiver that never reaches Home.

## Which settings reach Pioneer

The [receiver inventory](MATERIAL-PARITY.md) covers 65 settings pages and identifies which controls have live readback. Opening or resuming Material sends no sound or brightness changes. Leaving Material does not reverse earlier requests.

| Control | What the native code does |
| --- | --- |
| [Sources](SOURCE-ROUTING.md) | Material selects Bluetooth audio, Radio, USB, Disc, AUX and composite AV using receiver services. [Radio](NATIVE-RADIO.md) includes presets, BSM and program type search. [Files and Track list](NATIVE-FILES.md) support ordinary USB audio, CDs and supported data discs. CarPlay and Android Auto require a permitted session. |
| [Graphic EQ](NATIVE-AUDIO.md) | Reads the active Custom1 or Custom2 curve. Edits to the 13-band curve wait for confirmation and preserve untouched bands. |
| Subwoofer | Requests on/off, level, cutoff, phase and supported slopes. Changing cutoff preserves the slope. Unknown or unlisted slopes show no selection and survive reset. The three speaker shortcuts show level in dB, cutoff in Hz and local delay in ms. |
| Stage | Balance and fader require valid readings. Network mode or a rear output assigned to the subwoofer allows balance only. For the front listening position and speaker distances see [time alignment](TIME-ALIGNMENT.md). |
| Tone | Bass boost, Loudness, Auto level control and Sound Retriever each send only the requested change. Missing readings and locked controls are labeled separately. Preamp stays local. |
| [Brightness](LIGHT.md) | Day starts at 48/48 and Night at 14/48. Sunlight temporarily requests 48/48. Pioneer applies its own thermal limit. The UI separates requested brightness from reported drive duty. |
| Clock | [Review a receiver change](LIGHT.md#setting-receiver-time) or use a local offset. An invalid reading or more than 90 seconds without a minute change hides the clock and pauses scheduling. |
| Video and display | [Disc playback and screen fit](NATIVE-VIDEO.md) follow the active input. [Key illumination](NATIVE-INPUTS.md) includes Custom adjustment and Memo. |
| Steering and volume | [Button assignments](NATIVE-INPUTS.md#steering-button-assignments) supports previously learned direct inputs. Material handles track and seek buttons once per press while a local player or tuner is available. Master volume, mute and [guidance levels](NATIVE-GUIDANCE.md) have separate eligibility checks. |

A detected lock during a Stage or tone press cancels the edit. Loading a sound profile or resetting preferences preserves live Stage and tone values and restrictions. Those actions can still change EQ and subwoofer settings. Display reset and active-source dimmer changes can request brightness. [See the control details](SETTINGS.md).

The [Dark and Sunlight comparison](LIGHT.md#dark-and-sunlight-under-the-same-simulated-limit) uses a **simulated 60% cap**. Both request 100% and report 60% after settling. All eight reference caps for this model are 100%. The test measures drive duty in emulation. Physical luminance, thermal response and panel refresh are unknown.

### Session and hardware limits

* Stock Linux 820 keeps Material choices for this boot. The optional overlay can restore [selected preferences](SETTINGS.md#keeping-preferences-across-restarts). Pioneer’s retention of its own settings is unverified.
* Material handles Bluetooth PIN entry and eligible single calls. It also asks for [pairing approval](NATIVE-PAIRING.md). Multiple calls and priority screens retain their receiver handlers. Opening Auto EQ measurement or System Information requires explicit confirmation. Firmware installation stays in the factory updater.
* [Stock Linux 820](NATIVE-WIRELESS.md) supports wired projection. Wireless adapter detection, radio service, phone authentication and actual projection are separate states. The packaged controller alone cannot establish wireless support.
* Listening presets request stereo EQ and tone adjustments. Phone audio shows the capabilities of CarPlay, Android Auto and Bluetooth. These stock inputs do not deliver an Atmos stream to Material. See [audio limits](NATIVE-AUDIO.md).

### Material preference service

The optional `native-export-linux-dap` overlay installs `/usr/sbin/avh-prefsd` and `/etc/init.d/S71avh-prefs`. The stock `rcS` runs this starter before `funcmng` starts from `inittab`. The starter honors `/tmp/avh-bypass`. The stock data mounter may still be waiting for flash, so the daemon checks for an ext4 mount at `/data` on each request. It neither mounts nor formats anything.

* The [controller](../panel/port/avh811/prefs.h) requests one load after Material starts on Linux 823–9999. A version number only enables the request. A successful load or save enables the UI’s persistence note. A busy reply slot stays with its current owner. Missed replies trigger progressively slower retries.
* [PRF1 messages](../linux-dap/avh_prefs_protocol.h) use command `0xd4` on service 0 outbound and service 16 for replies. Each payload is 16 or 104 bytes. The existing `funcmng` bridge passes requests to a nonblocking local socket with peer UID checks. The daemon replies via stock `libisc.so`. No additional reader competes for stock messages.
* The [96-byte record](../state/src/prefs.rs) uses a version, length and CRC-32. The controller validates fields before applying them. Current non-default choices win over a late load. An absent or damaged record is initialized once from the current session. Newer format versions are left alone.
* The [daemon](../linux-dap/avh_prefsd.c) replaces `/data/conf/avh-prefs.bin` atomically with permissions 0600. It syncs the temporary file before renaming it and syncs the directory before replying. An identical record needs no rewrite. The controller never stores these preferences in Pioneer’s settings keys or the sub-MCU backup mirror.

Run `make -C linux-dap prefs-test` on the host. For the same store and bridge test on ARM, set `ARM_SYSROOT` to an extracted stock root and run `make -C linux-dap prefs-arm-test`. Both use temporary files, simulated mount information and substituted ISC calls. The native build also runs [the controller protocol test](../tools/prefs-check.c) and [a two-boot ARM scenario](../tools/native_prefs.rs) that compares Home pixels after a tile swap and guards stock hardware writes. Physical ISC traffic, flash durability and startup order on a receiver remain unverified.

## Controller changes and memory

The [assembler](../src/package/controller/native.rs) places Home in an unused 2 MiB slot in the 31 MiB controller payload of the 56,409,088-byte stock file. The assembler checks [stock service addresses](../panel/port/avh811/controller.ld) against the pinned build. At run time it adds one [write-combining framebuffer window](NATIVE-STARTUP.md) to the page table in RAM. On disk, outside the slot, it changes **five integration sites** (one pre-kernel initializer, two UI-loop calls and two display calls) and 31 controller block sums. Reset, kernel task tables and stacks, the stock allocator, diagnostics, updater metadata, Linux payload and 8.11 trailer stay unchanged on disk.

[Startup](NATIVE-STARTUP.md) makes **one early reservation** with `stock_morecore(0x1d0038)` before tasks start. The exact range is checked before use. It includes alignment padding, 64 KiB of local storage including a 48 KiB stack, and a 1,835,008-byte arena including the 1,612,800-byte RGBA surface. Material makes no later stock allocation. Even opting out leaves the reservation in place, with 2,552,064 bytes available above it for Pioneer. First activation requires at least 1 MiB of unused stock heap.

Peak stock heap use on hardware is unknown. An abnormal restart could retain both a stale cookie and heap position. The runtime checks alone cannot prove the reservation is fresh.

## Required build checks

The [native build](../tools/native.sh) requires strict ARM alignment. It uses `-mno-unaligned-access` and checks the controller, task and compact harness objects and linked controller ELF with `llvm-readelf -A`. The CPU attribute must report unaligned access as **Not Permitted**.

All [ARM controller scenarios](../tools/native-check.rs) must pass. They cover brightness, clock, sound, sources, [USB artwork](NATIVE-ART.md), settings, preference restore, diagnostic replies, touch and navigation, Home bypass, delayed input, interrupted gestures, same-drain presentation, graphics contention, stale frames, popups and camera priority, compact cropping, [framebuffer mapping and per-slot damage](ENGINEERING.md#framebuffer-copies), timeouts and clock wrap, low memory, guard faults, residual memory and service safety, and invalid display formats.

Use the logs from the package you are inspecting. Paths below are relative to `Builds/native-latest/`.

| Evidence | What to check |
| --- | --- |
| `image.json`, `logs/native-assemble.log` | Service addresses, controller size, all 37 block sums and byte-exact stock file reversal |
| `logs/native-check.log` | Individual controller cases, seven captures and scenario-specific stack and arena measurements |
| `logs/light-check.log`, `logs/sound-check.log`, `logs/sources-check.log` | Separate stock service tests for dimming, audio and routing |
| `logs/compact-stress.log` | [Compact ARM stress run](../panel/examples/compact_stress.rs) with page, choice and render counts, peak heap, non-surface bytes, remaining margin and stack use |
| `logs/encode-native.log`, `logs/compact-gallery.log` | Seven controller frames and 66 separate QEMU captures with demo inputs, including Home with a clock and all 65 detail pages |
| `logs/sections.txt`, `logs/controller.su` | Linked sections and compiler stack estimates per function |
| `logs/build-inputs.txt`, `logs/package-tests.log` | Build inputs and packaging tests |

The compact tests require at least 64 KiB of free arena space and at most 40 KiB of stack use. The stress run includes all 12 Favorites and repeated suspension and resumption.

### Measured results

The [kernel and controller report](KERNEL-BENCHMARKS.md) separates Linux timings from the ARM display tests. Every native build checks the controller slot, stack guards, stock bindings, display ownership and command dispatch in emulation. Its own logs and checksums identify exactly what ran.

The compact stress test covers all **65 pages** and **66 ordinary choice lists**, plus specialized screens and interrupted sessions. It supplies receiver, radio, disc, USB photo and steering state for controls that otherwise remain locked. See `logs/compact-stress.log` for per-build heap and stack margins.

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
