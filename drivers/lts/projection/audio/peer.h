// SPDX-License-Identifier: GPL-2.0-only
// Test code. Deliberately excluded from the ALSA-only player.
extern long pread(int, void *, size_t, long);
extern int ISC_write(unsigned, unsigned, const void *, unsigned);
extern int ISC_read(unsigned, void *, unsigned);
#define STOP 0xffffccccU

static bool starts_with(const char *path, const char *value, size_t n)
{
    char buf[64];
    int fd = open(path, O_RDONLY);
    if (fd < 0)
        return false;
    long got = read(fd, buf, sizeof(buf));
    close(fd);
    return got >= (long)n && !memcmp(buf, value, n);
}

#include "../vexpress.h"

static bool lab_vm(void)
{
    static const char flag[] = "avh_lts_vm=1";
    char cmd[2048];
    int fd = open("/proc/cmdline", O_RDONLY);
    if (fd < 0)
        return false;
    long got = read(fd, cmd, sizeof(cmd));
    close(fd);
    for (long i = 0; i + (long)sizeof(flag) <= got; i++) {
        char end = cmd[i + sizeof(flag) - 1];
        if ((!i || cmd[i - 1] == ' ') && (end == ' ' || end == '\n') &&
            !memcmp(cmd + i, flag, sizeof(flag) - 1))
            return avh_is_test_board() &&
                   starts_with("/sys/module/gerda_pcm/parameters/vm", "Y\n", 2) &&
                   starts_with("/sys/module/iscdrv/parameters/vm", "Y\n", 2);
    }
    return false;
}

static void reply(unsigned addr, unsigned length)
{
    const uint32_t packet[] = {addr, length};
    int n = ISC_write(0, RX, packet, sizeof(packet));
    if (n != sizeof(packet))
        fail("controller reply", n);
}

// Compare all seven words, including stereo format, rate, routing and slot count.
static void packet(const uint32_t *actual, uint32_t addr, unsigned route)
{
    const uint32_t expected[] = {
        addr, (addr == PREPARE || addr == STOP || addr == END) ? 0 : SLOT, 0, 0,
        0x04020c00U | (addr == END), ((WINDOW / SLOT) << 16) | (route << 8) | 1U, 0
    };
    if (memcmp(actual, expected, sizeof(expected)))
        fail("unexpected Gerda packet", actual[0]);
}

// An interrupted client can leave data, STOP or replies in the VM loopback.
// Only discard records on this card's channels after acquiring its exclusive
// ALSA open. Bound the drain by the 128 pending slots plus the 4 KiB FIFO.
static void discard_pending(unsigned channel)
{
    uint8_t packet[128];
    for (unsigned i = 0; i <= 128 + 4096 / 2; i++) {
        int n = ISC_read(channel, packet, sizeof(packet));
        if (n == -5)
            return;
        if (n < 0)
            fail("controller queue", n);
    }
    fail("controller queue still active", channel);
}

// Reclaim complete slots while streaming. Drain submits one zero-padded
// final slot for a partial period, followed by END. The peer owns only RAM.
static void service(struct sink *s, bool drain)
{
    uint32_t words[7];
    int n;
    bool ended = false;
    while ((n = ISC_read(TX, words, sizeof(words))) == sizeof(words)) {
        if (ended)
            fail("packet after END", 0);
        if (drain && words[0] == END) {
            packet(words, END, 0);
            ended = true;
            continue;
        }
        if (s->sent >= s->bytes)
            fail("excess playback slot", 0);
        packet(words, BASE + (s->sent % WINDOW), 0);
        if (!drain)
            reply(words[0], SLOT);
        s->sent += SLOT;
    }
    if (n != -5 || (drain && (!ended || s->sent < s->bytes)))
        fail("incomplete Gerda stream", n);
}

// The managed decoder uses ordinary ALSA. Only this separate lab process
// stands in for the controller, and only on the two known ARM guests.
extern int usleep(unsigned);

