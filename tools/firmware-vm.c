// Host-only CVJ2791-G reset and peripheral model. Little-endian hosts.
#include <SDL.h>
#include <stdatomic.h>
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
static uc_context *idle_context;
static bool trace, ui, pending, acknowledged;
static unsigned request[4];
#define WINDOW_REQUEST 0x2045ef48u
#define STOCK_WIN_OPEN 0x20424fbcu
static unsigned char *ram;
static unsigned palette, tiles, down, up, state;
static unsigned refresh, layer;
enum { WIDTH = 840, HEIGHT = 480 };
#define GPU 0x9c110000u
#define FRONT 0xa031de10u
#define DESC 0xa0641da8u
#define DISPATCH 0x20418a14u
#define WINDOW_DEPTH 0xa018b2acu
static unsigned tasks, ticks, transfers, eoi, enabled[8];
// Map peripheral windows directly. Even address-filtered UC_HOOK_MEM_*
// callbacks add instrumentation to every translated ARM framebuffer access.
// Host observations and device-side status writes use the backing registers
// directly, without recursively triggering the guest's read/write side effects.
struct device {
  unsigned base, size;
  unsigned char *bytes;
};
static struct device devices[] = {{0x612d0000, 0x10000, NULL},
                                  {0x610c0000, 4096, NULL},
                                  {0x60000000, 0x3000, NULL},
                                  {0x9c000000, 0x1000000, NULL}};
static unsigned char *peripheral(unsigned a) {
  for (size_t i = 0; i < sizeof devices / sizeof *devices; ++i) {
    struct device *d = &devices[i];
    if (a - d->base <= d->size - 4)
      return d->bytes + (a - d->base);
  }
  return NULL;
}
static unsigned reg(int id) {
  unsigned x;
  CHECK(uc_reg_read(cpu, id, &x));
  return x;
}
static unsigned word(unsigned a) {
  unsigned x;
  unsigned char *p = peripheral(a);
  if (p)
    memcpy(&x, p, 4);
  else
    CHECK(uc_mem_read(cpu, a, &x, 4));
  return x;
}
static void put(unsigned a, unsigned x) {
  unsigned char *p = peripheral(a);
  if (p)
    memcpy(p, &x, 4);
  else
    CHECK(uc_mem_write(cpu, a, &x, 4));
}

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

