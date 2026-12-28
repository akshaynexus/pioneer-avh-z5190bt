# Pioneer AVH-Z5190BT · Material 05

A Rust interface and audio workbench for the 840 × 480 Pioneer AVH-Z5190BT. The redesign starts in dark mode and keeps the daytime brightness request at 48/48. The ARM version boots from a locally rebuilt Pioneer India 8.11 filesystem. A standalone browser version lets you try the controls without downloading firmware.

> [!WARNING]
> **For local development only. Keep the experimental image off USB.** The physical display and touch controller still belong to the factory application. Recovery and same-version installation through the Pioneer updater are unverified. [What the bench can restore](docs/RESTORE.md)

## Before and after

| Before · Pioneer | After · Material 05 |
| --- | --- |
| ![Pioneer Home with its clock, album art and lower source bar](docs/screenshots/pioneer/home.png) | ![Material Home with six large source targets and a persistent navigation rail](docs/screenshots/material/home.png) |
| Home combines playback, time and a row of source icons. | Six labeled targets give each source more room. EQ, subwoofer, brightness and settings stay one tap away. |
| ![Pioneer System with icon tabs and a scrolling list](docs/screenshots/pioneer/system.png) | ![Material Settings with nine named groups and Favorites](docs/screenshots/material/settings.png) |
| System mixes display, driving position and information in a scrolling list. | Nine named groups and up to 12 favorites organize 61 detailed pages. |

The original references come from [Pioneer India’s product page](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/) and [update guide, page 2](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2). The right column shows frames from the ARM guest.

**[View all 25 screens](docs/screenshots/README.md)** · [Find a stock setting](docs/SETTINGS.md) · [Build and test](docs/BUILD.md) · [Install and restore locally](docs/RESTORE.md)

## Sound and display

| Equalizer | Subwoofer |
| --- | --- |
| ![Material EQ with bass, midrange and treble controls](docs/screenshots/material/equalizer.png) | ![Separate subwoofer level and crossover settings](docs/screenshots/material/subwoofer.png) |
| **Spatial audio** | **Brightness** |
| ![Local Dolby Atmos controls for center, height mix and surrounds](docs/screenshots/material/atmos.png) | ![Day and night brightness profiles showing the maximum daytime request](docs/screenshots/material/display.png) |

* Start with quick EQ controls or tune 13 individual bands. Compare A and B, undo changes and save a speaker setup. Configure level, crossover, polarity and delay.
* Choose width, ambience and rear delay for stereo. For local E-AC-3 JOC files, the experimental ARM renderer supports 5.1 and 5.1.4 layouts and feeds a 4.1 cabin mix. Desktop listening uses stereo. Apple Music Atmos over phone projection is unverified.
* Pick Dark, Light or Follow dimmer. Day and night brightness are independent. The software offers high contrast, two calibration modes, picture settings by source and saved profiles. The physical panel ceiling and refresh rate remain unknown.

## Try the UI from a clone

On a Linux development host with Rust and the required build tools, run the following. See [prerequisites](docs/BUILD.md) for the full list.

```sh
git clone https://github.com/akshaynexus/pioneer-avh-z5190bt.git
cd pioneer-avh-z5190bt
rustup target add wasm32-unknown-unknown
./build.sh ui
```

Open the generated `headunit.html` directly in a browser. It includes the fonts, controls and WebAssembly. Use **Export** to save a profile. The browser can audition stereo. It does not contact the car.

## Install and restore on the virtual receiver

The full build uses the available processors and downloads the pinned inputs into ignored local directories. Install the [ARM build prerequisites](docs/BUILD.md) before running it.

```sh
./build.sh
cd Builds/latest
./bench-update.sh apply material
./bench-update.sh run
# Press Escape to close the receiver window before switching images.
./bench-update.sh apply stock
./bench-update.sh status
```

Both directions use the same installer. It verifies the staged image, cold-boots its Linux filesystem and replaces the active local image only after the test passes. Restoring stock selects the exact Pioneer 8.11 reference. The original graphics processor is outside this emulator. Running stock checks the original Linux startup at the terminal.

`./bench-update.sh --self-test` exercises both directions with disposable state. `./run-boot.sh` runs Material directly. `./run-panel.sh` runs the packaged ARM player and panel without a full boot. See [launch and audio options](docs/INSTALL.md).

## Scope

| Subsystem | Tested locally | Still needs the physical receiver |
| --- | --- | --- |
| Startup and UI | Original Panasonic init, BusyBox, Material startup hook, 8.11 GStreamer and virtual touch | Display ownership, input, reverse camera, calls and steering controls |
| Wireless CarPlay | Virtual Bluetooth, Wi-Fi, discovery and controller request | Populated radio, calibration, accessory session, actual iPhone media and controls |
| Wireless Android Auto | Virtual setup and a Pioneer protocol version exchange | Physical Bluetooth handoff, Android phone, reconnect, media and microphone |
| Software update | Structural checks, byte-identical factory restore, emulator startup and interruption handling | Correct region, version policy, receiver acceptance, actual boot and independent recovery |

[India’s 8.11 download](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) is the selected reference. Verify the full suffix and installed version before considering a [factory update](docs/FLASHING.md). The repository contains source, test fixtures and credited comparison images. Downloaded Pioneer packages, generated builds, credentials and profiles stay local.

[Startup and display](docs/STARTUP.md) · [Wireless integration](docs/WIRELESS.md) · [Engineering notes](docs/ENGINEERING.md) · [Third-party sources and licenses](docs/PROJECTS.md) · [Changes](CHANGELOG.md)
