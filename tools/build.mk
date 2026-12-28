# One GNU make jobserver across independent Cargo targets, BlueZ and Linux Kbuild.
# Keep the original image read-only and serialize writers of the same reports.
SHELL := /bin/bash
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

.PHONY: receiver receiver-image home-arm home-host
# Cross-compile the freestanding display task and the independent host tools.
# No Linux image, driver build or system VM is needed.
home-arm:
	+cargo build --locked --profile receiver --target armv7a-none-eabi --lib -p avh-panel
home-host: host
	+cargo build --locked --release -p avh-panel --example receiver_capture
	+cargo test --locked --release -p avh-panel -p avh-state -p avh-controls -p pioneer -p avh-audio --all-features -- --skip module_layout::tests::reference_layout \
		--skip package::tests::local_stock_if_available --skip package::controller::tests::controller_container_roundtrip_in_memory | tee out/receiver-tests.log
receiver: home-arm home-host
	tools/receiver.sh
receiver-image: receiver stock
	+cargo test --locked --release -p pioneer package::
	target/release/pioneer receiver-image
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
$(KERNEL) &: drivers/build-reference.sh drivers/SHA256SUMS $(SHARED)
	+drivers/build-reference.sh
out/radios-armv7: drivers/build-virtual.sh drivers/bluez.mk drivers/VIRTUAL-SHA256SUMS tools/radios.rs $(SHARED)
	+drivers/build-virtual.sh
# Both Rust tools embed binaries at compile time. Build them only after the
# new apps and the vendor-linked helpers have been collected.
bench: assemble
	tools/make-bench.sh
