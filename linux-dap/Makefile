CC      ?= clang
CFLAGS  ?= -std=c11 -O3 -fno-math-errno -Wall -Wextra -Werror -fvisibility=hidden
LDFLAGS ?=

ARM_CC      ?= clang
ARM_LD      ?= ld.lld
ARM_TARGET  ?= armv7a-linux-gnueabihf
ARM_CFLAGS  ?= --target=$(ARM_TARGET) -march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard \
               -mno-unaligned-access -fno-unwind-tables -fno-asynchronous-unwind-tables \
               -std=c11 -O3 -fno-math-errno -fPIC \
               -fvisibility=hidden -Wall -Wextra -Werror
ARM_ASFLAGS ?= --target=$(ARM_TARGET) -march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard \
               -mno-unaligned-access -fPIC
ARM_LDFLAGS ?= --dynamic-linker=/lib/ld-linux-armhf.so.3 -z relro -z max-page-size=0x1000 --hash-style=both -T avh_arm_glibc219.ld
ARM_SOFLAGS ?= -shared -z relro -z max-page-size=0x1000 --hash-style=both -T avh_arm_glibc219.ld
ARM_SYSROOT ?= /tmp/avh_arm_sysroot
QEMU_ARM    ?= qemu-arm
READELF     ?= readelf

# The stock dynamic loader exports __stack_chk_guard on ARM glibc 2.19.
ARM_LIBC    = $(ARM_SYSROOT)/lib/libc.so.6 --as-needed $(ARM_SYSROOT)/lib/ld-linux-armhf.so.3
ARM_LIBM    = $(ARM_SYSROOT)/lib/libm.so.6
ARM_LIBDL   = $(ARM_SYSROOT)/lib/libdl.so.2

DAP_WRAPPERS = airplayclient aap_manager bluetooth mediaplay
ALL_WRAPPERS = $(DAP_WRAPPERS) funcmng AVModule_iAP

.PHONY: all test arm-objs arm arm-test clean

all: libavh_dap.so libavh_isc_bridge.so avh-dap-ctl

# ==================== Host (x86_64) Builds ====================

libavh_dap.so: avh_dap_dsp.c avh_dap_alsa.c avh_dap_dsp.h avh_dap_cfg.h avh_audio_status.h avh_dap_sys.h
	$(CC) $(CFLAGS) -fPIC -shared -Wl,-soname,libavh_dap.so -o $@ avh_dap_dsp.c avh_dap_alsa.c -lm -ldl $(LDFLAGS)

PREFS_HEADERS = avh_prefs_socket.h avh_prefs_protocol.h avh_volume_socket.h avh_phone_volume.h avh_dap_sys.h avh_funcmng_usb.h

libavh_isc_bridge.so: avh_isc_bridge.c avh_dap_cfg.h $(PREFS_HEADERS) avh_diag.h avh_diag_linux.h
	$(CC) $(CFLAGS) -fPIC -shared -Wl,-soname,libavh_isc_bridge.so -o $@ avh_isc_bridge.c -ldl $(LDFLAGS)

avh-dap-ctl: avh_dap_ctl.c avh_dap_cfg.h avh_audio_status.h avh_dap_sys.h
	$(CC) $(CFLAGS) -o $@ avh_dap_ctl.c $(LDFLAGS)

libmock_asound.so: mock_asound.c avh_dap_sys.h
	$(CC) $(CFLAGS) -fPIC -shared -o $@ mock_asound.c

libmock_isc.so: mock_isc.c avh_dap_sys.h
	$(CC) $(CFLAGS) -fPIC -shared -o $@ mock_isc.c

test_dap: test_dap.c avh_dap_dsp.c avh_dap_dsp.h avh_dap_cfg.h avh_audio_status.h avh_dap_sys.h libmock_asound.so
	$(CC) $(CFLAGS) -o $@ test_dap.c avh_dap_dsp.c -L. -lmock_asound -Wl,-rpath,'$$ORIGIN' -lm

test_bridge: test_bridge.c avh_dap_cfg.h avh_dap_sys.h libmock_isc.so
	$(CC) $(CFLAGS) -o $@ test_bridge.c -L. -lmock_isc -Wl,-rpath,'$$ORIGIN'

test_wrap_target: test_wrap_target.c avh_dap_sys.h
	$(CC) $(CFLAGS) -o $@ test_wrap_target.c

