# Pioneer AVH-Z5190BT · Material 06

A freestanding Rust replacement for the 840 × 480 receiver interface. It starts in dark mode. The same app draws the source screens, handles taps and drags, loads saved settings and processes PCM audio. It runs without Linux or a browser once linked to a board program.

> [!WARNING]
> **This is an application build for board integration. There is no flashable Material 06 update.** The missing Pioneer startup and device code must start the app, grant the display and touch layer, preserve priority for cameras and calls, and route audio. USB acceptance, physical boot and independent recovery are unverified. Keep the experimental builds off USB.

[Browse all 90 screens](docs/receiver/README.md) · [Build the ARM app](docs/RECEIVER.md) · [Find a stock setting](docs/SETTINGS.md) · [Update and recovery limits](docs/FLASHING.md)

## Before and after

| Before · Pioneer | After · Material 06 |
| --- | --- |
| ![Pioneer Home with its clock, album art and lower source bar](docs/screenshots/pioneer/home.png) | ![Material Home with six large source targets and a persistent navigation rail](docs/receiver/home.png) |
| Home combines playback, time and a row of source icons. | Six labeled targets give each source more room. EQ, subwoofer, brightness and settings stay one tap away. |
| ![Pioneer System with icon tabs and a scrolling list](docs/screenshots/pioneer/system.png) | ![Material Settings with nine named groups and Favorites](docs/receiver/settings.png) |
| System mixes display, driving position and information in a scrolling list. | Nine named groups and up to 12 favorites organize 61 detailed pages. |

The original references come from [Pioneer India’s product page](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/) and [update guide, page 2](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2). The right column shows the compiled ARM application using an independent test caller. The images are framebuffer captures. The physical Pioneer display has yet to run Material.

## Sources and controls

| Bluetooth audio | Radio |
| --- | --- |
| ![Player with scrubber, track controls and mute](docs/receiver/bluetooth.png) | ![Station tuning and six presets](docs/receiver/radio.png) |

The player and tuner images use test input. The app offers commands based on the source’s reported capabilities. It checks both the session and the current item before sending a command. The [phone screens](docs/receiver/README.md#sources) show service availability. Wireless CarPlay and Android Auto still require a working board radio and phone services.

## Sound and display

| Equalizer | Subwoofer |
| --- | --- |
| ![Material EQ with bass, midrange and treble controls](docs/receiver/equalizer.png) | ![Separate subwoofer level and crossover settings](docs/receiver/subwoofer.png) |
| **Spatial audio** | **Brightness** |
| ![Local Dolby Atmos controls for center, height mix and surrounds](docs/receiver/settings/atmos.png) | ![Day and night brightness profiles showing the maximum daytime request](docs/receiver/display.png) |

* Drag a point on the [13-band curve](docs/receiver/bands.png) or select a frequency and use the gain controls. One swipe makes one undo step. Compare A and B, save a setup, and tune subwoofer level, crossover, phase and delay.
* Choose stereo width, ambience and rear delay. For already decoded 5.1 and 5.1.4 PCM, adjust center, surround and height contributions to a 4.1 or stereo mix. The separate Linux player supports experimental local E-AC-3 JOC files. Apple Music Atmos through phone projection is unverified.
* Use [Sunlight](docs/receiver/sunlight.png) to temporarily switch to high contrast, a white background and the maximum daytime request. The default is dark. Day and night levels, the dimmer schedule and touch calibration stay in your profile. The physical brightness limit and panel refresh rate are unknown.

## Build the receiver application

On Linux, install [the host tools](docs/RECEIVER.md#build-it), then run the following from a clone.

```sh
rustup target add armv7a-none-eabi
./build.sh
(cd Builds/receiver-latest && sha256sum --quiet --check SHA256SUMS)
```

The default target uses the available cores. Set `JOBS=4` to limit parallelism. The build links the freestanding application to a separate test caller, executes its ARM instructions and checks every captured frame against the gallery. The archive includes the linkable object, the C header, the settings reference, source, screenshots and verification report. The test caller stays out of the object. See [how to integrate the app](docs/RECEIVER.md#board-integration) and [what a complete board build must contain](docs/RECEIVER.md#when-a-complete-board-build-exists).

## Try the browser version

On a Linux development host with Rust and the required build tools, run the following. See [prerequisites](docs/BUILD.md) for the full list.

```sh
git clone https://github.com/akshaynexus/pioneer-avh-z5190bt.git
cd pioneer-avh-z5190bt
rustup target add wasm32-unknown-unknown
./build.sh ui
```

Open the generated `headunit.html` directly in a browser. It previews the shared settings and tuning controls. The latest source screens and temporary Sunlight mode are in the receiver build. It includes the fonts, controls and WebAssembly. Use **Export** to save a profile. The browser can audition stereo. It does not contact the car.

## Earlier Linux workbench

The optional Linux build uses the available processors and downloads the pinned inputs into ignored local directories. Install the [ARM build prerequisites](docs/BUILD.md) before running it.

```sh
./build.sh release
cd Builds/latest
./bench-update.sh apply material
./bench-update.sh run
# Press Escape to close the receiver window before switching images.
./bench-update.sh apply stock
./bench-update.sh status
```

Both directions use the same installer. It verifies the staged image, cold-boots its Linux filesystem and replaces the active local image only after the test passes. Restoring stock selects the exact Pioneer 8.11 reference. The original graphics processor is outside this emulator. Running stock checks the original Linux startup at the terminal.

`./bench-update.sh --self-test` exercises both directions with disposable state. `./run-boot.sh` runs Material directly. `./run-panel.sh` runs the packaged ARM player and panel without a full boot. See [launch and audio options](docs/INSTALL.md).

## What has been tested

| Subsystem | Tested locally | Still needs the physical receiver |
| --- | --- | --- |
| Material 06 | Freestanding ARM app, 61 detail pages, 72 choice lists, 145 readable values, device commands, daylight mode and audio | Board startup, calibration on the unit, real sources and physical speakers |
| Earlier Linux workbench | Original Panasonic init, BusyBox, Material startup hook, 8.11 GStreamer and virtual touch | Display ownership, input, reverse camera, calls and steering controls |
| Wireless CarPlay | Virtual Bluetooth, Wi-Fi, discovery and controller request | Populated radio, calibration, accessory session, actual iPhone media and controls |
| Wireless Android Auto | Virtual setup and a Pioneer protocol version exchange | Physical Bluetooth handoff, Android phone, reconnect, media and microphone |
| Software update | Structural checks, byte-identical factory restore, emulator startup and interruption handling | Correct region, version policy, receiver acceptance, actual boot and independent recovery |

[India’s 8.11 download](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) is the selected reference. Verify the full suffix and installed version before considering a [factory update](docs/FLASHING.md). The repository contains source, test fixtures and credited comparison images. Downloaded Pioneer packages, generated builds, credentials and profiles stay local.

[Startup and display](docs/STARTUP.md) · [Wireless integration](docs/WIRELESS.md) · [Engineering notes](docs/ENGINEERING.md) · [Third-party sources and licenses](docs/PROJECTS.md) · [Changes](CHANGELOG.md)
