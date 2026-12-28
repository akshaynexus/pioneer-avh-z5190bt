# Pioneer firmware and the USB updater

**Do not copy `out/experimental-container/CVJ2791-G.avh` to a USB drive.** The experimental file shares Pioneer's filename so the tools can check the real package layout. Its contents differ. A successful local test does not establish that the updater will accept it or that the receiver will recover if it fails. It also preserves the stock startup path, so it would not automatically replace the interface.

## Run the custom build locally

From the saved development build run `./run-boot.sh` on x86-64 Linux with SDL2. This boots Material from the updated Linux payload. The startup hook and media adapter are in the package. Pioneer's physical display manager has no verified integration with them. The original 8.11 procedure below installs the factory interface. It cannot apply the custom build. See [the actual startup test](STARTUP.md).

## Identify the original update

Pioneer's [India model list](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/), [8.11 release notes](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) and [official installation PDF](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf) identify **AVH-Z5190BT/XNID**, **8.11**, **CVJ2791-G.avh**. The release addresses Bluetooth audio power loss with Android, a Pixel 3 recognition problem and one-character iPod titles. The PDF's version checklist repeats an A-series row. Use the Z5190BT/XNID model tables and product-specific page.

The two photos show the model on the bezel. They do not establish the sales suffix or current version. Confirm both before using any official update. If the suffix or provenance is unclear, stop and confirm the exact regional package with Pioneer.

## Stock update only

1. Park safely with the parking brake engaged. Arrange uninterrupted power and record your settings because an update resets them. Disconnect external phones. From Home open Settings → System (wrench) → System Information → Firmware Information. Proceed only for a confirmed Indian /XNID unit with firmware older than 8.11.
2. Read the [official installation PDF](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf) in full. Use the original from [Pioneer India](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) or obtain and check it in the source project with `tools/get-firmware.sh`. The project keeps the original in `firmware/`.
3. Verify the extracted stock file. From the source directory on Linux run the following. Both checks must report OK.

```sh
(cd firmware && md5sum --check CVJ2791-G.md5)
printf '%s  %s\n' f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269 firmware/CVJ2791-G.avh | sha256sum --check
```

4. Use an empty FAT32 USB drive of at least 2 GB. Copy only the verified stock `firmware/CVJ2791-G.avh` to its top level. Check the SHA-256 again on the drive. The expected byte count is 56,409,088. File size alone cannot distinguish the two files.
5. Connect the drive. Turn the audio source off. Open Home → Settings → System → System Information → Firmware Update → Continue. Read the warning and verify the model and version before selecting Start.
6. Leave the touchscreen, power and USB drive alone through progress, any black screen, completion and automatic restart. After normal startup confirm 8.11 in Firmware Information. For an error, follow the official PDF or contact Pioneer with the exact error and model. Never use a different model's package as a fallback.

These steps install **Pioneer's original software**. They do not add the Material interface or wireless projection.

## What would make a custom field test possible

* Establish a supported development and recovery method for this exact hardware revision. A byte-for-byte stock copy is useful for comparison. It cannot recover a unit that cannot enter its updater.
* Confirm the storage layout, allowed update version, compression support in the actual boot path, space and updater requirements on a spare authorized bench unit. The lab build retains version 8.11. Acceptance of a changed or same-version container is unknown.
* Connect the Linux service and GStreamer adapter to the receiver’s actual display owner, touch, Bluetooth and audio interfaces. Verify fallback to stock UI, boot and shutdown, reverse camera priority, hands-free calls, volume, steering controls and power interruption recovery on the bench.
* Require successful cold starts, phone projection, media, touch, reconnect and recovery tests before calling any candidate ready for a vehicle. Record the exact hashes and hardware identity.

There is no validated custom USB-flash procedure for this build. Use [the isolated tests](INSTALL.md) to evaluate the software now.
