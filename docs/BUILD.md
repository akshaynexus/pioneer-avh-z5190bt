# Build, test and reproduce the package

## Build targets at a glance

* `./build.sh linux-3` builds the 3.14.19 reference image. `./build.sh linux-3-test` boots the ARM guest. `./build.sh linux-6` builds the 6.18.71 driver lab and runs its tests. `./build.sh linux-6-test` replays the saved lab. After both builds, `./build.sh linux-compare` tests them against one identical guest. See [test order, results and limitations](KERNEL-BENCHMARKS.md).
* `./build.sh vm-linux-3` opens the 3.14 ARM guest. Use `./build.sh vm-linux-6` after building the 6.18 lab. Append `-test` to either target for the headless check. `./build.sh vm-linux-compare` compares both with [one read-only runtime](KERNEL-BENCHMARKS.md#linux-panel-and-touch). The firmware controller has its own [emulator](CONTROLLER-VM.md).
* `./build.sh vm-wireless-test` exercises the app stack on 3.14. After the Linux 6 build, use `./build.sh vm-wireless-6-test` for 6.18 or `./build.sh vm-wireless-compare` to boot one image on each kernel. The latter command shares userspace and checks the image hash before and after each run. See [wireless testing](WIRELESS.md#run-the-wireless-emulator).

* `./build.sh` and `./build.sh receiver` (default) build the vendor-free **portable Material 06** kit into `Builds/receiver-latest/` without Pioneer downloads or a Linux guest ([RECEIVER.md](RECEIVER.md)).
* `./build.sh receiver-native` (and `./build.sh receiver-image` without `AVH_BOARD`) links **native Material 07** into the pinned local India 8.11 controller image and publishes `Builds/native-latest/` (`source.zip`, `CVJ2791-G.avh.candidate`, `image.json`, `SHA256SUMS`, logs, and emulated screenshots). Keep `CVJ2791-G.avh.candidate` off USB. See [NATIVE.md](NATIVE.md), [NATIVE-STARTUP.md](NATIVE-STARTUP.md), [NATIVE-TOUCH.md](NATIVE-TOUCH.md), [SOURCE-ROUTING.md](SOURCE-ROUTING.md), [LIGHT.md](LIGHT.md), [NATIVE-AUDIO.md](NATIVE-AUDIO.md), [NATIVE-WIRELESS.md](NATIVE-WIRELESS.md), and [RECOVERY.md](RECOVERY.md).
* `AVH_BOARD=<board-dir> ./build.sh receiver-image` runs the external full-board integrator assembler requiring `application.elf` and `application.rom` ([RECEIVER.md](RECEIVER.md#when-a-complete-board-build-exists)).
* `./build.sh release` builds the earlier **Linux workbench 05** into `Builds/latest/`. The host and emulator sections below cover that optional workbench. A saved Material 05 source archive carries its own earlier build script.

## Host

This build was developed on **x86-64 Arch Linux**, using Rust 1.100.1 and GNU make with grouped targets and a jobserver. Provision the host before using an offline archive.

* Use Rust stable with Cargo, rustup, the three targets below, rustfmt and Clippy. Use the version in `BUILD.json` for a close comparison.
* Install GNU make 4.3 or later, GCC, glibc development files, GNU binutils, GMP headers, Perl, bc, Bash, GNU coreutils, findutils, grep, sed, awk, file, util-linux, GNU tar, gzip, xz with liblzma, zstd, cpio, patch, curl, libarchive's bsdtar, zip, unzip and jq. The Linux 3.14 build also expects a writable executable `/tmp`. No elevated privileges are used.
* Install Clang, LLVM with `llvm-objcopy`, `llvm-objdump`, `llvm-readelf` and `llvm-ar`, LLD, SDL2 with development files, FFmpeg with ffprobe and QEMU user emulation with `qemu-arm`. The browser checks separately need Node, Playwright and Chromium.
* The scripts extract pinned x86-64 Arch builds of QEMU system emulation, SquashFS tools, Unicorn and binwalk under `tools/`. See `tools/packages.txt` and `tools/qemu-packages.txt`. The host must supply compatible shared libraries. These programs are local copies and do not change system packages. Reserve several GiB for compilation, archives, temporary Linux trees and test outputs.

```sh
rustup target add armv7-unknown-linux-musleabihf armv7a-none-eabi wasm32-unknown-unknown
rustup component add clippy rustfmt
```

## Start from the saved build

Use a fresh directory. This example starts inside the build that contains `source.zip` and the optional local archive `offline-inputs.tar.zst`. Verify it first.

```sh
set -eu
sha256sum --check --quiet SHA256SUMS
where=$(mktemp -d /tmp/pioneer-rebuild.XXXXXXXX)
unzip -q source.zip -d "$where"
if test -f offline-inputs.tar.zst; then
    tar --zstd -xf offline-inputs.tar.zst -C "$where/Pioneer firmware"
fi
cd "$where/Pioneer firmware"
./build.sh release
```

If the offline archive is present, the build checks its contents, points Cargo at the bundled crate sources, uses a project-local Cargo home and disables the download fallback in the fetch scripts. Rust itself and the host tools above remain prerequisites. For the networked workflow, leave out the offline archive. Downloads go through the pinned SHA-256 checks. If an upstream file has changed, stop and review its provenance. No other regional firmware is substituted.

## Parallel builds

`make` and Cargo share one job pool sized to every CPU. The Linux 6 lab also
builds its independent drivers side by side, and boots the VExpress guest
while it checks the board model and the Gerda configuration. Each of those
steps prints its log when it ends, followed by `AVH-TIME` and its duration.

## Build progress in AK Code

In an AK Code terminal, `./build.sh` reports the longer targets (`receiver*`, `release`, `firmware`, `kernel`, `linux-*`, `test`, `lint`, `startup`, the `*-test` and `*-compare` targets and the `*-bench` targets) to the thread's build list through [akcode-progress](https://github.com/akshaynexus/akcode-progress). Output and exit status are unchanged.

* **Percentage and ETA** come from the last successful run of the same target, saved under `out/progress-times/`. A first run has no history: the Linux 6 lab, `vm-wireless-compare`, `startup` and the `*-bench` targets then count their numbered steps, and other targets show the elapsed time and the crate being compiled.
* **Retrying** a target replaces its previous entry. AK Code removes a finished entry from the live list after a minute. A failed build stays in the history until you dismiss it.
* **Interrupting** a build with Ctrl-C or `kill` withdraws its entry. A build killed with `SIGKILL` cannot report that, so AK Code drops it after ten minutes of silence.

This happens only when AK Code provides a progress endpoint. Set `AKCODE_PROGRESS=0` to turn it off. Builds from an offline bundle run without it. Comparisons and benchmarks skip CPU and memory sampling and report every five seconds to keep their timing clean.

## Everyday commands

```sh
./build.sh ui                    # HTML, WebAssembly and native screenshots
./build.sh apps                  # UI, controls library and ARM applications
./build.sh test                  # Workspace and setup codec tests
./build.sh lint                  # Clippy with warnings treated as errors
./build.sh kernel                # Upstream Linux guest and reference drivers
./build.sh startup               # Assemble and boot the original Linux startup scripts
./build.sh compression           # Compare stock ARM XZ output with liblzma
./build.sh firmware              # Assemble, check XZ and run both ARM guest tests
./build.sh replay                # Run the current packaged runtime again
./build.sh receiver              # Default. Portable Material 06 kit (no vendor files)
./build.sh receiver-native       # Native Material 07 linked into local India 8.11 (Builds/native-latest)
./build.sh receiver-image        # Native Material 07 by default, or external board link when AVH_BOARD is set
./build.sh release               # Earlier Linux workbench 05, audio check and local bench package
./build.sh all-compare           # Both Linux comparisons in parallel
JOBS=4 ./build.sh ui             # Optional concurrency limit
OFFLINE_KIT=1 ./build.sh release # Also save local inputs for future builds
```

`./build.sh` defaults to the available processor count reported by `nproc`. GNU make schedules the independent tasks, Kbuild and BlueZ share its jobserver and Cargo compiles the ARM applications in one dependency graph. WebAssembly, bare-metal control code, ARM Linux and host tools have separate build outputs. The stock image is immutable. The file lock rejects overlapping builders in the same directory. Tool and firmware fetches check hashes before use.

The installer embeds the finished ARM binaries. Twelve independent jobs compare the candidate's XZ streams with liblzma under the same jobserver. Each uses the ARM routines from the pinned Pioneer kernel. Packaging waits for compilation, the XZ report, startup and integration tests, the live GStreamer session and host/ARM audio comparison. The source fingerprint must stay the same until publication. Use the top-level script for complete builds. Lower-level `cargo run` commands are for single-stage development. A failed job does not designate a new `Builds/latest`.

The initial driver build downloads a 78 MB Linux archive. Its downloader allows up to 30 minutes per attempt on slow networks. It retries transfers that stay below 1 KiB/s for 90 seconds. Parallel tasks share the verified archive. A checksum mismatch stops the build before extraction.

To supply specific downloads, set `AVH_CACHE` to a directory containing the original pinned filenames from the download lists, the driver SHA-256 manifests, `CVJ2791-G.zip` and both Pioneer PDFs. A first build without a local archive needs network access to Cargo and the listed download sites. Creating an offline archive additionally needs the sources for every target in Cargo.lock. `cargo fetch --locked` can prefetch these. The optional wireless comparison images are separate from the build inputs.

## Reproducing the native Material 07 build

Install the Linux host tools listed in [NATIVE.md](NATIVE.md) and add the Rust target with `rustup target add armv7a-none-eabi`. Run these commands from `Pioneer firmware` in a checkout or a fresh extraction of `Builds/native-latest/source.zip`.

```sh
./build.sh receiver-native
(cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
```

On a busy host, `JOBS=32 AVH_NATIVE_JOBS=4 ./build.sh receiver-native` gives GNU Make 32 jobs and caps the concurrent Unicorn scenario workers in `native-check` at four. By default, one worker runs per available CPU up to the number of scenarios. `JOBS` sets the overall job count and `AVH_NATIVE_JOBS` can lower the limit for the emulator. Every scenario still runs.

For live scenario timings, run `AVH_NATIVE_PROGRESS=out/native/progress-j32-01.log JOBS=32 AVH_NATIVE_JOBS=4 ./build.sh receiver-native`. In another terminal at the same project root, run `tail -n +1 -F out/native/progress-j32-01.log`. The file appears when `native-check` starts. Choose a fresh filename each run. Existing files and symlinks are refused. The final `PASS native-check` covers all scenarios and seven frame checks. Packaging follows. The build never reuses or packages this log.

Unicorn 2.1.4 can switch the process-wide clock during initialization, causing a running test to time out early. [`native-check`](../tools/native-check.rs) takes a write lock during initialization and shared read locks during emulation, so workers still run in parallel. Timing starts after lock acquisition. Each `Cpu::go` call retains the 30-second and 450,000,000-instruction limits and requires both a zero return code and the expected PC. On failure, check the console for the start, actual and expected PCs, LR, return code, `UC_QUERY_TIMEOUT`, wall time and available thread CPU time. These timings reflect the host.

For an offline rebuild, cache Cargo’s locked crates and supply six pinned files in `AVH_CACHE`.

* `tools/get-firmware.sh` lists `CVJ2791-G.zip`, `Pioneer-update-instructions.pdf` and `Pioneer-AVH-Z5190BT-manual.pdf`.
* `tools/packages.txt` lists `binwalk-3.1.0-2-x86_64.pkg.tar.zst`, `squashfs-tools-4.7.5-1-x86_64.pkg.tar.zst` and `unicorn-2.1.4-2-x86_64.pkg.tar.zst`.

```sh
AVH_CACHE="/path/to/avh-cache" AVH_STRICT_OFFLINE=1 CARGO_NET_OFFLINE=true ./build.sh receiver-native
```

Downloaded Pioneer files stay local and are excluded from Git and `source.zip`.

### Reading the native package

[NATIVE.md](NATIVE.md) records the exact run. To check a particular build, use the files together under `Builds/native-latest/`.

| Evidence | What to check |
| --- | --- |
| `image.json`, `logs/native-assemble.log`, `logs/build-inputs.txt` | Input and image identities, linked addresses, five integration sites, memory reservation, block sums and undo check |
| `logs/package-tests.log` | Results of the Rust `package::` tests |
| `logs/light-check.log`, `logs/sound-check.log`, `logs/sources-check.log` | Isolated checks of the stock service adapters |
| `logs/compact-stress.log` | ARM page and choice coverage, actual render count, peak heap, free margin and stack use against the [native budgets](NATIVE-STARTUP.md) |
| `logs/native-check.log` | Results of the 19 Unicorn scenarios on the assembled candidate, including startup guards, touch, presentation, clock and stock services |

The [capture guide](native/README.md) distinguishes two sources. Unicorn runs the candidate for seven frames in `screens/` (`logs/native-check.log` and `logs/encode-native.log`). A separate `qemu-arm` run of the compact harness uses synthetic inputs for the 65 settings pages and `home-with-clock.png` in `screens/details/` (`logs/compact-gallery.log`). All 73 images are emulated.

**Keep `CVJ2791-G.avh.candidate` off USB.** It is not installable. These checks cannot establish [updater acceptance](FLASHING.md) or [independent hardware recovery](RECOVERY.md).

## Local installation and rollback (earlier Linux workbench 05)

A full build now requires a [successful switch in both directions](RESTORE.md). It stages Material in a disposable directory, cold-boots the edited filesystem, exercises the UI across a restart, then installs and boots the original 8.11 filesystem. The release step checks both installed digests against the build reports. The original firmware stays in `firmware/` inside the private build. Both images and the optional offline input archive are excluded from Git and `source.zip`.

The launcher `./bench-update.sh` in `Builds/latest` runs independently of a source checkout. Find the test record in `reports/boot-tests.log` and the local installation status in `BUILD.json`. The [gallery](screenshots/README.md) documents the extra screenshot comparison.

## Comparing builds from different computers

On a first build with an empty Cargo home, the script fetches the locked `libc` dependency before compiling. This creates Cargo’s registry directory so Rust can replace local source paths in the executables. Offline builds use the bundled source directory instead. Use the same compiler and targets and leave `RUSTFLAGS` and `CARGO_ENCODED_RUSTFLAGS` unset to reproduce the default build.

Compare `source_tree_sha256`, `container_sha256` and `base_sha256` in `BUILD.json`, then compare `headunit.html` and the files in `out/boot/`. The whole release fingerprint includes test logs and two native clock previews that vary with the run. An offline input archive and optional wireless report can also change the list of packaged files.

## Extra checks and reports

```sh
target/release/pioneer verify
target/release/pioneer layout
target/release/pioneer check-pack
tools/verify-audio.sh
tools/run-panel.sh --self-test
tools/run-boot.sh --self-test
tools/bench-update.sh --self-test
tools/screenshots.sh --check
node prototype/check-ui.cjs
node prototype/check-settings.cjs
node prototype/check-features.cjs
node prototype/check-options.cjs
```

The first three commands run in a built project. They check the stock hashes, reconstruct the original and verify the saved update against the runtime. The browser tests require Playwright and its Chromium installed. To reuse an existing Playwright module set `PLAYWRIGHT_CORE` to its absolute path. These checks use an offline local file. No web server is required. Build the apps first. The feature tests also read `out/panel/home.png` and use `qemu-arm` to validate exported profiles with `out/panel-armv7`. The option test selects each item, reverses each switch, moves sliders to their bounds and reopens a full Favorites menu at both 840 and 360 pixels. The release includes a copy of the menu and manual index under `reports/`. The Rust coverage test rejects duplicate or missing pages and stale guide entries.

* `analysis/stock-xz.json` identifies the original decoder, tested container and runtime. Its stream count and byte counts must cover every XZ header identified by the host in the SquashFS used range.
* `analysis/container-tests.json` records the exact guest inputs, both log hashes, startup and integration milestones and hardware limitations. `analysis/experimental-container.json` records the modified and preserved ranges. `analysis/runtime-image.json` lists every added path.
* `out/experimental-container/` holds a local experimental update, a warning and checksums. `out/avh-runtime.squashfs` contains the Linux runtime. `out/avh-lab.squashfs` is a separate instrumented test image. Neither filesystem is an update file.
* `tools/get-firmware.sh --references` followed by `target/release/pioneer compare` creates the optional comparison report for other Pioneer models. The references are excluded from the update and rebuild kit.
* Inspect `BUILD.json`, `SHA256SUMS` and `reports/` inside each finished build. Archive the entire build together. A later build on a different compiler or host can have a different digest. Trust the reports for the matching artifact only.
