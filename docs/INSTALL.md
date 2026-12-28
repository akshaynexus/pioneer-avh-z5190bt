# Install and test the custom software

This guide covers the Linux workbench built with `./build.sh release`. For Material 06 use the [freestanding application guide](RECEIVER.md). The workbench has no physical update or recovery function.

**This build can be tested on a computer. Keep its `.avh` away from the Pioneer USB updater.** The virtual machine boots a separate VExpress kernel with the Linux filesystem taken from the packaged update. It bypasses no receiver protection and does not exercise the Pioneer bootloader, updater or physical display.

## Install or restore an image locally

From a saved build, use `./bench-update.sh apply material` and then `./bench-update.sh run`. Press Escape to close Material. To choose the original image use `./bench-update.sh apply stock`. A stock run verifies Linux startup in the terminal. The factory display processor is outside the emulator. See [install, switch and recover](RESTORE.md) for persistence and failure handling.

## Boot directly into Material

In the saved build directory on x86-64 Linux with SDL2, run one of the following. The viewer starts a bundled ARM virtual machine with the Linux filesystem from the rebuilt update. It waits for the booted service to produce the first Home frame before showing the window. This shortcut opens Material regardless of the image selected by `bench-update.sh`. It leaves the selection alone.

```sh
./run-boot.sh
./run-boot.sh --self-test
```

Use touch or a mouse. Press Escape to shut down. A fresh profile starts in dark mode at 48/48 daytime brightness. Open **Settings → Display & touch → Theme & clock** to change appearance. Use the Display shortcut to set separate day and night levels. See the [full settings index](SETTINGS.md).

The self-test runs two cold boots with a disposable profile. It checks the original media path, touch, dark and light themes, spatial settings, EQ, favorites and restoration of saved edits. Look for `AVH restart passed` and two `AVH-LIVE PASS` lines. With `qemu-arm` installed it also tests a short local JOC clip. See `out/boot/` for captured frames and [startup](STARTUP.md) for hardware limitations.

### Listen while editing

Both launchers take one local file. Audio requires `qemu-arm`. Install FFmpeg for conventional audio and image import. The first example uses the supplied, very short test clip. For listening tests, use a longer local file and start at low volume.

```sh
./run-boot.sh fixtures/openjoc/timestamps.ec3
./run-boot.sh "/path/to/your song.flac"
AVH_BACKGROUND="/path/to/your image.jpg" ./run-boot.sh
```

* Open **Settings → Spatial audio → Dolby Atmos**. Choose Auto · JOC and 5.1.4 or 5.1 before starting a raw 48 kHz JOC file (`.ec3` or `.eac3`, up to 32 MiB). Off · stereo uses conventional decoding. Mode and layout apply to the next file. Center, height and surround trims feed the current mix. Height is available only in 5.1.4. The desktop monitors two channels.
* Use **Spatial audio → Stereo soundstage** to change width, ambience, rear delay and seating position. Release a slider to apply the change. Press Space to pause or resume playback.
* After importing a picture, select **Settings → Display & touch → Background & clock → Home background → Imported image**. High contrast hides images for readability. The launcher stores a single cropped RGB image next to the profile. Importing another replaces it.

## Try the browser preview

Open `headunit.html` in a current browser. All fonts, controls and WebAssembly are local. Use the EQ and subwoofer controls, compare A and B, try the separate daylight and night profiles and pin commonly used settings. The file selector accepts local audio for auditioning. The browser auditions stereo and stores any imported background separately. Export a profile to use the settings in the ARM player. The export excludes the image. The browser cannot adjust the car.

See `out/panel/` in the saved build for native ARM screen layouts. The host renderer produces these from the same Rust drawing code.

## Use the compiled ARM panel and audition the EQ

From a saved build on x86-64 Linux with SDL2, `qemu-arm` and a graphical session, run one of these commands.

```sh
./run-panel.sh
./run-panel.sh "/path/to/a local song.flac"
./run-panel.sh --self-test
```

The first command opens the touch interface. The second uses FFmpeg to decode a local file and the packaged ARM mixer to process it. Start at low playback volume. Drag a slider and release to apply the profile. The Space key pauses or resumes local playback. Escape closes the window. Losing focus pauses playback and cancels any gesture. The self-test uses dummy video and audio drivers, a temporary profile and a synthetic tone. It works without a desktop.

