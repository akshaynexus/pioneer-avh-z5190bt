# Pioneer AVH-Z5190BT · Material 07

Material 07 gives the receiver a dark Home screen with six source tiles, shortcuts for sound and display, and **64 settings pages**. The native build links it into the ARM controller in a local copy of Pioneer India 8.11. You can [explore all 72 screens](docs/native/README.md) without a receiver.

> [!WARNING]
> **Engineering build. Keep it off USB.** Do not rename or install the candidate. Cold boot, abnormal restarts, reverse camera and call priority, and recovery on a real receiver remain unverified. [Read the recovery limits](docs/RECOVERY.md).

## Before and after

| Original Pioneer | Material 07 |
| --- | --- |
| ![Pioneer Home with playback controls and a source bar](docs/screenshots/pioneer/home.png) | ![Dark Home with six labeled source tiles and shortcuts](docs/native/home.png) |
| ![Pioneer System menu with a scrolling list](docs/screenshots/pioneer/system.png) | ![Settings with nine groups and Favorites](docs/native/settings.png) |
| ![Pioneer firmware information and update menu](docs/screenshots/pioneer/information.png) | ![Material system information showing the build and stock reference](docs/native/details/info.png) |

Pioneer’s Home image comes from its [India product page](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/). The System and information images come from [page 2 of its update guide](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2).

All 72 Material images are emulated with demo inputs. Seven images come from the assembled controller in the Unicorn ARM emulator. A separate compact ARM test program under QEMU captured all 64 detail pages and Home with a sample clock, neutral sound settings and no phone. These are full 840 × 480 frames. The compact view shows the middle 800 columns.

## What the controls do

