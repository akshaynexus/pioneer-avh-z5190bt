// Optional guest cost counter for the controller benchmark. Set
// AVH_VM_PROFILE to the output of `llvm-nm -n --defined-only controller.elf`.
// Instructions and framebuffer bytes are properties of the guest code, so they
// do not move with host load. They are not cycles: the model has no caches,
// bus or pipeline.
//
// The presenter reaches both scanout slots through the 0xa8000000 DRAM window,
// the uncached alias of 0xa0000000. A read there costs far more than a cached
// access on a real Cortex-A9, which emulated wall time does not show.
enum { PROFILE_SYMBOLS = 8192, PROFILE_REGIONS = 0x1f00 };
struct cost {
  unsigned address;
  char name[56];
  uint64_t insns, reads, writes;
};
static struct cost profile_symbols[PROFILE_SYMBOLS];
static struct cost profile_regions[PROFILE_REGIONS]; // 4 KiB of stock code
static struct cost profile_other = {0, "outside the ROM image", 0, 0, 0};
static struct cost *profile_now = &profile_other;
static unsigned profile_count;
static bool profiling, profile_armed;
static uint64_t profile_gpu_pixels;

static void profile_block(uc_engine *u, uint64_t a, uint32_t size, void *d) {
  (void)u;
  (void)d;
  if (a >= 0x20e00000u && a < 0x21000000u && profile_count) {
    unsigned lo = 0, hi = profile_count;
    while (hi - lo > 1) {
      unsigned mid = (lo + hi) / 2;
      if (profile_symbols[mid].address <= a)
        lo = mid;
      else
        hi = mid;
    }
    profile_now = &profile_symbols[lo];
  } else if (a >= RESET && a < RESET + 0x1f00000u) {
    profile_now = &profile_regions[(a - RESET) >> 12];
    profile_now->address = (unsigned)a & ~4095u;
  } else {
    profile_now = &profile_other;
  }
  if (profiling)
    profile_now->insns += size / 4;
}
static void profile_memory(uc_engine *u, uc_mem_type type, uint64_t a, int size,
                           int64_t value, void *d) {
  (void)u;
  (void)a;
  (void)value;
  (void)d;
  if (!profiling)
    return;
  if (type == UC_MEM_WRITE)
    profile_now->writes += size;
  else
    profile_now->reads += size;
}
static void profile_init(uc_engine *u) {
  const char *path = getenv("AVH_VM_PROFILE");
  if (!path)
    return;
  FILE *f = fopen(path, "r");
  if (!f) {
    perror("AVH_VM_PROFILE");
    exit(1);
  }
  char line[512];
  while (profile_count < PROFILE_SYMBOLS && fgets(line, sizeof line, f)) {
    unsigned address;
    char type, name[384];
    if (sscanf(line, "%x %c %383s", &address, &type, name) != 3 ||
        (type != 't' && type != 'T') || name[0] == '$' ||
        address < 0x20e00000u || address >= 0x21000000u)
      continue;
    struct cost *c = &profile_symbols[profile_count++];
    c->address = address;
    snprintf(c->name, sizeof c->name, "%.55s", name);
  }
  fclose(f);
  uc_hook h;
  CHECK(uc_hook_add(u, &h, UC_HOOK_BLOCK, profile_block, NULL, 1, 0));
  // Both scanout slots. Unicorn reports the physical address, so accept the
  // DRAM behind either window.
  for (unsigned window = 0xa0000000u; window <= 0xa8000000u;
       window += 0x8000000u)
    CHECK(uc_hook_add(u, &h, UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE,
                      profile_memory, NULL, window + 0x1a252e0u,
                      window + 0x1baeee0u + WIDTH * HEIGHT * 4 - 1));
  profile_armed = true;
}
static int profile_order(const void *a, const void *b) {
  const struct cost *x = *(const struct cost *const *)a;
  const struct cost *y = *(const struct cost *const *)b;
  uint64_t i = x->insns + (x->reads + x->writes) / 4;
  uint64_t j = y->insns + (y->reads + y->writes) / 4;
  return (i < j) - (i > j);
}
// AVH_VM_TIMELINE=1 also logs, in guest milliseconds, each entry to the
// functions that carry a touch sample to the screen.
static const unsigned *profile_clock;
static void profile_mark(uc_engine *u, uint64_t a, uint32_t size, void *d) {
  (void)u;
  (void)a;
  (void)size;
  if (profiling)
    fprintf(stderr, "AVH-TIME %u %s\n", *profile_clock, (const char *)d);
}
static void profile_timeline(uc_engine *u, const unsigned *clock) {
  if (!profile_armed || !getenv("AVH_VM_TIMELINE"))
    return;
  static const struct {
    unsigned address;
    const char *name;
  } stock[] = {{0x202d02a4, "stock_dispatch"}, {0x202d00dc, "stock_drain"},
               {0x202d0188, "stock_invalidate"}, {0x2032ad84, "stock_present"},
               {0x204240f0, "touch_producer"}};
  static const char *const wanted[] = {"avh_dispatch", "avh_drain",
                                       "avh_present", "material_event",
                                       "material_native_anim"};
  uc_hook h;
  profile_clock = clock;
  for (unsigned i = 0; i < sizeof stock / sizeof *stock; ++i)
    CHECK(uc_hook_add(u, &h, UC_HOOK_CODE, profile_mark,
                      (void *)stock[i].name, stock[i].address,
                      stock[i].address));
  for (unsigned i = 0; i < profile_count; ++i)
    for (unsigned j = 0; j < sizeof wanted / sizeof *wanted; ++j)
      if (!strcmp(profile_symbols[i].name, wanted[j]))
        CHECK(uc_hook_add(u, &h, UC_HOOK_CODE, profile_mark,
                          profile_symbols[i].name, profile_symbols[i].address,
                          profile_symbols[i].address));
}
// Print and clear the counters. `events` is the number of touch samples.
static void profile_report(const char *name, unsigned events) {
  if (!profile_armed || !events)
    return;
  static const struct cost *rows[PROFILE_SYMBOLS + PROFILE_REGIONS + 1];
  unsigned n = 0;
  struct cost material = {0}, stock = {0};
  for (unsigned i = 0; i < profile_count + PROFILE_REGIONS + 1; ++i) {
    struct cost *c = i < profile_count ? &profile_symbols[i]
                     : i < profile_count + PROFILE_REGIONS
                         ? &profile_regions[i - profile_count]
                         : &profile_other;
    if (!(c->insns | c->reads | c->writes))
      continue;
    struct cost *sum = i < profile_count ? &material : &stock;
    sum->insns += c->insns;
    sum->reads += c->reads;
    sum->writes += c->writes;
    rows[n++] = c;
  }
  qsort(rows, n, sizeof *rows, profile_order);
  const double per = events;
  printf("AVH-PROFILE %s events=%u\n", name, events);
  printf("AVH-PROFILE %s total material insns=%.0f fb_read=%.0f "
         "fb_write=%.0f per event\n",
         name, material.insns / per, material.reads / per,
         material.writes / per);
  printf("AVH-PROFILE %s total stock insns=%.0f fb_read=%.0f fb_write=%.0f "
         "gpu_pixels=%.0f per event\n",
         name, stock.insns / per, stock.reads / per, stock.writes / per,
         profile_gpu_pixels / per);
  for (unsigned i = 0; i < n && i < 24; ++i) {
    char label[64];
    if (rows[i]->name[0])
      snprintf(label, sizeof label, "%s", rows[i]->name);
    else
      snprintf(label, sizeof label, "stock %08x", rows[i]->address);
    printf("AVH-PROFILE %s   %-55s insns=%9.0f fb_read=%8.0f fb_write=%8.0f\n",
           name, label, rows[i]->insns / per, rows[i]->reads / per,
           rows[i]->writes / per);
  }
  for (unsigned i = 0; i < profile_count; ++i)
    profile_symbols[i].insns = profile_symbols[i].reads =
        profile_symbols[i].writes = 0;
  memset(profile_regions, 0, sizeof profile_regions);
  profile_other.insns = profile_other.reads = profile_other.writes = 0;
  profile_gpu_pixels = 0;
}
