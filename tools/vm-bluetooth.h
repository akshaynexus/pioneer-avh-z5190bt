// Optional link from the controller emulator to this computer's Bluetooth.
// tools/real-adapter/bluetooth.py owns the radio. Here its paired phones are
// written into the tables Pioneer's Bluetooth getters read, and the commands
// Pioneer would send to its Linux side go back to it. Both Material and the
// stock screens therefore show the same real phones. PINs are never sent.
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/socket.h>
#include <unistd.h>
#define BT_SEND 0x2036b270u // group 16 command sender, r0 = message
#define BT_BANK 0xa0403abcu
#define BT_STATUS 0xa0415164u // two copies, selected by the stock getters
#define BT_STATUS_SIZE 0x21c78u
#define BT_LIST 0x1ca1cu
#define BT_TEXTS 0xa0458a5cu // two copies of Pioneer's track text
#define BT_TEXTS_SIZE 0x46e4u
#define BT_SOURCE 22 // Pioneer's Bluetooth audio source
#define SOURCE_OFF 1
#define SELECT_SOURCE 0x2045fe90u // r0 = requested source
static int bt_port, bt_fd = -1;
static unsigned bt_next;
static char bt_text[4096];
static size_t bt_used;
struct bt_phone {
  unsigned caps;
  char mac[13], name[64];
};
static struct {
  bool live;
  unsigned visible, pairing, automatic, audio, hands_free;
  char local[13];
  struct bt_phone phones[5];
  // Playback as Pioneer reports it: 1 ready, 2 paused, 3 playing.
  unsigned play, position, length, repeat, shuffle;
  unsigned char track[3][68]; // title, artist, album
} bt, bt_draft;
static bool bt_on_air; // the front source is Bluetooth audio

static unsigned notify(unsigned entry, unsigned a, unsigned b, unsigned c,
                       unsigned d);
