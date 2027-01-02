// Optional link from the controller emulator to the Android Auto picture.
// tools/real-adapter/screen.c decodes it into shared memory. While the phone
// is on screen this window shows that picture and returns touches, as the
// unit's video layer would. Material only learns that a phone is connected.
#include "real-adapter/screen.h"
#include <sys/mman.h>
#define AAP_SHOW 0x20463ba0u // Pioneer's "open Android Auto"
#define AAP_CONNECTED (0xa0415164u + 0x1c417u)
#define STATUS_SIZE 0x21c78u
static struct avh_screen *phone;
static bool phone_on; // the phone owns the window

static void phone_open(void) {
  const char *path = getenv("AVH_VM_SCREEN");
  int f = path ? open(path, O_RDWR) : -1;
  if (f < 0)
    return;
  void *p = mmap(NULL, sizeof *phone, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
  close(f);
  if (p == MAP_FAILED)
    return;
  phone = p;
  if (phone->magic != SCREEN_MAGIC) {
    munmap(p, sizeof *phone);
    phone = NULL;
  }
}
static void phone_send(unsigned action, unsigned x, unsigned y) {
  if (!phone)
    return;
  unsigned n = phone->head;
  phone->input[n % 64].action = action;
  phone->input[n % 64].x = x;
  phone->input[n % 64].y = y;
  __atomic_store_n(&phone->head, n + 1, __ATOMIC_RELEASE);
}
// Called once per displayed frame.
static void phone_poll(void) {
  static unsigned before, wait;
  // The decoder may start after this window.
  if (!phone && wait++ % 32 == 0)
    phone_open();
  if (!phone)
    return;
  unsigned now = __atomic_load_n(&phone->state, __ATOMIC_ACQUIRE);
  phone_on = now == SCREEN_SHOWN;
  if (!before == !now) {
    before = now;
    return;
  }
  before = now;
  unsigned char flag = now ? 2 : 0;
  for (unsigned i = 0; i < 2; i++)
    CHECK(uc_mem_write(cpu, AAP_CONNECTED + i * STATUS_SIZE, &flag, 1));
}
static bool phone_present(SDL_Window *win, SDL_Surface *surface) {
  unsigned n = __atomic_load_n(&phone->frame, __ATOMIC_ACQUIRE);
  if (SDL_LockSurface(surface))
    return false;
  int rc = SDL_ConvertPixels(SCREEN_W, SCREEN_H, SDL_PIXELFORMAT_ARGB8888,
                             phone->pixels[n & 1], SCREEN_W * 4,
                             surface->format->format, surface->pixels,
                             surface->pitch);
  SDL_UnlockSurface(surface);
  return !rc && !SDL_UpdateWindowSurface(win);
}
