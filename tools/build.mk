# One GNU make jobserver across independent Cargo targets, BlueZ and Linux Kbuild.
# Keep the original image read-only and serialize writers of the same reports.
SHELL := bash
.SHELLFLAGS := -eo pipefail -c
.DEFAULT_GOAL := receiver
.DELETE_ON_ERROR:
.PHONY: release desktop firmware guest compression startup ui apps kernel host arm web bare demo test lint stock tools probe assemble replay bench codec-test audio-test test-binaries panel-test boot-test

KERNEL := drivers/reference/brcmfmac.ko drivers/reference/brcmutil.ko \
  drivers/reference/usbip-core.ko drivers/reference/vhci-hcd.ko \
  drivers/reference/Module.symvers drivers/reference/usbip.symvers \
  drivers/reference/multi_v7.config out/vm/zImage out/vm/vexpress-v2p-ca9.dtb
SHARED := drivers/parallel.sh drivers/fetch-archive.sh
LOCAL := tools/bin/unsquashfs tools/bin/mksquashfs tools/bin/binwalk tools/lib/libunicorn.so \
  tools/qemu/qemu-system-arm $(addprefix tools/qemu/lib/,libdaxctl.so.1 libfdt.so.1 libibverbs.so.1 \
  librdmacm.so.1 libslirp.so.0 libvdeplug.so.3 libxdp.so.1)

.PHONY: receiver receiver-native receiver-image home-arm home-host unicorn \
  native-package-tests native-light-check native-sound-check native-sources-check \
  native-compact-stress-bin native-compact-stress
NATIVE_CHECK_DEPS := tools/native-check.rs panel/src/artwork/jpeg/tests/fixtures.rs tools/arm_cpu.rs $(wildcard tools/native_*.rs) tools/build.mk
# Cross-compile the freestanding display task and the independent host tools.
# No Linux image, driver build or system VM is needed.
# Serialize the two Cargo builds for the desktop controller emulator.
.PHONY: vm vm-test vm-material vm-stock vm-stock-test vm-native vm-native-test vm-bench vm-native-bench
vm-stock vm-stock-test: stock
	tools/firmware-vm.sh $(if $(filter vm-stock-test,$@),--test)

# Isolated Linux guest with virtual radios. This target never builds a USB update.
.PHONY: vm-wireless-test vm-wireless-6-test vm-wireless-gerda-6-test vm-wireless-compare
vm-wireless-test: VM_CASE = vm
vm-wireless-6-test: VM_CASE = vm-lts
vm-wireless-gerda-6-test: VM_CASE = vm-gerda
vm-wireless-compare: VM_CASE = vm-both
vm-wireless-test vm-wireless-6-test vm-wireless-gerda-6-test vm-wireless-compare: host stock tools kernel out/radios-armv7
	@if [[ "$(VM_CASE)" != vm && ! -s out/lts/SHA256SUMS ]]; then echo "Build the 6.18 lab first with ./build.sh linux-6" >&2; exit 1; fi
	+target/release/pioneer $(VM_CASE)
	+$(MAKE) -C linux-dap wireless-test

# The interactive VExpress guests start the Linux panel from rcS. They share
# the verified ARM filesystem. No firmware container is created or installed.
PANEL_VMS := vm-linux-3 vm-linux-6 vm-linux-3-test vm-linux-6-test vm-gerda-6 vm-gerda-6-test vm-gerda-6-bench vm-linux-compare
.PHONY: $(PANEL_VMS)
vm-linux-3 vm-linux-3-test: PANEL_KERNELS = 3
vm-linux-6 vm-linux-6-test vm-gerda-6 vm-gerda-6-test vm-gerda-6-bench: PANEL_KERNELS = 6
vm-gerda-6 vm-gerda-6-test: export AVH_PANEL_GERDA := 1
vm-linux-3 vm-linux-6 vm-linux-3-test vm-linux-6-test vm-linux-compare: export AVH_PANEL_GERDA := 0
vm-linux-compare: PANEL_KERNELS = 3 6
# Exercise slot lifetime and backpressure outside the timed comparison.
vm-linux-6-test vm-gerda-6-test: export AVH_PANEL_RETAIN := 1
$(PANEL_VMS): desktop stock tools kernel out/radios-armv7
	@if [[ "$(PANEL_KERNELS)" == *6* && ! -s out/lts/SHA256SUMS ]]; then echo "Build the 6.18 lab first with ./build.sh linux-6" >&2; exit 1; fi
	+target/release/pioneer vm-root
	tools/make-bench.sh
	$(if $(filter vm-linux-compare vm-gerda-6-bench,$@),tools/compare-panels.sh $(if $(filter vm-gerda-6-bench,$@),--gerda),tools/run-boot.sh --linux-$(PANEL_KERNELS) $(if $(filter %-test,$@),--self-test))