test_wrap: avh_wrap.c avh_dap_sys.h test_wrap_target
	$(CC) $(CFLAGS) -DAVH_WRAP_TARGET="\"$(CURDIR)/test_wrap_target\"" \
	      -DAVH_WRAP_PRELOAD="\"/usr/lib/avh/libavh_dap.so\"" -o $@ avh_wrap.c

.PHONY: wireless-test wireless-arm-test
wireless-test:
	CC="$(CC)" sh test-wireless.sh

wireless-arm-test: build/arm/avh_arm_crt.o
	CC="$(ARM_CC)" QEMU_ARM="$(QEMU_ARM)" sh test-wireless.sh "$(ARM_SYSROOT)"

.PHONY: prefs-test prefs-arm-test
prefs-test:
	CC="$(CC)" sh test-prefs.sh

prefs-arm-test: build/arm/avh_arm_crt.o
	CC="$(ARM_CC)" QEMU_ARM="$(QEMU_ARM)" sh test-prefs.sh "$(ARM_SYSROOT)"

flightlog-test:
	CC="$(CC)" sh test-flightlog.sh

flightlog-arm-test: build/arm/avh_arm_crt.o
	CC="$(ARM_CC)" QEMU_ARM="$(QEMU_ARM)" sh test-flightlog.sh "$(ARM_SYSROOT)"

test: wireless-test prefs-test flightlog-test libavh_dap.so libavh_isc_bridge.so avh-dap-ctl libmock_asound.so libmock_isc.so test_dap test_bridge test_wrap
	@echo "=== [HOST] libavh_dap.so (sole LD_PRELOAD) ==="
	LD_PRELOAD=./libavh_dap.so ./test_dap
	@echo "=== [HOST] libavh_dap.so (multi-entry LD_PRELOAD self-strip) ==="
	AVH_TEST_EXPECT_LD_PRELOAD=./libmock_asound.so LD_PRELOAD=./libavh_dap.so:./libmock_asound.so ./test_dap
	@echo "=== [HOST] libavh_isc_bridge.so (sole LD_PRELOAD) ==="
	LD_PRELOAD=./libavh_isc_bridge.so ./test_bridge
	@echo "=== [HOST] libavh_isc_bridge.so (multi-entry LD_PRELOAD self-strip) ==="
	AVH_TEST_EXPECT_LD_PRELOAD=./libmock_asound.so:./libmock_isc.so LD_PRELOAD=./libmock_asound.so:./libavh_isc_bridge.so:./libmock_isc.so ./test_bridge
	@echo "=== [HOST] avh-dap-ctl atomic CLI config roundtrip ==="
	@set -e; tmp=$$(mktemp /tmp/avh-dap-ctl-test.XXXXXX.bin); trap 'rm -f "$$tmp"' EXIT; \
	./avh-dap-ctl --path "$$tmp" --preset music --ieq warm --width 120 --space studio; \
	./avh-dap-ctl --path "$$tmp" --show | grep -q "profile=3(music) ieq=2(warm).*bass=0.*width=120 space=1(studio)"; \
	./avh-dap-ctl --path "$$tmp" --preset off; \
	./avh-dap-ctl --path "$$tmp" --show | grep -q "bypass=1"; \
	rc=0; result=$$(./avh-dap-ctl --status-path "$$tmp.missing" --status) || rc=$$?; \
	test "$$rc" = 1 && test "$$result" = "status_path=$$tmp.missing state=unavailable"
	@echo "  [PASS] avh-dap-ctl atomic CLI config roundtrip & status check"
	@echo "=== [HOST] avh_wrap execve wrapper (argv[0], env, LD_PRELOAD, /tmp/avh-bypass) ==="
	@bash -c '\
	set -e; \
	rm -f /tmp/avh-bypass; \
	trap "rm -f /tmp/avh-bypass" EXIT; \
	out1=$$(env -u LD_PRELOAD AVH_KEEP_ENV=hello bash -c '\''exec -a /usr/bin/airplayclient ./test_wrap --flag 42'\'' 2>/dev/null); \
	echo "$$out1" | grep -qx "argv\[0\]=/usr/bin/airplayclient"; \
	echo "$$out1" | grep -qx "argv\[1\]=--flag"; \
	echo "$$out1" | grep -qx "argv\[2\]=42"; \
	echo "$$out1" | grep -qx "LD_PRELOAD=/usr/lib/avh/libavh_dap.so"; \
	echo "$$out1" | grep -qx "AVH_KEEP_ENV=hello"; \
	out2=$$(LD_PRELOAD=/usr/lib/other.so AVH_KEEP_ENV=world bash -c '\''exec -a airplayclient ./test_wrap'\'' 2>/dev/null); \
	echo "$$out2" | grep -qx "argv\[0\]=airplayclient"; \
	echo "$$out2" | grep -qx "LD_PRELOAD=/usr/lib/avh/libavh_dap.so:/usr/lib/other.so"; \
	echo "$$out2" | grep -qx "AVH_KEEP_ENV=world"; \
	touch /tmp/avh-bypass; \
	out3=$$(env -u LD_PRELOAD AVH_KEEP_ENV=bypassed bash -c '\''exec -a /usr/bin/airplayclient ./test_wrap'\'' 2>/dev/null); \
	echo "$$out3" | grep -qx "argv\[0\]=/usr/bin/airplayclient"; \
	echo "$$out3" | grep -qx "LD_PRELOAD=<unset>"; \
	echo "$$out3" | grep -qx "AVH_KEEP_ENV=bypassed"; \
	echo "  [PASS] avh_wrap preserves argv[0]/argv/env, prepends LD_PRELOAD, honors /tmp/avh-bypass"; \
	'

