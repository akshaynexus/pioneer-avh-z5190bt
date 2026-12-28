# Install Material and restore Pioneer 8.11 on the virtual receiver

This guide covers the Linux workbench built with `./build.sh release`. For Material 06 use the [freestanding application guide](RECEIVER.md). The workbench has no physical update or recovery function.

**The target is one local file on an x86-64 Linux computer. Keep both test images away from the vehicle.** No head unit, external drive, phone or root access is required. The installer accepts two names, `material` and `stock`. It has no hardware destination option.

## Try both without changing your saved selection

Open a terminal in the saved build directory containing `BUILD.json`. If starting from a Git clone, follow [the build instructions](BUILD.md) and change into `Builds/latest` first. The ARM emulator, the two images and the launcher travel together in a saved build.

```sh
sha256sum --check --quiet SHA256SUMS
./bench-update.sh --self-test
```

Look for `AVH-RESTORE PASS`. The test creates a temporary state directory, installs Material, verifies the installed bytes, exercises the UI across two cold starts, installs the original image, compares all 56,409,088 bytes with the factory reference and starts the original Linux system again. It removes its temporary state on exit.

## Keep a selection between sessions

```sh
./bench-update.sh status
./bench-update.sh apply material
./bench-update.sh run
```

The first command reports `none` before the first installation. The last command opens Material Home. You can also use `./bench-update.sh run "/path/to/song.flac"` with FFmpeg and `qemu-arm` installed. See [playback and saved profiles](INSTALL.md). Close the window with Escape before switching images.

To return to the original image, use the same installer.

```sh
./bench-update.sh apply stock
./bench-update.sh status
./bench-update.sh run
```

Expect `AVH-SELECTED stock` followed by the reference SHA-256. Running stock prints `AVH-STOCK PASS` and shuts down. This verifies original Linux startup through BusyBox and `rcS` without the Material hook. The factory graphics processor is outside the emulator, so this step has no factory UI window.

Run `apply material` again to return to the redesign. **Use `bench-update.sh run` to honor your selection.** The standalone `run-boot.sh` shortcut always opens Material. The separate `run-panel.sh` launcher starts the panel without the full system boot.

## What gets restored

| Item | Effect of `apply stock` |
| --- | --- |
| Active image | Replaced with the exact downloaded [Pioneer India 8.11](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) file |
| Material preferences and custom background | Kept separately for a later Material session |
| Old car firmware and factory settings | Never read from the car. This package contains no backup of those items |

The installer uses `${XDG_STATE_HOME:-$HOME/.local/state}/avh-z5190bt/bench-811/current.img`. Keep the matching build directory for the selected image. It contains the guest kernel, reports and launchers. The two files share a Pioneer filename, so identify them by path and digest.

* `firmware/CVJ2791-G.avh` is the original, with SHA-256 `f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`.
* `out/experimental-container/CVJ2791-G.avh` contains the edited Linux payload. Its digest is recorded in `reports/experimental-container.json` and `SHA256SUMS`.

## What happens if installation fails

The installer locks the local receiver, verifies its input, writes a private staging file, flushes it to disk and checks its contents. It boots the Linux filesystem from that staged image and checks the bytes again. Only then does an atomic rename switch the active file. An interrupted staging operation leaves the earlier selection in place. After a power interruption or an error during the final filesystem sync, run `status` to see which image is active.

* **Unknown selection or missing Material image.** Run `./bench-update.sh apply stock`. This path checks the original image and guest tools independently of the custom image and its report.
* **Damaged original or emulator files.** Extract a verified copy of the same local build into a new directory, check `SHA256SUMS` and run `apply stock` from there. Do not change the expected hashes to suppress a mismatch.
* **Receiver busy.** Close the other launcher and retry. The lock prevents two writers from switching the image at the same time.
* **No visible window on stock.** A successful terminal check is the expected result for the original image.

## Why the same two commands cannot restore a car

The emulator uses a VExpress kernel and a virtual display owner. It does not run the receiver's update loader or display processor. The Linux service still needs a real display and input handoff, including reliable priority for the rear camera and calls. Both images retain version 8.11. [Pioneer's installation guide](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2) provides no confirmed same-version reinstallation or downgrade procedure. If a unit cannot boot to its menu, that menu cannot be the recovery plan.

See [the factory-only USB guide](FLASHING.md) for model checks and [startup and display ownership](STARTUP.md) for what remains to be verified on a matching service unit.