vm-material vm-test: out/native/controller-vm
vm-test vm-material vm-native vm-native-test vm-native-bench: stock host
	+cargo build --locked --profile receiver --target armv7a-none-eabi --lib -p avh-panel
	tools/native.sh $@
ifeq ($(MAKECMDGOALS),vm-test)
	+$(MAKE) --no-print-directory -f tools/build.mk vm-display-test
endif

# Separate VM display device. Only these temporary builds link its raster
# driver. Keep the firmware presenter and its verification build independent.
.PHONY: vm-display-test
vm vm-bench vm-display-test: stock host
	+cargo build --locked --lib --release -p avh-panel --features vm-display
	+cargo build --locked --profile controller-vm --target armv7a-none-eabi --lib -p avh-panel --features vm-display
	tools/native.sh $@

out/native/controller-vm: $(NATIVE_CHECK_DEPS) tools/controller_vm.rs tools/controller-window.c panel/port/material_home.h
	mkdir -p out/native
	cc -std=c11 -Wall -Wextra -Werror $$(sdl2-config --cflags) -c tools/controller-window.c -o out/native/window.o
	rustc --edition=2021 -O -D warnings --cfg controller_vm -L tools/lib tools/native-check.rs -C link-arg=out/native/window.o -l SDL2 -o $@

home-arm:
	+cargo build --locked --profile receiver --target armv7a-none-eabi --lib -p avh-panel
# One Cargo process at a time, with the full jobserver available to each.
# Native ARM fixtures and the receiver gallery can still run in parallel.
ifeq ($(MAKECMDGOALS),receiver-native)
host: | home-arm
native-compact-stress-bin: | native-package-tests
native-compact-stress: | receiver
endif
home-host: host
	+cargo build --locked --release -p avh-panel --example receiver_capture
	+cargo test --locked --release -p avh-panel -p avh-state -p avh-controls -p pioneer -p avh-audio --all-features -- --skip module_layout::tests::reference_layout \
		--skip package::tests::local_stock_if_available --skip package::controller::tests::controller_container_roundtrip_in_memory \
		--skip package::controller::native::tests::native_stock_preimages_and_rollback | tee out/receiver-tests.log
receiver: home-arm home-host
	tools/receiver.sh
unicorn:
	@test -f tools/lib/libunicorn.so && test -r tools/lib/libunicorn.so && test -x tools/bin/unsquashfs || tools/get-tools.sh --inspect-only
out/native/light-check: tools/light-check.rs tools/arm_cpu.rs tools/build.mk | unicorn
	mkdir -p out/native
	rm -f $@.tmp
	rustc --edition=2021 -L tools/lib -O -D warnings $< -o $@.tmp
	mv -f $@.tmp $@
out/native/sound-check: tools/sound-check.rs tools/arm_cpu.rs tools/build.mk | unicorn
	mkdir -p out/native
	rm -f $@.tmp
	rustc --edition=2021 -L tools/lib -O -D warnings $< -o $@.tmp
	mv -f $@.tmp $@
out/native/sources-check: tools/sources-check.rs tools/arm_cpu.rs tools/build.mk | unicorn
	mkdir -p out/native
	rm -f $@.tmp
	rustc --edition=2021 -L tools/lib -O -D warnings $< -o $@.tmp
	mv -f $@.tmp $@
out/native/native-check: $(NATIVE_CHECK_DEPS) | unicorn
	mkdir -p out/native
	rm -f $@.tmp $@.inputs
	rustc --edition=2021 -L tools/lib -O -D warnings $< -o $@.tmp
	mv -f $@.tmp $@
	sha256sum $(NATIVE_CHECK_DEPS) tools/lib/libunicorn.so $@ > $@.inputs
native-package-tests: home-host stock
	rm -f out/native-package-tests.log
	+cargo test --locked --release -p pioneer package:: | tee out/native-package-tests.log
