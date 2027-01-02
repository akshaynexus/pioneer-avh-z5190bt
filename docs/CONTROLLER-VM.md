# AVH-Z5190BT controller emulator

For player renders with your own PNG, see [Now Playing artwork](PLAYER-ARTWORK.md).

The display controller runs separately from Linux. These commands exercise the UI, its receiver interfaces and the controller emulator. Use the [kernel tests](KERNEL-BENCHMARKS.md) for 3.14.19 and 6.18.71. Switching the Linux guest does not change the controller renderer.

For Linux testing, use `./build.sh vm-linux-3` first, then `./build.sh linux-6` and `./build.sh vm-linux-6` on an x86-64 Linux host. Those windows show the Linux workbench. They exercise the ARM service under the vendor startup scripts, including the guest video path. The table below is for Material 07 on the display controller.

From the repository root, use the [macOS prerequisites](../README.md#run-the-firmware-emulator-on-macos).
The emulator uses Unicorn 2 and SDL2 on a little-endian host. The first run
also needs the pinned Pioneer files and Rust dependencies.

On x86-64 Linux, install SDL2 development files and pkg-config. If
pkg-config cannot find Unicorn 2, the VM installs the headers and library
from the same pinned package under `tools/include/unicorn` and `tools/lib`.
An offline build can supply that package through `AVH_CACHE`. No adjacent
checkout or machine-wide Unicorn installation is required.

| Command | What it runs |
| --- | --- |
| `./build.sh vm` | Boot from ARM reset and show Material using the desktop raster device |
| `./build.sh vm-native` | Use the ARM software rasterizer and Pioneer two-slot presenter |
| `./build.sh vm-stock` | Boot the original India 8.11 controller and stay in Pioneer |
| `./build.sh vm-material` | Run the isolated Material harness with its own simulated services |
| `./build.sh vm-test` | Run the isolated harness, then boot and navigate with both presenters |
| `./build.sh vm-bench` | Measure the desktop display path at 60 Hz |
| `./build.sh vm-render-bench` | Time the receiver's ARM drawing code under QEMU, before display output |
| `./build.sh vm-native-bench` | Run the same interactions through the ARM rasterizer and Pioneer presenter |
| `./build.sh vm-native-test` | Run just the native boot and navigation test |
| `./build.sh vm-stock-test` | Boot stock, navigate Settings and expand the factory AV grid |

The SDL window appears after the boot checks. Click or drag to operate the
touchscreen. To try the factory menus from Material, select **Pioneer UI**,
tap the gear and choose the tools tab. Close Settings with **×**. On factory
Home or the expanded factory AV source grid, tap the **Material UI** pill on
the right sidebar (between the Settings gear and Phone icon) — or press **H**
/ **Home** — to return immediately to Material in the same session. From
another window the shortcut first requests factory Home. **Esc** quits. Exit
before starting another build in this tree.

## Settings motion

Opening a category, detail or picker moves it in from the right. Going up
the menu hierarchy reverses direction, including when a choice closes its
picker automatically. The header fades in first. Each row follows 10 ms
later and the transition finishes in 245 ms. The sidebar and touch targets
stay fixed. High contrast skips the fades.

## Full-screen graphic equalizer

Select **EQ → Expand** from either the quick or the detailed editor. The
13 lanes fill the visible display. Tap a lane to select it, or step between
frequencies with the bottom arrows. **−** and **+** move the selected gain
by 2 dB. A vertical drag previews a change relative to the starting gain.
Release to apply it once. Moving into another lane cancels the gesture.
**Undo** restores the previous curve. **Back** brings back the sidebar.

## Wireless status

The desktop raster VM reads the local receiver's private status file every
500 ms. Run `AVH_WIRELESS_STATUS=/path/to/avh-wireless.status ./build.sh vm`
to select another file. Open **Sources → Apple CarPlay** or **Android Auto**.
The **Wi-Fi** row opens diagnostics and **USB** opens phone setup. Back
returns to the same phone screen. The VM reads receiver status independently
of the Mac’s own network. With no report it shows **Status unknown**.
An unreadable report, a stopped service and a missing adapter have separate
messages. **Available** means the radio is ready to pair. **Phone connected**
confirms a network link. Only a separate confirmation for the selected app
can show **Wireless projection active**. The current receiver service reports
the transport connection and has no media confirmation yet.

The VM maps four status bytes into its read-only mailbox. This interface is
absent on the physical controller. The Linux panel can read the file directly,
but the controller needs a validated Linux-to-display channel to do so.
See [receiver diagnostics](../receiver/RADIO.md#supervision).

## Mac Now Playing

From the repository root on macOS, run

```sh
brew install media-control
./tools/run-panel.sh --now-playing
```

The launcher sets `AVH_VM_NOW_PLAYING=1` for `./build.sh vm`. Start a song
in a player that publishes to Control Center, then tap **Bluetooth** on
the Material Home screen. Change songs on the Mac. Open **Equalizer** or
**Settings** to see the active album palette there too. Audio, volume and
transport stay on macOS. The VM displays the transport buttons for layout
preview and sends no commands back. **Esc** ends the session.

The SDL host reads [media-control](https://github.com/ungive/media-control)
full updates over a local pipe, including track and artist text, playback
state, duration, timing and optional artwork. It decodes PNG, JPEG or WebP
in memory and supplies a compact cover and a 256-byte playback report via
a guest read-only device. It opens no network port and saves no artwork.
If an app withholds artwork, the player uses its record illustration.
If the screen is empty, check that the track appears in Control Center and
that `media-control get | jq '{title, artist, playing}'` returns its metadata.

Ordinary VM launches, tests, benchmarks, native builds and receiver firmware
do not start the Mac reader. The accelerated VM test sends synthetic tracks
to exercise the same guest playback, artwork, color and clearing paths.

## Real Wi-Fi adapter and phone

[The real-adapter emulator](../tools/real-adapter/README.md) joins this window
to the receiver's Linux side, a USB Wi-Fi adapter plugged into the computer and
the computer's own Bluetooth. Set `AVH_VM_BLUETOOTH` to the port of its
Bluetooth service to use real phones in the window.

`--wander SEED` taps at random through Material and the Pioneer screens and
fails on a crash. `--script FILE` replays `tap X Y`, `wait MS`, `home` and
`shot FILE.bmp` lines.

## Measure frame and touch timing

Run one benchmark at a time with the host otherwise idle. Both use the same
stock touch producer as the interactive VM. The script taps all five rail
destinations three times, then reports 15 press and release results and
three 96-move EQ drags. It also opens Sound and the first detail page,
returns through both menus and toggles High contrast twice. A press
waits two refreshes before release. Feedback must change pixels in the
pressed rail button before release. A page transition requires changed
pixels beyond the rail and the requested page ID. An EQ move must change
the active band in the cropped 800 × 480 SDL image. The navigation test
includes settled frames. Use the continuously moving EQ for the visible
frame rate, calculated from changed frames and wall time.
The gap count flags intervals over 25 ms (1.5 refresh periods) between
distinct EQ images within each drag. This catches uneven pacing even
when the average reaches 60 fps.

The 60 Hz schedule uses two 17 ms guest intervals and one 16 ms interval
per 50 ms. A frame's deadline is 16.67 ms after its scheduled input poll.
Frame times include a late poll, guest input and drawing, pixel conversion
and the SDL surface update. Press and release times start at actual input
injection. The dummy SDL driver excludes the host compositor, physical
touch sensor, monitor scanout and backlight. Timings depend on host load.

The separate `Guest time` line uses the controller VM clock. It reports
visible EQ changes over 4,800 guest milliseconds and the longest gap
within each drag. Press latency covers only the presses that showed a
highlight before release. Read the count alongside the mean. These inputs
enter at the stock UI producer, downstream of the 125 ms hardware repeat
timer. Guest timing measures scheduling at the simulated display cadence.
It excludes the host's emulation cost and cannot predict LCD latency.

For an optional breakdown of guest work, generate a symbol map with
`llvm-nm -n --defined-only Builds/native-latest/controller.elf > out/symbols.txt`.
Set `AVH_VM_PROFILE=out/symbols.txt` when running `tools/firmware-vm.sh`
with that package's candidate, state address and `--bench`. Add
`AVH_VM_TIMELINE=1` to log selected calls during the drags. The block
counts estimate ARM instructions and the memory hooks count framebuffer
traffic. They do not model cycles, caches or bus timing. Profiling slows
the host, so `tools/compare-controller.sh` disables both options.

The desktop board runs the ARM scheduler, hit testing, settings, motion and
layout. Its virtual raster device runs the same Rust drawing operations on
the host, writing directly to the guest's RGBA canvas. SDL displays this
plane only while Material owns Home. The guest continues to render Pioneer
underneath. Between input polls the emulator runs stock timers up to the
last millisecond before the next refresh. This leaves the latest touch
sample close to the display interrupt.

Only the desktop build links the virtual device. Its ARM archive uses
the separate `controller-vm` Cargo profile. The receiver and `vm-native`
use the regular `receiver` profile with stock flip timing. Both share
precomputed glyphs and incremental UI redraws. Neither benchmark measures
the physical head unit or creates an installable update.

Use `./build.sh vm-render-bench` to separate drawing costs from the time
spent presenting a frame. It requires `qemu-arm` and the ARM build tools.
The compact harness runs the receiver renderer with its normal memory
limits. It times presses, page changes, motion and 288 EQ moves with a
simulated 60 Hz clock. Timings include the host command round trip. The
harness compares framebuffer checksums outside the timed interval, counts
only changed images and checks that transitions have visible intermediate
steps. A render under 16.67 ms leaves the rest of that frame for display
work. Use `vm-native-bench` to measure the complete emulated presenter.

## What the tests check

Both boot tests check the model string pointer selected by the firmware,
the scheduler and guest clock, SPI and touch interrupts, a populated front
buffer and the Home root at the top of the guest display stack. They save
the initial interactive frame to `out/stock/boot.bmp` and send touch events
through the controller. They require Settings to open, two System menu rows
to contain bright text pixels, and the close button to restore Home.

The native test checks the candidate's presentation state before and after
the factory round trip. It opens Equalizer, drags a band, checks the sound
revision and opens Material Settings. After another 30 seconds of guest time
it taps Sources and checks the page and clock again. None of these checks
establish physical audio output or fitness to flash.

## Board model and limits

* The controller starts at `0x20100000` and executes its own startup,
  constructors, µITRON scheduler and UI tasks. The cached and uncached
  DRAM windows share one backing allocation. If Unicorn rejects the NSACR
  write at `0x201004d8`, execution resumes at the next instruction. The
  model has no nonsecure CPU.
* The host generates interrupts at the idle task, enters the guest IRQ
  vector and checks end-of-interrupt writes. SPI NOR and settings are
  volatile. No USB device, disk, physical receiver or audio output is attached.
* The bootloader and external peers are simulated. Linux partition bytes
  are mapped for controller reads. The Linux processor, media services,
  phone protocols and DSP do not run. Sources that depend on those devices
  can remain unavailable. The clock uses host time and the stock weekday
  label can be stale.
* The startup notification at `0x202e275c` supplies model and region 4,2.
  The table at `0x20d08754` maps this pair to AVH-Z5190BT. Synthetic
  messages 37 and 45 enter the guest queue at `0x203685dc`. The host
  supplies a Source OFF status and asks the guest to initialize its source
  list, open the base window (21), open Home (43) and dismiss Loading (71).
  Window 21 stays under every screen and receives Pioneer's system messages,
  including Bluetooth pairing. These timings and messages
  are simulated inputs. The firmware allocates and draws the windows.
* The host observes window requests at `0x2045ef48` and supplies the
  missing peer response through `0x20425a60` at idle. If the display
  stack empties, the host requests Home because no AV service supplies
  a background window. Mouse input calls the calibrated touch producer
  at `0x204240f0`. The host preserves release acknowledgements when
  Task 31 preempts a producer running at idle priority.
* For Pioneer windows and the native presenter, SDL reads the guest front
  buffer. The host implements the observed
  clear, fill and indexed tile commands with scaling and alpha blending.
  Other display operations and peripheral timings are incomplete.
  For a large register trace after fetching stock inputs, run
  `tools/firmware-vm.sh --test --trace 2>out/stock/trace.log`.
