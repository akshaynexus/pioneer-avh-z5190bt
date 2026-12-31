# Pioneer firmware and the USB updater

> [!WARNING]
> **There is no qualified or supported custom USB update in this repository.** Material 07 test builds have been installed on one AVH-Z5190BT. That does not make another unit safe, and there is no known recovery if Home will not open. Only the [Material 07 test export](#flashing-a-material-07-test-build) is meant for USB. Keep **every other** local build output off it:
>
> * **Material 07 candidate (`Builds/native-latest/CVJ2791-G.avh.candidate`)** still carries the stock version number. Do not rename it or copy it to USB ([NATIVE.md](NATIVE.md)).
> * **Material 06 (`Builds/receiver-latest/`)** is a portable ARM application link kit, not a firmware container ([RECEIVER.md](RECEIVER.md)).
> * **Linux workbench 05 (`out/experimental-container/CVJ2791-G.avh`, `Builds/latest/`)** is an isolated Linux emulator experiment whose filename matches Pioneer's file only for container-layout checks.

This page covers Pioneer's unmodified India `/XNID` 8.11 file and, at your own risk, a Material 07 test build. Read [Recovery boundaries](RECOVERY.md) first.

## Why UI handback does not reflash a dead unit

Material 07 includes cooperative runtime controls: a **2-second grace window** on Pioneer Home, touching Pioneer's Home screen to stay stock for that boot, a **Pioneer** button to return to factory Home, and automatic abandonment on faults or non-Home windows.

Those controls run **only in RAM after the controller has already booted its kernel and UI task**. They cannot repair a corrupted flash image, recover from an interrupted update, unbrick a receiver that hangs before the UI task starts, or restore Pioneer's update menu. A verified stock copy or local byte round-trip check is not a physical recovery procedure. See [RECOVERY.md](RECOVERY.md).

## Flashing a Material 07 test build

> [!CAUTION]
> A failed or bad update can leave the receiver unusable. Use a unit you can afford to lose. The controller checks described in [RECOVERY.md](RECOVERY.md) cannot repair flash.

What has been seen on the one test unit: the normal USB updater accepted a Material 07 image and Material appeared after the restart. After switching off with the front button, the unit stayed on Pioneer Home until an ignition off and on. A later `8.12` image also ran. Cold boot in general, abnormal restarts, the reverse camera, call priority and recovery are still unverified.

1. On the receiver, open **Home → Settings → System → System Information → Firmware Information** and note the installed version. Your new image needs a **strictly higher** version ([why](VERSIONING.md)).
2. Build and check the package:

```sh
./build.sh receiver-native
(cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
cargo run --offline --locked --release -p pioneer -- native-original
```

3. Export with the higher version. Replace `8.13` in both places:

```sh
cargo run --offline --locked --release -p pioneer -- native-export-version 8.13 Builds/AVH-Z5190BT-Material07-v8.13/CVJ2791-G.avh
```

4. Copy only that `CVJ2791-G.avh` to the root of an empty FAT32 USB drive (≥ 2 GB). Compare `sha256sum` of the file on the drive with the exported file.
5. Park with the parking brake on, keep power steady, record your settings, disconnect phones and set the source to **OFF**. Open **System Information → Firmware Update → Continue**, confirm the model and version, then select **Start**.
6. Do not touch the screen, power or drive until the unit has restarted. Leave Pioneer Home untouched for a few seconds and Material opens. If it stays on Pioneer Home, turn the ignition off and on.

To go back to Pioneer's controller code over USB, export the stock code with a version higher than the installed one. Pioneer's own `8.11` file is rejected on a unit running a later version.

```sh
cargo run --offline --locked --release -p pioneer -- stock-export-version 8.14 Builds/AVH-Z5190BT-Stock-v8.14/CVJ2791-G.avh
```

## Run the earlier Linux workbench locally

The [local install and restore guide](RESTORE.md) operates on a single regular file on the development PC for the earlier Linux workbench 05 images. The receiver's physical updater and display controller are outside that test ([STARTUP.md](STARTUP.md)).

## Identify the original stock update

Pioneer's [India model list](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/), [8.11 release notes](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) and [official installation PDF](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf) identify **AVH-Z5190BT/XNID**, **8.11**, **CVJ2791-G.avh**. The release addresses Bluetooth audio power loss with Android, a Pixel 3 recognition issue and one-character iPod titles. Use the Z5190BT/XNID model tables and product-specific page (page 2 of the PDF repeats an A-series line in its checklist).

The front bezel identifies the model only—confirm the regional `/XNID` suffix on the chassis and the current version in the menu before using any official update. If either is unclear, stop and confirm the exact regional package with Pioneer.

## Official stock update only

1. Park safely with the parking brake engaged, arrange uninterrupted power, record your settings (an update resets them), and disconnect phones. Open **Home → Settings → System (wrench) → System Information → Firmware Information**. Proceed **only** on a confirmed Indian `/XNID` unit running firmware **older than 8.11**.
2. Read the [official installation PDF](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf) in full. Download the original file from [Pioneer India](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) or obtain and verify it locally with `tools/get-firmware.sh` (`firmware/`).
3. Verify the extracted stock file from the project root on Linux; both checks must report `OK`:

```sh
(cd firmware && md5sum --check CVJ2791-G.md5)
printf '%s  %s\n' f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269 firmware/CVJ2791-G.avh | sha256sum --check
```

4. Copy **only** the verified stock `firmware/CVJ2791-G.avh` to the root of an empty FAT32 USB drive (≥ 2 GB) and re-check the SHA-256 directly on the drive. Expected size is 56,409,088 bytes; size alone cannot distinguish stock from a modified container.
5. Connect the drive, set the audio source to **OFF**, and open **Home → Settings → System → System Information → Firmware Update → Continue**. Confirm the displayed model and version before selecting **Start**.
6. Do not touch the screen, power, or USB drive through progress, black screens, completion, and automatic restart. After normal startup, verify `8.11` in Firmware Information. On any error, follow the official PDF or contact Pioneer. Never cross-flash another model's or region's file.

### Official boundaries

The official steps above install **Pioneer's original software only**—they do not add Material, wireless projection ([NATIVE-WIRELESS.md](NATIVE-WIRELESS.md)), or Dolby Atmos ([NATIVE-AUDIO.md](NATIVE-AUDIO.md)). Pioneer's guide does **not** document:

* Reinstalling `8.11` over an existing `8.11` installation: **confirmed rejected with `Update File Version Error`** (both on physical bench hardware and via disassembly of `0x202e9224`–`0x202e9284`). See [VERSIONING.md](VERSIONING.md) for the exact version-comparison rule and monotonic version-bump offsets required for bench updates.
* Downgrading to an older release (rejected by the same `score = (uint8_t)(linux_cmp + ver_cmp - 1) <= 1` check).
* Restoring a receiver that cannot reach its Firmware Update menu.

Ask [Pioneer India support](https://pioneer-india.in/reach-us/) whether reinstallation or service recovery is available for your exact suffix and version.

## What can be checked without installing Material

You can check the receiver identity, installed version and official file hashes above without starting an update. On a PC, [`native-original`](RECOVERY.md#what-you-can-verify-now) reconstructed the exact India 8.11 file from a tested Material 07 bundle. It cannot back up or restore a receiver. See [NATIVE.md](NATIVE.md) for CPU results and the scope of each build.

**Before considering a professional bench evaluation**, identify a matching spare and confirm [independent recovery if Home is unavailable](RECOVERY.md#preparation-and-possible-bench-outcomes). Keep the installed unit out of testing.

**A later authorized evaluation** would determine whether the updater accepts the candidate, the spare boots from cold and through normal ignition cycles, and the unit can be restored to stock. Physical behavior remains unverified, including [display, touch and backlight](LIGHT.md), reverse-camera and hands-free call priority, steering-wheel controls, [source handoff and return](SOURCE-ROUTING.md) and [live audio controls](NATIVE-AUDIO.md).

For earlier local work, see [the portable Material 06 kit](RECEIVER.md) or [the Linux workbench](INSTALL.md).
