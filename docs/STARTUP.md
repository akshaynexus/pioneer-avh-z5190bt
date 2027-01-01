# Material startup on AVH-Z5190BT 8.11

This guide covers the Linux workbench built with `./build.sh release`. For Material 06 use the [freestanding application guide](RECEIVER.md). The workbench has no physical update or recovery function.

Build 05 puts the ARM interface in the Linux startup sequence. **The first interactive screen in the ARM guest is Material Home.** The Pioneer application on the other processor still controls the physical display. It has not handed that display or real touch events to this software. The custom file has no verified USB installation or recovery path.

## See the packaged system run

On compatible x86-64 Linux, run the following from a saved build. The first command opens the receiver window. Escape closes it. The second verifies the same path without a graphical desktop.

```sh
./run-boot.sh
./run-boot.sh --self-test
```

The launcher checks the build hashes and copies the filesystem slice out of the experimental update. A separate VExpress kernel and initramfs mount the slice read-only. There is no host network or physical device passthrough. The test-only observer lives in memory, outside the candidate. On a cold boot the window waits for the first complete frame. Try Settings → Sound → Equalizer & presets. Tap the star, return to Settings and reopen the page from Favorites. Try the sliders in Equalizer, Subwoofer and Display. System → System information identifies Material 05. A fresh profile starts dark at maximum daytime brightness. Try **Settings → Spatial audio** for the local Dolby Atmos and stereo controls.

### What persists

`run-boot.sh` and `run-panel.sh` share a locked profile on this computer. See [profile paths and audio playback](INSTALL.md). Each boot still starts with a fresh read-only guest. The launcher supplies the saved preferences before the service draws its first visible frame. A self-test uses a separate temporary profile, shuts down the first guest, then boots a second guest and checks the restored EQ, theme, wallpaper and pinned page. Undo only covers the current editing session.

The private virtual display connection uses `AVH4`. The guest accepts one length-delimited JSON profile of up to 64 KiB and an optional RGB image of exactly 840 × 480 × 3 bytes. Loading is restricted to the unclaimed VExpress display. No paths or image decoder are supplied by this interface. On touch release, resume, exit and a poll that changes the view, the guest returns a validated settings snapshot. The host saves changes under its own profile directory. This exchange is specific to the virtual display. A physical board still needs a persistent settings service.

A song argument starts the packaged ARM audio process under user-mode emulation on the computer. It uses the same profile as the guest. The private display connection carries video, input and preferences. The desktop player supplies listening output. These tests do not exercise the car amplifier.

## How the original image is checked

The [local installer](RESTORE.md) starts the staged Linux filesystem in an isolated guest before selecting it. The original and Material images use the same observer harness. The original test verifies the presence of factory startup files, observes `rcS` starting and finishing, and checks that the Material hook, directory and running service are absent. It never injects the new interface into stock. The observer exits after printing `AVH-STOCK PASS`. This covers Linux startup only. The separate Pioneer display application and receiver updater are outside the guest.

## What starts the panel

1. The stock board configuration selects `init=init` on a SquashFS root. The guest uses the same `/init` script on the candidate filesystem. It places a read-only, empty temporary mount over `/lib/modules` to keep the physical board drivers off VExpress. The files inside the image remain unchanged.
2. Panasonic's script runs `/sbin/init` from the original BusyBox. The original inittab prepares temporary storage and invokes `/etc/init.d/rcS`.
3. The added executable `/etc/init.d/S60material` enters `/opt/avh-lab/avh-panel service start`. It makes a single background launch attempt. A directory lock prevents duplicate services. There is no restart loop. Pioneer’s existing startup files and the later `S70autostart` entry remain in place.
4. The service loads its profile from `/var/run/avh-material/settings.json` and renders Home. The private directory has mode 0700. The socket accepts same-user requests and validates message type, coordinates and device indices. On the original Linux filesystem `/var` is temporary. A persistent board profile needs an approved storage location.
5. The display owner supplies a destination. In the interactive guest the original ARM GStreamer libraries deliver UYVY frames through an in-memory appsink and a private virtio port. SDL2 presents those bytes at 840 × 480. Pointer input returns to the same ARM service. The observer never starts a second panel.
6. The startup test also exercises the original stop convention. The `stop` action drops the active display and exits the service. The temporary guest then powers down. A real ignition cycle, camera interrupt, receiver shutdown and recovery remain untested.

## Display owner integration

The owner controls who can display a frame. On a physical board the default route is `awaiting-owner`. Starting Linux alone cannot move the receiver's LCD away from the existing application. No service writes raw display registers or takes a camera layer.

* The packaged `libavh-video.so` and `avh-video.h` implement a GStreamer 0.10 adapter. The 8.11 `omx_videosink` advertises packed UYVY. The test obtains its static pad template without bringing up the hardware. It checks the complete Settings, pressed navigation button and EQ buffers against independently captured RGBA scenes converted to UYVY, including presentation times and durations.
* Once granted focus, the owner can pass a stopped bin containing its assigned sink to `avh_video_connect`. It returns a borrowed appsrc belonging to the bin. For an existing dedicated source, `avh_video_configure` preserves the 30 fps ABI. Use `avh_video_configure_fps` to negotiate 30 or 60 fps before starting the pipeline. This sets the media caps and buffer duration. Display clock selection remains with the owner. The owner starts the pipeline and monitors its bus. Use the negotiated stride convention. The template admits both 840 pixels and 1,680 bytes. The actual board convention still needs confirmation.
* On one rendering worker send `AVH_RESUME`, then native-coordinate down, move, up, cancel and poll events through `avh_video_send`. Supply the pipeline running time in nanoseconds. An unchanged frame returns zero. A full queue returns −2 before accepting a new input event. On errors yield focus and discard the session.
* For camera, phone or other priority events, hide the layer in the owner immediately. Send suspend or close and stop the pipeline on the worker. An input in progress is discarded. Require a new focus grant before showing the layer again. Verify arbitration with a real head unit on a service bench.
* The private service also supports an RGBA owner, and a Linux framebuffer with explicitly granted evdev input. Discovery is limited to the virtual board with its named display and test touch device. No usable Linux framebuffer and evdev pair has been established on this Pioneer. See [the surface protocol](SURFACE.md).

There is no verified call from the factory display manager into this adapter. The original application partition stays intact. An on-device test still needs the actual ownership and input callbacks, physical audio routing, a known-good recovery path and model-specific update acceptance.

## Evidence

* `reports/startup.log` records the original init chain, the running service, native framebuffer comparison, virtual evdev taps, suspend and resume, handoff to Settings, GStreamer, the day and night light signal, JOC audio changes and stop.
* `reports/boot-tests.log` covers both installed digests, interactive controls, the profile round trip, the second boot and the byte-for-byte stock restore. `out/boot/` contains 840 × 480 frames decoded from that live ARM video stream. `out/panel/` contains separate design renders from shared code.
* `reports/container-tests.json` and `reports/stock-xz.json` bind the checks to the update bytes. The latter executes the pinned 8.11 ARM SquashFS decoder in CPU emulation with synthetic memory and storage pages. It compares the output of every identified XZ stream with liblzma at both 1 KiB and 4 KiB input granularity. This verifies decompression in isolation. The stock kernel, application processor, bootloader and updater have not run together.
* `./run-test.sh` replays the startup and integration tests. Run `./build.sh compression` in the source tree to repeat the decoder comparison with the pinned kernel.
