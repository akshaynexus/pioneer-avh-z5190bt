# Extra target for the private copy of linux-dap/Makefile in the ARM lab.
build/arm/music-test: music-test.c build/arm/avh_arm_crt.o
	$(ARM_CC) $(ARM_CFLAGS) -c $< -o $@.o
	$(ARM_LD) $(ARM_LDFLAGS) build/arm/avh_arm_crt.o $@.o \
	    $(ARM_SYSROOT)/lib/libasound.so.2 $(ARM_SYSROOT)/lib/libisc.so $(ARM_LIBC) -o $@
