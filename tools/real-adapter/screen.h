// Shared memory between screen.c, which decodes the phone's picture, and the
// emulator window, which shows it and returns touches.
#include <stdint.h>
#define SCREEN_MAGIC 0x41564133u
#define SCREEN_W 800
#define SCREEN_H 480
enum { SCREEN_AWAY, SCREEN_CONNECTED, SCREEN_SHOWN };
enum { PRESS, RELEASE, MOVE, SHOW = 100, HIDE };
struct avh_screen {
  uint32_t magic, state;
  uint32_t frame;                                 // newest is pixels[frame & 1]
  uint32_t head;                                  // written by the window
  struct { uint32_t action, x, y; } input[64];
  uint32_t pixels[2][SCREEN_W * SCREEN_H];        // BGRA
};