# ==================== ARMv7 Hard-Float (Pioneer glibc 2.19) Builds ====================

build/arm/avh_arm_crt.o: avh_arm_crt.S
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_ASFLAGS) -c avh_arm_crt.S -o $@

build/arm/avh_dap_dsp.o: avh_dap_dsp.c avh_dap_dsp.h avh_dap_cfg.h avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_dap_dsp.c -o $@

build/arm/avh_dap_alsa.o: avh_dap_alsa.c avh_dap_dsp.h avh_dap_cfg.h avh_audio_status.h avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_dap_alsa.c -o $@

build/arm/avh_isc_bridge.o: avh_isc_bridge.c avh_dap_cfg.h $(PREFS_HEADERS) avh_diag.h avh_diag_linux.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_isc_bridge.c -o $@

build/arm/avh_prefsd.o: avh_prefsd.c $(PREFS_HEADERS)
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_prefsd.c -o $@

build/arm/avh-prefsd: build/arm/avh_arm_crt.o build/arm/avh_prefsd.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/avh_prefsd.o \
	    $(ARM_LIBDL) $(ARM_LIBC) -o $@

build/arm/avh_flightlog.o: avh_flightlog.c avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_flightlog.c -o $@

build/arm/avh-flightlog: build/arm/avh_arm_crt.o build/arm/avh_flightlog.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/avh_flightlog.o \
	    $(ARM_LIBC) -o $@

build/arm/avh_dap_ctl.o: avh_dap_ctl.c avh_dap_cfg.h avh_audio_status.h avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_dap_ctl.c -o $@

AVH_SPP_PROFILES ?= 2
.PHONY: force-spp-profile
build/arm/avh_bt_spp.o: avh_bt_spp.c avh_dap_sys.h force-spp-profile avh_volume_socket.h avh_phone_volume.h avh_avrcp_volume.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -DAVH_SPP_PROFILES=$(AVH_SPP_PROFILES) -c avh_bt_spp.c -o $@

build/arm/avh_aap_bus.o: avh_aap_bus.c avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_aap_bus.c -o $@

build/arm/avh_airplay_iface.o: avh_airplay_iface.c avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_airplay_iface.c -o $@

build/arm/avh_accessory.o: avh_accessory.c avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c avh_accessory.c -o $@

arm-objs: build/arm/avh_arm_crt.o build/arm/avh_dap_dsp.o build/arm/avh_dap_alsa.o build/arm/avh_isc_bridge.o build/arm/avh_dap_ctl.o build/arm/avh_bt_spp.o build/arm/avh_aap_bus.o build/arm/avh_airplay_iface.o build/arm/avh_accessory.o build/arm/avh_prefsd.o build/arm/avh_flightlog.o

build/arm/libavh_accessory.so: build/arm/avh_accessory.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libavh_accessory.so \
	    --no-undefined $< $(ARM_LIBDL) $(ARM_LIBC) -o $@

build/arm/libavh_dap.so: build/arm/avh_dap_dsp.o build/arm/avh_dap_alsa.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libavh_dap.so \
	    build/arm/avh_dap_dsp.o build/arm/avh_dap_alsa.o \
	    $(ARM_LIBM) $(ARM_LIBDL) $(ARM_LIBC) -o $@

build/arm/libavh_isc_bridge.so: build/arm/avh_isc_bridge.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libavh_isc_bridge.so \
	    build/arm/avh_isc_bridge.o \
	    $(ARM_LIBDL) $(ARM_LIBC) -o $@

