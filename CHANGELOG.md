# Changes · AVH-Z5190BT 8.11

## Material 07 · native controller Home

* Linked a dark ARM32 Home screen into the local Pioneer India 8.11 controller at five sites. The link binds 72 stock services, enforces strict ARM alignment and makes one early memory reservation. [Startup and limits](docs/NATIVE-STARTUP.md)
* Added a two-second wait on Pioneer Home, touch bypass, a **Pioneer** button and automatic handback on interruptions. [Source selection](docs/SOURCE-ROUTING.md) opens eligible Pioneer screens, including existing, allowed wired USB CarPlay and Android Auto sessions. Wi-Fi and wireless projection remain unavailable.
* Connected [Custom EQ, subwoofer, Stage and four tone controls](docs/NATIVE-AUDIO.md) without volume or mute commands. Single-axis changes preserve the other axis. Interrupted edits respect Pioneer locks. Profile loads and resets preserve live balance, fader and tone. Unknown slopes stay unselected and speaker shortcuts show the correct units.
* Added read-only receiver time, dimmer scheduling and [backlight feedback](docs/LIGHT.md) with Pioneer thermal limits. The [69 emulated captures](docs/native/README.md) include all 61 settings pages. [The settings guide](docs/SETTINGS.md) distinguishes live controls from session preferences and audio previews. Apple Music Dolby Atmos over projection remains unsupported.
* Added `./build.sh receiver-native` and `Builds/native-latest/` with editable source, checksums and [build evidence](docs/NATIVE.md#required-build-checks). The default target remains Material 06. Linux workbench 05 stays separate.
* [One engineering build](docs/NATIVE.md#measured-results) passed all 19 ARM scenarios and the isolated service checks. The compact stress run completed 1,029 renders. All 122 package checksums and 37 block sums matched. Local reconstruction reproduced the original India 8.11 file byte for byte.
* Cut the work per frame. The playback position, volume overlay, equalizer drags and new artwork redraw only their own area, and the display copies only what changed. Album art can use [checked NEON loops](docs/ENGINEERING.md#neon-pixel-loops). Settings pages slide in without the staggered fade, and new covers fade in instead of sharpening.
* **Engineering build. Keep it off USB.** Cold boot, abnormal restart, camera and call priority, real hardware behavior, updater acceptance and [physical recovery](docs/RECOVERY.md) remain unverified.

## Material 06 · receiver application

* Changed the default `./build.sh` target to the [ARM receiver application](docs/RECEIVER.md). Use `./build.sh release` for the Linux workbench. Outputs and latest links are separate.
* Added a freestanding task and C interface for rendering, touch, keys, focus changes, profile storage, playback, tuner commands, source selection, lighting and PCM. The receiver owns device access. Added input cancellation on stale or malformed gestures and full-curve drag and undo.
* Added a temporary Sunlight mode with automatic cancellation on night or headlight input. Requested brightness and hardware feedback are distinct. Added UYVY, RGBA, BGRA and both 565 output orders with stride checks.
* Added [90 ARM captures](docs/receiver/README.md), including every detail page. Playback and tuner captures use sample responses. Added repeatable builds and a separate controller assembler requiring an actual board-linked program. No working Pioneer startup link, hardware flash or physical rollback has been demonstrated.

## Development build 05

* Added a single [local installer](docs/RESTORE.md) for Material and Pioneer India 8.11. It validates a staged image and boots its Linux filesystem before switching the active file. Stock restoration works independently of the custom image.
* Verified the original startup sequence without the Material service. The build now checks both installed images, the saved Material profile after a cold boot and the exact restored bytes before packaging.
* Added a [25-image comparison gallery](docs/screenshots/README.md) with the Pioneer sources, live ARM guest frames and detailed native settings. Added a catalog font check and tested subwoofer adjustments in the booted UI.
* Included the original 8.11 file and bench launcher in local builds. The public repository contains the source and gallery. The separate vehicle display processor, phone sessions and receiver USB recovery remain unverified.

## Development build 04

* Made Dark the default palette independently of the backlight. The Light and Follow dimmer options remain available. The day preset starts at maximum.
* Expanded Settings to 61 detailed pages and 72 choice lists. Added the [settings index](docs/SETTINGS.md), source-specific picture banks, clock and calendar, custom background import, 16-point touch calibration, sound memory, input and phone preferences, disc language codes and device status.
* Added local Dolby Atmos controls for JOC streams with a choice of 5.1.4 or 5.1 rendering. Center, height and surround trims affect the cabin mix. Stereo controls include width, ambience, rear delay, seat and media volume.
* Connected the booted ARM panel to the saved desktop profile, optional local image and audio monitor. Verified profile recovery across a complete shutdown, including a favorite, an edited EQ curve and the theme.
* Hardware activation, Apple Music Atmos over phone projection and custom USB flashing are still unverified. This is a local test build.

## Development build 03

* Added a Linux boot service for Material Home. The original Panasonic init, BusyBox, rcS and vendor applications stay in the image. A private control socket supports display handoff, suspend, resume and stop. [Startup and display integration](docs/STARTUP.md) explains how the physical owner would use it.
* Linked a display adapter against Pioneer's original GStreamer 0.10 libraries. The service delivers packed UYVY frames to the owner's video source. The ARM guest checks the advertised sink caps and the captured bytes for Settings and EQ.
* Added `run-boot.sh` to operate the booted ARM service through a private virtual display. `out/boot/` contains actual guest video frames. Fixed taps lost on resume when Linux suppresses repeated touch coordinates.
* Tested the candidate's XZ streams with the ARM decompressor inside the original Linux image. The parallel build checks coverage and exact agreement with liblzma.
* The package still carries Pioneer version 8.11. The physical display and touch manager, wireless radio, live phone sessions, updater acceptance and recovery remain unverified. Do not use the custom file in the receiver.

## Development build 02

* Added a native ARM panel session over inherited display and input pipes. A compositor can suspend and resume the panel without committing a partial gesture. See [the display interface](docs/SURFACE.md).
* Added `run-panel.sh` and a Rust desktop viewer. It extracts and runs the actual packaged ARM panel and PCM mixer. Passing a local song enables stereo listening. The dummy-device test verifies navigation, suspend, drag preview, profile commits and 12,000 stereo frames.
* Fixed console screenshot paths containing spaces and added regression tests. The host viewer uses SDL2. The ARM applications have no SDL dependency.
* Physical installation, vehicle integration, wireless phone sessions and Apple Music Atmos remain unverified. Use [Installation](docs/INSTALL.md) for local testing.

## Development build 01

This is the first local package. Its internal Pioneer version stays at 8.11. The build number belongs to the project.

### Driver controls and audio

* Replaced the prototype screens with lightweight Material views. Added 37 settings pages, 47 option lists, favorites, touch adjustment, quick source access and separate day and night levels. The native application and HTML use the same settings catalog.
* Added two 13-band EQ profiles, preset editing, undo, subwoofer level, crossover, polarity, balance, fader, speaker distances, delays and cabin rendering. A running PCM process can pick up a saved setting.
* Added experimental local JOC file rendering, including a 5.1.4 test and a separate cabin mix. The Pioneer projection formats examined so far expose one or two channels.

### Internal wireless components

* Added an onboard SDIO path with driver, radio and calibration checks, local 5 GHz networking, Bluetooth service adapters and an authorized accessory interface. No external Wi-Fi or USB receiver is required by the design.
* Implemented Android Auto setup and a local virtual accessory transport for the Pioneer USB-oriented library. Added CarPlay setup, Bonjour controller selection and the Pioneer controller request. Both protocols still require real phones and a qualified board for full projection.
* Tested these stages against virtual Bluetooth and Wi-Fi devices. Hardware-specific profiles, credentials and RF calibration are deliberately absent.

### Packaging

* Added a parallel Linux build with locked Rust dependencies, versioned source and binaries, offline inputs, checksums, a temporary ARM installer, removal and read-only QEMU replay.
* Rebuilt the factory container byte for byte before inserting the custom runtime. Kept the stock application, kernel, board description, startup and trailing data intact. Validated all 37 block sums and compared the original filesystem entries.
* The update contains additional applications and reference modules. It leaves the original application running at startup. The physical updater has not accepted this package in any test. Use [the bench procedure](docs/INSTALL.md).