static void bt_byte(unsigned a, unsigned char v) {
  CHECK(uc_mem_write(cpu, a, &v, 1));
}
// Pioneer's text record: type 2, UTF-16, at most 32 characters and a zero.
static void bt_record(unsigned char *out, const char *s) {
  const unsigned char *p = (const void *)s;
  unsigned n = 2;
  memset(out, 0, 68);
  out[0] = 2;
  out[1] = 8;
  while (*p) {
    unsigned c = *p++, more = c >= 0xf0 ? 3 : c >= 0xe0 ? 2 : c >= 0xc0 ? 1 : 0;
    if (more)
      c &= 0x3f >> more;
    while (more-- && (*p & 0xc0) == 0x80)
      c = c << 6 | (*p++ & 0x3f);
    unsigned wide = c > 0xffff, units[2] = {c};
    if (wide) {
      units[0] = 0xd7c0 + (c >> 10);
      units[1] = 0xdc00 + (c & 0x3ff);
    }
    if (n + 2 * wide > 64)
      return;
    for (unsigned i = 0; i <= wide; i++) {
      out[n++] = units[i];
      out[n++] = units[i] >> 8;
    }
  }
}
// This computer plays the phone's sound whatever the unit shows, so a unit
// that is off follows the phone. Any other source stays as chosen.
static void bt_playback(void) {
  static bool heard;
  unsigned char front = 0, available;
  if (!bt.audio)
    bt_on_air = heard = false;
  CHECK(uc_mem_read(cpu, BT_STATUS, &front, 1));
  if (bt.play == 3 && !heard) {
    heard = true;
    if (front == SOURCE_OFF)
      bt_on_air = true;
  }
  for (unsigned i = 0; i < 2; i++) {
    unsigned base = BT_STATUS + i * BT_STATUS_SIZE;
    if (bt_on_air)
      bt_byte(base, BT_SOURCE);
    else if (front == BT_SOURCE)
      bt_byte(base, SOURCE_OFF);
    CHECK(uc_mem_read(cpu, base + 395, &available, 1));
    bt_byte(base + 395, bt.audio ? available | 0x10 : available & ~0x10);
    bt_byte(base + 0x1f6fc, bt.play);
    CHECK(uc_mem_write(cpu, base + 0x1f700, &bt.position, 4));
    CHECK(uc_mem_write(cpu, base + 0x1f704, &bt.length, 4));
    bt_byte(base + 0x1f709, bt.repeat ? 7 : 0);
    bt_byte(base + 0x1f70a, bt.shuffle);
    CHECK(uc_mem_write(cpu, BT_TEXTS + i * BT_TEXTS_SIZE + 4, bt.track,
                       sizeof bt.track));
  }
}
static void bt_publish(void) {
  bt_byte(BT_BANK + 0x175, bt.live);
  bt_byte(BT_BANK + 0x47f, bt.live);
  bt_byte(BT_BANK + 0x480, bt.pairing ? 3 : 1);
  bt_byte(BT_BANK + 0x174, 0);
  bt_byte(BT_BANK + 0x482, 0);
  bt_byte(BT_BANK + 0x485, bt.hands_free != 0);
  bt_byte(BT_BANK + 0x486, bt.audio != 0);
  bt_byte(BT_BANK + 0x4a5, bt.automatic);
  bt_byte(BT_BANK + 0x4a7, bt.visible);
  bt_byte(BT_BANK + 0x4b3, bt.hands_free);
  bt_byte(BT_BANK + 0x4b5, bt.audio);
  bt_byte(0xa0009c43u, 1); // deletion is available
  unsigned char list[0x284] = {1};
  for (int i = 0; i < 5; i++) {
    struct bt_phone *p = &bt.phones[i];
    if (!*p->name)
      continue;
    unsigned char *e = list + 0x80 * i;
    e[6] = p->caps;
    memcpy(e + 0x0d, p->mac, 12);
    memcpy(e + 0x2d, p->name, strlen(p->name));
  }
  for (unsigned i = 0; i < 2; i++) {
    unsigned base = BT_STATUS + i * BT_STATUS_SIZE;
    CHECK(uc_mem_write(cpu, base + BT_LIST, list, sizeof list));
    CHECK(uc_mem_write(cpu, base + 0x1c5ad, bt.local, 12));
    bt_byte(base + 0x1c9d2, bt.hands_free != 0);
    bt_byte(base + 0x1cf99, 0);
  }
  bt_playback();
}
// The guest asks for a source. Its Linux side would switch the audio.
static void bt_select(void) {
  if (bt_fd < 0 || reg(UC_ARM_REG_R0) != 15 || !bt.audio)
    return;
  bt_on_air = true;
  bt_playback();
}
static void bt_line(const char *s) {
  unsigned slot, caps;
  int at = 0;
  struct bt_phone p = {0};
  if (!strcmp(s, "begin")) {
    memset(&bt_draft, 0, sizeof bt_draft);
  } else if (sscanf(s, "state %u %u %u %u %u %12s", &bt_draft.visible,
                    &bt_draft.pairing, &bt_draft.automatic, &bt_draft.audio,
                    &bt_draft.hands_free, bt_draft.local) == 6) {
    bt_draft.live = true;
  } else if (sscanf(s, "phone %u %u %12s %n", &slot, &caps, p.mac, &at) == 3 &&
             at && slot >= 1 && slot <= 5 && strlen(p.mac) == 12) {
    p.caps = caps;
    snprintf(p.name, sizeof p.name, "%.63s", s + at);
    bt_draft.phones[slot - 1] = p;
  } else if (sscanf(s, "media %u %u %u %u %u", &bt_draft.play,
                    &bt_draft.position, &bt_draft.length, &bt_draft.repeat,
                    &bt_draft.shuffle) == 5) {
  } else if (!strncmp(s, "title ", 6)) {
    bt_record(bt_draft.track[0], s + 6);
  } else if (!strncmp(s, "artist ", 7)) {
    bt_record(bt_draft.track[1], s + 7);
  } else if (!strncmp(s, "album ", 6)) {
    bt_record(bt_draft.track[2], s + 6);
  } else if (!strcmp(s, "end")) {
    bt = bt_draft;
    bt_publish();
  } else if (!strncmp(s, "confirm ", 8) && strlen(s) == 14) {
    // The message Pioneer's Bluetooth task posts when a phone asks to pair.
    for (unsigned i = 0; i < 2; i++)
      CHECK(uc_mem_write(cpu, BT_STATUS + i * BT_STATUS_SIZE + 0x1ca02, s + 8,
                         7));
    notify(0x20374344, 0x1bb, 0, 0, 0);
  } else if (!strcmp(s, "paired")) {
    notify(0x2036f908, 4, 0, 0, 0);
  } else if (!strcmp(s, "failed")) {
    notify(0x2036f908, 2, 0, 0, 0);
  }
}
static void bt_close(void) {
  close(bt_fd);
  bt_fd = -1;
  bt_used = 0;
  memset(&bt, 0, sizeof bt);
  bt_publish();
}
// Called at idle, a few times per guest second.
static void bt_poll(void) {
  if (!bt_port || ticks < 1100 || ticks < bt_next)
    return;
  bt_next = ticks + (bt_fd < 0 ? 2000 : 50);
  if (bt_fd < 0) {
    struct sockaddr_in a = {.sin_family = AF_INET,
                            .sin_port = htons(bt_port),
                            .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    bt_fd = socket(AF_INET, SOCK_STREAM, 0);
    if (bt_fd < 0 || connect(bt_fd, (void *)&a, sizeof a)) {
      if (bt_fd >= 0)
        close(bt_fd);
      bt_fd = -1;
      return;
    }
    fcntl(bt_fd, F_SETFL, O_NONBLOCK);
  }
  for (;;) {
    ssize_t n = read(bt_fd, bt_text + bt_used, sizeof bt_text - 1 - bt_used);
    if (n < 0 && errno == EINTR)
      continue;
    if (n < 0 && errno == EAGAIN)
      return;
    if (n <= 0) {
      bt_close();
      return;
    }
    bt_used += n;
    bt_text[bt_used] = 0;
    char *start = bt_text, *stop;
    while ((stop = strchr(start, '\n'))) {
      *stop = 0;
      bt_line(start);
      start = stop + 1;
    }
    bt_used = strlen(start);
    memmove(bt_text, start, bt_used + 1);
  }
}
// The guest is posting a command to its Linux side.
static void bt_command(void) {
  unsigned msg = reg(UC_ARM_REG_R0), head, size, data, arg = 0;
  if (bt_fd < 0 || !msg)
    return;
  head = word(msg);
  size = word(msg + 4) & 0xff;
  data = word(msg + 8);
  unsigned type = head >> 16 & 0xff, code = head >> 24;
  bool normal = type == 8 && (code == 2 || code == 14 || code == 24 ||
                              code == 25 || code == 33 || code == 34);
  bool phone = type == 9 && (code <= 3 || code == 36) && code;
  bool player = type == 38; // play, pause, next, previous, repeat, shuffle
  if ((head & 0xffff) != 16 || !(normal || phone || player))
    return;
  if (phone && size)
    CHECK(uc_mem_read(cpu, data, &arg, 1));
  char line[40];
  int n = snprintf(line, sizeof line, "command %u %u %u\n", type, code, arg);
  if (send(bt_fd, line, n, MSG_NOSIGNAL) != n)
    shutdown(bt_fd, SHUT_RDWR);
}