native-light-check: out/native/light-check stock | unicorn
	rm -f out/native/light-check.log out/native/light-check.stamp
	tmp=$$(mktemp -d out/native/.light.XXXXXXXX); trap 'rm -rf -- "$$tmp"' EXIT; \
		LD_LIBRARY_PATH=tools/lib out/native/light-check "$$tmp/harness" < firmware/CVJ2791-G.avh | tee "$$tmp/log"; \
		mv -f "$$tmp/log" out/native/light-check.log; \
		printf '%s %s\n' "$${AVH_HOME_SOURCE:-}" "$$(sha256sum out/native/light-check.log | cut -d' ' -f1)" > out/native/light-check.stamp
native-sound-check: out/native/sound-check stock | unicorn
	rm -f out/native/sound-check.log out/native/sound-check.stamp
	tmp=$$(mktemp -d out/native/.sound.XXXXXXXX); trap 'rm -rf -- "$$tmp"' EXIT; \
		LD_LIBRARY_PATH=tools/lib out/native/sound-check "$$tmp/harness" | tee "$$tmp/log"; \
		mv -f "$$tmp/log" out/native/sound-check.log; \
		printf '%s %s\n' "$${AVH_HOME_SOURCE:-}" "$$(sha256sum out/native/sound-check.log | cut -d' ' -f1)" > out/native/sound-check.stamp
native-sources-check: out/native/sources-check stock | unicorn
	rm -f out/native/sources-check.log out/native/sources-check.stamp
	tmp=$$(mktemp -d out/native/.sources.XXXXXXXX); trap 'rm -rf -- "$$tmp"' EXIT; \
		LD_LIBRARY_PATH=tools/lib out/native/sources-check --work "$$tmp/harness" --firmware firmware/CVJ2791-G.avh | tee "$$tmp/log"; \
		mv -f "$$tmp/log" out/native/sources-check.log; \
		printf '%s %s\n' "$${AVH_HOME_SOURCE:-}" "$$(sha256sum out/native/sources-check.log | cut -d' ' -f1)" > out/native/sources-check.stamp
native-compact-stress-bin: home-host
	+cargo build --locked --release -p avh-panel --example compact_stress
.PHONY: vm-render-bench
native-compact-stress: native-compact-stress-bin
vm-render-bench native-compact-stress: home-arm panel/tests/compact_harness.c panel/port/avh811/bridge.h panel/examples/compact_stress.rs
ifeq ($(MAKECMDGOALS),vm-render-bench)
	+cargo build --locked --release -p avh-panel --example compact_stress
endif
	mkdir -p out/native
ifneq ($(MAKECMDGOALS),vm-render-bench)
	rm -f out/native/compact-stress.log out/native/compact-stress.stamp
endif
	tmp=$$(mktemp -d out/native/.compact.XXXXXXXX); trap 'rm -rf -- "$$tmp"' EXIT; \
		clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft \
			-mno-unaligned-access -ffreestanding -fno-builtin -Werror -Wall -Wextra -O2 \
			-c panel/tests/compact_harness.c -o "$$tmp/compact_harness.o"; \
		llvm-readelf -A "$$tmp/compact_harness.o" | awk '/TagName: CPU_unaligned_access/{if(getline<=0||$$0!~/Description: Not Permitted/)exit 1;ok=1}END{exit !ok}'; \
		input=target/armv7a-none-eabi/receiver/libavh_panel.a; \
		if [[ -n "$${AVH_HOME_SOURCE:-}" && -f Builds/receiver-latest/application/material-home.o ]] && \
			grep -aFq -- "$$AVH_HOME_SOURCE" Builds/receiver-latest/application/material-home.o; then \
			input=Builds/receiver-latest/application/material-home.o; \
		elif [[ -n "$${AVH_HOME_SOURCE:-}" ]]; then \
			grep -aFq -- "$$AVH_HOME_SOURCE" "$$input"; \
		fi; \
		ld.lld -m armelf -static -e _start --no-undefined --gc-sections \
			"$$tmp/compact_harness.o" "$$input" -o "$$tmp/compact-stress"; \
		if [[ "$@" == vm-render-bench ]]; then \
			echo 'AVH-STEP 1/1 Rendering benchmark'; \
			target/release/examples/compact_stress "$$tmp/compact-stress" --render-bench; \
			exit 0; \
		fi; \
		target/release/examples/compact_stress "$$tmp/compact-stress" | tee "$$tmp/log"; \
		mv -f "$$tmp/log" out/native/compact-stress.log; \
		printf '%s %s\n' "$${AVH_HOME_SOURCE:-}" "$$(sha256sum out/native/compact-stress.log | cut -d' ' -f1)" > out/native/compact-stress.stamp