build/arm/libavh_bt_spp.so: build/arm/avh_bt_spp.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libavh_bt_spp.so \
	    --no-undefined $< $(ARM_LIBDL) \
	    $(ARM_SYSROOT)/lib/libpthread.so.0 $(ARM_LIBC) -o $@

build/arm/libavh_aap_bus.so: build/arm/avh_aap_bus.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libavh_aap_bus.so \
	    --no-undefined $< $(ARM_LIBDL) $(ARM_LIBC) -o $@

build/arm/libavh_airplay_iface.so: build/arm/avh_airplay_iface.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libavh_airplay_iface.so \
	    --no-undefined $< $(ARM_LIBDL) $(ARM_LIBC) -o $@

build/arm/avh-dap-ctl: build/arm/avh_arm_crt.o build/arm/avh_dap_ctl.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/avh_dap_ctl.o \
	    $(ARM_LIBC) -o $@

define BUILD_DAP_WRAPPER
build/arm/wrap/$(1): avh_wrap.c avh_dap_sys.h build/arm/avh_arm_crt.o
	@mkdir -p build/arm/wrap
	$(ARM_CC) $(ARM_CFLAGS) \
	    -DAVH_WRAP_TARGET=\"/usr/lib/avh/real/$(1)\" \
	    -DAVH_WRAP_PRELOAD=\"/usr/lib/avh/$(if $(2),$(2),libavh_dap.so)\" \
	    -c avh_wrap.c -o build/arm/wrap/$(1).o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/wrap/$(1).o $(ARM_LIBC) -o $$@
	rm -f build/arm/wrap/$(1).o
endef

$(foreach w,$(DAP_WRAPPERS),$(eval $(call BUILD_DAP_WRAPPER,$(w))))
$(eval $(call BUILD_DAP_WRAPPER,AVModule_iAP,libavh_accessory.so))

build/arm/wrap/funcmng: avh_wrap.c avh_dap_sys.h build/arm/avh_arm_crt.o
	@mkdir -p build/arm/wrap
	$(ARM_CC) $(ARM_CFLAGS) \
	    -DAVH_WRAP_TARGET=\"/usr/lib/avh/real/funcmng\" \
	    -DAVH_WRAP_PRELOAD=\"/usr/lib/avh/libavh_isc_bridge.so\" \
	    -c avh_wrap.c -o build/arm/wrap/funcmng.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/wrap/funcmng.o $(ARM_LIBC) -o $@
	rm -f build/arm/wrap/funcmng.o

ARM_PRODUCTION = build/arm/libavh_dap.so build/arm/libavh_isc_bridge.so \
                 build/arm/libavh_bt_spp.so build/arm/libavh_aap_bus.so build/arm/libavh_airplay_iface.so \
                 build/arm/avh-dap-ctl build/arm/libavh_accessory.so build/arm/avh-prefsd build/arm/avh-flightlog \
                 $(addprefix build/arm/wrap/,$(ALL_WRAPPERS))

arm: $(ARM_PRODUCTION)
	@echo "=== ARMv7 Hard-Float Production Binaries ==="
	@ls -la $(ARM_PRODUCTION)

# ==================== ARMv7 qemu-arm Live Verification ====================

build/arm/libmock_asound.so: mock_asound.c avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c mock_asound.c -o build/arm/mock_asound.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libmock_asound.so \
	    build/arm/mock_asound.o $(ARM_LIBC) -o $@

build/arm/libmock_isc.so: mock_isc.c avh_dap_sys.h
	@mkdir -p build/arm
	$(ARM_CC) $(ARM_CFLAGS) -c mock_isc.c -o build/arm/mock_isc.o
	$(ARM_LD) $(ARM_SOFLAGS) -soname=libmock_isc.so \
	    build/arm/mock_isc.o $(ARM_LIBC) -o $@

build/arm/test_dap: test_dap.c avh_dap_dsp.h avh_dap_cfg.h avh_audio_status.h avh_dap_sys.h build/arm/avh_arm_crt.o build/arm/avh_dap_dsp.o build/arm/libmock_asound.so
	$(ARM_CC) $(ARM_CFLAGS) -c test_dap.c -o build/arm/test_dap.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/test_dap.o build/arm/avh_dap_dsp.o \
	    build/arm/libmock_asound.so $(ARM_LIBM) $(ARM_LIBC) -rpath '$$ORIGIN' -o $@