**Wireless testing.** Run `./build.sh vm-wireless-test` for the [isolated Android Auto and CarPlay checks](docs/WIRELESS.md#run-the-wireless-emulator). The test uses simulated phones and leaves the USB drive untouched.

**Sources.** After two seconds on an uninterrupted Pioneer Home screen, Material takes over. Bluetooth audio, Radio, USB and AUX open Pioneer’s own screens when available. CarPlay and Android Auto require an existing, allowed **wired USB** session. Stock 8.11 has no enabled Wi-Fi or wireless projection. The physical Wi-Fi chipset is unknown. [Source routing](docs/SOURCE-ROUTING.md) · [Wireless limits](docs/NATIVE-WIRELESS.md)

**Return to Pioneer.** Touch Pioneer Home during the wait or tap **Pioneer** on Sources or Settings to stay with factory Home for this boot. Pioneer handles pairing approval, priority screens, direct file selection, microphone calibration and installation. See [Material controls and handoffs](docs/MATERIAL-PARITY.md) for what works from the new interface.

| 13-band equalizer | Subwoofer |
| --- | --- |
| ![Graphic equalizer with a selectable gain curve](docs/native/equalizer.png) | ![Subwoofer level, crossover and phase](docs/native/subwoofer.png) |
| **Display** | **Home with a sample clock** |
| ![Day and night brightness settings](docs/native/display.png) | ![Compact ARM test view of Home with the clock enabled](docs/native/details/home-with-clock.png) |

**Sound.** The controller can request Custom1/Custom2 EQ, subwoofer, balance, fader, Bass boost, Loudness, Auto level control and Sound Retriever changes when Pioneer allows them. Opening Material sends no audio changes. Leaving it does not undo edits. Use **Settings → Spatial audio → Listening presets** for stereo tuning. **Phone audio** shows CarPlay, Android Auto and Bluetooth input support. The examined stock phone inputs carry at most two channels. Material has no live Atmos decoder for them. [Native sound controls](docs/NATIVE-AUDIO.md)

**Display.** Sunlight temporarily increases contrast and requests Pioneer’s maximum daytime backlight. [Compare Dark and Sunlight](docs/LIGHT.md#dark-and-sunlight-under-the-same-simulated-limit) with the same simulated 60% limit on a 100% request. The reference caps are all 100%. Pioneer controls the actual limit. Physical brightness and refresh rate are unmeasured.

**This boot only.** Material keeps up to 12 Favorites, tile order, clock offsets and local preferences in memory. [The settings guide](docs/SETTINGS.md) explains which controls can send changes to Pioneer.

**Day colors.** Open **Display → Day colors** to adjust midtones, contrast and warmth against a gray ramp. Reset colors restores neutral settings. This affects Material in Day mode only.

**Music.** Bass Enhancer rolls off deep rumble below 40 Hz in the processed stereo path. It leaves Pioneer Bass Boost, Loudness and your EQ alone. If an older preset raised them, check those values separately.

## Linux 6.18 ARM lab

Use [the Linux 6.18 build and driver guide](drivers/lts/README.md) to boot a VExpress guest, compare driver behavior with 8.11 and inspect the remaining Gerda board work. The normal firmware build still uses the original Linux payload.

## LIVI interoperability

Based on LIVI by Lasse Heitgres (https://github.com/f-io/LIVI)

See [the comparison and ARM tests](docs/LIVI-PORTS.md) for wireless setup, display calibration, audio processing and the optional buffered stereo decoder. A standalone AirPlay 2 receiver and live Atmos playback remain unavailable.

## Run the firmware emulator on macOS

Tested on Apple silicon with Xcode Command Line Tools, Homebrew and Rust via rustup.
From the project root, run

```sh
brew install bash make coreutils findutils util-linux llvm lld gawk gnu-sed jq lzo unicorn sdl2 pkgconf
rustup target add armv7a-none-eabi
./build.sh vm-test
./build.sh vm
```

The first build fetches missing pinned Pioneer inputs and Rust dependencies.
`./build.sh vm` boots the AVH-Z5190BT controller from reset with a temporary
Material candidate and a desktop display accelerator. Use **Pioneer UI** to switch to factory Home. Click the
gear to open Settings, then close it and press **H** to return to Material.
Click or drag to operate the touchscreen. **Esc** quits.

To mirror Mac Now Playing, install [media-control](https://github.com/ungive/media-control)
with `brew install media-control`, then run `./tools/run-panel.sh --now-playing`.
Start a song on the Mac and select **Bluetooth** in Material. This optional
[read-only preview](docs/CONTROLLER-VM.md#mac-now-playing) follows metadata,
progress, cover art and colors. Playback stays on your Mac.

Use `./build.sh vm-native` for the ARM rasterizer and Pioneer's two display
buffers. Run `./build.sh vm-bench` or `./build.sh vm-native-bench` to
[measure visible frames and touch response](docs/CONTROLLER-VM.md#measure-frame-and-touch-timing).
Use `./build.sh vm-stock` for the unmodified India 8.11 controller.
`./build.sh vm-material` still runs the isolated Material harness.
On macOS, `tools/run-panel.sh` and `tools/run-panel.sh --self-test`
use the default VM and test.

The emulator simulates the missing startup peer and board devices. It runs the
ARM controller only. Linux, audio playback, connected phones and real receiver
hardware are outside the simulation. See [controller tests and limitations](docs/CONTROLLER-VM.md).
The full packaging targets below still require Linux.

## Build and verify locally

Install the [Linux prerequisites](docs/NATIVE.md#host-prerequisites-x86-64-linux), then run the native target.

```sh
rustup target add armv7a-none-eabi
./build.sh receiver-native
(cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
```

One Material 07 engineering build passed [all 19 ARM scenarios](docs/NATIVE.md#measured-results). All 122 package checksums matched. On a PC, `native-original` reconstructed the original India 8.11 file byte for byte. Recovery on a receiver remains unverified.

The [native build guide](docs/NATIVE.md) covers parallel builds, offline rebuilds from `source.zip` and local stock file reconstruction. For measurements from your build, see `Builds/native-latest/logs/`.

### Earlier targets

* `./build.sh` or `./build.sh receiver` builds the [vendor-free Material 06 kit](docs/RECEIVER.md) in `Builds/receiver-latest/`. [90 historical captures](docs/receiver/README.md)
* `./build.sh release` builds the separate [Linux workbench 05](docs/INSTALL.md) for QEMU/VExpress in `Builds/latest/`. [Local restore](docs/RESTORE.md) · [Earlier images and credits](docs/screenshots/README.md)
* For a browser preview of shared settings and stereo audition, run `rustup target add wasm32-unknown-unknown && ./build.sh ui` and open `headunit.html`.

## Official stock updates only

The stock reference is [Pioneer India’s AVH-Z5190BT/XNID 8.11](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) (`CVJ2791-G.avh`). The physical unit’s suffix and installed version are unknown. The [official stock checks and instructions](docs/FLASHING.md) apply only to Pioneer’s unmodified download on a confirmed `/XNID` unit running an older version. No custom install, downgrade or same-version reinstall is established.

[Build details](docs/BUILD.md) · [Startup](docs/NATIVE-STARTUP.md) · [Engineering](docs/ENGINEERING.md) · [Sources and licenses](docs/PROJECTS.md) · [Changes](CHANGELOG.md)
