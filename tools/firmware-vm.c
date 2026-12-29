// Host-only CVJ2791-G reset and peripheral model. Little-endian hosts.
#include <SDL.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unicorn/unicorn.h>
#define CHECK(expr)                                                            \
  do {                                                                         \
    uc_err err = (expr);                                                       \
    if (err) {                                                                 \
      fprintf(stderr, "%s: %s\n", #expr, uc_strerror(err));                    \
      exit(1);                                                                 \
    }                                                                          \
  } while (0)
#define RW (UC_PROT_READ | UC_PROT_WRITE)
#define IDLE 0xa16039e4u
#define RESET 0x20100000u
#define GIC 0x60000100u
#define I2C 0x9c019000u
static unsigned bus_status, bus_irqs;
#define SPI 0x9c018000u
#define TRACE(...)                                                             \
  do {                                                                         \
    if (trace)                                                                 \
      fprintf(stderr, __VA_ARGS__);                                            \
  } while (0)
static uc_engine *cpu;
static bool trace, ui, pending, acknowledged;
static unsigned request[4];
#define WINDOW_REQUEST 0x2045ef48u
static unsigned char *ram;
static unsigned palette, tiles, down, up, state;
enum { WIDTH = 840, HEIGHT = 480 };
#define GPU 0x9c110000u
#define FRONT 0xa031de10u
#define DESC 0xa0641da8u
#define DISPATCH 0x20418a14u
static unsigned tasks, ticks, transfers, eoi, enabled[8];
static unsigned reg(int id) {
  unsigned x;
  CHECK(uc_reg_read(cpu, id, &x));
  return x;
}
static unsigned word(unsigned a) {
  unsigned x;
  CHECK(uc_mem_read(cpu, a, &x, 4));
  return x;
}
static void put(unsigned a, unsigned x) { CHECK(uc_mem_write(cpu, a, &x, 4)); }

// Separate volatile SPI NOR. CS is GPIO bit 17. No write reaches the AVH.
static struct {
  unsigned char bytes[1 << 24], reply, command;
  unsigned pos, address;
  bool pending, writable;
} flash;
static void transfer(unsigned char v) {
  unsigned i = flash.pos++;
  flash.pending = true;
  flash.reply = 0xff;
  if (!i) {
    flash.command = v;
    flash.address = 0;
    if (v == 6)
      flash.writable = true;
    if (v == 4)
      flash.writable = false;
    TRACE("SPI command %02x\n", v);
    return;
  }
  if (flash.command == 5) {
    flash.reply = flash.writable ? 2 : 0;
    return;
  }
  if (i <= 3) {
    flash.address = (flash.address << 8) | v;
    if (i == 3) {
      TRACE("SPI %02x @ %06x\n", flash.command, flash.address);
      if (flash.command == 0x20 && flash.writable)
        memset(flash.bytes + (flash.address & ~4095u), 0xff, 4096);
    }
    return;
  }
  if (flash.command == 3)
    flash.reply = flash.bytes[flash.address];
  if (flash.command == 2 && flash.writable)
    flash.bytes[flash.address] &= v;
  flash.address = (flash.address + 1) & 0xffffff;
}

// GERDA indexed tile path observed during boot. The ARM code decompresses
// the source into RAM and selects the palette and destination via MMIO.
static void draw(unsigned command) {
  unsigned dst = word(0x9c043004);
  if (dst != 0x1a252e0 && dst != 0x1baeee0)
    return;
  unsigned *pixels = (unsigned *)(ram + dst);
  if (command == 0xd8000101 && word(GPU + 0x2c) == 0xf00348 &&
      !word(GPU + 0x44) && !word(GPU + 0x58)) {
    memset(pixels, 0, WIDTH * HEIGHT * 4);
    return;
  }
  bool fill = (command & ~0x1000u) == 0xca000001;
  if (!fill && (command & ~0x1000u) != 0xc2300801) {
    TRACE("Unknown draw command %08x\n", command);
    return;
  }
  unsigned x = word(GPU + 0x44) >> 16, end = (word(GPU + 0x48) >> 16) + 1;
  unsigned y = word(GPU + 0x58) >> 16, bottom = word(GPU + 0x54);
  unsigned src = word(GPU + 0x14), stride = (word(GPU + 0x24) & 0xffff) / 8;
  unsigned dims = word(GPU + 0x110);
  unsigned w = (dims & 0x7fff) + 1, h = ((dims >> 16) & 0x7fff) + 1;
  if (x >= end || end > WIDTH || y >= bottom || bottom > HEIGHT)
    return;
  unsigned colors[256];
  unsigned char row[WIDTH];
  if (!fill) {
    if (!stride)
      stride = w;
    if (!palette || stride > 4096 || w > WIDTH || h > HEIGHT ||
        src < 0xa0000000 || src > 0xb0000000 - h * stride - w)
      return;
    CHECK(uc_mem_read(cpu, palette, colors, sizeof colors));
  }
  unsigned solid = word(GPU + 0xd0), opacity = word(GPU + 0x60) >> 16 & 255;
  for (unsigned j = y; j < bottom; j++) {
    unsigned sy = (j - y) * h / (bottom - y);
    if (!fill)
      CHECK(uc_mem_read(cpu, src + sy * stride, row, w));
    for (unsigned i = x; i < end; i++) {
      unsigned color = fill ? solid : colors[row[(i - x) * w / (end - x)]];
      unsigned alpha = (color >> 24) * opacity / 255;
      if (!alpha)
        continue;
      unsigned *out = pixels + j * WIDTH + i;
      unsigned rgb = 0xff000000;
      for (int k = 0; k < 24; k += 8)
        rgb |= ((((color >> k) & 255) * alpha +
                 ((*out >> k) & 255) * (255 - alpha) + 127) /
                255)
               << k;
      *out = rgb;
    }
  }
  tiles++;
}

static void io(uc_engine *u, uc_mem_type type, uint64_t address, int size,
               int64_t value, void *data) {
  (void)u;
  (void)data;
  (void)size;
  unsigned a = address, v = value;
  if (type == UC_MEM_WRITE) {
    if (a >= 0x60001100 && a < 0x60001200) {
      unsigned bank = ((a - 0x60001100) & 127) / 4;
      if (bank < 8) {
        if (a & 128)
          enabled[bank] &= ~v;
        else
          enabled[bank] |= v;
      }
    }
    switch (a) {
    case 0x9c140020:
      put(0x9c141000, v & 1);
      break;
    case 0x610c0258:
      put(0x610c02c0, 4);
      break;
    case GIC + 16:
      eoi = v;
      put(GIC + 12, 1023);
      break;
    case 0x9c016060:
      if (v & (1 << 17)) {
        if (flash.pos && (flash.command == 2 || flash.command == 0x20))
          flash.writable = false;
        flash.pos = 0;
      }
      break;
    // Channel 0, 0x48 touch device. The address byte includes a
    // controller start flag. Idle reads represent no finger on the panel.
    case I2C:
      if (!v || v == 0x0e) { // reset or STOP
        bus_status = 0;
        put(I2C + 0x2c, 0);
      }
      break;
    case I2C + 4:
      if (v == 0x190)
        bus_status = 0x7000;
      else if (v == 0x191)
        bus_status = 0x5000;
      break;
    case GPU:
      draw(v);
      break;
    case 0x9c100004:
      if (v == 0xe000a001)
        palette = word(GPU + 0x14);
      break;
    case SPI + 8:
      transfer(v);
      break;
    }
  } else {
    // Inferred completion bits from polling loops, not cycle-accurate timing.
    switch (a) {
    case 0x60000200:
      if (word(a + 8) & 1)
        put(a, word(a) + 100);
      break;
    case 0x9c040a0c:
    case 0x9c0412f0:
    case 0x9c0410f0:
      put(a, 0);
      break;
    case 0x9c041148:
    case 0x9c041348:
      put(a, word(a) | 16);
      break;
    case SPI + 8:
      put(a, flash.reply);
      break;
    case SPI + 12:
      put(a, 3);
      break;
    case SPI + 24:
      put(a, 8);
      break;
    case SPI + 28:
      put(a, 4);
      break;
    }
  }
  if (trace && (a < 0x9c018000 || a >= 0x9c019000) && a >= 0x9c000000)
    fprintf(stderr, "%08x %c %08x %x\n", reg(UC_ARM_REG_PC),
            type == UC_MEM_WRITE ? 'W' : 'R', a,
            type == UC_MEM_WRITE ? v : word(a & ~3u));
}
static bool fault(uc_engine *u, uc_mem_type type, uint64_t a, int n,
                  int64_t value, void *d) {
  (void)u;
  (void)d;
  (void)value;
  fprintf(stderr, "PC %08x access %d address %08x size %d\n",
          reg(UC_ARM_REG_PC), type, (unsigned)a, n);
  return false;
}
static void event(uc_engine *u, uint64_t a, unsigned n, void *d) {
  (void)n;
  (void)d;
  if (a == 0x20418900) {
    ui = true;
    return;
  }
  // The stock window manager has posted message 21 for the missing
  // peer. Defer its response until the current task yields.
  if (a == WINDOW_REQUEST) {
    for (int i = 0; i < 4; i++)
      request[i] = word(0xa05195b4 + 4 * i);
    pending = request[0] < 110 && request[1] <= 110;
    TRACE("Window %u close %u args %x %x\n", request[0], request[1], request[2],
          request[3]);
    return;
  }
  if (a == 0x20418a38 || a == 0x20418a68) {
    acknowledged = true;
    return;
  }
  if (a == DISPATCH) {
    unsigned msg = reg(UC_ARM_REG_R1);
    if (msg) {
      unsigned kind = word(msg);
      if (kind == 0)
        down++;
      if (kind == 1)
        up++;

      TRACE("dispatch %u %u %u\n", kind, word(msg + 8), word(msg + 12));
    }
    return;
  }
  if (a == IDLE)
    CHECK(uc_emu_stop(u));
  else {
    tasks++;
    TRACE("task %u %08x\n", tasks, reg(UC_ARM_REG_R10));
  }
}
static void map(unsigned a, unsigned n, unsigned perms) {
  CHECK(uc_mem_map(cpu, a, n, perms));
}
static void load(FILE *f, unsigned offset, unsigned addr, unsigned size) {
  void *buf = malloc(size);
  if (!buf || fseek(f, offset, SEEK_SET) || fread(buf, 1, size, f) != size) {
    fprintf(stderr, "Failed to read AVH\n");
    exit(1);
  }
  CHECK(uc_mem_write(cpu, addr, buf, size));
  free(buf);
}
static void init(const char *image) {
  uc_hook h;
  CHECK(uc_open(UC_ARCH_ARM, UC_MODE_ARM, &cpu));
  CHECK(uc_ctl_set_cpu_model(cpu, UC_CPU_ARM_CORTEX_A9));
  FILE *f = fopen(image, "rb");
  if (!f) {
    perror("firmware");
    exit(1);
  }
  map(RESET, 0x1f00000, UC_PROT_READ | UC_PROT_EXEC);
  load(f, 0x1a00, RESET, 0x1f00000);
  map(0x20000000, 0x100000, UC_PROT_READ);
  map(0x22000000, 0x6000000, UC_PROT_READ);
  // Cached and uncached windows refer to the same DRAM.
  ram = aligned_alloc(16384, 0x8000000);
  if (!ram)
    exit(1);
  memset(ram, 0, 0x8000000);
  for (unsigned i = 0; i < 2; i++)
    CHECK(uc_mem_map_ptr(cpu, 0xa0000000 + i * 0x8000000, 0x8000000,
                         UC_PROT_ALL, ram));
  map(0x110000, 4096, UC_PROT_READ);
  map(0x100000, 0x8000, UC_PROT_ALL);
  map(0x5ffe0000, 0x20000, RW);
  // Linux NOR partitions and synthetic handoff descriptor. No second CPU.
  map(0x40000000, 0x4000000, UC_PROT_READ);
  load(f, 0x1f02c00, 0x40790000, 0x35be00);
  load(f, 0x225ea00, 0x40aebe00, 0xa00);
  load(f, 0x225f400, 0x40b90000, 0x12ec000);
  load(f, 0x354b400, 0x43cc8000, 0x80800);
  fclose(f);
  put(0x40780008, 0xa00);
  put(0x40780010, 0x40aebe00);
  memset(flash.bytes, 0xff, sizeof flash.bytes);
  map(0x612d0000, 0x10000, RW);
  map(0x610c0000, 4096, RW);
  map(0x60000000, 0x3000, RW);
  map(0x9c000000, 0x1000000, RW);
  put(0x9c019038, 5); // idle bus lines
  put(0x9c100008, 0x505);
  put(GPU + 8, 0x8080);
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x20418900, 0x20418900));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, WINDOW_REQUEST,
                    WINDOW_REQUEST));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, DISPATCH, DISPATCH));
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x20418a38, 0x20418a38));
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x20418a68, 0x20418a68));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_MEM_INVALID, fault, NULL, 1, 0));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE, io, NULL,
                    0x60000000, 0x612dffff));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE, io, NULL,
                    0x9c000000, 0x9cffffff));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, IDLE, IDLE));
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x2063436c, 0x2063436c));
}
static void run(unsigned start) {
  uc_err e = uc_emu_start(cpu, start, 0, 3000000, 0);
  // Unicorn rejects the NSACR write on some hosts. Only the secure CPU
  // runs here, so nonsecure VFP access permissions have no consumer.
  if (e == UC_ERR_INSN_INVALID && reg(UC_ARM_REG_PC) == 0x201004d8 &&
      word(0x201004d8) == 0xee011f51)
    e = uc_emu_start(cpu, 0x201004dc, 0, 3000000, 0);
  if (e != UC_ERR_OK || reg(UC_ARM_REG_PC) != IDLE) {
    fprintf(stderr, "Stopped before idle at %08x (%s)\n", reg(UC_ARM_REG_PC),
            e ? uc_strerror(e) : "timeout");
    exit(1);
  }
}
static void interrupt(unsigned id) {
  unsigned cpsr = reg(UC_ARM_REG_CPSR);
  if ((cpsr & 0x80) || !(enabled[id / 32] & (1u << (id % 32))) ||
      !(word(GIC) & word(0x60001000) & 1)) {
    fprintf(stderr, "IRQ %u masked\n", id);
    exit(1);
  }
  unsigned irq = (cpsr & ~0x3f) | 0x92, link = IDLE + 4;
  CHECK(uc_reg_write(cpu, UC_ARM_REG_CPSR, &irq));
  CHECK(uc_reg_write(cpu, UC_ARM_REG_SPSR, &cpsr));
  CHECK(uc_reg_write(cpu, UC_ARM_REG_LR, &link));
  put(GIC + 12, id);
  eoi = 1023;
  run(RESET + 24);
  if (eoi != id) {
    fprintf(stderr, "Missing EOI for %u\n", id);
    exit(1);
  }
}
// Inject at an idle boundary. The guest's scheduler can switch tasks
// inside the call. Restore the idle CPU state only after it returns.
static void notify(unsigned entry, unsigned a, unsigned b, unsigned c,
                   unsigned d) {
  uc_context *ctx;
  CHECK(uc_context_alloc(cpu, &ctx));
  CHECK(uc_context_save(cpu, ctx));
  unsigned link = IDLE, args[] = {a, b, c, d};
  CHECK(uc_reg_write(cpu, UC_ARM_REG_LR, &link));
  for (int i = 0; i < 4; i++)
    CHECK(uc_reg_write(cpu, UC_ARM_REG_R0 + i, args + i));
  run(entry);
  CHECK(uc_context_restore(cpu, ctx));
  CHECK(uc_context_free(ctx));
}
static void input(unsigned producer, unsigned pressed, unsigned arg,
                  unsigned data) {
  acknowledged = false;
  notify(producer, pressed, arg, data, 0);
  // From idle, Task 31 can acknowledge a release before the producer
  // clears the latch at 0x204187cc. Preserve that observed acknowledgement.
  if (acknowledged && !word(0xa0084f18))
    put(0xa0084f18, 1);
}
static void touch(bool pressed, int x, int y) {
  // Task 16's producer expects calibrated X/Y. Compact mode adds 20 columns.
  x = SDL_clamp(x, 21, 819);
  y = SDL_clamp(y, 1, 479);
  unsigned sp = reg(UC_ARM_REG_SP) - 16;
  unsigned saved[2] = {word(sp), word(sp + 4)};
  put(sp, (unsigned)(x - 20) << 16);
  put(sp + 4, (unsigned)y);
  unsigned orig = sp + 16;
  CHECK(uc_reg_write(cpu, UC_ARM_REG_SP, &sp));
  input(0x204240f0, pressed, 0, sp);
  CHECK(uc_reg_write(cpu, UC_ARM_REG_SP, &orig));
  put(sp, saved[0]);
  put(sp + 4, saved[1]);
}
// The external peer is absent. Hand the firmware's message receiver a
// synthetic zero-filled payload, never a host settings store. Use a
// separate page outside the controller's addressable board devices.
#define PACKET 0x110000u
static void startup_packet(unsigned kind) {
  put(PACKET, PACKET + 8);
  put(PACKET + 4, 300);
  notify(0x203685dc, PACKET, kind, 0, 0);
}
// Virtual STSMNG status snapshots. stock_datetime_get reads unpacked
// decimal digits in HHMMYYYYMMDD order, followed by Sunday-based weekday.
static void clock_sample(void) {
  time_t now = time(NULL);
  struct tm *local = localtime(&now);
  char digits[16];
  unsigned char data[13];
  if (!local || strftime(digits, sizeof digits, "%H%M%Y%m%d", local) != 12)
    return;
  for (int i = 0; i < 12; i++)
    data[i] = digits[i] - '0';
  data[12] = local->tm_wday;
  for (unsigned slot = 0; slot < 2; slot++) {
    unsigned base = 0xa0415164 + slot * 0x21c78;
    CHECK(uc_mem_write(cpu, base + 704, data, sizeof data));
    if (ticks == 990) {
      unsigned char off = 1;
      CHECK(uc_mem_write(cpu, base, &off, 1));
    }
  }
}
static void step(void) {
  for (unsigned n = 0; flash.pending; n++) {
    if (n == 500000) {
      fprintf(stderr, "SPI did not quiesce\n");
      exit(1);
    }
    flash.pending = false;
    interrupt(148);
    transfers++;
  }
  // A short group of data-ready IRQs per tick lets the RTOS
  // progress between bus operations, including device timeouts.
  for (unsigned i = 0; i < 8 && bus_status && (enabled[4] & (1u << 13)); i++) {
    put(I2C + 0x2c, bus_status);
    if (bus_status == 0x5000)
      put(I2C + 4, 0);
    interrupt(141);
    bus_irqs++;
  }
  interrupt(59);
  ticks++;
  // Model and region 4,2 select AVH-Z5190BT in the ROM table
  // at 0x20d08754. Zero selects an empty settings matrix.
  if (ticks == 304)
    notify(0x202e275c, 1, 0, 4, 2);
  // Exercise the stock event queue and its retry path.
  if (ticks == 470)
    startup_packet(37);
  if (ticks >= 570 && ticks <= 820 && (ticks - 570) % 50 == 0)
    startup_packet(45);
  if (ticks % 1000 == 990)
    clock_sample();
  // Run the factory source-list initializer on the volatile SPI image.
  // Commit Home (43), then dismiss Loading (71) via the window manager.
  if (ticks == 995)
    notify(0x2036ac28, 0, 0, 0, 0);
  if (ticks == 1000)
    notify(0x20425a60, 43, 110, 0, 0);
  if (ticks == 1030)
    notify(0x20424b28, 71, 0, 0, 0);
  if (pending) {
    pending = false;
    notify(0x20425a60, request[0], request[1], request[2], request[3]);
  }
  // Without a live AV source there is no underlying source window.
  // When the last window closes, return to Home before the next render.
  if (ticks > 1100 && !word(0xa018b2ac))
    notify(0x20425a60, 43, 110, 0, 0);
  if (ticks % 17 == 0) {
    const unsigned lines[] = {214, 217, 219};
    for (int i = 0; i < 3; i++)
      if (enabled[6] & (1u << (lines[i] - 192)))
        interrupt(lines[i]);
  }
}
static unsigned *frame(void) {
  unsigned slot = word(FRONT);
  if (slot > 1)
    return NULL;
  unsigned addr = word(DESC + 8 * slot);
  if (addr != (slot ? 0xa9baeee0 : 0xa9a252e0) ||
      word(DESC + 8 * slot + 4) != 0x90348)
    return NULL;
  return (unsigned *)(ram + (addr & 0x7ffffff));
}
static void advance(unsigned ms) {
  while (ms--)
    step();
}
static bool home(void) {
  unsigned depth = word(0xa018b2ac);
  unsigned root = word(0xa0530834);
  return root && depth && depth <= 32 && word(0xa018b228 + 4 * depth) == root;
}
static void home_key(void) {
  // Same 16-byte key messages (5/6, code 14) as the physical button.
  if (!home())
    notify(0x20425a60, 43, 110, 0, 0);
  else {
    input(0x20423fd8, 1, 0, 14);
    input(0x20423fd8, 0, 0, 14);
  }
}
static void display(bool test) {
  // Physical 7" WVGA LCD scans out visible columns 20..819 (800x480) of the
  // 840x480 controller framebuffer. Crop interactive SDL output to match the
  // real hardware bezel so the navigation rail and right margin align 1:1.
  const int crop = test ? 0 : 20;
  const int view_w = WIDTH - crop * 2;
  if (test)
    SDL_setenv("SDL_VIDEODRIVER", "dummy", 1);
  if (SDL_Init(SDL_INIT_VIDEO))
    goto fail;
  SDL_Window *win = SDL_CreateWindow(
      "Pioneer AVH-Z5190BT | Controller 8.11 | H Home | Esc quit",
      SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED, view_w, HEIGHT,
      test ? SDL_WINDOW_HIDDEN : 0);
  if (!win)
    goto fail;
  SDL_Surface *surface = SDL_GetWindowSurface(win);
  if (!surface)
    goto fail;
  bool held = false;
  int x = 0, y = 0;
  unsigned next = SDL_GetTicks();
  for (;;) {
    unsigned *pixels = frame();
    if (pixels) {
      if (SDL_LockSurface(surface))
        goto fail;
      int rc = SDL_ConvertPixels(view_w, HEIGHT, SDL_PIXELFORMAT_ARGB8888,
                                 pixels + crop, WIDTH * 4,
                                 surface->format->format, surface->pixels,
                                 surface->pitch);
      SDL_UnlockSurface(surface);
      if (rc || SDL_UpdateWindowSurface(win))
        goto fail;
    }
    if (test) {
      if (SDL_SaveBMP(surface, "out/stock/boot.bmp"))
        goto fail;
      break;
    }
    SDL_Event e;
    while (SDL_PollEvent(&e)) {
      if (e.type == SDL_QUIT ||
          (e.type == SDL_KEYDOWN && e.key.keysym.sym == SDLK_ESCAPE))
        goto done;
      if (e.type == SDL_KEYDOWN && !e.key.repeat && !held &&
          (e.key.keysym.sym == SDLK_h || e.key.keysym.sym == SDLK_HOME))
        home_key();
      if (e.type == SDL_MOUSEBUTTONDOWN && e.button.button == SDL_BUTTON_LEFT) {
        held = true;
        x = SDL_clamp(e.button.x, 0, view_w - 1) + crop;
        y = SDL_clamp(e.button.y, 0, HEIGHT - 1);
        touch(true, x, y);
      } else if (held && e.type == SDL_MOUSEMOTION) {
        SDL_Event motion;
        while (SDL_PeepEvents(&motion, 1, SDL_PEEKEVENT, SDL_FIRSTEVENT,
                              SDL_LASTEVENT) == 1 &&
               motion.type == SDL_MOUSEMOTION && SDL_PollEvent(&motion))
          e = motion;
        x = SDL_clamp(e.motion.x, 0, view_w - 1) + crop;
        y = SDL_clamp(e.motion.y, 0, HEIGHT - 1);
        touch(true, x, y);
      } else if (held && ((e.type == SDL_MOUSEBUTTONUP &&
                           e.button.button == SDL_BUTTON_LEFT) ||
                          (e.type == SDL_WINDOWEVENT &&
                           e.window.event == SDL_WINDOWEVENT_FOCUS_LOST))) {
        held = false;
        touch(false, x, y);
      }
    }
    advance(17);
    next += 17;
    int delay = (int)(next - SDL_GetTicks());
    if (delay > 0)
      SDL_Delay(delay);
    else
      next = SDL_GetTicks();
  }
done:
  SDL_DestroyWindow(win);
  SDL_Quit();
  return;
fail:
  fprintf(stderr, "SDL: %s\n", SDL_GetError());
  exit(1);
}