build/arm/test_bridge: test_bridge.c avh_dap_cfg.h avh_dap_sys.h build/arm/avh_arm_crt.o build/arm/libmock_isc.so
	$(ARM_CC) $(ARM_CFLAGS) -c test_bridge.c -o build/arm/test_bridge.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/test_bridge.o \
	    build/arm/libmock_isc.so $(ARM_LIBC) -rpath '$$ORIGIN' -o $@

build/arm/test_wrap_target: test_wrap_target.c avh_dap_sys.h build/arm/avh_arm_crt.o
	$(ARM_CC) $(ARM_CFLAGS) -c test_wrap_target.c -o build/arm/test_wrap_target.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/test_wrap_target.o $(ARM_LIBC) -o $@

build/arm/test_wrap: avh_wrap.c avh_dap_sys.h build/arm/avh_arm_crt.o build/arm/test_wrap_target
	$(ARM_CC) $(ARM_CFLAGS) \
	    -DAVH_WRAP_TARGET="\"$(CURDIR)/build/arm/test_wrap_target\"" \
	    -DAVH_WRAP_PRELOAD="\"/usr/lib/avh/libavh_dap.so\"" \
	    -c avh_wrap.c -o build/arm/test_wrap.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/test_wrap.o $(ARM_LIBC) -o $@

build/arm/test_arm_real_asound: test_arm_real_asound.c avh_dap_sys.h avh_audio_status.h build/arm/avh_arm_crt.o
	$(ARM_CC) $(ARM_CFLAGS) -c test_arm_real_asound.c -o build/arm/test_arm_real_asound.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o build/arm/test_arm_real_asound.o \
	    $(ARM_LIBDL) $(ARM_LIBC) -o $@

