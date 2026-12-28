# Build, test and reproduce the package

## Receiver app by default

`./build.sh` and `./build.sh receiver` build the freestanding application and publish `Builds/receiver-latest`. See [the smaller tool list and board contract](RECEIVER.md). The default build runs without Pioneer downloads, a Linux system image or a guest kernel. A complete controller image separately requires a board-linked ELF and ROM. [Board assembly requirements](RECEIVER.md#when-a-complete-board-build-exists)

The remaining sections cover the optional Linux workbench and its tools. A saved Material 05 source archive has its own earlier build script.

## Host

This build was developed on **x86-64 Arch Linux**, using Rust 1.100.1 and GNU make with grouped targets and a jobserver. Provision the host before using an offline archive.

* Use Rust stable with Cargo, rustup, the three targets below, rustfmt and Clippy. Use the version in `BUILD.json` for a close comparison.
* Install GNU make 4.3 or later, GCC, glibc development files, GNU binutils, GMP headers, Perl, bc, Bash, GNU coreutils, findutils, grep, sed, awk, file, util-linux, GNU tar, gzip, xz with liblzma, zstd, cpio, patch, curl, libarchive's bsdtar, zip, unzip and jq. The Linux 3.14 build also expects a writable executable `/tmp`. No elevated privileges are used.
* Install Clang, LLVM with `llvm-objcopy`, `llvm-objdump` and `llvm-ar`, LLD, SDL2 with development files, FFmpeg with ffprobe and QEMU user emulation with `qemu-arm`. The browser checks separately need Node, Playwright and Chromium.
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
./build.sh receiver              # Default. Build and check the freestanding application
./build.sh release               # Build Linux, check audio and package locally
JOBS=4 ./build.sh ui             # Optional concurrency limit
OFFLINE_KIT=1 ./build.sh release # Also save local inputs for future builds
```

`./build.sh` defaults to the available processor count reported by `nproc`. GNU make schedules the independent tasks, Kbuild and BlueZ share its jobserver and Cargo compiles the ARM applications in one dependency graph. WebAssembly, bare-metal control code, ARM Linux and host tools have separate build outputs. The stock image is immutable. The file lock rejects overlapping builders in the same directory. Tool and firmware fetches check hashes before use.

The installer embeds the finished ARM binaries. Twelve independent jobs compare the candidate's XZ streams with liblzma under the same jobserver. Each uses the ARM routines from the pinned Pioneer kernel. Packaging waits for compilation, the XZ report, startup and integration tests, the live GStreamer session and host/ARM audio comparison. The source fingerprint must stay the same until publication. Use the top-level script for complete builds. Lower-level `cargo run` commands are for single-stage development. A failed job does not designate a new `Builds/latest`.

The initial driver build downloads a 78 MB Linux archive. Its downloader allows up to 30 minutes per attempt on slow networks. It retries transfers that stay below 1 KiB/s for 90 seconds. Parallel tasks share the verified archive. A checksum mismatch stops the build before extraction.

To supply specific downloads, set `AVH_CACHE` to a directory containing the original pinned filenames from the download lists, the driver SHA-256 manifests, `CVJ2791-G.zip` and both Pioneer PDFs. A first build without a local archive needs network access to Cargo and the listed download sites. Creating an offline archive additionally needs the sources for every target in Cargo.lock. `cargo fetch --locked` can prefetch these. The optional wireless comparison images are separate from the build inputs.

## Local installation and rollback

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