static void verify(bool ok, const char *what) {
  if (!ok) {
    fprintf(stderr, "Controller check failed at %u ms: %s\n", ticks, what);
    exit(1);
  }
  printf("  %u ms  %s\n", ticks, what);
}
static void tap(int x, int y) {
  unsigned d = down, u = up;
  touch(true, x, y);
  advance(80);
  touch(false, x, y);
  advance(550);
  verify(down == d + 1 && up == u + 1, "Task 31 touch down and release");
}
static bool material(void) {
  return state && word(state) == 0x484f4d45 && word(state + 12) &&
         word(state + 40);
}
// Check rendered glyphs away from the header, separators and tab icons.
// Catch empty model-specific menus even when the root and chrome exist.
static unsigned text_pixels(int top) {
  unsigned *pixels = frame(), count = 0;
  if (!pixels)
    return 0;
  for (int y = top; y < top + 50; y++)
    for (int x = 200; x < 525; x++) {
      unsigned p = pixels[y * WIDTH + x];
      if ((p & 255) > 160 && ((p >> 8) & 255) > 160 && ((p >> 16) & 255) > 160)
        count++;
    }
  return count;
}
static void exercise(void) {
  if (state) {
    tap(544, 43);
    verify(home() && !material(), "Pioneer UI handback");
  }
  tap(762, 61);
  verify(!home() && request[0] == 44 && request[2] == 1, "Factory Settings");
  tap(65, 125);
  verify(!home() && request[0] == 44 && request[2] == 0 &&
             text_pixels(100) > 100 && text_pixels(180) > 100,
         "System menu rendered two populated rows");
  tap(765, 45);
  verify(home(), "Settings closed to Home");
  if (state) {
    // Expand Pioneer's Factory AV source grid and return via the Material UI pill.
    tap(646, 414);
    verify(home() && !material() && text_pixels(200) > 100,
           "Factory AV source grid in Pioneer mode");
    tap(759, 232);
    verify(home() && material(), "Material UI pill returned from Factory AV grid");
    // Second round-trip verifies physical HOME key return as well.
    tap(544, 43);
    verify(home() && !material(), "Pioneer UI handback (second)");
    home_key();
    advance(800);
    verify(home() && material(), "Home key returned to Material");
    // Controller state layout shared with native-check.rs (PAGE and SOUND).
    tap(44, 144);
    verify(material() && word(state + 80) == 1, "Material equalizer");
    unsigned revision = word(state + 92);
    touch(true, 128, 141);
    advance(51);
    touch(true, 128, 110);
    advance(51);
    touch(false, 128, 110);
    advance(350);
    verify(material() && word(state + 92) != revision, "Equalizer drag");
    tap(44, 423);
    verify(material() && word(state + 80) == 4, "Material settings");
    advance(30000);
    tap(44, 44);
    verify(material() && word(state + 80) == 0 && word(0xa0d91150) == ticks,
           "Material Sources after 30 seconds idle");
  } else {
    tap(646, 414);
    verify(home() && text_pixels(200) > 100, "Factory AV source grid");
  }
}
int main(int argc, char **argv) {
  const char *image = "firmware/CVJ2791-G.avh";
  bool test = false;
  for (int i = 1; i < argc; i++) {
    if (!strcmp(argv[i], "--trace"))
      trace = true;
    else if (!strcmp(argv[i], "--test"))
      test = true;
    else if (!strcmp(argv[i], "--candidate") && i + 2 < argc) {
      image = argv[++i];
      state = strtoul(argv[++i], NULL, 0);
      if (state < 0xa11b0f00 || state > 0xa11b4f00 - 96)
        return 2;
    } else
      return 2;
  }
  init(image);
  run(RESET);
  advance(1750);
  unsigned *pixels = frame();
  unsigned changes = 0;
  if (pixels)
    for (int i = 1; i < WIDTH * HEIGHT; i++)
      changes += pixels[i] != pixels[0];
  printf("Controller tasks %u, clock %u ms, SPI transfers %u, UI loop %d, "
         "tiles %u, nonuniform pixels %u\n",
         tasks, word(0xa0d91150), transfers, ui, tiles, changes);
  if (!ui || !bus_irqs || bus_status || tasks < 66 || transfers < 200000 ||
      !changes || !tiles || word(0xa0d91150) != ticks)
    return 1;
  verify(word(0xa05bbca0 + 36) == 0x20d08964 && home(),
         "AVH-Z5190BT factory Home");
  if (state) {
    advance(2000);
    verify(material(), "Material presenter owns Home");
  }
  fflush(stdout);
  display(test);
  if (test)
    exercise();
  CHECK(uc_close(cpu));
  free(ram);
}
