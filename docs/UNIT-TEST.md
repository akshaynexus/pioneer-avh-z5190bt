# AVH-Z5190BT bench checklist for the AIC8800D80 overlay

Use this with the **India /XNID CVJ2791-G** only. The ordinary Material package keeps Linux 820 and wired projection. The separate experimental package here keeps the 3.14.19 kernel and changes **both** the controller and the Linux filesystem. It includes the stereo processor, diagnostic bridge and, by default, both wireless phone profiles.

## 1. Establish a way back before any hardware test

- [ ] Confirm the exact regional model, record both installed versions and save the current settings. Stop if either version is unknown. A controller version alone cannot identify the installed Linux image.
- [ ] Use a recoverable spare on a bench with uninterrupted power. Review [recovery limits](RECOVERY.md) and [Pioneer's update precautions](FLASHING.md). A failed update can leave Home and the updater inaccessible. The return file below requires a working updater. No independent recovery method has been demonstrated here.
- [ ] Record the current behavior with the same adapter, source, audio level and phones. Establish wired projection and normal Bluetooth music first. Use test accounts, clear any personal media and keep the unit stationary with the parking brake engaged.

## 2. Build and inspect before export

From the repository root on a provisioned [Linux development host](BUILD.md), run these commands one at a time. Kbuild needs a space-free, absolute temporary directory.

```sh
export JOBS="$(nproc)"
unset AVH_WITHOUT_WIFI
./build.sh test
./build.sh lint
./build.sh vm-wireless-test
./drivers/aic8800/build.sh
(cd drivers/aic8800/out && sha256sum --check --quiet SHA256SUMS)
./build.sh vm-native-test
./build.sh receiver-native
(cd Builds/native-latest && sha256sum --check --quiet SHA256SUMS)
target/release/pioneer native-original
target/release/pioneer native-linux-check
```

- [ ] Require the AIC report to have zero unresolved imports. A skipped VExpress insertion test is an untested step. Check the filesystem summary for **Wireless Android Auto configured** and **Wireless CarPlay configured**. The packager rebuilds the ARM receiver and helpers, checks settings under QEMU and reads the files back from SquashFS. These checks cover software and packaging only. Setting `AVH_WITHOUT_WIFI=1` explicitly creates an audio and diagnostics overlay without wireless projection.
- [ ] Check the [shipped board profile](../drivers/aic8800/avh-wireless.json). It uses the USB adapter, the stock Bluetooth stack, channel 36 where permitted and the existing wired Apple accessory. Keep the original board authorization and phone consent requirements. Do not publish a private board profile or a firmware image.

## 3. Export a local test file and a return file

The following **examples** assume the installed controller is at most 8.12 and Linux is at most 822. Choose a new controller version strictly above the installed version and an integer Linux version of at least 823 strictly above the installed Linux version. Keep room to increment both again for the return file. See [version rules](VERSIONING.md). The example paths must be new.

```sh
target/release/pioneer native-export-linux-dap 8.13 823 Builds/bench-8.13-823/CVJ2791-G.avh
target/release/pioneer stock-export-version 8.14 Builds/return-8.14-824/CVJ2791-G.avh 824
sha256sum Builds/bench-8.13-823/CVJ2791-G.avh Builds/return-8.14-824/CVJ2791-G.avh
```

- [ ] Match both digests to the exporter output and retain them separately. Check that all 37 sums passed. The first file must be exported with the same sources as the native candidate. The second restores stock code with newer version labels. The original 8.11 file and a controller-only return labeled Linux 820 will be rejected after a higher Linux version.
- [ ] Only proceed on an authorized, independently recoverable bench. Follow the [USB handling and power precautions](FLASHING.md#flashing-a-material-07-test-build). Keep the two files on separate media. Recheck the digest from each drive. Never use a renamed candidate. Stop on a model, checksum or version mismatch.
- [ ] After an approved test installation, verify normal boot, working factory Home and updater access before continuing. Stop on a blank screen, a boot loop or lost controls. No test here qualifies an update for road use.

## 4. Exercise one feature at a time

- [ ] **Steering volume.** With music at low volume, press up and down once each, then briefly hold and release. Also use the faceplate buttons and mute. Expect one change per short press, the correct direction, no runaway repeat and agreement between the sound and displayed level. Under **System → Steering wheel**, note the current mode before pressing a key. Test each wheel direction alone and compare Last key against the faceplate. Repeat with a call active and verify the media level returns when the call ends. With the parking brake applied, open **Wheel setup** and exit without changing anything. Check that it is unavailable with the brake released.
- [ ] **Bluetooth source.** Pair through Pioneer with consent. Select Bluetooth in Material, start and pause audio, change to radio and back, then disconnect the phone. Check the source, controls, volume and phone connection indication at each step. Do not include a name or number in notes.
- [ ] **Display.** Adjust Day, then Night, one small step at a time. Release the slider, allow the stock ramp to settle, and compare the requested step with the reported duty. Test temporary Sunlight and cancel it. Keep thermal protection intact. A cap can lower the duty and duty cannot establish physical luminance.
- [ ] **Stereo DSP.** Play the same quiet music on Bluetooth, toggle one stereo effect at a time and compare with bypass at matched volume. Check for clipping, dropouts or a jump in level. Keep speaker mode, routing and factory filters unchanged. A disabled crossover or delay can be a [normal safety interlock](NATIVE-AUDIO.md#stereo-processing-on-linux). No multichannel or Atmos transport is implied.
- [ ] **Adapter.** With the phone cable disconnected, connect the matching AIC 88M80. In Wi-Fi diagnostics, look for adapter detection and then a Bluetooth prompt or CarPlay setup message. Wait at least 15 seconds for driver startup. A connected Bluetooth phone alone cannot demonstrate an access point.
- [ ] **Android Auto.** Leave Wi-Fi and Bluetooth on, pair the test Android phone and approve its prompts. Distinguish adapter detection, AP readiness, a network connection and actual projection. Check the picture, touch, music and navigation prompts independently. Disconnect cleanly before the other phone.
- [ ] **CarPlay.** Repeat with the iPhone. For **CarPlay setup needed**, first run wired CarPlay and disconnect it, then reconnect the adapter and retry Bluetooth within the same boot. Record an authentication failure as a failure. See [wired accessory limits](WIRELESS.md#reuse-wired-carplay-on-cvj2791-g-811). Never substitute credentials or disable authentication.
- [ ] **Priority and recovery.** Confirm clean disconnect and return to Home, then reconnect. On a stationary test fixture check authorized call and reverse-camera priority. Verify wired fallback with the adapter removed. Export evidence before cycling power, then repeat the boot and reconnect tests.

## 5. Capture evidence before power-off

1. Return to Material for at least five seconds at each failure so it can poll the bridge. Note seconds since startup and the observed symptom. Disconnect the wireless session. Remove the adapter if necessary and connect a **separate, empty** FAT32 drive without an update file.
2. Open **Settings → System → System information → Export logs to USB**. Wait for writing to finish. A queued request confirms only that the controller sent it. Look for `avh-diag.txt` ending in `AVH diagnostics complete.` Copy it under a unique name before another export. The event history is a pair of bounded 48 KiB logs in RAM. A power cycle erases it. A missing file or missing records are evidence of an incomplete test.
3. Review the file locally. The overlay exports fixed watcher milestones, selected file and module presence, numeric audio and controller state, and changes in wireless status. It never copies raw system or phone logs, the SSID, addresses, PINs, pairing material, contacts, phone numbers, command lines or dumps. **Stock Linux and earlier packages use a different export that can copy sensitive logs and clear them on the receiver. Do not share those files.**

| Evidence | Interpretation |
| --- | --- |
| Storage 1111:1111 → Loader a69c:8d80 → Adapter a69c:8d81 | Expected USB transitions. An already switched adapter can start later in the sequence. |
| WLAN present, receiver start, then repeated exits | Inspect module presence, the SPP socket and the last network state. Presence checks describe the instant of export, after any unplug. |
| `net state` | 0 unknown, 2 USB found, 3 AP ready, 4 transport connected, 5 absent, 6 driver failure, 8 waiting for Bluetooth, 9 connecting, 10 projection reported, 11 disconnected, 13 offline, 14 malformed, 15 USB only. |
| `configured`, `platform`, `error` | Profile mask 1 Apple, 2 Android, 3 both. Platform 0 idle, 1 Apple, 2 Android. See [status and error codes](../state/src/wireless.rs). A report expires after seven seconds without a fresh reply during polling. |
| `front`, `bt_slot`, `bt_play_state` | Front source 1 OFF, 2 radio, 16 USB, 22 Bluetooth. Slot 0 means no active phone. Playback is the raw stock value 0–3. |
| `wheel`, `volume`, `mute` | Wheel 0 unavailable, 1 external adapter, 2 or 3 direct input. Compare the 0–40 receiver level with the key test. A level change alone does not identify the button. |
| `event=light`, `event=light_error` | Light shows step, requested duty and thermal limit. Error field a is 255 not ready, 254 invalid, 253 rejected. Compare with the later `backlight` readback. |
| `active`, `eligible`, `dsp` | Endpoint open, eligible PCM format and processing selected at export. A disconnected source may be inactive. These flags cannot confirm audible output. |