static void receive(uint32_t *words, unsigned polls)
{
    for (unsigned i = 0; i < polls; i++) {
        int n = ISC_read(TX, words, 7 * sizeof(uint32_t));
        if (n == 7 * (int)sizeof(uint32_t))
            return;
        if (n != -5)
            fail("controller read", n);
        usleep(polls > 1000 ? 10000 : 1000);
    }
    fail("timed out waiting for ALSA", 0);
}

static void check_slot(int peer, const uint32_t *words, unsigned offset, const uint8_t *expected)
{
    uint8_t actual[SLOT];
    packet(words, BASE + offset, 0);
    if (pread(peer, actual, SLOT, offset) != SLOT || memcmp(actual, expected, SLOT))
        fail("controller PCM mismatch", offset);
}

// Feed the real player up to its start threshold, then withhold input
// until the driver underruns. The same ALSA open must recover on the next
// write, without a second PREPARE or a stale slot from the first stream.
static void starve_player(int peer, unsigned device)
{
    uint32_t words[7];
    uint8_t old[SLOT], next[SLOT + FRAME];
    memset(old, 0xa5, sizeof(old));
    if (pread(0, next, sizeof(next), 0) != sizeof(next))
        fail("missing recovery fixture", 0);
    for (unsigned i = 0; i < PERIODS - 1; i++) {
        if (write(1, old, SLOT) != SLOT)
            fail("feeding player", errno);
        if (!i) {
            receive(words, 1000);
            packet(words, PREPARE, device);
            reply(PREPARE, 0);
        }
    }
    for (unsigned i = 0; i < PERIODS - 2; i++) {
        receive(words, 1000);
        check_slot(peer, words, i * SLOT, old);
        reply(words[0], SLOT);
    }
    receive(words, 1000);
    packet(words, STOP, 0);
    reply(STOP, 0);
    if (write(1, next, sizeof(next)) != sizeof(next) || close(1))
        fail("feeding recovery fixture", errno);
}

// Compare bytes through the controller's window, including the zero-padded
// final slot. A PREPARE for the other projection app is a test failure.
static void controller(unsigned device, bool xrun)
{
    int peer = open("/dev/gerda-peer0", O_RDONLY | O_CLOEXEC);
    if (peer < 0)
        fail("missing RAM peer", errno);
    // A seekable fixture tells us exactly which slots the writer must
    // reuse. Return only those slots after checking them, leaving no
    // trailing replies for the next owner. Pipes can fill one window.
    long length = lseek(0, 0, SEEK_END);
    if (length >= 0 && lseek(0, 0, 0) != 0)
        fail("rewinding controller fixture", errno);
    unsigned reuse = length > WINDOW ? ((unsigned)length - WINDOW + SLOT - 1) / SLOT : 0;
    uint32_t words[7];
    if (xrun) {
        starve_player(peer, device);
    } else {
        // Pairing and TLS run before the first frame. Poll at a low rate there.
        receive(words, 12000);
        packet(words, PREPARE, device);
        reply(PREPARE, 0);
    }
    uint8_t expected[SLOT];
    unsigned slots = 0;
    for (;;) {
        unsigned used = 0;
        memset(expected, 0, SLOT);
        while (used < SLOT) {
            long got = read(0, expected + used, SLOT - used);
            if (got < 0 && errno == EINTR)
                continue;
            if (got < 0)
                fail("controller input", errno);
            if (!got)
                break;
            used += got;
        }
        if (!used)
            break;
        if (used % FRAME || slots >= WINDOW / SLOT + reuse)
            fail("invalid peer fixture", used);
        receive(words, 1000);
        check_slot(peer, words, SLOT * (slots % (WINDOW / SLOT)), expected);
        if (slots < reuse)
            reply(words[0], SLOT);
        slots++;
    }
    if (!slots)
        fail("empty peer fixture", 0);
    receive(words, 1000);
    packet(words, END, 0);
    if (ISC_read(TX, words, sizeof(words)) != -5)
        fail("traffic after END", 0);
    close(peer);
    if (!xrun)
        printf("AVH-PCM-PEER %s slots=%u\n", device ? "android-auto" : "carplay", slots);
}
