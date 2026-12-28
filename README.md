# Pioneer AVH-Z5190BT · 8.11 development build 04

**Keep the experimental update off USB media.** The rebuilt filesystem starts Material Home automatically in Linux. The ARM guest runs the original Panasonic startup script and BusyBox, then presents the new UI through the 8.11 GStreamer libraries. The original vehicle application still owns the real screen and touch input. Hardware update acceptance and recovery remain unverified.

**Dark is the default**, even with the daytime level at 48/48. Open **Settings → Spatial audio** to choose a Dolby Atmos render for local files, tune the stereo soundstage or check the audio formats. See the [full settings index](docs/SETTINGS.md) for the new location of each manual section.

## Run the new UI

1. In a saved build on x86-64 Linux with SDL2, run **`./run-boot.sh`**. From the project root, use **`./Builds/latest/run-boot.sh`**. The first screen is Material Home. Escape shuts the virtual receiver down. The launcher saves edits on this computer. Pass a local song path to play audio while tuning. Run `./run-boot.sh --self-test` for a headless check. See [startup and display integration](docs/STARTUP.md).
2. For faster startup without a full guest boot, run **`./run-panel.sh`** with an optional song path. This uses `qemu-arm` for the two packaged ARM processes. For a browser-only preview open [headunit.html](headunit.html).
3. Run **`./run-test.sh`** to check the hashes, boot the startup path and run the separate integration tests. Expect `AVH-BOOT PASS` followed by `AVH-LAB PASS`. No real phone, vehicle or USB media is used.
4. In the source project run **`./build.sh`** to build in parallel and save a new directory under `Builds/`. The shortcut `Builds/latest` points to the latest successful package. A saved build includes the editable project in `source.zip`.

Read [Installation and rollback](docs/INSTALL.md) for the ARM bench, [Building from source](docs/BUILD.md) for prerequisites and [Pioneer updates](docs/FLASHING.md) for the supported stock procedure.

## What works today

| Component | Verified scope | Work left on this receiver |
| --- | --- | --- |
| Material UI | Automatic ARM startup, the original media libraries and a separate HTML preview. 61 detailed settings pages, 72 choice lists, dark and light palettes, bookmarks, saved profiles and two touch calibration modes | Connect the display, input and vehicle services. Some controls currently save a preference only |
| EQ and speakers | Two curves, 13 bands, speaker levels, delay, bass management and live stereo to 4.1 PCM | Connect real sources, amplifier outputs, interrupts and audio focus |
| Daylight | Day profile requests the maximum stock value. Separate night level, contrast and large controls | Measure the panel and its backlight. No brightness above the hardware limit or higher refresh rate has been established |
| Wireless CarPlay | In-guest Bluetooth setup, 5 GHz association, Pioneer controller discovery and connection request | Confirm the internal radio and its calibration, authorized Apple accessory session, real phone media and controls |
| Wireless Android Auto | In-guest setup, virtual accessory transport and a Pioneer protocol version exchange | Connect authorized Pioneer Bluetooth callbacks and prove a real phone session, reconnect and media |
| Spatial audio | Local E-AC-3 JOC speaker rendering, 5.1.4 and 5.1 selection, center, height and surround trim, stereo width, ambience and delay. Verified with synthetic audio | No Apple Music Atmos path was established through CarPlay or Android Auto |
| Firmware packaging | Stock round trip, 37 block sums, readback, stock ARM XZ decoding and read-only guest boot from the rebuilt file | Verify regional identity, updater acceptance, real boot, safe takeover and recovery on authorized bench hardware |

The bezel in the photos reads **AVH-Z5190BT**. India **/XNID** is a working assumption. [Pioneer India](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) lists 8.11 dated 4 February 2019. The model suffix and current installed version are unknown.

## Find the work

* [Changes](CHANGELOG.md) describes the builds. [Engineering notes](docs/ENGINEERING.md) cover the container, controls and signal path. [Wireless integration](docs/WIRELESS.md) explains the internal radio requirement and the remaining platform work.
* The editable project contains `panel/`, `prototype/`, `state/`, `controls/`, `audio/`, `receiver/`, `viewer/`, `wireless/`, `radio-check/`, `drivers/`, `tools/` and `src/`. The Rust dependency versions are locked. The source archive excludes downloaded Pioneer firmware, emulators and generated binaries.
* A saved build contains `BUILD.json`, `reports/`, `source.zip`, `headunit.html`, live guest frames in `out/boot/`, design renders in `out/panel/`, `out/avh-bench-armv7` and the guarded `out/experimental-container/`. A local build can also include `offline-inputs.tar.zst`. The container and the original download use the same filename. Identify them by location and SHA-256.
* [Sources and licenses](docs/PROJECTS.md) identify third-party work. This is an independent, local development project. Keep Pioneer material and the offline bundle private.