#include "vm-bluetooth.h"
#include "vm-projection.h"
#include "vm-profile.h"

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
    if (profiling)
      profile_gpu_pixels += WIDTH * HEIGHT;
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
  if (profiling)
    profile_gpu_pixels += (end - x) * (bottom - y);
  unsigned colors[256];
  unsigned solid = word(GPU + 0xd0), opacity = word(GPU + 0x60) >> 16 & 255;
  solid = (solid & 0xffffff) | (((solid >> 24) * opacity / 255) << 24);
  unsigned char row[WIDTH];
  unsigned short column[WIDTH];
  if (!fill) {
    if (!stride)
      stride = w;
    if (!palette || stride > 4096 || w > WIDTH || h > HEIGHT ||
        src < 0xa0000000 || src > 0xb0000000 - h * stride - w)
      return;
    CHECK(uc_mem_read(cpu, palette, colors, sizeof colors));
    if (opacity != 255)
      for (unsigned k = 0; k < 256; k++)
        colors[k] = (colors[k] & 0xffffff) |
                    (((colors[k] >> 24) * opacity / 255) << 24);
    for (unsigned i = 0; i < end - x; i++)
      column[i] = i * w / (end - x);
  }
  for (unsigned j = y; j < bottom; j++) {
    if (fill && (solid >> 24) == 255) {
      for (unsigned i = x; i < end; i++)
        pixels[j * WIDTH + i] = solid;
      continue;
    }
    unsigned sy = (j - y) * h / (bottom - y);
    const unsigned char *input = row;
    if (!fill) {
      unsigned off = (src + sy * stride) & 0x7ffffff;
      if (off <= 0x8000000 - w &&
          (off + w <= dst || off >= dst + WIDTH * HEIGHT * 4))
        input = ram + off;
      else
        CHECK(uc_mem_read(cpu, src + sy * stride, row, w));
    }
    for (unsigned i = x; i < end; i++) {
      unsigned color = fill ? solid : colors[input[column[i - x]]];
      unsigned alpha = color >> 24;
      if (!alpha)
        continue;
      unsigned *out = pixels + j * WIDTH + i;
      if (alpha == 255) {
        *out = color;
        continue;
      }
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

static void io(uc_mem_type type, unsigned a, unsigned v) {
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
static uint64_t device_read(uc_engine *u, uint64_t offset, unsigned size,
                            void *data) {
  (void)u;
  struct device *d = data;
  uint64_t value = 0;
  if (size > sizeof value || offset > d->size - size)
    abort();
  io(UC_MEM_READ, d->base + offset, 0);
  memcpy(&value, d->bytes + offset, size);
  return value;
}
static void device_write(uc_engine *u, uint64_t offset, unsigned size,
                         uint64_t value, void *data) {
  (void)u;
  struct device *d = data;
  if (size > sizeof value || offset > d->size - size)
    abort();
  io(UC_MEM_WRITE, d->base + offset, value);
  memcpy(d->bytes + offset, &value, size);
}
// The guest's own translation table maps the first megabyte with full
// access. Pioneer's window code relies on that when it follows an empty
// window or model pointer, so the unit carries on. Read zeros and drop
// writes. Executing from here still stops the emulator.
static uint64_t low_read(uc_engine *u, uint64_t a, unsigned n, void *d) {
  (void)u;
  (void)d;
  TRACE("PC %08x null read %x size %u\n", reg(UC_ARM_REG_PC), (unsigned)a, n);
  return 0;
}
static void low_write(uc_engine *u, uint64_t a, unsigned n, uint64_t v,
                      void *d) {
  (void)u;
  (void)d;
  (void)v;
  TRACE("PC %08x null write %x size %u\n", reg(UC_ARM_REG_PC), (unsigned)a, n);
}
static bool fault(uc_engine *u, uc_mem_type type, uint64_t a, int n,
                  int64_t value, void *d) {
  (void)u;
  (void)d;
  (void)value;
  fprintf(stderr, "PC %08x access %d address %08x size %d\n",
          reg(UC_ARM_REG_PC), type, (unsigned)a, n);
  // Registers and likely return addresses locate the stock caller.
  for (int i = 0; i < 13; i++)
    fprintf(stderr, "r%d=%08x ", i, reg(UC_ARM_REG_R0 + i));
  fprintf(stderr, "lr=%08x\n", reg(UC_ARM_REG_LR));
  unsigned sp = reg(UC_ARM_REG_SP), v;
  for (int i = 0, k = 0; i < 400 && k < 16; i++)
    if (!uc_mem_read(cpu, sp + 4 * i, &v, 4) && v > RESET && v < 0x21000000 &&
        !(v & 3) && !uc_mem_read(cpu, v - 4, &a, 4) &&
        ((unsigned)a & 0x0f000000) == 0x0b000000) {
      fprintf(stderr, " called from %08x\n", v - 4);
      k++;
    }
  return false;
}
static unsigned *steering_counts;
static unsigned volume_steps[2];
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
  if (a == AAP_SHOW) {
    phone_send(SHOW, 0, 0);
    return;
  }
  if (a == SELECT_SOURCE) {
    bt_select();
    return;
  }
  if (a == BT_SEND) {
    if (steering_counts) {
      unsigned h = word(reg(UC_ARM_REG_R0));
      if ((h & 0xffffff) == (38u << 16 | 16u))
        steering_counts[h >> 24]++;
      if ((h >> 16 & 255) == 45 && (h >> 24) < 2)
        volume_steps[h >> 24]++;
    }
    bt_command();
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
  (void)u;
  tasks++;
  TRACE("task %u %08x\n", tasks, reg(UC_ARM_REG_R10));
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
#ifdef AVH_VM_DISPLAY
#include "../panel/port/avh811/vm_media.h"
static struct vm_media *media;
static bool mirror;
extern bool avh_vm_media_start(void);
extern void avh_vm_media_poll(struct vm_media *);
extern uint32_t avh_vm_wireless_report(void);
extern void avh_vm_media_stop(void);
extern int avh_vm_raster(unsigned char *, const int32_t *,
                         const unsigned char *);
extern int avh_vm_art(unsigned char *, const int32_t *, const unsigned char *);
static void raster(uc_engine *u, uint64_t offset, unsigned size, uint64_t addr,
                   void *unused) {
  (void)unused;
  int32_t cmd[12];
  unsigned char label[1024] = {0};
  if (offset || size != 4 || addr < 0xa11b4f00 ||
      addr > 0xa11c0f00 - sizeof cmd)
    abort();
  CHECK(uc_mem_read(u, addr, cmd, sizeof cmd));
  unsigned len = cmd[11], src = cmd[10];
  if (cmd[0] == 8) {
    static unsigned char art[224 * 224 / 2];
    if (len > sizeof art || src < 0xa11b0f00 || src > 0xa1380f00 - len)
      abort();
    CHECK(uc_mem_read(u, src, art, len));
    if (avh_vm_art(ram + 0x11c0f00, cmd, art))
      abort();
    return;
  }
  if (len > sizeof label)
    abort();
  if (len) {
    if (!((src >= 0x20e00000 && src <= 0x21000000 - len) ||
          (src >= 0xa11b0f00 && src <= 0xa1380f00 - len)))
      abort();
    CHECK(uc_mem_read(u, src, label, len));
  }
  if (avh_vm_raster(ram + 0x11c0f00, cmd, label)) {
    fprintf(stderr, "Invalid VM raster request %d at %d,%d\n", cmd[0], cmd[1],
            cmd[2]);
    exit(1);
  }
}
#endif
static void init(const char *image, bool test) {
  uc_hook h;
  CHECK(uc_open(UC_ARCH_ARM, UC_MODE_ARM, &cpu));
  CHECK(uc_ctl_set_cpu_model(cpu, UC_CPU_ARM_CORTEX_A9));
  // The unit boots secure, where NSACR does not limit CPACR. Unicorn starts
  // non-secure with NSACR 0, which would drop the stock grant of cp10 and cp11.
  uc_arm_cp_reg nsacr = {.cp = 15, .crn = 1, .crm = 1, .opc2 = 2, .val = 0xc00};
  CHECK(uc_reg_write(cpu, UC_ARM_REG_CP_REG, &nsacr));
  FILE *f = fopen(image, "rb");
  if (!f) {
    perror("firmware");
    exit(1);
  }
  map(RESET, 0x1f00000, UC_PROT_READ | UC_PROT_EXEC);
  load(f, 0x1a00, RESET, 0x1f00000);
  CHECK(uc_mmio_map(cpu, 0, 0x100000, low_read, NULL, low_write, NULL));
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
#ifdef AVH_VM_DISPLAY
  if (refresh) {
    CHECK(uc_mmio_map(cpu, 0x111000, 4096, NULL, NULL, raster, NULL));
    media = aligned_alloc(4096, VM_MEDIA_SIZE);
    if (!media)
      abort();
    memset(media, 0, VM_MEDIA_SIZE);
    CHECK(uc_mem_map_ptr(cpu, VM_MEDIA_BASE, VM_MEDIA_SIZE, UC_PROT_READ, media));
  }
#endif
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
  for (size_t i = 0; i < sizeof devices / sizeof *devices; ++i) {
    struct device *d = &devices[i];
    d->bytes = calloc(1, d->size);
    if (!d->bytes)
      exit(1);
    CHECK(uc_mmio_map(cpu, d->base, d->size, device_read, d, device_write, d));
  }
  put(0x9c019038, 5); // idle bus lines
  put(0x9c100008, 0x505);
  put(GPU + 8, 0x8080);
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x20418900, 0x20418900));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, WINDOW_REQUEST,
                    WINDOW_REQUEST));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, DISPATCH, DISPATCH));
  if (phone)
    CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, AAP_SHOW, AAP_SHOW));
  if (bt_port || (test && state))
    CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, BT_SEND, BT_SEND));
  if (bt_port) {
    CHECK(uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, SELECT_SOURCE,
                      SELECT_SOURCE));
  }
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x20418a38, 0x20418a38));
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x20418a68, 0x20418a68));
  CHECK(uc_hook_add(cpu, &h, UC_HOOK_MEM_INVALID, fault, NULL, 1, 0));
  CHECK(uc_context_alloc(cpu, &idle_context));
  CHECK(
      uc_hook_add(cpu, &h, UC_HOOK_CODE, event, NULL, 0x2063436c, 0x2063436c));
  profile_init(cpu);
  profile_timeline(cpu, &ticks);
}
// A nonzero Unicorn timeout creates and joins a thread for each SPI byte
// and each timer interrupt. Keep the three-second per-run limit with a
// single watchdog, disarmed at idle (including while SDL waits for input).
// It counts processor time, so a busy computer or sleep is not a hang.
static atomic_uint_fast64_t deadline;
static atomic_bool finished;
static int watchdog(void *unused) {
  (void)unused;
  while (!atomic_load(&finished)) {
    uint64_t until = atomic_load(&deadline);
    if (until && (uint64_t)clock() >= until &&
        atomic_load(&deadline) == until)
      uc_emu_stop(cpu);
    SDL_Delay(10);
  }
  return 0;
}
static void run(unsigned start) {
  uint64_t began = clock(), until = began + 3 * CLOCKS_PER_SEC;
  atomic_store(&deadline, until);
  uc_err e = uc_emu_start(cpu, start, IDLE, 0, 0);
  // Unicorn rejects the NSACR write on some hosts. Setup already granted what
  // it asks for.
  if (e == UC_ERR_INSN_INVALID && reg(UC_ARM_REG_PC) == 0x201004d8 &&
      word(0x201004d8) == 0xee011f51)
    e = uc_emu_start(cpu, 0x201004dc, IDLE, 0, 0);
  atomic_store(&deadline, 0);
  if (e != UC_ERR_OK || reg(UC_ARM_REG_PC) != IDLE) {
    fprintf(stderr, "Stopped before idle at %08x (%s)\n", reg(UC_ARM_REG_PC),
            e ? uc_strerror(e) : "timeout");
    fprintf(stderr, "entry %08x lr %08x sp %08x cpsr %08x task %08x after %.2f s\n",
            start, reg(UC_ARM_REG_LR), reg(UC_ARM_REG_SP),
            reg(UC_ARM_REG_CPSR), word(0xa0d91140u),
            (double)((uint64_t)clock() - began) / CLOCKS_PER_SEC);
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
static unsigned notify(unsigned entry, unsigned a, unsigned b, unsigned c,
                       unsigned d) {
  CHECK(uc_context_save(cpu, idle_context));
  unsigned link = IDLE, args[] = {a, b, c, d};
  CHECK(uc_reg_write(cpu, UC_ARM_REG_LR, &link));
  for (int i = 0; i < 4; i++)
    CHECK(uc_reg_write(cpu, UC_ARM_REG_R0 + i, args + i));
  run(entry);
  unsigned result = reg(UC_ARM_REG_R0);
  CHECK(uc_context_restore(cpu, idle_context));
  return result;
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
  // Window 21 stays under every screen and receives the system messages,
  // including pairing. Commit it, then Home (43), then dismiss Loading (71) via the window manager.
  if (ticks == 995)
    notify(0x2036ac28, 0, 0, 0, 0);
  if (ticks == 990)
    notify(0x20425a60, 21, 110, 0, 0);
  if (ticks == 1000)
    notify(0x20425a60, 43, 110, 0, 0);
  if (ticks == 1030)
    notify(0x20424b28, 71, 0, 0, 0);
  bt_poll();
  if (pending) {
    pending = false;
    notify(0x20425a60, request[0], request[1], request[2], request[3]);
  }
  // Without a live AV source there is no underlying source window.
  // When only the base is left, return to Home before the next render.
  if (ticks > 1100 && word(WINDOW_DEPTH) < 2)
    notify(0x20425a60, 43, 110, 0, 0);
  if (ticks % 50 == 0 || ticks % 50 == 17 || ticks % 50 == 34) {
    const unsigned lines[] = {214, 217, 219};
    for (int i = 0; i < 3; i++)
      if (enabled[6] & (1u << (lines[i] - 192)))
        interrupt(lines[i]);
    if (refresh && state && word(state + 40)) {
      layer = notify(refresh, 0, 0, 0, 0);
      if (layer && (layer != 0xa11c0f00 || layer != word(state + 64))) {
        fprintf(stderr, "Invalid VM display plane %08x\n", layer);
        exit(1);
      }
    } else {
      layer = 0;
    }
  }
}
static unsigned next_refresh(void) {
  unsigned phase = ticks % 50;
  return (phase < 17 ? 17 : phase < 34 ? 34 : 50) - phase;
}
static bool layer_active(void) {
  return layer && word(state + 12) && word(state + 40);
}
static unsigned *frame(void) {
  if (layer_active())
    return (unsigned *)(ram + (layer & 0x7ffffff));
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
  unsigned depth = word(WINDOW_DEPTH);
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
static void verify(bool ok, const char *what);
static bool material(void);

static bool present(SDL_Window *win, SDL_Surface *surface, int crop) {
  if (phone_on && crop)
    return phone_present(win, surface);
  unsigned *pixels = frame();
  if (!pixels || SDL_LockSurface(surface))
    return false;
  int rc = SDL_ConvertPixels(WIDTH - crop * 2, HEIGHT,
                             layer_active() ? SDL_PIXELFORMAT_RGBA32
                                            : SDL_PIXELFORMAT_ARGB8888,
                             pixels + crop, WIDTH * 4, surface->format->format,
                             surface->pixels, surface->pitch);
  SDL_UnlockSurface(surface);
  return !rc && !SDL_UpdateWindowSurface(win);
}

static void pace(uint64_t *next) {
  // The desktop board has an independent plane. Use the remainder of
  // this interval to run the guest timers and factory redraws. Poll the
  // latest input just before the final millisecond and its display IRQ.
  // The stock two-slot path keeps its original input and flip ordering.
  if (refresh)
    advance(next_refresh() - 1);
  uint64_t frequency = SDL_GetPerformanceFrequency();
  *next += frequency / 60;
  uint64_t now = SDL_GetPerformanceCounter();
  if (*next > now) {
    SDL_Delay((Uint32)((*next - now) * 1000 / frequency));
    while (SDL_GetPerformanceCounter() < *next)
      SDL_Delay(0);
  } else if (now - *next >= frequency / 60) {
    // Drop excess lag after a stall. Preserve one interval of lateness
    // so the benchmark counts the missed deadline.
    *next = now - frequency / 60;
  }
}

#include "vm-bench.h"

static void display(bool test, bool bench) {
  // Physical 7" WVGA LCD scans out visible columns 20..819 (800x480) of the
  // 840x480 controller framebuffer. Crop interactive SDL output to match the
  // real hardware bezel so the navigation rail and right margin align 1:1.
  const int crop = test ? 0 : 20;
  const int view_w = WIDTH - crop * 2;
  if (test || bench)
    SDL_setenv("SDL_VIDEODRIVER", "dummy", 1);
  if (SDL_Init(SDL_INIT_VIDEO))
    goto fail;
  SDL_Window *win = SDL_CreateWindow(
      "Pioneer AVH-Z5190BT | Controller 8.11 | H Home | Esc quit",
      SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED, view_w, HEIGHT,
      test || bench ? SDL_WINDOW_HIDDEN : 0);
  if (!win)
    goto fail;
#ifdef AVH_VM_DISPLAY
  if (mirror)
    SDL_SetWindowTitle(win, "Pioneer | Mac Now Playing (read-only) | Bluetooth audio | H Home | Esc quit");
#endif
  SDL_Surface *surface = SDL_GetWindowSurface(win);
  if (!surface)
    goto fail;
  if (bench) {
    printf("AVH-STEP 1/1 Controller render benchmark\n");
    fflush(stdout);
    benchmark(win, surface);
    goto done;
  }
  bool held = false, on_phone = false; // a touch stays where it began
  int x = 0, y = 0;
  uint64_t next = SDL_GetPerformanceCounter();
  if (!present(win, surface, crop))
    goto fail;
  if (test) {
    if (SDL_SaveBMP(surface, "out/stock/boot.bmp"))
      goto fail;
    goto done;
  }
  for (;;) {
    SDL_Event e;
    while (SDL_PollEvent(&e)) {
      if (e.type == SDL_QUIT ||
          (e.type == SDL_KEYDOWN && e.key.keysym.sym == SDLK_ESCAPE))
        goto done;
      if (e.type == SDL_KEYDOWN && !e.key.repeat && !held &&
          (e.key.keysym.sym == SDLK_h || e.key.keysym.sym == SDLK_HOME))
        phone_on ? phone_send(HIDE, 0, 0) : home_key();
      // One physical button press per keystroke, using the stock producer.
      if (e.type == SDL_KEYDOWN && !e.key.repeat && !held && !phone_on && material() &&
          (e.key.keysym.sym == SDLK_LEFT || e.key.keysym.sym == SDLK_RIGHT)) {
        unsigned code = e.key.keysym.sym == SDLK_LEFT ? 8 : 9;
        input(0x20423fd8, 1, 0, code);
        input(0x20423fd8, 0, 0, code);
      }
      if (e.type == SDL_MOUSEBUTTONDOWN && e.button.button == SDL_BUTTON_LEFT) {
        held = true;
        x = SDL_clamp(e.button.x, 0, view_w - 1) + crop;
        y = SDL_clamp(e.button.y, 0, HEIGHT - 1);
        on_phone = phone_on;
        on_phone ? phone_send(PRESS, x - crop, y) : touch(true, x, y);
      } else if (held && e.type == SDL_MOUSEMOTION) {
        SDL_Event motion;
        while (SDL_PeepEvents(&motion, 1, SDL_PEEKEVENT, SDL_FIRSTEVENT,
                              SDL_LASTEVENT) == 1 &&
               motion.type == SDL_MOUSEMOTION && SDL_PollEvent(&motion))
          e = motion;
        x = SDL_clamp(e.motion.x, 0, view_w - 1) + crop;
        y = SDL_clamp(e.motion.y, 0, HEIGHT - 1);
        on_phone ? phone_send(MOVE, x - crop, y) : touch(true, x, y);
      } else if (held && ((e.type == SDL_MOUSEBUTTONUP &&
                           e.button.button == SDL_BUTTON_LEFT) ||
                          (e.type == SDL_WINDOWEVENT &&
                           e.window.event == SDL_WINDOWEVENT_FOCUS_LOST))) {
        held = false;
        on_phone ? phone_send(RELEASE, x - crop, y) : touch(false, x, y);
      }
    }
#ifdef AVH_VM_DISPLAY
    if (mirror)
      avh_vm_media_poll(media);
    static uint32_t next_status;
    if ((int32_t)(ticks - next_status) >= 0) {
      uint32_t report = avh_vm_wireless_report();
      memcpy(media->wireless, &report, sizeof report);
      next_status = ticks + 500;
    }
#endif
    bool was_on = phone_on;
    phone_poll();
    // Opening the phone screen from Material also opens Pioneer's own page,
    // which is empty without its video layer. Return to Material's Home.
    if (was_on && !phone_on && !home())
      home_key();
    advance(next_refresh());
    if (frame() && !present(win, surface, crop))
      goto fail;
    pace(&next);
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
#ifdef AVH_VM_DISPLAY
/* Compare the three independent readings without relying on font colour. */
static unsigned phone_region(int x0, int y0, int x1, int y1) {
  unsigned *pixels = frame(), result = 0;
  if (!pixels)
    verify(false, "Missing Material phone framebuffer");
  for (int y = y0; y < y1; ++y)
    for (int x = x0; x < x1; ++x)
      result = 31u * result + pixels[y * WIDTH + x];
  return result;
}
#endif
// Simulate a learned direct input, one layer before the key producer.
// Only guest RAM is involved. The speaker and phone are absent.
static void exercise_volume(void) {
  unsigned sp = reg(UC_ARM_REG_SP) - 64, orig = sp + 64;
  unsigned saved[5];
  CHECK(uc_mem_read(cpu, sp, saved, sizeof saved));
  unsigned map = 0xa0086290, prior = word(map + 40);
  verify((word(map) & 255) == 0x61, "First direct steering input");
  CHECK(uc_reg_write(cpu, UC_ARM_REG_SP, &sp));
  for (unsigned i = 0; i < 5; i++)
    put(sp + i * 4, 0);
  const unsigned sources[] = {BT_SOURCE, 7, 2};
  for (unsigned i = 0; i < 3; i++) {
    for (unsigned j = 0; j < 2; j++) {
      unsigned bank = BT_STATUS + j * BT_STATUS_SIZE;
      bt_byte(bank, sources[i]);
      bt_byte(bank + 0x28, 12);
      bt_byte(bank + 0x1c492, 1);
    }
    advance(1400);
    for (unsigned code = 3; code <= 4; code++) {
      bt_byte(map + 40, code);
      put(sp, 0x01040061); // direct press, input 0x61, first sample
      input(0x20460604, sp, 0, 0);
      advance(110);
      put(sp, 0x00040061);
      input(0x20460604, sp, 0, 0);
      advance(490);
      verify(volume_steps[1] == i + 1 && volume_steps[0] == i + (code == 4),
             code == 3 ? "Wheel Volume down once" : "Wheel Volume up once");
    }
  }
  put(map + 40, prior);
  CHECK(uc_mem_write(cpu, sp, saved, sizeof saved));
  CHECK(uc_reg_write(cpu, UC_ARM_REG_SP, &orig));
}

// Observe the real controller's outgoing Bluetooth player IPC. Updating
// track text alone cannot tell us whether a button sent a command twice.
static void exercise_steering(void) {
  unsigned counts[256] = {0};
  bt_line("begin");
  bt_line("state 1 0 1 1 0 020000000001");
  bt_line("phone 1 192 020000000002 Phone");
  bt_line("media 3 10 240 0 0");
  bt_line("title Track A");
  bt_line("end");
  advance(1800);
  verify(material() && (word(BT_STATUS) & 255) == BT_SOURCE,
         "Bluetooth playing on Material Home");
  steering_counts = counts;
  for (unsigned key = 8; key <= 9; key++) {
    input(0x20423fd8, 1, 0, key);
    if (key == 8) {
      advance(125);
      input(0x20423fd8, 1, 125, key);
      advance(125);
    }
    input(0x20423fd8, 0, key == 8 ? 125 : 0, key);
    advance(350);
    verify(counts[1] == 1 && counts[0] == key - 8,
           key == 8 ? "Left sent Previous once" : "Right sent Next once");
  }
  exercise_volume();
  steering_counts = NULL;
  unsigned total = 0;
  for (unsigned i = 0; i < 256; i++)
    total += counts[i];
  printf("Bluetooth steering: %u previous, %u next, %u total\n", counts[1],
         counts[0], total);
  verify(material() && counts[1] == 1 && counts[0] == 1 && total == 2,
         "One track command per steering press including repeats");
}
// Pioneer opens its own screen when a source switch completes. Material must
// return from it unless the driver chose Pioneer's interface.
static void exercise_source_screens(void) {
  const unsigned windows[] = {6, 81, 33};
  for (unsigned i = 0; i < 3; i++) {
    unsigned opened = down;
    notify(STOCK_WIN_OPEN, windows[i], 110, 0, 0);
    bool covered = false;
    for (unsigned t = 0; t < 2000; t += 50) {
      advance(50);
      covered |= !material();
    }
    verify(covered && home() && material() && down == opened,
           "Pioneer source screen returned to Material without a touch");
  }
  tap(544, 43);
  verify(home() && !material(), "Pioneer UI handback before a source screen");
  notify(STOCK_WIN_OPEN, 6, 110, 0, 0);
  advance(4000);
  verify(!home() && !material() && request[0] == 6,
         "Pioneer mode keeps its own source screen");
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
    // Expand Pioneer's Factory AV source grid and return via the Material UI
    // button placed inside the expanded AV menu.
    tap(646, 414);
    verify(home() && !material() && text_pixels(200) > 100,
           "Factory AV source grid in Pioneer mode");
    tap(519, 412);
    verify(home() && material(),
           "Material UI button returned from Factory AV grid");
    // Second round-trip verifies short HOME stays in Pioneer mode and long
    // HOME press (>=1s) returns to Material.
    tap(544, 43);
    verify(home() && !material(), "Pioneer UI handback (second)");
    home_key();
    advance(400);
    verify(home() && !material(), "Short Home key stays in Pioneer mode");
    input(0x20423fd8, 1, 0, 14);
    advance(100);
    input(0x20423fd8, 1, 1000, 14);
    input(0x20423fd8, 0, 1000, 14);
    advance(800);
    verify(home() && material(), "Long Home key returned to Material");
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
#ifdef AVH_VM_DISPLAY
    if (media) {
      // Synthetic snapshots only. The test never reads the host media session.
      media->track.now = (struct material_now){
        .source = MATERIAL_BLUETOOTH, .item = 1, .state = MATERIAL_PLAYING,
        .caps = 31, .duration_ms = 180000, .position_ms = 45000,
        .title = "First track", .artist = "Artist"};
      media->seq = media->art_revision = 1;
      media->art_len = MATERIAL_COVER_BYTES;
      for (size_t i = 0; i < sizeof media->blocks; i += 8)
        media->blocks[i+1] = 0xf8;
      tap(694, 168);
      verify(material() && word(state + 80) == MATERIAL_PAGE_PLAYER &&
             frame() && (frame()[240 * WIDTH + 260] & 0xffffff) == 0xff,
             "VM Bluetooth player displays current artwork");
      advance(650);
      unsigned blank_album = phone_region(436, 176, 804, 202);
      unsigned title = phone_region(436, 100, 804, 172);
      memcpy(media->track.album, "Late album", sizeof "Late album");
      media->seq++;
      advance(350);
      verify(phone_region(436, 176, 804, 202) != blank_album &&
             phone_region(436, 100, 804, 172) == title,
             "Late album updates without replacing the track");
      memset(media->track.album, 0, sizeof media->track.album);
      media->seq++;
      advance(350);
      verify(phone_region(436, 176, 804, 202) == blank_album,
             "Clearing the Bluetooth album removes old text");
      unsigned old = frame()[94 * WIDTH + 792];
      media->track.now.item++;
      media->track.now.state = MATERIAL_PAUSED;
      media->seq++;
      media->art_revision++;
      for (size_t i = 0; i < sizeof media->blocks; i += 8) {
        media->blocks[i] = 0x1f;
        media->blocks[i+1] = 0;
      }
      advance(650);
      verify(material() && frame() &&
             (frame()[240 * WIDTH + 260] & 0xffffff) == 0xff0000 &&
             frame()[94 * WIDTH + 792] != old,
             "New track replaces the cover and ambient colors");
      tap(60, 144);
      verify(material() && word(state + 80) == MATERIAL_PAGE_EQ, "EQ during Mac playback");
      unsigned themed = frame()[0];
      media->seq++;
      media->art_len = 0;
      media->art_revision++;
      advance(500);
      verify(material() && frame() && frame()[0] != themed, "EQ clears the previous album theme");
      // End the read-only desktop mirror before testing the receiver's own player.
      media->seq = 0;
      tap(58, 48);
      for (unsigned side = 0; side < 2; ++side) {
        const unsigned page = side ? MATERIAL_PAGE_ANDROID_AUTO : MATERIAL_PAGE_CARPLAY;
        tap(side ? 462 : 226, 168);
        verify(material() && word(state + 80) == page, "Material phone setup");
        unsigned before = phone_region(210, 108, 790, 188);
        unsigned wifi = phone_region(354, 232, 752, 280);
        unsigned usb = phone_region(354, 306, 752, 354);
        media->wireless[0] = 4;  /* Phone linked, projection unconfirmed */
        media->wireless[1] = 3;  /* both profiles */
        media->wireless[2] = side + 1;
        advance(1400);
        unsigned linked = phone_region(354, 232, 752, 280);
        unsigned pending = phone_region(210, 108, 790, 188);
        verify(linked != wifi && pending != before, "Phone link visible");
        media->wireless[0] = 10; /* Projection confirmed */
        advance(1400);
        verify(phone_region(354, 232, 752, 280) == linked &&
               phone_region(210, 108, 790, 188) != pending,
               "Projection starts independently of Wi-Fi");
        media->wireless[0] = 11; /* Disconnected */
        media->wireless[3] = 5;  /* phone handshake */
        advance(1400);
        verify(material() && word(state + 80) == page &&
               phone_region(210, 108, 790, 188) != before &&
               phone_region(354, 232, 752, 280) != linked &&
               phone_region(354, 306, 752, 354) == usb,
               "Live wireless error leaves USB untouched");
        memset(media->wireless, 0, sizeof media->wireless);
        advance(1400);
        verify(material() && phone_region(210, 108, 790, 188) == before &&
               phone_region(354, 232, 752, 280) == wifi, "Stale wireless status cleared");
        tap(58, 48);
      }
    }
#endif
    if (!bt_port && !phone) {
      exercise_steering();
      exercise_source_screens();
    }
  } else {
    tap(646, 414);
    verify(home() && text_pixels(200) > 100, "Factory AV source grid");
  }
}
// Commands from a file: "tap X Y", "home", "wait MS" and "shot FILE.bmp".
static void follow(const char *path) {
  FILE *f = fopen(path, "r");
  char line[256], name[200];
  int x, y;
  verify(f != NULL, path);
  while (fgets(line, sizeof line, f)) {
    if (sscanf(line, "tap %d %d", &x, &y) == 2) {
      touch(true, x, y);
      advance(80);
      touch(false, x, y);
      advance(550);
    } else if (sscanf(line, "wait %d", &x) == 1) {
      // Real time as well, so a service on this computer can answer.
      for (; x > 0; x -= 50) {
        advance(50);
        SDL_Delay(20);
      }
    } else if (!strncmp(line, "home", 4)) {
      home_key();
      advance(800);
    } else if (sscanf(line, "shot %199s", name) == 1) {
      unsigned *pixels = frame();
      verify(pixels != NULL, "Frame to save");
      SDL_Surface *s = SDL_CreateRGBSurfaceWithFormatFrom(
          pixels, WIDTH, HEIGHT, 32, WIDTH * 4,
          layer_active() ? SDL_PIXELFORMAT_RGBA32 : SDL_PIXELFORMAT_ARGB8888);
      verify(s && !SDL_SaveBMP(s, name), name);
      SDL_FreeSurface(s);
    }
  }
  fclose(f);
}
// Tap through whatever the guest shows, starting in Pioneer's own screens.
// The printed trail reproduces a failure with the same seed.
static void wander(unsigned seed, unsigned taps) {
  if (state)
    tap(544, 43);
  for (unsigned n = 0; n < taps; n++) {
    seed = seed * 1103515245u + 12345u;
    unsigned r = seed >> 8;
    int x = 22 + r % 796, y = 2 + (r >> 10) % 476;
    printf("  tap %u at %d,%d  window %u/%u depth %u\n", n, x, y, request[0],
           request[2], word(WINDOW_DEPTH));
    fflush(stdout);
    touch(true, x, y);
    advance(r % 9 ? 80 : 1500);
    touch(false, x, y);
    advance(400);
    if (r % 31 == 0) {
      home_key();
      advance(800);
      if (material())
        tap(544, 43);
    }
  }
  printf("AVH-VM-WANDER-PASS\n");
}
int main(int argc, char **argv) {
  const char *image = "firmware/CVJ2791-G.avh";
  bool test = false, bench = false;
  unsigned seed = 0;
  const char *script = NULL;
  for (int i = 1; i < argc; i++) {
    if (!strcmp(argv[i], "--trace"))
      trace = true;
    else if (!strcmp(argv[i], "--bench"))
      bench = true;
    else if (!strcmp(argv[i], "--test"))
      test = true;
    else if (!strcmp(argv[i], "--script") && i + 1 < argc) {
      script = argv[++i];
      test = true;
    } else if (!strcmp(argv[i], "--wander") && i + 1 < argc) {
      seed = strtoul(argv[++i], NULL, 0);
      test = true;
    }
    else if (!strcmp(argv[i], "--layer") && i + 1 < argc) {
      refresh = strtoul(argv[++i], NULL, 0);
      if (refresh < 0x20e00000 || refresh >= 0x21000000 || (refresh & 3))
        return 2;
    } else if (!strcmp(argv[i], "--candidate") && i + 2 < argc) {
      image = argv[++i];
      state = strtoul(argv[++i], NULL, 0);
      if (state < 0xa11b0f00 || state > 0xa11b4f00 - 96)
        return 2;
    } else
      return 2;
  }
  if (((refresh || bench) && !state) || (test && bench))
    return 2;
  const char *port = getenv("AVH_VM_BLUETOOTH");
  if (port)
    bt_port = atoi(port);
  phone_open();
  init(image, test);
  SDL_Thread *guard = SDL_CreateThread(watchdog, "vm-watchdog", NULL);
  if (!guard)
    return 1;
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
    // The constructor ran on the real boot path with the MMU on.
    bool mapped = true;
    for (unsigned i = 0; i < 4; i++)
      mapped &= word(0xa0000000 + (0xb1a + i) * 4) == 0xa1a01c12 + (i << 20);
    verify(mapped, "Write-combining framebuffer window");
    // The stock kernel started on its own here, so this is the real gate.
    const char *neon = getenv("AVH_NEON");
    if (neon) {
      unsigned flag = strtoul(neon, NULL, 10);
      verify(word(0xa0d91128) == 1 && (word(flag & ~3u) >> 8 * (flag & 3) & 255) == 1,
             "Stock boot approves the NEON pixel loops");
    }
  }
  fflush(stdout);
#ifdef AVH_VM_DISPLAY
  const char *setting = getenv("AVH_VM_NOW_PLAYING");
  if (media && !test && !bench && setting && !strcmp(setting, "1")) {
    if (!avh_vm_media_start()) {
      fprintf(stderr, "Mac Now Playing requires media-control on PATH. Run brew install media-control.\n");
      return 1;
    }
    atexit(avh_vm_media_stop);
    mirror = true;
    media->seq = 1;
    media->track.now.source = MATERIAL_BLUETOOTH;
  }
#endif
  display(test, bench);
  if (script)
    follow(script);
  else if (seed)
    wander(seed, 60);
  else if (test)
    exercise();
  atomic_store(&finished, true);
  SDL_WaitThread(guard, NULL);
  CHECK(uc_context_free(idle_context));
  CHECK(uc_close(cpu));
#ifdef AVH_VM_DISPLAY
  free(media);
#endif
  for (size_t i = 0; i < sizeof devices / sizeof *devices; ++i)
    free(devices[i].bytes);
  free(ram);
}