The launcher checks the saved hashes and extracts `avh-panel` and `avh-audio` from the exact update into a private temporary directory. It runs them under user-mode QEMU. It does not install them or start a radio. The desktop application provides a window and two-channel listening output. PCM channel separation is tested separately in the guest. Bluetooth, camera and phone functions still require compatible hardware and an authorized interface.

## Save and transfer settings

Both launchers use one profile at `$XDG_STATE_HOME/avh-z5190bt/settings.json`, defaulting to `~/.local/state/avh-z5190bt/settings.json`. A private lock prevents two viewers from changing one profile. To isolate your changes, choose a fresh folder with `XDG_STATE_HOME=$(mktemp -d) ./run-boot.sh`. To import the browser export, close the viewer, preserve the existing file, and place the exported JSON in that directory as `settings.json`. The native panel validates the file at launch. Exiting leaves your settings in place.

## Run the packaged update in the isolated guest

On the x86-64 Linux development machine, open a terminal in the saved build directory. From the project, this is `cd Builds/latest`.

```sh
sha256sum -c --quiet SHA256SUMS
./run-test.sh
```

This checks the files again before starting the bundled Linux QEMU program. Host system libraries are required. The two guest runs use an emulated ARM Cortex-A9 board without host networking, USB passthrough or persistent disk writes. It extracts only the filesystem slot to a temporary file. A separate RAM image contains the tests. The guest installs the ARM apps in RAM, compares their bytes to the packaged copies, checks repeat installation and removes them. It also runs touch, PCM, Bluetooth and wireless setup tests with virtual peers.

* The startup run ends with `AVH-BOOT PASS`. The integration run ends with `AVH-LAB PASS`. Each powers the guest down. See `out/vm/startup.log` and `out/vm/container.log`. The corresponding release logs are in `reports/`.
* A checksum mismatch, timeout, `AVH-BOOT FAIL` or `AVH-LAB FAIL` invalidates the run. Preserve the log. Do not infer compatibility from a boot message or from one successful protocol exchange.
* To repeat the full report check in a built source tree, run `./build.sh replay` there. It also checks the original image, the experimental package and the runtime. The result is `analysis/container-tests.json`.
* To stop the virtual test, interrupt the terminal command. The guest uses temporary storage. There is no installed firmware to uninstall on the host.

## Run just the ARM apps under qemu-user

These steps use `qemu-arm` in a **disposable Linux development environment**. Use a normal user. They also work on an authorized compatible ARMv7 Linux bench by omitting `qemu-arm` for each command. Do not run this procedure on the car. The path `/tmp/avh-811-test` is fixed. Start only if it is absent. A separate private directory keeps preferences out of the installer.

```sh
set -eu
test ! -e /tmp/avh-811-test
test ! -L /tmp/avh-811-test
umask 077
prefs=$(mktemp -d /tmp/avh-preferences.XXXXXXXX)
qemu-arm out/avh-bench-armv7 install
qemu-arm out/avh-bench-armv7 verify
app=/tmp/avh-811-test
cp "$app/example-settings.json" "$prefs/settings.json"
qemu-arm "$app/avh-panel" selftest
printf 'read\nsave %s/home.png\nquit\n' "$prefs" |
    qemu-arm "$app/avh-panel" console "$prefs/settings.json"
printf 'Settings and screenshot saved in %s\n' "$prefs"
```

To use the console interactively, run `qemu-arm "$app/avh-panel" console "$prefs/settings.json"`. Valid commands are `tap X Y`, `save FILE.png`, `read` and `quit`. Coordinates use an 840 × 480 canvas. The browser export and native settings share a schema. Use a new output filename when rendering audio.

```sh
qemu-arm "$app/avh-audio" tune input.wav "$prefs/settings.json" A 4.1 "$prefs/cabin.wav"
```

The optional audio example expects a stereo WAV you supply. The receiver service needs genuine hardware interfaces and credentials. The sample board definition is deliberately incomplete. The installer starts no services and loads no drivers.

## Remove the temporary ARM apps

Close any programs using the installation. In the same saved build directory run the following.

```sh
qemu-arm out/avh-bench-armv7 verify
qemu-arm out/avh-bench-armv7 uninstall
test ! -e /tmp/avh-811-test
```

Installation is idempotent for the same bytes and modes. Removal refuses changed files or additional content. Keep any preferences you created separately. If verification fails, inspect the directory and identify the build that installed it. Do not delete unrecognized content.

## Vehicle installation

A verified custom installation and rollback path is still missing. See [Pioneer updates](FLASHING.md) for the stock-only steps and the remaining conditions before a receiver trial.
