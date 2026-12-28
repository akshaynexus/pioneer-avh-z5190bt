SOURCES := emulator/vhci.c emulator/btdev.c src/shared/io-mainloop.c \
  src/shared/timeout-mainloop.c src/shared/mainloop.c src/shared/mainloop-notify.c \
  src/shared/util.c src/shared/queue.c src/shared/crypto.c src/shared/ecc.c lib/bluetooth.c
objects := $(addprefix $(OBJ)/,$(notdir $(SOURCES:.c=.o)))
all: $(objects)
vpath %.c emulator src/shared lib
$(OBJ)/%.o: %.c
	clang -target armv7-linux-musleabihf -mcpu=cortex-a9 --sysroot="$(SYSROOT)" \
	  -std=gnu11 -fPIC -ffunction-sections -fdata-sections -DVERSION='"5.79"' -Os -I. \
	  -c "$<" -o "$@"
