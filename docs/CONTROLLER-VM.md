# AVH-Z5190BT controller emulator

From the repository root, use the [macOS prerequisites](../README.md#run-the-firmware-emulator-on-macos).
The emulator uses Unicorn 2 and SDL2 on a little-endian host. The first run
also needs the pinned Pioneer files and Rust dependencies.

| Command | What it runs |
| --- | --- |
| `./build.sh vm` or `./build.sh vm-native` | Boot a temporary Material candidate from ARM reset, wait for stock Home and show Material |
| `./build.sh vm-stock` | Boot the original India 8.11 controller and stay in Pioneer |
| `./build.sh vm-material` | Run the isolated Material harness with its own simulated services |
| `./build.sh vm-test` | Run the isolated harness checks followed by the native boot and navigation test |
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
  list, open Home (43) and dismiss Loading (71). These timings and messages
  are simulated inputs. The firmware allocates and draws the windows.
* The host observes window requests at `0x2045ef48` and supplies the
  missing peer response through `0x20425a60` at idle. If the display
  stack empties, the host requests Home because no AV service supplies
  a background window. Mouse input calls the calibrated touch producer
  at `0x204240f0`. The host preserves release acknowledgements when
  Task 31 preempts a producer running at idle priority.
* SDL reads the guest front buffer. The host implements the observed
  clear, fill and indexed tile commands with scaling and alpha blending.
  Other display operations and peripheral timings are incomplete.
  For a large register trace after fetching stock inputs, run
  `tools/firmware-vm.sh --test --trace 2>out/stock/trace.log`.