arm-test: prefs-arm-test flightlog-arm-test $(ARM_PRODUCTION) build/arm/test_dap build/arm/test_bridge build/arm/test_wrap build/arm/test_arm_real_asound
	@echo "=== [ARMv7 qemu-arm] libavh_dap.so full DSP + ALSA suite (sole LD_PRELOAD) ==="
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E "LD_LIBRARY_PATH=./build/arm:/lib:/usr/lib" \
	    -E "LD_PRELOAD=./build/arm/libavh_dap.so" \
	    ./build/arm/test_dap
	@echo "=== [ARMv7 qemu-arm] libavh_dap.so (multi-entry LD_PRELOAD self-strip) ==="
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E "LD_LIBRARY_PATH=./build/arm:/lib:/usr/lib" \
	    -E "AVH_TEST_EXPECT_LD_PRELOAD=./build/arm/libmock_asound.so" \
	    -E "LD_PRELOAD=./build/arm/libavh_dap.so:./build/arm/libmock_asound.so" \
	    ./build/arm/test_dap
	@echo "=== [ARMv7 qemu-arm] libavh_isc_bridge.so suite (sole LD_PRELOAD) ==="
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E "LD_LIBRARY_PATH=./build/arm:/lib:/usr/lib" \
	    -E "LD_PRELOAD=./build/arm/libavh_isc_bridge.so" \
	    ./build/arm/test_bridge
	@echo "=== [ARMv7 qemu-arm] libavh_isc_bridge.so (multi-entry LD_PRELOAD self-strip) ==="
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E "LD_LIBRARY_PATH=./build/arm:/lib:/usr/lib" \
	    -E "AVH_TEST_EXPECT_LD_PRELOAD=./build/arm/libmock_asound.so:./build/arm/libmock_isc.so" \
	    -E "LD_PRELOAD=./build/arm/libmock_asound.so:./build/arm/libavh_isc_bridge.so:./build/arm/libmock_isc.so" \
	    ./build/arm/test_bridge
	@echo "=== [ARMv7 qemu-arm] REAL Pioneer libasound.so.2.0.0 & libisc.so RTLD_LOCAL integration ==="
	@set -e; work=$$(mktemp -d /tmp/avh-alsa.XXXXXXXX); trap 'rm -rf "$$work"' EXIT; \
	printf '%s\n' 'pcm.hw { @args [ CARD DEV ] @args.CARD { type integer } @args.DEV { type integer } type null }' > "$$work/alsa.conf"; \
	export AVH_DAP_CFG_PATH="$$work/config.bin" AVH_AUDIO_STATUS_PATH="$$work/status.bin"; \
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib ./build/arm/avh-dap-ctl --preset music; \
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib \
	    -E "ALSA_CONFIG_PATH=$$work/alsa.conf" -E "LD_PRELOAD=./build/arm/libavh_dap.so" \
	    ./build/arm/test_arm_real_asound; \
	report=$$($(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib ./build/arm/avh-dap-ctl --status); \
	echo "$$report" | grep -q 'platform_max_channels=2 pcm_formats=S16_LE,S24_LE atmos_transport=0'; \
	test "$$(echo "$$report" | grep -c ' active=0 rate=0 ')" -eq 4
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib \
	    -E "LD_PRELOAD=./build/arm/libavh_isc_bridge.so" \
	    ./build/arm/test_arm_real_asound --isc
	@echo "=== [ARMv7 qemu-arm] avh-dap-ctl CLI config roundtrip ==="
	@set -e; tmp=$$(mktemp /tmp/avh-dap-ctl-arm.XXXXXX.bin); trap 'rm -f "$$tmp"' EXIT; \
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib \
	    ./build/arm/avh-dap-ctl --path "$$tmp" --preset movie --dialogue high --width 135 --space wide; \
	$(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib \
	    ./build/arm/avh-dap-ctl --path "$$tmp" --show | grep -q "profile=2(movie).*dialogue=3.*width=135 space=2(wide)"; \
	rc=0; result=$$($(QEMU_ARM) -L $(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib \
	    ./build/arm/avh-dap-ctl --status-path "$$tmp.missing" --status) || rc=$$?; \
	test "$$rc" = 1 && test "$$result" = "status_path=$$tmp.missing state=unavailable"
	@echo "  [PASS] ARMv7 avh-dap-ctl atomic CLI config roundtrip & status check"
	@echo "=== [ARMv7 qemu-arm] avh_wrap execve wrapper (argv[0], env, LD_PRELOAD, /tmp/avh-bypass) ==="
	@bash -c '\
	set -e; \
	export QEMU_LD_PREFIX="$(ARM_SYSROOT)"; \
	rm -f /tmp/avh-bypass; \
	trap "rm -f /tmp/avh-bypass" EXIT; \
	out1=$$($(QEMU_ARM) -L $(ARM_SYSROOT) -E QEMU_LD_PREFIX=$(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib -U LD_PRELOAD -E AVH_KEEP_ENV=arm_ok -0 /usr/bin/airplayclient ./build/arm/test_wrap --arm 99 2>/dev/null); \
	echo "$$out1" | grep -qx "argv\[0\]=/usr/bin/airplayclient"; \
	echo "$$out1" | grep -qx "argv\[1\]=--arm"; \
	echo "$$out1" | grep -qx "argv\[2\]=99"; \
	echo "$$out1" | grep -qx "LD_PRELOAD=/usr/lib/avh/libavh_dap.so"; \
	echo "$$out1" | grep -qx "AVH_KEEP_ENV=arm_ok"; \
	out2=$$($(QEMU_ARM) -L $(ARM_SYSROOT) -E QEMU_LD_PREFIX=$(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib -E LD_PRELOAD=/usr/lib/other.so -E AVH_KEEP_ENV=arm_pre -0 airplayclient ./build/arm/test_wrap 2>/dev/null); \
	echo "$$out2" | grep -qx "argv\[0\]=airplayclient"; \
	echo "$$out2" | grep -qx "LD_PRELOAD=/usr/lib/avh/libavh_dap.so:/usr/lib/other.so"; \
	echo "$$out2" | grep -qx "AVH_KEEP_ENV=arm_pre"; \
	touch /tmp/avh-bypass; \
	out3=$$($(QEMU_ARM) -L $(ARM_SYSROOT) -E QEMU_LD_PREFIX=$(ARM_SYSROOT) -E LD_LIBRARY_PATH=/lib:/usr/lib -U LD_PRELOAD -E AVH_KEEP_ENV=arm_byp -0 /usr/bin/airplayclient ./build/arm/test_wrap 2>/dev/null); \
	echo "$$out3" | grep -qx "argv\[0\]=/usr/bin/airplayclient"; \
	echo "$$out3" | grep -qx "LD_PRELOAD=<unset>"; \
	echo "$$out3" | grep -qx "AVH_KEEP_ENV=arm_byp"; \
	echo "  [PASS] ARMv7 avh_wrap preserves argv[0]/argv/env, prepends LD_PRELOAD, honors /tmp/avh-bypass"; \
	'

clean:
	rm -rf libavh_dap.so libavh_isc_bridge.so avh-dap-ctl \
	       libmock_asound.so libmock_isc.so \
	       test_dap test_bridge test_wrap test_wrap_target build