receiver-native: receiver stock unicorn native-package-tests out/native/native-check \
  native-light-check native-sound-check native-sources-check native-compact-stress
	tools/native.sh
ifeq ($(strip $(AVH_BOARD)),)
receiver-image: receiver-native
else
receiver-image: receiver stock
	+cargo test --locked --release -p pioneer package::
	target/release/pioneer receiver-image
endif
release: firmware audio-test panel-test boot-test
	tools/release.sh
startup: bench
	tools/boot-vm.sh --startup
firmware: guest compression
XZ_JOBS := $(addprefix xz-,0 1 2 3 4 5 6 7 8 9 10 11)
.PHONY: $(XZ_JOBS)
$(XZ_JOBS): assemble
	target/release/pioneer stock-xz-blocks $(@:xz-%=%)
compression: $(XZ_JOBS)
	target/release/pioneer stock-xz-report
guest: bench
	target/release/pioneer retest-pack
replay: host
	target/release/pioneer retest-pack
assemble: apps probe out/radios-armv7 test
	target/release/pioneer assemble
apps: ui arm bare desktop
ui: web demo
host:
	+cargo build --release --locked -p pioneer
web arm bare: host
	+target/release/pioneer $@
demo: host
	+cargo run --release --locked -p avh-panel -- demo out/panel
# The layout regression test consumes an actual reference module. Let the
# test executables compile alongside Linux, then run them once inputs exist.
test-binaries: host desktop
	+cargo test --workspace --release --locked --all-features --no-run
desktop: host
	+cargo build --release --locked -p avh-audio -p avh-viewer --features avh-audio/joc
test: stock kernel test-binaries codec-test
	timeout 30 tools/test-bench-jobs.sh
	python3 tools/test-benchmark-report.py
	python3 drivers/lts/test-port-report.py
	+cargo test --workspace --release --locked --all-features | tee out/tests.log
codec-test:
	+cargo test --release --locked --manifest-path third_party/livi/Cargo.toml --target-dir target/livi | tee out/codecs.log
boot-test: bench
	tools/bench-update.sh --self-test | tee out/boot-tests.log
panel-test: assemble
	tools/run-panel.sh --self-test | tee out/panel-tests.log
audio-test: test arm
	tools/verify-audio.sh | tee out/audio-tests.log
lint:
	+cargo clippy --locked --all-targets --workspace --all-features -- -D warnings
stock:
	tools/get-firmware.sh
tools: $(LOCAL)
$(LOCAL) &: tools/get-tools.sh tools/packages.txt tools/qemu-packages.txt
	tools/get-tools.sh
probe: stock host tools kernel
	target/release/pioneer probe
kernel: $(KERNEL)
# Same ARM guest, audio fixtures and IPC on each reference board.
.PHONY: linux-3-test linux-compare kernel-tools
kernel-tools:
	@test -x tools/bin/unsquashfs && test -x tools/qemu/qemu-system-arm || tools/get-tools.sh
linux-3-test: kernel stock kernel-tools
	+tools/compare-kernels.sh out/vm
linux-compare: kernel stock kernel-tools
	@test -s out/lts/SHA256SUMS || { echo "Build the 6.18 lab first with ./build.sh linux-6" >&2; exit 1; }
	(cd out/lts && sha256sum --check --quiet SHA256SUMS)
	+AVH_RUNS=$${AVH_RUNS:-6} tools/compare-kernels.sh out/vm out/lts

# Both comparisons at once. Everything is built before the first timed run.
.PHONY: all-compare
all-compare: desktop stock tools kernel kernel-tools out/radios-armv7
	@test -s out/lts/SHA256SUMS || { echo "Build the 6.18 lab first with ./build.sh linux-6" >&2; exit 1; }
	(cd out/lts && sha256sum --check --quiet SHA256SUMS)
	+target/release/pioneer vm-root
	tools/make-bench.sh
	+tools/compare-all.sh

$(KERNEL) &: drivers/build-reference.sh drivers/SHA256SUMS $(SHARED)
	+drivers/build-reference.sh
out/radios-armv7: drivers/build-virtual.sh drivers/bluez.mk drivers/VIRTUAL-SHA256SUMS tools/radios.rs $(SHARED)
	+drivers/build-virtual.sh
# Both Rust tools embed binaries at compile time. Build them only after the
# new apps and the vendor-linked helpers have been collected.
bench: assemble
	tools/make-bench.sh
